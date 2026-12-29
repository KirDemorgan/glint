//! The capture chrome around the selection: the mode bar and hint at the bottom of the active
//! monitor and the full-screen button at its top. Sizes are logical points.

use parley::FontWeight;
use vello::Scene;
use vello::kurbo::{Affine, BezPath, Circle, Line, Point, Rect, RoundedRect, Stroke, Vec2};
use vello::peniko::{Color, Fill};

use crate::GlassPane;
use crate::text::{TextStyle, Typesetter};

const MODE_BUTTON: (f64, f64) = (116.0, 48.0);
const MODE_LABEL_PADDING: f64 = 10.0;
const BAR_PADDING: f64 = 4.0;
const BAR_GAP: f64 = 2.0;
const BAR_RADIUS: f64 = 14.0;
const BUTTON_RADIUS: f64 = 10.0;
const ESCAPE_SIZE: f64 = 56.0;
const ESCAPE_GAP: f64 = 8.0;
const HINT_HEIGHT: f64 = 32.0;
const HINT_GAP: f64 = 8.0;
const HINT_PADDING: f64 = 14.0;
const CHIP_HEIGHT: f64 = 20.0;
const CHIP_PADDING: f64 = 7.0;
const CHIP_GAP: f64 = 8.0;
const EDGE_MARGIN: f64 = 16.0;
const FULL_SCREEN_HEIGHT: f64 = 32.0;
const FULL_SCREEN_PADDING: f64 = 14.0;
const ICON: f64 = 15.0;
const ICON_GAP: f64 = 6.0;
const KEY_CHIP: f64 = 19.0;

const PLATE: Color = Color::from_rgba8(31, 31, 33, 209);
const HINT_PLATE: Color = Color::from_rgba8(31, 31, 33, 184);
const PLATE_EDGE: Color = Color::from_rgba8(255, 255, 255, 26);
const SHADOW: Color = Color::from_rgba8(0, 0, 0, 46);
const LABEL: Color = Color::from_rgba8(255, 255, 255, 219);
const SECONDARY: Color = Color::from_rgba8(255, 255, 255, 140);
const UNAVAILABLE: Color = Color::from_rgba8(255, 255, 255, 92);

const KEY_STYLE: TextStyle = TextStyle {
    size: 11.0,
    weight: FontWeight::BOLD,
    tabular: true,
};
const LABEL_STYLE: TextStyle = TextStyle {
    size: 12.0,
    weight: FontWeight::MEDIUM,
    tabular: false,
};
const SELECTED_LABEL_STYLE: TextStyle = TextStyle {
    size: 12.0,
    weight: FontWeight::SEMI_BOLD,
    tabular: false,
};
const HINT_STYLE: TextStyle = TextStyle {
    size: 12.5,
    weight: FontWeight::NORMAL,
    tabular: false,
};
const FULL_SCREEN_STYLE: TextStyle = TextStyle {
    size: 13.0,
    weight: FontWeight::SEMI_BOLD,
    tabular: false,
};

/// What a capture does once a window or region is picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMode {
    Screenshot,
    Recording,
    Text,
    ColorPicker,
    /// A page taller than the screen, scrolled while it is captured.
    Scrolling,
}

impl CaptureMode {
    pub const ALL: [Self; 5] = [
        Self::Screenshot,
        Self::Recording,
        Self::Text,
        Self::ColorPicker,
        Self::Scrolling,
    ];

    /// Modes that are not built yet are shown, but cannot be chosen.
    #[must_use]
    pub fn is_available(self) -> bool {
        !matches!(self, Self::Recording)
    }

    /// Whether capturing the whole monitor makes sense, which the button at the top does.
    #[must_use]
    pub fn takes_full_screen(self) -> bool {
        !matches!(self, Self::ColorPicker | Self::Scrolling)
    }

    /// The mode with this number on its button, counted from 1.
    #[must_use]
    pub fn from_number(number: usize) -> Option<Self> {
        Self::ALL.get(number.checked_sub(1)?).copied()
    }

    fn index(self) -> usize {
        Self::ALL
            .iter()
            .position(|&mode| mode == self)
            .unwrap_or_default()
    }
}

