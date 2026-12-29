//! The floating card that shows a fresh screenshot in the corner of the screen. Clicking it
//! opens the screenshot; it slides away on its own a few seconds later.

mod card;
mod drag;
mod motion;
mod window;

use std::path::{Path, PathBuf};
use std::time::Instant;

use glint_capture::Frame;
use glint_render::{CardLayout, ChromeRenderer, Gpu, Thumbnail};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{IDC_ARROW, IDC_HAND, LoadCursorW, SetCursor};

pub use card::{CardAction, CardFrame, CardState, PointerInput};
pub use drag::{DragImage, file_data_object};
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
    /// Keep it on the screen above other windows.
    Pin(PathBuf),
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
    /// The card as drawn, without its shadow, to show under the pointer while dragging.
    card_art: DragImage,
}

/// A picture this many times higher than wide is a page.
const MAX_ASPECT: i64 = 3;
/// Height to width of the part of a page that is shown.
const SHOWN_ASPECT: (i64, i64) = (5, 4);

/// The top of a page so tall that the card would show it as a thin strip.
fn beginning(image: &Frame) -> Option<Frame> {
    let width = i64::from(image.width);
    if i64::from(image.height) <= width * MAX_ASPECT {
        return None;
    }
    let bounds = image.bounds;
    let bottom = i64::from(bounds.top) + width * SHOWN_ASPECT.0 / SHOWN_ASPECT.1;
    image.crop(glint_platform::Rect {
        bottom: i32::try_from(bottom).ok()?,
        ..bounds
    })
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
        let beginning = beginning(image);
        let image = beginning.as_ref().unwrap_or(image);
        let layout = CardLayout::new(image.width, image.height, scale);
        let thumbnail = Thumbnail::of(image, layout.thumbnail_width, layout.thumbnail_height);
        let plain = renderer.render_card(gpu, &layout, &thumbnail, false)?;
        let hovered = renderer.render_card(gpu, &layout, &thumbnail, true)?;
        let window =
            CardWindow::create(layout.window_width, layout.window_height, &plain, &hovered)?;
        let origin = layout.resting_origin(work_area);
        let card_art = card_art(&plain, &layout);
        let mut preview = Self {
            window,
            state: CardState::new(layout),
            origin,
            path: path.to_owned(),
            last_tick: Instant::now(),
            shown: None,
            card_art,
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
                    match clicked {
                        Some(CardAction::Open) => {
                            action = Some(PreviewAction::Open(self.path.clone()));
                        }
                        Some(CardAction::Pin) => {
                            action = Some(PreviewAction::Pin(self.path.clone()));
                        }
                        Some(CardAction::Drag { x, y }) => self.drag(x, y),
                        Some(CardAction::Close) | None => {}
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

    fn drag(&mut self, x: f64, y: f64) {
        if let Err(error) = self.present() {
            tracing::warn!(%error, "card stays visible during the drag");
        }
        let card = self.state.layout().card;
        #[expect(clippy::cast_possible_truncation, reason = "a point inside the card")]
        let grip = ((x - card.x0).round() as i32, (y - card.y0).round() as i32);
        let image = DragImage {
            grip,
            ..self.card_art.clone()
        };
        let dropped =
            drag::drag_file(self.window.hwnd(), &self.path, &image).unwrap_or_else(|error| {
                tracing::error!(%error, "could not drag the screenshot");
                false
            });
        tracing::info!(dropped, path = %self.path.display(), "screenshot dragged");
        self.state.drag_finished(dropped);
        self.last_tick = Instant::now();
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

fn card_art(plain: &[u8], layout: &CardLayout) -> DragImage {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the card lies inside its window"
    )]
    let area = (
        layout.card.x0 as u32,
        layout.card.y0 as u32,
        layout.card.width() as u32,
        layout.card.height() as u32,
    );
    DragImage::crop(plain, layout.window_width, area, (0, 0))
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

#[cfg(test)]
mod tests {
    use super::*;
    use glint_platform::{MonitorId, Rect};

    fn image(width: u32, height: u32) -> Frame {
        Frame {
            monitor: MonitorId(1),
            bounds: Rect::new(10, 20, 10 + width as i32, 20 + height as i32),
            width,
            height,
            pixels: vec![255; (width * height * 4) as usize],
        }
    }

    #[test]
    fn a_long_page_is_shown_by_its_beginning() {
        let shown = beginning(&image(40, 900)).unwrap();
        assert_eq!((shown.width, shown.height), (40, 50));
        assert_eq!(shown.bounds.top, 20);
        assert!(beginning(&image(40, 120)).is_none());
    }
}
