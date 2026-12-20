use std::f64::consts::FRAC_PI_4;

use vello::kurbo::{Point, Rect, Vec2};

use crate::document::arrow_middle;
use crate::{Annotation, Shape};

/// A point of an annotation that can be dragged to reshape it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Handle {
    Start,
    End,
    /// The middle of an arrow; dragging it bows the arrow.
    Bend,
    /// A corner or edge of a box: -1, 0 or 1 for left, centre, right and top, middle, bottom.
    Box {
        x: i8,
        y: i8,
    },
}

/// A drop is resized from the four points of its edge facing straight out.
const LENS_HANDLES: [(i8, i8); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

const BOX_HANDLES: [(i8, i8); 8] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
];

impl Annotation {
    /// Every handle of the annotation and where it sits.
    #[must_use]
    pub fn handles(&self) -> Vec<(Handle, Point)> {
        match &self.shape {
            Shape::Arrow { from, to, bend } => vec![
                (Handle::Start, *from),
                (Handle::Bend, arrow_middle(*from, *to, *bend)),
                (Handle::End, *to),
            ],
            Shape::Line { from, to } => vec![(Handle::Start, *from), (Handle::End, *to)],
            Shape::Rect { rect }
            | Shape::Ellipse { rect }
            | Shape::Marker { rect }
            | Shape::Pixelate { rect }
            | Shape::Redact { rect }
            | Shape::Spotlight { rect } => BOX_HANDLES
                .iter()
                .map(|&(x, y)| (Handle::Box { x, y }, box_point(*rect, x, y)))
                .collect(),
            Shape::Lens { center, radius, .. } => LENS_HANDLES
                .iter()
                .map(|&(x, y)| {
                    let at = *center + Vec2::new(f64::from(x), f64::from(y)) * *radius;
                    (Handle::Box { x, y }, at)
                })
                .collect(),
            Shape::Freehand { .. } | Shape::Text { .. } | Shape::Counter { .. } => Vec::new(),
        }
    }

    /// The handle nearest `point`, if one is within `reach`.
    #[must_use]
    pub fn handle_at(&self, point: Point, reach: f64) -> Option<Handle> {
        self.handles()
            .into_iter()
            .map(|(handle, at)| (handle, at.distance(point)))
            .filter(|(_, distance)| *distance <= reach)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(handle, _)| handle)
    }
}

fn box_point(rect: Rect, x: i8, y: i8) -> Point {
    let pick = |low: f64, high: f64, side: i8| match side {
        -1 => low,
        1 => high,
        _ => f64::midpoint(low, high),
    };
    Point::new(pick(rect.x0, rect.x1, x), pick(rect.y0, rect.y1, y))
}

/// `original` with `handle` dragged to `point`. `constrain` keeps lines at 45° steps and boxes
/// square; a bend dropped within `snap` of the straight line straightens the arrow.
#[must_use]
pub fn reshape(
    original: &Shape,
    handle: Handle,
    point: Point,
    constrain: bool,
    snap: f64,
) -> Shape {
    let mut shape = original.clone();
    match (&mut shape, handle) {
        (Shape::Arrow { from, to, .. } | Shape::Line { from, to }, Handle::Start) => {
            *from = if constrain {
                snap_angle(*to, point)
            } else {
                point
            };
        }
        (Shape::Arrow { from, to, .. } | Shape::Line { from, to }, Handle::End) => {
            *to = if constrain {
                snap_angle(*from, point)
            } else {
                point
            };
        }
        (Shape::Arrow { from, to, bend }, Handle::Bend) => {
            let chord = from.midpoint(*to);
            *bend = (point.distance(chord) > snap).then(|| point + (point - chord));
        }
        (
            Shape::Rect { rect }
            | Shape::Ellipse { rect }
            | Shape::Marker { rect }
            | Shape::Pixelate { rect }
            | Shape::Redact { rect }
            | Shape::Spotlight { rect },
            Handle::Box { x, y },
        ) => *rect = drag_box(*rect, x, y, point, constrain),
        (Shape::Lens { center, radius, .. }, Handle::Box { .. }) => {
            let range = crate::document::LENS_RADIUS_RANGE;
            *radius = center.distance(point).clamp(*range.start(), *range.end());
        }
        _ => {}
    }
    shape
}

fn drag_box(rect: Rect, x: i8, y: i8, point: Point, constrain: bool) -> Rect {
    if constrain && x != 0 && y != 0 {
        let anchor = box_point(rect, -x, -y);
        return Rect::from_points(anchor, square(anchor, point));
    }
    let (mut x0, mut y0, mut x1, mut y1) = (rect.x0, rect.y0, rect.x1, rect.y1);
    match x {
        -1 => x0 = point.x,
        1 => x1 = point.x,
        _ => {}
    }
    match y {
        -1 => y0 = point.y,
        1 => y1 = point.y,
        _ => {}
    }
    Rect::from_points((x0, y0), (x1, y1))
}

/// The corner of a square from `start` towards `end`, as large as the longer side of the drag.
#[must_use]
pub fn square(start: Point, end: Point) -> Point {
    let delta = end - start;
    let side = delta.x.abs().max(delta.y.abs());
    start + Vec2::new(side.copysign(delta.x), side.copysign(delta.y))
}

