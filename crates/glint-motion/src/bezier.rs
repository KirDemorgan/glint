/// A CSS-style timing curve from (0, 0) to (1, 1) through two control points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CubicBezier {
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
}

impl CubicBezier {
    /// Quick start, long gentle landing; used for fades.
    pub const EASE_OUT: Self = Self::new(0.2, 0.8, 0.2, 1.0);
    /// Overshoots slightly before settling; used for controls that pop in.
    pub const SPRINGY: Self = Self::new(0.32, 1.4, 0.48, 1.0);
    pub const LINEAR: Self = Self::new(0.0, 0.0, 1.0, 1.0);

    #[must_use]
    pub const fn new(x1: f64, y1: f64, x2: f64, y2: f64) -> Self {
        Self { x1, y1, x2, y2 }
    }

    /// Progress at time fraction `t`, clamped to `0.0..=1.0`. May leave that range for curves
    /// that overshoot.
    #[must_use]
    pub fn ease(&self, t: f64) -> f64 {
        if t <= 0.0 {
            return 0.0;
        }
        if t >= 1.0 {
            return 1.0;
        }
        let s = self.solve_x(t);
        sample(self.y1, self.y2, s)
    }

    /// Curve parameter whose x equals `x`: Newton steps with a bisection fallback.
    fn solve_x(&self, x: f64) -> f64 {
        let mut s = x;
        for _ in 0..8 {
            let error = sample(self.x1, self.x2, s) - x;
            if error.abs() < 1e-7 {
                return s;
            }
            let slope = derivative(self.x1, self.x2, s);
            if slope.abs() < 1e-6 {
                break;
            }
            s -= error / slope;
        }
        let (mut low, mut high) = (0.0, 1.0);
        s = x;
        for _ in 0..40 {
            let value = sample(self.x1, self.x2, s);
            if (value - x).abs() < 1e-7 {
                break;
            }
            if value < x {
                low = s;
            } else {
                high = s;
            }
            s = f64::midpoint(low, high);
        }
        s
    }
}

fn sample(p1: f64, p2: f64, s: f64) -> f64 {
    let inv = 1.0 - s;
    3.0 * inv * inv * s * p1 + 3.0 * inv * s * s * p2 + s * s * s
}

fn derivative(p1: f64, p2: f64, s: f64) -> f64 {
    let inv = 1.0 - s;
    3.0 * inv * inv * p1 + 6.0 * inv * s * (p2 - p1) + 3.0 * s * s * (1.0 - p2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints_are_exact_and_out_of_range_time_is_clamped() {
        for curve in [
            CubicBezier::EASE_OUT,
            CubicBezier::SPRINGY,
            CubicBezier::LINEAR,
        ] {
            assert_eq!(curve.ease(-1.0), 0.0);
            assert_eq!(curve.ease(0.0), 0.0);
            assert_eq!(curve.ease(1.0), 1.0);
            assert_eq!(curve.ease(2.0), 1.0);
        }
    }

    #[test]
    fn linear_curve_is_identity() {
        for t in [0.1, 0.25, 0.5, 0.9] {
            assert!((CubicBezier::LINEAR.ease(t) - t).abs() < 1e-6);
        }
    }

    #[test]
    fn ease_out_front_loads_progress() {
        assert!(CubicBezier::EASE_OUT.ease(0.25) > 0.6);
        assert!(CubicBezier::EASE_OUT.ease(0.5) > 0.85);
    }

    #[test]
    fn springy_curve_overshoots_then_lands() {
        let peak = (1..100)
            .map(|i| CubicBezier::SPRINGY.ease(f64::from(i) / 100.0))
            .fold(0.0, f64::max);
        assert!(peak > 1.05, "peak {peak}");
        assert!((CubicBezier::SPRINGY.ease(0.999) - 1.0).abs() < 0.01);
    }

    #[test]
    fn matches_the_css_ease_curve_at_its_midpoint() {
        let ease = CubicBezier::new(0.25, 0.1, 0.25, 1.0);
        assert!((ease.ease(0.5) - 0.8024).abs() < 1e-3);
    }

    #[test]
    fn flat_slopes_fall_back_to_bisection() {
        let curve = CubicBezier::new(0.0, 0.0, 0.0, 1.0);
        let y = curve.ease(0.999_999);
        assert!(y > 0.99);
        let steep = CubicBezier::new(1.0, 0.0, 1.0, 1.0);
        assert!(steep.ease(0.5) < 0.5);
    }
}
