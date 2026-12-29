use std::ffi::c_void;
use std::mem::size_of;

use glint_platform::{Monitor, MonitorId, Rect};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC, CreateDIBSection,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HBITMAP, HDC, HGDIOBJ, ReleaseDC, SRCCOPY,
    SelectObject,
};

use crate::{CaptureError, Frame, Result, Win32Context};

/// Captures a still image of every given monitor from the composed desktop, one thread per
/// monitor.
///
/// GDI reads what DWM has already composed, so the images are upright on rotated displays and
/// available immediately, without waiting for the next present. The cursor is not included.
/// On HDR displays GDI returns a clipped SDR rendition.
pub fn freeze_monitors(monitors: &[Monitor]) -> Result<Vec<Frame>> {
    std::thread::scope(|scope| {
        let workers: Vec<_> = monitors
            .iter()
            .map(|monitor| scope.spawn(move || capture_monitor(monitor)))
            .collect();
        workers
            .into_iter()
            .map(|worker| worker.join().expect("capture thread panicked"))
            .collect()
    })
}

fn capture_monitor(monitor: &Monitor) -> Result<Frame> {
    capture_region(monitor.id, monitor.bounds)
}

/// Captures `region` of the desktop, which lies on `monitor`, as it looks right now.
pub fn capture_region(monitor: MonitorId, region: Rect) -> Result<Frame> {
    let screen = ScreenDc::acquire()?;
    let width = region.width();
    let height = region.height();
    let target = DibSection::new(screen.0, width, height)?;

    // SAFETY: both DCs are valid for the duration of the call and the DIB covers the copied area.
    unsafe {
        BitBlt(
            target.dc,
            0,
            0,
            width as i32,
            height as i32,
            Some(screen.0),
            region.left,
            region.top,
            SRCCOPY | CAPTUREBLT,
        )
    }
    .context("BitBlt")?;

    let mut pixels = target.pixels().to_vec();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel[3] = u8::MAX;
    }
    Ok(Frame {
        monitor,
        bounds: region,
        width,
        height,
        pixels,
    })
}

struct ScreenDc(HDC);

impl ScreenDc {
    fn acquire() -> Result<Self> {
        // SAFETY: requesting the DC of the whole virtual screen.
        let dc = unsafe { GetDC(None) };
        if dc.is_invalid() {
            return Err(CaptureError::Win32 {
                call: "GetDC",
                source: windows::core::Error::from_thread(),
            });
        }
        Ok(Self(dc))
    }
}

impl Drop for ScreenDc {
    fn drop(&mut self) {
        // SAFETY: releases the DC obtained in `acquire`.
        unsafe { ReleaseDC(None, self.0) };
    }
}

/// A top-down 32-bit DIB selected into its own memory DC.
struct DibSection {
    dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    bits: *const u8,
    len: usize,
}

impl DibSection {
    fn new(reference: HDC, width: u32, height: u32) -> Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut c_void = std::ptr::null_mut();
        // SAFETY: `info` describes a valid top-down 32-bit bitmap and `bits` receives its memory.
        let bitmap = unsafe {
            CreateDIBSection(
                Some(reference),
                &raw const info,
                DIB_RGB_COLORS,
                &raw mut bits,
                None,
                0,
            )
        }
        .context("CreateDIBSection")?;
        // SAFETY: a memory DC compatible with the screen.
        let dc = unsafe { CreateCompatibleDC(Some(reference)) };
        // SAFETY: selecting a freshly created bitmap into a freshly created DC.
        let previous = unsafe { SelectObject(dc, bitmap.into()) };
        Ok(Self {
            dc,
            bitmap,
            previous,
            bits: bits.cast_const().cast(),
            len: width as usize * height as usize * Frame::BYTES_PER_PIXEL,
        })
    }

    fn pixels(&self) -> &[u8] {
        // SAFETY: the DIB owns `len` bytes for as long as `self` lives.
        unsafe { std::slice::from_raw_parts(self.bits, self.len) }
    }
}

impl Drop for DibSection {
    fn drop(&mut self) {
        // SAFETY: restores the original object, then frees what `new` created.
        unsafe {
            SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}
