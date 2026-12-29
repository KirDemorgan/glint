//! The panel beside the page: how the image grows, and the buttons to finish or cancel.

use glint_capture::Frame;
use glint_render::{FontWeight, TextStyle, Thumbnail, Typesetter, theme};
use vello::Scene;
use vello::kurbo::{Affine, Point, Rect, RoundedRect, Stroke};
use vello::peniko::{Blob, Color, Fill, ImageAlphaType, ImageBrush, ImageData, ImageFormat};

use crate::Status;

const WIDTH: f64 = 204.0;
const PADDING: f64 = 12.0;
const PICTURE_HEIGHT: f64 = 168.0;
const PICTURE_RADIUS: f64 = 8.0;
const RADIUS: f64 = 16.0;
const BUTTON_HEIGHT: f64 = 32.0;
const BUTTON_GAP: f64 = 6.0;
const BUTTON_RADIUS: f64 = 9.0;
const SIZE_LINE: f64 = 22.0;
const STATUS_LINE: f64 = 18.0;
const SHADOW: f64 = 26.0;
/// Space between the panel and the page or the edge of the screen.
const MARGIN: f64 = 16.0;

const PLATE: Color = Color::from_rgba8(31, 31, 33, 242);
const PLATE_EDGE: Color = Color::from_rgba8(255, 255, 255, 30);
const PICTURE: Color = Color::from_rgba8(0, 0, 0, 90);
const LABEL: Color = Color::from_rgba8(255, 255, 255, 230);
const SECONDARY: Color = Color::from_rgba8(255, 255, 255, 150);

const SIZE_STYLE: TextStyle = TextStyle {
    size: 14.0,
    weight: FontWeight::BOLD,
    tabular: true,
};
const STATUS_STYLE: TextStyle = TextStyle {
    size: 12.0,
    weight: FontWeight::MEDIUM,
    tabular: false,
};
const BUTTON_STYLE: TextStyle = TextStyle {
    size: 13.0,
    weight: FontWeight::SEMI_BOLD,
    tabular: false,
};

/// Interface strings in one language.
#[derive(Debug, PartialEq, Eq)]
pub struct ScrollText {
    pub scrolling: &'static str,
    pub paused: &'static str,
    pub manual: &'static str,
    pub too_far: &'static str,
    pub done: &'static str,
    pub cancel: &'static str,
}

impl ScrollText {
    pub const ENGLISH: Self = Self {
        scrolling: "Scrolling by itself…",
        paused: "Move the pointer to the page",
        manual: "Scroll the page yourself",
        too_far: "Too far, go back a little",
        done: "Done",
        cancel: "Cancel",
    };

    pub const RUSSIAN: Self = Self {
        scrolling: "Прокручивается само…",
        paused: "Верните курсор на страницу",
        manual: "Прокрутите страницу сами",
        too_far: "Далеко, вернитесь чуть назад",
        done: "Готово",
        cancel: "Отмена",
    };

    fn status(&self, status: Status) -> &'static str {
        match status {
            Status::Scrolling | Status::Finished => self.scrolling,
            Status::Paused => self.paused,
            Status::Manual => self.manual,
            Status::TooFar => self.too_far,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Button {
    Done,
    Cancel,
}

/// Where the parts of the panel sit in its window, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PanelLayout {
    pub scale: f64,
    pub width: u32,
    pub height: u32,
    pub plate: Rect,
    pub picture: Rect,
    pub done: Rect,
    pub cancel: Rect,
}

impl PanelLayout {
    #[must_use]
    pub fn new(scale: f64) -> Self {
        let s = scale;
        let height =
            3.0 * PADDING + PICTURE_HEIGHT + SIZE_LINE + STATUS_LINE + PADDING + BUTTON_HEIGHT;
        let origin = Point::new(SHADOW * s, SHADOW * s);
        let plate = Rect::from_origin_size(origin, (WIDTH * s, height * s)).round();
        let inner = plate.inset(-PADDING * s);
        let picture = Rect::new(inner.x0, inner.y0, inner.x1, inner.y0 + PICTURE_HEIGHT * s);
        let top = inner.y1 - BUTTON_HEIGHT * s;
        let half = (inner.width() - BUTTON_GAP * s) / 2.0;
        Self {
            scale,
            width: (plate.x1 + SHADOW * s).ceil() as u32,
            height: (plate.y1 + SHADOW * s).ceil() as u32,
            plate,
            picture: picture.round(),
            cancel: Rect::new(inner.x0, top, inner.x0 + half, inner.y1).round(),
            done: Rect::new(inner.x1 - half, top, inner.x1, inner.y1).round(),
        }
    }

