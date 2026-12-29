use std::path::Path;

use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};

use crate::{Result, ShellError};

/// Opens a folder in File Explorer, or a file in its default app.
pub fn open_path(path: &Path) -> Result<()> {
    open(&HSTRING::from(path))
}

/// Opens a web address in the default browser; anything else is refused.
pub fn open_link(address: &str) -> Result<()> {
    let is_web = ["https://", "http://"].iter().any(|scheme| {
        address
            .get(..scheme.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(scheme))
    });
    if !is_web {
        return Err(ShellError::NotWebLink);
    }
    open(&HSTRING::from(address))
}

fn open(target: &HSTRING) -> Result<()> {
    // SAFETY: all strings outlive the call; ShellExecuteW does not keep them.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            target,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_are_opened() {
        for address in [
            "calc.exe",
            "file:///C:/Windows",
            "ms-settings:display",
            "ж",
            "",
        ] {
            assert!(matches!(open_link(address), Err(ShellError::NotWebLink)));
        }
    }
}
