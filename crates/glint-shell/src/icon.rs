use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
    DeleteObject,
};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, DestroyIcon, HICON, ICON_BIG, ICON_SMALL, ICONINFO, SM_CXSMICON,
    SendMessageW, WM_SETICON,
};

pub use crate::icon_art::app_icon_pixels;
use crate::{Result, Win32Context};

/// A Windows icon handle that is destroyed on drop.
#[derive(Debug)]
pub struct Icon(pub HICON);

impl Icon {
    /// Side of a notification-area icon at the system DPI, in pixels.
    #[must_use]
    pub fn tray_size() -> u32 {
        // SAFETY: plain metric queries.
        let size = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()) };
        u32::try_from(size)
            .ok()
            .filter(|&size| size > 0)
            .unwrap_or(16)
    }

    /// The app mark at `size` pixels square.
    pub fn app(size: u32) -> Result<Self> {
        let pixels = app_icon_pixels(size);
        #[expect(clippy::cast_possible_wrap, reason = "icon sizes are tiny")]
        let extent = size as i32;
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: extent,
                biHeight: -extent,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..BITMAPINFOHEADER::default()
            },
            ..BITMAPINFO::default()
        };
        // SAFETY: the DIB section is sized for `pixels`; both bitmaps are copied into the icon
        // by CreateIconIndirect and deleted right after.
        unsafe {
            let mut bits = std::ptr::null_mut();
            let color = CreateDIBSection(
                None,
                &raw const info,
                DIB_RGB_COLORS,
                &raw mut bits,
                None,
                0,
            )
            .context("CreateDIBSection")?;
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), pixels.len());
            let mask = CreateBitmap(extent, extent, 1, 1, None);
            let info = ICONINFO {
                fIcon: true.into(),
                hbmMask: mask,
                hbmColor: color,
                ..ICONINFO::default()
            };
            let icon = CreateIconIndirect(&raw const info);
            let _ = DeleteObject(color.into());
            let _ = DeleteObject(mask.into());
            Ok(Self(icon.context("CreateIconIndirect")?))
        }
    }
}

/// Gives a window the app mark in its title bar and on the taskbar. The icons must outlive it.
pub fn set_window_icons(window: HWND, small: &Icon, big: &Icon) {
    for (kind, icon) in [(ICON_SMALL, small), (ICON_BIG, big)] {
        // SAFETY: the window keeps only the handle; the caller keeps the icon alive.
        unsafe {
            SendMessageW(
                window,
                WM_SETICON,
                Some(WPARAM(kind as usize)),
                Some(LPARAM(icon.0.0 as isize)),
            );
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateIconIndirect and is not used after this.
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(pixels: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let offset = ((y * size + x) * 4) as usize;
        pixels[offset..offset + 4].try_into().unwrap()
    }

    #[test]
    fn tile_is_rounded_blue_with_a_white_mark() {
        let size = 64;
        let pixels = app_icon_pixels(size);
        assert_eq!(pixels.len(), 64 * 64 * 4);
        assert_eq!(
            at(&pixels, size, 0, 0)[3],
            0,
            "corner is outside the rounded tile"
        );
        let edge = at(&pixels, size, 32, 3);
        assert_eq!(edge[3], 255);
        assert!(edge[0] > 200 && edge[2] < 60, "blue tile, got {edge:?}");
        assert_eq!(
            at(&pixels, size, 32, 32),
            [255, 255, 255, 255],
            "centre dot"
        );
        let bracket = at(&pixels, size, 18, 18);
        assert!(
            bracket[..3].iter().all(|&c| c > 230),
            "viewfinder corner, got {bracket:?}"
        );
        assert!(
            at(&pixels, size, 26, 32)[2] < 120,
            "between dot and bracket is blue"
        );
    }

    #[test]
    fn small_sizes_still_draw_every_part() {
        let pixels = app_icon_pixels(16);
        assert_eq!(at(&pixels, 16, 8, 8)[..3], [255, 255, 255]);
        assert_eq!(at(&pixels, 16, 0, 0)[3], 0);
    }

    #[test]
    fn creates_a_windows_icon() {
        assert!((16..=64).contains(&Icon::tray_size()));
        let icon = Icon::app(Icon::tray_size()).unwrap();
        assert!(!icon.0.is_invalid());
    }
}
