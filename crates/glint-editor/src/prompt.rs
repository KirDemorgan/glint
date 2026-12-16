use glint_motion::{CubicBezier, Tween};
use glint_render::{FontWeight, TextStyle, Typesetter};
use std::time::Duration;
use vello::Scene;
use vello::kurbo::{Affine, Point, Rect, RoundedRect, Stroke};
use vello::peniko::{Color, Fill};

const WIDTH: f64 = 380.0;
const PADDING: f64 = 22.0;
const RADIUS: f64 = 14.0;
const BUTTON_HEIGHT: f64 = 34.0;
const BUTTON_GAP: f64 = 8.0;
const BUTTON_PADDING: f64 = 16.0;
const BUTTON_MIN: f64 = 96.0;
const APPEAR: Duration = Duration::from_millis(170);

const BACKDROP: Color = Color::from_rgba8(0, 0, 0, 120);
const CARD: Color = Color::from_rgba8(40, 40, 44, 250);
const EDGE: Color = Color::from_rgba8(255, 255, 255, 26);
const SHADOW: Color = Color::from_rgba8(0, 0, 0, 140);
const BODY: Color = Color::from_rgba8(235, 235, 240, 170);
const BUTTON: Color = Color::from_rgba8(255, 255, 255, 20);
const BUTTON_HOVER: Color = Color::from_rgba8(255, 255, 255, 36);
const ACCENT: Color = Color::from_rgb8(10, 132, 255);
const ACCENT_HOVER: Color = Color::from_rgb8(44, 151, 255);

/// What the user answered when asked about unsaved changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Save,
    Discard,
    Cancel,
}

/// The words of the question.
#[derive(Debug, Clone, Copy)]
pub struct PromptText {
    pub title: &'static str,
    pub body: &'static str,
    pub save: &'static str,
    pub discard: &'static str,
    pub cancel: &'static str,
}

/// The "save changes?" sheet drawn inside the editor, fading and settling in.
#[derive(Debug, Clone)]
pub struct Prompt {
    text: PromptText,
    appear: Tween,
    buttons: Vec<(Choice, Rect)>,
    hovered: Option<Choice>,
    pressed: Option<Choice>,
}

impl Prompt {
    #[must_use]
    pub fn new(text: PromptText) -> Self {
        let mut appear = Tween::resting(0.0);
        appear.animate_to(1.0, APPEAR, CubicBezier::EASE_OUT);
        Self {
            text,
            appear,
            buttons: Vec::new(),
            hovered: None,
            pressed: None,
        }
    }

    pub fn advance(&mut self, elapsed: Duration) {
        self.appear.advance(elapsed);
    }

    #[must_use]
    pub fn is_animating(&self) -> bool {
        !self.appear.is_finished()
    }

    /// The button under `point`, as last drawn.
    #[must_use]
    pub fn hit(&self, point: Point) -> Option<Choice> {
        self.buttons
            .iter()
            .find(|(_, rect)| rect.contains(point))
            .map(|(choice, _)| *choice)
    }

    /// Tracks the pointer; returns whether the highlight changed.
    pub fn pointer_moved(&mut self, point: Point) -> bool {
        let hovered = self.hit(point);
        std::mem::replace(&mut self.hovered, hovered) != hovered
    }

    pub fn pointer_down(&mut self, point: Point) {
        self.pressed = self.hit(point);
    }

    /// A click completes on the button it started on.
    pub fn pointer_up(&mut self, point: Point) -> Option<Choice> {
        let pressed = self.pressed.take()?;
        (self.hit(point) == Some(pressed)).then_some(pressed)
    }

    /// Lays out and draws the sheet over a `size` window at display `scale`.
    pub fn draw(&mut self, scene: &mut Scene, text: &mut Typesetter, size: (f64, f64), scale: f64) {
        let s = scale;
        #[expect(clippy::cast_possible_truncation, reason = "an opacity")]
        let shown = self.appear.value() as f32;
        let window = Rect::new(0.0, 0.0, size.0, size.1);
        scene.fill(
            Fill::NonZero,
            Affine::IDENTITY,
            BACKDROP.multiply_alpha(shown),
            None,
            &window,
        );

        let style = |size: f32, weight| TextStyle {
            size,
            weight,
            tabular: false,
        };
        let title = text.line(self.text.title, style(16.0, FontWeight::SEMI_BOLD), s);
        let body = text.line(self.text.body, style(13.0, FontWeight::NORMAL), s);
        let labels = [
            (Choice::Discard, self.text.discard),
            (Choice::Cancel, self.text.cancel),
            (Choice::Save, self.text.save),
        ]
        .map(|(choice, label)| (choice, text.line(label, style(13.0, FontWeight::MEDIUM), s)));

        let widest = labels
            .iter()
            .map(|(_, label)| label.size().width)
            .fold(0.0, f64::max);
        let button_width = (widest + BUTTON_PADDING * 2.0 * s).max(BUTTON_MIN * s);
        let row = button_width * 3.0 + BUTTON_GAP * 2.0 * s;
        let width = (WIDTH * s)
            .max(row + PADDING * 2.0 * s)
            .max(body.size().width + PADDING * 2.0 * s)
            .round();
        let height = (PADDING * s * 2.0
            + title.size().height
            + 6.0 * s
            + body.size().height
            + 22.0 * s
            + BUTTON_HEIGHT * s)
            .round();
        let rise = (f64::from(1.0 - shown) * 10.0 * s).round();
        let card = Rect::from_origin_size(
            (
                ((size.0 - width) / 2.0).round(),
                ((size.1 - height) / 2.0).round() + rise,
            ),
            (width, height),
        );
        let shape = RoundedRect::from_rect(card, RADIUS * s);
        scene.draw_blurred_rounded_rect(
            Affine::translate((0.0, 10.0 * s)),
            card,
            SHADOW.multiply_alpha(shown),
            RADIUS * s,
            24.0 * s,
        );
        scene.fill(
            Fill::NonZero,
            Affine::IDENTITY,
            CARD.multiply_alpha(shown),
            None,
            &shape,
        );
        scene.stroke(
            &Stroke::new(s),
            Affine::IDENTITY,
            EDGE.multiply_alpha(shown),
            None,
            &shape,
        );

        let middle = card.center().x;
        let mut y = card.y0 + PADDING * s;
        let centred = |line_width: f64| (middle - line_width / 2.0).round();
        title.draw(
            scene,
            Point::new(centred(title.size().width), y),
            Color::WHITE.multiply_alpha(shown),
        );
        y += title.size().height + 6.0 * s;
        body.draw(
            scene,
            Point::new(centred(body.size().width), y),
            BODY.multiply_alpha(shown),
        );

        self.draw_buttons(scene, &labels, card, s, shown);
    }

