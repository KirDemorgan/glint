use vello::kurbo::Rect;
use vello::peniko::Color;

/// A gradient the screenshot can sit on, from its top-left to its bottom-right corner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Backdrop {
    pub start: Color,
    pub end: Color,
}

/// Ocean, sunset, forest, candy and graphite.
pub const BACKDROPS: [Backdrop; 5] = [
    Backdrop {
        start: Color::from_rgb8(77, 171, 255),
        end: Color::from_rgb8(38, 64, 186),
    },
    Backdrop {
        start: Color::from_rgb8(255, 170, 94),
        end: Color::from_rgb8(226, 64, 112),
    },
    Backdrop {
        start: Color::from_rgb8(108, 212, 150),
        end: Color::from_rgb8(24, 112, 96),
    },
    Backdrop {
        start: Color::from_rgb8(255, 140, 190),
        end: Color::from_rgb8(120, 104, 255),
    },
    Backdrop {
        start: Color::from_rgb8(84, 88, 98),
        end: Color::from_rgb8(26, 28, 34),
    },
];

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
            assert_ne!(backdrop.start, backdrop.end);
            for other in &BACKDROPS[index + 1..] {
                assert_ne!(backdrop, other);
            }
        }
        let style = Beautify {
            backdrop: 42,
            ..Beautify::default()
        };
        assert_eq!(style.backdrop(), BACKDROPS[4]);
    }
}
