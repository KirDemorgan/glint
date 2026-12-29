use std::cell::RefCell;

use glint_platform::Point;
use glint_render::CaptureMode;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, VIRTUAL_KEY, VK_0, VK_C, VK_CONTROL, VK_DOWN,
    VK_ESCAPE, VK_LEFT, VK_MENU, VK_NUMPAD0, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetCursorPos, SetCursorPos, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_RBUTTONUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

use crate::DragModifiers;

/// User input the overlay reacts to, with pointer positions in virtual-desktop pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Input {
    Moved(Point),
    Pressed(Point),
    Released(Point),
    /// A modifier key changed; the drag has to be recomputed at the same pointer position.
    ModifiersChanged,
    Confirm,
    Cancel,
    /// Copy the colour under the loupe.
    CopyColor,
    /// The number key of a capture mode.
    Mode(CaptureMode),
    /// Move the pointer by this many pixels.
    Nudge(i32, i32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Moved,
    Pressed,
    Released,
    ModifiersChanged,
    Confirm,
    Cancel,
    CopyColor,
    Mode(CaptureMode),
    Nudge(i32, i32),
}

thread_local! {
    static QUEUE: RefCell<Vec<Input>> = const { RefCell::new(Vec::new()) };
}

/// Takes the inputs the window procedure queued since the last call.
pub(crate) fn drain() -> Vec<Input> {
    QUEUE.with_borrow_mut(std::mem::take)
}

