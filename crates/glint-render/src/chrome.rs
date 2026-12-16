use parley::{
    FontContext, FontFamily, FontWeight, LayoutContext, PositionedLayoutItem, StyleProperty,
};
use vello::kurbo::{Affine, BezPath, Rect, RoundedRect, Shape, Stroke};
use vello::peniko::{Color, Fill};
use vello::{AaConfig, Glyph, RenderParams, Renderer, RendererOptions, Scene};

use crate::{FrozenFrame, Gpu, RenderError, Result};

const ACCENT_RING: Color = Color::from_rgba8(46, 140, 255, 250);
const ACCENT_GLOW: Color = Color::from_rgba8(46, 140, 255, 140);
const WINDOW_TINT: Color = Color::from_rgba8(89, 158, 255, 36);
const WINDOW_RING: Color = Color::from_rgba8(89, 158, 255, 242);
const RING_WHITE: Color = Color::from_rgba8(255, 255, 255, 242);
const BADGE_FILL: Color = Color::from_rgba8(0, 0, 0, 184);
const BADGE_TEXT: Color = Color::WHITE;

const SELECTION_RADIUS: f64 = 8.0;
const WINDOW_RADIUS: f64 = 9.0;
const GLOW_SIGMA: f64 = 4.5;
const BADGE_FONT_SIZE: f32 = 11.0;
const BADGE_PADDING: (f64, f64) = (7.0, 3.0);
const BADGE_GAP: f64 = 7.0;
const BADGE_MARGIN: f64 = 6.0;
const BADGE_RADIUS: f64 = 5.0;
const FONT_STACK: &str = "\"Segoe UI Variable Text\", \"Segoe UI\", sans-serif";

/// Everything the overlay draws on top of one monitor's frozen frame, in that monitor's physical
/// pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Chrome {
    pub width: u32,
    pub height: u32,
    /// Logical-to-physical scale of the monitor; sizes in the visual spec are logical.
    pub scale: f64,
    /// Opacity of the black layer outside the highlight.
    pub dim: f32,
    pub highlight: ChromeHighlight,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ChromeHighlight {
    None,
    /// A window that a click would capture, faded in by `opacity`.
    Window {
        frame: Rect,
        opacity: f32,
    },
    /// A region being dragged, labelled with its size.
    Region {
        rect: Rect,
        label: String,
    },
}

/// Draws [`Chrome`] into a frozen frame's overlay layer with vello.
pub struct ChromeRenderer {
    renderer: Renderer,
    scene: Scene,
    fonts: FontContext,
    layouts: LayoutContext<()>,
}

impl std::fmt::Debug for ChromeRenderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChromeRenderer").finish_non_exhaustive()
    }
}

