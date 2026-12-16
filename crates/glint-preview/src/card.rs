use std::time::Duration;

use glint_render::{CardLayout, CardPart};

use crate::motion::CardMotion;

/// Share of the card's width it travels while sliding in and out.
const SLIDE_SHARE: f64 = 0.45;

/// Pointer activity over the card's window, in window-local physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PointerInput {
    Moved { x: f64, y: f64 },
    Left,
    Pressed { x: f64, y: f64 },
    Released { x: f64, y: f64 },
}

/// What a click on the card asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardAction {
    Open,
    Close,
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
    pressed: Option<CardPart>,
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
        if self.motion.is_leaving() {
            return None;
        }
        match input {
            PointerInput::Moved { x, y } => {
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
                self.pressed = self.layout.hit(x, y);
                None
            }
            PointerInput::Released { x, y } => {
                let pressed = self.pressed.take()?;
                if self.layout.hit(x, y) != Some(pressed) {
                    return None;
                }
                self.dismiss();
                Some(match pressed {
                    CardPart::Card => CardAction::Open,
                    CardPart::Close => CardAction::Close,
                })
            }
        }
    }

    pub fn dismiss(&mut self) {
        self.hovered = None;
        self.pressed = None;
        self.motion.dismiss();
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
            opacity: (self.motion.opacity() * 255.0).round() as u8,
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
    fn a_click_on_the_card_opens_it_and_a_click_on_the_cross_closes_it() {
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
