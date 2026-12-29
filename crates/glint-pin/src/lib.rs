//! Captures pinned to the screen: each stays above other windows, can be dragged around, zoomed
//! with the wheel and made see-through.

mod state;

use glint_capture::Frame;
use glint_float::{Bitmap, FloatInput, FloatStyle, FloatWindow};
use glint_platform::{Point, Rect};
use glint_render::{ChromeRenderer, Gpu, Picture, theme};
use vello::Scene;
use vello::kurbo::{self, Affine, Cap, Circle, Line, RoundedRect, Stroke};
use vello::peniko::{Color, Fill};
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

pub use state::{PinAction, PinState};

const RADIUS: f64 = 6.0;
const SHADOW_SIGMA: f64 = 8.0;
const SHADOW_OFFSET: f64 = 3.0;
const SHADOW: Color = Color::from_rgba8(0, 0, 0, 90);
const INNER_EDGE: Color = Color::from_rgba8(255, 255, 255, 36);
const OUTER_EDGE: Color = Color::from_rgba8(0, 0, 0, 72);
const CLOSE_FILL: Color = Color::from_rgba8(31, 31, 33, 224);
const CLOSE_HOVERED: Color = Color::from_rgb8(196, 43, 28);

#[derive(Debug, thiserror::Error)]
pub enum PinError {
    #[error(transparent)]
    Window(#[from] glint_float::FloatError),
    #[error(transparent)]
    Render(#[from] glint_render::RenderError),
}

pub type Result<T> = std::result::Result<T, PinError>;

/// What the last drawn bitmap shows.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Look {
    size: (f64, f64),
    hovered: bool,
    over_close: bool,
}

/// A capture on the screen above other windows.
#[derive(Debug)]
pub struct Pin {
    window: FloatWindow,
    state: PinState,
    image: Frame,
    picture: Picture,
    drawn: Option<Look>,
    placed: Option<((i32, i32), u8)>,
}

impl Pin {
    /// Pins `image` where it was taken, or in the middle of `work_area` when it comes from
    /// elsewhere or would hide most of the screen.
    pub fn new(
        gpu: &Gpu,
        renderer: &mut ChromeRenderer,
        image: Frame,
        place: Option<Rect>,
        work_area: Rect,
        scale: f64,
    ) -> Result<Self> {
        let style = FloatStyle {
            takes_focus: true,
            ..FloatStyle::default()
        };
        let mut pin = Self {
            window: FloatWindow::create("Glint", style)?,
            state: PinState::new((image.width, image.height), place, work_area, scale),
            picture: Picture::new(&image),
            image,
            drawn: None,
            placed: None,
        };
        pin.present(gpu, renderer)?;
        Ok(pin)
    }

    #[must_use]
    pub fn hwnd(&self) -> HWND {
        self.window.hwnd()
    }

    #[must_use]
    pub fn image(&self) -> &Frame {
        &self.image
    }

    #[must_use]
    pub fn state(&self) -> &PinState {
        &self.state
    }

    /// Draws the pin anew, after the accent color changed.
    pub fn refresh(&mut self) {
        self.drawn = None;
    }

    /// Handles what the window received since the last call. Call it after dispatching messages
    /// on the thread that made the pin.
    pub fn update(&mut self, gpu: &Gpu, renderer: &mut ChromeRenderer) -> Option<PinAction> {
        let mut action = None;
        for input in self.window.take_inputs() {
            action = action.or(self.handle(input));
        }
        if let Err(error) = self.present(gpu, renderer) {
            tracing::error!(%error, "a pinned capture could not be drawn");
        }
        action
    }

    fn handle(&mut self, input: FloatInput) -> Option<PinAction> {
        let pointer = pointer();
        match input {
            FloatInput::Moved { .. } => self.state.pointer_moved(pointer),
            FloatInput::Left => self.state.pointer_left(),
            FloatInput::Pressed { .. } => self.state.pointer_pressed(pointer),
            FloatInput::Released { .. } => return self.state.pointer_released(pointer),
            FloatInput::DoubleClicked => self.state.double_clicked(pointer),
            FloatInput::Wheel(notches) if is_ctrl_held() => self.state.fade(notches),
            FloatInput::Wheel(notches) => self.state.zoom_at(notches, pointer),
            FloatInput::Key(key) => return self.state.key(key, is_ctrl_held()),
            FloatInput::RightClicked => {}
        }
        None
    }

