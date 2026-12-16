use std::num::NonZeroIsize;
use std::sync::OnceLock;

use glint_platform::{Rect, WindowId};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{SetFocus, VK_ESCAPE};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, IDC_CROSS, LoadCursorW,
    PostQuitMessage, RegisterClassExW, SW_SHOWNOACTIVATE, SetForegroundWindow, ShowWindow,
    WM_ERASEBKGND, WM_KEYDOWN, WM_RBUTTONUP, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_POPUP,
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

    pub(crate) fn focus(&self) {
        // SAFETY: valid window; failure only means another app keeps the foreground.
        unsafe {
            let _ = SetForegroundWindow(self.hwnd);
            let _ = SetFocus(Some(self.hwnd));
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
        WM_KEYDOWN if wparam.0 == usize::from(VK_ESCAPE.0) => dismiss(),
        WM_RBUTTONUP => dismiss(),
        // SAFETY: forwarding the unmodified message to the default procedure.
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn dismiss() -> LRESULT {
    // SAFETY: posts WM_QUIT to this thread's queue.
    unsafe { PostQuitMessage(0) };
    LRESULT(0)
}
