use glint_platform::{Point, enumerate_monitors};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

fn per_monitor_dpi() {
    // SAFETY: affects only this test process; a second call returns an error that is ignored.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

#[test]
fn desktop_has_exactly_one_primary_monitor_at_origin() {
    per_monitor_dpi();
    let monitors = enumerate_monitors().expect("monitors are enumerable");

    let primaries: Vec<_> = monitors.iter().filter(|m| m.is_primary).collect();
    assert_eq!(primaries.len(), 1, "{monitors:#?}");
    assert_eq!(primaries[0].bounds.origin(), Point::new(0, 0));
}

#[test]
fn every_monitor_reports_usable_geometry_scale_and_rate() {
    per_monitor_dpi();
    for monitor in enumerate_monitors().expect("monitors are enumerable") {
        assert!(!monitor.bounds.is_empty(), "{monitor:?}");
        assert!(
            monitor.bounds.intersection(monitor.work_area) == Some(monitor.work_area),
            "work area lies inside the monitor: {monitor:?}"
        );
        assert!(monitor.dpi >= 96, "{monitor:?}");
        assert!(monitor.refresh_hz > 0.0, "{monitor:?}");
        assert!(
            monitor.device_name.starts_with(r"\\.\DISPLAY"),
            "{monitor:?}"
        );
    }
}

#[test]
fn monitors_do_not_overlap() {
    per_monitor_dpi();
    let monitors = enumerate_monitors().expect("monitors are enumerable");
    for (i, a) in monitors.iter().enumerate() {
        for b in &monitors[i + 1..] {
            assert_eq!(
                a.bounds.intersection(b.bounds),
                None,
                "{a:?} overlaps {b:?}"
            );
        }
    }
}
