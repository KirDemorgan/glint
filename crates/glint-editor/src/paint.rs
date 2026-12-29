use std::collections::HashMap;

use glint_capture::Frame;
use glint_render::{
    ChromeRenderer, FontWeight, GlassLens, Gpu, LensLayer, Line as TextLine, TextStyle, Typesetter,
};
use vello::Scene;
use vello::kurbo::{
    Affine, BezPath, Cap, Circle, Ellipse, Join, Line, ParamCurve, ParamCurveArclen, Point,
    QuadBez, Rect, RoundedRect, Stroke, Vec2,
};
use vello::peniko::{
    BlendMode, Blob, Color, Compose, Fill, ImageAlphaType, ImageBrush, ImageData, ImageFormat,
    ImageQuality, Mix,
};

use crate::document::arrow_curve;
use crate::picture::Picture;
use crate::{Annotation, AnnotationId, Beautify, Document, Handle, Shape};

/// Mosaic block size in logical pixels; scaled by the capture's display scale.
const PIXELATE_BLOCK: f64 = 12.0;
const MARKER_OPACITY: f32 = 0.42;
/// Blank space a crop adds beyond the capture.
const BLANK: Color = Color::WHITE;
const REDACT: Color = Color::from_rgb8(18, 18, 20);
const SPOTLIGHT_DIM: Color = Color::from_rgba8(0, 0, 0, 150);
const TEXT_SHADOW: Color = Color::from_rgba8(0, 0, 0, 110);

/// Exports are rendered in strips of this height, as a texture holds no more than 8192 rows.
const EXPORT_ROWS: u32 = 4096;

/// The part of the document to paint, and the part of the scene that will be seen.
#[derive(Debug, Clone, Copy)]
struct Sight {
    area: Rect,
    window: Option<Rect>,
}

/// What the editor draws over the document while it is being edited.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Overlay {
    pub selected: Option<AnnotationId>,
    /// Text being typed; it gets a caret.
    pub typing: Option<AnnotationId>,
    /// Image pixels per screen pixel, so the overlay keeps a constant on-screen weight.
    pub pixel: f64,
    /// Shows the whole capture instead of the crop, while the crop is being changed.
    pub whole_image: bool,
    /// The part of the scene that will be seen; everything when unknown.
    pub window: Option<Rect>,
}

/// Draws a document: the capture, its annotations, and the editing overlay.
#[derive(Debug)]
pub struct Painter {
    frame: Frame,
    picture: Picture,
    text: Typesetter,
    mosaics: HashMap<[u64; 4], ImageData>,
    lenses: HashMap<AnnotationId, Glass>,
}

/// A glass drop as last rendered, with everything that went into it.
#[derive(Debug)]
struct Glass {
    lens: Annotation,
    below: Vec<Annotation>,
    spotlights: Vec<Rect>,
    layer: LensLayer,
}

impl Painter {
    #[must_use]
    pub fn new(frame: Frame) -> Self {
        Self {
            picture: Picture::new(&frame),
            frame,
            text: Typesetter::new(),
            mosaics: HashMap::new(),
            lenses: HashMap::new(),
        }
    }

    #[must_use]
    pub fn frame(&self) -> &Frame {
        &self.frame
    }

