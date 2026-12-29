use vello::kurbo::{Affine, Point, Rect, Vec2};

/// Closest and farthest zoom, in screen pixels per image pixel.
pub const ZOOM_RANGE: (f64, f64) = (0.1, 8.0);

/// A capture this many times higher than the window, at full width, is a page to read from the top.
const TALL: f64 = 2.0;

/// How the document maps onto the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct View {
    pub transform: Affine,
    /// Screen pixels per image pixel.
    pub zoom: f64,
}

impl View {
    /// Centred in the canvas, shrunk to fit, never enlarged.
    #[must_use]
    pub fn fit(shown: Rect, canvas: Rect) -> Self {
        let zoom = (canvas.width() / shown.width())
            .min(canvas.height() / shown.height())
            .clamp(f64::EPSILON, 1.0);
        Self::centred_on(shown.center(), zoom, canvas)
    }

    /// `zoom` with the image point `center` in the middle of the canvas.
    #[must_use]
    pub fn centred_on(center: Point, zoom: f64, canvas: Rect) -> Self {
        let offset = canvas.center().to_vec2() - center.to_vec2() * zoom;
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

/// Where the user is looking: fitted to the window, or a chosen zoom around an image point.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Camera {
    manual: Option<(f64, Point)>,
}

impl Camera {
    /// Fitted to the window, except for a tall page: that starts at its top, as wide as the
    /// window allows.
    #[must_use]
    pub fn opening(shown: Rect, canvas: Rect) -> Self {
        let zoom = (canvas.width() / shown.width()).clamp(ZOOM_RANGE.0, 1.0);
        if shown.height() * zoom < canvas.height() * TALL {
            return Self::default();
        }
        let half = canvas.height() / (2.0 * zoom);
        Self {
            manual: Some((zoom, Point::new(shown.center().x, shown.y0 + half))),
        }
    }

    #[must_use]
    pub fn view(&self, shown: Rect, canvas: Rect) -> View {
        match self.manual {
            None => View::fit(shown, canvas),
            Some((zoom, center)) => View::centred_on(clamp_center(center, shown), zoom, canvas),
        }
    }

    #[must_use]
    pub fn is_fitted(&self) -> bool {
        self.manual.is_none()
    }

    pub fn fit(&mut self) {
        self.manual = None;
    }

    /// Shows the image at one screen pixel per image pixel, keeping the middle in place.
    pub fn actual_size(&mut self, shown: Rect, canvas: Rect) {
        let center = self.view(shown, canvas).to_image(canvas.center());
        self.manual = Some((1.0, clamp_center(center, shown)));
    }

    /// Zooms by `factor`, keeping the image point under `anchor` (a screen point) in place.
    pub fn zoom_at(&mut self, factor: f64, anchor: Point, shown: Rect, canvas: Rect) {
        let view = self.view(shown, canvas);
        let zoom = (view.zoom * factor).clamp(ZOOM_RANGE.0, ZOOM_RANGE.1);
        let pinned = view.to_image(anchor);
        let center = pinned - (anchor - canvas.center()) / zoom;
        self.manual = Some((zoom, clamp_center(center, shown)));
    }

    /// Moves the image by `delta` screen pixels.
    pub fn pan(&mut self, delta: Vec2, shown: Rect, canvas: Rect) {
        let view = self.view(shown, canvas);
        let center = view.to_image(canvas.center()) - delta / view.zoom;
        self.manual = Some((view.zoom, clamp_center(center, shown)));
    }
}

fn clamp_center(center: Point, shown: Rect) -> Point {
    Point::new(
        center.x.clamp(shown.x0, shown.x1),
        center.y.clamp(shown.y0, shown.y1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOWN: Rect = Rect::new(0.0, 0.0, 2000.0, 1000.0);
    const CANVAS: Rect = Rect::new(0.0, 0.0, 1000.0, 800.0);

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

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let mut camera = Camera::default();
        assert!(camera.is_fitted());
        let anchor = Point::new(700.0, 300.0);
        let before = camera.view(SHOWN, CANVAS).to_image(anchor);
        camera.zoom_at(2.0, anchor, SHOWN, CANVAS);
        let view = camera.view(SHOWN, CANVAS);
        assert_eq!(view.zoom, 1.0);
        assert!((view.to_image(anchor) - before).hypot() <= 1.0);
        assert!(!camera.is_fitted());
        camera.zoom_at(1000.0, anchor, SHOWN, CANVAS);
        assert_eq!(camera.view(SHOWN, CANVAS).zoom, ZOOM_RANGE.1);
        camera.fit();
        assert_eq!(camera.view(SHOWN, CANVAS).zoom, 0.5);
    }

    #[test]
    fn a_tall_page_opens_at_its_top_and_the_rest_fitted() {
        assert!(Camera::opening(SHOWN, CANVAS).is_fitted());
        let page = Rect::new(0.0, 0.0, 2000.0, 12_000.0);
        let view = Camera::opening(page, CANVAS).view(page, CANVAS);
        assert_eq!(view.zoom, 0.5);
        assert_eq!(view.to_image(Point::ZERO), Point::ZERO);
        let narrow = Rect::new(0.0, 0.0, 400.0, 12_000.0);
        assert_eq!(
            Camera::opening(narrow, CANVAS).view(narrow, CANVAS).zoom,
            1.0
        );
    }

    #[test]
    fn panning_moves_the_image_but_never_past_its_edge() {
        let mut camera = Camera::default();
        camera.actual_size(SHOWN, CANVAS);
        let start = camera.view(SHOWN, CANVAS).to_image(CANVAS.center());
        assert_eq!(start, Point::new(1000.0, 500.0));
        camera.pan(Vec2::new(100.0, 0.0), SHOWN, CANVAS);
        assert_eq!(
            camera.view(SHOWN, CANVAS).to_image(CANVAS.center()),
            Point::new(900.0, 500.0)
        );
        camera.pan(Vec2::new(100_000.0, -100_000.0), SHOWN, CANVAS);
        assert_eq!(
            camera.view(SHOWN, CANVAS).to_image(CANVAS.center()),
            Point::new(0.0, 1000.0)
        );
    }
}
