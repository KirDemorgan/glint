use std::time::Duration;

use glint_motion::{CubicBezier, Spring, SpringValue, Tween};

/// How long the card stays when nobody touches it.
pub const LIFETIME: Duration = Duration::from_secs(6);
/// How long the card stays after the pointer leaves it.
const LINGER: Duration = Duration::from_millis(2500);
const FADE_IN: Duration = Duration::from_millis(180);
const FADE_OUT: Duration = Duration::from_millis(220);

/// The card sliding in from the right, waiting, and sliding back out.
#[derive(Debug, Clone)]
pub struct CardMotion {
    slide: SpringValue,
    opacity: Tween,
    distance: f64,
    remaining: Duration,
    hovered: bool,
    leaving: bool,
}

impl CardMotion {
    /// Starts the entrance; the card begins `distance` pixels right of where it rests.
    #[must_use]
    pub fn enter(distance: f64) -> Self {
        let mut slide = SpringValue::new(distance);
        slide.set_target(0.0);
        let mut opacity = Tween::resting(0.0);
        opacity.animate_to(1.0, FADE_IN, CubicBezier::EASE_OUT);
        Self {
            slide,
            opacity,
            distance,
            remaining: LIFETIME,
            hovered: false,
            leaving: false,
        }
    }

    /// The pointer moved onto or off the card. Hovering holds the card in place.
    pub fn set_hovered(&mut self, hovered: bool) {
        if self.hovered && !hovered {
            self.remaining = self.remaining.max(LINGER);
        }
        self.hovered = hovered;
    }

    /// Starts sliding the card out.
    pub fn dismiss(&mut self) {
        if self.leaving {
            return;
        }
        self.leaving = true;
        self.slide.set_target(self.distance);
        self.opacity
            .animate_to(0.0, FADE_OUT, CubicBezier::EASE_OUT);
    }

    /// Gives the card at least a short while longer before it leaves on its own.
    pub fn linger(&mut self) {
        self.remaining = self.remaining.max(LINGER);
    }

    /// Hides the card at once, as when its file was dropped somewhere.
    pub fn vanish(&mut self) {
        self.leaving = true;
        self.slide.snap(self.distance);
        self.opacity = Tween::resting(0.0);
    }

    pub fn advance(&mut self, elapsed: Duration) {
        self.slide.advance(Spring::SNAPPY, elapsed);
        self.opacity.advance(elapsed);
        if !self.leaving && !self.hovered {
            self.remaining = self.remaining.saturating_sub(elapsed);
            if self.remaining.is_zero() {
                self.dismiss();
            }
        }
    }

    /// Horizontal offset from the resting position, in pixels.
    #[must_use]
    pub fn offset(&self) -> f64 {
        self.slide.value()
    }

    #[must_use]
    pub fn opacity(&self) -> f64 {
        self.opacity.value().clamp(0.0, 1.0)
    }

    #[must_use]
    pub fn is_leaving(&self) -> bool {
        self.leaving
    }

    /// The card has faded out completely and its window can go.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.leaving && self.opacity.is_finished()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_millis(16);

    fn run(motion: &mut CardMotion, duration: Duration) {
        let mut elapsed = Duration::ZERO;
        while elapsed < duration {
            motion.advance(FRAME);
            elapsed += FRAME;
        }
    }

    #[test]
    fn slides_in_and_fades_up() {
        let mut motion = CardMotion::enter(120.0);
        assert_eq!(motion.offset(), 120.0);
        assert_eq!(motion.opacity(), 0.0);
        run(&mut motion, Duration::from_millis(600));
        assert!(motion.offset().abs() < 1.0, "{}", motion.offset());
        assert_eq!(motion.opacity(), 1.0);
        assert!(!motion.is_leaving());
    }

    #[test]
    fn leaves_by_itself_after_its_lifetime() {
        let mut motion = CardMotion::enter(120.0);
        run(
            &mut motion,
            LIFETIME.saturating_sub(Duration::from_millis(100)),
        );
        assert!(!motion.is_leaving());
        run(&mut motion, Duration::from_millis(200));
        assert!(motion.is_leaving());
        run(&mut motion, Duration::from_millis(300));
        assert!(motion.is_finished());
        assert_eq!(motion.opacity(), 0.0);
    }

    #[test]
    fn hovering_holds_the_card_and_leaving_it_gives_a_grace_period() {
        let mut motion = CardMotion::enter(120.0);
        run(
            &mut motion,
            LIFETIME.saturating_sub(Duration::from_millis(500)),
        );
        motion.set_hovered(true);
        run(&mut motion, Duration::from_secs(30));
        assert!(!motion.is_leaving(), "a hovered card never times out");
        motion.set_hovered(false);
        run(
            &mut motion,
            LINGER.saturating_sub(Duration::from_millis(100)),
        );
        assert!(!motion.is_leaving());
        run(&mut motion, Duration::from_millis(200));
        assert!(motion.is_leaving());
    }

    #[test]
    fn vanishing_ends_at_once_and_lingering_extends_a_short_lifetime() {
        let mut motion = CardMotion::enter(80.0);
        run(
            &mut motion,
            LIFETIME.saturating_sub(Duration::from_millis(200)),
        );
        motion.linger();
        run(&mut motion, Duration::from_secs(2));
        assert!(!motion.is_leaving());
        motion.vanish();
        assert!(motion.is_finished());
        assert_eq!(motion.opacity(), 0.0);
    }

    #[test]
    fn dismissing_twice_does_not_restart_the_exit() {
        let mut motion = CardMotion::enter(80.0);
        run(&mut motion, Duration::from_millis(500));
        motion.dismiss();
        run(&mut motion, Duration::from_millis(100));
        let halfway = motion.opacity();
        motion.dismiss();
        assert_eq!(motion.opacity(), halfway);
        run(&mut motion, Duration::from_millis(200));
        assert!(motion.is_finished());
        assert!(
            motion.offset() > 40.0,
            "slides back out, {}",
            motion.offset()
        );
    }
}
