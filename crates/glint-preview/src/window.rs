use std::cell::RefCell;
use std::sync::OnceLock;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC,
    HGDIOBJ, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, KillTimer, MA_NOACTIVATE, RegisterClassExW,
    SW_SHOWNOACTIVATE, SetTimer, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use crate::card::PointerInput;
use crate::{PreviewError, Result};

const CLASS: PCWSTR = w!("GlintPreview");
const FRAME_TIMER: usize = 1;
const FRAME_INTERVAL_MS: u32 = 15;

/// Something the card's window received.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum WindowInput {
    Pointer(PointerInput),
    Tick,
}

thread_local! {
    static INPUTS: RefCell<Vec<(isize, WindowInput)>> = const { RefCell::new(Vec::new()) };
}

/// Inputs for the window `hwnd` received since the last call; other windows' inputs stay.
pub(crate) fn take_inputs(hwnd: HWND) -> Vec<WindowInput> {
    let key = hwnd.0 as isize;
    INPUTS.with_borrow_mut(|inputs| {
        let (mine, others) = std::mem::take(inputs)
            .into_iter()
            .partition::<Vec<_>, _>(|(owner, _)| *owner == key);
        *inputs = others;
        mine.into_iter().map(|(_, input)| input).collect()
    })
}

fn window_point(lparam: LPARAM) -> (f64, f64) {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "signed words of the position"
    )]
    let (x, y) = (
        (lparam.0 & 0xFFFF) as i16,
        ((lparam.0 >> 16) & 0xFFFF) as i16,
    );
    (f64::from(x), f64::from(y))
}

pub(crate) fn classify(message: u32, lparam: LPARAM) -> Option<WindowInput> {
    let pointer = |make: fn(f64, f64) -> PointerInput| {
        let (x, y) = window_point(lparam);
        Some(WindowInput::Pointer(make(x, y)))
    };
    match message {
        WM_MOUSEMOVE => pointer(|x, y| PointerInput::Moved { x, y }),
        WM_LBUTTONDOWN => pointer(|x, y| PointerInput::Pressed { x, y }),
        WM_LBUTTONUP => pointer(|x, y| PointerInput::Released { x, y }),
        WM_MOUSELEAVE => Some(WindowInput::Pointer(PointerInput::Left)),
        WM_TIMER => Some(WindowInput::Tick),
        _ => None,
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_MOUSEACTIVATE {
        return LRESULT(MA_NOACTIVATE as isize);
    }
    if let Some(input) = classify(message, lparam) {
        // SAFETY: keeps pointer messages coming while the button is held, so a drag that leaves
        // the card before it is recognised, or a release outside it, still reaches the card.
        unsafe {
            match message {
                WM_LBUTTONDOWN => {
                    SetCapture(hwnd);
                }
                WM_LBUTTONUP => {
                    let _ = ReleaseCapture();
                }
                _ => {}
            }
        }
        if message == WM_MOUSEMOVE {
            let mut track = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: asks for one WM_MOUSELEAVE for this window.
            let _ = unsafe { TrackMouseEvent(&raw mut track) };
        }
        INPUTS.with_borrow_mut(|inputs| inputs.push((hwnd.0 as isize, input)));
        return LRESULT(0);
    }
    // SAFETY: default handling for everything else.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// A topmost, never-activated layered window that shows one of two prepared bitmaps.
#[derive(Debug)]
pub(crate) struct CardWindow {
    hwnd: HWND,
    dc: HDC,
    plain: HBITMAP,
    hovered: HBITMAP,
    original: HGDIOBJ,
    size: SIZE,
}

impl CardWindow {
    /// `plain` and `hovered` are premultiplied BGRA, `width` × `height`, top row first.
    pub(crate) fn create(width: u32, height: u32, plain: &[u8], hovered: &[u8]) -> Result<Self> {
        let size = SIZE {
            cx: i32::try_from(width).map_err(|_| PreviewError::TooLarge)?,
            cy: i32::try_from(height).map_err(|_| PreviewError::TooLarge)?,
        };
        let hwnd = create_window()?;
        // SAFETY: the DC and bitmaps are owned by the returned value and freed on drop.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let plain = bitmap(dc, size, plain);
            let hovered = bitmap(dc, size, hovered);
            let (plain, hovered) = match (plain, hovered) {
                (Ok(plain), Ok(hovered)) => (plain, hovered),
                (plain, hovered) => {
                    for made in [plain.as_ref().ok(), hovered.as_ref().ok()]
                        .into_iter()
                        .flatten()
                    {
                        let _ = DeleteObject((*made).into());
                    }
                    let _ = DeleteDC(dc);
                    let _ = DestroyWindow(hwnd);
                    return Err(plain.and(hovered).err().unwrap_or(PreviewError::TooLarge));
                }
            };
            let original = SelectObject(dc, plain.into());
            let _ = SetTimer(Some(hwnd), FRAME_TIMER, FRAME_INTERVAL_MS, None);
            Ok(Self {
                hwnd,
                dc,
                plain,
                hovered,
                original,
                size,
            })
        }
    }

    pub(crate) fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// Shows the window with its top-left corner at `(x, y)` in desktop pixels.
    pub(crate) fn present(&self, x: i32, y: i32, opacity: u8, hovered: bool) -> Result<()> {
        let bitmap = if hovered { self.hovered } else { self.plain };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: opacity,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let destination = POINT { x, y };
        let source = POINT::default();
        // SAFETY: the DC, bitmaps and window are alive for the lifetime of `self`.
        unsafe {
            SelectObject(self.dc, bitmap.into());
            UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&raw const destination),
                Some(&raw const self.size),
                Some(self.dc),
                Some(&raw const source),
                COLORREF(0),
                Some(&raw const blend),
                ULW_ALPHA,
            )
            .map_err(|source| PreviewError::Win32 {
                call: "UpdateLayeredWindow",
                source,
            })?;
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        Ok(())
    }
}

