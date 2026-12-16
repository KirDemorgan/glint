use glint_render::{FontWeight, TextStyle, Typesetter};
use vello::Scene;
use vello::kurbo::{Affine, Circle, Line, Point, Rect, RoundedRect, Stroke};
use vello::peniko::{Color, Fill};

use crate::{BACKDROPS, Beautify, PADDINGS, ROUNDINGS};

const SWATCH: f64 = 30.0;
const SWATCH_GAP: f64 = 8.0;
const INSET: f64 = 12.0;
const ROW: f64 = 28.0;
const ROW_GAP: f64 = 8.0;
const SEGMENT: f64 = 32.0;
const SWITCH: (f64, f64) = (38.0, 22.0);
const ABOVE: f64 = 10.0;

const PLATE: Color = Color::from_rgba8(38, 38, 41, 245);
const EDGE: Color = Color::from_rgba8(255, 255, 255, 22);
const SHADOW: Color = Color::from_rgba8(0, 0, 0, 110);
const LABEL: Color = Color::from_rgba8(235, 235, 240, 200);
const TRACK: Color = Color::from_rgba8(255, 255, 255, 18);
const HOVER: Color = Color::from_rgba8(255, 255, 255, 30);

/// A control of the presentation panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StyleControl {
    /// A backdrop, or none to show the screenshot bare.
    Backdrop(Option<usize>),
    Padding(usize),
    Rounding(usize),
    Shadow,
}

impl StyleControl {
    /// The presentation after choosing this control on `current`.
    #[must_use]
    pub fn apply(self, current: Option<Beautify>) -> Option<Beautify> {
        let base = current.unwrap_or_default();
        match self {
            Self::Backdrop(None) => None,
            Self::Backdrop(Some(backdrop)) => Some(Beautify { backdrop, ..base }),
            Self::Padding(padding) => Some(Beautify { padding, ..base }),
            Self::Rounding(rounding) => Some(Beautify { rounding, ..base }),
            Self::Shadow => Some(Beautify {
                shadow: !base.shadow || current.is_none(),
                ..base
            }),
        }
    }
}

/// Row labels.
#[derive(Debug, Clone, Copy)]
pub struct StyleText {
    pub padding: &'static str,
    pub corners: &'static str,
    pub shadow: &'static str,
}

/// The popover above the presentation button: backdrops, padding, corners and shadow.
#[derive(Debug, Clone, Default)]
pub struct StylePanel {
    plate: Rect,
    controls: Vec<(StyleControl, Rect)>,
}

impl StylePanel {
    /// Lays the panel out above `anchor` (the button that opened it), inside `window`.
    pub fn layout(&mut self, anchor: Rect, window: Rect, s: f64) {
        let swatches = (BACKDROPS.len() + 1) as f64;
        let width = (SWATCH * swatches + SWATCH_GAP * (swatches - 1.0) + INSET * 2.0) * s;
        let height = (INSET * 2.0 + SWATCH + ROW_GAP * 2.0 + ROW * 3.0 + ROW_GAP * 2.0) * s;
        let left = (anchor.center().x - width / 2.0)
            .clamp(
                window.x0 + 8.0 * s,
                (window.x1 - width - 8.0 * s).max(window.x0),
            )
            .round();
        let top = (anchor.y0 - ABOVE * s - height).round();
        self.plate = Rect::new(left, top, left + width, top + height);
        self.controls.clear();

        let mut x = left + INSET * s;
        let y = top + INSET * s;
        let backdrops = std::iter::once(None).chain((0..BACKDROPS.len()).map(Some));
        for backdrop in backdrops {
            let rect = Rect::new(x, y, x + SWATCH * s, y + SWATCH * s);
            self.controls.push((StyleControl::Backdrop(backdrop), rect));
            x += (SWATCH + SWATCH_GAP) * s;
        }

        let right = self.plate.x1 - INSET * s;
        let mut row_top = y + (SWATCH + ROW_GAP * 2.0) * s;
        for kind in [StyleControl::Padding, StyleControl::Rounding] {
            let segments = PADDINGS.len().min(ROUNDINGS.len());
            for index in 0..segments {
                let x1 = right - (segments - 1 - index) as f64 * SEGMENT * s;
                let rect = Rect::new(x1 - SEGMENT * s, row_top, x1, row_top + ROW * s);
                self.controls.push((kind(index), rect));
            }
            row_top += (ROW + ROW_GAP) * s;
        }
        let switch_top = row_top + (ROW - SWITCH.1) / 2.0 * s;
        let switch = Rect::new(
            right - SWITCH.0 * s,
            switch_top,
            right,
            switch_top + SWITCH.1 * s,
        );
        self.controls.push((StyleControl::Shadow, switch));
    }

