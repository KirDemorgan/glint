use std::cell::RefCell;
use std::sync::OnceLock;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NIM_SETVERSION, NIN_BALLOONUSERCLICK, NIN_SELECT, NINF_KEY, NOTIFYICON_VERSION_4,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    FindWindowW, GetCursorPos, GetWindowThreadProcessId, MF_CHECKED, MF_SEPARATOR, MF_STRING,
    PostMessageW, RegisterClassExW, RegisterWindowMessageW, SetForegroundWindow, TPM_BOTTOMALIGN,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WINDOW_EX_STYLE, WM_APP, WM_CONTEXTMENU,
    WM_DWMCOLORIZATIONCOLORCHANGED, WM_SETTINGCHANGE, WNDCLASSEXW, WS_OVERLAPPED,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::instance::RunningProcess;
use crate::{Icon, Result, ShellError, Win32Context};

const HOST_CLASS: PCWSTR = w!("GlintHost");
const TRAY_CALLBACK: u32 = WM_APP + 1;
const WAKE: u32 = WM_APP + 2;
pub(crate) const HOTKEY: u32 = WM_APP + 3;
const QUIT: u32 = WM_APP + 4;
const BACKGROUND_WORK: u32 = WM_APP + 5;
const TRAY_ID: u32 = 1;
const KEY_SELECT: u32 = NIN_SELECT | NINF_KEY;

/// Something the tray or another Glint process asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellEvent {
    /// Left click (or Enter) on the tray icon.
    TrayActivated,
    /// Right click on the tray icon, with where the menu should open.
    TrayMenu { x: i32, y: i32 },
    /// Explorer restarted and dropped every tray icon.
    TaskbarRestarted,
    /// Another `glint.exe` was started while this one runs.
    CaptureRequested,
    /// The global hotkey at this index of the installed list was pressed.
    Hotkey(usize),
    /// The Windows accent colour or another appearance setting changed.
    AppearanceChanged,
    /// An installer or uninstaller asked the running Glint to quit.
    QuitRequested,
    /// The user clicked a notification from the tray icon.
    NotificationClicked,
    /// A [`Waker`] was used: work on another thread has something to say.
    BackgroundWork,
}

thread_local! {
    static EVENTS: RefCell<Vec<ShellEvent>> = const { RefCell::new(Vec::new()) };
}

fn taskbar_created() -> u32 {
    static MESSAGE: OnceLock<u32> = OnceLock::new();
    // SAFETY: registers a well-known message name.
    *MESSAGE.get_or_init(|| unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) })
}

/// Maps a host window message to an event.
pub(crate) fn classify(message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<ShellEvent> {
    match message {
        TRAY_CALLBACK => {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "low word"
            )]
            let event = (lparam.0 as u32) & 0xFFFF;
            #[expect(
                clippy::cast_possible_truncation,
                reason = "signed words of the anchor"
            )]
            let (x, y) = (
                i32::from((wparam.0 & 0xFFFF) as i16),
                i32::from(((wparam.0 >> 16) & 0xFFFF) as i16),
            );
            match event {
                NIN_SELECT | KEY_SELECT => Some(ShellEvent::TrayActivated),
                WM_CONTEXTMENU => Some(ShellEvent::TrayMenu { x, y }),
                NIN_BALLOONUSERCLICK => Some(ShellEvent::NotificationClicked),
                _ => None,
            }
        }
        WAKE => Some(ShellEvent::CaptureRequested),
        HOTKEY => Some(ShellEvent::Hotkey(wparam.0)),
        QUIT => Some(ShellEvent::QuitRequested),
        BACKGROUND_WORK => Some(ShellEvent::BackgroundWork),
        WM_DWMCOLORIZATIONCOLORCHANGED | WM_SETTINGCHANGE => Some(ShellEvent::AppearanceChanged),
        _ if message == taskbar_created() && message != 0 => Some(ShellEvent::TaskbarRestarted),
        _ => None,
    }
}

unsafe extern "system" fn host_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if let Some(event) = classify(message, wparam, lparam) {
        EVENTS.with_borrow_mut(|events| events.push(event));
        return LRESULT(0);
    }
    // SAFETY: default handling for everything else.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// The invisible window that owns the tray icon and receives requests from other instances.
#[derive(Debug)]
pub struct HostWindow {
    hwnd: HWND,
}