/// A clickable part of the panels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelControl {
    Mode(CaptureMode),
    Escape,
    FullScreen,
}

/// Interface strings for the panels in one language.
#[derive(Debug, PartialEq, Eq)]
pub struct PanelText {
    pub modes: [&'static str; 5],
    pub escape: &'static str,
    pub full_screen: &'static str,
    /// What to do in each mode.
    pub hints: [&'static str; 5],
    /// Keys shown as chips after the hint.
    pub hint_keys: [&'static str; 2],
    /// Shown under the loupe once its colour is copied.
    pub copied: &'static str,
}

impl PanelText {
    pub const ENGLISH: Self = Self {
        modes: [
            "Screenshot",
            "Screen recording",
            "Copy text from screen",
            "Color picker",
            "Scrolling page",
        ],
        escape: "esc",
        full_screen: "Full screen",
        hints: [
            "Drag to select an area · Click a window to capture it",
            "Drag to select an area · Click a window to record it",
            "Drag over text or a QR code · Click a window to copy all of its text",
            "Click to copy the color · Arrow keys move by one pixel",
            "Click a window to capture its page to the end · Drag over the part that scrolls",
        ],
        hint_keys: ["Enter", "esc"],
        copied: "Copied",
    };

    pub const RUSSIAN: Self = Self {
        modes: [
            "Скриншот",
            "Запись экрана",
            "Текст с экрана",
            "Пипетка",
            "С прокруткой",
        ],
        escape: "esc",
        full_screen: "Весь экран",
        hints: [
            "Протяните, чтобы выделить область · Кликните по окну, чтобы снять его",
            "Протяните, чтобы выделить область · Кликните по окну, чтобы записать его",
            "Обведите текст или QR-код · Кликните по окну, чтобы скопировать весь его текст",
            "Кликните, чтобы скопировать цвет · Стрелки сдвигают на один пиксель",
            "Кликните по окну, чтобы снять страницу до конца · Или обведите то, что прокручивается",
        ],
        hint_keys: ["Enter", "esc"],
        copied: "Скопировано",
    };
}

/// Where every panel sits on one monitor, in that monitor's physical pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct PanelLayout {
    pub scale: f64,
    pub text: &'static PanelText,
    pub bar: Rect,
    pub modes: [Rect; 5],
    pub escape: Rect,
    /// The hint of each mode.
    pub hints: [HintLayout; 5],
    pub full_screen: Rect,
}

/// Where a hint and its key chips sit.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct HintLayout {
    pub plate: Rect,
    pub chips: [Rect; 2],
}

impl PanelLayout {
    /// The control under `point`, if any.
    #[must_use]
    pub fn hit(&self, point: Point, selected: CaptureMode) -> Option<PanelControl> {
        if selected.takes_full_screen() && self.full_screen.contains(point) {
            return Some(PanelControl::FullScreen);
        }
        if self.escape.contains(point) {
            return Some(PanelControl::Escape);
        }
        CaptureMode::ALL
            .into_iter()
            .zip(self.modes)
            .find(|(_, rect)| rect.contains(point))
            .map(|(mode, _)| PanelControl::Mode(mode))
    }

    /// Whether `point` is over a panel that takes the pointer, so nothing under it is
    /// highlighted. The hint only informs and lets the pointer through.
    #[must_use]
    pub fn covers(&self, point: Point, selected: CaptureMode) -> bool {
        self.bar.contains(point)
            || self.escape.contains(point)
            || (selected.takes_full_screen() && self.full_screen.contains(point))
    }

    /// The frosted areas behind the panels, faded by `opacity`.
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "pixel coordinates fit in f32"
    )]
    pub fn glass(&self, opacity: f32, selected: CaptureMode) -> Vec<GlassPane> {
        let s = self.scale;
        let hint = self.hints[selected.index()].plate;
        let mut panes = vec![
            (self.bar, BAR_RADIUS * s),
            (self.escape, BAR_RADIUS * s),
            (hint, hint.height() / 2.0),
        ];
        if selected.takes_full_screen() {
            panes.push((self.full_screen, self.full_screen.height() / 2.0));
        }
        panes
            .into_iter()
            .map(|(rect, radius)| GlassPane {
                left: rect.x0 as f32,
                top: rect.y0 as f32,
                right: rect.x1 as f32,
                bottom: rect.y1 as f32,
                radius: radius as f32,
                opacity,
            })
            .collect()
    }
}

