use std::cell::RefCell;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, MSG, PM_NOREMOVE, PeekMessageW,
    PostMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL,
    WM_KEYDOWN, WM_KEYUP, WM_QUIT, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::{HostWindow, Hotkey, Modifiers, Result, ShellError, Win32Context};

/// An unassigned virtual key. Tapping it after a swallowed `Win+…` or `Alt+…` stops Windows
/// from treating the lone modifier release as a request to open Start or a menu bar.
const MASK_KEY: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);

/// What to do with one key event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyAction {
    Pass,
    Swallow,
    /// Swallow the key and run the hotkey at this index.
    Fire(usize),
}

/// Decides which key events belong to hotkeys. A fired key is swallowed until it is released,
/// so auto-repeat does not fire again and no stray key-up reaches the focused app.
#[derive(Debug, Default)]
pub(crate) struct Matcher {
    hotkeys: Vec<Hotkey>,
    held: Vec<u16>,
}

impl Matcher {
    pub(crate) fn new(hotkeys: Vec<Hotkey>) -> Self {
        Self {
            hotkeys,
            held: Vec::new(),
        }
    }

    pub(crate) fn key_event(&mut self, key: u16, pressed: bool, modifiers: Modifiers) -> KeyAction {
        if !pressed {
            return match self.held.iter().position(|&held| held == key) {
                Some(index) => {
                    self.held.swap_remove(index);
                    KeyAction::Swallow
                }
                None => KeyAction::Pass,
            };
        }
        if self.held.contains(&key) {
            return KeyAction::Swallow;
        }
        match self
            .hotkeys
            .iter()
            .position(|hotkey| hotkey.matches(key, modifiers))
        {
            Some(index) => {
                self.held.push(key);
                KeyAction::Fire(index)
            }
            None => KeyAction::Pass,
        }
    }
}

struct HookState {
    matcher: Matcher,
    /// The host window's handle as an integer, since window handles cannot cross threads.
    target: isize,
}

thread_local! {
    static STATE: RefCell<Option<HookState>> = const { RefCell::new(None) };
}