impl HostWindow {
    pub fn create() -> Result<Self> {
        static REGISTERED: OnceLock<bool> = OnceLock::new();
        // SAFETY: registers the class once and creates a window that is never shown.
        unsafe {
            let instance = GetModuleHandleW(None).context("GetModuleHandleW")?;
            let registered = *REGISTERED.get_or_init(|| {
                let class = WNDCLASSEXW {
                    cbSize: size_of::<WNDCLASSEXW>() as u32,
                    lpfnWndProc: Some(host_proc),
                    hInstance: instance.into(),
                    lpszClassName: HOST_CLASS,
                    ..WNDCLASSEXW::default()
                };
                RegisterClassExW(&raw const class) != 0
            });
            if !registered {
                return Err(ShellError::Win32 {
                    call: "RegisterClassExW",
                    source: windows::core::Error::from_thread(),
                });
            }
            taskbar_created();
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                HOST_CLASS,
                w!("Glint"),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .context("CreateWindowExW")?;
            Ok(Self { hwnd })
        }
    }

    #[must_use]
    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// A way for other threads to wake this window's message loop.
    #[must_use]
    pub fn waker(&self) -> Waker {
        Waker(self.hwnd.0 as isize)
    }

    /// Events the window received since the last call.
    #[must_use]
    pub fn drain_events() -> Vec<ShellEvent> {
        EVENTS.with_borrow_mut(std::mem::take)
    }

    /// Asks an already running Glint to open its window. Returns `false` when none is running.
    ///
    /// This process was just launched by the user and may take the foreground; it passes that
    /// right on, since the running copy is the one that shows a window.
    #[must_use]
    pub fn wake_running_instance() -> bool {
        // SAFETY: lets the running copy take the foreground this process was given.
        let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
        post_to_running_instance(WAKE)
    }

    /// Asks an already running Glint to quit and waits until its process is gone, as before
    /// replacing or removing its files. One that outlasts `patience` is ended.
    pub fn close_running_instance(patience: Duration) -> Result<()> {
        let mut pid = 0;
        // SAFETY: looks up a window by class and reads which process owns it.
        unsafe {
            let Ok(hwnd) = FindWindowW(HOST_CLASS, PCWSTR::null()) else {
                return Ok(());
            };
            GetWindowThreadProcessId(hwnd, Some(&raw mut pid));
        }
        let Some(process) = RunningProcess::open(pid) else {
            return Ok(());
        };
        post_to_running_instance(QUIT);
        process.wait_or_end(patience)
    }
}

/// Wakes the message loop of the [`HostWindow`] it came from.
#[derive(Debug, Clone, Copy)]
pub struct Waker(isize);

impl Waker {
    /// The window answers with [`ShellEvent::BackgroundWork`]. Does nothing once it is gone.
    pub fn wake(self) {
        // SAFETY: posting to a window that no longer exists only fails.
        let _ = unsafe {
            PostMessageW(
                Some(HWND(self.0 as *mut _)),
                BACKGROUND_WORK,
                WPARAM(0),
                LPARAM(0),
            )
        };
    }
}

fn post_to_running_instance(message: u32) -> bool {
    // SAFETY: looks up a window by class and posts it a message.
    unsafe {
        FindWindowW(HOST_CLASS, PCWSTR::null())
            .is_ok_and(|hwnd| PostMessageW(Some(hwnd), message, WPARAM(0), LPARAM(0)).is_ok())
    }
}

impl Drop for HostWindow {
    fn drop(&mut self) {
        // SAFETY: the window belongs to this value and this thread.
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

/// The notification-area icon. Removed on drop.
pub struct TrayIcon {
    data: NOTIFYICONDATAW,
}

impl std::fmt::Debug for TrayIcon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TrayIcon")
            .field("id", &self.data.uID)
            .finish_non_exhaustive()
    }
}

impl TrayIcon {
    pub fn add(window: &HostWindow, icon: &Icon, tooltip: &str) -> Result<Self> {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: window.hwnd,
            uID: TRAY_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: TRAY_CALLBACK,
            hIcon: icon.0,
            ..NOTIFYICONDATAW::default()
        };
        copy_text(&mut data.szTip, tooltip);
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        let tray = Self { data };
        tray.show()?;
        Ok(tray)
    }

    /// Puts the icon back after Explorer restarts.
    pub fn show(&self) -> Result<()> {
        // SAFETY: `data` is a fully initialised NOTIFYICONDATAW for this process's window.
        unsafe {
            if !Shell_NotifyIconW(NIM_ADD, &raw const self.data).as_bool() {
                let _ = Shell_NotifyIconW(NIM_MODIFY, &raw const self.data);
            }
            if !Shell_NotifyIconW(NIM_SETVERSION, &raw const self.data).as_bool() {
                return Err(ShellError::Win32 {
                    call: "Shell_NotifyIconW",
                    source: windows::core::Error::from_thread(),
                });
            }
        }
        Ok(())
    }

    /// Shows a Windows notification from the tray icon.
    pub fn notify(&self, title: &str, body: &str) {
        let mut data = self.data;
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = NIIF_INFO;
        copy_text(&mut data.szInfoTitle, title);
        copy_text(&mut data.szInfo, body);
        // SAFETY: as in `show`.
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &raw const data) };
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        // SAFETY: removes the icon this value added.
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &raw const self.data) };
    }
}

