use glint_platform::{Point, Rect};
use vello::kurbo::{self, Circle, Size, Vec2};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VIRTUAL_KEY, VK_C, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RIGHT, VK_UP,
};

/// Zoom of one wheel notch.
const ZOOM_STEP: f64 = 1.1;
const MAX_ZOOM: f64 = 8.0;
/// Longest side a pin may have on screen, in physical pixels.
const MAX_SIDE: f64 = 4096.0;
/// Longest side of the smallest pin, in logical pixels.
const MIN_SIDE: f64 = 48.0;
const OPACITY_STEP: f64 = 0.1;
const MIN_OPACITY: f64 = 0.2;
/// A capture larger than this share of the work area is pinned smaller than it was taken.
const ROOMY: f64 = 0.8;
/// Share of the work area such a capture gets.
const REDUCED: f64 = 0.6;
const CLOSE_RADIUS: f64 = 11.0;
const CLOSE_INSET: f64 = 7.0;
/// The button sits on the corner of pins smaller than this, to leave something to grab.
const ROOM_FOR_BUTTON: f64 = 64.0;

/// What the user asked of a pin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinAction {
    Close,
    Copy,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Held {
    /// The picture, held this far from its corner.
    Picture(Vec2),
    CloseButton,
}

/// Where a pin is and how it reacts, without its window. Points are on the desktop.
#[derive(Debug, Clone)]
pub struct PinState {
    size: Size,
    scale: f64,
    origin: kurbo::Point,
    zoom: f64,
    opacity: f64,
    hovered: bool,
    over_close: bool,
    held: Option<Held>,
}

impl PinState {
    #[must_use]
    pub fn new(size: (u32, u32), place: Option<Rect>, work_area: Rect, scale: f64) -> Self {
        let size = Size::new(f64::from(size.0.max(1)), f64::from(size.1.max(1)));
        let work = to_kurbo(work_area);
        let fits = size.width <= work.width() * ROOMY && size.height <= work.height() * ROOMY;
        let zoom = if fits {
            1.0
        } else {
            (work.width() * REDUCED / size.width).min(work.height() * REDUCED / size.height)
        };
        let origin = match place {
            Some(place) if fits => to_kurbo(place).origin(),
            _ => work.center() - size.to_vec2() * zoom / 2.0,
        };
        Self {
            size,
            scale,
            origin: origin.round(),
            zoom,
            opacity: 1.0,
            hovered: false,
            over_close: false,
            held: None,
        }
    }

    #[must_use]
    pub fn scale(&self) -> f64 {
        self.scale
    }

    #[must_use]
    pub fn zoom(&self) -> f64 {
        self.zoom
    }

    #[must_use]
    pub fn opacity(&self) -> f64 {
        self.opacity
    }

    #[must_use]
    pub fn is_hovered(&self) -> bool {
        self.hovered
    }

    #[must_use]
    pub fn is_over_close(&self) -> bool {
        self.over_close
    }

    /// The picture on the desktop, in whole pixels.
    #[must_use]
    pub fn area(&self) -> kurbo::Rect {
        let size = Size::new(
            (self.size.width * self.zoom).round().max(1.0),
            (self.size.height * self.zoom).round().max(1.0),
        );
        kurbo::Rect::from_origin_size(self.origin.round(), size)
    }

    #[must_use]
    pub fn close_button(&self) -> Circle {
        let area = self.area();
        let radius = CLOSE_RADIUS * self.scale;
        let inset = if area.width().min(area.height()) < ROOM_FOR_BUTTON * self.scale {
            0.0
        } else {
            radius + CLOSE_INSET * self.scale
        };
        Circle::new((area.x1 - inset, area.y0 + inset), radius)
    }

    pub fn pointer_moved(&mut self, pointer: Point) {
        let pointer = kurbo::Point::new(f64::from(pointer.x), f64::from(pointer.y));
        if let Some(Held::Picture(grip)) = self.held {
            self.origin = pointer - grip;
            return;
        }
        let button = self.close_button();
        self.over_close = self.hovered && pointer.distance(button.center) <= button.radius;
        self.hovered = self.over_close || self.area().contains(pointer);
    }

