use glint_platform::enumerate_monitors;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

fn main() -> Result<(), glint_platform::PlatformError> {
    // SAFETY: called once before any window or monitor query.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    for monitor in enumerate_monitors()? {
        println!(
            "{name:<14} {w}x{h} at ({x}, {y})  {scale:.0}%  {hz:.3} Hz  HDR {hdr}{primary}",
            name = monitor.device_name,
            w = monitor.bounds.width(),
            h = monitor.bounds.height(),
            x = monitor.bounds.left,
            y = monitor.bounds.top,
            scale = monitor.scale() * 100.0,
            hz = monitor.refresh_hz,
            hdr = if monitor.hdr_enabled { "on" } else { "off" },
            primary = if monitor.is_primary { "  primary" } else { "" },
        );
    }
    Ok(())
}
