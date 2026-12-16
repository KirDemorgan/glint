#![windows_subsystem = "windows"]

use std::time::Instant;

use glint_capture::Frame;
use glint_overlay::{Outcome, Overlay, Renderers, SelectionSession};
use glint_platform::{Point, Rect};
use glint_render::Gpu;
use tracing_subscriber::EnvFilter;
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

#[derive(Debug, thiserror::Error)]
enum AppError {
    #[error(transparent)]
    Platform(#[from] glint_platform::PlatformError),
    #[error(transparent)]
    Capture(#[from] glint_capture::CaptureError),
    #[error(transparent)]
    Render(#[from] glint_render::RenderError),
    #[error(transparent)]
    Overlay(#[from] glint_overlay::OverlayError),
    #[error(transparent)]
    Output(#[from] glint_output::OutputError),
}

fn main() {
    init_logging();
    enable_per_monitor_dpi();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "glint started");

    let gpu = match Gpu::new() {
        Ok(gpu) => gpu,
        Err(error) => {
            tracing::error!(%error, "GPU initialisation failed");
            return;
        }
    };
    let mut renderers = match Renderers::new(&gpu) {
        Ok(renderers) => renderers,
        Err(error) => {
            tracing::error!(%error, "overlay renderer initialisation failed");
            return;
        }
    };
    match capture(&gpu, &mut renderers) {
        Ok(Some(image)) => {
            if let Err(error) = deliver(&image) {
                tracing::error!(%error, "could not hand over the screenshot");
            }
        }
        Ok(None) => tracing::info!("capture cancelled"),
        Err(error) => tracing::error!(%error, "capture failed"),
    }
}

/// Copies the screenshot to the clipboard and saves it to the Screenshots folder.
fn deliver(image: &Frame) -> Result<(), AppError> {
    let started = Instant::now();
    glint_output::copy_image(image)?;
    let copied = started.elapsed();
    let folder = glint_output::screenshots_folder()?;
    let path = glint_output::save_png(image, &folder, glint_output::Timestamp::now())?;
    tracing::info!(
        path = %path.display(),
        width = image.width,
        height = image.height,
        ?copied,
        total = ?started.elapsed(),
        "screenshot copied and saved"
    );
    Ok(())
}

/// The pixels the user picked, cut from the frozen frames and trimmed to the desktop.
fn picked_image(outcome: Outcome, frames: &[Frame]) -> Option<Frame> {
    let region = match outcome {
        Outcome::Region(region) | Outcome::Window { frame: region, .. } => region,
        Outcome::Cancelled => return None,
    };
    let desktop = frames
        .iter()
        .map(|frame| frame.bounds)
        .reduce(Rect::union)?;
    glint_capture::compose(frames, region.intersection(desktop)?)
}

fn capture(gpu: &Gpu, renderers: &mut Renderers) -> Result<Option<Frame>, AppError> {
    let started = Instant::now();
    let monitors = glint_platform::enumerate_monitors()?;
    let frames = glint_capture::freeze_monitors(&monitors)?;
    let windows = glint_platform::snapshot_windows(Some(std::process::id()))?;
    let cursor = cursor_position();

    let bounds = monitors.iter().map(|monitor| monitor.bounds).collect();
    let mut session = SelectionSession::new(windows, bounds);
    session.pointer_moved(cursor, glint_overlay::DragModifiers::default());
    let mut overlay = Overlay::open(gpu, renderers, &monitors, &frames, &session)?;
    overlay.focus_at(cursor);
    tracing::info!(elapsed = ?started.elapsed(), "overlay shown");
    let outcome = overlay.run(gpu, renderers, &mut session)?;
    drop(overlay);
    tracing::info!(?outcome, "selection made");
    Ok(picked_image(outcome, &frames))
}

fn cursor_position() -> Point {
    let mut point = POINT::default();
    // SAFETY: `point` is a live out-parameter.
    if let Err(error) = unsafe { GetCursorPos(&raw mut point) } {
        tracing::warn!(%error, "cursor position unavailable");
    }
    Point::new(point.x, point.y)
}

fn init_logging() {
    let filter = EnvFilter::try_from_env("GLINT_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}

fn enable_per_monitor_dpi() {
    // SAFETY: called once at startup before any window exists.
    if let Err(error) =
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }
    {
        tracing::warn!(%error, "per-monitor DPI awareness was already set");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_platform::{MonitorId, WindowId};

    fn frame(bounds: Rect) -> Frame {
        let pixels = vec![255; (bounds.width() * bounds.height() * 4) as usize];
        Frame {
            monitor: MonitorId(1),
            bounds,
            width: bounds.width(),
            height: bounds.height(),
            pixels,
        }
    }

    #[test]
    fn picked_image_follows_the_outcome_and_trims_off_screen_parts() {
        let frames = [frame(Rect::new(0, 0, 100, 80))];
        let region = picked_image(Outcome::Region(Rect::new(10, 10, 40, 30)), &frames).unwrap();
        assert_eq!((region.width, region.height), (30, 20));

        let window = Outcome::Window {
            id: WindowId(1),
            frame: Rect::new(-20, 50, 60, 120),
        };
        let image = picked_image(window, &frames).unwrap();
        assert_eq!(image.bounds, Rect::new(0, 50, 60, 80));

        assert_eq!(picked_image(Outcome::Cancelled, &frames), None);
        assert_eq!(
            picked_image(Outcome::Region(Rect::new(200, 200, 210, 210)), &frames),
            None
        );
        assert_eq!(
            picked_image(Outcome::Region(Rect::new(0, 0, 5, 5)), &[]),
            None
        );
    }
}