impl ChromeRenderer {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        let renderer = Renderer::new(&gpu.device, RendererOptions::default())
            .map_err(|error| RenderError::Vector(error.to_string()))?;
        Ok(Self {
            renderer,
            scene: Scene::new(),
            fonts: FontContext::new(),
            layouts: LayoutContext::new(),
        })
    }

    pub fn render(&mut self, gpu: &Gpu, frame: &FrozenFrame, chrome: &Chrome) -> Result<()> {
        self.scene.reset();
        self.build_scene(chrome);
        self.renderer
            .render_to_texture(
                &gpu.device,
                &gpu.queue,
                &self.scene,
                frame.overlay_view(),
                &RenderParams {
                    base_color: Color::TRANSPARENT,
                    width: chrome.width,
                    height: chrome.height,
                    antialiasing_method: AaConfig::Area,
                },
            )
            .map_err(|error| RenderError::Vector(error.to_string()))
    }

    fn build_scene(&mut self, chrome: &Chrome) {
        let bounds = Rect::new(0.0, 0.0, f64::from(chrome.width), f64::from(chrome.height));
        let s = chrome.scale;
        let dim = Color::BLACK.with_alpha(chrome.dim);
        match &chrome.highlight {
            ChromeHighlight::None => {
                self.scene
                    .fill(Fill::NonZero, Affine::IDENTITY, dim, None, &bounds);
            }
            ChromeHighlight::Window { frame, opacity } => {
                let opacity = opacity.clamp(0.0, 1.0);
                self.fill_outside(bounds, &frame.to_path(0.1), dim);
                if opacity < 1.0 {
                    self.scene.fill(
                        Fill::NonZero,
                        Affine::IDENTITY,
                        dim.multiply_alpha(1.0 - opacity),
                        None,
                        frame,
                    );
                }
                let ring = RoundedRect::from_rect(frame.inset(-1.25 * s), WINDOW_RADIUS * s);
                self.scene.fill(
                    Fill::NonZero,
                    Affine::IDENTITY,
                    WINDOW_TINT.multiply_alpha(opacity),
                    None,
                    &ring,
                );
                self.scene.stroke(
                    &Stroke::new(2.5 * s),
                    Affine::IDENTITY,
                    WINDOW_RING.multiply_alpha(opacity),
                    None,
                    &ring,
                );
            }
            ChromeHighlight::Region { rect, label } => {
                let hole = RoundedRect::from_rect(*rect, SELECTION_RADIUS * s);
                self.fill_outside(bounds, &hole.to_path(0.1), dim);
                self.draw_selection_ring(bounds, *rect, s);
                self.draw_badge(label, *rect, bounds, s);
            }
        }
    }

    fn fill_outside(&mut self, bounds: Rect, hole: &BezPath, color: Color) {
        let mut path = bounds.to_path(0.1);
        path.extend(hole.iter());
        self.scene
            .fill(Fill::EvenOdd, Affine::IDENTITY, color, None, &path);
    }

    fn draw_selection_ring(&mut self, bounds: Rect, rect: Rect, s: f64) {
        let outer = rect.inflate(1.5 * s, 1.5 * s);
        let mut outside = bounds.to_path(0.1);
        outside.extend(RoundedRect::from_rect(rect, SELECTION_RADIUS * s).path_elements(0.1));
        self.scene
            .push_clip_layer(Fill::EvenOdd, Affine::IDENTITY, &outside);
        self.scene.draw_blurred_rounded_rect(
            Affine::IDENTITY,
            outer,
            ACCENT_GLOW,
            (SELECTION_RADIUS + 1.0) * s,
            GLOW_SIGMA * s,
        );
        self.scene.pop_layer();

        self.scene.stroke(
            &Stroke::new(3.0 * s),
            Affine::IDENTITY,
            ACCENT_RING,
            None,
            &RoundedRect::from_rect(outer, (SELECTION_RADIUS + 1.0) * s),
        );
        self.scene.stroke(
            &Stroke::new(s),
            Affine::IDENTITY,
            RING_WHITE,
            None,
            &RoundedRect::from_rect(rect.inflate(0.5 * s, 0.5 * s), SELECTION_RADIUS * s),
        );
    }

    fn draw_badge(&mut self, label: &str, selection: Rect, bounds: Rect, s: f64) {
        let mut builder = self
            .layouts
            .ranged_builder(&mut self.fonts, label, s as f32, true);
        builder.push_default(StyleProperty::FontFamily(FontFamily::Source(
            FONT_STACK.into(),
        )));
        builder.push_default(StyleProperty::FontSize(BADGE_FONT_SIZE));
        builder.push_default(StyleProperty::FontWeight(FontWeight::SEMI_BOLD));
        builder.push_default(StyleProperty::FontFeatures("\"tnum\" 1".into()));
        let mut layout = builder.build(label);
        layout.break_all_lines(None);

        let text = (f64::from(layout.width()), f64::from(layout.height()));
        let badge = badge_frame(selection, text, bounds, s);
        self.scene.fill(
            Fill::NonZero,
            Affine::IDENTITY,
            BADGE_FILL,
            None,
            &RoundedRect::from_rect(badge, BADGE_RADIUS * s),
        );

        let origin = (
            badge.x0 + BADGE_PADDING.0 * s,
            badge.y0 + BADGE_PADDING.1 * s,
        );
        for line in layout.lines() {
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(run) = item else {
                    continue;
                };
                let (x, y) = (run.offset(), run.baseline());
                let coords: Vec<i16> = run
                    .run()
                    .normalized_coords()
                    .iter()
                    .map(|coord| coord.to_bits())
                    .collect();
                let mut advance = x;
                let glyphs = run.glyphs().map(|glyph| {
                    let positioned = Glyph {
                        id: glyph.id,
                        x: advance + glyph.x,
                        y: y - glyph.y,
                    };
                    advance += glyph.advance;
                    positioned
                });
                self.scene
                    .draw_glyphs(run.run().font())
                    .font_size(run.run().font_size())
                    .normalized_coords(&coords)
                    .transform(Affine::translate(origin))
                    .brush(BADGE_TEXT)
                    .hint(true)
                    .draw(Fill::NonZero, glyphs);
            }
        }
    }
}

/// Where the size badge goes: centred just above the selection, kept inside the monitor.
#[must_use]
pub fn badge_frame(selection: Rect, text: (f64, f64), bounds: Rect, scale: f64) -> Rect {
    let width = text.0 + 2.0 * BADGE_PADDING.0 * scale;
    let height = text.1 + 2.0 * BADGE_PADDING.1 * scale;
    let margin = BADGE_MARGIN * scale;
    let x = (selection.center().x - width / 2.0)
        .min(bounds.x1 - width - margin)
        .max(bounds.x0 + margin);
    let y = (selection.y0 - BADGE_GAP * scale - height)
        .min(bounds.y1 - height - margin)
        .max(bounds.y0 + margin);
    Rect::new(x, y, x + width, y + height)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect::new(0.0, 0.0, 1920.0, 1080.0);

    #[test]
    fn badge_sits_centred_above_the_selection() {
        let badge = badge_frame(
            Rect::new(500.0, 400.0, 900.0, 700.0),
            (60.0, 14.0),
            SCREEN,
            1.0,
        );
        assert_eq!(badge, Rect::new(663.0, 373.0, 737.0, 393.0));
    }

    #[test]
    fn badge_scales_with_the_monitor() {
        let badge = badge_frame(
            Rect::new(500.0, 400.0, 900.0, 700.0),
            (90.0, 21.0),
            SCREEN,
            1.5,
        );
        assert!((badge.width() - 111.0).abs() < 1e-9);
        assert!((badge.y1 - (400.0 - 10.5)).abs() < 1e-9);
    }

    #[test]
    fn badge_stays_on_screen_near_the_edges() {
        let top_left = badge_frame(Rect::new(0.0, 0.0, 40.0, 40.0), (60.0, 14.0), SCREEN, 1.0);
        assert_eq!((top_left.x0, top_left.y0), (6.0, 6.0));
        let right = badge_frame(
            Rect::new(1900.0, 500.0, 1920.0, 600.0),
            (60.0, 14.0),
            SCREEN,
            1.0,
        );
        assert_eq!(right.x1, 1914.0);
    }
}
