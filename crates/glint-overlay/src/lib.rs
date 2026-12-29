//! The full-screen capture overlay: one window per monitor showing the frozen desktop.

mod input;
mod motion;
mod panels;
mod session;
mod window;

use std::time::Instant;

use glint_capture::Frame;
use glint_platform::{Monitor, Point, WindowId};
use glint_render::{
    CaptureMode, Chrome, ChromeHighlight, ChromeRenderer, FrozenFrame, FrozenFrameRenderer, Gpu,
    Loupe, PanelText, PanelsView,
};
use vello::kurbo;
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage, WaitMessage,
};

use input::Input;
use motion::{HighlightMotion, Shown};
use panels::{PanelAction, PanelState};

pub use session::{CLICK_SLOP, DragModifiers, Highlight, MIN_REGION, Outcome, SelectionSession};
use window::OverlayWindow;

/// Opacity of the black layer over the frozen desktop.
pub const DIM: f32 = 0.26;

/// Blur radius of the frosted panel material, in logical points.
const PANEL_BLUR: f32 = 30.0;

/// The panel strings in the user's Windows display language.
fn panel_text() -> &'static PanelText {
    match glint_platform::Language::of_user_interface() {
        glint_platform::Language::Russian => &PanelText::RUSSIAN,
        glint_platform::Language::English => &PanelText::ENGLISH,
    }
}

/// Errors returned while opening the overlay.
#[derive(Debug, thiserror::Error)]
pub enum OverlayError {
    #[error("Windows API call `{call}` failed")]
    Win32 {
        call: &'static str,
        #[source]
        source: windows::core::Error,
    },
    #[error("cannot register the overlay window class: {0}")]
    ClassRegistration(String),
    #[error(transparent)]
    Render(#[from] glint_render::RenderError),
    #[error("the GPU surface was lost while presenting")]
    SurfaceLost,
    #[error("got {frames} frozen frames for {monitors} monitors")]
    FrameCountMismatch { monitors: usize, frames: usize },
}

pub type Result<T> = std::result::Result<T, OverlayError>;

pub(crate) trait Win32Context<T> {
    fn context(self, call: &'static str) -> Result<T>;
}

impl<T> Win32Context<T> for windows::core::Result<T> {
    fn context(self, call: &'static str) -> Result<T> {
        self.map_err(|source| OverlayError::Win32 { call, source })
    }
}

/// One monitor's share of the overlay. Field order matters: the surface must be dropped before
/// the window it presents to.
#[derive(Debug)]
struct Screen {
    surface: wgpu::Surface<'static>,
    frozen: FrozenFrame,
    monitor: Monitor,
    window: OverlayWindow,
}

/// GPU pipelines the overlay draws with. Building them compiles shaders, so they are created once
/// per process and reused for every capture.
#[derive(Debug)]
pub struct Renderers {
    pub frozen: FrozenFrameRenderer,
    pub chrome: ChromeRenderer,
}

impl Renderers {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        Ok(Self {
            frozen: FrozenFrameRenderer::new(gpu),
            chrome: ChromeRenderer::new(gpu)?,
        })
    }
}

/// The overlay across every monitor. Dropping it closes all its windows.
#[derive(Debug)]
pub struct Overlay<'a> {
    screens: Vec<Screen>,
    panels: PanelState,
    /// The frozen captures, `frames[i]` for `screens[i]`, which the loupe magnifies.
    frames: &'a [Frame],
    /// When the loupe's colour was last copied.
    copied: Option<Instant>,
}

/// How long the loupe says its colour was copied.
const COPIED_TIME: std::time::Duration = std::time::Duration::from_millis(1200);

