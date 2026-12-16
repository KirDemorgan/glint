use std::time::Duration;

use glint_motion::{CubicBezier, Spring, SpringRect, Tween};
use glint_platform::Rect;

use crate::Highlight;

const FADE: Duration = Duration::from_millis(120);

/// What the overlay draws on this frame, in global physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Shown {
    None,
    Window { edges: [f64; 4], opacity: f64 },
    Region(Rect),
}

/// Animates the window highlight: it glides between windows on a spring and fades in and out
/// when the pointer enters or leaves them. A dragged region follows the pointer exactly.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HighlightMotion {
    frame: SpringRect,
    opacity: Tween,
    region: Option<Rect>,
}

impl HighlightMotion {
    /// Starts at rest on `highlight`, so the first frame already shows it.
    pub(crate) fn new(highlight: Highlight) -> Self {
        let mut motion = Self {
            frame: SpringRect::new([0.0; 4]),
            opacity: Tween::resting(0.0),
            region: None,
        };
        match highlight {
            Highlight::None => {}
            Highlight::Window(frame) => {
                motion.frame.snap(edges(frame));
                motion.opacity = Tween::resting(1.0);
            }
            Highlight::Region(region) => motion.region = Some(region),
        }
        motion
    }

    pub(crate) fn retarget(&mut self, highlight: Highlight) {
        match highlight {
            Highlight::None => {
                self.region = None;
                self.opacity.animate_to(0.0, FADE, CubicBezier::EASE_OUT);
            }
            Highlight::Window(frame) => {
                self.region = None;
                if self.opacity.value() <= 0.0 {
                    self.frame.snap(edges(frame));
                } else {
                    self.frame.set_target(edges(frame));
                }
                self.opacity.animate_to(1.0, FADE, CubicBezier::EASE_OUT);
            }
            Highlight::Region(region) => {
                self.region = Some(region);
                self.opacity = Tween::resting(0.0);
            }
        }
    }

    pub(crate) fn advance(&mut self, elapsed: Duration) {
        self.frame.advance(Spring::SNAPPY, elapsed);
        self.opacity.advance(elapsed);
    }

    pub(crate) fn is_animating(&self) -> bool {
        self.region.is_none() && !(self.frame.is_settled() && self.opacity.is_finished())
    }

    pub(crate) fn shown(&self) -> Shown {
        if let Some(region) = self.region {
            return Shown::Region(region);
        }
        let opacity = self.opacity.value();
        if opacity > 0.0 {
            Shown::Window {
                edges: self.frame.edges(),
                opacity,
            }
        } else {
            Shown::None
        }
    }
}

fn edges(rect: Rect) -> [f64; 4] {
    [rect.left, rect.top, rect.right, rect.bottom].map(f64::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Rect = Rect::new(0, 0, 400, 300);
    const B: Rect = Rect::new(800, 100, 1600, 900);

    fn settle(motion: &mut HighlightMotion) {
        for _ in 0..200 {
            motion.advance(Duration::from_millis(5));
        }
    }

    #[test]
    fn starts_at_rest_on_the_initial_highlight() {
        let motion = HighlightMotion::new(Highlight::Window(A));
        assert!(!motion.is_animating());
        assert_eq!(
            motion.shown(),
            Shown::Window {
                edges: edges(A),
                opacity: 1.0
            }
        );
        assert_eq!(HighlightMotion::new(Highlight::None).shown(), Shown::None);
        assert_eq!(
            HighlightMotion::new(Highlight::Region(B)).shown(),
            Shown::Region(B)
        );
    }

    #[test]
    fn glides_from_one_window_to_the_next() {
        let mut motion = HighlightMotion::new(Highlight::Window(A));
        motion.retarget(Highlight::Window(B));
        assert!(motion.is_animating());
        motion.advance(Duration::from_millis(50));
        let Shown::Window {
            edges: [left, ..], ..
        } = motion.shown()
        else {
            panic!("highlight stays visible while moving");
        };
        assert!(left > 0.0 && left < 800.0, "left {left}");
        settle(&mut motion);
        assert!(!motion.is_animating());
        assert_eq!(
            motion.shown(),
            Shown::Window {
                edges: edges(B),
                opacity: 1.0
            }
        );
    }

    #[test]
    fn fades_out_in_place_and_reappears_on_the_new_window_without_sliding() {
        let mut motion = HighlightMotion::new(Highlight::Window(A));
        motion.retarget(Highlight::None);
        motion.advance(Duration::from_millis(30));
        let Shown::Window { edges: e, opacity } = motion.shown() else {
            panic!("still fading");
        };
        assert_eq!(e, edges(A));
        assert!(opacity > 0.0 && opacity < 1.0);
        settle(&mut motion);
        assert_eq!(motion.shown(), Shown::None);

        motion.retarget(Highlight::Window(B));
        motion.advance(Duration::from_millis(1));
        let Shown::Window { edges: e, .. } = motion.shown() else {
            panic!("fading in");
        };
        assert_eq!(e, edges(B));
    }

    #[test]
    fn a_region_replaces_the_window_immediately_and_never_animates() {
        let mut motion = HighlightMotion::new(Highlight::Window(A));
        motion.retarget(Highlight::Region(B));
        assert!(!motion.is_animating());
        assert_eq!(motion.shown(), Shown::Region(B));
        motion.retarget(Highlight::Window(A));
        motion.advance(Duration::from_millis(1));
        let Shown::Window { edges: e, .. } = motion.shown() else {
            panic!("window highlight is back");
        };
        assert_eq!(e, edges(A), "no slide from the old region");
    }
}