    pub fn pointer_left(&mut self) {
        if self.held.is_none() {
            self.hovered = false;
            self.over_close = false;
        }
    }

    pub fn pointer_pressed(&mut self, pointer: Point) {
        self.pointer_moved(pointer);
        let pointer = kurbo::Point::new(f64::from(pointer.x), f64::from(pointer.y));
        self.held = if self.over_close {
            Some(Held::CloseButton)
        } else if self.hovered {
            Some(Held::Picture(pointer - self.origin))
        } else {
            None
        };
    }

    pub fn pointer_released(&mut self, pointer: Point) -> Option<PinAction> {
        self.pointer_moved(pointer);
        let held = self.held.take();
        self.pointer_moved(pointer);
        (held == Some(Held::CloseButton) && self.over_close).then_some(PinAction::Close)
    }

    /// Back to the size it was taken at.
    pub fn double_clicked(&mut self, pointer: Point) {
        self.pointer_moved(pointer);
        if !self.over_close {
            self.zoom_to(1.0, pointer);
        }
    }

    /// Zooms by wheel `notches` around `pointer`, stopping at the original size on the way.
    pub fn zoom_at(&mut self, notches: f64, pointer: Point) {
        let wanted = self.zoom * ZOOM_STEP.powf(notches);
        let passes_original =
            (self.zoom < 1.0 && wanted > 1.0) || (self.zoom > 1.0 && wanted < 1.0);
        self.zoom_to(if passes_original { 1.0 } else { wanted }, pointer);
    }

    fn zoom_to(&mut self, zoom: f64, pointer: Point) {
        let longest = self.size.width.max(self.size.height);
        let least = (MIN_SIDE * self.scale / longest).min(1.0);
        let most = (MAX_SIDE / longest).min(MAX_ZOOM).max(least);
        let zoom = zoom.clamp(least, most);
        let pointer = kurbo::Point::new(f64::from(pointer.x), f64::from(pointer.y));
        self.origin = pointer - (pointer - self.origin) * (zoom / self.zoom);
        self.zoom = zoom;
        if self.held.is_some() {
            self.held = Some(Held::Picture(pointer - self.origin));
        }
    }

    /// Makes the pin more see-through with negative wheel `notches`.
    pub fn fade(&mut self, notches: f64) {
        self.opacity = (self.opacity + notches * OPACITY_STEP).clamp(MIN_OPACITY, 1.0);
    }

    pub fn key(&mut self, key: VIRTUAL_KEY, ctrl: bool) -> Option<PinAction> {
        let step = match key {
            VK_ESCAPE => return Some(PinAction::Close),
            VK_C if ctrl => return Some(PinAction::Copy),
            VK_LEFT => Vec2::new(-1.0, 0.0),
            VK_RIGHT => Vec2::new(1.0, 0.0),
            VK_UP => Vec2::new(0.0, -1.0),
            VK_DOWN => Vec2::new(0.0, 1.0),
            _ => return None,
        };
        self.origin = self.origin.round() + step;
        None
    }
}