/// What the panels on one monitor look like right now.
#[derive(Debug, Clone, PartialEq)]
pub struct PanelsView {
    pub layout: PanelLayout,
    pub selected: CaptureMode,
    pub hovered: Option<PanelControl>,
    /// Fades the panels out while a region is dragged.
    pub opacity: f32,
}

pub(crate) fn layout(
    text_setter: &mut Typesetter,
    area: Rect,
    s: f64,
    text: &'static PanelText,
) -> PanelLayout {
    let hints = text
        .hints
        .map(|label| hint_layout(text_setter, area, s, label, text.hint_keys));
    let button_width = text
        .modes
        .iter()
        .map(|mode| text_setter.line(mode, SELECTED_LABEL_STYLE, s).size().width)
        .fold(MODE_BUTTON.0 * s, |widest, label| {
            widest.max(label + 2.0 * MODE_LABEL_PADDING * s)
        });
    let bar_width = 5.0 * button_width + (4.0 * BAR_GAP + 2.0 * BAR_PADDING) * s;
    let bar_height = (MODE_BUTTON.1 + 2.0 * BAR_PADDING) * s;
    let group = centered(
        area,
        hints[0].plate.y0 - HINT_GAP * s - bar_height,
        bar_width + (ESCAPE_GAP + ESCAPE_SIZE) * s,
        bar_height,
    );
    let bar = Rect::new(group.x0, group.y0, group.x0 + bar_width, group.y1).round();
    let escape = Rect::new(group.x1 - ESCAPE_SIZE * s, group.y0, group.x1, group.y1).round();
    let modes = std::array::from_fn(|i| {
        #[expect(clippy::cast_precision_loss, reason = "five buttons")]
        let x = bar.x0 + BAR_PADDING * s + i as f64 * (button_width + BAR_GAP * s);
        let y = bar.y0 + BAR_PADDING * s;
        Rect::new(x, y, x + button_width, y + MODE_BUTTON.1 * s).round()
    });

    let label = text_setter
        .line(text.full_screen, FULL_SCREEN_STYLE, s)
        .size()
        .width;
    let full_screen = centered(
        area,
        area.y0 + EDGE_MARGIN * s,
        (2.0 * FULL_SCREEN_PADDING + ICON + ICON_GAP) * s + label,
        FULL_SCREEN_HEIGHT * s,
    );

    PanelLayout {
        scale: s,
        text,
        bar,
        modes,
        escape,
        hints,
        full_screen,
    }
}

fn hint_layout(
    text_setter: &mut Typesetter,
    area: Rect,
    s: f64,
    label: &str,
    keys: [&str; 2],
) -> HintLayout {
    let hint_width = text_setter.line(label, HINT_STYLE, s).size().width;
    let chip_widths =
        keys.map(|key| chip_width(text_setter.line(key, LABEL_STYLE, s).size().width, s));
    let hint_total = 2.0 * HINT_PADDING * s
        + hint_width
        + chip_widths.iter().map(|w| w + CHIP_GAP * s).sum::<f64>();
    let hint = centered(
        area,
        area.y1 - EDGE_MARGIN * s - HINT_HEIGHT * s,
        hint_total,
        HINT_HEIGHT * s,
    );
    let mut chip_x = hint.x0 + HINT_PADDING * s + hint_width;
    let chip_y = hint.center().y - CHIP_HEIGHT * s / 2.0;
    let chips = chip_widths.map(|chip| {
        chip_x += CHIP_GAP * s;
        let rect = Rect::new(chip_x, chip_y, chip_x + chip, chip_y + CHIP_HEIGHT * s).round();
        chip_x += chip;
        rect
    });
    HintLayout { plate: hint, chips }
}