    pub(crate) fn hit(&self, x: f64, y: f64) -> Option<Button> {
        let point = Point::new(x, y);
        if self.done.contains(point) {
            return Some(Button::Done);
        }
        self.cancel.contains(point).then_some(Button::Cancel)
    }

    /// Top-left corner of the window that puts the plate beside `area`: to its right, to its
    /// left, or inside it at the bottom right when the page leaves no room.
    pub(crate) fn origin(
        &self,
        area: glint_platform::Rect,
        work_area: glint_platform::Rect,
    ) -> (i32, i32) {
        let margin = MARGIN * self.scale;
        let (left, right) = (f64::from(area.left), f64::from(area.right));
        let edges = (f64::from(work_area.left), f64::from(work_area.right));
        let width = self.plate.width();
        let x = if right + width + 2.0 * margin <= edges.1 {
            right + margin
        } else if left - width - 2.0 * margin >= edges.0 {
            left - margin - width
        } else {
            right.min(edges.1) - margin - width
        };
        let lowest = f64::from(area.bottom.min(work_area.bottom)) - margin - self.plate.height();
        let y = lowest.max(f64::from(work_area.top) + margin);
        (
            (x - self.plate.x0).round() as i32,
            (y - self.plate.y0).round() as i32,
        )
    }

    /// Rows of a `width` pixels wide image that fill the picture.
    pub(crate) fn picture_rows(&self, width: u32) -> u32 {
        (f64::from(width) * self.picture.height() / self.picture.width()).round() as u32
    }
}

/// What the panel shows right now.
#[derive(Debug)]
pub(crate) struct PanelView<'a> {
    pub(crate) text: &'a ScrollText,
    pub(crate) status: Status,
    pub(crate) size: (u32, u32),
    /// The lower end of the image so far.
    pub(crate) tail: &'a Frame,
    pub(crate) hovered: Option<Button>,
}

pub(crate) fn draw(
    scene: &mut Scene,
    text_setter: &mut Typesetter,
    layout: &PanelLayout,
    view: &PanelView,
) {
    let s = layout.scale;
    let plate = RoundedRect::from_rect(layout.plate, RADIUS * s);
    scene.draw_blurred_rounded_rect(
        Affine::translate((0.0, 5.0 * s)),
        layout.plate,
        Color::BLACK.with_alpha(0.32),
        RADIUS * s,
        9.0 * s,
    );
    fill(scene, &plate, PLATE);
    scene.stroke(
        &Stroke::new(s),
        Affine::IDENTITY,
        PLATE_EDGE,
        None,
        &RoundedRect::from_rect(layout.plate.inset(-0.5 * s), (RADIUS - 0.5) * s),
    );
    draw_picture(scene, layout, view.tail);

    let (width, height) = view.size;
    let center = layout.plate.center().x;
    let top = layout.picture.y1 + PADDING * s;
    text_setter
        .line(&format!("{width} × {height}"), SIZE_STYLE, s)
        .draw_centered(scene, Point::new(center, top + SIZE_LINE * s / 2.0), LABEL);
    text_setter
        .line(view.text.status(view.status), STATUS_STYLE, s)
        .draw_centered(
            scene,
            Point::new(center, top + (SIZE_LINE + STATUS_LINE / 2.0) * s),
            SECONDARY,
        );

    let accent = theme();
    for (button, rect, label) in [
        (Button::Cancel, layout.cancel, view.text.cancel),
        (Button::Done, layout.done, view.text.done),
    ] {
        let hovered = view.hovered == Some(button);
        let (background, ink) = match (button, hovered) {
            (Button::Done, false) => (accent.accent, accent.on_accent),
            (Button::Done, true) => (accent.accent_hover, accent.on_accent),
            (Button::Cancel, false) => (Color::WHITE.with_alpha(0.08), LABEL),
            (Button::Cancel, true) => (Color::WHITE.with_alpha(0.15), LABEL),
        };
        fill(
            scene,
            &RoundedRect::from_rect(rect, BUTTON_RADIUS * s),
            background,
        );
        text_setter
            .line(label, BUTTON_STYLE, s)
            .draw_centered(scene, rect.center(), ink);
    }
}

