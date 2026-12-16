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

use crate::{Result, Win32Context};

/// The app mark: a blue rounded tile with a white viewfinder, as straight-alpha BGRA rows,
/// top row first. Drawn analytically so it stays crisp at any tray size.
#[must_use]
pub fn app_icon_pixels(size: u32) -> Vec<u8> {
    let edge = f64::from(size);
    let radius = edge * 0.24;
    let stroke = (edge * 0.085).max(1.0);
    let inset = edge * 0.27;
    let arm = edge * 0.16;
    let dot = (edge * 0.075).max(1.5);
    let center = edge / 2.0;

    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
            let tile = coverage(rounded_box(px - center, py - center, center, radius));
            let t = py / edge;
            let blue = mix([255.0, 132.0, 10.0], [230.0, 92.0, 94.0], t);
            let mark = coverage(viewfinder(px, py, edge, inset, arm, stroke))
                .max(coverage(((px - center).hypot(py - center)) - dot));
            let color = mix(blue, [255.0; 3], mark);
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "channels are clamped to 0..=255"
            )]
            let byte = |v: f64| v.round().clamp(0.0, 255.0) as u8;
            pixels.extend_from_slice(&[
                byte(color[0]),
                byte(color[1]),
                byte(color[2]),
                byte(tile * 255.0),
            ]);
        }
    }
    pixels
}

/// Signed distance to a centred rounded square of half-size `half`.
fn rounded_box(x: f64, y: f64, half: f64, radius: f64) -> f64 {
    let qx = x.abs() - half + radius;
    let qy = y.abs() - half + radius;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius
}

/// Distance to the four L-shaped corner brackets of the viewfinder.
fn viewfinder(px: f64, py: f64, side: f64, inset: f64, arm: f64, stroke: f64) -> f64 {
    let (lo, hi) = (inset, side - inset);
    let corners = [
        (lo, lo, 1.0, 1.0),
        (hi, lo, -1.0, 1.0),
        (lo, hi, 1.0, -1.0),
        (hi, hi, -1.0, -1.0),
    ];
    corners
        .iter()
        .map(|&(cx, cy, dx, dy)| {
            let horizontal = segment(px, py, cx, cy, cx + dx * arm, cy);
            let vertical = segment(px, py, cx, cy, cx, cy + dy * arm);
            horizontal.min(vertical) - stroke / 2.0
        })
        .fold(f64::INFINITY, f64::min)
}

fn segment(px: f64, py: f64, ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let (vx, vy) = (bx - ax, by - ay);
    let t = (((px - ax) * vx + (py - ay) * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
    (px - ax - vx * t).hypot(py - ay - vy * t)
}

fn coverage(distance: f64) -> f64 {
    (0.5 - distance).clamp(0.0, 1.0)
}

fn mix(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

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
