//! Reads QR codes in a capture, and its text with the recognizers built into Windows. Nothing
//! leaves the computer.

mod codes;
mod merge;
mod reading;
mod recognize;

pub use reading::{Reading, read};
pub use recognize::recognize;

#[derive(Debug, thiserror::Error)]
pub enum OcrError {
    #[error("Windows API call `{call}` failed")]
    WinRt {
        call: &'static str,
        #[source]
        source: windows::core::Error,
    },
    #[error("Windows has no text recognition language installed")]
    NoLanguage,
    #[error("text recognition stopped unexpectedly")]
    Stopped,
}

pub type Result<T> = std::result::Result<T, OcrError>;

pub(crate) trait WinRtContext<T> {
    fn context(self, call: &'static str) -> Result<T>;
}

impl<T> WinRtContext<T> for windows::core::Result<T> {
    fn context(self, call: &'static str) -> Result<T> {
        self.map_err(|source| OcrError::WinRt { call, source })
    }
}
