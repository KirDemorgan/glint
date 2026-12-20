use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow,
};

/// Brings a window of this thread to the front with the keyboard.
///
/// Windows refuses the foreground to a process that did not receive the last input, which is
/// Glint's usual state: the capture hotkey is swallowed by its hook, and a second launch only
/// wakes the running copy. Sharing the input queue of the window that has the foreground for the
/// moment of activation lifts that lock. Use it only for windows the user just asked for.
pub fn bring_to_front(window: HWND) {
    // SAFETY: valid windows and threads; the input queues are detached again right away.
    unsafe {
        let foreground = GetForegroundWindow();
        let their_thread = GetWindowThreadProcessId(foreground, None);
        let our_thread = GetCurrentThreadId();
        let attached = their_thread != 0
            && their_thread != our_thread
            && AttachThreadInput(our_thread, their_thread, true).as_bool();
        let _ = BringWindowToTop(window);
        let _ = SetForegroundWindow(window);
        let _ = SetFocus(Some(window));
        if attached {
            let _ = AttachThreadInput(our_thread, their_thread, false);
        }
    }
}
