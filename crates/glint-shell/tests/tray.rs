use glint_shell::{HostWindow, Icon, TrayIcon};

#[test]
fn tray_icon_is_added_restored_and_removed() {
    let window = HostWindow::create().unwrap();
    let icon = Icon::app(Icon::tray_size()).unwrap();
    let tray = TrayIcon::add(&window, &icon, "Glint test").unwrap();
    tray.show().unwrap();
    drop(tray);
    let again = TrayIcon::add(&window, &icon, &"x".repeat(300)).unwrap();
    drop(again);
}

#[test]
fn host_windows_are_independent_and_start_with_no_events() {
    let first = HostWindow::create().unwrap();
    let second = HostWindow::create().unwrap();
    assert_ne!(first.hwnd(), second.hwnd());
    assert_eq!(HostWindow::drain_events(), []);
}
