use std::path::Path;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteKeyValueW, RegGetValueW, RegSetValueExW,
};
use windows::core::{HSTRING, PCWSTR};

use crate::{Result, ShellError};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// Flag the app is started with at sign-in, so it goes straight to the tray.
pub const BACKGROUND_FLAG: &str = "--background";

/// Starting the app when the user signs in, through the per-user `Run` registry key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Autostart {
    key: String,
    value: String,
}

impl Autostart {
    /// The entry for Glint itself.
    #[must_use]
    pub fn glint() -> Self {
        Self::at(RUN_KEY, "Glint")
    }

    /// An entry under any `HKEY_CURRENT_USER` subkey; tests use a scratch key.
    #[must_use]
    pub fn at(key: &str, value: &str) -> Self {
        Self {
            key: key.to_owned(),
            value: value.to_owned(),
        }
    }

    /// The command line registered for `exe`.
    #[must_use]
    pub fn command_for(exe: &Path) -> String {
        format!("\"{}\" {BACKGROUND_FLAG}", exe.display())
    }

    /// The registered command, if autostart is on.
    pub fn command(&self) -> Result<Option<String>> {
        let (key, value) = (HSTRING::from(&self.key), HSTRING::from(&self.value));
        let mut size = 0u32;
        // SAFETY: first call asks only for the size; the second fills a buffer of that size.
        unsafe {
            let status = RegGetValueW(
                HKEY_CURRENT_USER,
                &key,
                &value,
                RRF_RT_REG_SZ,
                None,
                None,
                Some(&raw mut size),
            );
            if status == ERROR_FILE_NOT_FOUND {
                return Ok(None);
            }
            check(status, "RegGetValueW")?;
            let mut buffer = vec![0u16; (size as usize).div_ceil(2)];
            check(
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    &key,
                    &value,
                    RRF_RT_REG_SZ,
                    None,
                    Some(buffer.as_mut_ptr().cast()),
                    Some(&raw mut size),
                ),
                "RegGetValueW",
            )?;
            let text = String::from_utf16_lossy(&buffer);
            Ok(Some(text.trim_end_matches('\0').to_owned()))
        }
    }

    pub fn is_enabled(&self) -> Result<bool> {
        Ok(self.command()?.is_some())
    }

    pub fn enable(&self, command: &str) -> Result<()> {
        let mut key = HKEY::default();
        let data: Vec<u8> = command
            .encode_utf16()
            .chain(Some(0))
            .flat_map(u16::to_le_bytes)
            .collect();
        // SAFETY: opens (or creates) the key, writes one string value and closes the key.
        unsafe {
            check(
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    &HSTRING::from(&self.key),
                    None,
                    PCWSTR::null(),
                    REG_OPTION_NON_VOLATILE,
                    KEY_SET_VALUE,
                    None,
                    &raw mut key,
                    None,
                ),
                "RegCreateKeyExW",
            )?;
            let status =
                RegSetValueExW(key, &HSTRING::from(&self.value), None, REG_SZ, Some(&data));
            let _ = RegCloseKey(key);
            check(status, "RegSetValueExW")
        }
    }

    pub fn disable(&self) -> Result<()> {
        // SAFETY: deletes one value; a value that is already gone is fine.
        let status = unsafe {
            RegDeleteKeyValueW(
                HKEY_CURRENT_USER,
                &HSTRING::from(&self.key),
                &HSTRING::from(&self.value),
            )
        };
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        check(status, "RegDeleteKeyValueW")
    }
}

fn check(status: WIN32_ERROR, call: &'static str) -> Result<()> {
    status
        .ok()
        .map_err(|source| ShellError::Win32 { call, source })
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Registry::RegDeleteTreeW;

    #[test]
    fn enabling_and_disabling_round_trips_through_the_registry() {
        let key = format!(r"Software\GlintTests\autostart-{}", std::process::id());
        let entry = Autostart::at(&key, "Glint");
        assert!(!entry.is_enabled().unwrap());

        let command = Autostart::command_for(Path::new(r"C:\Program Files\Glint\glint.exe"));
        assert_eq!(
            command,
            r#""C:\Program Files\Glint\glint.exe" --background"#
        );
        entry.enable(&command).unwrap();
        assert_eq!(entry.command().unwrap().as_deref(), Some(command.as_str()));

        entry.disable().unwrap();
        assert!(!entry.is_enabled().unwrap());
        entry.disable().unwrap();

        // SAFETY: removes the scratch key this test created.
        let _ =
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(r"Software\GlintTests")) };
    }

    #[test]
    fn glint_entry_lives_in_the_run_key() {
        assert_eq!(Autostart::glint(), Autostart::at(RUN_KEY, "Glint"));
    }
}
