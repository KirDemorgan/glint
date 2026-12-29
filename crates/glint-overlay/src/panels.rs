use std::time::Duration;

use glint_motion::{CubicBezier, Tween};
use glint_platform::{Point, Rect};
use glint_render::{CaptureMode, GlassPane, PanelControl, PanelLayout, PanelsView};
use vello::kurbo;

const FADE: Duration = Duration::from_millis(150);

/// What a click on the panels asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelAction {
    Cancel,
    /// Capture the whole monitor with these global bounds.
    FullScreen(Rect),
}

/// The panels follow the pointer to whichever monitor it is on, react to hover and clicks,
/// and step out of the way while a region is dragged.
#[derive(Debug, Clone)]
pub(crate) struct PanelState {
    /// Each monitor's global bounds with its panel layout in monitor-local pixels.
    screens: Vec<(Rect, PanelLayout)>,
    active: usize,
    hovered: Option<PanelControl>,
    pressed: Option<PanelControl>,
    mode: CaptureMode,
    opacity: Tween,
}

impl PanelState {
    pub(crate) fn new(screens: Vec<(Rect, PanelLayout)>, pointer: Option<Point>) -> Self {
        let mut state = Self {
            screens,
            active: 0,
            hovered: None,
            pressed: None,
            mode: CaptureMode::Screenshot,
            opacity: Tween::resting(1.0),
        };
        if let Some(pointer) = pointer {
            state.pointer_moved(pointer);
        }
        state
    }

    pub(crate) fn pointer_moved(&mut self, point: Point) {
        if let Some(index) = self
            .screens
            .iter()
            .position(|(bounds, _)| bounds.contains(point))
        {
            self.active = index;
        }
        self.hovered = self.hit(point);
    }

    /// Whether the panels take the pointer at `point`, hiding the window underneath.
    pub(crate) fn covers(&self, point: Point) -> bool {
        self.is_shown()
            && self
                .active_layout()
                .is_some_and(|(layout, local)| layout.covers(local(point), self.mode))
    }

    /// Starts a click on the panels. Returns `false` when the press belongs to the capture.
    pub(crate) fn press(&mut self, point: Point) -> bool {
        if !self.covers(point) {
            return false;
        }
        self.pressed = self.hit(point);
        true
    }

    /// Whether a press on the panels is waiting for its release.
    pub(crate) fn is_holding(&self) -> bool {
        self.pressed.is_some()
    }

    /// Finishes a click: it acts only when released over the control it started on.
    pub(crate) fn release(&mut self, point: Point) -> Option<PanelAction> {
        let pressed = self.pressed.take()?;
        if self.hit(point) != Some(pressed) {
            return None;
        }
        match pressed {
            PanelControl::Escape => Some(PanelAction::Cancel),
            PanelControl::FullScreen => Some(PanelAction::FullScreen(self.active_bounds())),
            PanelControl::Mode(mode) => {
                self.choose(mode);
                None
            }
        }
    }

    /// What the capture will be used for.
    pub(crate) fn mode(&self) -> CaptureMode {
        self.mode
    }

    /// Switches to `mode`, unless it is not built yet.
    pub(crate) fn choose(&mut self, mode: CaptureMode) {
        if mode.is_available() {
            self.mode = mode;
        }
    }

    /// Bounds of the monitor the panels are on.
    pub(crate) fn active_bounds(&self) -> Rect {
        self.screens
            .get(self.active)
            .map(|(bounds, _)| *bounds)
            .unwrap_or_default()
    }

    pub(crate) fn set_dragging(&mut self, dragging: bool) {
        let target = if dragging { 0.0 } else { 1.0 };
        self.opacity.animate_to(target, FADE, CubicBezier::EASE_OUT);
        if dragging {
            self.hovered = None;
            self.pressed = None;
        }
    }

    pub(crate) fn advance(&mut self, elapsed: Duration) {
        self.opacity.advance(elapsed);
    }

    pub(crate) fn is_animating(&self) -> bool {
        !self.opacity.is_finished()
    }

    /// What the monitor at `index` shows, if the panels are on it.
    pub(crate) fn view(&self, index: usize) -> Option<PanelsView> {
        let opacity = self.visible_opacity(index)?;
        Some(PanelsView {
            layout: self.screens[index].1.clone(),
            selected: self.mode,
            hovered: self.hovered,
            opacity,
        })
    }

    pub(crate) fn glass(&self, index: usize) -> Vec<GlassPane> {
        self.visible_opacity(index)
            .map(|opacity| self.screens[index].1.glass(opacity, self.mode))
            .unwrap_or_default()
    }

    #[expect(clippy::cast_possible_truncation, reason = "opacity is within 0..=1")]
    fn visible_opacity(&self, index: usize) -> Option<f32> {
        let opacity = self.opacity.value() as f32;
        (index == self.active && index < self.screens.len() && opacity > 0.0).then_some(opacity)
    }

    fn is_shown(&self) -> bool {
        self.opacity.target() > 0.0
    }

    fn hit(&self, point: Point) -> Option<PanelControl> {
        if !self.is_shown() {
            return None;
        }
        let (layout, local) = self.active_layout()?;
        layout.hit(local(point), self.mode)
    }