impl<'a> Overlay<'a> {
    /// Opens the overlay and reveals it once the first frame, already showing `session`, is on
    /// screen.
    ///
    /// `frames[i]` must be the capture of `monitors[i]`.
    pub fn open(
        gpu: &Gpu,
        renderers: &mut Renderers,
        monitors: &[Monitor],
        frames: &'a [Frame],
        session: &SelectionSession,
    ) -> Result<Self> {
        if monitors.len() != frames.len() {
            return Err(OverlayError::FrameCountMismatch {
                monitors: monitors.len(),
                frames: frames.len(),
            });
        }
        let screens = monitors
            .iter()
            .zip(frames)
            .map(|(monitor, frame)| {
                let window = OverlayWindow::create(monitor.bounds)?;
                let (width, height) = (monitor.bounds.width(), monitor.bounds.height());
                // SAFETY: the surface is stored next to its window in `Screen` and dropped first.
                let surface = unsafe { gpu.create_window_surface(window.handle(), width, height) }?;
                Ok(Screen {
                    surface,
                    frozen: renderers
                        .frozen
                        .upload(gpu, frame, PANEL_BLUR * monitor.scale()),
                    monitor: monitor.clone(),
                    window,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let text = panel_text();
        let layouts = monitors
            .iter()
            .map(|monitor| {
                let area = monitor.work_area.relative_to(monitor.bounds.origin());
                let area = kurbo::Rect::new(
                    f64::from(area.left),
                    f64::from(area.top),
                    f64::from(area.right),
                    f64::from(area.bottom),
                );
                let layout = renderers
                    .chrome
                    .panel_layout(area, f64::from(monitor.scale()), text);
                (monitor.bounds, layout)
            })
            .collect();
        let overlay = Self {
            screens,
            panels: PanelState::new(layouts, session.pointer()),
            frames,
            copied: None,
        };

        let motion = HighlightMotion::new(visible_highlight(session, &overlay.panels));
        overlay.render(gpu, renderers, &motion, session)?;
        // SAFETY: waits for DWM to compose the presented frames before revealing the windows.
        if let Err(error) = unsafe { DwmFlush() } {
            tracing::debug!(%error, "DwmFlush failed; revealing without waiting");
        }
        for screen in &overlay.screens {
            screen.window.set_cloaked(false)?;
        }
        Ok(overlay)
    }

    /// Gives keyboard focus to the overlay on the monitor under `cursor`.
    pub fn focus_at(&self, cursor: Point) {
        if let Some(screen) = self
            .screens
            .iter()
            .find(|screen| screen.monitor.bounds.contains(cursor))
            .or(self.screens.first())
        {
            screen.window.focus();
        }
    }

    /// Handles of the overlay windows, one per monitor in the order they were given.
    #[must_use]
    pub fn window_ids(&self) -> Vec<WindowId> {
        self.screens
            .iter()
            .map(|screen| screen.window.id())
            .collect()
    }

    /// What the user wants from the capture, as chosen in the panels.
    #[must_use]
    pub fn mode(&self) -> CaptureMode {
        self.panels.mode()
    }

    /// Runs the interaction until the user picks a window or a region, or cancels.
    pub fn run(
        &mut self,
        gpu: &Gpu,
        renderers: &mut Renderers,
        session: &mut SelectionSession,
    ) -> Result<Outcome> {
        input::drain();
        let mut motion = HighlightMotion::new(visible_highlight(session, &self.panels));
        let mut last_frame = Instant::now();
        loop {
            pump_messages();
            let mut changed = false;
            for event in input::drain() {
                if event == Input::CopyColor {
                    self.copy_color(session);
                } else if let Input::Nudge(dx, dy) = event {
                    input::nudge_pointer(dx, dy);
                } else if let Some(outcome) = apply(session, &mut self.panels, event) {
                    return Ok(outcome);
                }
                changed = true;
            }
            if self.copied.is_some_and(|at| at.elapsed() > COPIED_TIME) {
                self.copied = None;
                changed = true;
            }
            let now = Instant::now();
            motion.advance(now - last_frame);
            self.panels.advance(now - last_frame);
            last_frame = now;
            if changed {
                motion.retarget(visible_highlight(session, &self.panels));
            }
            let feedback = self.copied.is_some();
            if changed || feedback || motion.is_animating() || self.panels.is_animating() {
                self.render(gpu, renderers, &motion, session)?;
            } else {
                // SAFETY: blocks this thread until a message arrives in its queue.
                unsafe { WaitMessage() }.context("WaitMessage")?;
            }
        }
    }

    /// The loupe for the monitor at `index`, when it is wanted and the pointer is there.
    fn loupe(&self, session: &SelectionSession, index: usize) -> Option<Loupe> {
        let pointer = session.pointer()?;
        let asked = self.mode() == CaptureMode::ColorPicker || input::control_down();
        let wanted = session.is_dragging() || (asked && !self.panels.covers(pointer));
        let bounds = self.screens.get(index)?.monitor.bounds;
        if !wanted || !bounds.contains(pointer) {
            return None;
        }
        let mut loupe = Loupe::sample(
            self.frames.get(index)?,
            (pointer.x - bounds.left, pointer.y - bounds.top),
        );
        if self.copied.is_some() {
            panel_text().copied.clone_into(&mut loupe.caption);
        }
        Some(loupe)
    }

    fn copy_color(&mut self, session: &SelectionSession) {
        let Some(loupe) = (0..self.screens.len()).find_map(|index| self.loupe(session, index))
        else {
            return;
        };
        match glint_output::copy_text(&loupe.center_hex()) {
            Ok(()) => self.copied = Some(Instant::now()),
            Err(error) => tracing::warn!(%error, "could not copy the colour"),
        }
    }

    fn render(
        &self,
        gpu: &Gpu,
        renderers: &mut Renderers,
        motion: &HighlightMotion,
        session: &SelectionSession,
    ) -> Result<()> {
        let shown = motion.shown();
        for (index, screen) in self.screens.iter().enumerate() {
            let mut chrome = chrome_for(&screen.monitor, shown, self.panels.view(index));
            chrome.loupe = self.loupe(session, index);
            if self.mode() == CaptureMode::ColorPicker {
                chrome.dim = 0.0;
            }
            renderers.chrome.render(gpu, &screen.frozen, &chrome)?;
        }

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("overlay"),
            });
        let mut outputs = Vec::with_capacity(self.screens.len());
        for (index, screen) in self.screens.iter().enumerate() {
            let (wgpu::CurrentSurfaceTexture::Success(output)
            | wgpu::CurrentSurfaceTexture::Suboptimal(output)) =
                screen.surface.get_current_texture()
            else {
                return Err(OverlayError::SurfaceLost);
            };
            let view = output
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            renderers.frozen.draw(
                gpu,
                &mut encoder,
                &view,
                &screen.frozen,
                0.0,
                &self.panels.glass(index),
            );
            outputs.push(output);
        }
        gpu.queue.submit([encoder.finish()]);
        for output in outputs {
            gpu.queue.present(output);
        }
        Ok(())
    }
}

/// The session's highlight, except that a window hidden behind the panels is not offered.
fn visible_highlight(session: &SelectionSession, panels: &PanelState) -> Highlight {
    if panels.mode() == CaptureMode::ColorPicker {
        return Highlight::None;
    }
    let behind_panels = session.pointer().is_some_and(|point| panels.covers(point));
    if behind_panels && !session.is_dragging() {
        Highlight::None
    } else {
        session.highlight()
    }
}

fn apply(session: &mut SelectionSession, panels: &mut PanelState, event: Input) -> Option<Outcome> {
    let picking = panels.mode() == CaptureMode::ColorPicker;
    let outcome = match event {
        Input::Moved(point) => {
            panels.pointer_moved(point);
            session.pointer_moved(point, input::modifiers());
            None
        }
        Input::Pressed(point) if picking => {
            panels.press(point);
            None
        }
        Input::Pressed(point) => {
            if session.is_dragging() || !panels.press(point) {
                session.pointer_pressed(point);
            }
            None
        }
        Input::Released(point) if panels.is_holding() => {
            panels.release(point).map(|action| match action {
                PanelAction::Cancel => Outcome::Cancelled,
                PanelAction::FullScreen(bounds) => Outcome::Region(bounds),
            })
        }
        Input::Released(point) if picking => {
            (!panels.covers(point)).then_some(Outcome::Pixel(point))
        }
        Input::Released(point) => session.pointer_released(point, input::modifiers()),
        Input::ModifiersChanged => {
            if let Some(point) = session.pointer() {
                session.pointer_moved(point, input::modifiers());
            }
            None
        }
        Input::Confirm if picking => session
            .pointer()
            .filter(|&point| !panels.covers(point))
            .map(Outcome::Pixel),
        Input::Confirm => {
            let full_screen = Outcome::Region(panels.active_bounds());
            match visible_highlight(session, panels) {
                Highlight::None => Some(full_screen),
                _ => session.confirm().or(Some(full_screen)),
            }
        }
        Input::Cancel => Some(Outcome::Cancelled),
        Input::CopyColor | Input::Nudge(..) => None,
        Input::Mode(mode) => {
            panels.choose(mode);
            None
        }
    };
    panels.set_dragging(session.is_dragging());
    outcome
}

fn pump_messages() {
    let mut message = MSG::default();
    // SAFETY: drains this thread's queue; the window procedure queues the inputs.
    unsafe {
        while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&raw const message);
            DispatchMessageW(&raw const message);
        }
    }
}

