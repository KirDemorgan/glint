//! Topmost windows whose shape is the alpha channel of a bitmap: what is fully transparent lets
//! clicks through to the window below.

use std::cell::RefCell;
use std::sync::OnceLock;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC,
    SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, CreateWindowExW, DefWindowProcW, DestroyWindow, GWL_EXSTYLE, GetWindowLongPtrW,
    IDC_ARROW, LoadCursorW, MA_NOACTIVATE, RegisterClassExW, SW_SHOWNOACTIVATE,
    SetWindowDisplayAffinity, ShowWindow, ULW_ALPHA, UpdateLayeredWindow, WDA_EXCLUDEFROMCAPTURE,
    WM_KEYDOWN, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_RBUTTONUP, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, w};

const CLASS: PCWSTR = w!("GlintFloat");
const WHEEL_NOTCH: f64 = 120.0;

#[derive(Debug, thiserror::Error)]
pub enum FloatError {
    #[error("Windows API call `{call}` failed")]
    Win32 {
        call: &'static str,
        #[source]
        source: windows::core::Error,
    },
    #[error("the bitmap does not fit a window")]
    BadBitmap,
}

pub type Result<T> = std::result::Result<T, FloatError>;

/// Something a floating window received. Points are in the window's own pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FloatInput {
    Moved {
        x: f64,
        y: f64,
    },
    Pressed {
        x: f64,
        y: f64,
    },
    Released {
        x: f64,
        y: f64,
    },
    DoubleClicked,
    RightClicked,
    /// Notches of the wheel, positive away from the user.
    Wheel(f64),
    Key(VIRTUAL_KEY),
    Left,
}

/// How a floating window behaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FloatStyle {
    /// Clicks go to whatever is below, even where the window is opaque.
    pub click_through: bool,
    /// Screen captures show what is below instead.
    pub hidden_from_capture: bool,
    /// A click gives the window the keyboard.
    pub takes_focus: bool,
}

thread_local! {
    static INPUTS: RefCell<Vec<(isize, FloatInput)>> = const { RefCell::new(Vec::new()) };
}

fn point(lparam: LPARAM) -> (f64, f64) {
    (
        f64::from((lparam.0 & 0xFFFF) as i16),
        f64::from(((lparam.0 >> 16) & 0xFFFF) as i16),
    )
}

fn classify(message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<FloatInput> {
    let (x, y) = point(lparam);
    match message {
        WM_MOUSEMOVE => Some(FloatInput::Moved { x, y }),
        WM_LBUTTONDOWN => Some(FloatInput::Pressed { x, y }),
        WM_LBUTTONUP => Some(FloatInput::Released { x, y }),
        WM_LBUTTONDBLCLK => Some(FloatInput::DoubleClicked),
        WM_RBUTTONUP => Some(FloatInput::RightClicked),
        WM_MOUSEWHEEL => {
            let delta = f64::from((wparam.0 >> 16) as u16 as i16);
            Some(FloatInput::Wheel(delta / WHEEL_NOTCH))
        }
        WM_KEYDOWN => Some(FloatInput::Key(VIRTUAL_KEY(wparam.0 as u16))),
        WM_MOUSELEAVE => Some(FloatInput::Left),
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
        // SAFETY: reads a style of this live window.
        let style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        if style & WS_EX_NOACTIVATE.0 != 0 {
            return LRESULT(MA_NOACTIVATE as isize);
        }
    }
    if let Some(input) = classify(message, wparam, lparam) {
        // SAFETY: keeps the pointer while a button is held and asks for one WM_MOUSELEAVE.
        unsafe {
            match message {
                WM_LBUTTONDOWN => {
                    SetCapture(hwnd);
                }
                WM_LBUTTONUP => {
                    let _ = ReleaseCapture();
                }
                WM_MOUSEMOVE => {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    let _ = TrackMouseEvent(&raw mut track);
                }
                _ => {}
            }
        }
        INPUTS.with_borrow_mut(|inputs| inputs.push((hwnd.0 as isize, input)));
        return LRESULT(0);
    }
    // SAFETY: default handling for everything else.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// The pixels a window shows: premultiplied BGRA, top row first.
#[derive(Debug, Clone, Copy)]
pub struct Bitmap<'a> {
    pub width: u32,
    pub height: u32,
    pub pixels: &'a [u8],
}

/// A window on the thread that made it, hidden until its first [`Self::show`].
#[derive(Debug)]
pub struct FloatWindow {
    hwnd: HWND,
    dc: HDC,
    content: Option<(HBITMAP, SIZE)>,
}

impl FloatWindow {
    pub fn create(title: &str, style: FloatStyle) -> Result<Self> {
        let hwnd = create_window(title, style)?;
        if style.hidden_from_capture {
            // SAFETY: a window of this process, just created.
            if let Err(error) = unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) } {
                tracing::warn!(%error, "a floating window will be visible in captures");
            }
        }
        Ok(Self {
            hwnd,
            // SAFETY: a memory DC, freed on drop.
            dc: unsafe { CreateCompatibleDC(None) },
            content: None,
        })
    }

    #[must_use]
    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    /// What the window received since the last call.
    #[must_use]
    pub fn take_inputs(&self) -> Vec<FloatInput> {
        let key = self.hwnd.0 as isize;
        INPUTS.with_borrow_mut(|inputs| {
            let (mine, others) = std::mem::take(inputs)
                .into_iter()
                .partition::<Vec<_>, _>(|(owner, _)| *owner == key);
            *inputs = others;
            mine.into_iter().map(|(_, input)| input).collect()
        })
    }

    /// Shows `bitmap` with its top-left corner at `(x, y)` on the desktop.
    pub fn show(&mut self, bitmap: Bitmap, (x, y): (i32, i32), opacity: u8) -> Result<()> {
        let made = dib_section(self.dc, bitmap)?;
        // SAFETY: selects the new bitmap, which frees the previous one to be deleted.
        unsafe { SelectObject(self.dc, made.0.into()) };
        if let Some((old, _)) = self.content.replace(made) {
            // SAFETY: made by `dib_section` and no longer selected.
            let _ = unsafe { DeleteObject(old.into()) };
        }
        self.place((x, y), opacity)
    }

    /// Moves the window or changes its opacity, keeping what it shows.
    pub fn place(&self, (x, y): (i32, i32), opacity: u8) -> Result<()> {
        let Some((_, size)) = self.content else {
            return Err(FloatError::BadBitmap);
        };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: opacity,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let (destination, source) = (POINT { x, y }, POINT::default());
        // SAFETY: the window, DC and bitmap live as long as `self`.
        unsafe {
            UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&raw const destination),
                Some(&raw const size),
                Some(self.dc),
                Some(&raw const source),
                COLORREF(0),
                Some(&raw const blend),
                ULW_ALPHA,
            )
            .map_err(|source| FloatError::Win32 {
                call: "UpdateLayeredWindow",
                source,
            })?;
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        Ok(())
    }
}

