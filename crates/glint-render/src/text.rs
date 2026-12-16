use parley::{
    FontContext, FontFamily, FontWeight, Layout, LayoutContext, PositionedLayoutItem, StyleProperty,
};
use vello::kurbo::{Affine, Point, Size};
use vello::peniko::{Color, Fill};
use vello::{Glyph, Scene};

const FONT_STACK: &str = "\"Segoe UI Variable Text\", \"Segoe UI\", sans-serif";

/// How a run of text is set, in logical points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub weight: FontWeight,
    /// Equal-width digits, so changing numbers do not jitter.
    pub tabular: bool,
}

/// A single line of laid-out text, in physical pixels.
pub struct Line {
    layout: Layout<()>,
}

impl std::fmt::Debug for Line {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Line").field("size", &self.size()).finish()
    }
}

impl Line {
    #[must_use]
    pub fn size(&self) -> Size {
        Size::new(
            f64::from(self.layout.width()),
            f64::from(self.layout.height()),
        )
    }

    /// Draws the line with its top-left corner at `origin`.
    pub fn draw(&self, scene: &mut Scene, origin: Point, color: Color) {
        for line in self.layout.lines() {
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(run) = item else {
                    continue;
                };
                let coords: Vec<i16> = run
                    .run()
                    .normalized_coords()
                    .iter()
                    .map(|coord| coord.to_bits())
                    .collect();
                let (mut advance, baseline) = (run.offset(), run.baseline());
                let glyphs = run.glyphs().map(|glyph| {
                    let positioned = Glyph {
                        id: glyph.id,
                        x: advance + glyph.x,
                        y: baseline - glyph.y,
                    };
                    advance += glyph.advance;
                    positioned
                });
                scene
                    .draw_glyphs(run.run().font())
                    .font_size(run.run().font_size())
                    .normalized_coords(&coords)
                    .transform(Affine::translate(origin.to_vec2()))
                    .brush(color)
                    .hint(true)
                    .draw(Fill::NonZero, glyphs);
            }
        }
    }

    /// Draws the line centred on `center`.
    pub fn draw_centered(&self, scene: &mut Scene, center: Point, color: Color) {
        let size = self.size();
        self.draw(
            scene,
            Point::new(center.x - size.width / 2.0, center.y - size.height / 2.0),
            color,
        );
    }
}

/// Shapes text with the system UI font.
pub struct Typesetter {
    fonts: FontContext,
    layouts: LayoutContext<()>,
}

impl std::fmt::Debug for Typesetter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Typesetter").finish_non_exhaustive()
    }
}

impl Default for Typesetter {
    fn default() -> Self {
        Self::new()
    }
}

impl Typesetter {
    #[must_use]
    pub fn new() -> Self {
        Self {
            fonts: FontContext::new(),
            layouts: LayoutContext::new(),
        }
    }

    #[expect(clippy::cast_possible_truncation, reason = "monitor scales are small")]
    pub fn line(&mut self, text: &str, style: TextStyle, scale: f64) -> Line {
        let mut builder = self
            .layouts
            .ranged_builder(&mut self.fonts, text, scale as f32, true);
        builder.push_default(StyleProperty::FontFamily(FontFamily::Source(
            FONT_STACK.into(),
        )));
        builder.push_default(StyleProperty::FontSize(style.size));
        builder.push_default(StyleProperty::FontWeight(style.weight));
        if style.tabular {
            builder.push_default(StyleProperty::FontFeatures("\"tnum\" 1".into()));
        }
        let mut layout = builder.build(text);
        layout.break_all_lines(None);
        Line { layout }
    }
}