    /// Every control and where it sits, as last laid out.
    #[must_use]
    pub fn controls(&self) -> &[(StyleControl, Rect)] {
        &self.controls
    }

    #[must_use]
    pub fn hit(&self, point: Point) -> Option<StyleControl> {
        self.controls
            .iter()
            .find(|(_, rect)| rect.contains(point))
            .map(|(control, _)| *control)
    }

    #[must_use]
    pub fn covers(&self, point: Point) -> bool {
        self.plate.contains(point)
    }

    pub fn draw(
        &self,
        scene: &mut Scene,
        text: &mut Typesetter,
        labels: StyleText,
        current: Option<Beautify>,
        hovered: Option<StyleControl>,
        s: f64,
    ) {
        let plate = RoundedRect::from_rect(self.plate, 12.0 * s);
        scene.draw_blurred_rounded_rect(
            Affine::translate((0.0, 6.0 * s)),
            self.plate,
            SHADOW,
            12.0 * s,
            14.0 * s,
        );
        scene.fill(Fill::NonZero, Affine::IDENTITY, PLATE, None, &plate);
        scene.stroke(&Stroke::new(s), Affine::IDENTITY, EDGE, None, &plate);

        let label_style = TextStyle {
            size: 12.5,
            weight: FontWeight::MEDIUM,
            tabular: false,
        };
        let mut drawn_rows = Vec::new();
        for (control, rect) in &self.controls {
            let selected = is_selected(*control, current);
            match control {
                StyleControl::Backdrop(backdrop) => {
                    draw_swatch(scene, *backdrop, *rect, selected, s);
                }
                StyleControl::Padding(index) | StyleControl::Rounding(index) => {
                    let row_label = if matches!(control, StyleControl::Padding(_)) {
                        labels.padding
                    } else {
                        labels.corners
                    };
                    if !drawn_rows.contains(&row_label) {
                        drawn_rows.push(row_label);
                        let group =
                            Rect::new(rect.x0, rect.y0, rect.x0 + SEGMENT * s * 3.0, rect.y1);
                        scene.fill(
                            Fill::NonZero,
                            Affine::IDENTITY,
                            TRACK,
                            None,
                            &RoundedRect::from_rect(group, 8.0 * s),
                        );
                        draw_row_label(
                            scene,
                            text,
                            row_label,
                            label_style,
                            self.plate.x0 + INSET * s,
                            *rect,
                            s,
                        );
                    }
                    let segment = RoundedRect::from_rect(rect.inset(-2.0 * s), 6.0 * s);
                    if selected {
                        scene.fill(
                            Fill::NonZero,
                            Affine::IDENTITY,
                            glint_render::theme().accent,
                            None,
                            &segment,
                        );
                    } else if hovered == Some(*control) {
                        scene.fill(Fill::NonZero, Affine::IDENTITY, HOVER, None, &segment);
                    }
                    if matches!(control, StyleControl::Padding(_)) {
                        draw_padding_icon(scene, *index, rect.center(), s);
                    } else {
                        draw_corner_icon(scene, *index, rect.center(), s);
                    }
                }
                StyleControl::Shadow => {
                    draw_row_label(
                        scene,
                        text,
                        labels.shadow,
                        label_style,
                        self.plate.x0 + INSET * s,
                        *rect,
                        s,
                    );
                    draw_switch(scene, *rect, selected, s);
                }
            }
        }
    }
}