/// Copies `text` into a fixed UTF-16 field, cut to fit with its terminating zero.
fn copy_text(field: &mut [u16], text: &str) {
    let limit = field.len() - 1;
    let units: Vec<u16> = text.encode_utf16().take(limit).collect();
    field[..units.len()].copy_from_slice(&units);
    field[units.len()] = 0;
}

/// One line of the tray menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuEntry {
    Item {
        id: u32,
        label: String,
        checked: bool,
    },
    Separator,
}

/// Opens the tray menu at `at` (or the cursor) and returns the chosen item's id.
#[must_use]
pub fn show_menu(
    window: &HostWindow,
    entries: &[MenuEntry],
    at: Option<(i32, i32)>,
) -> Option<u32> {
    // SAFETY: the menu is built, tracked modally on this thread and destroyed here.
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        for entry in entries {
            let _ = match entry {
                MenuEntry::Item { id, label, checked } => {
                    let flags = if *checked {
                        MF_STRING | MF_CHECKED
                    } else {
                        MF_STRING
                    };
                    AppendMenuW(menu, flags, *id as usize, &HSTRING::from(label.as_str()))
                }
                MenuEntry::Separator => AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()),
            };
        }
        let (x, y) = at.unwrap_or_else(|| {
            let mut point = POINT::default();
            let _ = GetCursorPos(&raw mut point);
            (point.x, point.y)
        });
        // The menu only closes on an outside click when its owner is the foreground window.
        let _ = SetForegroundWindow(window.hwnd);
        let chosen = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            x,
            y,
            None,
            window.hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
        u32::try_from(chosen.0).ok().filter(|&id| id != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tray_message(event: u32, x: i16, y: i16) -> (WPARAM, LPARAM) {
        let wparam = (x as u16 as usize) | ((y as u16 as usize) << 16);
        (WPARAM(wparam), LPARAM((event | (TRAY_ID << 16)) as isize))
    }

    #[test]
    fn tray_clicks_become_events() {
        let (w, l) = tray_message(NIN_SELECT, 10, 20);
        assert_eq!(
            classify(TRAY_CALLBACK, w, l),
            Some(ShellEvent::TrayActivated)
        );
        let (w, l) = tray_message(WM_CONTEXTMENU, -1900, 1060);
        assert_eq!(
            classify(TRAY_CALLBACK, w, l),
            Some(ShellEvent::TrayMenu { x: -1900, y: 1060 })
        );
        let (w, l) = tray_message(NIN_BALLOONUSERCLICK, 0, 0);
        assert_eq!(
            classify(TRAY_CALLBACK, w, l),
            Some(ShellEvent::NotificationClicked)
        );
        let (w, l) = tray_message(0x0200, 0, 0);
        assert_eq!(
            classify(TRAY_CALLBACK, w, l),
            None,
            "mouse moves are ignored"
        );
    }

    #[test]
    fn wake_and_taskbar_restart_messages_become_events() {
        assert_eq!(
            classify(WAKE, WPARAM(0), LPARAM(0)),
            Some(ShellEvent::CaptureRequested)
        );
        assert_eq!(
            classify(taskbar_created(), WPARAM(0), LPARAM(0)),
            Some(ShellEvent::TaskbarRestarted)
        );
        assert_eq!(
            classify(HOTKEY, WPARAM(2), LPARAM(0)),
            Some(ShellEvent::Hotkey(2))
        );
        assert_eq!(
            classify(QUIT, WPARAM(0), LPARAM(0)),
            Some(ShellEvent::QuitRequested)
        );
        assert_eq!(
            classify(BACKGROUND_WORK, WPARAM(0), LPARAM(0)),
            Some(ShellEvent::BackgroundWork)
        );
        assert_eq!(
            classify(WM_DWMCOLORIZATIONCOLORCHANGED, WPARAM(0), LPARAM(0)),
            Some(ShellEvent::AppearanceChanged)
        );
        assert_eq!(classify(0x0010, WPARAM(0), LPARAM(0)), None);
    }

    #[test]
    fn long_text_is_cut_to_fit_with_a_terminator() {
        let mut field = [0xFFFFu16; 5];
        copy_text(&mut field, "Glint screenshot");
        assert_eq!(field, [71, 108, 105, 110, 0]);
        copy_text(&mut field, "Ok");
        assert_eq!(&field[..3], &[79, 107, 0]);
    }
}
