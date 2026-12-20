use std::sync::LazyLock;
use vello::kurbo::{
    Line, ParamCurve, ParamCurveExtrema, ParamCurveNearest, Point, QuadBez, Rect, Size, Vec2,
};

use glint_render::Oklch;
use vello::peniko::Color;

/// Annotation colours offered in the palette, in order: red, orange, yellow, green, blue,
/// violet, white and ink. The hues share one lightness and chroma band in OKLCH, so none of them
/// shouts louder than the others; yellow sits higher because the eye reads it darker.
pub static PALETTE: LazyLock<[Color; 8]> = LazyLock::new(|| {
    [
        Oklch::new(0.64, 0.24, 27.0),
        Oklch::new(0.75, 0.19, 55.0),
        Oklch::new(0.88, 0.18, 96.0),
        Oklch::new(0.74, 0.21, 150.0),
        Oklch::new(0.63, 0.21, 256.0),
        Oklch::new(0.61, 0.25, 302.0),
        Oklch::new(0.99, 0.0, 0.0),
        Oklch::new(0.22, 0.012, 270.0),
    ]
    .map(Oklch::to_color)
});

/// Stroke weights in logical pixels; scaled by the capture's display scale.
pub const WEIGHTS: [f64; 3] = [3.0, 6.0, 10.0];

/// Text height relative to the stroke weight it is drawn with.
const TEXT_SIZE_PER_WEIGHT: f64 = 5.0;
/// Counter badge radius relative to the stroke weight.
const COUNTER_RADIUS_PER_WEIGHT: f64 = 3.2;
/// Average glyph advance relative to the font size, for laying out text before it is shaped.
const AVERAGE_ADVANCE: f64 = 0.56;
const LINE_HEIGHT: f64 = 1.3;

/// Magnifications a glass drop steps through, and the one it starts at.
pub const LENS_ZOOM_RANGE: std::ops::RangeInclusive<f64> = 1.5..=4.0;
pub const LENS_ZOOM_STEP: f64 = 0.5;
pub const LENS_ZOOM: f64 = 2.0;
/// Radius of a drop placed with a click, in logical pixels.
pub const LENS_RADIUS: f64 = 56.0;
/// Smallest and largest drop radius, in image pixels.
pub const LENS_RADIUS_RANGE: std::ops::RangeInclusive<f64> = 8.0..=1200.0;

/// Identifies an annotation for as long as the document lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AnnotationId(pub u64);

/// How an annotation is drawn.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    pub color: Color,
    /// Stroke width in image pixels.
    pub width: f64,
}

