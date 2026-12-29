use std::time::Duration;

use glint_render::{CardLayout, CardPart};

use crate::motion::CardMotion;

/// Share of the card's width it travels while sliding in and out.
const SLIDE_SHARE: f64 = 0.45;
/// How far a pressed pointer moves, in logical pixels, before the press becomes a drag.
const DRAG_DISTANCE: f64 = 4.0;

/// Pointer activity over the card's window, in window-local physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PointerInput {
    Moved { x: f64, y: f64 },
    Left,
    Pressed { x: f64, y: f64 },
    Released { x: f64, y: f64 },
}

/// What the pointer asked of the card.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CardAction {
    Open,
    Close,
    /// Keep the capture on the screen.
    Pin,
    /// Start dragging the file, held at this window-local point.
    Drag {
        x: f64,
        y: f64,
    },
}

/// How the card looks in one frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CardFrame {
    /// Pixels right of the resting position.
    pub offset: i32,
    pub opacity: u8,
    pub hovered: bool,
}

/// The card's behaviour without its window: hover, clicks and motion.
#[derive(Debug, Clone)]
pub struct CardState {
    layout: CardLayout,
    motion: CardMotion,
    hovered: Option<CardPart>,
    pressed: Option<(CardPart, f64, f64)>,
    dragging: bool,
}

impl CardState {
    #[must_use]
    pub fn new(layout: CardLayout) -> Self {
        let distance = (layout.card.width() * SLIDE_SHARE).round();
        Self {
            layout,
            motion: CardMotion::enter(distance),
            hovered: None,
            pressed: None,
            dragging: false,
        }
    }

    #[must_use]
    pub fn layout(&self) -> &CardLayout {
        &self.layout
    }

    /// The part under the pointer, while the card still takes input.
    #[must_use]
    pub fn hovered(&self) -> Option<CardPart> {
        self.hovered
    }

    pub fn pointer(&mut self, input: PointerInput) -> Option<CardAction> {
        if self.motion.is_leaving() || self.dragging {
            return None;
        }
        match input {
            PointerInput::Moved { x, y } => {
                if let Some((CardPart::Card, from_x, from_y)) = self.pressed
                    && (x - from_x).hypot(y - from_y) > DRAG_DISTANCE * self.layout.scale
                {
                    self.pressed = None;
                    self.hovered = None;
                    self.dragging = true;
                    return Some(CardAction::Drag {
                        x: from_x,
                        y: from_y,
                    });
                }
                self.hovered = self.layout.hit(x, y);
                self.motion.set_hovered(self.hovered.is_some());
                None
            }
            PointerInput::Left => {
                self.hovered = None;
                self.pressed = None;
                self.motion.set_hovered(false);
                None
            }
            PointerInput::Pressed { x, y } => {
                self.pressed = self.layout.hit(x, y).map(|part| (part, x, y));
                None
            }
            PointerInput::Released { x, y } => {
                let (pressed, _, _) = self.pressed.take()?;
                if self.layout.hit(x, y) != Some(pressed) {
                    return None;
                }
                self.dismiss();
                Some(match pressed {
                    CardPart::Card => CardAction::Open,
                    CardPart::Close => CardAction::Close,
                    CardPart::Pin => CardAction::Pin,
                })
            }
        }
    }

    pub fn dismiss(&mut self) {
        self.hovered = None;
        self.pressed = None;
        self.motion.dismiss();
    }

    /// The drag the card started is over; a dropped file takes the card with it.
    pub fn drag_finished(&mut self, dropped: bool) {
        self.dragging = false;
        if dropped {
            self.motion.vanish();
        } else {
            self.motion.linger();
        }
    }

    pub fn advance(&mut self, elapsed: Duration) {
        self.motion.advance(elapsed);
    }

