use glint_platform::snapshot_windows;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

fn main() -> Result<(), glint_platform::PlatformError> {
    // SAFETY: called once before any window query.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    for window in snapshot_windows(Some(std::process::id()))?.iter() {
        let f = window.frame;
        println!(
            "{:>6} {:>5}x{:<5} at ({}, {})  {:<28} {}",
            window.process_id,
            f.width(),
            f.height(),
            f.left,
            f.top,
            window.class_name,
            window.title
        );
    }
    Ok(())
}
