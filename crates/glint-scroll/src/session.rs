//! A scrolling capture from the first look at the page to the finished image.

use std::time::{Duration, Instant};

use glint_capture::Frame;
use glint_float::{Bitmap, FloatInput, FloatStyle, FloatWindow};
use glint_platform::{Monitor, Rect};
use glint_render::{ChromeRenderer, Gpu, Typesetter};
use vello::Scene;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, MsgWaitForMultipleObjects, PM_REMOVE, PeekMessageW, PostQuitMessage,
    QS_ALLINPUT, TranslateMessage, WM_HOTKEY, WM_QUIT,
};

use crate::panel::{self, Button, PanelLayout, PanelView, ScrollText};
use crate::{Page, Recorder, Result, Status, Target, hold};

const TICK: Duration = Duration::from_millis(15);
/// The overlay fades from the screen and the page gets its focus within this time.
const SETTLING: Duration = Duration::from_millis(250);
const RING: f64 = 3.0;

/// How a scrolling capture ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Image(Frame),
    Cancelled,
}

/// Captures `target` while scrolling it, until it ends or the user stops.
///
/// `page` is what gets captured and scrolled; [`Target`] itself is the real one.
pub fn record(
    gpu: &Gpu,
    renderer: &mut ChromeRenderer,
    target: &Target,
    page: &mut impl Page,
    monitor: &Monitor,
    text: &ScrollText,
) -> Result<Outcome> {
    let scale = f64::from(monitor.scale());
    let _ring = show_ring(gpu, renderer, target.area, scale)?;
    let mut panel = Panel::new(target.area, monitor.work_area, scale)?;

    let started = Instant::now();
    while started.elapsed() < SETTLING {
        if pump().is_some() {
            return Ok(Outcome::Cancelled);
        }
        wait();
    }
    let first = glint_capture::capture_region(target.monitor, target.area)?;
    let mut recorder = Recorder::new(page.capture().unwrap_or(first));

    let mut status = Status::Scrolling;
    let end = loop {
        if let Some(button) = pump().or_else(|| panel.update()) {
            break button;
        }
        panel.draw(gpu, renderer, &recorder, status, text)?;
        status = recorder.tick(page, Instant::now());
        if status == Status::Finished {
            break Button::Done;
        }
        wait();
    };
    Ok(match end {
        Button::Done => Outcome::Image(recorder.finish()),
        Button::Cancel => Outcome::Cancelled,
    })
}

fn wait() {
    // SAFETY: sleeps until a message arrives or the tick is over.
    unsafe { MsgWaitForMultipleObjects(None, false, TICK.as_millis() as u32, QS_ALLINPUT) };
}

/// Dispatches waiting messages; the answer is what a key asked for.
fn pump() -> Option<Button> {
    let mut asked = None;
    let mut message = MSG::default();
    // SAFETY: drains this thread's queue.
    unsafe {
        while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
            match message.message {
                WM_QUIT => {
                    PostQuitMessage(message.wParam.0 as i32);
                    return Some(Button::Cancel);
                }
                WM_HOTKEY if message.hwnd.is_invalid() => {
                    asked = hold::button(message.wParam.0 as i32);
                }
                _ => {
                    let _ = TranslateMessage(&raw const message);
                    DispatchMessageW(&raw const message);
                }
            }
        }
    }
    asked
}

fn show_ring(
    gpu: &Gpu,
    renderer: &mut ChromeRenderer,
    area: Rect,
    scale: f64,
) -> Result<FloatWindow> {
    let thickness = (RING * scale).round();
    let (width, height) = (
        area.width() + 2 * thickness as u32,
        area.height() + 2 * thickness as u32,
    );
    let mut scene = Scene::new();
    panel::draw_ring(&mut scene, (f64::from(width), f64::from(height)), thickness);
    let pixels = renderer.render_layered(gpu, &scene, width, height)?;
    let mut window = FloatWindow::create(
        "Glint scrolling area",
        FloatStyle {
            click_through: true,
            hidden_from_capture: true,
            takes_focus: false,
        },
    )?;
    let bitmap = Bitmap {
        width,
        height,
        pixels: &pixels,
    };
    let origin = (area.left - thickness as i32, area.top - thickness as i32);
    window.show(bitmap, origin, u8::MAX)?;
    Ok(window)
}

struct Panel {
    window: FloatWindow,
    layout: PanelLayout,
    origin: (i32, i32),
    text_setter: Typesetter,
    hovered: Option<Button>,
    pressed: Option<Button>,
    /// What is drawn now: the image height, the status and the button under the pointer.
    shown: Option<(u32, Status, Option<Button>)>,
}

impl Panel {
    fn new(area: Rect, work_area: Rect, scale: f64) -> Result<Self> {
        let layout = PanelLayout::new(scale);
        let style = FloatStyle {
            hidden_from_capture: true,
            ..FloatStyle::default()
        };
        Ok(Self {
            window: FloatWindow::create("Glint scrolling capture", style)?,
            origin: layout.origin(area, work_area),
            layout,
            text_setter: Typesetter::new(),
            hovered: None,
            pressed: None,
            shown: None,
        })
    }

    /// The button that was clicked since the last call.
    fn update(&mut self) -> Option<Button> {
        let mut clicked = None;
        for input in self.window.take_inputs() {
            match input {
                FloatInput::Moved { x, y } => self.hovered = self.layout.hit(x, y),
                FloatInput::Pressed { x, y } => self.pressed = self.layout.hit(x, y),
                FloatInput::Released { x, y } => {
                    let pressed = self.pressed.take();
                    clicked = pressed
                        .filter(|_| pressed == self.layout.hit(x, y))
                        .or(clicked);
                }
                FloatInput::Left => self.hovered = None,
                _ => {}
            }
        }
        clicked
    }

    fn draw(
        &mut self,
        gpu: &Gpu,
        renderer: &mut ChromeRenderer,
        recorder: &Recorder,
        status: Status,
        text: &ScrollText,
    ) -> Result<()> {
        let image = recorder.image();
        let wanted = Some((image.height(), status, self.hovered));
        if self.shown == wanted {
            return Ok(());
        }
        let tail = image.tail(self.layout.picture_rows(image.width()));
        let mut scene = Scene::new();
        panel::draw(
            &mut scene,
            &mut self.text_setter,
            &self.layout,
            &PanelView {
                text,
                status,
                size: (image.width(), image.height()),
                tail: &tail,
                hovered: self.hovered,
            },
        );
        let (width, height) = (self.layout.width, self.layout.height);
        let pixels = renderer.render_layered(gpu, &scene, width, height)?;
        let bitmap = Bitmap {
            width,
            height,
            pixels: &pixels,
        };
        self.window.show(bitmap, self.origin, u8::MAX)?;
        self.shown = wanted;
        Ok(())
    }
}
