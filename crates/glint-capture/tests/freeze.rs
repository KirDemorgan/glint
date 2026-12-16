use glint_capture::freeze_monitors;
use glint_platform::enumerate_monitors;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

fn per_monitor_dpi() {
    // SAFETY: affects only this test process; a repeated call fails harmlessly.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

#[test]
fn every_monitor_is_captured_upright_at_native_size() {
    per_monitor_dpi();
    let monitors = enumerate_monitors().unwrap();
    let frames = freeze_monitors(&monitors).unwrap();

    assert_eq!(frames.len(), monitors.len());
    for (monitor, frame) in monitors.iter().zip(&frames) {
        assert_eq!(frame.monitor, monitor.id);
        assert_eq!(frame.bounds, monitor.bounds);
        assert_eq!(
            (frame.width, frame.height),
            (monitor.bounds.width(), monitor.bounds.height()),
            "{} is not upright",
            monitor.device_name
        );
        assert_eq!(frame.pixels.len(), frame.stride() * frame.height as usize);
    }
}

#[test]
fn captured_frames_hold_desktop_content() {
    per_monitor_dpi();
    let frames = freeze_monitors(&enumerate_monitors().unwrap()).unwrap();
    for frame in frames {
        let first = frame.pixel(0, 0).unwrap();
        let varied = frame
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| *pixel != first);
        assert!(varied, "frame for {:?} is a flat color", frame.bounds);
        assert!(
            frame
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 255)
        );
    }
}

#[test]
fn a_region_spanning_two_monitors_crops_from_each() {
    per_monitor_dpi();
    let monitors = enumerate_monitors().unwrap();
    let frames = freeze_monitors(&monitors).unwrap();
    let desktop = monitors
        .iter()
        .map(|m| m.bounds)
        .reduce(glint_platform::Rect::union)
        .unwrap();

    let crops: Vec<_> = frames.iter().filter_map(|f| f.crop(desktop)).collect();
    assert_eq!(crops.len(), frames.len());
    let cropped_pixels: u64 = crops
        .iter()
        .map(|c| u64::from(c.width) * u64::from(c.height))
        .sum();
    let monitor_pixels: u64 = monitors
        .iter()
        .map(|m| u64::from(m.bounds.width()) * u64::from(m.bounds.height()))
        .sum();
    assert_eq!(cropped_pixels, monitor_pixels);
}