fn draw_picture(scene: &mut Scene, layout: &PanelLayout, tail: &Frame) {
    let frame = RoundedRect::from_rect(layout.picture, PICTURE_RADIUS * layout.scale);
    scene.push_clip_layer(Fill::NonZero, Affine::IDENTITY, &frame);
    fill(scene, &layout.picture, PICTURE);
    let fit = layout.picture.width() / f64::from(tail.width.max(1));
    let small = Thumbnail::of(
        tail,
        layout.picture.width() as u32,
        (f64::from(tail.height) * fit).round() as u32,
    );
    let bottom = layout.picture.y1 - f64::from(small.height);
    let image = ImageData {
        width: small.width,
        height: small.height,
        data: Blob::from(small.pixels),
        format: ImageFormat::Bgra8,
        alpha_type: ImageAlphaType::Alpha,
    };
    scene.draw_image(
        &ImageBrush::new(image),
        Affine::translate((layout.picture.x0, bottom.min(layout.picture.y0).round())),
    );
    scene.pop_layer();
}

/// A frame around the page, drawn just outside it, in a window `thickness` larger on each side.
pub(crate) fn draw_ring(scene: &mut Scene, size: (f64, f64), thickness: f64) {
    let outer = Rect::new(0.0, 0.0, size.0, size.1);
    scene.stroke(
        &Stroke::new(thickness),
        Affine::IDENTITY,
        theme().accent,
        None,
        &RoundedRect::from_rect(outer.inset(-thickness / 2.0), thickness),
    );
}

fn fill(scene: &mut Scene, shape: &impl vello::kurbo::Shape, color: Color) {
    scene.fill(Fill::NonZero, Affine::IDENTITY, color, None, shape);
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_platform::Rect as Area;

    const WORK: Area = Area::new(0, 0, 1920, 1040);

    fn plate_on_desktop(area: Area) -> (Rect, PanelLayout) {
        let layout = PanelLayout::new(1.0);
        let (x, y) = layout.origin(area, WORK);
        (
            layout.plate + vello::kurbo::Vec2::new(f64::from(x), f64::from(y)),
            layout,
        )
    }

    #[test]
    fn the_panel_stands_beside_the_page_when_there_is_room() {
        let (plate, _) = plate_on_desktop(Area::new(200, 100, 1200, 900));
        assert_eq!((plate.x0, plate.y1), (1216.0, 884.0));
        let (plate, _) = plate_on_desktop(Area::new(900, 100, 1900, 900));
        assert_eq!(plate.x1, 884.0);
    }

    #[test]
    fn over_a_full_screen_page_the_panel_stays_on_screen() {
        let (plate, _) = plate_on_desktop(Area::new(0, 0, 1920, 1080));
        assert_eq!((plate.x1, plate.y1), (1904.0, 1024.0));
        let (plate, _) = plate_on_desktop(Area::new(0, 0, 1920, 60));
        assert_eq!(plate.y0, 16.0);
    }

    #[test]
    fn buttons_are_hit_where_they_are_drawn() {
        let layout = PanelLayout::new(1.5);
        let (done, cancel) = (layout.done.center(), layout.cancel.center());
        assert_eq!(layout.hit(done.x, done.y), Some(Button::Done));
        assert_eq!(layout.hit(cancel.x, cancel.y), Some(Button::Cancel));
        assert_eq!(
            layout.hit(layout.picture.x0 + 5.0, layout.picture.y0 + 5.0),
            None
        );
        assert!(layout.plate.contains_rect(layout.done));
        assert_eq!(layout.picture_rows(270), 252);
    }

    #[test]
    fn every_text_fits_the_panel() {
        let mut text_setter = Typesetter::new();
        for text in [ScrollText::ENGLISH, ScrollText::RUSSIAN] {
            for line in [text.scrolling, text.paused, text.manual, text.too_far] {
                let width = text_setter.line(line, STATUS_STYLE, 1.0).size().width;
                assert!(width <= WIDTH - PADDING, "{line}: {width}");
            }
        }
    }
}
