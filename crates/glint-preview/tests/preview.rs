use std::path::Path;
use std::time::{Duration, Instant};

use glint_capture::Frame;
use glint_platform::{MonitorId, Rect};
use glint_preview::{Preview, PreviewAction};
use glint_render::{ChromeRenderer, Gpu};
use windows::Win32::Foundation::{LPARAM, RECT, WPARAM};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetWindowRect, IsWindowVisible, MSG, PM_REMOVE, PeekMessageW, SendMessageW,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
};

fn image() -> Frame {
    let (width, height) = (800, 450);
    Frame {
        monitor: MonitorId(1),
        bounds: Rect::new(0, 0, width as i32, height as i32),
        width,
        height,
        pixels: vec![200; (width * height * 4) as usize],
    }
}

fn pump(preview: &mut Preview, duration: Duration) -> Vec<PreviewAction> {
    let started = Instant::now();
    let mut actions = Vec::new();
    while started.elapsed() < duration {
        let mut message = MSG::default();
        // SAFETY: a plain message pump on the thread that owns the card.
        unsafe {
            while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&raw const message);
            }
        }
        actions.extend(preview.update());
        std::thread::sleep(Duration::from_millis(5));
    }
    actions
}

fn send(preview: &Preview, message: u32, x: f64, y: f64) {
    let lparam = LPARAM(((x as i16 as u16) as isize) | (((y as i16 as u16) as isize) << 16));
    // SAFETY: delivers a synthetic mouse message to the card's own window.
    unsafe { SendMessageW(preview.hwnd(), message, Some(WPARAM(0)), Some(lparam)) };
}

#[test]
fn card_slides_into_the_corner_and_opens_on_click() {
    // SAFETY: affects only this test thread.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let gpu = Gpu::new().expect("a DX12 adapter is available");
    let mut renderer = ChromeRenderer::new(&gpu).unwrap();
    let work_area = Rect::new(0, 0, 1600, 900);
    let path = Path::new(r"C:\shots\one.png");
    let mut preview = Preview::show(&gpu, &mut renderer, &image(), path, work_area, 1.0).unwrap();

    // SAFETY: queries the card's own window.
    assert!(unsafe { IsWindowVisible(preview.hwnd()) }.as_bool());
    assert_eq!(pump(&mut preview, Duration::from_millis(700)), []);
    let mut rect = RECT::default();
    // SAFETY: as above.
    unsafe { GetWindowRect(preview.hwnd(), &raw mut rect) }.unwrap();
    assert_eq!((rect.left, rect.top), preview.origin(), "came to rest");

    let card = preview.state().layout().card;
    let (x, y) = (card.center().x, card.center().y);
    send(&preview, WM_MOUSEMOVE, x, y);
    assert_eq!(pump(&mut preview, Duration::from_millis(50)), []);
    send(&preview, WM_LBUTTONDOWN, x, y);
    send(&preview, WM_LBUTTONUP, x, y);
    assert_eq!(
        pump(&mut preview, Duration::from_millis(50)),
        [PreviewAction::Open(path.to_owned())]
    );
    pump(&mut preview, Duration::from_millis(400));
    assert!(preview.is_finished());
}