    #[must_use]
    pub fn frame(&self) -> CardFrame {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "offset is a few hundred pixels, opacity is clamped to 0..=1"
        )]
        CardFrame {
            offset: self.motion.offset().round() as i32,
            opacity: if self.dragging {
                0
            } else {
                (self.motion.opacity() * 255.0).round() as u8
            },
            hovered: self.hovered.is_some(),
        }
    }

    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.motion.is_finished()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settled() -> CardState {
        let mut state = CardState::new(CardLayout::new(1600, 900, 1.0));
        state.advance(Duration::from_secs(1));
        state
    }

    fn middle(state: &CardState) -> (f64, f64) {
        let center = state.layout().card.center();
        (center.x, center.y)
    }

    #[test]
    fn enters_from_the_right_and_comes_to_rest_fully_opaque() {
        let mut state = CardState::new(CardLayout::new(1600, 900, 1.0));
        let first = state.frame();
        assert_eq!(first.offset, 108, "45% of a 240 px card");
        assert_eq!(first.opacity, 0);
        state.advance(Duration::from_secs(1));
        assert_eq!(
            state.frame(),
            CardFrame {
                offset: 0,
                opacity: 255,
                hovered: false
            }
        );
    }

    #[test]
    fn a_click_on_the_card_opens_it_and_its_buttons_close_and_pin_it() {
        let mut state = settled();
        let (x, y) = middle(&state);
        state.pointer(PointerInput::Moved { x, y });
        assert!(state.frame().hovered);
        assert_eq!(state.pointer(PointerInput::Pressed { x, y }), None);
        assert_eq!(
            state.pointer(PointerInput::Released { x, y }),
            Some(CardAction::Open)
        );
        assert!(
            !state.frame().hovered,
            "the card stops reacting once it leaves"
        );

        let mut state = settled();
        let close = state.layout().close.center();
        state.pointer(PointerInput::Pressed {
            x: close.x,
            y: close.y,
        });
        assert_eq!(
            state.pointer(PointerInput::Released {
                x: close.x,
                y: close.y
            }),
            Some(CardAction::Close)
        );
        let mut pinned = settled();
        let pin = pinned.layout().pin.center();
        let (x, y) = (pin.x, pin.y);
        pinned.pointer(PointerInput::Pressed { x, y });
        assert_eq!(
            pinned.pointer(PointerInput::Released { x, y }),
            Some(CardAction::Pin)
        );
        state.advance(Duration::from_secs(1));
        assert!(state.is_finished());
    }

    #[test]
    fn a_press_released_elsewhere_does_nothing() {
        let mut state = settled();
        let (x, y) = middle(&state);
        let close = state.layout().close.center();
        state.pointer(PointerInput::Pressed { x, y });
        assert_eq!(
            state.pointer(PointerInput::Released {
                x: close.x,
                y: close.y
            }),
            None
        );
        assert_eq!(
            state.pointer(PointerInput::Released { x, y }),
            None,
            "no press"
        );
        state.pointer(PointerInput::Pressed { x, y });
        state.pointer(PointerInput::Left);
        assert_eq!(state.pointer(PointerInput::Released { x, y }), None);
    }

    #[test]
    fn pulling_the_card_starts_a_drag_that_hides_it_until_it_ends() {
        let mut state = settled();
        let (x, y) = middle(&state);
        state.pointer(PointerInput::Pressed { x, y });
        assert_eq!(
            state.pointer(PointerInput::Moved { x: x + 3.0, y }),
            None,
            "a jitter"
        );
        assert_eq!(
            state.pointer(PointerInput::Moved {
                x: x + 9.0,
                y: y + 2.0
            }),
            Some(CardAction::Drag { x, y })
        );
        assert_eq!(state.frame().opacity, 0);
        assert_eq!(state.pointer(PointerInput::Released { x, y }), None);

        state.drag_finished(false);
        assert_eq!(state.frame().opacity, 255, "back after a cancelled drag");
        state.advance(Duration::from_secs(2));
        assert!(!state.is_finished(), "and stays a little longer");

        let mut dropped = settled();
        dropped.pointer(PointerInput::Pressed { x, y });
        dropped.pointer(PointerInput::Moved { x, y: y - 20.0 });
        dropped.drag_finished(true);
        assert!(dropped.is_finished());
    }

    #[test]
    fn the_close_button_cannot_be_dragged() {
        let mut state = settled();
        let close = state.layout().close.center();
        state.pointer(PointerInput::Pressed {
            x: close.x,
            y: close.y,
        });
        assert_eq!(
            state.pointer(PointerInput::Moved {
                x: close.x + 30.0,
                y: close.y + 30.0
            }),
            None
        );
    }

    #[test]
    fn hovering_the_shadow_is_not_hovering_the_card() {
        let mut state = settled();
        state.pointer(PointerInput::Moved { x: 2.0, y: 2.0 });
        assert!(!state.frame().hovered);
        state.advance(crate::LIFETIME);
        assert!(state.motion.is_leaving());
    }

    #[test]
    fn hovering_keeps_the_card_until_the_pointer_leaves() {
        let mut state = settled();
        let (x, y) = middle(&state);
        state.pointer(PointerInput::Moved { x, y });
        assert_eq!(state.hovered(), Some(CardPart::Card));
        state.advance(Duration::from_secs(20));
        assert!(!state.is_finished());
        state.pointer(PointerInput::Left);
        state.advance(Duration::from_secs(4));
        assert!(
            !state.motion.is_leaving(),
            "the lifetime left before hovering still counts"
        );
        state.advance(Duration::from_secs(1));
        assert!(state.motion.is_leaving());
        state.advance(Duration::from_secs(1));
        assert!(state.is_finished());
    }
}
