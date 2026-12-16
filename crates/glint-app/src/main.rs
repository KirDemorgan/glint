#![windows_subsystem = "windows"]

use std::time::Instant;

use glint_overlay::Overlay;
use glint_platform::Point;
use glint_render::{FrozenFrameRenderer, Gpu};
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
    let renderer = FrozenFrameRenderer::new(&gpu);
    if let Err(error) = capture(&gpu, &renderer) {
        tracing::error!(%error, "capture failed");
    }
}

fn capture(gpu: &Gpu, renderer: &FrozenFrameRenderer) -> Result<(), AppError> {
    let started = Instant::now();
    let monitors = glint_platform::enumerate_monitors()?;
    let frames = glint_capture::freeze_monitors(&monitors)?;
    let overlay = Overlay::open(gpu, renderer, &monitors, &frames)?;
    overlay.focus_at(cursor_position());
    tracing::info!(elapsed = ?started.elapsed(), "overlay shown");
    overlay.run_until_dismissed();
    Ok(())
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