    fn draw_buttons(
        &mut self,
        scene: &mut Scene,
        labels: &[(Choice, glint_render::Line); 3],
        card: Rect,
        s: f64,
        shown: f32,
    ) {
        let width = card.width();
        self.buttons.clear();
        let inner = width - PADDING * 2.0 * s;
        let equal = ((inner - BUTTON_GAP * 2.0 * s) / 3.0).floor();
        let top = (card.y1 - PADDING * s - BUTTON_HEIGHT * s).round();
        let mut left = card.x0 + PADDING * s;
        for (choice, label) in labels {
            let rect = Rect::new(left, top, left + equal, top + (BUTTON_HEIGHT * s).round());
            let hovered = self.hovered == Some(*choice);
            let fill = match (choice, hovered) {
                (Choice::Save, false) => ACCENT,
                (Choice::Save, true) => ACCENT_HOVER,
                (_, false) => BUTTON,
                (_, true) => BUTTON_HOVER,
            };
            let pill = RoundedRect::from_rect(rect, 8.0 * s);
            scene.fill(
                Fill::NonZero,
                Affine::IDENTITY,
                fill.multiply_alpha(shown),
                None,
                &pill,
            );
            let extent = label.size();
            let origin = Point::new(
                (rect.center().x - extent.width / 2.0).round(),
                (rect.center().y - extent.height / 2.0).round(),
            );
            label.draw(scene, origin, Color::WHITE.multiply_alpha(shown));
            self.buttons.push((*choice, rect));
            left = rect.x1 + BUTTON_GAP * s;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: PromptText = PromptText {
        title: "Save changes?",
        body: "Your edits are not saved yet.",
        save: "Save",
        discard: "Don't save",
        cancel: "Cancel",
    };

    fn drawn() -> Prompt {
        let mut prompt = Prompt::new(TEXT);
        prompt.advance(APPEAR);
        let mut scene = Scene::new();
        prompt.draw(&mut scene, &mut Typesetter::new(), (1200.0, 800.0), 1.0);
        prompt
    }

    fn center(prompt: &Prompt, choice: Choice) -> Point {
        prompt
            .buttons
            .iter()
            .find(|(c, _)| *c == choice)
            .map(|(_, rect)| rect.center())
            .unwrap()
    }

    #[test]
    fn buttons_sit_in_a_row_with_save_on_the_right() {
        let prompt = drawn();
        let save = center(&prompt, Choice::Save);
        let cancel = center(&prompt, Choice::Cancel);
        let discard = center(&prompt, Choice::Discard);
        assert!(discard.x < cancel.x && cancel.x < save.x);
        assert_eq!(save.y, cancel.y);
        assert!((save.x - 600.0).abs() < 200.0 && (save.y - 400.0).abs() < 100.0);
        assert!(!prompt.is_animating());
    }

    #[test]
    fn buttons_share_the_width_evenly_and_the_row_is_centred() {
        let prompt = drawn();
        let widths: Vec<f64> = prompt
            .buttons
            .iter()
            .map(|(_, rect)| rect.width())
            .collect();
        assert!(
            widths
                .windows(2)
                .all(|pair| (pair[0] - pair[1]).abs() < 1e-9),
            "{widths:?}"
        );
        let row_left = prompt.buttons[0].1.x0;
        let row_right = prompt.buttons[2].1.x1;
        assert!((f64::midpoint(row_left, row_right) - 600.0).abs() <= 1.0);
        for (_, rect) in &prompt.buttons {
            assert_eq!(rect.x0, rect.x0.round());
            assert_eq!(rect.y0, rect.y0.round());
        }
    }

    #[test]
    fn a_click_chooses_only_where_it_started() {
        let mut prompt = drawn();
        let save = center(&prompt, Choice::Save);
        let cancel = center(&prompt, Choice::Cancel);
        assert!(prompt.pointer_moved(save));
        assert!(!prompt.pointer_moved(save));
        prompt.pointer_down(save);
        assert_eq!(prompt.pointer_up(cancel), None);
        prompt.pointer_down(cancel);
        assert_eq!(prompt.pointer_up(cancel), Some(Choice::Cancel));
        assert_eq!(prompt.pointer_up(cancel), None);
        assert_eq!(prompt.hit(Point::new(5.0, 5.0)), None);
    }

    #[test]
    fn appears_over_a_short_animation() {
        let mut prompt = Prompt::new(TEXT);
        assert!(prompt.is_animating());
        prompt.advance(Duration::from_millis(80));
        assert!(prompt.is_animating());
        prompt.advance(Duration::from_millis(200));
        assert!(!prompt.is_animating());
    }
}