    fn active_layout(&self) -> Option<(&PanelLayout, impl Fn(Point) -> kurbo::Point)> {
        let (bounds, layout) = self.screens.get(self.active)?;
        let origin = bounds.origin();
        Some((layout, move |point: Point| {
            kurbo::Point::new(
                f64::from(point.x - origin.x) + 0.5,
                f64::from(point.y - origin.y) + 0.5,
            )
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_render::PanelText;

    const LEFT: Rect = Rect::new(-1920, 0, 0, 1080);
    const PRIMARY: Rect = Rect::new(0, 0, 2560, 1440);

    fn layout() -> PanelLayout {
        let button = |x: f64| kurbo::Rect::new(x, 1000.0, x + 100.0, 1040.0);
        PanelLayout {
            scale: 1.0,
            text: &PanelText::ENGLISH,
            bar: kurbo::Rect::new(100.0, 996.0, 620.0, 1044.0),
            modes: [
                button(104.0),
                button(206.0),
                button(308.0),
                button(410.0),
                button(512.0),
            ],
            escape: kurbo::Rect::new(630.0, 996.0, 678.0, 1044.0),
            hints: [glint_render::HintLayout {
                plate: kurbo::Rect::new(100.0, 1050.0, 578.0, 1070.0),
                chips: [kurbo::Rect::ZERO; 2],
            }; 5],
            full_screen: kurbo::Rect::new(250.0, 16.0, 400.0, 48.0),
        }
    }

    fn state(pointer: Point) -> PanelState {
        PanelState::new(vec![(LEFT, layout()), (PRIMARY, layout())], Some(pointer))
    }

    /// A global point on the primary monitor at local `(x, y)`.
    fn on_primary(x: i32, y: i32) -> Point {
        Point::new(x, y)
    }

    fn on_left(x: i32, y: i32) -> Point {
        Point::new(LEFT.left + x, y)
    }

    #[test]
    fn panels_follow_the_pointer_between_monitors() {
        let mut panels = state(on_primary(5, 5));
        assert!(panels.view(1).is_some());
        assert!(panels.view(0).is_none());
        assert_eq!(panels.glass(0), Vec::new());

        panels.pointer_moved(on_left(5, 5));
        assert!(panels.view(0).is_some());
        assert_eq!(panels.glass(0).len(), 4);
        assert_eq!(panels.active_bounds(), LEFT);
    }

    #[test]
    fn hover_tracks_the_control_under_the_pointer() {
        let mut panels = state(on_primary(5, 5));
        panels.pointer_moved(on_primary(650, 1020));
        assert_eq!(panels.view(1).unwrap().hovered, Some(PanelControl::Escape));
        assert!(panels.covers(on_primary(650, 1020)));
        assert!(
            !panels.covers(on_primary(300, 1060)),
            "the hint lets the pointer through"
        );
        panels.pointer_moved(on_primary(800, 500));
        assert_eq!(panels.view(1).unwrap().hovered, None);
    }

    #[test]
    fn clicking_escape_or_full_screen_acts_on_release_over_the_same_control() {
        let mut panels = state(on_left(5, 5));
        assert!(panels.press(on_left(650, 1020)));
        assert!(panels.is_holding());
        assert_eq!(
            panels.release(on_left(650, 1020)),
            Some(PanelAction::Cancel)
        );
        assert!(!panels.is_holding());

        assert!(panels.press(on_left(300, 30)));
        assert_eq!(
            panels.release(on_left(310, 32)),
            Some(PanelAction::FullScreen(LEFT))
        );

        assert!(panels.press(on_left(650, 1020)));
        assert_eq!(
            panels.release(on_left(800, 500)),
            None,
            "dragged off the control"
        );
    }

    #[test]
    fn presses_on_the_plate_are_swallowed() {
        let mut panels = state(on_primary(5, 5));
        assert!(panels.press(on_primary(203, 1020)), "gap between buttons");
        assert_eq!(panels.release(on_primary(203, 1020)), None);
        assert!(!panels.press(on_primary(800, 500)));
        assert_eq!(panels.release(on_primary(800, 500)), None);
    }

    #[test]
    fn clicking_a_mode_that_is_built_chooses_it() {
        let mut panels = state(on_primary(5, 5));
        assert_eq!(panels.mode(), CaptureMode::Screenshot);
        for (x, mode) in [
            (358, CaptureMode::Text),
            (256, CaptureMode::Text),
            (460, CaptureMode::ColorPicker),
            (150, CaptureMode::Screenshot),
        ] {
            assert!(panels.press(on_primary(x, 1020)));
            assert_eq!(panels.release(on_primary(x, 1020)), None);
            assert_eq!(panels.mode(), mode, "after a click at {x}");
        }
        panels.choose(CaptureMode::Text);
        assert_eq!(panels.view(1).unwrap().selected, CaptureMode::Text);
    }

    #[test]
    fn dragging_fades_the_panels_out_and_lets_everything_through() {
        let mut panels = state(on_primary(650, 1020));
        panels.set_dragging(true);
        assert!(panels.is_animating());
        assert!(!panels.covers(on_primary(650, 1020)));
        assert!(!panels.press(on_primary(650, 1020)));
        panels.advance(Duration::from_millis(60));
        let fading = panels.view(1).unwrap().opacity;
        assert!(fading > 0.0 && fading < 1.0);
        assert_eq!(panels.view(1).unwrap().hovered, None);
        panels.advance(Duration::from_millis(200));
        assert!(!panels.is_animating());
        assert!(panels.view(1).is_none());

        panels.set_dragging(false);
        panels.advance(Duration::from_millis(200));
        assert!((panels.view(1).unwrap().opacity - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn without_screens_nothing_is_shown() {
        let mut panels = PanelState::new(Vec::new(), None);
        panels.pointer_moved(Point::new(0, 0));
        assert!(panels.view(0).is_none());
        assert!(!panels.covers(Point::new(0, 0)));
        assert_eq!(panels.active_bounds(), Rect::default());
    }
}
