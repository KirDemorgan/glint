//! The floating card that shows a fresh screenshot in the corner of the screen. Clicking it
//! opens the screenshot; it slides away on its own a few seconds later.

mod card;
mod motion;
mod window;

use std::path::{Path, PathBuf};
use std::time::Instant;

use glint_capture::Frame;
use glint_render::{CardLayout, ChromeRenderer, Gpu, Thumbnail};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{IDC_ARROW, IDC_HAND, LoadCursorW, SetCursor};

pub use card::{CardAction, CardFrame, CardState, PointerInput};
pub use motion::{CardMotion, LIFETIME};
use window::{CardWindow, WindowInput};

#[derive(Debug, thiserror::Error)]
pub enum PreviewError {
    #[error("Windows API call `{call}` failed")]
    Win32 {
        call: &'static str,
        #[source]
        source: windows::core::Error,
    },
    #[error(transparent)]
    Render(#[from] glint_render::RenderError),
    #[error("the card does not fit a window")]
    TooLarge,
}

pub type Result<T> = std::result::Result<T, PreviewError>;

/// What the user asked of the card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewAction {
    /// Open the screenshot saved at this path.
    Open(PathBuf),
}

/// A preview card on screen.
#[derive(Debug)]
pub struct Preview {
    window: CardWindow,
    state: CardState,
    origin: (i32, i32),
    path: PathBuf,
    last_tick: Instant,
    shown: Option<CardFrame>,
}

impl Preview {
    /// Shows `image`, saved at `path`, in the bottom-right corner of `work_area`.
    pub fn show(
        gpu: &Gpu,
        renderer: &mut ChromeRenderer,
        image: &Frame,
        path: &Path,
        work_area: glint_platform::Rect,
        scale: f64,
    ) -> Result<Self> {
        let layout = CardLayout::new(image.width, image.height, scale);
        let thumbnail = Thumbnail::of(image, layout.thumbnail_width, layout.thumbnail_height);
        let plain = renderer.render_card(gpu, &layout, &thumbnail, false)?;
        let hovered = renderer.render_card(gpu, &layout, &thumbnail, true)?;
        let window =
            CardWindow::create(layout.window_width, layout.window_height, &plain, &hovered)?;
        let origin = layout.resting_origin(work_area);
        let mut preview = Self {
            window,
            state: CardState::new(layout),
            origin,
            path: path.to_owned(),
            last_tick: Instant::now(),
            shown: None,
        };
        preview.present()?;
        Ok(preview)
    }

    #[must_use]
    pub fn hwnd(&self) -> HWND {
        self.window.hwnd()
    }

    /// Where the card's window rests, in desktop pixels.
    #[must_use]
    pub fn origin(&self) -> (i32, i32) {
        self.origin
    }

    #[must_use]
    pub fn state(&self) -> &CardState {
        &self.state
    }

    /// Handles what the card's window received since the last call. Call it after
    /// dispatching messages on the thread that showed the card.
    pub fn update(&mut self) -> Option<PreviewAction> {
        let mut action = None;
        for input in window::take_inputs(self.window.hwnd()) {
            match input {
                WindowInput::Pointer(pointer) => {
                    let clicked = self.state.pointer(pointer);
                    if matches!(pointer, PointerInput::Moved { .. }) {
                        set_cursor(self.state.hovered().is_some());
                    }
                    if clicked == Some(CardAction::Open) {
                        action = Some(PreviewAction::Open(self.path.clone()));
                    }
                }
                WindowInput::Tick => {
                    let now = Instant::now();
                    self.state.advance(now - self.last_tick);
                    self.last_tick = now;
                }
            }
        }
        if let Err(error) = self.present() {
            tracing::error!(%error, "preview card could not be drawn");
            self.state.dismiss();
        }
        action
    }

    /// Starts sliding the card away.
    pub fn dismiss(&mut self) {
        self.state.dismiss();
    }

    /// The card is gone and can be dropped.
    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.state.is_finished()
    }

    fn present(&mut self) -> Result<()> {
        let frame = self.state.frame();
        if self.shown == Some(frame) {
            return Ok(());
        }
        self.window.present(
            self.origin.0 + frame.offset,
            self.origin.1,
            frame.opacity,
            frame.hovered,
        )?;
        self.shown = Some(frame);
        Ok(())
    }
}

fn set_cursor(over_card: bool) {
    let shape = if over_card { IDC_HAND } else { IDC_ARROW };
    // SAFETY: loads a shared system cursor and makes it current.
    unsafe {
        if let Ok(cursor) = LoadCursorW(None, shape) {
            SetCursor(Some(cursor));
        }
    }
}
