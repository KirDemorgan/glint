use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize, IPersistFile,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegSetValueExW,
};
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::core::{HSTRING, Interface, PCWSTR};

use crate::{Result, ShellError, Win32Context};

const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Glint";
/// Flag that installs the running executable for the current user.
pub const INSTALL_FLAG: &str = "--install";
/// Flag the Windows uninstall entry starts Glint with.
pub const UNINSTALL_FLAG: &str = "--uninstall";
/// Flag that keeps setup from showing any window, as package managers expect.
pub const SILENT_FLAG: &str = "--silent";

/// Where Glint lives once installed for one user, and how Windows finds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installation {
    pub folder: PathBuf,
    pub shortcut: PathBuf,
    /// `HKEY_CURRENT_USER` subkey of the entry in Windows' installed apps.
    pub uninstall_key: String,
}

impl Installation {
    /// The usual per-user place: `%LOCALAPPDATA%\Programs\Glint`, a Start menu shortcut and an
    /// entry in Settings › Apps.
    pub fn for_user() -> Result<Self> {
        let local = std::env::var_os("LOCALAPPDATA").ok_or(ShellError::BadPath)?;
        let roaming = std::env::var_os("APPDATA").ok_or(ShellError::BadPath)?;
        Ok(Self {
            folder: PathBuf::from(local).join("Programs").join("Glint"),
            shortcut: PathBuf::from(roaming)
                .join(r"Microsoft\Windows\Start Menu\Programs")
                .join("Glint.lnk"),
            uninstall_key: UNINSTALL_KEY.to_owned(),
        })
    }

    #[must_use]
    pub fn executable(&self) -> PathBuf {
        self.folder.join("glint.exe")
    }

    /// Whether `exe` is the installed copy.
    #[must_use]
    pub fn contains(&self, exe: &Path) -> bool {
        same_path(exe, &self.executable())
    }

    /// Copies `exe` into place and registers it. Returns the installed executable.
    pub fn install(&self, exe: &Path, version: &str) -> Result<PathBuf> {
        let target = self.executable();
        std::fs::create_dir_all(&self.folder)?;
        if !self.contains(exe) {
            std::fs::copy(exe, &target)?;
        }
        create_shortcut(&self.shortcut, &target)?;
        self.register(&target, version)?;
        Ok(target)
    }

    /// Removes the shortcut and the installed-apps entry. The program folder is removed by
    /// [`remove_folder_after_exit`], since the running executable cannot delete itself.
    pub fn uninstall(&self) -> Result<()> {
        match std::fs::remove_file(&self.shortcut) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        // SAFETY: deletes the entry this installation created; a missing one is fine.
        let status =
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(&self.uninstall_key)) };
        if status != ERROR_FILE_NOT_FOUND {
            check(status, "RegDeleteTreeW")?;
        }
        Ok(())
    }

    fn register(&self, exe: &Path, version: &str) -> Result<()> {
        let mut key = HKEY::default();
        // SAFETY: creates or opens the entry's key, writes its values and closes it.
        unsafe {
            check(
                RegCreateKeyExW(
                    HKEY_CURRENT_USER,
                    &HSTRING::from(&self.uninstall_key),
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
            let size_kb = std::fs::metadata(exe).map_or(0, |meta| meta.len() / 1024);
            let exe_text = exe.display().to_string();
            let strings = [
                ("DisplayName", "Glint".to_owned()),
                ("DisplayVersion", version.to_owned()),
                ("Publisher", "Glint".to_owned()),
                ("DisplayIcon", format!("{exe_text},0")),
                ("InstallLocation", self.folder.display().to_string()),
                (
                    "UninstallString",
                    format!("\"{exe_text}\" {UNINSTALL_FLAG}"),
                ),
                (
                    "QuietUninstallString",
                    format!("\"{exe_text}\" {UNINSTALL_FLAG} {SILENT_FLAG}"),
                ),
            ];
            let mut result = Ok(());
            for (name, value) in &strings {
                result = result.and(set_string(key, name, value));
            }
            for (name, value) in [
                ("NoModify", 1u32),
                ("NoRepair", 1),
                ("EstimatedSize", u32::try_from(size_kb).unwrap_or(u32::MAX)),
            ] {
                let status = RegSetValueExW(
                    key,
                    &HSTRING::from(name),
                    None,
                    REG_DWORD,
                    Some(&value.to_le_bytes()),
                );
                result = result.and(check(status, "RegSetValueExW"));
            }
            let _ = RegCloseKey(key);
            result
        }
    }
}

/// Deletes `folder` once this process has exited, through a detached command shell. The shell
/// retries for a minute, since Windows may hold the executable a little longer.
///
/// The command line goes to `cmd` verbatim: its quoting rules differ from the ones Rust
/// applies to ordinary arguments. The shell starts outside `folder`, which it could not delete
/// while standing in it.
pub fn remove_folder_after_exit(folder: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let script = format!(
        "for /l %i in (1,1,60) do @if exist \"{0}\" (rmdir /s /q \"{0}\" & ping 127.0.0.1 -n 2 > nul)",
        folder.display()
    );
    std::process::Command::new("cmd")
        .arg("/c")
        .raw_arg(&script)
        .current_dir(std::env::temp_dir())
        .creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW)
        .spawn()?;
    Ok(())
}

