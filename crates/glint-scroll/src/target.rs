//! What a scrolling capture scrolls, and how the wheel reaches it.

use glint_capture::Frame;
use glint_platform::{Monitor, MonitorId, Point, Rect, WindowId};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput,
    VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, GetClientRect, GetCursorPos, IsZoomed, WindowFromPoint,
};

use crate::Page;

/// Radius of a window's corners in Windows 11, in logical pixels.
const CORNER: f32 = 8.0;
/// Pixels past the corner that its smoothed edge still tints.
const SMOOTHING: i32 = 4;
const WHEEL_NOTCH: i32 = 120;
/// A part of a window has to fill this share of it to be what the user means by the window.
const MAIN_PART: f64 = 0.35;

/// The part of the desktop to capture and the window that scrolls in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub monitor: MonitorId,
    pub area: Rect,
    pub window: WindowId,
    /// The window with its rounded corners, through which the desktop shows.
    outline: Option<Outline>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Outline {
    frame: Rect,
    radius: i32,
}

impl Outline {
    fn of(window: HWND, scale: f32) -> Option<Self> {
        let mut frame = RECT::default();
        // SAFETY: plain queries; `frame` is as large as stated.
        unsafe {
            if IsZoomed(window).as_bool() {
                return None;
            }
            DwmGetWindowAttribute(
                window,
                DWMWA_EXTENDED_FRAME_BOUNDS,
                (&raw mut frame).cast(),
                size_of::<RECT>() as u32,
            )
            .ok()?;
        }
        Some(Self {
            frame: frame.into(),
            radius: (CORNER * scale).ceil() as i32,
        })
    }

    /// Continues each row of `image` over the corners it touches.
    fn cover_corners(self, image: &mut Frame) {
        let (frame, radius, bounds) = (self.frame, self.radius, image.bounds);
        for depth in 0..radius {
            let rise = f64::from(radius - depth) - 0.5;
            let run = (f64::from(radius).powi(2) - rise.powi(2)).max(0.0).sqrt();
            let missing = radius - run.floor() as i32 + SMOOTHING;
            for row in [frame.top + depth, frame.bottom - 1 - depth] {
                if row < bounds.top || row >= bounds.bottom {
                    continue;
                }
                let line = (row - bounds.top) as usize * image.stride();
                let mut fill = |from: i32, columns: std::ops::Range<i32>| {
                    let at = |x: i32| line + (x - bounds.left) as usize * 4;
                    if from < bounds.left || from >= bounds.right {
                        return;
                    }
                    let columns = columns.start.max(bounds.left)..columns.end.min(bounds.right);
                    let source = at(from)..at(from) + 4;
                    for x in columns {
                        image.pixels.copy_within(source.clone(), at(x));
                    }
                };
                fill(frame.left + missing, frame.left..frame.left + missing);
                let right = frame.right - 1 - missing;
                fill(right, right + 1..frame.right);
            }
        }
    }
}

impl Target {
    /// The page in `window`, clicked at `point`: its largest part there, without the title bar
    /// and toolbars where the program keeps them apart.
    #[must_use]
    pub fn in_window(window: WindowId, point: Point, monitors: &[Monitor]) -> Option<Self> {
        let whole = client_area(window.hwnd())?;
        let part = window_at(point)
            .filter(|&part| root_of(part) == window.hwnd())
            .and_then(client_area)
            .and_then(|part| part.intersection(whole));
        Self::on_monitor(main_part(whole, part), window, monitors)
    }

    /// The window under the middle of `region`, scrolled within the region.
    #[must_use]
    pub fn in_region(region: Rect, monitors: &[Monitor]) -> Option<Self> {
        let window = root_of(window_at(center(region))?);
        Self::on_monitor(region, WindowId(window.0 as isize), monitors)
    }

    fn on_monitor(area: Rect, window: WindowId, monitors: &[Monitor]) -> Option<Self> {
        monitors
            .iter()
            .filter_map(|monitor| Some((monitor, area.intersection(monitor.bounds)?)))
            .max_by_key(|(_, area)| u64::from(area.width()) * u64::from(area.height()))
            .map(|(monitor, area)| Self {
                monitor: monitor.id,
                area,
                window,
                outline: Outline::of(window.hwnd(), monitor.scale()),
            })
    }

