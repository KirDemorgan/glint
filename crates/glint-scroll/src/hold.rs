//! What a scrolling capture takes from the rest of the desktop while it runs.

use glint_platform::{Point, Rect};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VIRTUAL_KEY, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, SetCursorPos, SetForegroundWindow};

use crate::Target;
use crate::panel::Button;

const KEYS: [(i32, VIRTUAL_KEY, Button); 2] =
    [(1, VK_RETURN, Button::Done), (2, VK_ESCAPE, Button::Cancel)];

/// Brings the page to the front, puts the pointer on it, where the wheel turns, and gives Enter and Esc to the panel,
/// which never has the keyboard. Dropping it undoes both.
#[derive(Debug)]
pub struct Hold {
    before: POINT,
    page: Rect,
}

impl Hold {
    #[must_use]
    pub fn on(target: &Target) -> Self {
        for (id, key, _) in KEYS {
            // SAFETY: a hotkey of this thread, removed on drop.
            let registered = unsafe { RegisterHotKey(None, id, MOD_NOREPEAT, u32::from(key.0)) };
            if let Err(error) = registered {
                tracing::warn!(%error, id, "a key is taken; the panel's buttons still work");
            }
        }
        let mut before = POINT::default();
        let center = target.center();
        // SAFETY: `before` is a live out-parameter; a window that is gone is not brought up.
        unsafe {
            let _ = SetForegroundWindow(target.window.hwnd());
            let _ = GetCursorPos(&raw mut before);
            let _ = SetCursorPos(center.x, center.y);
        }
        Self {
            before,
            page: target.area,
        }
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        let mut now = POINT::default();
        // SAFETY: removes this thread's hotkeys and puts the pointer back, unless the user has
        // taken it elsewhere.
        unsafe {
            for (id, ..) in KEYS {
                let _ = UnregisterHotKey(None, id);
            }
            if GetCursorPos(&raw mut now).is_ok() && self.page.contains(Point::new(now.x, now.y)) {
                let _ = SetCursorPos(self.before.x, self.before.y);
            }
        }
    }
}

/// The button a held key stands for.
pub(crate) fn button(id: i32) -> Option<Button> {
    KEYS.into_iter()
        .find_map(|(known, _, button)| (known == id).then_some(button))
}