/// `end` turned around `start` to the nearest multiple of 45°.
#[must_use]
pub fn snap_angle(start: Point, end: Point) -> Point {
    let delta = end - start;
    let angle = (delta.atan2() / FRAC_PI_4).round() * FRAC_PI_4;
    start + Vec2::from_angle(angle) * delta.hypot()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AnnotationId, PALETTE, Style};

    fn annotation(shape: Shape) -> Annotation {
        Annotation {
            id: AnnotationId(1),
            shape,
            style: Style {
                color: PALETTE[0],
                width: 4.0,
            },
        }
    }

    fn arrow() -> Shape {
        Shape::Arrow {
            from: Point::new(0.0, 0.0),
            to: Point::new(100.0, 0.0),
            bend: None,
        }
    }

    #[test]
    fn shapes_offer_the_handles_that_reshape_them() {
        assert_eq!(
            annotation(arrow()).handles()[1],
            (Handle::Bend, Point::new(50.0, 0.0))
        );
        let boxed = annotation(Shape::Ellipse {
            rect: Rect::new(0.0, 0.0, 40.0, 20.0),
        });
        let handles = boxed.handles();
        assert_eq!(handles.len(), 8);
        assert!(handles.contains(&(Handle::Box { x: 0, y: 1 }, Point::new(20.0, 20.0))));
        let text = annotation(Shape::Text {
            origin: Point::ZERO,
            text: "a".into(),
        });
        assert_eq!(text.handles(), []);
        assert_eq!(
            boxed.handle_at(Point::new(39.0, 1.0), 3.0),
            Some(Handle::Box { x: 1, y: -1 })
        );
        assert_eq!(boxed.handle_at(Point::new(30.0, 10.0), 3.0), None);
    }

    #[test]
    fn dragging_ends_moves_them_and_shift_keeps_45_degrees() {
        let moved = reshape(&arrow(), Handle::End, Point::new(60.0, 50.0), false, 2.0);
        assert!(matches!(moved, Shape::Arrow { to, .. } if to == Point::new(60.0, 50.0)));
        let snapped = reshape(&arrow(), Handle::Start, Point::new(-50.0, 3.0), true, 2.0);
        let Shape::Arrow { from, .. } = snapped else {
            panic!("an arrow")
        };
        assert!(from.y.abs() < 1e-9 && from.x < 0.0, "{from:?}");
        let line = Shape::Line {
            from: Point::ZERO,
            to: Point::new(10.0, 0.0),
        };
        assert!(matches!(
            reshape(&line, Handle::End, Point::new(5.0, 5.0), false, 1.0),
            Shape::Line { to, .. } if to == Point::new(5.0, 5.0)
        ));
    }

    #[test]
    fn the_bend_handle_bows_the_arrow_through_the_pointer_and_snaps_straight() {
        let bent = reshape(&arrow(), Handle::Bend, Point::new(50.0, 30.0), false, 3.0);
        let Shape::Arrow { from, to, bend } = bent else {
            panic!("an arrow")
        };
        assert_eq!(bend, Some(Point::new(50.0, 60.0)));
        assert_eq!(arrow_middle(from, to, bend), Point::new(50.0, 30.0));
        let straight = reshape(&bent, Handle::Bend, Point::new(51.0, 2.0), false, 3.0);
        assert!(matches!(straight, Shape::Arrow { bend: None, .. }));
    }

    #[test]
    fn a_drop_resizes_from_four_edge_points_within_limits() {
        let lens = Shape::Lens {
            center: Point::new(100.0, 100.0),
            radius: 30.0,
            zoom: 2.0,
        };
        let handles = annotation(lens.clone()).handles();
        assert_eq!(
            handles,
            [
                (Handle::Box { x: 1, y: 0 }, Point::new(130.0, 100.0)),
                (Handle::Box { x: 0, y: 1 }, Point::new(100.0, 130.0)),
                (Handle::Box { x: -1, y: 0 }, Point::new(70.0, 100.0)),
                (Handle::Box { x: 0, y: -1 }, Point::new(100.0, 70.0)),
            ]
        );
        let radius = |shape: Shape| match shape {
            Shape::Lens { radius, .. } => radius,
            other => panic!("a drop, not {other:?}"),
        };
        let handle = Handle::Box { x: 1, y: 0 };
        assert_eq!(
            radius(reshape(&lens, handle, Point::new(100.0, 150.0), false, 1.0)),
            50.0
        );
        assert_eq!(
            radius(reshape(&lens, handle, Point::new(101.0, 100.0), false, 1.0)),
            8.0
        );
        assert_eq!(
            radius(reshape(&lens, Handle::Start, Point::ZERO, false, 1.0)),
            30.0,
            "no such handle"
        );
    }

    #[test]
    fn box_handles_move_their_edges_and_flip_cleanly() {
        let rect = Shape::Rect {
            rect: Rect::new(10.0, 10.0, 50.0, 30.0),
        };
        let wider = reshape(
            &rect,
            Handle::Box { x: 1, y: 0 },
            Point::new(80.0, 99.0),
            false,
            1.0,
        );
        assert_eq!(
            wider,
            Shape::Rect {
                rect: Rect::new(10.0, 10.0, 80.0, 30.0)
            }
        );
        let flipped = reshape(
            &rect,
            Handle::Box { x: -1, y: -1 },
            Point::new(70.0, 40.0),
            false,
            1.0,
        );
        assert_eq!(
            flipped,
            Shape::Rect {
                rect: Rect::new(50.0, 30.0, 70.0, 40.0)
            }
        );
        let squared = reshape(
            &rect,
            Handle::Box { x: 1, y: 1 },
            Point::new(40.0, 60.0),
            true,
            1.0,
        );
        assert_eq!(
            squared,
            Shape::Rect {
                rect: Rect::new(10.0, 10.0, 60.0, 60.0)
            }
        );
        assert_eq!(
            reshape(&rect, Handle::Bend, Point::ZERO, false, 1.0),
            rect,
            "no such handle"
        );
    }
}