    /// Adds the document to `scene`, mapping image pixels to the scene with `view` and clipping
    /// to the visible (cropped) part.
    pub fn paint(
        &mut self,
        scene: &mut Scene,
        document: &Document,
        view: Affine,
        overlay: Overlay,
    ) {
        let visible = if overlay.whole_image {
            document.bounds().union(document.visible())
        } else {
            document.visible()
        };
        let beautify = document.contents.beautify.filter(|_| !overlay.whole_image);
        let radius = beautify.map_or(0.0, |style| style.radius_for(visible));
        if let Some(style) = beautify {
            paint_backdrop(scene, style, visible, radius, view);
        }
        scene.push_clip_layer(
            Fill::NonZero,
            view,
            &RoundedRect::from_rect(visible, radius),
        );
        let mut used = Vec::new();
        let all = document.contents.annotations.len();
        self.paint_content(
            scene,
            document,
            Sight {
                area: visible,
                window: overlay.window,
            },
            all,
            view,
            &mut used,
        );
        self.mosaics.retain(|key, _| used.contains(key));
        scene.pop_layer();

        let pixel = if overlay.pixel > 0.0 {
            overlay.pixel
        } else {
            1.0
        };
        if let Some(annotation) = overlay.selected.and_then(|id| document.get(id)) {
            paint_selection(scene, annotation, view, pixel);
        }
        if let Some(annotation) = overlay.typing.and_then(|id| document.get(id))
            && let Shape::Text { origin, text } = &annotation.shape
        {
            let line = self.text_line(annotation, text);
            let size = line.size();
            let x = origin.x + size.width + 2.0 * pixel;
            let height = size.height.max(annotation.text_size() * 1.2);
            scene.stroke(
                &Stroke::new(2.0 * pixel),
                view,
                annotation.style.color,
                None,
                &Line::new((x, origin.y), (x, origin.y + height)),
            );
        }
    }

    /// The capture over `sight.area`, blank where the image ends, with the spotlights and the first
    /// `upto` annotations.
    fn paint_content(
        &mut self,
        scene: &mut Scene,
        document: &Document,
        Sight { area, window }: Sight,
        upto: usize,
        view: Affine,
        used: &mut Vec<[u64; 4]>,
    ) {
        if !document.bounds().contains_rect(area) {
            scene.fill(Fill::NonZero, view, BLANK, None, &area);
        }
        self.picture.draw(scene, view, window);
        paint_spotlights(scene, document, area, view);
        for annotation in &document.contents.annotations[..upto] {
            self.paint_annotation(scene, document, annotation, view, used);
        }
    }

    /// Renders the glass drops that changed since the last frame, and frees those that are
    /// gone. Drops are drawn from what lies under them, so call it before [`Self::paint`].
    pub fn prepare(
        &mut self,
        gpu: &Gpu,
        renderer: &mut ChromeRenderer,
        document: &Document,
    ) -> glint_render::Result<()> {
        let gone: Vec<AnnotationId> = self
            .lenses
            .keys()
            .filter(|id| {
                document
                    .get(**id)
                    .and_then(|a| glass_lens(a, 1.0))
                    .is_none()
            })
            .copied()
            .collect();
        for id in gone {
            if let Some(glass) = self.lenses.remove(&id) {
                renderer.release_lens(glass.layer);
            }
        }
        let annotations = &document.contents.annotations;
        let spotlights = spotlight_rects(document);
        for (index, annotation) in annotations.iter().enumerate() {
            let Some(lens) = glass_lens(annotation, document.scale) else {
                continue;
            };
            let below = &annotations[..index];
            let current = self.lenses.get(&annotation.id).is_some_and(|glass| {
                glass.lens == *annotation && glass.below == below && glass.spotlights == spotlights
            });
            if current {
                continue;
            }
            let mut under = Scene::new();
            let mut used = Vec::new();
            let sight = Sight {
                area: document.crop_reach(),
                window: Some(lens.reach()),
            };
            self.paint_content(
                &mut under,
                document,
                sight,
                index,
                Affine::IDENTITY,
                &mut used,
            );
            let previous = self.lenses.remove(&annotation.id).map(|glass| glass.layer);
            let layer = renderer.render_lens(gpu, previous, &lens, &under)?;
            self.lenses.insert(
                annotation.id,
                Glass {
                    lens: annotation.clone(),
                    below: below.to_vec(),
                    spotlights: spotlights.clone(),
                    layer,
                },
            );
        }
        Ok(())
    }

    /// Frees the GPU side of every glass drop, before the painter goes away.
    pub fn release(&mut self, renderer: &mut ChromeRenderer) {
        for (_, glass) in self.lenses.drain() {
            renderer.release_lens(glass.layer);
        }
    }