/// The geometry of an annotation, in image pixels.
#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// A straight arrow, or one bowed through `bend`, the curve's control point.
    Arrow {
        from: Point,
        to: Point,
        bend: Option<Point>,
    },
    Line {
        from: Point,
        to: Point,
    },
    Rect {
        rect: Rect,
    },
    Ellipse {
        rect: Rect,
    },
    /// A translucent highlighter stroke over a rectangle.
    Marker {
        rect: Rect,
    },
    Freehand {
        points: Vec<Point>,
    },
    Text {
        origin: Point,
        text: String,
    },
    Counter {
        center: Point,
        number: u32,
    },
    /// Hides what is under the rectangle behind large square blocks.
    Pixelate {
        rect: Rect,
    },
    /// Covers the rectangle with a solid fill, for what must not be guessed at all.
    Redact {
        rect: Rect,
    },
    /// Dims everything outside the rectangle.
    Spotlight {
        rect: Rect,
    },
    /// A drop of liquid glass magnifying what lies under it `zoom` times.
    Lens {
        center: Point,
        radius: f64,
        zoom: f64,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Annotation {
    pub id: AnnotationId,
    pub shape: Shape,
    pub style: Style,
}

impl Annotation {
    /// Font size of a text annotation.
    #[must_use]
    pub fn text_size(&self) -> f64 {
        self.style.width * TEXT_SIZE_PER_WEIGHT
    }

    /// Radius of a counter badge.
    #[must_use]
    pub fn counter_radius(&self) -> f64 {
        self.style.width * COUNTER_RADIUS_PER_WEIGHT
    }

    /// The area the annotation covers, before stroke width.
    #[must_use]
    pub fn bounds(&self) -> Rect {
        match &self.shape {
            Shape::Arrow { from, to, bend } => arrow_curve(*from, *to, *bend).bounding_box(),
            Shape::Line { from, to } => Rect::from_points(*from, *to),
            Shape::Rect { rect }
            | Shape::Ellipse { rect }
            | Shape::Marker { rect }
            | Shape::Pixelate { rect }
            | Shape::Redact { rect }
            | Shape::Spotlight { rect } => *rect,
            Shape::Freehand { points } => points
                .iter()
                .fold(Rect::from_points(points[0], points[0]), |bounds, point| {
                    bounds.union_pt(*point)
                }),
            Shape::Text { origin, text } => {
                let size = self.text_size();
                let characters = text.chars().count().max(1) as f64;
                Rect::from_origin_size(
                    *origin,
                    Size::new(characters * size * AVERAGE_ADVANCE, size * LINE_HEIGHT),
                )
            }
            Shape::Counter { center, .. } => {
                let radius = self.counter_radius();
                Rect::from_center_size(*center, (radius * 2.0, radius * 2.0))
            }
            Shape::Lens { center, radius, .. } => {
                Rect::from_center_size(*center, (radius * 2.0, radius * 2.0))
            }
        }
    }

    /// Whether `point` is on the annotation, allowing `tolerance` pixels of slack.
    #[must_use]
    pub fn hit(&self, point: Point, tolerance: f64) -> bool {
        let reach = tolerance + self.style.width / 2.0;
        let near_segment =
            |a: Point, b: Point| Line::new(a, b).nearest(point, 0.1).distance_sq.sqrt() <= reach;
        match &self.shape {
            Shape::Arrow { from, to, bend } => {
                let curve = arrow_curve(*from, *to, *bend);
                curve.nearest(point, 0.1).distance_sq.sqrt() <= reach
            }
            Shape::Line { from, to } => near_segment(*from, *to),
            Shape::Freehand { points } => match points.as_slice() {
                [single] => single.distance(point) <= reach,
                many => many.windows(2).any(|pair| near_segment(pair[0], pair[1])),
            },
            Shape::Rect { rect }
            | Shape::Marker { rect }
            | Shape::Pixelate { rect }
            | Shape::Redact { rect }
            | Shape::Spotlight { rect } => rect.inflate(reach, reach).contains(point),
            Shape::Ellipse { rect } => {
                let radii = Vec2::new(rect.width() / 2.0 + reach, rect.height() / 2.0 + reach);
                let offset = point - rect.center();
                (offset.x / radii.x).powi(2) + (offset.y / radii.y).powi(2) <= 1.0
            }
            Shape::Text { .. } => self.bounds().inflate(tolerance, tolerance).contains(point),
            Shape::Counter { center, .. } => {
                center.distance(point) <= self.counter_radius() + tolerance
            }
            Shape::Lens { center, radius, .. } => center.distance(point) <= radius + tolerance,
        }
    }

    /// Moves the annotation by `delta`.
    pub fn translate(&mut self, delta: Vec2) {
        match &mut self.shape {
            Shape::Arrow { from, to, bend } => {
                *from += delta;
                *to += delta;
                if let Some(bend) = bend {
                    *bend += delta;
                }
            }
            Shape::Line { from, to } => {
                *from += delta;
                *to += delta;
            }
            Shape::Rect { rect }
            | Shape::Ellipse { rect }
            | Shape::Marker { rect }
            | Shape::Pixelate { rect }
            | Shape::Redact { rect }
            | Shape::Spotlight { rect } => *rect = *rect + delta,
            Shape::Freehand { points } => points.iter_mut().for_each(|point| *point += delta),
            Shape::Text { origin, .. } => *origin += delta,
            Shape::Counter { center, .. } | Shape::Lens { center, .. } => *center += delta,
        }
    }
}

/// `zoom` one wheel step in the direction of `notches`, kept within [`LENS_ZOOM_RANGE`].
#[must_use]
pub fn step_lens_zoom(zoom: f64, notches: f64) -> f64 {
    let stepped = if notches > 0.0 {
        zoom + LENS_ZOOM_STEP
    } else if notches < 0.0 {
        zoom - LENS_ZOOM_STEP
    } else {
        zoom
    };
    stepped.clamp(*LENS_ZOOM_RANGE.start(), *LENS_ZOOM_RANGE.end())
}

/// The arrow's shaft: a quadratic curve that is straight when there is no bend.
#[must_use]
pub fn arrow_curve(from: Point, to: Point, bend: Option<Point>) -> QuadBez {
    QuadBez::new(from, bend.unwrap_or_else(|| from.midpoint(to)), to)
}

/// The point halfway along the arrow, where its bend handle sits.
#[must_use]
pub fn arrow_middle(from: Point, to: Point, bend: Option<Point>) -> Point {
    arrow_curve(from, to, bend).eval(0.5)
}

/// The parts of a document that edits change, kept whole for undo.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Contents {
    pub annotations: Vec<Annotation>,
    /// The part of the image that is kept, or all of it.
    pub crop: Option<Rect>,
    /// The backdrop the kept part is presented on, if any.
    pub beautify: Option<crate::Beautify>,
}

