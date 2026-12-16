use std::path::Path;

use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};

use crate::{Result, ShellError};

/// Opens a folder in File Explorer, or a file in its default app.
pub fn open_path(path: &Path) -> Result<()> {
    // SAFETY: all strings outlive the call; ShellExecuteW does not keep them.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(path),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW reports success with any value above 32.
    if result.0 as isize > 32 {
        Ok(())
    } else {
        Err(ShellError::Win32 {
            call: "ShellExecuteW",
            source: windows::core::Error::from_thread(),
        })
    }
}