    fn paint_annotation(
        &mut self,
        scene: &mut Scene,
        document: &Document,
        annotation: &Annotation,
        view: Affine,
        used: &mut Vec<[u64; 4]>,
    ) {
        let style = annotation.style;
        let stroke = Stroke::new(style.width)
            .with_caps(Cap::Round)
            .with_join(Join::Round);
        match &annotation.shape {
            Shape::Arrow { from, to, bend } => {
                paint_arrow(
                    scene,
                    arrow_curve(*from, *to, *bend),
                    style.width,
                    style.color,
                    view,
                );
            }
            Shape::Line { from, to } => {
                scene.stroke(&stroke, view, style.color, None, &Line::new(*from, *to));
            }
            Shape::Rect { rect } => {
                let corner = style.width * 0.8;
                scene.stroke(
                    &stroke,
                    view,
                    style.color,
                    None,
                    &RoundedRect::from_rect(*rect, corner),
                );
            }
            Shape::Ellipse { rect } => {
                scene.stroke(&stroke, view, style.color, None, &Ellipse::from_rect(*rect));
            }
            Shape::Marker { rect } => {
                scene.push_layer(
                    Fill::NonZero,
                    BlendMode::new(Mix::Multiply, Compose::SrcOver),
                    1.0,
                    view,
                    rect,
                );
                scene.fill(
                    Fill::NonZero,
                    view,
                    style.color.with_alpha(MARKER_OPACITY),
                    None,
                    rect,
                );
                scene.pop_layer();
            }
            Shape::Freehand { points } => {
                let mut path = BezPath::new();
                path.move_to(points[0]);
                if points.len() == 1 {
                    path.line_to(points[0]);
                }
                for point in &points[1..] {
                    path.line_to(*point);
                }
                scene.stroke(&stroke, view, style.color, None, &path);
            }
            Shape::Text { origin, text } => {
                let line = self.text_line(annotation, text);
                let shadow = Affine::translate(Vec2::new(0.0, annotation.text_size() * 0.06));
                draw_line(scene, &line, view * shadow, *origin, TEXT_SHADOW);
                draw_line(scene, &line, view, *origin, style.color);
            }
            Shape::Counter { center, number } => {
                self.paint_counter(scene, annotation, *center, *number, view);
            }
            Shape::Redact { rect } => {
                let shape = RoundedRect::from_rect(*rect, 2.0 * document.scale);
                scene.fill(Fill::NonZero, view, REDACT, None, &shape);
            }
            Shape::Spotlight { .. } => {}
            Shape::Lens { .. } => {
                if let Some(lens) = glass_lens(annotation, document.scale)
                    && let Some(glass) = self.lenses.get(&annotation.id)
                    && glass.lens == *annotation
                {
                    lens.draw(scene, view, &glass.layer);
                }
            }
            Shape::Pixelate { rect } => {
                let block = (PIXELATE_BLOCK * document.scale).round().max(2.0);
                let key = rect_key(*rect);
                let (grid, mosaic) = mosaic(&self.frame, *rect, block);
                let image = self.mosaics.entry(key).or_insert(mosaic).clone();
                used.push(key);
                scene.push_clip_layer(Fill::NonZero, view, rect);
                scene.draw_image(
                    &ImageBrush::new(image).with_quality(ImageQuality::Low),
                    view * Affine::translate(grid.origin().to_vec2()) * Affine::scale(block),
                );
                scene.pop_layer();
            }
        }
    }