/// A screenshot and everything drawn over it.
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    pub width: u32,
    pub height: u32,
    /// Display scale of the monitor the capture came from; stroke weights follow it.
    pub scale: f64,
    pub contents: Contents,
    next_id: u64,
}

impl Document {
    #[must_use]
    pub fn new(width: u32, height: u32, scale: f64) -> Self {
        Self {
            width,
            height,
            scale,
            contents: Contents::default(),
            next_id: 1,
        }
    }

    #[must_use]
    pub fn bounds(&self) -> Rect {
        Rect::new(0.0, 0.0, f64::from(self.width), f64::from(self.height))
    }

    /// What the exported image shows: the crop, or the whole image.
    #[must_use]
    pub fn visible(&self) -> Rect {
        self.contents.crop.unwrap_or_else(|| self.bounds())
    }

    /// How far the crop may reach: the image and half its longer side around it, which becomes
    /// blank space for notes.
    #[must_use]
    pub fn crop_reach(&self) -> Rect {
        let margin = f64::from(self.width.max(self.height)) / 2.0;
        self.bounds().inflate(margin, margin)
    }

    /// Whether the crop reaches past the image, adding blank space.
    #[must_use]
    pub fn is_extended(&self) -> bool {
        let bounds = self.bounds();
        let visible = self.visible();
        visible.x0 < bounds.x0
            || visible.y0 < bounds.y0
            || visible.x1 > bounds.x1
            || visible.y1 > bounds.y1
    }

    /// Everything the exported picture shows: the visible part and its backdrop.
    #[must_use]
    pub fn canvas(&self) -> Rect {
        let visible = self.visible();
        self.contents
            .beautify
            .map_or(visible, |style| style.canvas_for(visible))
    }

    pub fn add(&mut self, shape: Shape, style: Style) -> AnnotationId {
        let id = AnnotationId(self.next_id);
        self.next_id += 1;
        self.contents
            .annotations
            .push(Annotation { id, shape, style });
        id
    }

    #[must_use]
    pub fn get(&self, id: AnnotationId) -> Option<&Annotation> {
        self.contents.annotations.iter().find(|a| a.id == id)
    }

    pub fn get_mut(&mut self, id: AnnotationId) -> Option<&mut Annotation> {
        self.contents.annotations.iter_mut().find(|a| a.id == id)
    }

    pub fn remove(&mut self, id: AnnotationId) -> Option<Annotation> {
        let index = self.contents.annotations.iter().position(|a| a.id == id)?;
        Some(self.contents.annotations.remove(index))
    }

    /// The topmost annotation under `point`.
    #[must_use]
    pub fn hit(&self, point: Point, tolerance: f64) -> Option<AnnotationId> {
        self.contents
            .annotations
            .iter()
            .rev()
            .find(|a| a.hit(point, tolerance))
            .map(|a| a.id)
    }

