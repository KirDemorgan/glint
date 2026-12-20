//! Queries about the Windows desktop: monitors, their scale and refresh rate, and top-level windows.
//!
//! All coordinates are physical pixels in virtual-desktop space, which requires the process to be
//! per-monitor DPI aware (v2) before any query runs.

mod accent;
mod display_config;
mod focus;
mod geometry;
mod language;
mod monitor;
mod window;

pub use accent::accent_color;
pub use focus::bring_to_front;
pub use geometry::{Point, Rect, Size};
pub use language::Language;
pub use monitor::{Monitor, MonitorId, enumerate_monitors};
pub use window::{WindowId, WindowInfo, WindowList, snapshot_windows};

/// Errors returned by platform queries.
#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    #[error("Windows API call `{call}` failed")]
    Win32 {
        call: &'static str,
        #[source]
        source: windows::core::Error,
    },
    #[error("no monitors are attached to the desktop")]
    NoMonitors,
}

pub type Result<T> = std::result::Result<T, PlatformError>;

pub(crate) trait Win32Context<T> {
    fn context(self, call: &'static str) -> Result<T>;
}

impl<T> Win32Context<T> for windows::core::Result<T> {
    fn context(self, call: &'static str) -> Result<T> {
        self.map_err(|source| PlatformError::Win32 { call, source })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win32_failure_names_the_call() {
        let failed: windows::core::Result<()> = Err(windows::core::Error::from_hresult(
            windows::Win32::Foundation::E_INVALIDARG,
        ));
        let error = failed.context("GetDpiForMonitor").unwrap_err();
        assert_eq!(
            error.to_string(),
            "Windows API call `GetDpiForMonitor` failed"
        );
        assert!(std::error::Error::source(&error).is_some());
    }

    #[test]
    fn success_passes_through() {
        assert_eq!(Ok::<_, windows::core::Error>(7).context("x").unwrap(), 7);
    }
}
