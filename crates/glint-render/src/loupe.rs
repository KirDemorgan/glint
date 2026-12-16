use glint_capture::Frame;
use vello::Scene;
use vello::kurbo::{Affine, Circle, Line, Point, Rect, RoundedRect, Stroke};
use vello::peniko::{
    Blob, Color, Fill, ImageAlphaType, ImageBrush, ImageData, ImageFormat, ImageQuality,
};

use crate::text::{TextStyle, Typesetter};

/// Pixels sampled on each side of the loupe; odd, so one pixel sits in the middle.
pub const LOUPE_SPAN: u32 = 15;
const DIAMETER: f64 = 128.0;
const OFFSET: f64 = 22.0;
const LABEL_GAP: f64 = 8.0;

const RIM: Color = Color::from_rgba8(255, 255, 255, 110);
const OUTLINE: Color = Color::from_rgba8(0, 0, 0, 90);
const GRID: Color = Color::from_rgba8(255, 255, 255, 22);
const SHADOW: Color = Color::from_rgba8(0, 0, 0, 120);
const PILL: Color = Color::from_rgba8(30, 30, 33, 235);

/// What the loupe shows: the pixels around the pointer and a caption under them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loupe {
    /// The pointer, in the monitor's own pixels.
    pub pointer: (i32, i32),
    /// `LOUPE_SPAN` × `LOUPE_SPAN` straight-alpha BGRA pixels centred on the pointer; pixels
    /// beyond the frame are transparent.
    pub pixels: Vec<u8>,
    pub caption: String,
}

impl Loupe {
    /// Samples `frame` around `pointer` (frame-local pixels).
    #[must_use]
    pub fn sample(frame: &Frame, pointer: (i32, i32)) -> Self {
        let half = (LOUPE_SPAN / 2) as i32;
        let mut pixels = Vec::with_capacity((LOUPE_SPAN * LOUPE_SPAN * 4) as usize);
        for dy in -half..=half {
            for dx in -half..=half {
                pixels.extend(pixel_at(frame, pointer.0 + dx, pointer.1 + dy).unwrap_or([0; 4]));
            }
        }
        let center = pixel_at(frame, pointer.0, pointer.1).unwrap_or([0; 4]);
        Self {
            pointer,
            pixels,
            caption: hex([center[2], center[1], center[0]]),
        }
    }

    /// The colour under the pointer as `#RRGGBB`.
    #[must_use]
    pub fn center_hex(&self) -> String {
        let middle = ((LOUPE_SPAN * LOUPE_SPAN / 2) * 4) as usize;
        let [b, g, r, _]: [u8; 4] = self.pixels[middle..middle + 4].try_into().unwrap_or([0; 4]);
        hex([r, g, b])
    }

    /// Where the lens goes: below and right of the pointer, flipped to stay inside `bounds`.
    #[must_use]
    pub fn lens(&self, bounds: Rect, s: f64) -> Rect {
        let size = DIAMETER * s;
        let reach = OFFSET * s;
        let (x, y) = (f64::from(self.pointer.0), f64::from(self.pointer.1));
        let caption_room = 40.0 * s;
        let left = if x + reach + size <= bounds.x1 {
            x + reach
        } else {
            x - reach - size
        };
        let top = if y + reach + size + caption_room <= bounds.y1 {
            y + reach
        } else {
            y - reach - size - caption_room
        };
        Rect::new(left, top, left + size, top + size)
    }

    pub fn draw(&self, scene: &mut Scene, text: &mut Typesetter, bounds: Rect, s: f64) {
        let lens = self.lens(bounds, s);
        let circle = Circle::new(lens.center(), lens.width() / 2.0);
        let cell = lens.width() / f64::from(LOUPE_SPAN);
        scene.draw_blurred_rounded_rect(
            Affine::translate((0.0, 4.0 * s)),
            lens,
            SHADOW,
            lens.width() / 2.0,
            10.0 * s,
        );
        scene.push_clip_layer(Fill::NonZero, Affine::IDENTITY, &circle);
        scene.fill(Fill::NonZero, Affine::IDENTITY, Color::BLACK, None, &lens);
        let image = ImageData {
            data: Blob::from(self.pixels.clone()),
            format: ImageFormat::Bgra8,
            alpha_type: ImageAlphaType::Alpha,
            width: LOUPE_SPAN,
            height: LOUPE_SPAN,
        };
        scene.draw_image(
            &ImageBrush::new(image).with_quality(ImageQuality::Low),
            Affine::translate(lens.origin().to_vec2()) * Affine::scale(cell),
        );
        for step in 1..LOUPE_SPAN {
            let offset = f64::from(step) * cell;
            let pen = Stroke::new(s * 0.75);
            let vertical = Line::new((lens.x0 + offset, lens.y0), (lens.x0 + offset, lens.y1));
            let horizontal = Line::new((lens.x0, lens.y0 + offset), (lens.x1, lens.y0 + offset));
            scene.stroke(&pen, Affine::IDENTITY, GRID, None, &vertical);
            scene.stroke(&pen, Affine::IDENTITY, GRID, None, &horizontal);
        }
        let middle = f64::from(LOUPE_SPAN / 2) * cell;
        let target = Rect::new(
            lens.x0 + middle,
            lens.y0 + middle,
            lens.x0 + middle + cell,
            lens.y0 + middle + cell,
        );
        scene.stroke(
            &Stroke::new(2.5 * s),
            Affine::IDENTITY,
            OUTLINE,
            None,
            &target.inset(1.0 * s),
        );
        scene.stroke(
            &Stroke::new(1.5 * s),
            Affine::IDENTITY,
            crate::theme().accent,
            None,
            &target,
        );
        scene.pop_layer();
        scene.stroke(&Stroke::new(1.5 * s), Affine::IDENTITY, RIM, None, &circle);
        scene.stroke(
            &Stroke::new(s),
            Affine::IDENTITY,
            OUTLINE,
            None,
            &Circle::new(lens.center(), lens.width() / 2.0 + s),
        );
        self.draw_caption(scene, text, lens, s);
    }

