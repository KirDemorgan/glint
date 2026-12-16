use glint_capture::freeze_monitors;
use glint_overlay::{Overlay, OverlayError};
use glint_platform::{Point, enumerate_monitors, snapshot_windows};
use glint_render::{FrozenFrameRenderer, Gpu};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_KEYDOWN, WM_PAINT, WM_RBUTTONUP};

fn per_monitor_dpi() {
    // SAFETY: affects only this test process; a repeated call fails harmlessly.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

/// Opening real windows on the desktop, so everything runs in one test on one thread.
#[test]
fn overlay_covers_every_monitor_on_top_and_closes_cleanly() {
    per_monitor_dpi();
    let monitors = enumerate_monitors().unwrap();
    let frames = freeze_monitors(&monitors).unwrap();
    let gpu = Gpu::new().unwrap();
    let renderer = FrozenFrameRenderer::new(&gpu);

    let mismatch = Overlay::open(&gpu, &renderer, &monitors, &frames[..frames.len() - 1]);
    assert!(matches!(
        mismatch,
        Err(OverlayError::FrameCountMismatch { .. })
    ));

    let overlay = Overlay::open(&gpu, &renderer, &monitors, &frames).unwrap();
    let ids = overlay.window_ids();
    assert_eq!(ids.len(), monitors.len());
    overlay.focus_at(Point::new(i32::MIN, i32::MIN));

    let windows = snapshot_windows(None).unwrap();
    for (monitor, id) in monitors.iter().zip(&ids) {
        let info = windows.get(*id).expect("overlay window is visible");
        assert_eq!(info.frame, monitor.bounds, "{}", monitor.device_name);
        let center = Point::new(
            monitor.bounds.left + monitor.bounds.width() as i32 / 2,
            monitor.bounds.top + monitor.bounds.height() as i32 / 2,
        );
        assert_eq!(windows.topmost_at(center).map(|w| w.id), Some(*id));
    }

    dismiss_with(&overlay, WM_KEYDOWN, WPARAM(usize::from(VK_ESCAPE.0)));
    dismiss_with(&overlay, WM_RBUTTONUP, WPARAM(0));

    drop(overlay);
    let after = snapshot_windows(None).unwrap();
    assert!(ids.iter().all(|id| after.get(*id).is_none()));
}

/// Posts `message` to the first overlay window and waits for the overlay to end its message loop.
fn dismiss_with(overlay: &Overlay, message: u32, wparam: WPARAM) {
    let hwnd = overlay.window_ids()[0].hwnd();
    // SAFETY: the window belongs to this thread and outlives the call.
    unsafe {
        PostMessageW(Some(hwnd), WM_PAINT, WPARAM(0), LPARAM(0)).unwrap();
        PostMessageW(Some(hwnd), message, wparam, LPARAM(0)).unwrap();
    }
    overlay.run_until_dismissed();
}
