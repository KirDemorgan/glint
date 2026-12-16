//! The screenshot editor: annotations drawn over a capture, with undo, and how pointer and
//! keyboard input edits them.

mod document;
mod editor;
mod history;
mod paint;
mod toolbar;
mod view;
mod window;

pub use document::{Annotation, AnnotationId, Contents, Document, PALETTE, Shape, Style, WEIGHTS};
pub use editor::{Editor, Modifiers, Tool};
pub use history::History;
pub use paint::{Overlay, Painter};
pub use toolbar::{Control, Toolbar, ToolbarState};
pub use view::View;
pub use window::{EditorError, EditorEvent, EditorText, EditorWindow, Placement};
