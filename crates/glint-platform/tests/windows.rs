use glint_platform::{Point, Rect, WindowId, snapshot_windows};
use windows::Win32::Foundation::COLORREF;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, LWA_ALPHA, SW_MINIMIZE, SetLayeredWindowAttributes, ShowWindow,
    WINDOW_EX_STYLE, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP, WS_VISIBLE,
};
use windows::core::w;

fn per_monitor_dpi() {
    // SAFETY: affects only this test process; a repeated call fails harmlessly.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

/// A borderless topmost popup that is destroyed when dropped.
struct TestWindow(windows::Win32::Foundation::HWND);

impl TestWindow {
    fn open(frame: Rect, extra_style: WINDOW_EX_STYLE) -> Self {
        // SAFETY: STATIC is a system class; the window is destroyed in Drop on this thread.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | extra_style,
                w!("STATIC"),
                w!("glint test window"),
                WS_POPUP | WS_VISIBLE,
                frame.left,
                frame.top,
                frame.width() as i32,
                frame.height() as i32,
                None,
                None,
                None,
                None,
            )
        }
        .expect("test window is created");
        Self(hwnd)
    }

    fn id(&self) -> WindowId {
        WindowId(self.0.0 as isize)
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        // SAFETY: destroys the window created in `open` on the same thread.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

fn primary_point_inside(offset: i32) -> Rect {
    Rect::new(offset, offset, offset + 240, offset + 160)
}

#[test]
fn a_new_topmost_window_is_listed_with_its_frame_and_hit_first() {
    per_monitor_dpi();
    let frame = primary_point_inside(200);
    let window = TestWindow::open(frame, WINDOW_EX_STYLE(0));

    let list = snapshot_windows(None).unwrap();
    let info = list.get(window.id()).expect("test window is listed");
    assert_eq!(info.frame, frame);
    assert_eq!(info.title, "glint test window");
    assert_eq!(info.class_name, "Static");
    assert_eq!(info.process_id, std::process::id());
    assert_eq!(
        list.topmost_at(Point::new(frame.left + 10, frame.top + 10))
            .map(|w| w.id),
        Some(window.id())
    );
}

#[test]
fn own_process_windows_can_be_excluded() {
    per_monitor_dpi();
    let window = TestWindow::open(primary_point_inside(260), WINDOW_EX_STYLE(0));
    let list = snapshot_windows(Some(std::process::id())).unwrap();
    assert_eq!(list.get(window.id()), None);
    assert!(list.iter().all(|w| w.process_id != std::process::id()));
}

#[test]
fn click_through_and_minimized_windows_are_skipped() {
    per_monitor_dpi();
    let overlay = TestWindow::open(primary_point_inside(320), WS_EX_TRANSPARENT);
    let minimized = TestWindow::open(primary_point_inside(380), WINDOW_EX_STYLE(0));
    // SAFETY: valid window created above.
    let _ = unsafe { ShowWindow(minimized.0, SW_MINIMIZE) };

    let list = snapshot_windows(None).unwrap();
    assert_eq!(list.get(overlay.id()), None);
    assert_eq!(list.get(minimized.id()), None);
}

#[test]
fn desktop_snapshot_contains_the_taskbar_and_no_empty_frames() {
    per_monitor_dpi();
    let list = snapshot_windows(None).unwrap();
    assert!(
        list.iter().any(|w| w.class_name == "Shell_TrayWnd"),
        "taskbar missing from {:#?}",
        list.iter().map(|w| &w.class_name).collect::<Vec<_>>()
    );
    assert!(list.iter().all(|w| !w.frame.is_empty()));
    assert!(list.iter().all(|w| w.class_name != "Progman"));
}

#[test]
fn fully_transparent_layered_windows_are_skipped() {
    per_monitor_dpi();
    let faded = TestWindow::open(primary_point_inside(440), WS_EX_LAYERED);
    let dimmed = TestWindow::open(primary_point_inside(500), WS_EX_LAYERED);
    // SAFETY: valid layered windows created above.
    unsafe {
        SetLayeredWindowAttributes(faded.0, COLORREF(0), 0, LWA_ALPHA).unwrap();
        SetLayeredWindowAttributes(dimmed.0, COLORREF(0), 40, LWA_ALPHA).unwrap();
    }

    let list = snapshot_windows(None).unwrap();
    assert_eq!(list.get(faded.id()), None);
    assert!(list.get(dimmed.id()).is_some());
}