    fn paint_counter(
        &mut self,
        scene: &mut Scene,
        annotation: &Annotation,
        center: Point,
        number: u32,
        view: Affine,
    ) {
        let color = annotation.style.color;
        let radius = annotation.counter_radius();
        let badge = Circle::new(center, radius);
        scene.fill(Fill::NonZero, view, color, None, &badge);
        scene.stroke(
            &Stroke::new(radius * 0.12),
            view,
            Color::WHITE,
            None,
            &badge,
        );
        #[expect(clippy::cast_possible_truncation, reason = "a font size")]
        let size = (radius * 1.15) as f32;
        let label = self.text.line(
            &number.to_string(),
            TextStyle {
                size,
                weight: FontWeight::BOLD,
                tabular: true,
            },
            1.0,
        );
        let extent = label.size();
        let origin = Point::new(
            center.x - extent.width / 2.0,
            center.y - extent.height / 2.0,
        );
        draw_line(scene, &label, view, origin, contrast_on(color));
    }

    fn text_line(&mut self, annotation: &Annotation, text: &str) -> TextLine {
        self.text.line(
            text,
            TextStyle {
                size: annotation.text_size() as f32,
                weight: FontWeight::SEMI_BOLD,
                tabular: false,
            },
            1.0,
        )
    }

    /// Renders the document as it will be shared: cropped, without the editing overlay.
    pub fn export(
        &mut self,
        gpu: &Gpu,
        renderer: &mut ChromeRenderer,
        document: &Document,
    ) -> glint_render::Result<Frame> {
        self.prepare(gpu, renderer, document)?;
        let visible = document.canvas();
        let left = visible.x0.round();
        let top = visible.y0.round();
        let width = (visible.width().round() as u32).max(1);
        let height = (visible.height().round() as u32).max(1);
        let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
        for start in (0..height).step_by(EXPORT_ROWS as usize) {
            let rows = EXPORT_ROWS.min(height - start);
            let mut scene = Scene::new();
            self.paint(
                &mut scene,
                document,
                Affine::translate((-left, -top - f64::from(start))),
                Overlay {
                    window: Some(Rect::new(0.0, 0.0, f64::from(width), f64::from(rows))),
                    ..Overlay::default()
                },
            );
            let rgba = renderer.render_rgba(gpu, &scene, width, rows)?;
            pixels.extend(
                rgba.as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|&[r, g, b, a]| [b, g, r, a]),
            );
        }
        let origin = self.frame.bounds;
        Ok(Frame {
            monitor: self.frame.monitor,
            bounds: glint_platform::Rect::new(
                origin.left + left as i32,
                origin.top + top as i32,
                origin.left + left as i32 + width as i32,
                origin.top + top as i32 + height as i32,
            ),
            width,
            height,
            pixels,
        })
    }
}

/// Dims the capture outside every spotlight at once, so overlapping spotlights stay clear.
/// Annotations are drawn afterwards and stay bright, since they often point into the light.
fn paint_spotlights(scene: &mut Scene, document: &Document, visible: Rect, view: Affine) {
    let spots = spotlight_rects(document);
    if spots.is_empty() {
        return;
    }
    let radius = 10.0 * document.scale;
    scene.push_layer(Fill::NonZero, BlendMode::default(), 1.0, view, &visible);
    scene.fill(Fill::NonZero, view, SPOTLIGHT_DIM, None, &visible);
    for spot in spots {
        let hole = RoundedRect::from_rect(spot, radius);
        scene.push_layer(
            Fill::NonZero,
            BlendMode::new(Mix::Normal, Compose::DestOut),
            1.0,
            view,
            &hole,
        );
        scene.fill(Fill::NonZero, view, Color::BLACK, None, &hole);
        scene.pop_layer();
    }
    scene.pop_layer();
}

fn spotlight_rects(document: &Document) -> Vec<Rect> {
    document
        .contents
        .annotations
        .iter()
        .filter_map(|annotation| match annotation.shape {
            Shape::Spotlight { rect } => Some(rect),
            _ => None,
        })
        .collect()
}

/// The glass a drop annotation is rendered with.
fn glass_lens(annotation: &Annotation, scale: f64) -> Option<GlassLens> {
    match annotation.shape {
        Shape::Lens {
            center,
            radius,
            zoom,
        } => Some(GlassLens {
            center,
            radius,
            zoom,
            scale,
        }),
        _ => None,
    }
}