fn set_string(key: HKEY, name: &str, value: &str) -> Result<()> {
    let data: Vec<u8> = value
        .encode_utf16()
        .chain(Some(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    // SAFETY: writes one string value to an open key.
    let status = unsafe { RegSetValueExW(key, &HSTRING::from(name), None, REG_SZ, Some(&data)) };
    check(status, "RegSetValueExW")
}

fn create_shortcut(shortcut: &Path, target: &Path) -> Result<()> {
    if let Some(folder) = shortcut.parent() {
        std::fs::create_dir_all(folder)?;
    }
    // SAFETY: balanced apartment; the shell link object is used and released on this thread.
    unsafe {
        let entered = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let result = (|| {
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                .context("CoCreateInstance(ShellLink)")?;
            link.SetPath(&HSTRING::from(target))
                .context("IShellLinkW::SetPath")?;
            if let Some(folder) = target.parent() {
                link.SetWorkingDirectory(&HSTRING::from(folder))
                    .context("IShellLinkW::SetWorkingDirectory")?;
            }
            link.SetDescription(&HSTRING::from("Glint"))
                .context("IShellLinkW::SetDescription")?;
            link.SetIconLocation(&HSTRING::from(target), 0)
                .context("IShellLinkW::SetIconLocation")?;
            link.cast::<IPersistFile>()
                .context("IShellLinkW as IPersistFile")?
                .Save(&HSTRING::from(shortcut), true)
                .context("IPersistFile::Save")
        })();
        if entered {
            CoUninitialize();
        }
        result
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a.as_os_str().eq_ignore_ascii_case(b.as_os_str()),
    }
}

fn check(status: WIN32_ERROR, call: &'static str) -> Result<()> {
    status
        .ok()
        .map_err(|source| ShellError::Win32 { call, source })
}

/// Whether this executable was started as an installer: with `--install`, or saved under a
/// name such as `GlintSetup.exe`.
#[must_use]
pub fn wants_install(exe: &Path, args: &[String]) -> bool {
    args.iter().any(|arg| arg == INSTALL_FLAG)
        || exe.file_stem().is_some_and(|stem| {
            stem.to_string_lossy()
                .to_ascii_lowercase()
                .contains("setup")
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Registry::{RRF_RT_REG_SZ, RegGetValueW};

    fn read_string(key: &str, name: &str) -> Option<String> {
        let mut buffer = vec![0u16; 1024];
        let mut size = u32::try_from(buffer.len() * 2).unwrap();
        // SAFETY: reads one string value into a buffer of `size` bytes.
        let status = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                &HSTRING::from(key),
                &HSTRING::from(name),
                RRF_RT_REG_SZ,
                None,
                Some(buffer.as_mut_ptr().cast()),
                Some(&raw mut size),
            )
        };
        status.is_ok().then(|| {
            let text = String::from_utf16_lossy(&buffer[..size as usize / 2]);
            text.trim_end_matches('\0').to_owned()
        })
    }

    #[test]
    fn installs_copies_links_and_registers_then_uninstalls() {
        let root = std::env::temp_dir().join(format!("glint-install-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let source = root.join("GlintSetup.exe");
        std::fs::write(&source, b"not really an exe").unwrap();
        let install = Installation {
            folder: root.join("Programs").join("Glint"),
            shortcut: root.join("Start").join("Glint.lnk"),
            uninstall_key: format!(r"Software\GlintTests\uninstall-{}", std::process::id()),
        };

        let installed = install.install(&source, "1.2.3").unwrap();
        assert_eq!(installed, install.executable());
        assert_eq!(std::fs::read(&installed).unwrap(), b"not really an exe");
        assert!(install.shortcut.exists());
        assert!(install.contains(&installed));
        assert!(!install.contains(&source));
        assert_eq!(
            read_string(&install.uninstall_key, "DisplayVersion").as_deref(),
            Some("1.2.3")
        );
        let uninstall = read_string(&install.uninstall_key, "UninstallString").unwrap();
        assert!(uninstall.ends_with("\" --uninstall"), "{uninstall}");
        let quiet = read_string(&install.uninstall_key, "QuietUninstallString").unwrap();
        assert!(quiet.ends_with("\" --uninstall --silent"), "{quiet}");

        install.install(&installed, "1.2.4").unwrap();
        assert_eq!(
            read_string(&install.uninstall_key, "DisplayVersion").as_deref(),
            Some("1.2.4")
        );

        install.uninstall().unwrap();
        assert!(!install.shortcut.exists());
        assert_eq!(read_string(&install.uninstall_key, "DisplayName"), None);
        install.uninstall().unwrap();

        // SAFETY: removes the scratch key root this test created.
        let _ =
            unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &HSTRING::from(r"Software\GlintTests")) };
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_folder_with_spaces_is_removed_shortly_after() {
        let folder = std::env::temp_dir().join(format!("glint remove {}", std::process::id()));
        std::fs::create_dir_all(folder.join("inner")).unwrap();
        std::fs::write(folder.join("inner").join("file.txt"), b"x").unwrap();
        remove_folder_after_exit(&folder).unwrap();
        let started = std::time::Instant::now();
        while folder.exists() && started.elapsed() < std::time::Duration::from_secs(10) {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(!folder.exists(), "{}", folder.display());
    }

    #[test]
    fn a_folder_still_in_use_is_removed_once_it_is_free() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = std::env::temp_dir().join(format!("glint busy {}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let held = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(folder.join("glint.exe"))
            .unwrap();
        remove_folder_after_exit(&folder).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(4));
        assert!(folder.exists());
        drop(held);
        let started = std::time::Instant::now();
        while folder.exists() && started.elapsed() < std::time::Duration::from_secs(10) {
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(!folder.exists(), "{}", folder.display());
    }

    #[test]
    fn setup_names_and_the_flag_ask_for_installation() {
        let args = |list: &[&str]| list.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        assert!(wants_install(
            Path::new(r"C:\Downloads\GlintSetup.exe"),
            &args(&[])
        ));
        assert!(wants_install(
            Path::new(r"C:\x\glint-setup-1.0.exe"),
            &args(&[])
        ));
        assert!(wants_install(
            Path::new(r"C:\x\glint.exe"),
            &args(&["--install"])
        ));
        assert!(!wants_install(
            Path::new(r"C:\x\glint.exe"),
            &args(&["--background"])
        ));
    }

    #[test]
    fn the_user_installation_is_under_local_app_data() {
        let install = Installation::for_user().unwrap();
        assert!(install.folder.ends_with(r"Programs\Glint"));
        assert!(install.shortcut.ends_with(r"Start Menu\Programs\Glint.lnk"));
        assert_eq!(install.executable().file_name().unwrap(), "glint.exe");
    }
}