    fn present(&mut self, gpu: &Gpu, renderer: &mut ChromeRenderer) -> Result<()> {
        let area = self.state.area();
        let look = Look {
            size: (area.width(), area.height()),
            hovered: self.state.is_hovered(),
            over_close: self.state.is_over_close(),
        };
        let pad = padding(self.state.scale());
        let corner = ((area.x0 - pad) as i32, (area.y0 - pad) as i32);
        let placed = (corner, (self.state.opacity() * 255.0).round() as u8);
        if self.drawn != Some(look) {
            let (width, height) = (
                (area.width() + 2.0 * pad) as u32,
                (area.height() + 2.0 * pad) as u32,
            );
            let mut scene = Scene::new();
            self.draw(&mut scene, area.with_origin((pad, pad)));
            let pixels = renderer.render_layered(gpu, &scene, width, height)?;
            let bitmap = Bitmap {
                width,
                height,
                pixels: &pixels,
            };
            self.window.show(bitmap, placed.0, placed.1)?;
            self.drawn = Some(look);
        } else if self.placed != Some(placed) {
            self.window.place(placed.0, placed.1)?;
        }
        self.placed = Some(placed);
        Ok(())
    }

    fn draw(&self, scene: &mut Scene, area: kurbo::Rect) {
        let s = self.state.scale();
        let radius = RADIUS * s;
        scene.draw_blurred_rounded_rect(
            Affine::translate((0.0, SHADOW_OFFSET * s)),
            area,
            SHADOW,
            radius,
            SHADOW_SIGMA * s,
        );
        let shape = RoundedRect::from_rect(area, radius);
        scene.push_clip_layer(Fill::NonZero, Affine::IDENTITY, &shape);
        let zoom = Affine::scale_non_uniform(
            area.width() / f64::from(self.image.width),
            area.height() / f64::from(self.image.height),
        );
        self.picture.draw(
            scene,
            Affine::translate(area.origin().to_vec2()) * zoom,
            None,
        );
        scene.pop_layer();
        let mut edge = |inset: f64, width: f64, color: Color| {
            let line = RoundedRect::from_rect(area.inset(-inset * s), radius - inset * s);
            scene.stroke(
                &Stroke::new(width * s),
                Affine::IDENTITY,
                color,
                None,
                &line,
            );
        };
        if self.state.is_hovered() {
            edge(-0.75, 1.5, theme().accent);
        } else {
            edge(0.5, 1.0, INNER_EDGE);
            edge(-0.5, 1.0, OUTER_EDGE);
        }
        if self.state.is_hovered() {
            let offset = area.origin() - self.state.area().origin();
            self.draw_close_button(scene, Affine::translate(offset));
        }
    }

    fn draw_close_button(&self, scene: &mut Scene, place: Affine) {
        let s = self.state.scale();
        let button: Circle = self.state.close_button();
        let fill = if self.state.is_over_close() {
            CLOSE_HOVERED
        } else {
            CLOSE_FILL
        };
        scene.fill(Fill::NonZero, place, fill, None, &button);
        scene.stroke(&Stroke::new(s), place, INNER_EDGE, None, &button);
        let arm = button.radius * 0.32;
        for (dx, dy) in [(arm, arm), (arm, -arm)] {
            let line = Line::new(
                (button.center.x - dx, button.center.y - dy),
                (button.center.x + dx, button.center.y + dy),
            );
            let cross = Stroke::new(1.6 * s).with_caps(Cap::Round);
            scene.stroke(&cross, place, Color::WHITE, None, &line);
        }
    }
}

/// Room around the picture for its shadow and a button that sticks out.
fn padding(scale: f64) -> f64 {
    ((SHADOW_SIGMA * 2.5 + SHADOW_OFFSET) * scale).ceil()
}

fn pointer() -> Point {
    let mut point = POINT::default();
    // SAFETY: `point` is a live out-parameter.
    let _ = unsafe { GetCursorPos(&raw mut point) };
    Point::new(point.x, point.y)
}

fn is_ctrl_held() -> bool {
    // SAFETY: plain query. The wheel also reaches a window without the keyboard focus, whose
    // thread does not know which keys are down.
    unsafe { GetAsyncKeyState(i32::from(VK_CONTROL.0)) < 0 }
}
