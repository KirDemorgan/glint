use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

use crate::{Hotkey, Result, ShellError, Win32Context};

/// User preferences, stored as JSON. Missing fields take their defaults, so older files keep
/// working as settings are added.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "snake_case")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent on/off preferences"
)]
pub struct Settings {
    /// Opens the capture overlay from anywhere.
    pub capture_hotkey: Hotkey,
    /// Puts every capture on the clipboard.
    pub copy_to_clipboard: bool,
    /// Saves every capture to the Screenshots folder.
    pub save_to_folder: bool,
    /// Shows the preview card after a capture.
    pub show_preview: bool,
    /// Flashes the captured area.
    pub flash: bool,
    /// Plays a quiet shutter sound.
    pub sound: bool,
    /// Asks GitHub once a day whether there is a newer Glint.
    pub check_updates: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            capture_hotkey: Hotkey::PRINT_SCREEN,
            copy_to_clipboard: true,
            save_to_folder: true,
            show_preview: true,
            flash: true,
            sound: false,
            check_updates: true,
        }
    }
}

impl Settings {
    /// `%APPDATA%\Glint\settings.json`.
    pub fn default_path() -> Result<PathBuf> {
        Ok(roaming_app_data()?.join("Glint").join("settings.json"))
    }

    /// Reads settings from `path`; a missing file gives the defaults.
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => Ok(serde_json::from_str(&text)?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let mut json = serde_json::to_string_pretty(self)?;
        json.push('\n');
        std::fs::write(path, json)?;
        Ok(())
    }
}

fn roaming_app_data() -> Result<PathBuf> {
    // SAFETY: the returned string is copied and then freed with the allocator Windows used.
    let roaming = unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, None)
            .context("SHGetKnownFolderPath")?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.0.cast_const().cast()));
        text
    };
    Ok(PathBuf::from(roaming.map_err(|_| ShellError::BadPath)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str) -> PathBuf {
        std::env::temp_dir()
            .join(format!("glint-settings-{}-{name}", std::process::id()))
            .join("settings.json")
    }

    #[test]
    fn missing_file_gives_defaults_and_saved_settings_load_back() {
        let path = temp_file("roundtrip");
        assert_eq!(Settings::load(&path).unwrap(), Settings::default());

        let settings = Settings {
            capture_hotkey: "Ctrl+Shift+S".parse().unwrap(),
            sound: true,
            ..Settings::default()
        };
        settings.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            text.contains("\"capture_hotkey\": \"Ctrl+Shift+S\""),
            "{text}"
        );
        assert_eq!(Settings::load(&path).unwrap(), settings);
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn unknown_and_missing_fields_are_tolerated_but_bad_values_are_errors() {
        let path = temp_file("partial");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, r#"{"future_option": 3}"#).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), Settings::default());
        std::fs::write(&path, r#"{"capture_hotkey": "Ctrl+Nope"}"#).unwrap();
        assert!(matches!(Settings::load(&path), Err(ShellError::Json(_))));
        std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn default_path_is_under_roaming_app_data() {
        let path = Settings::default_path().unwrap();
        assert!(path.ends_with(r"Glint\settings.json"), "{}", path.display());
        assert!(path.is_absolute());
    }
}
