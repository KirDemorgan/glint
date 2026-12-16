use std::path::PathBuf;
use std::time::Instant;

use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // SAFETY: called once before any monitor query.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let out_dir = std::env::args()
        .nth(1)
        .map_or_else(std::env::temp_dir, PathBuf::from);

    let monitors = glint_platform::enumerate_monitors()?;
    let started = Instant::now();
    let frames = glint_capture::freeze_monitors(&monitors)?;
    println!("froze {} monitors in {:?}", frames.len(), started.elapsed());

    for (monitor, frame) in monitors.iter().zip(frames) {
        let rgba: Vec<u8> = frame
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[2], p[1], p[0], p[3]])
            .collect();
        let name = monitor
            .device_name
            .trim_start_matches(r"\\.\")
            .to_lowercase();
        let path = out_dir.join(format!("{name}.png"));
        image::save_buffer(
            &path,
            &rgba,
            frame.width,
            frame.height,
            image::ColorType::Rgba8,
        )?;
        println!("{}", path.display());
    }
    Ok(())
}
