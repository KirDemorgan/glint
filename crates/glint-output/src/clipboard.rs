use std::thread;
use std::time::Duration;

use glint_capture::Frame;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::core::w;

use crate::{OutputError, Result, Win32Context, dib_v5, encode_png};

const CF_DIBV5: u32 = 17;
/// Another app may hold the clipboard briefly; this is how long to keep asking.
const OPEN_ATTEMPTS: u32 = 20;
const OPEN_RETRY: Duration = Duration::from_millis(10);

/// Puts the image on the clipboard twice over: as `CF_DIBV5`, which every Windows app reads
/// (and from which Windows derives `CF_DIB` and `CF_BITMAP`), and as `PNG`, which browsers and
/// design tools prefer because it keeps transparency exact.
pub fn copy_image(image: &Frame) -> Result<()> {
    let dib = dib_v5(image);
    let png = encode_png(image)?;
    // SAFETY: registers a format name; the returned id is process-independent.
    let png_format = unsafe { RegisterClipboardFormatW(w!("PNG")) };

    let _clipboard = OpenedClipboard::open()?;
    // SAFETY: this thread holds the clipboard open.
    unsafe { EmptyClipboard() }.context("EmptyClipboard")?;
    set_data(CF_DIBV5, &dib)?;
    if png_format != 0 {
        set_data(png_format, &png)?;
    }
    Ok(())
}

/// Puts plain text on the clipboard.
pub fn copy_text(text: &str) -> Result<()> {
    const CF_UNICODETEXT: u32 = 13;
    let bytes: Vec<u8> = text
        .encode_utf16()
        .chain(Some(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    let _clipboard = OpenedClipboard::open()?;
    // SAFETY: this thread holds the clipboard open.
    unsafe { EmptyClipboard() }.context("EmptyClipboard")?;
    set_data(CF_UNICODETEXT, &bytes)
}

struct OpenedClipboard;

impl OpenedClipboard {
    fn open() -> Result<Self> {
        for _ in 0..OPEN_ATTEMPTS {
            // SAFETY: no owner window; the data stays after this process exits.
            if unsafe { OpenClipboard(None) }.is_ok() {
                return Ok(Self);
            }
            thread::sleep(OPEN_RETRY);
        }
        Err(OutputError::ClipboardBusy)
    }
}

impl Drop for OpenedClipboard {
    fn drop(&mut self) {
        // SAFETY: closes the clipboard this thread opened.
        let _ = unsafe { CloseClipboard() };
    }
}

fn set_data(format: u32, bytes: &[u8]) -> Result<()> {
    // SAFETY: the block is sized for `bytes`, filled while locked, and handed to the clipboard,
    // which owns it from then on; it is freed here only if the clipboard refuses it.
    unsafe {
        let memory: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).context("GlobalAlloc")?;
        let target = GlobalLock(memory);
        if target.is_null() {
            let _ = GlobalFree(Some(memory));
            return Err(OutputError::Win32 {
                call: "GlobalLock",
                source: windows::core::Error::from_thread(),
            });
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), target.cast::<u8>(), bytes.len());
        let _ = GlobalUnlock(memory);
        if let Err(error) = SetClipboardData(format, Some(HANDLE(memory.0))) {
            let _ = GlobalFree(Some(memory));
            return Err(OutputError::Win32 {
                call: "SetClipboardData",
                source: error,
            });
        }
    }
    Ok(())
}
