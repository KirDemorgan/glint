use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use glint_capture::Frame;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::UI::Shell::{FOLDERID_Screenshots, KF_FLAG_CREATE, SHGetKnownFolderPath};

use crate::{Result, Win32Context, encode_png};

/// Wall-clock time a capture was taken, in the user's time zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timestamp {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
    pub second: u16,
}

impl Timestamp {
    #[must_use]
    pub fn now() -> Self {
        // SAFETY: fills and returns a SYSTEMTIME; no arguments.
        let time = unsafe { GetLocalTime() };
        Self {
            year: time.wYear,
            month: time.wMonth,
            day: time.wDay,
            hour: time.wHour,
            minute: time.wMinute,
            second: time.wSecond,
        }
    }
}

/// The name Windows gives screenshots, `Screenshot 2026-12-16 124031.png`, with ` (2)`,
/// ` (3)` and so on for later captures in the same second.
#[must_use]
pub fn file_name(time: Timestamp, attempt: u32) -> String {
    let Timestamp {
        year,
        month,
        day,
        hour,
        minute,
        second,
    } = time;
    let suffix = if attempt > 1 {
        format!(" ({attempt})")
    } else {
        String::new()
    };
    format!("Screenshot {year:04}-{month:02}-{day:02} {hour:02}{minute:02}{second:02}{suffix}.png")
}

/// The user's Screenshots folder (Pictures\Screenshots unless they moved it), created if it is
/// missing.
pub fn screenshots_folder() -> Result<PathBuf> {
    // SAFETY: the returned string is copied and then freed with the allocator Windows used.
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Screenshots, KF_FLAG_CREATE, None)
            .context("SHGetKnownFolderPath")?;
        let folder = path.to_string();
        CoTaskMemFree(Some(path.0.cast_const().cast()));
        Ok(PathBuf::from(folder.map_err(|error| {
            std::io::Error::new(ErrorKind::InvalidData, error)
        })?))
    }
}

/// Writes the image as a PNG into `folder` under a fresh name and returns its path. An existing
/// file is never overwritten.
pub fn save_png(image: &Frame, folder: &Path, time: Timestamp) -> Result<PathBuf> {
    let png = encode_png(image)?;
    std::fs::create_dir_all(folder)?;
    let mut attempt = 1;
    loop {
        let path = folder.join(file_name(time, attempt));
        match std::fs::File::create_new(&path) {
            Ok(mut file) => {
                file.write_all(&png)?;
                return Ok(path);
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => attempt += 1,
            Err(error) => return Err(error.into()),
        }
    }
}

/// Replaces the file at `path` with `image` as a PNG. The new file is written beside it first,
/// so an interrupted save never leaves a half-written screenshot.
pub fn replace_png(image: &Frame, path: &Path) -> Result<()> {
    let png = encode_png(image)?;
    let mut staging = path.as_os_str().to_owned();
    staging.push(".saving");
    let staging = PathBuf::from(staging);
    std::fs::write(&staging, &png)?;
    std::fs::rename(&staging, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&staging);
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOON: Timestamp = Timestamp {
        year: 2026,
        month: 1,
        day: 5,
        hour: 9,
        minute: 4,
        second: 7,
    };

    #[test]
    fn names_follow_the_windows_screenshot_pattern() {
        assert_eq!(file_name(NOON, 1), "Screenshot 2026-01-05 090407.png");
        assert_eq!(file_name(NOON, 3), "Screenshot 2026-01-05 090407 (3).png");
    }

    #[test]
    fn local_time_is_plausible() {
        let now = Timestamp::now();
        assert!(now.year >= 2024);
        assert!((1..=12).contains(&now.month) && now.hour < 24 && now.second < 61);
    }
}
