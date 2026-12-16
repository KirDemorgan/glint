//! The full-screen capture overlay: one window per monitor showing the frozen desktop.

mod input;
mod motion;
mod session;
mod window;

use std::time::Instant;

use glint_capture::Frame;
use glint_platform::{Monitor, Point, WindowId};
use glint_render::{
    Chrome, ChromeHighlight, ChromeRenderer, FrozenFrame, FrozenFrameRenderer, Gpu,
};
use vello::kurbo;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage, WaitMessage,
};

use input::Input;
use motion::{HighlightMotion, Shown};

pub use session::{CLICK_SLOP, DragModifiers, Highlight, MIN_REGION, Outcome, SelectionSession};
use window::OverlayWindow;

/// Opacity of the black layer over the frozen desktop.
pub const DIM: f32 = 0.22;

/// Errors returned while opening the overlay.
#[derive(Debug, thiserror::Error)]
pub enum OverlayError {
    #[error("Windows API call `{call}` failed")]
    Win32 {
        call: &'static str,
        #[source]
        source: windows::core::Error,
    },
    #[error("cannot register the overlay window class: {0}")]
    ClassRegistration(String),
    #[error(transparent)]
    Render(#[from] glint_render::RenderError),
    #[error("the GPU surface was lost while presenting")]
    SurfaceLost,
    #[error("got {frames} frozen frames for {monitors} monitors")]
    FrameCountMismatch { monitors: usize, frames: usize },
}

pub type Result<T> = std::result::Result<T, OverlayError>;

pub(crate) trait Win32Context<T> {
    fn context(self, call: &'static str) -> Result<T>;
}

impl<T> Win32Context<T> for windows::core::Result<T> {
    fn context(self, call: &'static str) -> Result<T> {
        self.map_err(|source| OverlayError::Win32 { call, source })
    }
}

/// One monitor's share of the overlay. Field order matters: the surface must be dropped before
/// the window it presents to.
#[derive(Debug)]
struct Screen {
    surface: wgpu::Surface<'static>,
    frozen: FrozenFrame,
    monitor: Monitor,
    window: OverlayWindow,
}

/// GPU pipelines the overlay draws with. Building them compiles shaders, so they are created once
/// per process and reused for every capture.
#[derive(Debug)]
pub struct Renderers {
    pub frozen: FrozenFrameRenderer,
    pub chrome: ChromeRenderer,
}

impl Renderers {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        Ok(Self {
            frozen: FrozenFrameRenderer::new(gpu),
            chrome: ChromeRenderer::new(gpu)?,
        })
    }
}

/// The overlay across every monitor. Dropping it closes all its windows.
#[derive(Debug)]
pub struct Overlay {
    screens: Vec<Screen>,
}

impl Overlay {
    /// Opens the overlay and reveals it once the first frame, already showing `session`, is on
    /// screen.
    ///
    /// `frames[i]` must be the capture of `monitors[i]`.
    pub fn open(
        gpu: &Gpu,
        renderers: &mut Renderers,
        monitors: &[Monitor],
        frames: &[Frame],
        session: &SelectionSession,
    ) -> Result<Self> {
        if monitors.len() != frames.len() {
            return Err(OverlayError::FrameCountMismatch {
                monitors: monitors.len(),
                frames: frames.len(),
            });
        }
        let screens = monitors
            .iter()
            .zip(frames)
            .map(|(monitor, frame)| {
                let window = OverlayWindow::create(monitor.bounds)?;
                let (width, height) = (monitor.bounds.width(), monitor.bounds.height());
                // SAFETY: the surface is stored next to its window in `Screen` and dropped first.
                let surface = unsafe { gpu.create_window_surface(window.handle(), width, height) }?;
                Ok(Screen {
                    surface,
                    frozen: renderers.frozen.upload(gpu, frame),
                    monitor: monitor.clone(),
                    window,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let overlay = Self { screens };

        overlay.render(gpu, renderers, &HighlightMotion::new(session.highlight()))?;
        // SAFETY: waits for DWM to compose the presented frames before revealing the windows.
        if let Err(error) = unsafe { DwmFlush() } {
            tracing::debug!(%error, "DwmFlush failed; revealing without waiting");
        }
        for screen in &overlay.screens {
            screen.window.set_cloaked(false)?;
        }
        Ok(overlay)
    }

    /// Gives keyboard focus to the overlay on the monitor under `cursor`.
    pub fn focus_at(&self, cursor: Point) {
        if let Some(screen) = self
            .screens
            .iter()
            .find(|screen| screen.monitor.bounds.contains(cursor))
            .or(self.screens.first())
        {
            screen.window.focus();
        }
    }

    /// Handles of the overlay windows, one per monitor in the order they were given.
    #[must_use]
    pub fn window_ids(&self) -> Vec<WindowId> {
        self.screens
            .iter()
            .map(|screen| screen.window.id())
            .collect()
    }

    /// Runs the interaction until the user picks a window or a region, or cancels.
    pub fn run(
        &self,
        gpu: &Gpu,
        renderers: &mut Renderers,
        session: &mut SelectionSession,
    ) -> Result<Outcome> {
        input::drain();
        let mut motion = HighlightMotion::new(session.highlight());
        let mut last_frame = Instant::now();
        loop {
            pump_messages();
            let mut changed = false;
            for event in input::drain() {
                if let Some(outcome) = apply(session, event) {
                    return Ok(outcome);
                }
                changed = true;
            }
            let now = Instant::now();
            motion.advance(now - last_frame);
            last_frame = now;
            if changed {
                motion.retarget(session.highlight());
            }
            if changed || motion.is_animating() {
                self.render(gpu, renderers, &motion)?;
            } else {
                // SAFETY: blocks this thread until a message arrives in its queue.
                unsafe { WaitMessage() }.context("WaitMessage")?;
            }
        }
    }

    fn render(&self, gpu: &Gpu, renderers: &mut Renderers, motion: &HighlightMotion) -> Result<()> {
        let shown = motion.shown();
        for screen in &self.screens {
            let chrome = chrome_for(&screen.monitor, shown);
            renderers.chrome.render(gpu, &screen.frozen, &chrome)?;
        }

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("overlay"),
            });
        let mut outputs = Vec::with_capacity(self.screens.len());
        for screen in &self.screens {
            let (wgpu::CurrentSurfaceTexture::Success(output)
            | wgpu::CurrentSurfaceTexture::Suboptimal(output)) =
                screen.surface.get_current_texture()
            else {
                return Err(OverlayError::SurfaceLost);
            };
            let view = output
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            renderers
                .frozen
                .draw(gpu, &mut encoder, &view, &screen.frozen, 0.0);
            outputs.push(output);
        }
        gpu.queue.submit([encoder.finish()]);
        for output in outputs {
            gpu.queue.present(output);
        }
        Ok(())
    }
}

fn apply(session: &mut SelectionSession, event: Input) -> Option<Outcome> {
    match event {
        Input::Moved(point) => session.pointer_moved(point, input::modifiers()),
        Input::Pressed(point) => session.pointer_pressed(point),
        Input::Released(point) => return session.pointer_released(point, input::modifiers()),
        Input::ModifiersChanged => {
            if let Some(point) = session.pointer() {
                session.pointer_moved(point, input::modifiers());
            }
        }
        Input::Confirm => return session.confirm(),
        Input::Cancel => return Some(Outcome::Cancelled),
    }
    None
}

fn pump_messages() {
    let mut message = MSG::default();
    // SAFETY: drains this thread's queue; the window procedure queues the inputs.
    unsafe {
        while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&raw const message);
            DispatchMessageW(&raw const message);
        }
    }
}

/// What one monitor shows for the current highlight, in that monitor's own pixels.
fn chrome_for(monitor: &Monitor, shown: Shown) -> Chrome {
    let (x, y) = (
        f64::from(monitor.bounds.left),
        f64::from(monitor.bounds.top),
    );
    let local = |[left, top, right, bottom]: [f64; 4]| {
        kurbo::Rect::new(left - x, top - y, right - x, bottom - y)
    };
    let highlight = match shown {
        Shown::None => ChromeHighlight::None,
        Shown::Window { edges, opacity } => ChromeHighlight::Window {
            frame: local(edges),
            #[expect(clippy::cast_possible_truncation, reason = "opacity is within 0..=1")]
            opacity: opacity as f32,
        },
        Shown::Region(region) => ChromeHighlight::Region {
            rect: local([region.left, region.top, region.right, region.bottom].map(f64::from)),
            label: format!("{} × {}", region.width(), region.height()),
        },
    };
    Chrome {
        width: monitor.bounds.width(),
        height: monitor.bounds.height(),
        scale: f64::from(monitor.scale()),
        dim: DIM,
        highlight,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_platform::{MonitorId, Rect, WindowInfo, WindowList};

    fn monitor(bounds: Rect, dpi: u32) -> Monitor {
        Monitor {
            id: MonitorId(1),
            device_name: r"\\.\DISPLAY2".into(),
            bounds,
            work_area: bounds,
            dpi,
            refresh_hz: 60.0,
            hdr_enabled: false,
            is_primary: false,
        }
    }

    #[test]
    fn chrome_is_expressed_in_the_monitor_own_pixels() {
        let left = monitor(Rect::new(-1920, 363, 0, 1443), 144);
        let chrome = chrome_for(&left, Shown::Region(Rect::new(-1000, 400, -600, 700)));
        assert_eq!((chrome.width, chrome.height), (1920, 1080));
        assert!((chrome.scale - 1.5).abs() < f64::EPSILON);
        assert_eq!(
            chrome.highlight,
            ChromeHighlight::Region {
                rect: kurbo::Rect::new(920.0, 37.0, 1320.0, 337.0),
                label: "400 × 300".into(),
            }
        );
    }

    #[test]
    fn window_highlights_and_plain_dim_carry_over() {
        let primary = monitor(Rect::new(0, 0, 2560, 1440), 96);
        let window = chrome_for(
            &primary,
            Shown::Window {
                edges: [10.0, 20.0, 30.0, 40.0],
                opacity: 0.5,
            },
        );
        assert_eq!(
            window.highlight,
            ChromeHighlight::Window {
                frame: kurbo::Rect::new(10.0, 20.0, 30.0, 40.0),
                opacity: 0.5,
            }
        );
        assert_eq!(
            chrome_for(&primary, Shown::None).highlight,
            ChromeHighlight::None
        );
        assert!((window.dim - DIM).abs() < f32::EPSILON);
    }

    #[test]
    fn inputs_drive_the_session_to_an_outcome() {
        let windows = WindowList::new(vec![WindowInfo {
            id: WindowId(7),
            title: String::new(),
            class_name: String::new(),
            process_id: 1,
            frame: Rect::new(0, 0, 100, 100),
        }]);
        let mut session = SelectionSession::new(windows, vec![Rect::new(0, 0, 1920, 1080)]);

        assert_eq!(apply(&mut session, Input::Moved(Point::new(50, 50))), None);
        assert_eq!(apply(&mut session, Input::ModifiersChanged), None);
        assert_eq!(
            apply(&mut session, Input::Confirm),
            Some(Outcome::Window {
                id: WindowId(7),
                frame: Rect::new(0, 0, 100, 100)
            })
        );
        assert_eq!(
            apply(&mut session, Input::Pressed(Point::new(200, 200))),
            None
        );
        assert_eq!(
            apply(&mut session, Input::Released(Point::new(300, 260))),
            Some(Outcome::Region(Rect::new(200, 200, 300, 260)))
        );
        assert_eq!(apply(&mut session, Input::Cancel), Some(Outcome::Cancelled));
    }
}
