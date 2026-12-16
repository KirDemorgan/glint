//! Springs and easing curves for Glint animations.
//!
//! Everything advances by explicit time steps, so animations run at whatever rate the monitor
//! refreshes and stay deterministic under test.

mod bezier;
mod spring;
mod tween;

pub use bezier::CubicBezier;
pub use spring::{Spring, SpringRect, SpringValue};
pub use tween::Tween;
