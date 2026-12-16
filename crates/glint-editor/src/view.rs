use vello::kurbo::{Affine, Point, Rect, Vec2};

/// How the document maps onto the window: centred in the canvas, shrunk to fit, never enlarged.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub transform: Affine,
    /// Screen pixels per image pixel.
    pub zoom: f64,
}

impl View {
    #[must_use]
    pub fn fit(shown: Rect, canvas: Rect) -> Self {
        let zoom = (canvas.width() / shown.width())
            .min(canvas.height() / shown.height())
            .clamp(f64::EPSILON, 1.0);
        let offset = canvas.center().to_vec2() - shown.center().to_vec2() * zoom;
        let offset = Vec2::new(offset.x.round(), offset.y.round());
        Self {
            transform: Affine::translate(offset) * Affine::scale(zoom),
            zoom,
        }
    }

    #[must_use]
    pub fn to_image(&self, point: Point) -> Point {
        self.transform.inverse() * point
    }

    #[must_use]
    pub fn to_screen(&self, rect: Rect) -> Rect {
        self.transform.transform_rect_bbox(rect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_images_stay_at_actual_size_and_centred() {
        let view = View::fit(
            Rect::new(0.0, 0.0, 400.0, 300.0),
            Rect::new(0.0, 0.0, 1000.0, 800.0),
        );
        assert_eq!(view.zoom, 1.0);
        assert_eq!(
            view.to_screen(Rect::new(0.0, 0.0, 400.0, 300.0)),
            Rect::new(300.0, 250.0, 700.0, 550.0)
        );
    }

    #[test]
    fn large_images_shrink_to_fit_and_points_map_back() {
        let shown = Rect::new(100.0, 100.0, 2100.0, 1100.0);
        let canvas = Rect::new(20.0, 60.0, 1020.0, 760.0);
        let view = View::fit(shown, canvas);
        assert_eq!(view.zoom, 0.5);
        let screen = view.to_screen(shown);
        assert!((screen.width() - 1000.0).abs() < 1e-9);
        assert!(screen.y0 >= canvas.y0 && screen.y1 <= canvas.y1);
        let back = view.to_image(screen.center());
        assert!((back - shown.center()).hypot() <= 2.0);
    }
}