fn chip_width(text_width: f64, s: f64) -> f64 {
    (text_width + 2.0 * CHIP_PADDING * s).max(CHIP_HEIGHT * s)
}

fn centered(area: Rect, top: f64, w: f64, h: f64) -> Rect {
    let left = area.center().x - w / 2.0;
    Rect::new(left, top, left + w, top + h).round()
}

pub(crate) fn draw(scene: &mut Scene, text_setter: &mut Typesetter, view: &PanelsView, s: f64) {
    let alpha = view.opacity.clamp(0.0, 1.0);
    if alpha <= 0.0 {
        return;
    }
    let layout = &view.layout;
    let fade = |color: Color| color.multiply_alpha(alpha);
    let hovered = |control| view.hovered == Some(control);

    draw_plate(scene, layout.bar, BAR_RADIUS * s, PLATE, alpha, s);
    for ((mode, rect), label) in CaptureMode::ALL
        .into_iter()
        .zip(layout.modes)
        .zip(layout.text.modes)
    {
        draw_mode_button(
            scene,
            text_setter,
            ModeButton {
                mode,
                rect,
                label,
                selected: view.selected == mode,
                hovered: hovered(PanelControl::Mode(mode)),
            },
            alpha,
            s,
        );
    }

    draw_plate(scene, layout.escape, BAR_RADIUS * s, PLATE, alpha, s);
    if hovered(PanelControl::Escape) {
        fill(
            scene,
            &RoundedRect::from_rect(layout.escape.inset(-BAR_PADDING * s), BUTTON_RADIUS * s),
            fade(Color::WHITE.with_alpha(0.08)),
        );
    }
    let center = layout.escape.center();
    draw_cross(scene, center - Vec2::new(0.0, 8.0 * s), s, fade(SECONDARY));
    text_setter
        .line(layout.text.escape, SELECTED_LABEL_STYLE, s)
        .draw_centered(scene, center + Vec2::new(0.0, 9.0 * s), fade(SECONDARY));

    draw_hint(scene, text_setter, layout, view.selected, alpha, s);
    if !view.selected.takes_full_screen() {
        return;
    }
    draw_full_screen(
        scene,
        text_setter,
        layout,
        hovered(PanelControl::FullScreen),
        alpha,
        s,
    );
}

fn draw_plate(scene: &mut Scene, rect: Rect, radius: f64, plate: Color, alpha: f32, s: f64) {
    scene.draw_blurred_rounded_rect(
        Affine::translate((0.0, 5.0 * s)),
        rect,
        SHADOW.multiply_alpha(alpha),
        radius,
        6.0 * s,
    );
    let shape = RoundedRect::from_rect(rect, radius);
    fill(scene, &shape, plate.multiply_alpha(alpha));
    scene.stroke(
        &Stroke::new(s),
        Affine::IDENTITY,
        PLATE_EDGE.multiply_alpha(alpha),
        None,
        &RoundedRect::from_rect(rect.inset(-0.5 * s), radius - 0.5 * s),
    );
}

#[derive(Clone, Copy)]
struct ModeButton {
    mode: CaptureMode,
    rect: Rect,
    label: &'static str,
    selected: bool,
    hovered: bool,
}

