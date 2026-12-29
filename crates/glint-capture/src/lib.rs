//! Screen capture for Glint.
//!
//! [`freeze_monitors`] takes a still image of every monitor at once. The images exclude the
//! mouse cursor and are upright regardless of how each display is rotated.

mod frame;
mod gdi;
mod window;

pub use frame::{Frame, compose};
pub use gdi::{capture_region, freeze_monitors};
pub use window::capture_window;

/// Errors returned by capture backends.
#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("Windows API call `{call}` failed")]
    Win32 {
        call: &'static str,
        #[source]
        source: windows::core::Error,
    },
    #[error("the compositor delivered no frame of the window")]
    NoFrame,
}

pub type Result<T> = std::result::Result<T, CaptureError>;

pub(crate) trait Win32Context<T> {
    fn context(self, call: &'static str) -> Result<T>;
}

impl<T> Win32Context<T> for windows::core::Result<T> {
    fn context(self, call: &'static str) -> Result<T> {
        self.map_err(|source| CaptureError::Win32 { call, source })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win32_failure_names_the_call() {
        let failed: windows::core::Result<()> = Err(windows::core::Error::from_hresult(
            windows::Win32::Foundation::E_ACCESSDENIED,
        ));
        let error = failed.context("BitBlt").unwrap_err();
        assert_eq!(error.to_string(), "Windows API call `BitBlt` failed");
        assert!(std::error::Error::source(&error).is_some());
    }
}