    fn draw_caption(&self, scene: &mut Scene, text: &mut Typesetter, lens: Rect, s: f64) {
        let line = text.line(
            &self.caption,
            TextStyle {
                size: 12.0,
                weight: parley::FontWeight::MEDIUM,
                tabular: true,
            },
            s,
        );
        let swatch = 10.0 * s;
        let padding = 10.0 * s;
        let size = line.size();
        let width = swatch + 6.0 * s + size.width + padding * 2.0;
        let height = size.height + 10.0 * s;
        let pill = Rect::from_origin_size(
            (
                (lens.center().x - width / 2.0).round(),
                (lens.y1 + LABEL_GAP * s).round(),
            ),
            (width.round(), height.round()),
        );
        scene.fill(
            Fill::NonZero,
            Affine::IDENTITY,
            PILL,
            None,
            &RoundedRect::from_rect(pill, pill.height() / 2.0),
        );
        let middle = ((LOUPE_SPAN * LOUPE_SPAN / 2) * 4) as usize;
        let [b, g, r, _]: [u8; 4] = self.pixels[middle..middle + 4].try_into().unwrap_or([0; 4]);
        let dot = Circle::new(
            (pill.x0 + padding + swatch / 2.0, pill.center().y),
            swatch / 2.0,
        );
        scene.fill(
            Fill::NonZero,
            Affine::IDENTITY,
            Color::from_rgb8(r, g, b),
            None,
            &dot,
        );
        scene.stroke(&Stroke::new(s), Affine::IDENTITY, RIM, None, &dot);
        let origin = Point::new(
            (pill.x0 + padding + swatch + 6.0 * s).round(),
            (pill.center().y - size.height / 2.0).round(),
        );
        line.draw(scene, origin, Color::WHITE);
    }
}

fn pixel_at(frame: &Frame, x: i32, y: i32) -> Option<[u8; 4]> {
    let (x, y) = (u32::try_from(x).ok()?, u32::try_from(y).ok()?);
    if x >= frame.width || y >= frame.height {
        return None;
    }
    let offset = ((y * frame.width + x) * 4) as usize;
    frame.pixels.get(offset..offset + 4)?.try_into().ok()
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_platform::MonitorId;

    fn frame() -> Frame {
        let (width, height) = (40, 30);
        let pixels = (0..height)
            .flat_map(|y| (0..width).map(move |x| [x as u8, y as u8, 200, 255]))
            .flatten()
            .collect();
        Frame {
            monitor: MonitorId(1),
            bounds: glint_platform::Rect::new(0, 0, width as i32, height as i32),
            width,
            height,
            pixels,
        }
    }

    #[test]
    fn samples_a_square_around_the_pointer_and_names_its_colour() {
        let loupe = Loupe::sample(&frame(), (20, 10));
        assert_eq!(loupe.pixels.len(), (LOUPE_SPAN * LOUPE_SPAN * 4) as usize);
        assert_eq!(
            &loupe.pixels[..4],
            &[13, 3, 200, 255],
            "top-left is 7 pixels up and left"
        );
        assert_eq!(loupe.caption, "#C80A14");
        assert_eq!(loupe.center_hex(), "#C80A14");
    }

    #[test]
    fn pixels_beyond_the_frame_are_transparent() {
        let loupe = Loupe::sample(&frame(), (0, 0));
        assert_eq!(&loupe.pixels[..4], &[0, 0, 0, 0]);
        let middle = ((LOUPE_SPAN * LOUPE_SPAN / 2) * 4) as usize;
        assert_eq!(&loupe.pixels[middle..middle + 4], &[0, 0, 200, 255]);
    }

    #[test]
    fn the_lens_sits_beside_the_pointer_and_flips_at_the_edges() {
        let bounds = Rect::new(0.0, 0.0, 1000.0, 800.0);
        let mut loupe = Loupe::sample(&frame(), (100, 100));
        let lens = loupe.lens(bounds, 1.0);
        assert_eq!(lens.origin(), Point::new(122.0, 122.0));
        loupe.pointer = (990, 790);
        let flipped = loupe.lens(bounds, 1.0);
        assert!(flipped.x1 <= 990.0 && flipped.y1 <= 790.0, "{flipped:?}");
    }

    #[test]
    fn draws_in_every_corner() {
        let mut text = Typesetter::new();
        for pointer in [(5, 5), (35, 25)] {
            let mut scene = Scene::new();
            Loupe::sample(&frame(), pointer).draw(
                &mut scene,
                &mut text,
                Rect::new(0.0, 0.0, 40.0, 30.0),
                1.0,
            );
        }
    }
}