/// What one monitor shows for the current highlight, in that monitor's own pixels.
fn chrome_for(monitor: &Monitor, shown: Shown, panels: Option<PanelsView>) -> Chrome {
    let (x, y) = (
        f64::from(monitor.bounds.left),
        f64::from(monitor.bounds.top),
    );
    let local = |[left, top, right, bottom]: [f64; 4]| {
        kurbo::Rect::new(left - x, top - y, right - x, bottom - y)
    };
    let highlight = match shown {
        Shown::None => ChromeHighlight::None,
        Shown::Window { edges, opacity } => ChromeHighlight::Window {
            frame: local(edges),
            #[expect(clippy::cast_possible_truncation, reason = "opacity is within 0..=1")]
            opacity: opacity as f32,
        },
        Shown::Region(region) => ChromeHighlight::Region {
            rect: local([region.left, region.top, region.right, region.bottom].map(f64::from)),
            label: format!("{} × {}", region.width(), region.height()),
        },
    };
    Chrome {
        width: monitor.bounds.width(),
        height: monitor.bounds.height(),
        scale: f64::from(monitor.scale()),
        dim: DIM,
        highlight,
        panels,
        loupe: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_platform::{MonitorId, Rect, WindowInfo, WindowList};

    fn monitor(bounds: Rect, dpi: u32) -> Monitor {
        Monitor {
            id: MonitorId(1),
            device_name: r"\\.\DISPLAY2".into(),
            bounds,
            work_area: bounds,
            dpi,
            refresh_hz: 60.0,
            hdr_enabled: false,
            is_primary: false,
        }
    }

    #[test]
    fn chrome_is_expressed_in_the_monitor_own_pixels() {
        let left = monitor(Rect::new(-1920, 363, 0, 1443), 144);
        let chrome = chrome_for(&left, Shown::Region(Rect::new(-1000, 400, -600, 700)), None);
        assert_eq!((chrome.width, chrome.height), (1920, 1080));
        assert!((chrome.scale - 1.5).abs() < f64::EPSILON);
        assert_eq!(
            chrome.highlight,
            ChromeHighlight::Region {
                rect: kurbo::Rect::new(920.0, 37.0, 1320.0, 337.0),
                label: "400 × 300".into(),
            }
        );
    }

    #[test]
    fn window_highlights_and_plain_dim_carry_over() {
        let primary = monitor(Rect::new(0, 0, 2560, 1440), 96);
        let window = chrome_for(
            &primary,
            Shown::Window {
                edges: [10.0, 20.0, 30.0, 40.0],
                opacity: 0.5,
            },
            None,
        );
        assert_eq!(
            window.highlight,
            ChromeHighlight::Window {
                frame: kurbo::Rect::new(10.0, 20.0, 30.0, 40.0),
                opacity: 0.5,
            }
        );
        assert_eq!(
            chrome_for(&primary, Shown::None, None).highlight,
            ChromeHighlight::None
        );
        assert!((window.dim - DIM).abs() < f32::EPSILON);
    }

    fn session() -> SelectionSession {
        let windows = WindowList::new(vec![WindowInfo {
            id: WindowId(7),
            title: String::new(),
            class_name: String::new(),
            process_id: 1,
            frame: Rect::new(0, 0, 1000, 1080),
        }]);
        SelectionSession::new(windows, vec![SCREEN])
    }

    const SCREEN: Rect = Rect::new(0, 0, 1920, 1080);

    fn panels() -> PanelState {
        let button = |x: f64| kurbo::Rect::new(x, 1000.0, x + 100.0, 1040.0);
        let layout = glint_render::PanelLayout {
            scale: 1.0,
            text: &PanelText::ENGLISH,
            bar: kurbo::Rect::new(100.0, 996.0, 620.0, 1044.0),
            modes: [
                button(104.0),
                button(206.0),
                button(308.0),
                button(410.0),
                button(512.0),
            ],
            escape: kurbo::Rect::new(630.0, 996.0, 678.0, 1044.0),
            hints: [glint_render::HintLayout {
                plate: kurbo::Rect::new(100.0, 1050.0, 578.0, 1070.0),
                chips: [kurbo::Rect::ZERO; 2],
            }; 5],
            full_screen: kurbo::Rect::new(250.0, 16.0, 400.0, 48.0),
        };
        PanelState::new(vec![(SCREEN, layout)], None)
    }

    #[test]
    fn inputs_drive_the_session_to_an_outcome() {
        let (mut session, mut panels) = (session(), panels());
        let mut apply = |event| apply(&mut session, &mut panels, event);

        assert_eq!(apply(Input::Moved(Point::new(50, 50))), None);
        assert_eq!(apply(Input::ModifiersChanged), None);
        assert_eq!(
            apply(Input::Confirm),
            Some(Outcome::Window {
                id: WindowId(7),
                frame: Rect::new(0, 0, 1000, 1080)
            })
        );
        assert_eq!(apply(Input::Pressed(Point::new(1200, 200))), None);
        assert_eq!(apply(Input::Moved(Point::new(1250, 230))), None);
        assert_eq!(
            apply(Input::Released(Point::new(1300, 260))),
            Some(Outcome::Region(Rect::new(1200, 200, 1300, 260)))
        );
        assert_eq!(apply(Input::Cancel), Some(Outcome::Cancelled));
    }

    #[test]
    fn panels_hide_the_window_behind_them_and_answer_clicks() {
        let (mut session, mut panels) = (session(), panels());
        apply(
            &mut session,
            &mut panels,
            Input::Moved(Point::new(650, 1020)),
        );
        assert_eq!(visible_highlight(&session, &panels), Highlight::None);
        assert_eq!(
            apply(&mut session, &mut panels, Input::Confirm),
            Some(Outcome::Region(SCREEN)),
            "Enter with nothing highlighted captures the monitor"
        );

        assert_eq!(
            apply(
                &mut session,
                &mut panels,
                Input::Pressed(Point::new(650, 1020))
            ),
            None
        );
        assert!(
            !session.is_dragging(),
            "a click on the panels is not a drag"
        );
        assert_eq!(
            apply(
                &mut session,
                &mut panels,
                Input::Released(Point::new(650, 1020))
            ),
            Some(Outcome::Cancelled)
        );

        apply(&mut session, &mut panels, Input::Moved(Point::new(300, 30)));
        apply(
            &mut session,
            &mut panels,
            Input::Pressed(Point::new(300, 30)),
        );
        assert_eq!(
            apply(
                &mut session,
                &mut panels,
                Input::Released(Point::new(300, 30))
            ),
            Some(Outcome::Region(SCREEN))
        );
    }

    #[test]
    fn the_color_picker_takes_one_pixel_and_highlights_nothing() {
        let (mut session, mut panels) = (session(), panels());
        let mut act = |event| apply(&mut session, &mut panels, event);
        act(Input::Mode(CaptureMode::ColorPicker));
        act(Input::Moved(Point::new(50, 60)));
        assert_eq!(
            act(Input::Confirm),
            Some(Outcome::Pixel(Point::new(50, 60)))
        );
        assert_eq!(act(Input::Pressed(Point::new(50, 60))), None);
        assert_eq!(act(Input::Moved(Point::new(80, 90))), None);
        assert_eq!(
            act(Input::Released(Point::new(80, 90))),
            Some(Outcome::Pixel(Point::new(80, 90)))
        );
        assert_eq!(act(Input::Pressed(Point::new(205, 1020))), None);
        assert_eq!(
            act(Input::Released(Point::new(205, 1020))),
            None,
            "the bar is not a color to pick"
        );
        act(Input::Moved(Point::new(205, 1020)));
        assert_eq!(act(Input::Confirm), None);
        act(Input::Moved(Point::new(50, 60)));
        assert!(!session.is_dragging());
        assert_eq!(visible_highlight(&session, &panels), Highlight::None);
    }

    #[test]
    fn dragging_through_the_panels_keeps_selecting() {
        let (mut session, mut panels) = (session(), panels());
        apply(
            &mut session,
            &mut panels,
            Input::Pressed(Point::new(700, 700)),
        );
        apply(
            &mut session,
            &mut panels,
            Input::Moved(Point::new(560, 1020)),
        );
        assert!(session.is_dragging());
        assert!(panels.is_animating(), "panels fade out for the drag");
        assert!(matches!(
            visible_highlight(&session, &panels),
            Highlight::Region(_)
        ));
        assert_eq!(
            apply(
                &mut session,
                &mut panels,
                Input::Released(Point::new(650, 1020))
            ),
            Some(Outcome::Region(Rect::new(650, 700, 700, 1020)))
        );
    }
}