fn is_selected(control: StyleControl, current: Option<Beautify>) -> bool {
    match (control, current) {
        (StyleControl::Backdrop(None), None) => true,
        (StyleControl::Backdrop(Some(index)), Some(style)) => style.backdrop == index,
        (StyleControl::Padding(index), Some(style)) => style.padding == index,
        (StyleControl::Rounding(index), Some(style)) => style.rounding == index,
        (StyleControl::Shadow, Some(style)) => style.shadow,
        _ => false,
    }
}

fn draw_row_label(
    scene: &mut Scene,
    text: &mut Typesetter,
    label: &str,
    style: TextStyle,
    left: f64,
    row: Rect,
    s: f64,
) {
    let line = text.line(label, style, s);
    let origin = Point::new(left, (row.center().y - line.size().height / 2.0).round());
    line.draw(scene, origin, LABEL);
}

fn draw_swatch(scene: &mut Scene, backdrop: Option<usize>, rect: Rect, selected: bool, s: f64) {
    let shape = RoundedRect::from_rect(rect, 8.0 * s);
    if let Some(index) = backdrop {
        BACKDROPS[index].paint(scene, Affine::IDENTITY, &shape);
    } else {
        scene.fill(Fill::NonZero, Affine::IDENTITY, TRACK, None, &shape);
        let slash = Line::new(
            (rect.x0 + 8.0 * s, rect.y1 - 8.0 * s),
            (rect.x1 - 8.0 * s, rect.y0 + 8.0 * s),
        );
        scene.stroke(&Stroke::new(1.6 * s), Affine::IDENTITY, LABEL, None, &slash);
    }
    scene.stroke(&Stroke::new(s), Affine::IDENTITY, EDGE, None, &shape);
    if selected {
        let ring = RoundedRect::from_rect(rect.inflate(3.0 * s, 3.0 * s), 10.0 * s);
        scene.stroke(
            &Stroke::new(2.0 * s),
            Affine::IDENTITY,
            Color::WHITE,
            None,
            &ring,
        );
    }
}

fn draw_padding_icon(scene: &mut Scene, index: usize, center: Point, s: f64) {
    let inner = [7.0, 5.0, 3.0][index.min(2)] * s;
    let outer = Rect::from_center_size(center, (18.0 * s, 14.0 * s));
    scene.stroke(
        &Stroke::new(1.2 * s),
        Affine::IDENTITY,
        LABEL,
        None,
        &RoundedRect::from_rect(outer, 2.0 * s),
    );
    let picture = Rect::from_center_size(
        center,
        (18.0 * s - inner * 2.0, 14.0 * s - inner * 2.0).max_unit(s),
    );
    scene.fill(
        Fill::NonZero,
        Affine::IDENTITY,
        Color::WHITE,
        None,
        &picture,
    );
}

fn draw_corner_icon(scene: &mut Scene, index: usize, center: Point, s: f64) {
    let radius = [0.5, 3.5, 7.0][index.min(2)] * s;
    let square = Rect::from_center_size(center, (14.0 * s, 14.0 * s));
    scene.stroke(
        &Stroke::new(1.6 * s),
        Affine::IDENTITY,
        Color::WHITE,
        None,
        &RoundedRect::from_rect(square, radius),
    );
}

