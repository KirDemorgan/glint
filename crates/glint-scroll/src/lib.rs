//! Scrolling captures: Glint scrolls a page and joins what it shows into one tall image.

mod hold;
mod panel;
mod recorder;
mod session;
mod shift;
mod stitch;
mod target;

pub use hold::Hold;
pub use panel::{PanelLayout, ScrollText};
pub use recorder::{Page, Recorder, Status};
pub use session::{Outcome, record};
pub use stitch::{Step, Stitcher};
pub use target::Target;

#[derive(Debug, thiserror::Error)]
pub enum ScrollError {
    #[error(transparent)]
    Capture(#[from] glint_capture::CaptureError),
    #[error(transparent)]
    Render(#[from] glint_render::RenderError),
    #[error(transparent)]
    Float(#[from] glint_float::FloatError),
}

pub type Result<T> = std::result::Result<T, ScrollError>;
