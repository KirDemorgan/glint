//! Captures a window of this process while it scrolls, through the real screen. The window is
//! scrolled directly: the tests never move the pointer or turn the wheel of whoever runs them.

use std::cell::Cell;

use glint_capture::Frame;
use glint_platform::{Monitor, Point, WindowId, enumerate_monitors};
use glint_render::{ChromeRenderer, Gpu};
use glint_scroll::{Outcome, Page, ScrollText, Target, record};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, InvalidateRect, PAINTSTRUCT,
    UpdateWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassExW, SW_SHOWNOACTIVATE,
    ShowWindow, WM_ERASEBKGND, WM_PAINT, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::w;

const WIDTH: i32 = 480;
const VIEW: i32 = 360;
const LENGTH: i32 = 1500;
const HEADER: i32 = 40;
const PACE: i32 = 50;
const HEADER_COLOR: u32 = 0x0040_80C0;

thread_local! {
    static OFFSET: Cell<i32> = const { Cell::new(0) };
}

/// The color of the mark in this row and column of the page, as `0x00BBGGRR`.
fn mark(row: i32, column: i32) -> u32 {
    let seed =
        (row as u64 * 104_729 + column as u64 * 7919 + 13).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    ((seed ^ (seed >> 31)).wrapping_mul(0xBF58_476D_1CE4_E5B9) >> 40) as u32
}

unsafe extern "system" fn paint(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut info = PAINTSTRUCT::default();
            // SAFETY: standard painting; every brush is deleted after use.
            unsafe {
                let dc = BeginPaint(hwnd, &raw mut info);
                let block = |rect: RECT, color: u32| {
                    let brush = CreateSolidBrush(COLORREF(color));
                    FillRect(dc, &raw const rect, brush);
                    let _ = DeleteObject(brush.into());
                };
                let offset = OFFSET.get();
                for row in offset / 10..=(offset + VIEW) / 10 {
                    for column in 0..WIDTH / 40 {
                        let (left, top) = (column * 40, HEADER + row * 10 - offset);
                        let rect = RECT {
                            left,
                            top,
                            right: left + 40,
                            bottom: top + 10,
                        };
                        block(rect, mark(row, column));
                    }
                }
                let header = RECT {
                    left: 0,
                    top: 0,
                    right: WIDTH,
                    bottom: HEADER,
                };
                block(header, HEADER_COLOR);
                let _ = EndPaint(hwnd, &raw const info);
            }
            LRESULT(0)
        }
        // SAFETY: default handling for everything else.
        _ => unsafe { DefWindowProcW(hwnd, message, w, l) },
    }
}

struct Window {
    hwnd: HWND,
    target: Target,
}

impl Window {
    fn open(monitors: &[Monitor]) -> Self {
        // SAFETY: a plain topmost popup that never takes the focus.
        let hwnd = unsafe {
            let instance = GetModuleHandleW(None).unwrap();
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(paint),
                hInstance: instance.into(),
                lpszClassName: w!("GlintScrollTest"),
                ..WNDCLASSEXW::default()
            };
            RegisterClassExW(&raw const class);
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class.lpszClassName,
                w!("Glint scroll test"),
                WS_POPUP,
                60,
                60,
                WIDTH,
                VIEW,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .unwrap();
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let _ = UpdateWindow(hwnd);
            hwnd
        };
        let window = WindowId(hwnd.0 as isize);
        let target = Target::in_window(window, Point::new(200, 200), monitors).unwrap();
        Self { hwnd, target }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: created by this thread.
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

impl Page for Window {
    fn capture(&mut self) -> Option<Frame> {
        self.target.capture()
    }

    fn scroll(&mut self, notches: i32) {
        let last = LENGTH - (VIEW - HEADER);
        OFFSET.set((OFFSET.get() + notches * PACE).clamp(0, last));
        // SAFETY: repaints this window and waits until it is on screen.
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
            let _ = UpdateWindow(self.hwnd);
            let _ = DwmFlush();
        }
    }

    fn is_reachable(&self) -> bool {
        true
    }
}

#[test]
fn a_window_is_captured_to_its_end() {
    // SAFETY: called once before any window is made.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let monitors = enumerate_monitors().unwrap();
    let gpu = Gpu::new().unwrap();
    let mut renderer = ChromeRenderer::new(&gpu).unwrap();
    let mut window = Window::open(&monitors);
    let target = window.target;
    assert_eq!(
        (target.area.width(), target.area.height()),
        (WIDTH as u32, VIEW as u32)
    );
    assert_eq!(target.window, WindowId(window.hwnd.0 as isize));
    let monitor = monitors.iter().find(|m| m.id == target.monitor).unwrap();

    let outcome = record(
        &gpu,
        &mut renderer,
        &target,
        &mut window,
        monitor,
        &ScrollText::ENGLISH,
    )
    .unwrap();

    let Outcome::Image(image) = outcome else {
        panic!("cancelled");
    };
    assert_eq!(
        (image.width, image.height),
        (WIDTH as u32, (HEADER + LENGTH) as u32)
    );
    let color = |x: i32, y: i32| {
        let [b, g, r, _] = image.pixel(x as u32, y as u32).unwrap();
        u32::from(b) << 16 | u32::from(g) << 8 | u32::from(r)
    };
    assert_eq!(color(5, 5), HEADER_COLOR);
    for row in 0..LENGTH / 10 {
        for column in 0..WIDTH / 40 {
            assert_eq!(
                color(column * 40 + 20, HEADER + row * 10 + 5),
                mark(row, column),
                "at row {row}, column {column}; the panel and the ring must not be captured"
            );
        }
    }
}