fn draw_mode_button(
    scene: &mut Scene,
    text_setter: &mut Typesetter,
    button: ModeButton,
    alpha: f32,
    s: f64,
) {
    let fade = |color: Color| color.multiply_alpha(alpha);
    let available = button.mode.is_available();
    let shape = RoundedRect::from_rect(button.rect, BUTTON_RADIUS * s);
    let background = if button.selected {
        crate::theme().accent.with_alpha(0.18)
    } else if button.hovered && available {
        Color::WHITE.with_alpha(0.08)
    } else {
        Color::WHITE.with_alpha(0.03)
    };
    fill(scene, &shape, fade(background));
    if button.selected {
        scene.stroke(
            &Stroke::new(s),
            Affine::IDENTITY,
            fade(crate::theme().accent.with_alpha(0.55)),
            None,
            &RoundedRect::from_rect(button.rect.inset(-0.5 * s), (BUTTON_RADIUS - 0.5) * s),
        );
    }

    let ink = if available { LABEL } else { UNAVAILABLE };
    let row_y = button.rect.y0 + 16.0 * s;
    let row_left = button.rect.center().x - (KEY_CHIP + ICON_GAP + ICON) * s / 2.0;
    let chip = Rect::new(
        row_left,
        row_y - KEY_CHIP * s / 2.0,
        row_left + KEY_CHIP * s,
        row_y + KEY_CHIP * s / 2.0,
    );
    let (chip_fill, key_ink) = if button.selected {
        (crate::theme().accent, crate::theme().on_accent)
    } else {
        (Color::WHITE.with_alpha(0.11), ink)
    };
    fill(
        scene,
        &RoundedRect::from_rect(chip, 5.0 * s),
        fade(chip_fill),
    );
    text_setter
        .line(&(button.mode.index() + 1).to_string(), KEY_STYLE, s)
        .draw_centered(scene, chip.center(), fade(key_ink));
    draw_mode_icon(
        scene,
        button.mode,
        Point::new(chip.x1 + (ICON_GAP + ICON / 2.0) * s, row_y),
        s,
        fade(ink),
    );

    let style = if button.selected {
        SELECTED_LABEL_STYLE
    } else {
        LABEL_STYLE
    };
    text_setter.line(button.label, style, s).draw_centered(
        scene,
        Point::new(button.rect.center().x, button.rect.y0 + 36.0 * s),
        fade(ink),
    );
}

fn draw_hint(
    scene: &mut Scene,
    text_setter: &mut Typesetter,
    layout: &PanelLayout,
    selected: CaptureMode,
    alpha: f32,
    s: f64,
) {
    let fade = |color: Color| color.multiply_alpha(alpha);
    let HintLayout { plate: hint, chips } = layout.hints[selected.index()];
    draw_plate(scene, hint, hint.height() / 2.0, HINT_PLATE, alpha, s);
    let line = text_setter.line(layout.text.hints[selected.index()], HINT_STYLE, s);
    let top = hint.center().y - line.size().height / 2.0;
    line.draw(
        scene,
        Point::new(hint.x0 + HINT_PADDING * s, top),
        fade(SECONDARY),
    );
    for (chip, key) in chips.iter().zip(layout.text.hint_keys) {
        fill(
            scene,
            &RoundedRect::from_rect(*chip, 6.0 * s),
            fade(Color::WHITE.with_alpha(0.06)),
        );
        text_setter
            .line(key, LABEL_STYLE, s)
            .draw_centered(scene, chip.center(), fade(SECONDARY));
    }
}

fn draw_full_screen(
    scene: &mut Scene,
    text_setter: &mut Typesetter,
    layout: &PanelLayout,
    hovered: bool,
    alpha: f32,
    s: f64,
) {
    let fade = |color: Color| color.multiply_alpha(alpha);
    let rect = layout.full_screen;
    let center = rect.center();
    let grow = if hovered { 1.02 } else { 1.0 };
    let shape = Rect::from_center_size(center, rect.size() * grow);
    let radius = shape.height() / 2.0;
    draw_plate(scene, shape, radius, PLATE, alpha, s);
    let (edge, edge_width) = if hovered {
        (Color::WHITE.with_alpha(0.34), 1.5)
    } else {
        (Color::WHITE.with_alpha(0.12), 1.0)
    };
    scene.stroke(
        &Stroke::new(edge_width * s),
        Affine::IDENTITY,
        fade(edge),
        None,
        &RoundedRect::from_rect(
            shape.inset(-edge_width * s / 2.0),
            radius - edge_width * s / 2.0,
        ),
    );

    let icon_center = Point::new(shape.x0 + (FULL_SCREEN_PADDING + ICON / 2.0) * s, center.y);
    draw_display_icon(scene, icon_center, s, fade(LABEL));
    let line = text_setter.line(layout.text.full_screen, FULL_SCREEN_STYLE, s);
    line.draw(
        scene,
        Point::new(
            icon_center.x + (ICON / 2.0 + ICON_GAP) * s,
            center.y - line.size().height / 2.0,
        ),
        fade(LABEL),
    );
}