    /// The number the next counter badge gets.
    #[must_use]
    pub fn next_counter(&self) -> u32 {
        self.contents
            .annotations
            .iter()
            .filter_map(|a| match a.shape {
                Shape::Counter { number, .. } => Some(number),
                _ => None,
            })
            .max()
            .unwrap_or(0)
            + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(width: f64) -> Style {
        Style {
            color: PALETTE[0],
            width,
        }
    }

    fn annotation(shape: Shape) -> Annotation {
        Annotation {
            id: AnnotationId(1),
            shape,
            style: style(4.0),
        }
    }

    #[test]
    fn lines_and_arrows_are_hit_near_the_segment_only() {
        let arrow = annotation(Shape::Arrow {
            from: Point::new(0.0, 0.0),
            to: Point::new(100.0, 0.0),
            bend: None,
        });
        assert!(arrow.hit(Point::new(50.0, 5.0), 3.0));
        assert!(!arrow.hit(Point::new(50.0, 6.0), 3.0));
        assert!(!arrow.hit(Point::new(110.0, 0.0), 3.0));
    }

    #[test]
    fn a_bent_arrow_is_hit_along_its_curve_and_moves_with_its_bend() {
        let mut arrow = annotation(Shape::Arrow {
            from: Point::new(0.0, 0.0),
            to: Point::new(100.0, 0.0),
            bend: Some(Point::new(50.0, 80.0)),
        });
        assert_eq!(
            arrow_middle(
                Point::ZERO,
                Point::new(100.0, 0.0),
                Some(Point::new(50.0, 80.0))
            ),
            Point::new(50.0, 40.0)
        );
        assert!(arrow.hit(Point::new(50.0, 40.0), 1.0));
        assert!(!arrow.hit(Point::new(50.0, 0.0), 1.0), "the chord is empty");
        assert!((arrow.bounds().y1 - 40.0).abs() < 1e-9);
        arrow.translate(Vec2::new(10.0, 0.0));
        assert!(
            matches!(arrow.shape, Shape::Arrow { bend: Some(bend), .. } if bend == Point::new(60.0, 80.0))
        );
    }

    #[test]
    fn closed_shapes_are_hit_inside_and_on_their_edge() {
        let rect = annotation(Shape::Rect {
            rect: Rect::new(10.0, 10.0, 50.0, 30.0),
        });
        assert!(rect.hit(Point::new(30.0, 20.0), 0.0));
        assert!(rect.hit(Point::new(8.0, 20.0), 0.0));
        assert!(!rect.hit(Point::new(4.0, 20.0), 1.0));

        let ellipse = annotation(Shape::Ellipse {
            rect: Rect::new(0.0, 0.0, 100.0, 50.0),
        });
        assert!(ellipse.hit(Point::new(50.0, 25.0), 0.0));
        assert!(!ellipse.hit(Point::new(3.0, 3.0), 1.0), "outside the curve");
    }

    #[test]
    fn freehand_text_and_counters_are_hit_where_they_are_drawn() {
        let dot = annotation(Shape::Freehand {
            points: vec![Point::new(5.0, 5.0)],
        });
        assert!(dot.hit(Point::new(7.0, 5.0), 1.0));
        let scribble = annotation(Shape::Freehand {
            points: vec![
                Point::new(0.0, 0.0),
                Point::new(10.0, 10.0),
                Point::new(20.0, 0.0),
            ],
        });
        assert!(scribble.hit(Point::new(15.0, 5.0), 1.0));
        assert!(!scribble.hit(Point::new(10.0, 0.0), 1.0));
        assert_eq!(scribble.bounds(), Rect::new(0.0, 0.0, 20.0, 10.0));

        let text = annotation(Shape::Text {
            origin: Point::new(0.0, 0.0),
            text: "Hello".into(),
        });
        assert_eq!(text.text_size(), 20.0);
        assert!(text.hit(Point::new(40.0, 10.0), 0.0));
        assert!(!text.hit(Point::new(80.0, 10.0), 0.0));

        let counter = annotation(Shape::Counter {
            center: Point::new(50.0, 50.0),
            number: 1,
        });
        assert!(counter.hit(Point::new(60.0, 50.0), 0.0));
        assert!(!counter.hit(Point::new(70.0, 50.0), 0.0));
    }

    #[test]
    fn translating_moves_every_kind_of_shape() {
        let delta = Vec2::new(3.0, -2.0);
        let shapes = [
            Shape::Line {
                from: Point::ZERO,
                to: Point::new(1.0, 1.0),
            },
            Shape::Pixelate {
                rect: Rect::new(0.0, 0.0, 4.0, 4.0),
            },
            Shape::Freehand {
                points: vec![Point::ZERO, Point::new(2.0, 2.0)],
            },
            Shape::Text {
                origin: Point::ZERO,
                text: "a".into(),
            },
            Shape::Counter {
                center: Point::ZERO,
                number: 2,
            },
        ];
        for shape in shapes {
            let mut moved = annotation(shape);
            let before = moved.bounds();
            moved.translate(delta);
            assert_eq!(moved.bounds(), before + delta);
        }
    }

    #[test]
    fn document_assigns_ids_finds_topmost_and_numbers_counters() {
        let mut document = Document::new(200, 100, 1.0);
        assert_eq!(document.visible(), Rect::new(0.0, 0.0, 200.0, 100.0));
        let below = document.add(
            Shape::Rect {
                rect: Rect::new(0.0, 0.0, 100.0, 100.0),
            },
            style(2.0),
        );
        let above = document.add(
            Shape::Counter {
                center: Point::new(50.0, 50.0),
                number: document.next_counter(),
            },
            style(2.0),
        );
        assert_ne!(below, above);
        assert_eq!(document.next_counter(), 2);
        assert_eq!(document.hit(Point::new(50.0, 50.0), 1.0), Some(above));
        assert_eq!(document.hit(Point::new(10.0, 10.0), 1.0), Some(below));
        assert_eq!(document.hit(Point::new(150.0, 50.0), 1.0), None);
        assert!(document.remove(above).is_some());
        assert!(document.remove(above).is_none());
        assert_eq!(document.get(below).unwrap().id, below);
        document.contents.crop = Some(Rect::new(10.0, 10.0, 60.0, 40.0));
        assert_eq!(document.visible().width(), 50.0);
    }
}

#[cfg(test)]
mod lens_tests {
    use super::*;

