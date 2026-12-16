use std::f64::consts::TAU;
use std::time::Duration;

/// A damped spring described the way designers tune them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spring {
    /// Undamped angular frequency, rad/s.
    omega: f64,
    /// Damping ratio: 1.0 is critical, below that the spring overshoots.
    zeta: f64,
}

impl Spring {
    /// Glides between targets with a hint of overshoot; used for the window highlight.
    pub const SNAPPY: Self = Self::with_response(0.30, 0.80);

    /// `response` is the period of the undamped oscillation in seconds; `damping_fraction` is
    /// 1.0 for no overshoot and lower for more bounce.
    #[must_use]
    pub const fn with_response(response: f64, damping_fraction: f64) -> Self {
        Self {
            omega: TAU / response,
            zeta: damping_fraction,
        }
    }

    /// Exact displacement and velocity after `t` seconds, starting from displacement `x0` and
    /// velocity `v0`. Solving in closed form keeps motion identical at any frame rate.
    fn evolve(self, x0: f64, v0: f64, t: f64) -> (f64, f64) {
        let Self { omega, zeta } = self;
        if zeta < 1.0 {
            let omega_d = omega * (1.0 - zeta * zeta).sqrt();
            let decay = (-zeta * omega * t).exp();
            let (sin, cos) = (omega_d * t).sin_cos();
            let b = (v0 + zeta * omega * x0) / omega_d;
            let x = decay * (x0 * cos + b * sin);
            let v = decay
                * ((b * omega_d - zeta * omega * x0) * cos
                    - (x0 * omega_d + zeta * omega * b) * sin);
            (x, v)
        } else if (zeta - 1.0).abs() < f64::EPSILON {
            let decay = (-omega * t).exp();
            let b = v0 + omega * x0;
            (decay * (x0 + b * t), decay * (b - omega * (x0 + b * t)))
        } else {
            let root = omega * (zeta * zeta - 1.0).sqrt();
            let (r1, r2) = (-zeta * omega + root, -zeta * omega - root);
            let c2 = (v0 - r1 * x0) / (r2 - r1);
            let c1 = x0 - c2;
            let (e1, e2) = ((r1 * t).exp(), (r2 * t).exp());
            (c1 * e1 + c2 * e2, c1 * r1 * e1 + c2 * r2 * e2)
        }
    }
}

/// One animated number following a target.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringValue {
    value: f64,
    velocity: f64,
    target: f64,
}

impl SpringValue {
    /// Distance and speed below which the value snaps to its target and stops.
    pub const REST: f64 = 0.01;

    #[must_use]
    pub fn new(value: f64) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
        }
    }

    #[must_use]
    pub fn value(&self) -> f64 {
        self.value
    }

    #[must_use]
    pub fn target(&self) -> f64 {
        self.target
    }

    pub fn set_target(&mut self, target: f64) {
        self.target = target;
    }

    /// Jumps to `value` with no motion.
    pub fn snap(&mut self, value: f64) {
        *self = Self::new(value);
    }

    #[must_use]
    #[expect(
        clippy::float_cmp,
        reason = "a settled value is snapped exactly onto its target"
    )]
    pub fn is_settled(&self) -> bool {
        self.value == self.target && self.velocity == 0.0
    }

    pub fn advance(&mut self, spring: Spring, elapsed: Duration) {
        if self.is_settled() {
            return;
        }
        let (offset, velocity) = spring.evolve(
            self.value - self.target,
            self.velocity,
            elapsed.as_secs_f64(),
        );
        self.value = self.target + offset;
        self.velocity = velocity;
        if offset.abs() < Self::REST && velocity.abs() < Self::REST * 10.0 {
            self.snap(self.target);
        }
    }
}

/// A rectangle whose edges each follow a spring, so it morphs between frames.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringRect {
    edges: [SpringValue; 4],
}

impl SpringRect {
    #[must_use]
    pub fn new(edges: [f64; 4]) -> Self {
        Self {
            edges: edges.map(SpringValue::new),
        }
    }

    /// Current `[left, top, right, bottom]`.
    #[must_use]
    pub fn edges(&self) -> [f64; 4] {
        self.edges.map(|edge| edge.value())
    }

    #[must_use]
    pub fn target(&self) -> [f64; 4] {
        self.edges.map(|edge| edge.target())
    }

