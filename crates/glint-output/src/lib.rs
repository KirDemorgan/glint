//! Where finished captures go: the clipboard and the Screenshots folder.

mod clipboard;
mod encode;
mod save;

pub use clipboard::{copy_image, copy_text};
pub use encode::{dib_v5, encode_png};
pub use save::{Timestamp, file_name, replace_png, save_png, screenshots_folder};

#[derive(Debug, thiserror::Error)]
pub enum OutputError {
    #[error("Windows API call `{call}` failed")]
    Win32 {
        call: &'static str,
        #[source]
        source: windows::core::Error,
    },
    #[error("cannot encode the PNG")]
    Encode(#[from] image::ImageError),
    #[error("cannot write the screenshot")]
    Io(#[from] std::io::Error),
    #[error("the clipboard stayed busy")]
    ClipboardBusy,
}

pub type Result<T> = std::result::Result<T, OutputError>;

pub(crate) trait Win32Context<T> {
    fn context(self, call: &'static str) -> Result<T>;
}

impl<T> Win32Context<T> for windows::core::Result<T> {
    fn context(self, call: &'static str) -> Result<T> {
        self.map_err(|source| OutputError::Win32 { call, source })
    }
}