impl Drop for FloatWindow {
    fn drop(&mut self) {
        // SAFETY: frees what this window made; the DC goes first, which releases the bitmap.
        unsafe {
            let _ = DeleteDC(self.dc);
            if let Some((bitmap, _)) = self.content {
                let _ = DeleteObject(bitmap.into());
            }
            let _ = DestroyWindow(self.hwnd);
        }
        let _ = self.take_inputs();
    }
}

fn create_window(title: &str, style: FloatStyle) -> Result<HWND> {
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    let win32 = |call| move |source| FloatError::Win32 { call, source };
    let mut ex_style = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_TOPMOST;
    if !style.takes_focus {
        ex_style |= WS_EX_NOACTIVATE;
    }
    if style.click_through {
        ex_style |= WS_EX_TRANSPARENT;
    }
    // SAFETY: registers the class once and creates a hidden popup owned by this thread.
    unsafe {
        let instance = GetModuleHandleW(None).map_err(win32("GetModuleHandleW"))?;
        let registered = *REGISTERED.get_or_init(|| {
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_DBLCLKS,
                lpfnWndProc: Some(window_proc),
                hInstance: instance.into(),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                lpszClassName: CLASS,
                ..WNDCLASSEXW::default()
            };
            RegisterClassExW(&raw const class) != 0
        });
        if !registered {
            return Err(win32("RegisterClassExW")(
                windows::core::Error::from_thread(),
            ));
        }
        CreateWindowExW(
            ex_style,
            CLASS,
            &HSTRING::from(title),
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

fn dib_section(dc: HDC, bitmap: Bitmap) -> Result<(HBITMAP, SIZE)> {
    let size = SIZE {
        cx: i32::try_from(bitmap.width).map_err(|_| FloatError::BadBitmap)?,
        cy: i32::try_from(bitmap.height).map_err(|_| FloatError::BadBitmap)?,
    };
    let expected = bitmap.width as usize * bitmap.height as usize * 4;
    if expected == 0 || bitmap.pixels.len() != expected {
        return Err(FloatError::BadBitmap);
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
        let made = CreateDIBSection(
            Some(dc),
            &raw const info,
            DIB_RGB_COLORS,
            &raw mut bits,
            None,
            0,
        )
        .map_err(|source| FloatError::Win32 {
            call: "CreateDIBSection",
            source,
        })?;
        std::ptr::copy_nonoverlapping(bitmap.pixels.as_ptr(), bits.cast::<u8>(), expected);
        Ok((made, size))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;

    fn at(x: i16, y: i16) -> LPARAM {
        LPARAM((x as u16 as isize) | ((y as u16 as isize) << 16))
    }

    #[test]
    fn messages_become_inputs() {
        let none = WPARAM(0);
        assert_eq!(
            classify(WM_LBUTTONDOWN, none, at(-3, 40)),
            Some(FloatInput::Pressed { x: -3.0, y: 40.0 })
        );
        let two_down = WPARAM(((-240_i16) as u16 as usize) << 16);
        assert_eq!(
            classify(WM_MOUSEWHEEL, two_down, at(0, 0)),
            Some(FloatInput::Wheel(-2.0))
        );
        assert_eq!(
            classify(WM_KEYDOWN, WPARAM(usize::from(VK_ESCAPE.0)), at(0, 0)),
            Some(FloatInput::Key(VK_ESCAPE))
        );
        assert_eq!(classify(0x0010, none, at(0, 0)), None);
    }

    #[test]
    fn a_bitmap_has_to_match_its_size() {
        let mut window = FloatWindow::create("test", FloatStyle::default()).unwrap();
        for (width, pixels) in [(2, &[0; 4][..]), (0, &[])] {
            let bitmap = Bitmap {
                width,
                height: 1,
                pixels,
            };
            assert!(matches!(
                window.show(bitmap, (0, 0), 255),
                Err(FloatError::BadBitmap)
            ));
        }
        assert!(matches!(
            window.place((0, 0), 255),
            Err(FloatError::BadBitmap)
        ));
    }
}
