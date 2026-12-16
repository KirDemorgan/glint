use std::num::NonZeroIsize;
use std::sync::OnceLock;

use glint_platform::{Rect, WindowId};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow,
    GetForegroundWindow, GetWindowThreadProcessId, IDC_CROSS, LoadCursorW, RegisterClassExW,
    SW_SHOWNOACTIVATE, SetForegroundWindow, ShowWindow, WM_ERASEBKGND, WNDCLASSEXW,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{BOOL, PCWSTR, w};

use crate::{OverlayError, Result, Win32Context};

const CLASS_NAME: PCWSTR = w!("GlintOverlay");

/// A borderless topmost window covering one monitor, destroyed on drop.
#[derive(Debug)]
pub(crate) struct OverlayWindow {
    hwnd: HWND,
}

impl OverlayWindow {
    /// Creates the window hidden from view (cloaked) so nothing shows until the first frame is
    /// presented.
    pub(crate) fn create(bounds: Rect) -> Result<Self> {
        register_class()?;
        // SAFETY: the class is registered and every pointer argument is null or static.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                CLASS_NAME,
                w!("Glint"),
                WS_POPUP,
                bounds.left,
                bounds.top,
                bounds.width() as i32,
                bounds.height() as i32,
                None,
                None,
                None,
                None,
            )
        }
        .context("CreateWindowExW")?;
        let window = Self { hwnd };
        window.set_cloaked(true)?;
        // SAFETY: valid window owned by `window`.
        let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        Ok(window)
    }

    pub(crate) fn id(&self) -> WindowId {
        WindowId(self.hwnd.0 as isize)
    }

    pub(crate) fn handle(&self) -> NonZeroIsize {
        NonZeroIsize::new(self.hwnd.0 as isize).expect("CreateWindowExW never returns null")
    }

    pub(crate) fn set_cloaked(&self, cloaked: bool) -> Result<()> {
        let value = BOOL::from(cloaked);
        // SAFETY: `value` is a live BOOL and its size is passed.
        unsafe {
            DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_CLOAK,
                (&raw const value).cast(),
                size_of::<BOOL>() as u32,
            )
        }
        .context("DwmSetWindowAttribute(DWMWA_CLOAK)")
    }

    /// Takes the keyboard so Escape, Enter and the drag modifiers reach the overlay.
    ///
    /// Windows refuses the foreground to a background process, and the capture hotkey never
    /// reaches Glint as input because the hook swallows it. Sharing the input queue of the window
    /// that has the foreground for the moment of activation lifts that lock.
    pub(crate) fn focus(&self) {
        // SAFETY: valid windows and threads; the input queues are detached again right away.
        unsafe {
            let foreground = GetForegroundWindow();
            let their_thread = GetWindowThreadProcessId(foreground, None);
            let our_thread = GetCurrentThreadId();
            let attached = their_thread != 0
                && their_thread != our_thread
                && AttachThreadInput(our_thread, their_thread, true).as_bool();
            let _ = BringWindowToTop(self.hwnd);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(Some(self.hwnd));
            if attached {
                let _ = AttachThreadInput(our_thread, their_thread, false);
            }
        }
    }
}

impl Drop for OverlayWindow {
    fn drop(&mut self) {
        // SAFETY: the window was created by this thread and is destroyed exactly once.
        if let Err(error) = unsafe { DestroyWindow(self.hwnd) } {
            tracing::warn!(%error, "overlay window was already destroyed");
        }
    }
}

fn register_class() -> Result<()> {
    static REGISTERED: OnceLock<std::result::Result<(), String>> = OnceLock::new();
    REGISTERED
        .get_or_init(|| {
            // SAFETY: plain lookups of this module and a system cursor.
            let (instance, cursor) = unsafe {
                (
                    GetModuleHandleW(None).map_err(|e| e.to_string())?,
                    LoadCursorW(None, IDC_CROSS).map_err(|e| e.to_string())?,
                )
            };
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(window_proc),
                hInstance: instance.into(),
                hCursor: cursor,
                lpszClassName: CLASS_NAME,
                ..Default::default()
            };
            // SAFETY: `class` is fully initialised and its strings are static.
            if unsafe { RegisterClassExW(&raw const class) } == 0 {
                return Err(windows::core::Error::from_thread().to_string());
            }
            Ok(())
        })
        .clone()
        .map_err(OverlayError::ClassRegistration)
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_ERASEBKGND => LRESULT(1),
        _ if crate::input::handle_message(hwnd, message, wparam, lparam) => LRESULT(0),
        // SAFETY: forwarding the unmodified message to the default procedure.
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}