fn fill(scene: &mut Scene, shape: &impl vello::kurbo::Shape, color: Color) {
    scene.fill(Fill::NonZero, Affine::IDENTITY, color, None, shape);
}

fn stroke_path(scene: &mut Scene, path: &BezPath, width: f64, color: Color) {
    scene.stroke(
        &Stroke::new(width)
            .with_caps(vello::kurbo::Cap::Round)
            .with_join(vello::kurbo::Join::Round),
        Affine::IDENTITY,
        color,
        None,
        path,
    );
}

/// Icons are drawn on a 15-point grid centred on `center`.
fn icon_path(center: Point, s: f64, points: &[&[(f64, f64)]]) -> BezPath {
    let at = |(x, y): (f64, f64)| center + Vec2::new((x - 7.5) * s, (y - 7.5) * s);
    let mut path = BezPath::new();
    for polyline in points {
        let mut iter = polyline.iter();
        if let Some(&first) = iter.next() {
            path.move_to(at(first));
            for &point in iter {
                path.line_to(at(point));
            }
        }
    }
    path
}

const VIEWFINDER: [&[(f64, f64)]; 4] = [
    &[(1.5, 5.0), (1.5, 2.5), (4.0, 2.5)],
    &[(11.0, 2.5), (13.5, 2.5), (13.5, 5.0)],
    &[(13.5, 10.0), (13.5, 12.5), (11.0, 12.5)],
    &[(4.0, 12.5), (1.5, 12.5), (1.5, 10.0)],
];

fn draw_mode_icon(scene: &mut Scene, mode: CaptureMode, center: Point, s: f64, color: Color) {
    let width = 1.4 * s;
    match mode {
        CaptureMode::Screenshot => {
            stroke_path(scene, &icon_path(center, s, &VIEWFINDER), width, color);
            fill(scene, &Circle::new(center, 1.6 * s), color);
        }
        CaptureMode::Recording => {
            scene.stroke(
                &Stroke::new(width),
                Affine::IDENTITY,
                color,
                None,
                &Circle::new(center, 6.0 * s),
            );
            fill(scene, &Circle::new(center, 3.0 * s), color);
        }
        CaptureMode::Text => {
            stroke_path(scene, &icon_path(center, s, &VIEWFINDER), width, color);
            stroke_path(
                scene,
                &icon_path(
                    center,
                    s,
                    &[&[(5.0, 5.5), (10.0, 5.5)], &[(7.5, 5.5), (7.5, 10.0)]],
                ),
                width,
                color,
            );
        }
        CaptureMode::Scrolling => {
            stroke_path(
                scene,
                &icon_path(
                    center,
                    s,
                    &[
                        &[(2.5, 5.0), (2.5, 1.5), (12.5, 1.5), (12.5, 5.0)],
                        &[(7.5, 4.5), (7.5, 13.0)],
                        &[(4.5, 10.0), (7.5, 13.0), (10.5, 10.0)],
                    ],
                ),
                width,
                color,
            );
        }
        CaptureMode::ColorPicker => {
            let tip = center + Vec2::new(-5.0 * s, 5.0 * s);
            let neck = center + Vec2::new(2.0 * s, -2.0 * s);
            scene.stroke(
                &Stroke::new(2.0 * s).with_caps(vello::kurbo::Cap::Round),
                Affine::IDENTITY,
                color,
                None,
                &Line::new(tip, neck),
            );
            fill(
                scene,
                &Circle::new(center + Vec2::new(3.8 * s, -3.8 * s), 2.8 * s),
                color,
            );
            stroke_path(
                scene,
                &icon_path(center, s, &[&[(8.0, 4.0), (11.0, 7.0)]]),
                1.6 * s,
                color,
            );
        }
    }
}

fn draw_cross(scene: &mut Scene, center: Point, s: f64, color: Color) {
    let r = 4.0 * s;
    let mut path = BezPath::new();
    path.move_to(center + Vec2::new(-r, -r));
    path.line_to(center + Vec2::new(r, r));
    path.move_to(center + Vec2::new(r, -r));
    path.line_to(center + Vec2::new(-r, r));
    stroke_path(scene, &path, 1.5 * s, color);
}

