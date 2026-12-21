//! How Glint lives on the desktop: global hotkeys, the tray icon, autostart, a single running
//! instance and the settings file.

mod autostart;
mod explorer;
mod feedback;
mod hook;
mod hotkey;
mod icon;
mod icon_art;
mod install;
mod instance;
mod settings;
mod tray;

pub use autostart::{Autostart, BACKGROUND_FLAG};
pub use explorer::open_path;
pub use feedback::{FLASH_TIME, Flash, flash_opacity, play_shutter, shutter_sound};
pub use hook::HotkeyHook;
pub use hotkey::{Hotkey, HotkeyError, Modifiers};
pub use icon::{Icon, app_icon_pixels, set_window_icons};
pub use install::{
    INSTALL_FLAG, Installation, UNINSTALL_FLAG, remove_folder_after_exit, wants_install,
};
pub use instance::SingleInstance;
pub use settings::Settings;
pub use tray::{HostWindow, MenuEntry, ShellEvent, TrayIcon, show_menu};

#[derive(Debug, thiserror::Error)]
pub enum ShellError {
    #[error("Windows API call `{call}` failed")]
    Win32 {
        call: &'static str,
        #[source]
        source: windows::core::Error,
    },
    #[error("cannot read or write a file")]
    Io(#[from] std::io::Error),
    #[error("the settings file is not valid")]
    Json(#[from] serde_json::Error),
    #[error("a folder path from Windows is not valid UTF-16")]
    BadPath,
    #[error("the hotkey thread exited before it started")]
    HookThread,
}

pub type Result<T> = std::result::Result<T, ShellError>;

pub(crate) trait Win32Context<T> {
    fn context(self, call: &'static str) -> Result<T>;
}

impl<T> Win32Context<T> for windows::core::Result<T> {
    fn context(self, call: &'static str) -> Result<T> {
        self.map_err(|source| ShellError::Win32 { call, source })
    }
}
