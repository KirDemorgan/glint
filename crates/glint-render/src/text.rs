use parley::{
    FontContext, FontFamily, FontWeight, Layout, LayoutContext, PositionedLayoutItem, StyleProperty,
};
use vello::kurbo::{Affine, Point, Size, Stroke};
use vello::peniko::{Color, Fill};
use vello::{Glyph, Scene};

/// Glint's own face: Nunito, soft and rounded, with Cyrillic, built into the app under the
/// SIL Open Font License (`fonts/Nunito-OFL.txt`). System faces cover anything it lacks.
const NUNITO: &[u8] = include_bytes!("../fonts/Nunito.ttf");
const FONT_STACK: &str = "Nunito, \"Segoe UI Variable Text\", \"Segoe UI\", sans-serif";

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
                let glyphs: Vec<Glyph> = run
                    .glyphs()
                    .map(|glyph| {
                        let positioned = Glyph {
                            id: glyph.id,
                            x: advance + glyph.x,
                            y: baseline - glyph.y,
                        };
                        advance += glyph.advance;
                        positioned
                    })
                    .collect();
                let size = run.run().font_size();
                let place = Affine::translate(origin.to_vec2());
                scene
                    .draw_glyphs(run.run().font())
                    .font_size(size)
                    .normalized_coords(&coords)
                    .transform(place)
                    .brush(color)
                    .hint(true)
                    .draw(Fill::NonZero, glyphs.iter().copied());
                scene
                    .draw_glyphs(run.run().font())
                    .font_size(size)
                    .normalized_coords(&coords)
                    .transform(place)
                    .brush(color)
                    .hint(true)
                    .draw(&Stroke::new(stem_boost(size)), glyphs.into_iter());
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

/// Extra outline, in pixels, that thickens the stems of small glyphs.
///
/// Glint composites text itself, without the contrast boost `ClearType` gives system text, so
/// light text on dark glass reads thinner than the rest of Windows. Small sizes need the most
/// help and large ones almost none, as with the stem darkening of other text renderers.
fn stem_boost(size: f32) -> f64 {
    f64::from((0.62 - size * 0.018).clamp(0.2, 0.45))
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
        let mut fonts = FontContext::new();
        fonts.collection.register_fonts(
            parley::fontique::Blob::new(std::sync::Arc::new(NUNITO)),
            None,
        );
        Self {
            fonts,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_set_in_the_built_in_face_latin_and_cyrillic_alike() {
        let mut text = Typesetter::new();
        for sample in ["Screenshot", "Сделать снимок"] {
            let line = text.line(
                sample,
                TextStyle {
                    size: 13.0,
                    weight: FontWeight::MEDIUM,
                    tabular: false,
                },
                1.0,
            );
            for row in line.layout.lines() {
                for item in row.items() {
                    let PositionedLayoutItem::GlyphRun(run) = item else {
                        continue;
                    };
                    assert_eq!(
                        run.run().font().data.as_ref().len(),
                        NUNITO.len(),
                        "{sample}"
                    );
                }
            }
        }
    }

    #[test]
    fn small_text_is_thickened_more_than_large_text() {
        assert!((stem_boost(10.0) - 0.44).abs() < 1e-6);
        assert!(stem_boost(12.0) > stem_boost(16.0));
        assert!(
            (stem_boost(40.0) - 0.2).abs() < 1e-6,
            "large text keeps a light touch"
        );
        assert!((stem_boost(4.0) - 0.45).abs() < 1e-6);
    }
}
