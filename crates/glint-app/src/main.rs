#![windows_subsystem = "windows"]

use tracing_subscriber::EnvFilter;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

fn main() {
    init_logging();
    enable_per_monitor_dpi();
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "glint started");
}

fn init_logging() {
    let filter = EnvFilter::try_from_env("GLINT_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
}

fn enable_per_monitor_dpi() {
    // SAFETY: called once at startup before any window is created.
    if let Err(error) =
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }
    {
        tracing::warn!(%error, "per-monitor DPI awareness was already set");
    }
}
