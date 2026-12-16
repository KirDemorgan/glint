use std::time::Duration;

use crate::CubicBezier;

/// A value easing from one number to another over a fixed time.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tween {
    from: f64,
    to: f64,
    elapsed: Duration,
    duration: Duration,
    curve: CubicBezier,
}

impl Tween {
    /// A tween already resting at `value`.
    #[must_use]
    pub fn resting(value: f64) -> Self {
        Self {
            from: value,
            to: value,
            elapsed: Duration::ZERO,
            duration: Duration::ZERO,
            curve: CubicBezier::LINEAR,
        }
    }

    /// Starts easing from the current value towards `to`. Asking for the target it already heads
    /// to keeps the animation running undisturbed.
    #[expect(
        clippy::float_cmp,
        reason = "only an identical target is a repeat request"
    )]
    pub fn animate_to(&mut self, to: f64, duration: Duration, curve: CubicBezier) {
        if to == self.to {
            return;
        }
        *self = Self {
            from: self.value(),
            to,
            elapsed: Duration::ZERO,
            duration,
            curve,
        };
    }

    #[must_use]
    pub fn value(&self) -> f64 {
        if self.is_finished() {
            return self.to;
        }
        let t = self.elapsed.as_secs_f64() / self.duration.as_secs_f64();
        self.from + (self.to - self.from) * self.curve.ease(t)
    }

    #[must_use]
    pub fn target(&self) -> f64 {
        self.to
    }

    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.elapsed >= self.duration
    }

    pub fn advance(&mut self, elapsed: Duration) {
        self.elapsed = (self.elapsed + elapsed).min(self.duration);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FADE: Duration = Duration::from_millis(150);

    #[test]
    fn resting_tween_is_finished_at_its_value() {
        let tween = Tween::resting(1.0);
        assert!(tween.is_finished());
        assert_eq!(tween.value(), 1.0);
        assert_eq!(tween.target(), 1.0);
    }

    #[test]
    fn eases_to_the_target_over_its_duration() {
        let mut tween = Tween::resting(1.0);
        tween.animate_to(0.0, FADE, CubicBezier::LINEAR);
        assert_eq!(tween.value(), 1.0);
        tween.advance(Duration::from_millis(75));
        assert!((tween.value() - 0.5).abs() < 1e-6);
        tween.advance(Duration::from_millis(500));
        assert!(tween.is_finished());
        assert_eq!(tween.value(), 0.0);
    }

    #[test]
    fn reversing_mid_way_starts_from_where_it_is() {
        let mut tween = Tween::resting(1.0);
        tween.animate_to(0.0, FADE, CubicBezier::LINEAR);
        tween.advance(Duration::from_millis(30));
        let midway = tween.value();
        tween.animate_to(1.0, FADE, CubicBezier::LINEAR);
        assert!((tween.value() - midway).abs() < 1e-9);
        tween.advance(FADE);
        assert_eq!(tween.value(), 1.0);
    }

    #[test]
    fn repeating_the_same_target_does_not_restart() {
        let mut tween = Tween::resting(0.0);
        tween.animate_to(1.0, FADE, CubicBezier::EASE_OUT);
        tween.advance(Duration::from_millis(100));
        let progress = tween.value();
        tween.animate_to(1.0, FADE, CubicBezier::EASE_OUT);
        assert_eq!(tween.value(), progress);
    }
}