    #[must_use]
    pub fn center(&self) -> Point {
        center(self.area)
    }
}

fn center(area: Rect) -> Point {
    Point::new(
        i32::midpoint(area.left, area.right),
        i32::midpoint(area.top, area.bottom),
    )
}

fn main_part(whole: Rect, part: Option<Rect>) -> Rect {
    let size = |rect: Rect| f64::from(rect.width()) * f64::from(rect.height());
    part.filter(|&part| size(part) >= size(whole) * MAIN_PART)
        .unwrap_or(whole)
}

fn window_at(point: Point) -> Option<HWND> {
    // SAFETY: a plain query.
    let window = unsafe {
        WindowFromPoint(POINT {
            x: point.x,
            y: point.y,
        })
    };
    (!window.is_invalid()).then_some(window)
}

fn root_of(window: HWND) -> HWND {
    // SAFETY: a plain query; a window that is gone gives null.
    unsafe { GetAncestor(window, GA_ROOT) }
}

fn client_area(window: HWND) -> Option<Rect> {
    let (mut client, mut origin) = (RECT::default(), POINT::default());
    // SAFETY: out-parameters are live; a window that is gone makes the calls fail.
    unsafe {
        GetClientRect(window, &raw mut client).ok()?;
        ClientToScreen(window, &raw mut origin).ok().ok()?;
    }
    let area = Rect::new(
        origin.x,
        origin.y,
        origin.x + client.right,
        origin.y + client.bottom,
    );
    (!area.is_empty()).then_some(area)
}

/// The target as it is on screen, scrolled with the real wheel.
impl Page for Target {
    fn capture(&mut self) -> Option<Frame> {
        glint_capture::capture_region(self.monitor, self.area)
            .inspect_err(|error| tracing::warn!(%error, "the page was not captured"))
            .ok()
            .map(|mut image| {
                if let Some(outline) = self.outline {
                    outline.cover_corners(&mut image);
                }
                image
            })
    }

    fn scroll(&mut self, notches: i32) {
        let input = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    mouseData: (-notches * WHEEL_NOTCH) as u32,
                    dwFlags: MOUSEEVENTF_WHEEL,
                    ..MOUSEINPUT::default()
                },
            },
        };
        // SAFETY: one well-formed wheel event.
        unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
    }

    /// The wheel goes to the window under the pointer, and with a modifier key it would zoom.
    fn is_reachable(&self) -> bool {
        let mut pointer = POINT::default();
        // SAFETY: `pointer` is a live out-parameter.
        if unsafe { GetCursorPos(&raw mut pointer) }.is_err() {
            return false;
        }
        let pointer = Point::new(pointer.x, pointer.y);
        let modified = [VK_CONTROL, VK_SHIFT, VK_MENU]
            .into_iter()
            // SAFETY: reads the state of a key.
            .any(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0);
        !modified
            && self.area.contains(pointer)
            && window_at(pointer).is_some_and(|window| root_of(window) == self.window.hwnd())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_take_the_color_beside_them() {
        let bounds = Rect::new(100, 50, 140, 80);
        let mut image = Frame {
            monitor: MonitorId(1),
            bounds,
            width: 40,
            height: 30,
            pixels: (0..30_u8)
                .flat_map(|row| [[row, 7, 7, 255]; 40])
                .flatten()
                .collect(),
        };
        let clean = image.pixels.clone();
        for (x, y) in [(0, 29), (1, 29), (39, 29), (0, 27), (38, 28)] {
            image.pixels[(y * 40 + x) * 4..][..4].copy_from_slice(&[1, 2, 3, 255]);
        }
        let outline = Outline {
            frame: Rect::new(100, 0, 140, 80),
            radius: 8,
        };
        outline.cover_corners(&mut image);
        assert_eq!(image.pixels, clean);
    }

    #[test]
    fn a_large_part_of_the_window_is_the_page_and_a_small_one_is_not() {
        let whole = Rect::new(0, 0, 1000, 800);
        let page = Rect::new(0, 100, 1000, 800);
        assert_eq!(main_part(whole, Some(page)), page);
        assert_eq!(main_part(whole, Some(Rect::new(0, 0, 1000, 60))), whole);
        assert_eq!(main_part(whole, None), whole);
    }
}
