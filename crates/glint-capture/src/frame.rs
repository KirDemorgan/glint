use glint_platform::{MonitorId, Rect};

/// A still image of one monitor in tightly packed BGRA8 (sRGB), top row first.
#[derive(Clone, PartialEq, Eq)]
pub struct Frame {
    pub monitor: MonitorId,
    /// Where the image sits on the virtual desktop, in physical pixels.
    pub bounds: Rect,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl Frame {
    pub const BYTES_PER_PIXEL: usize = 4;

    #[must_use]
    pub fn stride(&self) -> usize {
        self.width as usize * Self::BYTES_PER_PIXEL
    }

    /// BGRA value of the pixel at monitor-local coordinates, or `None` outside the image.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let offset = y as usize * self.stride() + x as usize * Self::BYTES_PER_PIXEL;
        self.pixels[offset..offset + 4].try_into().ok()
    }

    /// Copy of the given virtual-desktop region clipped to this frame, or `None` when they do not
    /// overlap.
    #[must_use]
    pub fn crop(&self, region: Rect) -> Option<Self> {
        let visible = region.intersection(self.bounds)?;
        let local = visible.relative_to(self.bounds.origin());
        let row_bytes = local.width() as usize * Self::BYTES_PER_PIXEL;
        let mut pixels = Vec::with_capacity(row_bytes * local.height() as usize);
        for y in local.top..local.bottom {
            let start = y as usize * self.stride() + local.left as usize * Self::BYTES_PER_PIXEL;
            pixels.extend_from_slice(&self.pixels[start..start + row_bytes]);
        }
        Some(Self {
            monitor: self.monitor,
            bounds: visible,
            width: local.width(),
            height: local.height(),
            pixels,
        })
    }
}

impl std::fmt::Debug for Frame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Frame")
            .field("monitor", &self.monitor)
            .field("bounds", &self.bounds)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.pixels.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(bounds: Rect) -> Frame {
        let (width, height) = (bounds.width(), bounds.height());
        let pixels = (0..height)
            .flat_map(|y| (0..width).flat_map(move |x| [x as u8, y as u8, 0, 255]))
            .collect();
        Frame {
            monitor: MonitorId(1),
            bounds,
            width,
            height,
            pixels,
        }
    }

    #[test]
    fn pixel_reads_bgra_at_local_coordinates() {
        let frame = gradient(Rect::new(-10, 5, -6, 8));
        assert_eq!(frame.pixel(3, 2), Some([3, 2, 0, 255]));
        assert_eq!(frame.pixel(4, 0), None);
        assert_eq!(frame.pixel(0, 3), None);
    }

    #[test]
    fn crop_clips_to_the_monitor_and_keeps_desktop_bounds() {
        let frame = gradient(Rect::new(-10, 5, -2, 11));
        let crop = frame.crop(Rect::new(-4, 0, 20, 7)).unwrap();
        assert_eq!(crop.bounds, Rect::new(-4, 5, -2, 7));
        assert_eq!((crop.width, crop.height), (2, 2));
        assert_eq!(crop.pixel(0, 0), Some([6, 0, 0, 255]));
        assert_eq!(crop.pixel(1, 1), Some([7, 1, 0, 255]));
    }

    #[test]
    fn crop_outside_the_monitor_is_none() {
        let frame = gradient(Rect::new(0, 0, 4, 4));
        assert_eq!(frame.crop(Rect::new(10, 10, 20, 20)), None);
    }

    #[test]
    fn debug_omits_pixel_data() {
        let text = format!("{:?}", gradient(Rect::new(0, 0, 2, 2)));
        assert!(text.contains("bytes: 16"), "{text}");
    }
}