/// A low-level keyboard hook that turns global hotkeys into [`ShellEvent::Hotkey`] events of
/// the host window.
///
/// [`ShellEvent::Hotkey`]: crate::ShellEvent::Hotkey
///
/// It runs on its own thread: Windows silently drops a low-level hook whose thread stalls, and
/// the app thread does stall while it builds GPU pipelines or saves a capture.
#[derive(Debug)]
pub struct HotkeyHook {
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl HotkeyHook {
    /// Starts watching for `hotkeys`. A pressed hotkey reaches `window` as an event with its
    /// index in `hotkeys`, and the key itself does not reach any app.
    pub fn install(hotkeys: Vec<Hotkey>, window: &HostWindow) -> Result<Self> {
        let target = window.hwnd().0 as isize;
        let (ready, started) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("glint-hotkeys".into())
            .spawn(move || run_hook_thread(hotkeys, target, &ready))?;
        match started.recv() {
            Ok(Ok(thread_id)) => Ok(Self {
                thread_id,
                thread: Some(thread),
            }),
            Ok(Err(error)) => {
                let _ = thread.join();
                Err(error)
            }
            Err(_) => Err(ShellError::HookThread),
        }
    }
}

impl Drop for HotkeyHook {
    fn drop(&mut self) {
        // SAFETY: asks the hook thread's message loop to end; it unhooks before exiting.
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run_hook_thread(hotkeys: Vec<Hotkey>, target: isize, ready: &mpsc::Sender<Result<u32>>) {
    STATE.with_borrow_mut(|state| {
        *state = Some(HookState {
            matcher: Matcher::new(hotkeys),
            target,
        });
    });
    let mut msg = MSG::default();
    // SAFETY: creates this thread's message queue so the quit message can be posted to it, then
    // installs the hook, which Windows calls on this thread while it pumps messages.
    let hook = unsafe {
        let _ = PeekMessageW(&raw mut msg, None, 0, 0, PM_NOREMOVE);
        GetModuleHandleW(None)
            .and_then(|module| {
                SetWindowsHookExW(
                    WH_KEYBOARD_LL,
                    Some(keyboard_proc),
                    Some(HINSTANCE(module.0)),
                    0,
                )
            })
            .context("SetWindowsHookExW")
    };
    let hook = match hook {
        Ok(hook) => hook,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    // SAFETY: no arguments.
    let _ = ready.send(Ok(unsafe { GetCurrentThreadId() }));
    // SAFETY: a plain message loop; the hook is removed before the thread ends.
    unsafe {
        while GetMessageW(&raw mut msg, None, 0, 0).as_bool() {}
        let _ = UnhookWindowsHookEx(hook);
    }
}

unsafe extern "system" fn keyboard_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, `lparam` points at the event's KBDLLHOOKSTRUCT.
        let event = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if let Ok(key) = u16::try_from(event.vkCode)
            && key != MASK_KEY.0
            && let Some(pressed) = key_direction(wparam)
        {
            let modifiers = held_modifiers();
            let action = STATE.with_borrow_mut(|state| {
                let state = state.as_mut()?;
                let action = state.matcher.key_event(key, pressed, modifiers);
                if let KeyAction::Fire(index) = action {
                    let window = HWND(state.target as *mut _);
                    // SAFETY: posts to the host window; a full queue just loses this press.
                    let _ = unsafe {
                        PostMessageW(Some(window), crate::tray::HOTKEY, WPARAM(index), LPARAM(0))
                    };
                }
                Some(action)
            });
            match action {
                Some(KeyAction::Fire(_)) => {
                    if modifiers.win || modifiers.alt {
                        tap_mask_key();
                    }
                    return LRESULT(1);
                }
                Some(KeyAction::Swallow) => return LRESULT(1),
                Some(KeyAction::Pass) | None => {}
            }
        }
    }
    // SAFETY: forwards the event to the next hook as the hook contract requires.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn key_direction(wparam: WPARAM) -> Option<bool> {
    match u32::try_from(wparam.0).ok()? {
        WM_KEYDOWN | WM_SYSKEYDOWN => Some(true),
        WM_KEYUP | WM_SYSKEYUP => Some(false),
        _ => None,
    }
}

fn held_modifiers() -> Modifiers {
    let down = |key: VIRTUAL_KEY| {
        // SAFETY: reads the physical key state; no other effects.
        let state = unsafe { GetAsyncKeyState(i32::from(key.0)) };
        state < 0
    };
    Modifiers {
        ctrl: down(VK_CONTROL),
        alt: down(VK_MENU),
        shift: down(VK_SHIFT),
        win: down(VK_LWIN) || down(VK_RWIN),
    }
}

fn tap_mask_key() {
    let key = |flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: MASK_KEY,
                dwFlags: flags,
                ..KEYBDINPUT::default()
            },
        },
    };
    let inputs = [key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)];
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_possible_wrap,
        reason = "struct size"
    )]
    let size = size_of::<INPUT>() as i32;
    // SAFETY: the inputs are fully initialised keyboard events.
    unsafe { SendInput(&inputs, size) };
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: u16 = b'S' as u16;

    fn win_shift() -> Modifiers {
        Modifiers {
            win: true,
            shift: true,
            ..Modifiers::default()
        }
    }

    fn matcher() -> Matcher {
        Matcher::new(vec![Hotkey::PRINT_SCREEN, "Win+Shift+S".parse().unwrap()])
    }

    #[test]
    fn a_matching_press_fires_once_and_its_release_is_swallowed() {
        let mut matcher = matcher();
        assert_eq!(matcher.key_event(S, true, win_shift()), KeyAction::Fire(1));
        assert_eq!(
            matcher.key_event(S, true, win_shift()),
            KeyAction::Swallow,
            "auto-repeat"
        );
        assert_eq!(
            matcher.key_event(S, false, Modifiers::default()),
            KeyAction::Swallow
        );
        assert_eq!(
            matcher.key_event(S, false, Modifiers::default()),
            KeyAction::Pass
        );
    }

    #[test]
    fn other_keys_and_modifier_sets_pass_through() {
        let mut matcher = matcher();
        assert_eq!(
            matcher.key_event(S, true, Modifiers::default()),
            KeyAction::Pass
        );
        assert_eq!(
            matcher.key_event(S, false, Modifiers::default()),
            KeyAction::Pass
        );
        let snapshot = Hotkey::PRINT_SCREEN.key;
        assert_eq!(
            matcher.key_event(snapshot, true, win_shift()),
            KeyAction::Pass,
            "Win+Shift+PrintScreen is not PrintScreen"
        );
        assert_eq!(
            matcher.key_event(snapshot, true, Modifiers::default()),
            KeyAction::Fire(0)
        );
    }

    #[test]
    fn key_messages_map_to_directions() {
        assert_eq!(key_direction(WPARAM(WM_KEYDOWN as usize)), Some(true));
        assert_eq!(key_direction(WPARAM(WM_SYSKEYUP as usize)), Some(false));
        assert_eq!(key_direction(WPARAM(0x0200)), None);
    }
}