impl Drop for CardWindow {
    fn drop(&mut self) {
        // SAFETY: frees what `create` made, in reverse order.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), FRAME_TIMER);
            SelectObject(self.dc, self.original);
            let _ = DeleteObject(self.plain.into());
            let _ = DeleteObject(self.hovered.into());
            let _ = DeleteDC(self.dc);
            let _ = DestroyWindow(self.hwnd);
        }
        let _ = take_inputs(self.hwnd);
    }
}

fn create_window() -> Result<HWND> {
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    let win32 = |call| move |source| PreviewError::Win32 { call, source };
    // SAFETY: registers the class once and creates a hidden popup owned by this thread.
    unsafe {
        let instance = GetModuleHandleW(None).map_err(win32("GetModuleHandleW"))?;
        let registered = *REGISTERED.get_or_init(|| {
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(window_proc),
                hInstance: instance.into(),
                lpszClassName: CLASS,
                ..WNDCLASSEXW::default()
            };
            RegisterClassExW(&raw const class) != 0
        });
        if !registered {
            return Err(PreviewError::Win32 {
                call: "RegisterClassExW",
                source: windows::core::Error::from_thread(),
            });
        }
        CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            CLASS,
            w!("Glint preview"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .map_err(win32("CreateWindowExW"))
    }
}

/// A top-down 32-bit DIB section holding `pixels`.
unsafe fn bitmap(dc: HDC, size: SIZE, pixels: &[u8]) -> Result<HBITMAP> {
    let expected = size.cx as usize * size.cy as usize * 4;
    if pixels.len() != expected {
        return Err(PreviewError::TooLarge);
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size.cx,
            biHeight: -size.cy,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..BITMAPINFOHEADER::default()
        },
        ..BITMAPINFO::default()
    };
    let mut bits = std::ptr::null_mut();
    // SAFETY: the section is `expected` bytes long, as checked above.
    unsafe {
        let bitmap = CreateDIBSection(
            Some(dc),
            &raw const info,
            DIB_RGB_COLORS,
            &raw mut bits,
            None,
            0,
        )
        .map_err(|source| PreviewError::Win32 {
            call: "CreateDIBSection",
            source,
        })?;
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), expected);
        Ok(bitmap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lparam(x: i16, y: i16) -> LPARAM {
        LPARAM((x as u16 as isize) | ((y as u16 as isize) << 16))
    }

    #[test]
    fn mouse_messages_become_pointer_inputs() {
        assert_eq!(
            classify(WM_MOUSEMOVE, lparam(12, 30)),
            Some(WindowInput::Pointer(PointerInput::Moved {
                x: 12.0,
                y: 30.0
            }))
        );
        assert_eq!(
            classify(WM_LBUTTONDOWN, lparam(-3, 4)),
            Some(WindowInput::Pointer(PointerInput::Pressed {
                x: -3.0,
                y: 4.0
            }))
        );
        assert_eq!(
            classify(WM_LBUTTONUP, lparam(5, 6)),
            Some(WindowInput::Pointer(PointerInput::Released {
                x: 5.0,
                y: 6.0
            }))
        );
        assert_eq!(
            classify(WM_MOUSELEAVE, LPARAM(0)),
            Some(WindowInput::Pointer(PointerInput::Left))
        );
        assert_eq!(classify(WM_TIMER, LPARAM(0)), Some(WindowInput::Tick));
        assert_eq!(classify(0x0010, LPARAM(0)), None);
    }

    #[test]
    fn inputs_are_kept_apart_per_window() {
        INPUTS.with_borrow_mut(|inputs| {
            inputs.push((1, WindowInput::Tick));
            inputs.push((2, WindowInput::Pointer(PointerInput::Left)));
            inputs.push((1, WindowInput::Pointer(PointerInput::Left)));
        });
        assert_eq!(
            take_inputs(HWND(1 as _)),
            [WindowInput::Tick, WindowInput::Pointer(PointerInput::Left)]
        );
        assert_eq!(take_inputs(HWND(1 as _)), []);
        assert_eq!(
            take_inputs(HWND(2 as _)),
            [WindowInput::Pointer(PointerInput::Left)]
        );
    }
}
