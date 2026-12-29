//! Glint's main window, opened from the tray or the Start menu: a capture button, the newest
//! screenshots and every setting on one page, and all screenshots on another.

mod day;
mod gallery;
mod layout;
mod loader;
mod recent;
mod window;

pub use day::DayText;
pub use layout::{Control, Layout, RECENT_COUNT, Row, Switch};
pub use recent::{Recent, latest};
pub use window::{HomeError, HomeEvent, HomeText, HomeWindow};