fn to_kurbo(rect: Rect) -> kurbo::Rect {
    kurbo::Rect::new(
        f64::from(rect.left),
        f64::from(rect.top),
        f64::from(rect.right),
        f64::from(rect.bottom),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Rect = Rect {
        left: 0,
        top: 0,
        right: 2000,
        bottom: 1000,
    };

    fn pin() -> PinState {
        PinState::new((400, 200), Some(Rect::new(100, 100, 500, 300)), WORK, 1.0)
    }

    fn at(x: i32, y: i32) -> Point {
        Point::new(x, y)
    }

    #[test]
    fn stays_where_it_was_taken_unless_it_would_hide_the_screen() {
        assert_eq!(pin().area(), kurbo::Rect::new(100.0, 100.0, 500.0, 300.0));
        let whole = PinState::new((2000, 1000), Some(WORK), WORK, 1.0);
        assert_eq!(whole.area(), kurbo::Rect::new(400.0, 200.0, 1600.0, 800.0));
        let page = PinState::new((1000, 12_000), Some(WORK), WORK, 1.0);
        assert_eq!(page.area(), kurbo::Rect::new(975.0, 200.0, 1025.0, 800.0));
        let from_a_file = PinState::new((400, 200), None, WORK, 1.0);
        assert_eq!(from_a_file.area().center(), (1000.0, 500.0).into());
    }

    #[test]
    fn follows_the_pointer_that_holds_it() {
        let mut pin = pin();
        pin.pointer_pressed(at(150, 180));
        pin.pointer_moved(at(700, 90));
        assert_eq!(pin.area().origin(), (650.0, 10.0).into());
        pin.pointer_left();
        assert!(pin.is_hovered(), "still held");
        assert_eq!(pin.pointer_released(at(701, 90)), None);
        pin.pointer_moved(at(900, 90));
        assert_eq!(pin.area().origin(), (651.0, 10.0).into(), "let go");
    }

    #[test]
    fn a_press_on_the_shadow_holds_nothing() {
        let mut pin = pin();
        pin.pointer_pressed(at(95, 200));
        pin.pointer_moved(at(300, 200));
        assert_eq!(pin.area(), self::pin().area());
    }

    #[test]
    fn the_wheel_zooms_around_the_pointer_and_stops_at_the_original_size() {
        let mut pin = pin();
        pin.zoom_at(2.5, at(300, 200));
        assert!(pin.zoom() > 1.2);
        assert_eq!(pin.area().center(), (300.0, 200.0).into());
        pin.zoom_at(-4.0, at(300, 200));
        assert_eq!(pin.area(), self::pin().area());
        pin.zoom_at(-100.0, at(300, 200));
        assert_eq!(pin.area().width(), 48.0);
        pin.zoom_at(1000.0, at(300, 200));
        assert_eq!(pin.zoom(), 1.0);
        pin.zoom_at(1000.0, at(300, 200));
        assert_eq!(pin.zoom(), 8.0);
        pin.double_clicked(at(300, 200));
        assert_eq!(pin.area(), self::pin().area());
    }

    #[test]
    fn a_long_page_never_grows_past_what_can_be_drawn() {
        let mut page = PinState::new((1000, 12_000), None, WORK, 1.0);
        page.zoom_at(100.0, at(1000, 500));
        page.double_clicked(at(1000, 500));
        assert_eq!(page.area().height(), 4096.0);
    }

    #[test]
    fn zooming_while_held_keeps_the_grip() {
        let mut pin = pin();
        pin.pointer_pressed(at(300, 200));
        pin.zoom_at(3.0, at(300, 200));
        let zoomed = pin.area();
        pin.pointer_moved(at(300, 200));
        assert_eq!(pin.area(), zoomed);
    }

    #[test]
    fn the_button_closes_it_only_when_pressed_and_released_there() {
        let mut pin = pin();
        let button = pin.close_button().center;
        let button = at(button.x as i32, button.y as i32);
        pin.pointer_moved(at(300, 200));
        pin.pointer_pressed(button);
        assert_eq!(pin.pointer_released(at(300, 200)), None);
        assert_eq!(pin.area(), self::pin().area(), "it did not move either");
        pin.pointer_pressed(button);
        assert_eq!(pin.pointer_released(button), Some(PinAction::Close));
    }

    #[test]
    fn the_button_of_a_tiny_pin_sits_on_its_corner() {
        let tiny = PinState::new((30, 20), Some(Rect::new(50, 50, 80, 70)), WORK, 1.0);
        assert_eq!(tiny.close_button().center, (80.0, 50.0).into());
    }

    #[test]
    fn keys_close_copy_and_nudge_and_ctrl_wheel_fades() {
        let mut pin = pin();
        assert_eq!(pin.key(VK_ESCAPE, false), Some(PinAction::Close));
        assert_eq!(pin.key(VK_C, true), Some(PinAction::Copy));
        assert_eq!(pin.key(VK_C, false), None);
        pin.key(VK_RIGHT, false);
        pin.key(VK_UP, false);
        assert_eq!(pin.area().origin(), (101.0, 99.0).into());
        pin.fade(-3.0);
        assert!((pin.opacity() - 0.7).abs() < 1e-9);
        pin.fade(-30.0);
        assert_eq!(pin.opacity(), 0.2);
        pin.fade(99.0);
        assert_eq!(pin.opacity(), 1.0);
    }
}
