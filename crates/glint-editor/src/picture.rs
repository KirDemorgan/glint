//! The capture as the GPU can draw it, however tall it is.

use glint_capture::Frame;
use vello::Scene;
use vello::kurbo::{Affine, Rect};
use vello::peniko::{Blob, ImageAlphaType, ImageBrush, ImageData, ImageFormat, ImageQuality};

/// The renderer keeps every image of a scene in one 8192 × 8192 texture, so tall captures are
/// drawn from pieces, and only from those in sight.
const PIECE_ROWS: u32 = 2048;
/// A capture up to this size is drawn whole.
const WHOLE: u32 = 4096;
/// Rows a piece shares with the next one, so no seam shows between them at any zoom.
const SHARED_ROWS: u32 = 4;

#[derive(Debug)]
struct Piece {
    top: u32,
    image: ImageData,
}

/// The capture at one size: every pixel stands for `shrink` × `shrink` pixels of the capture.
#[derive(Debug)]
struct Level {
    shrink: u32,
    pieces: Vec<Piece>,
}

#[derive(Debug)]
pub(crate) struct Picture {
    /// From full size down; a capture that fits whole has only the first.
    levels: Vec<Level>,
}

impl Picture {
    pub(crate) fn new(frame: &Frame) -> Self {
        let (mut width, mut height) = (frame.width, frame.height);
        let mut levels = vec![level(&frame.pixels, width, height, 1)];
        let mut smaller: Option<Vec<u8>> = None;
        while height > WHOLE {
            let next = halve(smaller.as_deref().unwrap_or(&frame.pixels), width, height);
            (width, height) = (width.div_ceil(2), height.div_ceil(2));
            let shrink = levels.last().map_or(1, |level| level.shrink) * 2;
            levels.push(level(&next, width, height, shrink));
            smaller = Some(next);
        }
        Self { levels }
    }

    /// Draws what `view` puts inside `window`, or all of it without a window.
    pub(crate) fn draw(&self, scene: &mut Scene, view: Affine, window: Option<Rect>) {
        let zoom = view.determinant().abs().sqrt();
        let Some(level) = self
            .levels
            .iter()
            .rev()
            .find(|level| zoom * f64::from(level.shrink) <= 1.0)
            .or(self.levels.first())
        else {
            return;
        };
        let place = view * Affine::scale(f64::from(level.shrink));
        for piece in &level.pieces {
            let top = f64::from(piece.top);
            let area = Rect::new(
                0.0,
                top,
                f64::from(piece.image.width),
                top + f64::from(piece.image.height),
            );
            let on_screen = place.transform_rect_bbox(area);
            if window.is_some_and(|window| !window.overlaps(on_screen)) {
                continue;
            }
            scene.draw_image(
                &ImageBrush::new(piece.image.clone()).with_quality(ImageQuality::Medium),
                place * Affine::translate((0.0, top)),
            );
        }
    }
}

fn level(pixels: &[u8], width: u32, height: u32, shrink: u32) -> Level {
    let stride = width as usize * 4;
    let rows = if height <= WHOLE { WHOLE } else { PIECE_ROWS };
    let pieces = (0..height)
        .step_by(rows as usize)
        .map(|top| {
            let end = (top + rows + SHARED_ROWS).min(height);
            Piece {
                top,
                image: ImageData {
                    data: Blob::from(pixels[top as usize * stride..end as usize * stride].to_vec()),
                    format: ImageFormat::Bgra8,
                    alpha_type: ImageAlphaType::Alpha,
                    width,
                    height: end - top,
                },
            }
        })
        .collect();
    Level { shrink, pieces }
}

/// Averages every 2 × 2 pixels; an odd last row or column counts twice.
fn halve(pixels: &[u8], width: u32, height: u32) -> Vec<u8> {
    let (width, height) = (width as usize, height as usize);
    let at = |x: usize, y: usize| (y.min(height - 1) * width + x.min(width - 1)) * 4;
    let mut half = Vec::with_capacity(width.div_ceil(2) * height.div_ceil(2) * 4);
    for y in (0..height).step_by(2) {
        for x in (0..width).step_by(2) {
            let corners = [at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1)];
            for channel in 0..4 {
                let sum: u16 = corners
                    .iter()
                    .map(|&corner| u16::from(pixels[corner + channel]))
                    .sum();
                half.push(((sum + 2) / 4) as u8);
            }
        }
    }
    half
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_platform::MonitorId;

    fn frame(width: u32, height: u32) -> Frame {
        Frame {
            monitor: MonitorId(1),
            bounds: glint_platform::Rect::new(0, 0, width as i32, height as i32),
            width,
            height,
            pixels: (0..height)
                .flat_map(|y| (0..width).flat_map(move |_| [y as u8, 0, 0, 255]))
                .collect(),
        }
    }

    #[test]
    fn an_ordinary_capture_is_one_piece() {
        let picture = Picture::new(&frame(30, 4096));
        assert_eq!(picture.levels.len(), 1);
        assert_eq!(picture.levels[0].pieces.len(), 1);
    }

    #[test]
    fn a_tall_capture_is_cut_and_smaller_until_it_fits() {
        let picture = Picture::new(&frame(9, 10_001));
        let shape: Vec<_> = picture
            .levels
            .iter()
            .map(|level| (level.shrink, level.pieces.len()))
            .collect();
        assert_eq!(shape, [(1, 5), (2, 3), (4, 1)]);
        let full = &picture.levels[0].pieces;
        assert_eq!((full[1].top, full[1].image.height), (2048, 2052));
        assert_eq!(full[1].image.data.data()[0], (2048 % 256) as u8);
        assert_eq!(full[4].top + full[4].image.height, 10_001);
        let last = &picture.levels[2].pieces[0].image;
        assert_eq!((last.width, last.height), (3, 2501));
    }

    #[test]
    fn halving_averages_and_keeps_odd_edges() {
        let pixels: Vec<u8> = [0, 10, 100, 20, 30, 200]
            .into_iter()
            .flat_map(|v| [v, v, v, 255])
            .collect();
        let half = halve(&pixels, 3, 2);
        assert_eq!(half, [15, 15, 15, 255, 150, 150, 150, 255]);
    }
}