/// Queues the input carried by a window message. Returns whether the message was consumed.
pub(crate) fn handle_message(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> bool {
    let Some(kind) = classify(message, wparam) else {
        return false;
    };
    let input = match kind {
        Kind::Moved => Input::Moved(screen_point(hwnd, lparam)),
        Kind::Pressed => {
            // SAFETY: capturing the pointer for a window owned by this thread.
            unsafe { SetCapture(hwnd) };
            Input::Pressed(screen_point(hwnd, lparam))
        }
        Kind::Released => {
            // SAFETY: releases this thread's capture; failure means it was already gone.
            let _ = unsafe { ReleaseCapture() };
            Input::Released(screen_point(hwnd, lparam))
        }
        Kind::ModifiersChanged => Input::ModifiersChanged,
        Kind::Confirm => Input::Confirm,
        Kind::Cancel => Input::Cancel,
        Kind::CopyColor => Input::CopyColor,
        Kind::Mode(mode) => Input::Mode(mode),
        Kind::Nudge(dx, dy) => Input::Nudge(dx, dy),
    };
    QUEUE.with_borrow_mut(|queue| queue.push(input));
    true
}

/// Modifier keys as they are right now.
pub(crate) fn modifiers() -> DragModifiers {
    DragModifiers {
        square: key_down(VK_SHIFT),
        from_center: key_down(VK_MENU),
        pan: key_down(VK_SPACE),
    }
}

fn classify(message: u32, wparam: WPARAM) -> Option<Kind> {
    let key = VIRTUAL_KEY(wparam.0 as u16);
    match message {
        WM_MOUSEMOVE => Some(Kind::Moved),
        WM_LBUTTONDOWN => Some(Kind::Pressed),
        WM_LBUTTONUP => Some(Kind::Released),
        WM_RBUTTONUP => Some(Kind::Cancel),
        WM_KEYDOWN | WM_SYSKEYDOWN if key == VK_ESCAPE => Some(Kind::Cancel),
        WM_KEYDOWN if key == VK_RETURN => Some(Kind::Confirm),
        WM_KEYDOWN if key == VK_C => Some(Kind::CopyColor),
        // Alt arrives as a system key; consuming it also keeps the system menu from activating.
        WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP if is_modifier(key) => {
            Some(Kind::ModifiersChanged)
        }
        WM_KEYDOWN => arrow(key)
            .map(|(dx, dy)| Kind::Nudge(dx, dy))
            .or_else(|| numbered_mode(key).map(Kind::Mode)),
        _ => None,
    }
}

fn arrow(key: VIRTUAL_KEY) -> Option<(i32, i32)> {
    match key {
        VK_LEFT => Some((-1, 0)),
        VK_RIGHT => Some((1, 0)),
        VK_UP => Some((0, -1)),
        VK_DOWN => Some((0, 1)),
        _ => None,
    }
}

/// Moves the pointer on the screen, which reports back as an ordinary move.
pub(crate) fn nudge_pointer(dx: i32, dy: i32) {
    let mut point = POINT::default();
    // SAFETY: `point` is a live out-parameter.
    let moved = unsafe {
        GetCursorPos(&raw mut point).and_then(|()| SetCursorPos(point.x + dx, point.y + dy))
    };
    if let Err(error) = moved {
        tracing::debug!(%error, "could not move the pointer");
    }
}

/// The capture mode a number key chooses, on the main row or the keypad.
fn numbered_mode(key: VIRTUAL_KEY) -> Option<CaptureMode> {
    [VK_0, VK_NUMPAD0]
        .iter()
        .filter_map(|zero| key.0.checked_sub(zero.0))
        .find_map(|number| CaptureMode::from_number(usize::from(number)))
}

/// Client coordinates packed in `lparam`, converted to virtual-desktop coordinates.
fn screen_point(hwnd: HWND, lparam: LPARAM) -> Point {
    let mut point = POINT {
        x: i32::from(lparam.0 as i16),
        y: i32::from((lparam.0 >> 16) as i16),
    };
    // SAFETY: `point` is a live in/out parameter for a window of this thread.
    let _ = unsafe { ClientToScreen(hwnd, &raw mut point) };
    Point::new(point.x, point.y)
}

fn is_modifier(key: VIRTUAL_KEY) -> bool {
    [VK_SHIFT, VK_MENU, VK_SPACE, VK_CONTROL].contains(&key)
}

/// Whether Ctrl is held, which brings up the loupe.
pub(crate) fn control_down() -> bool {
    key_down(VK_CONTROL)
}

fn key_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: reads this thread's keyboard state.
    let state = unsafe { GetKeyState(i32::from(key.0)) };
    state < 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_A;
    use windows::Win32::UI::WindowsAndMessaging::{WM_CHAR, WM_RBUTTONDOWN};

    fn key(code: VIRTUAL_KEY) -> WPARAM {
        WPARAM(usize::from(code.0))
    }

    #[test]
    fn pointer_messages_map_to_pointer_inputs() {
        assert_eq!(classify(WM_MOUSEMOVE, WPARAM(0)), Some(Kind::Moved));
        assert_eq!(classify(WM_LBUTTONDOWN, WPARAM(0)), Some(Kind::Pressed));
        assert_eq!(classify(WM_LBUTTONUP, WPARAM(0)), Some(Kind::Released));
    }

    #[test]
    fn c_copies_the_loupe_colour_and_ctrl_redraws() {
        assert_eq!(classify(WM_KEYDOWN, key(VK_C)), Some(Kind::CopyColor));
        assert_eq!(
            classify(WM_KEYDOWN, key(VK_CONTROL)),
            Some(Kind::ModifiersChanged)
        );
        assert_eq!(
            classify(WM_KEYUP, key(VK_CONTROL)),
            Some(Kind::ModifiersChanged)
        );
    }

    #[test]
    fn escape_and_right_click_cancel_enter_confirms() {
        assert_eq!(classify(WM_KEYDOWN, key(VK_ESCAPE)), Some(Kind::Cancel));
        assert_eq!(classify(WM_SYSKEYDOWN, key(VK_ESCAPE)), Some(Kind::Cancel));
        assert_eq!(classify(WM_RBUTTONUP, WPARAM(0)), Some(Kind::Cancel));
        assert_eq!(classify(WM_KEYDOWN, key(VK_RETURN)), Some(Kind::Confirm));
    }

    #[test]
    fn modifier_keys_refresh_the_drag_both_ways() {
        for code in [VK_SHIFT, VK_MENU, VK_SPACE] {
            for message in [WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP] {
                assert_eq!(classify(message, key(code)), Some(Kind::ModifiersChanged));
            }
        }
    }

    #[test]
    fn number_keys_choose_the_mode() {
        for zero in [VK_0, VK_NUMPAD0] {
            let press = |number: u16| classify(WM_KEYDOWN, key(VIRTUAL_KEY(zero.0 + number)));
            assert_eq!(press(1), Some(Kind::Mode(CaptureMode::Screenshot)));
            assert_eq!(press(3), Some(Kind::Mode(CaptureMode::Text)));
            assert_eq!(press(0), None);
            assert_eq!(press(5), Some(Kind::Mode(CaptureMode::Scrolling)));
            assert_eq!(press(6), None);
        }
    }

    #[test]
    fn arrow_keys_nudge_the_pointer() {
        for (code, dx, dy) in [
            (VK_LEFT, -1, 0),
            (VK_RIGHT, 1, 0),
            (VK_UP, 0, -1),
            (VK_DOWN, 0, 1),
        ] {
            assert_eq!(classify(WM_KEYDOWN, key(code)), Some(Kind::Nudge(dx, dy)));
        }
    }

    #[test]
    fn unrelated_messages_pass_through() {
        assert_eq!(classify(WM_KEYDOWN, key(VK_A)), None);
        assert_eq!(classify(WM_CHAR, key(VK_A)), None);
        assert_eq!(classify(WM_RBUTTONDOWN, WPARAM(0)), None);
    }
}