fn draw_display_icon(scene: &mut Scene, center: Point, s: f64, color: Color) {
    let outer = Rect::from_center_size(center, (14.0 * s, 11.0 * s));
    scene.stroke(
        &Stroke::new(1.3 * s),
        Affine::IDENTITY,
        color,
        None,
        &RoundedRect::from_rect(outer, 2.5 * s),
    );
    fill(
        scene,
        &RoundedRect::from_rect(outer.inset(-2.8 * s), 1.2 * s),
        color,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout_on((width, height): (u32, u32), scale: f64) -> PanelLayout {
        let area = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
        layout(&mut Typesetter::new(), area, scale, &PanelText::ENGLISH)
    }

    #[test]
    fn panels_stay_inside_the_work_area_clear_of_the_taskbar() {
        let area = Rect::new(0.0, 0.0, 2560.0, 1392.0);
        let primary = layout(&mut Typesetter::new(), area, 1.0, &PanelText::RUSSIAN);
        assert_eq!(primary.hints[0].plate.y1, 1392.0 - 16.0);
        let side = Rect::new(-1920.0, 0.0, 0.0, 1080.0);
        let left = layout(&mut Typesetter::new(), side, 1.0, &PanelText::RUSSIAN);
        assert!((left.bar.center().x + 960.0 + 32.0).abs() <= 1.0);
    }

    fn russian_on((width, height): (u32, u32), scale: f64) -> PanelLayout {
        let area = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
        layout(&mut Typesetter::new(), area, scale, &PanelText::RUSSIAN)
    }

    #[test]
    fn bar_and_hint_stack_at_the_bottom_centre_and_full_screen_sits_on_top() {
        let layout = russian_on((1920, 1080), 1.0);
        assert_eq!(layout.hints[0].plate.y1, 1080.0 - 16.0);
        assert_eq!(layout.hints[0].plate.height(), 32.0);
        assert_eq!(layout.bar.y1, layout.hints[0].plate.y0 - 8.0);
        assert_eq!(layout.bar.size(), (596.0, 56.0).into());
        assert_eq!(layout.escape.size(), (56.0, 56.0).into());
        assert_eq!(layout.escape.x0 - layout.bar.x1, 8.0);
        let group_center = f64::midpoint(layout.bar.x0, layout.escape.x1);
        assert!((group_center - 960.0).abs() <= 1.0);
        assert!((layout.hints[0].plate.center().x - 960.0).abs() <= 1.0);
        assert_eq!(layout.full_screen.y0, 16.0);
        assert_eq!(layout.full_screen.height(), 32.0);
        assert!((layout.full_screen.center().x - 960.0).abs() <= 1.0);
    }

    #[test]
    fn mode_buttons_are_evenly_spaced_inside_the_bar() {
        for layout in [russian_on((1920, 1080), 1.0), layout_on((1920, 1080), 1.0)] {
            assert_eq!(layout.modes[0].x0, layout.bar.x0 + 4.0);
            for pair in layout.modes.windows(2) {
                assert!((pair[1].x0 - pair[0].x1 - 2.0).abs() <= 1.0);
                assert!((pair[1].width() - pair[0].width()).abs() <= 1.0);
                assert_eq!(pair[0].height(), 48.0);
            }
            assert!((layout.modes[4].x1 - (layout.bar.x1 - 4.0)).abs() <= 1.0);
        }
    }

    #[test]
    fn every_mode_label_fits_its_button() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for layout in [
                russian_on((3840, 2160), scale),
                layout_on((3840, 2160), scale),
            ] {
                let mut text_setter = Typesetter::new();
                for (label, button) in layout.text.modes.iter().zip(layout.modes) {
                    let width = text_setter
                        .line(label, SELECTED_LABEL_STYLE, scale)
                        .size()
                        .width;
                    assert!(
                        width + 2.0 * MODE_LABEL_PADDING * scale <= button.width() + 1.0,
                        "{label} at {scale}x"
                    );
                }
            }
        }
    }

    #[test]
    fn short_labels_keep_the_default_button_width() {
        let layout = russian_on((1920, 1080), 1.0);
        assert!(
            layout
                .modes
                .iter()
                .all(|mode| (mode.width() - 116.0).abs() < 0.5)
        );
        let english = layout_on((1920, 1080), 1.0);
        assert!(english.modes[0].width() > 116.0);
    }

    #[test]
    fn layout_scales_with_the_monitor() {
        let small = russian_on((1920, 1080), 1.0);
        let large = russian_on((2880, 1620), 1.5);
        assert_eq!(large.bar.size(), (894.0, 84.0).into());
        assert_eq!(large.hints[0].plate.y1, 1620.0 - 24.0);
        assert!(large.hints[0].plate.width() > small.hints[0].plate.width() * 1.4);
        assert!(
            large.hints[0]
                .chips
                .iter()
                .all(|chip| large.hints[0].plate.contains(chip.center()))
        );
    }

    #[test]
    fn hits_find_the_control_under_the_pointer() {
        let layout = layout_on((1920, 1080), 1.0);
        assert_eq!(
            layout.hit(layout.modes[2].center(), CaptureMode::Screenshot),
            Some(PanelControl::Mode(CaptureMode::Text))
        );
        assert_eq!(
            layout.hit(layout.escape.center(), CaptureMode::Screenshot),
            Some(PanelControl::Escape)
        );
        assert_eq!(
            layout.hit(layout.full_screen.center(), CaptureMode::Screenshot),
            Some(PanelControl::FullScreen)
        );
        let between = Point::new(layout.modes[0].x1 + 1.0, layout.modes[0].center().y);
        assert_eq!(layout.hit(between, CaptureMode::Screenshot), None);
        assert!(
            layout.covers(between, CaptureMode::Screenshot),
            "the bar itself still takes the pointer"
        );
        assert!(
            !layout.covers(layout.hints[0].plate.center(), CaptureMode::Screenshot),
            "the hint lets the pointer through"
        );
        assert!(!layout.covers(Point::new(960.0, 540.0), CaptureMode::Screenshot));
    }

    #[test]
    fn glass_follows_every_panel_and_the_fade() {
        let layout = layout_on((1920, 1080), 1.0);
        let glass = layout.glass(0.5, CaptureMode::Text);
        assert_eq!(glass.len(), 4);
        assert!(
            glass
                .iter()
                .all(|pane| (pane.opacity - 0.5).abs() < f32::EPSILON)
        );
        assert!((glass[2].radius - 16.0).abs() < f32::EPSILON);
        assert!((glass[0].left - layout.bar.x0 as f32).abs() < f32::EPSILON);
    }

    #[test]
    fn everything_but_recording_is_available() {
        let available: Vec<_> = CaptureMode::ALL
            .into_iter()
            .filter(|mode| mode.is_available())
            .collect();
        assert_eq!(
            available,
            [
                CaptureMode::Screenshot,
                CaptureMode::Text,
                CaptureMode::ColorPicker,
                CaptureMode::Scrolling
            ]
        );
    }

    #[test]
    fn picking_a_color_has_no_full_screen_button_and_its_own_hint() {
        let layout = layout_on((1920, 1080), 1.0);
        let button = layout.full_screen.center();
        let picker = CaptureMode::ColorPicker;
        assert_eq!(layout.hit(button, picker), None);
        assert!(!layout.covers(button, picker));
        let glass = layout.glass(1.0, picker);
        assert_eq!(glass.len(), 3);
        assert!((glass[2].left - layout.hints[3].plate.x0 as f32).abs() < f32::EPSILON);
    }

    #[test]
    fn modes_are_numbered_from_one() {
        assert_eq!(CaptureMode::from_number(1), Some(CaptureMode::Screenshot));
        assert_eq!(CaptureMode::from_number(3), Some(CaptureMode::Text));
        assert_eq!(CaptureMode::from_number(0), None);
        assert_eq!(CaptureMode::from_number(6), None);
        assert_eq!(CaptureMode::ColorPicker.index(), 3);
    }
}
