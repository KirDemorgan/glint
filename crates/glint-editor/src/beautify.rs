use vello::kurbo::{Affine, Point, Rect, Shape};
use vello::peniko::{BlendMode, Color, Compose, Fill, Gradient, Mix};

/// A backdrop: a three-colour diagonal gradient lit by a soft glow from the top-right corner,
/// screened over it so it brightens without greying the colours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Backdrop {
    pub stops: [Color; 3],
    pub glow: Color,
}

const fn backdrop(stops: [u32; 3], glow: u32) -> Backdrop {
    const fn rgb(hex: u32) -> Color {
        Color::from_rgb8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
    }
    Backdrop {
        stops: [rgb(stops[0]), rgb(stops[1]), rgb(stops[2])],
        glow: rgb(glow),
    }
}

/// Bloom, Dusk, Lagoon, Ember, Meadow and Slate.
#[expect(clippy::unreadable_literal, reason = "colours read as #RRGGBB")]
pub const BACKDROPS: [Backdrop; 6] = [
    backdrop([0x1B2A8F, 0x4D6BFF, 0xB58CFF], 0x8FD3FF),
    backdrop([0x2A1446, 0x8E3B8A, 0xFF8A6B], 0xFFC48A),
    backdrop([0x04394A, 0x0E8C8C, 0x7EE3C4], 0xC8FFF0),
    backdrop([0x3A0D0D, 0xC2410C, 0xFDBA4D], 0xFFE29A),
    backdrop([0x0F3D24, 0x3E9B4F, 0xC9E86A], 0xF0FFB8),
    backdrop([0x15171C, 0x343843, 0x5B6170], 0x8A93A6),
];

impl Backdrop {
    /// Fills `area` with the backdrop.
    pub fn paint(&self, scene: &mut vello::Scene, transform: Affine, area: &impl Shape) {
        let bounds = area.bounding_box();
        let (gradient, glow) = self.brushes(bounds);
        scene.fill(Fill::NonZero, transform, &gradient, None, area);
        scene.push_layer(
            Fill::NonZero,
            BlendMode::new(Mix::Screen, Compose::SrcOver),
            1.0,
            transform,
            area,
        );
        scene.fill(Fill::NonZero, transform, &glow, None, area);
        scene.pop_layer();
    }

    /// The gradient and the glow that paint this backdrop over `area`.
    #[must_use]
    pub fn brushes(&self, area: Rect) -> (Gradient, Gradient) {
        let linear = Gradient::new_linear(area.origin(), Point::new(area.x1, area.y1))
            .with_stops(self.stops);
        let center = Point::new(area.x0 + area.width() * 0.8, area.y0 + area.height() * 0.12);
        #[expect(clippy::cast_possible_truncation, reason = "a gradient radius")]
        let radius = (area.width().max(area.height()) * 0.65) as f32;
        let glow = Gradient::new_radial(center, radius)
            .with_stops([self.glow.with_alpha(0.45), self.glow.with_alpha(0.0)]);
        (linear, glow)
    }
}

/// Padding around the screenshot, as a share of its longer side: small, medium, large.
pub const PADDINGS: [f64; 3] = [0.04, 0.07, 0.11];
/// Corner radius, as a share of the screenshot's shorter side: square, soft, round.
pub const ROUNDINGS: [f64; 3] = [0.0, 0.018, 0.04];

/// How the screenshot is presented on a backdrop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Beautify {
    /// Index into [`BACKDROPS`].
    pub backdrop: usize,
    /// Index into [`PADDINGS`].
    pub padding: usize,
    /// Index into [`ROUNDINGS`].
    pub rounding: usize,
    pub shadow: bool,
}

impl Default for Beautify {
    fn default() -> Self {
        Self {
            backdrop: 0,
            padding: 1,
            rounding: 1,
            shadow: true,
        }
    }
}

impl Beautify {
    #[must_use]
    pub fn backdrop(&self) -> Backdrop {
        BACKDROPS[self.backdrop.min(BACKDROPS.len() - 1)]
    }

    /// Padding in image pixels around `image`.
    #[must_use]
    pub fn padding_for(&self, image: Rect) -> f64 {
        (image.width().max(image.height()) * PADDINGS[self.padding.min(PADDINGS.len() - 1)]).round()
    }

    /// Corner radius in image pixels for `image`.
    #[must_use]
    pub fn radius_for(&self, image: Rect) -> f64 {
        image.width().min(image.height()) * ROUNDINGS[self.rounding.min(ROUNDINGS.len() - 1)]
    }

    /// The whole picture: `image` with its padding.
    #[must_use]
    pub fn canvas_for(&self, image: Rect) -> Rect {
        let padding = self.padding_for(image);
        image.inflate(padding, padding)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padding_and_radius_follow_the_image_size() {
        let image = Rect::new(0.0, 0.0, 1000.0, 400.0);
        let style = Beautify::default();
        assert_eq!(style.padding_for(image), 70.0);
        assert!((style.radius_for(image) - 7.2).abs() < 1e-9);
        assert_eq!(
            style.canvas_for(image),
            Rect::new(-70.0, -70.0, 1070.0, 470.0)
        );
        let square = Beautify {
            rounding: 0,
            padding: 9,
            ..style
        };
        assert_eq!(square.radius_for(image), 0.0);
        assert_eq!(
            square.padding_for(image),
            110.0,
            "out-of-range choices clamp"
        );
    }

    #[test]
    fn backdrops_are_distinct_and_clamped() {
        for (index, backdrop) in BACKDROPS.iter().enumerate() {
            assert_ne!(backdrop.stops[0], backdrop.stops[2]);
            for other in &BACKDROPS[index + 1..] {
                assert_ne!(backdrop, other);
            }
        }
        let style = Beautify {
            backdrop: 42,
            ..Beautify::default()
        };
        assert_eq!(style.backdrop(), BACKDROPS[BACKDROPS.len() - 1]);
    }
}
