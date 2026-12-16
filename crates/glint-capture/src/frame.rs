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

/// The image of a virtual-desktop `region` assembled from every frame it touches, so a window
/// spanning monitors comes out whole. Parts no monitor shows are transparent. `None` when the
/// region is empty or lies off every frame.
#[must_use]
pub fn compose(frames: &[Frame], region: Rect) -> Option<Frame> {
    if region.is_empty() {
        return None;
    }
    let pieces: Vec<Frame> = frames
        .iter()
        .filter_map(|frame| frame.crop(region))
        .collect();
    let monitor = pieces.first()?.monitor;
    if let [piece] = pieces.as_slice()
        && piece.bounds == region
    {
        return Some(piece.clone());
    }

    let (width, height) = (region.width(), region.height());
    let stride = width as usize * Frame::BYTES_PER_PIXEL;
    let mut pixels = vec![0; stride * height as usize];
    for piece in &pieces {
        let at = piece.bounds.relative_to(region.origin());
        for (row, line) in piece.pixels.chunks_exact(piece.stride()).enumerate() {
            let start =
                (at.top as usize + row) * stride + at.left as usize * Frame::BYTES_PER_PIXEL;
            pixels[start..start + line.len()].copy_from_slice(line);
        }
    }
    Some(Frame {
        monitor,
        bounds: region,
        width,
        height,
        pixels,
    })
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
    #[test]
    fn compose_inside_one_monitor_is_a_plain_crop() {
        let frame = gradient(Rect::new(0, 0, 8, 8));
        let region = Rect::new(2, 3, 5, 6);
        assert_eq!(
            compose(std::slice::from_ref(&frame), region),
            frame.crop(region)
        );
    }

    #[test]
    fn compose_stitches_a_region_across_monitors_and_leaves_gaps_transparent() {
        let left = gradient(Rect::new(-4, 0, 0, 4));
        let right = gradient(Rect::new(0, 2, 4, 6));
        let image = compose(&[left, right], Rect::new(-2, 1, 2, 4)).unwrap();
        assert_eq!((image.width, image.height), (4, 3));
        assert_eq!(image.bounds, Rect::new(-2, 1, 2, 4));
        assert_eq!(
            image.pixel(0, 0),
            Some([2, 1, 0, 255]),
            "from the left monitor"
        );
        assert_eq!(
            image.pixel(2, 1),
            Some([0, 0, 0, 255]),
            "right monitor's first pixel"
        );
        assert_eq!(image.pixel(3, 2), Some([1, 1, 0, 255]));
        assert_eq!(
            image.pixel(2, 0),
            Some([0, 0, 0, 0]),
            "no monitor shows this pixel"
        );
    }

    #[test]
    fn compose_off_every_monitor_or_empty_is_none() {
        let frame = gradient(Rect::new(0, 0, 4, 4));
        assert_eq!(
            compose(std::slice::from_ref(&frame), Rect::new(10, 10, 12, 12)),
            None
        );
        assert_eq!(
            compose(std::slice::from_ref(&frame), Rect::new(1, 1, 1, 3)),
            None
        );
        assert_eq!(compose(&[], Rect::new(0, 0, 2, 2)), None);
    }
}