/// The gradient around the screenshot and the soft shadow under it.
fn paint_backdrop(scene: &mut Scene, style: Beautify, image: Rect, radius: f64, view: Affine) {
    let canvas = style.canvas_for(image);
    style.backdrop().paint(scene, view, &canvas);
    if style.shadow {
        let padding = style.padding_for(image);
        scene.draw_blurred_rounded_rect(
            view * Affine::translate((0.0, padding * 0.12)),
            image,
            Color::from_rgba8(0, 0, 0, 100),
            radius,
            padding * 0.3,
        );
    }
}

/// Handles of the selected annotation, or a dashed frame around one that has none.
fn paint_selection(scene: &mut Scene, annotation: &Annotation, view: Affine, pixel: f64) {
    let handles = annotation.handles();
    if handles.is_empty() {
        let margin = annotation.style.width / 2.0 + 4.0 * pixel;
        scene.stroke(
            &Stroke::new(1.5 * pixel).with_dashes(0.0, [5.0 * pixel, 4.0 * pixel]),
            view,
            glint_render::theme().accent,
            None,
            &annotation.bounds().inflate(margin, margin),
        );
        return;
    }
    for (handle, at) in handles {
        let knob = Circle::new(at, 5.0 * pixel);
        let fill = if handle == Handle::Bend {
            glint_render::theme().accent
        } else {
            Color::WHITE
        };
        scene.draw_blurred_rounded_rect(
            view * Affine::translate((0.0, pixel)),
            Rect::from_center_size(at, (10.0 * pixel, 10.0 * pixel)),
            Color::from_rgba8(0, 0, 0, 90),
            5.0 * pixel,
            2.0 * pixel,
        );
        scene.fill(Fill::NonZero, view, fill, None, &knob);
        scene.stroke(
            &Stroke::new(1.5 * pixel),
            view,
            glint_render::theme().accent,
            None,
            &knob,
        );
    }
}

fn draw_line(scene: &mut Scene, line: &TextLine, view: Affine, origin: Point, color: Color) {
    let mut glyphs = Scene::new();
    line.draw(&mut glyphs, origin, color);
    scene.append(&glyphs, Some(view));
}

/// White on dark colours, near-black on light ones.
fn contrast_on(color: Color) -> Color {
    let [r, g, b, _] = color.to_rgba8().to_u8_array();
    let luma = 0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b);
    if luma > 170.0 {
        Color::from_rgb8(28, 28, 30)
    } else {
        Color::WHITE
    }
}

fn paint_arrow(scene: &mut Scene, curve: QuadBez, width: f64, color: Color, view: Affine) {
    let length = curve.arclen(0.05);
    if length < f64::EPSILON {
        return;
    }
    let tangent = curve.p2 - curve.p1;
    let tangent = if tangent.hypot() > f64::EPSILON {
        tangent
    } else {
        curve.p2 - curve.p0
    };
    let direction = tangent / tangent.hypot();
    let head = (width * 4.2).max(10.0).min(length * 0.6);
    let half = head * 0.55;
    let to = curve.p2;
    let base = to - direction * head;
    let normal = Vec2::new(-direction.y, direction.x);
    let shaft_end = curve.inv_arclen((length - head * 0.8).max(0.0), 0.05);
    let mut shaft = BezPath::new();
    shaft.move_to(curve.p0);
    let part = curve.subsegment(0.0..shaft_end);
    shaft.quad_to(part.p1, part.p2);
    scene.stroke(
        &Stroke::new(width).with_caps(Cap::Round),
        view,
        color,
        None,
        &shaft,
    );
    let mut tip = BezPath::new();
    tip.move_to(to);
    tip.line_to(base + normal * half);
    tip.quad_to(base + direction * (head * 0.25), base - normal * half);
    tip.close_path();
    scene.fill(Fill::NonZero, view, color, None, &tip);
    scene.stroke(
        &Stroke::new(width * 0.35).with_join(Join::Round),
        view,
        color,
        None,
        &tip,
    );
}