    fn drop_at(center: (f64, f64), radius: f64) -> Annotation {
        Annotation {
            id: AnnotationId(1),
            shape: Shape::Lens {
                center: center.into(),
                radius,
                zoom: LENS_ZOOM,
            },
            style: Style {
                color: PALETTE[0],
                width: 10.0,
            },
        }
    }

    #[test]
    fn a_drop_is_hit_inside_its_circle_regardless_of_stroke_weight() {
        let lens = drop_at((100.0, 100.0), 40.0);
        assert_eq!(lens.bounds(), Rect::new(60.0, 60.0, 140.0, 140.0));
        assert!(lens.hit(Point::new(100.0, 140.0), 0.0));
        assert!(lens.hit(Point::new(100.0, 142.0), 2.0));
        assert!(
            !lens.hit(Point::new(132.0, 132.0), 2.0),
            "the square's corner"
        );
    }

    #[test]
    fn a_drop_moves_by_its_centre() {
        let mut lens = drop_at((10.0, 20.0), 5.0);
        lens.translate(Vec2::new(3.0, -4.0));
        assert!(
            matches!(lens.shape, Shape::Lens { center, .. } if center == Point::new(13.0, 16.0))
        );
    }

    #[test]
    fn zoom_steps_by_half_in_the_wheel_direction_within_its_range() {
        assert_eq!(step_lens_zoom(2.0, 1.0), 2.5);
        assert_eq!(step_lens_zoom(2.0, -0.2), 1.5);
        assert_eq!(step_lens_zoom(2.0, 0.0), 2.0);
        assert_eq!(step_lens_zoom(4.0, 1.0), 4.0);
        assert_eq!(step_lens_zoom(1.5, -3.0), 1.5);
    }
}
