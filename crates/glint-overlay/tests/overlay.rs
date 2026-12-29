use glint_capture::freeze_monitors;
use glint_overlay::{Outcome, Overlay, OverlayError, Renderers, SelectionSession};
use glint_platform::{Point, Rect, enumerate_monitors, snapshot_windows};
use glint_render::{CaptureMode, Gpu};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_3, VK_4, VK_ESCAPE, VK_RETURN};
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONUP,
};

fn per_monitor_dpi() {
    // SAFETY: affects only this test process; a repeated call fails harmlessly.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

fn post(hwnd: HWND, message: u32, wparam: usize, client: (i32, i32)) {
    let lparam = ((client.1 & 0xFFFF) << 16) | (client.0 & 0xFFFF);
    // SAFETY: the window belongs to this thread and outlives the call.
    unsafe { PostMessageW(Some(hwnd), message, WPARAM(wparam), LPARAM(lparam as isize)) }.unwrap();
}

/// Opens real windows on the desktop, so everything runs in one test on one thread.
#[test]
fn overlay_covers_every_monitor_and_turns_input_into_outcomes() {
    per_monitor_dpi();
    let monitors = enumerate_monitors().unwrap();
    let frames = freeze_monitors(&monitors).unwrap();
    let gpu = Gpu::new().unwrap();
    let mut renderers = Renderers::new(&gpu).unwrap();
    let bounds: Vec<Rect> = monitors.iter().map(|m| m.bounds).collect();
    let windows = snapshot_windows(Some(std::process::id())).unwrap();
    let mut session = SelectionSession::new(windows, bounds);

    let mismatch = Overlay::open(&gpu, &mut renderers, &monitors, &frames[1..], &session);
    assert!(matches!(
        mismatch,
        Err(OverlayError::FrameCountMismatch { .. })
    ));

    let mut overlay = Overlay::open(&gpu, &mut renderers, &monitors, &frames, &session).unwrap();
    let ids = overlay.window_ids();
    overlay.focus_at(Point::new(i32::MIN, i32::MIN));

    let on_screen = snapshot_windows(None).unwrap();
    for (monitor, id) in monitors.iter().zip(&ids) {
        let info = on_screen.get(*id).expect("overlay window is visible");
        assert_eq!(info.frame, monitor.bounds, "{}", monitor.device_name);
        let center = Point::new(
            monitor.bounds.left + monitor.bounds.width() as i32 / 2,
            monitor.bounds.top + monitor.bounds.height() as i32 / 2,
        );
        assert_eq!(on_screen.topmost_at(center).map(|w| w.id), Some(*id));
    }

    let first = ids[0].hwnd();
    let origin = monitors[0].bounds.origin();

    post(first, WM_KEYDOWN, usize::from(VK_ESCAPE.0), (0, 0));
    assert_eq!(
        overlay.run(&gpu, &mut renderers, &mut session).unwrap(),
        Outcome::Cancelled
    );

    post(first, WM_RBUTTONUP, 0, (10, 10));
    assert_eq!(
        overlay.run(&gpu, &mut renderers, &mut session).unwrap(),
        Outcome::Cancelled
    );

    post(first, WM_LBUTTONDOWN, 0, (100, 120));
    post(first, WM_MOUSEMOVE, 0, (180, 160));
    post(first, WM_MOUSEMOVE, 0, (300, 250));
    post(first, WM_LBUTTONUP, 0, (300, 250));
    assert_eq!(
        overlay.run(&gpu, &mut renderers, &mut session).unwrap(),
        Outcome::Region(Rect::new(100, 120, 300, 250).translated(origin.x, origin.y))
    );

    assert_eq!(overlay.mode(), CaptureMode::Screenshot);
    post(first, WM_KEYDOWN, usize::from(VK_3.0), (0, 0));
    post(first, WM_LBUTTONDOWN, 0, (400, 400));
    post(first, WM_MOUSEMOVE, 0, (500, 480));
    post(first, WM_KEYDOWN, usize::from(VK_RETURN.0), (0, 0));
    assert_eq!(
        overlay.run(&gpu, &mut renderers, &mut session).unwrap(),
        Outcome::Region(Rect::new(400, 400, 500, 480).translated(origin.x, origin.y))
    );
    assert_eq!(overlay.mode(), CaptureMode::Text);

    post(first, WM_KEYDOWN, usize::from(VK_4.0), (0, 0));
    post(first, WM_LBUTTONDOWN, 0, (60, 70));
    post(first, WM_LBUTTONUP, 0, (60, 70));
    assert_eq!(
        overlay.run(&gpu, &mut renderers, &mut session).unwrap(),
        Outcome::Pixel(Point::new(60 + origin.x, 70 + origin.y))
    );

    drop(overlay);
    let after = snapshot_windows(None).unwrap();
    assert!(ids.iter().all(|id| after.get(*id).is_none()));
}