fn rect_key(rect: Rect) -> [u64; 4] {
    [rect.x0, rect.y0, rect.x1, rect.y1].map(f64::to_bits)
}

/// Averages the capture over square blocks covering `rect`. The grid is anchored to the image,
/// so moving the rectangle reveals no more of what is under it than standing still.
fn mosaic(frame: &Frame, rect: Rect, block: f64) -> (Rect, ImageData) {
    let bounds = Rect::new(0.0, 0.0, f64::from(frame.width), f64::from(frame.height));
    let area = rect.intersect(bounds);
    let grid = Rect::new(
        (area.x0 / block).floor() * block,
        (area.y0 / block).floor() * block,
        (area.x1 / block).ceil() * block,
        (area.y1 / block).ceil() * block,
    );
    let columns = ((grid.width() / block).round() as u32).max(1);
    let rows = ((grid.height() / block).round() as u32).max(1);
    let block_px = block as u32;
    let stride = frame.width as usize * 4;
    let mut pixels = Vec::with_capacity((columns * rows * 4) as usize);
    for row in 0..rows {
        let y0 = (grid.y0 as u32 + row * block_px).min(frame.height.saturating_sub(1));
        let y1 = (y0 + block_px).min(frame.height).max(y0 + 1);
        for column in 0..columns {
            let x0 = (grid.x0 as u32 + column * block_px).min(frame.width.saturating_sub(1));
            let x1 = (x0 + block_px).min(frame.width).max(x0 + 1);
            let mut sum = [0u64; 4];
            for y in y0..y1 {
                let line = &frame.pixels[y as usize * stride..][..stride];
                for pixel in line[x0 as usize * 4..x1 as usize * 4].as_chunks::<4>().0 {
                    for (total, &channel) in sum.iter_mut().zip(pixel) {
                        *total += u64::from(channel);
                    }
                }
            }
            let count = u64::from((y1 - y0) * (x1 - x0));
            pixels.extend(sum.map(|total| ((total + count / 2) / count) as u8));
        }
    }
    let image = ImageData {
        data: Blob::from(pixels),
        format: ImageFormat::Bgra8,
        alpha_type: ImageAlphaType::Alpha,
        width: columns,
        height: rows,
    };
    (grid, image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_platform::MonitorId;

    fn frame(width: u32, height: u32) -> Frame {
        let pixels = (0..height)
            .flat_map(|y| (0..width).map(move |x| [x as u8, y as u8, 0, 255]))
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
    fn mosaic_averages_blocks_on_a_grid_anchored_to_the_image() {
        let source = frame(40, 20);
        let (grid, image) = mosaic(&source, Rect::new(5.0, 3.0, 25.0, 12.0), 10.0);
        assert_eq!(grid, Rect::new(0.0, 0.0, 30.0, 20.0));
        assert_eq!((image.width, image.height), (3, 2));
        let first = &image.data.data()[..4];
        assert_eq!(first, &[5, 5, 0, 255], "average of x 0..10 and y 0..10");
        let last = &image.data.data()[(5 * 4)..(6 * 4)];
        assert_eq!(last, &[25, 15, 0, 255]);
    }

    #[test]
    fn mosaic_of_an_area_outside_the_image_is_still_an_image() {
        let source = frame(8, 8);
        let (_, image) = mosaic(&source, Rect::new(20.0, 20.0, 30.0, 30.0), 4.0);
        assert!(image.width >= 1 && image.height >= 1);
    }

    #[test]
    fn badge_text_contrasts_with_its_colour() {
        assert_eq!(
            contrast_on(Color::from_rgb8(255, 204, 0)),
            Color::from_rgb8(28, 28, 30)
        );
        assert_eq!(contrast_on(Color::from_rgb8(255, 59, 48)), Color::WHITE);
        assert_eq!(contrast_on(Color::WHITE), Color::from_rgb8(28, 28, 30));
    }
}