    pub fn set_target(&mut self, edges: [f64; 4]) {
        for (edge, target) in self.edges.iter_mut().zip(edges) {
            edge.set_target(target);
        }
    }

    pub fn snap(&mut self, edges: [f64; 4]) {
        *self = Self::new(edges);
    }

    #[must_use]
    pub fn is_settled(&self) -> bool {
        self.edges.iter().all(SpringValue::is_settled)
    }

    pub fn advance(&mut self, spring: Spring, elapsed: Duration) {
        for edge in &mut self.edges {
            edge.advance(spring, elapsed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: Duration = Duration::from_micros(6_944);

    fn run(value: &mut SpringValue, spring: Spring, frames: u32) -> Vec<f64> {
        (0..frames)
            .map(|_| {
                value.advance(spring, FRAME);
                value.value()
            })
            .collect()
    }

    #[test]
    fn a_value_at_its_target_does_not_move() {
        let mut value = SpringValue::new(5.0);
        assert!(value.is_settled());
        value.advance(Spring::SNAPPY, FRAME);
        assert_eq!(value.value(), 5.0);
    }

    #[test]
    fn snappy_spring_overshoots_a_little_and_settles_within_two_thirds_of_a_second() {
        let mut value = SpringValue::new(0.0);
        value.set_target(100.0);
        let path = run(&mut value, Spring::SNAPPY, 96);
        let peak = path.iter().copied().fold(f64::MIN, f64::max);
        assert!(peak > 100.0 && peak < 106.0, "peak {peak}");
        assert!(value.is_settled());
        assert_eq!(value.value(), 100.0);
    }

    #[test]
    fn critically_damped_and_overdamped_springs_never_overshoot() {
        for damping in [1.0, 1.6] {
            let mut value = SpringValue::new(0.0);
            value.set_target(-50.0);
            let path = run(&mut value, Spring::with_response(0.3, damping), 400);
            assert!(path.iter().all(|&v| v >= -50.0), "damping {damping}");
            assert_eq!(value.value(), -50.0);
        }
    }

    #[test]
    fn critically_damped_spring_reaches_most_of_the_way_quickly() {
        let mut value = SpringValue::new(0.0);
        value.set_target(-50.0);
        let path = run(&mut value, Spring::with_response(0.3, 1.0), 200);
        assert!(path.iter().all(|&v| v >= -50.0));
        assert_eq!(value.value(), -50.0);
    }

    #[test]
    fn motion_does_not_depend_on_frame_rate() {
        let mut fast = SpringValue::new(0.0);
        let mut slow = SpringValue::new(0.0);
        fast.set_target(1.0);
        slow.set_target(1.0);
        for _ in 0..12 {
            fast.advance(Spring::SNAPPY, Duration::from_millis(5));
        }
        slow.advance(Spring::SNAPPY, Duration::from_millis(60));
        assert!((fast.value() - slow.value()).abs() < 1e-9);
    }

    #[test]
    fn retargeting_mid_flight_keeps_momentum() {
        let mut value = SpringValue::new(0.0);
        value.set_target(100.0);
        run(&mut value, Spring::SNAPPY, 10);
        let before = value.value();
        value.set_target(0.0);
        value.advance(Spring::SNAPPY, FRAME);
        assert!(
            value.value() > before,
            "still moving forward right after retarget"
        );
    }

    #[test]
    fn rect_edges_move_together_and_snap() {
        let mut rect = SpringRect::new([0.0, 0.0, 100.0, 100.0]);
        rect.set_target([50.0, 20.0, 300.0, 220.0]);
        assert_eq!(rect.target(), [50.0, 20.0, 300.0, 220.0]);
        assert!(!rect.is_settled());
        rect.advance(Spring::SNAPPY, Duration::from_millis(40));
        let [l, t, r, b] = rect.edges();
        assert!(l > 0.0 && l < 50.0 && t > 0.0 && r > 100.0 && b > 100.0);
        rect.advance(Spring::SNAPPY, Duration::from_secs(2));
        assert!(rect.is_settled());
        rect.snap([1.0, 2.0, 3.0, 4.0]);
        assert_eq!(rect.edges(), [1.0, 2.0, 3.0, 4.0]);
        assert!(rect.is_settled());
    }
}
