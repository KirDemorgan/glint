//! GPU rendering for Glint overlays.
//!
//! Colors are kept in the same gamma-encoded space as the captured desktop: textures and render
//! targets use non-sRGB formats, so translucent layers blend the way
//! CSS and most design tools composite them.

mod card;
mod chrome;
mod frozen;
mod gpu;
mod lens;
mod loupe;
mod panels;
mod picture;
mod text;
mod theme;

pub use card::{CardLayout, CardPart, Thumbnail};
pub use chrome::{Chrome, ChromeHighlight, ChromeRenderer, badge_frame};
pub use frozen::{FrozenFrame, FrozenFrameRenderer, GlassPane, MAX_GLASS_PANES};
pub use gpu::Gpu;
pub use lens::{GlassLens, LensLayer};
pub use loupe::{LOUPE_SPAN, Loupe};
pub use panels::{CaptureMode, HintLayout, PanelControl, PanelLayout, PanelText, PanelsView};
pub use parley::FontWeight;
pub use picture::Picture;
pub use text::{Line, TextStyle, Typesetter};
pub use theme::{Oklch, SIGNATURE_HUE, Theme, set_theme, theme};

/// Pixel format of overlay render targets and captured frames on the GPU.
pub const TARGET_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

/// Errors returned while setting up GPU rendering.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("no GPU adapter is available")]
    NoAdapter(#[from] wgpu::RequestAdapterError),
    #[error("the GPU refused to create a device")]
    NoDevice(#[from] wgpu::RequestDeviceError),
    #[error("cannot present to the window")]
    Surface(#[from] wgpu::CreateSurfaceError),
    #[error("vector renderer failed: {0}")]
    Vector(String),
    #[error("the window surface does not support {TARGET_FORMAT:?}")]
    UnsupportedSurface,
}

pub type Result<T> = std::result::Result<T, RenderError>;