fn draw_switch(scene: &mut Scene, rect: Rect, on: bool, s: f64) {
    let track = RoundedRect::from_rect(rect, rect.height() / 2.0);
    scene.fill(
        Fill::NonZero,
        Affine::IDENTITY,
        if on {
            glint_render::theme().accent
        } else {
            TRACK
        },
        None,
        &track,
    );
    let knob_x = if on {
        rect.x1 - rect.height() / 2.0
    } else {
        rect.x0 + rect.height() / 2.0
    };
    let knob = Circle::new((knob_x, rect.center().y), rect.height() / 2.0 - 2.5 * s);
    scene.fill(Fill::NonZero, Affine::IDENTITY, Color::WHITE, None, &knob);
}

trait AtLeast {
    fn max_unit(self, s: f64) -> Self;
}

impl AtLeast for (f64, f64) {
    fn max_unit(self, s: f64) -> Self {
        (self.0.max(2.0 * s), self.1.max(2.0 * s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panel() -> StylePanel {
        let mut panel = StylePanel::default();
        panel.layout(
            Rect::new(780.0, 900.0, 816.0, 936.0),
            Rect::new(0.0, 0.0, 1600.0, 1000.0),
            1.0,
        );
        panel
    }

    #[test]
    fn sits_above_its_button_with_every_control_inside() {
        let panel = panel();
        assert!(panel.plate.y1 <= 890.0);
        assert!((panel.plate.center().x - 798.0).abs() <= 1.0);
        assert_eq!(panel.controls.len(), BACKDROPS.len() + 1 + 3 + 3 + 1);
        for (control, rect) in &panel.controls {
            assert!(panel.covers(rect.center()), "{control:?}");
            assert_eq!(panel.hit(rect.center()), Some(*control));
        }
        assert!(!panel.covers(Point::new(10.0, 10.0)));
    }

    #[test]
    fn stays_inside_a_narrow_window() {
        let mut panel = StylePanel::default();
        panel.layout(
            Rect::new(10.0, 500.0, 40.0, 530.0),
            Rect::new(0.0, 0.0, 600.0, 600.0),
            1.0,
        );
        assert!(panel.plate.x0 >= 8.0);
    }

    #[test]
    fn choices_build_on_the_current_presentation() {
        assert_eq!(
            StyleControl::Backdrop(None).apply(Some(Beautify::default())),
            None
        );
        let ocean = StyleControl::Backdrop(Some(2)).apply(None).unwrap();
        assert_eq!(
            ocean,
            Beautify {
                backdrop: 2,
                ..Beautify::default()
            }
        );
        let padded = StyleControl::Padding(2).apply(Some(ocean)).unwrap();
        assert_eq!((padded.backdrop, padded.padding), (2, 2));
        assert_eq!(
            StyleControl::Rounding(0)
                .apply(Some(padded))
                .unwrap()
                .rounding,
            0
        );
        assert!(!StyleControl::Shadow.apply(Some(padded)).unwrap().shadow);
        assert!(
            StyleControl::Shadow.apply(None).unwrap().shadow,
            "turning beautify on keeps a shadow"
        );
    }

    #[test]
    fn selection_reflects_the_presentation() {
        let style = Beautify::default();
        assert!(is_selected(StyleControl::Backdrop(None), None));
        assert!(!is_selected(StyleControl::Backdrop(None), Some(style)));
        assert!(is_selected(StyleControl::Backdrop(Some(0)), Some(style)));
        assert!(is_selected(StyleControl::Padding(1), Some(style)));
        assert!(is_selected(StyleControl::Shadow, Some(style)));
        assert!(!is_selected(StyleControl::Shadow, None));
    }

    #[test]
    fn draws_without_panicking_in_every_state() {
        let panel = panel();
        let labels = StyleText {
            padding: "Padding",
            corners: "Corners",
            shadow: "Shadow",
        };
        let mut text = Typesetter::new();
        for current in [None, Some(Beautify::default())] {
            let mut scene = Scene::new();
            panel.draw(
                &mut scene,
                &mut text,
                labels,
                current,
                Some(StyleControl::Padding(0)),
                1.0,
            );
        }
    }
}
