//! The screenshot editor: annotations drawn over a capture, with undo, and how pointer and
//! keyboard input edits them.

mod beautify;
mod document;
mod editor;
mod handles;
mod history;
mod paint;
mod picture;
mod prompt;
mod style_panel;
mod toolbar;
mod view;
mod window;

pub use beautify::{BACKDROPS, Backdrop, Beautify, PADDINGS, ROUNDINGS};
pub use document::{
    Annotation, AnnotationId, Contents, Document, PALETTE, Shape, Style, WEIGHTS, arrow_curve,
    arrow_middle,
};
pub use editor::{Editor, Modifiers, Tool};
pub use handles::{Handle, reshape};
pub use history::History;
pub use paint::{Overlay, Painter};
pub use prompt::{Choice, Prompt, PromptText};
pub use style_panel::{StyleControl, StylePanel, StyleText};
pub use toolbar::{Control, Toolbar, ToolbarState};
pub use view::{Camera, View, ZOOM_RANGE};
pub use window::{EditorError, EditorEvent, EditorText, EditorWindow, Placement};
