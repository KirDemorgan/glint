use std::cell::{Cell, RefCell};
use std::num::NonZeroIsize;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use glint_capture::Frame;
use glint_render::{ChromeRenderer, FontWeight, Gpu, TextStyle, Typesetter};
use vello::Scene;
use vello::kurbo::{Affine, BezPath, Point, Rect, RoundedRect, Stroke, Vec2};
use vello::peniko::{Color, Fill};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{ScreenToClient, ValidateRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE, VK_DOWN,
    VK_ESCAPE, VK_LEFT, VK_OEM_MINUS, VK_OEM_PLUS, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, HCURSOR, IDC_ARROW, IDC_CROSS,
    IDC_HAND, IDC_IBEAM, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE,
    KillTimer, LoadCursorW, MINMAXINFO, RegisterClassExW, SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER,
    SetCursor, SetTimer, SetWindowPos, SetWindowTextW, ShowWindow, WINDOW_EX_STYLE, WM_CHAR,
    WM_CLOSE, WM_DPICHANGED, WM_ERASEBKGND, WM_GETMINMAXINFO, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_PAINT, WM_SETCURSOR, WM_SIZE, WM_TIMER, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::prompt::{Choice, Prompt, PromptText};
use crate::style_panel::{StyleControl, StylePanel, StyleText};
use crate::toolbar::{Control, Toolbar, ToolbarState};
use crate::view::{Camera, View};
use crate::{Contents, Document, Editor, Handle, Modifiers, Overlay, Painter, Tool};

const CLASS: PCWSTR = w!("GlintEditor");
const BACKGROUND: Color = Color::from_rgb8(28, 28, 30);
/// The title bar matches the background, as COLORREF (0x00BBGGRR).
const CAPTION: COLORREF = COLORREF(0x001E_1C1C);
const CROP_DIM: Color = Color::from_rgba8(0, 0, 0, 150);
const CANVAS_SHADOW: Color = Color::from_rgba8(0, 0, 0, 120);
const FRAME_TIMER: usize = 1;
const TOAST_TIME: Duration = Duration::from_millis(1400);
const MIN_SIZE: (f64, f64) = (720.0, 480.0);
/// One notch of the wheel, as Windows reports it.
const WHEEL_NOTCH: f64 = 120.0;
/// Zoom change per wheel notch.
const ZOOM_STEP: f64 = 1.2;
/// Screen pixels scrolled per wheel notch, in logical pixels.
const SCROLL_STEP: f64 = 60.0;

/// Words the editor shows.
#[derive(Debug)]
pub struct EditorText {
    pub copied: &'static str,
    pub saved: &'static str,
    pub save_failed: &'static str,
    pub prompt: PromptText,
    pub style: StyleText,
}

impl EditorText {
    pub const ENGLISH: Self = Self {
        copied: "Copied",
        saved: "Saved",
        save_failed: "Could not save",
        prompt: PromptText {
            title: "Save changes?",
            body: "Your edits to this screenshot are not saved yet.",
            save: "Save",
            discard: "Don't save",
            cancel: "Cancel",
        },
        style: StyleText {
            padding: "Padding",
            corners: "Corners",
            shadow: "Shadow",
        },
    };
    pub const RUSSIAN: Self = Self {
        copied: "Скопировано",
        saved: "Сохранено",
        save_failed: "Не удалось сохранить",
        prompt: PromptText {
            title: "Сохранить изменения?",
            body: "Правки в этом снимке ещё не сохранены.",
            save: "Сохранить",
            discard: "Не сохранять",
            cancel: "Отмена",
        },
        style: StyleText {
            padding: "Отступ",
            corners: "Углы",
            shadow: "Тень",
        },
    };
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum WindowInput {
    Down(Point),
    Move(Point),
    Up(Point),
    PanDown(Point),
    PanUp,
    Wheel {
        at: Point,
        delta: f64,
        horizontal: bool,
        ctrl: bool,
        shift: bool,
    },
    Key {
        key: u16,
        ctrl: bool,
        shift: bool,
    },
    KeyUp(u16),
    Char(char),
    Resized,
    Paint,
    Close,
    Timer,
}

thread_local! {
    static INPUTS: RefCell<Vec<(isize, WindowInput)>> = const { RefCell::new(Vec::new()) };
    static CURSOR: Cell<isize> = const { Cell::new(0) };
    static HIGH_SURROGATE: Cell<u16> = const { Cell::new(0) };
}

fn take_inputs(hwnd: HWND) -> Vec<WindowInput> {
    let key = hwnd.0 as isize;
    INPUTS.with_borrow_mut(|inputs| {
        let (mine, others) = std::mem::take(inputs)
            .into_iter()
            .partition::<Vec<_>, _>(|(owner, _)| *owner == key);
        *inputs = others;
        mine.into_iter().map(|(_, input)| input).collect()
    })
}

fn words(lparam: LPARAM) -> (i16, i16) {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "signed words of a position"
    )]
    let words = (
        (lparam.0 & 0xFFFF) as i16,
        ((lparam.0 >> 16) & 0xFFFF) as i16,
    );
    words
}

fn point(lparam: LPARAM) -> Point {
    let (x, y) = words(lparam);
    Point::new(f64::from(x), f64::from(y))
}

/// Wheel messages carry screen coordinates; the editor works in client coordinates.
fn client_point(hwnd: HWND, lparam: LPARAM) -> Point {
    let (x, y) = words(lparam);
    let mut point = POINT {
        x: i32::from(x),
        y: i32::from(y),
    };
    // SAFETY: converts a point for a live window.
    let _ = unsafe { ScreenToClient(hwnd, &raw mut point) };
    Point::new(f64::from(point.x), f64::from(point.y))
}

fn key_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: reads this thread's keyboard state.
    let state = unsafe { GetKeyState(i32::from(key.0)) };
    state < 0
}

/// Joins UTF-16 units from `WM_CHAR`, which delivers characters outside the BMP in two halves.
fn decode_char(unit: u16) -> Option<char> {
    if (0xD800..0xDC00).contains(&unit) {
        HIGH_SURROGATE.set(unit);
        return None;
    }
    let high = HIGH_SURROGATE.replace(0);
    if (0xDC00..0xE000).contains(&unit) && high != 0 {
        return char::decode_utf16([high, unit]).next()?.ok();
    }
    char::from_u32(u32::from(unit))
}

fn classify(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<WindowInput> {
    #[expect(clippy::cast_possible_truncation, reason = "the low word of wParam")]
    let low = (wparam.0 & 0xFFFF) as u16;
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the high word of wParam, signed"
    )]
    let wheel = f64::from(((wparam.0 >> 16) & 0xFFFF) as u16 as i16);
    Some(match message {
        WM_LBUTTONDOWN => WindowInput::Down(point(lparam)),
        WM_LBUTTONUP => WindowInput::Up(point(lparam)),
        WM_MBUTTONDOWN => WindowInput::PanDown(point(lparam)),
        WM_MBUTTONUP => WindowInput::PanUp,
        WM_MOUSEMOVE => WindowInput::Move(point(lparam)),
        WM_MOUSEWHEEL | WM_MOUSEHWHEEL => WindowInput::Wheel {
            at: client_point(hwnd, lparam),
            delta: wheel / WHEEL_NOTCH,
            horizontal: message == WM_MOUSEHWHEEL,
            ctrl: key_down(VK_CONTROL),
            shift: key_down(VK_SHIFT),
        },
        WM_KEYDOWN => WindowInput::Key {
            key: low,
            ctrl: key_down(VK_CONTROL),
            shift: key_down(VK_SHIFT),
        },
        WM_KEYUP => WindowInput::KeyUp(low),
        WM_CHAR => WindowInput::Char(decode_char(low)?),
        WM_SIZE => WindowInput::Resized,
        WM_TIMER => WindowInput::Timer,
        WM_CLOSE => WindowInput::Close,
        _ => return None,
    })
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_LBUTTONDOWN | WM_MBUTTONDOWN => {
            // SAFETY: keeps drags going when the pointer leaves the window.
            unsafe { SetCapture(hwnd) };
        }
        WM_LBUTTONUP | WM_MBUTTONUP => {
            // SAFETY: ends the capture taken on button down.
            let _ = unsafe { ReleaseCapture() };
        }
        WM_PAINT => {
            // SAFETY: the editor repaints the whole window from its own state.
            let _ = unsafe { ValidateRect(Some(hwnd), None) };
            INPUTS.with_borrow_mut(|inputs| inputs.push((hwnd.0 as isize, WindowInput::Paint)));
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_SETCURSOR if (lparam.0 & 0xFFFF) == 1 => {
            let cursor = CURSOR.get();
            if cursor != 0 {
                // SAFETY: a shared system cursor loaded by `update_cursor`.
                unsafe { SetCursor(Some(HCURSOR(cursor as *mut _))) };
                return LRESULT(1);
            }
        }
        WM_GETMINMAXINFO => {
            // SAFETY: lparam points at the MINMAXINFO for this window.
            unsafe {
                let scale = f64::from(GetDpiForWindow(hwnd).max(96)) / 96.0;
                let info = &mut *(lparam.0 as *mut MINMAXINFO);
                #[expect(clippy::cast_possible_truncation, reason = "window sizes in pixels")]
                {
                    info.ptMinTrackSize.x = (MIN_SIZE.0 * scale) as i32;
                    info.ptMinTrackSize.y = (MIN_SIZE.1 * scale) as i32;
                }
            }
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            // SAFETY: lparam points at the suggested window rectangle for the new DPI.
            unsafe {
                let suggested = &*(lparam.0 as *const RECT);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    suggested.left,
                    suggested.top,
                    suggested.right - suggested.left,
                    suggested.bottom - suggested.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            INPUTS.with_borrow_mut(|inputs| inputs.push((hwnd.0 as isize, WindowInput::Resized)));
            return LRESULT(0);
        }
        _ => {}
    }
    if let Some(input) = classify(hwnd, message, wparam, lparam) {
        INPUTS.with_borrow_mut(|inputs| inputs.push((hwnd.0 as isize, input)));
        return LRESULT(0);
    }
    // SAFETY: default handling for everything else.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// What the editor window asks of its owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorEvent {
    Closed,
}

/// Where to open the editor and at what display scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub work_area: glint_platform::Rect,
    /// Scale of the monitor the capture was taken on.
    pub capture_scale: f64,
}

/// A drag that moves the view instead of drawing.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Panning {
    last: Point,
}

/// A window editing one screenshot.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent pointer, keyboard and redraw states"
)]
pub struct EditorWindow {
    hwnd: HWND,
    /// Dropped before the window is destroyed, in `Drop`.
    surface: Option<wgpu::Surface<'static>>,
    layer: Option<(wgpu::Texture, wgpu::TextureView, u32, u32)>,
    blitter: wgpu::util::TextureBlitter,
    size: (u32, u32),
    editor: Editor,
    painter: Painter,
    typesetter: Typesetter,
    toolbar: Toolbar,
    camera: Camera,
    path: PathBuf,
    text: &'static EditorText,
    saved: Contents,
    hovered: Option<Control>,
    pressed: Option<Control>,
    drawing: bool,
    panning: Option<Panning>,
    space_held: bool,
    pointer: Option<Point>,
    toast: Option<(String, Instant)>,
    prompt: Option<Prompt>,
    style_panel: StylePanel,
    styling: bool,
    style_hovered: Option<StyleControl>,
    style_pressed: Option<StyleControl>,
    closing: bool,
    /// The finished picture, waiting to be pinned to the screen.
    pinned: Option<Frame>,
    last_frame: Instant,
    dirty: bool,
}

impl std::fmt::Debug for EditorWindow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EditorWindow")
            .field("path", &self.path)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum EditorError {
    #[error("Windows API call `{call}` failed")]
    Win32 {
        call: &'static str,
        #[source]
        source: windows::core::Error,
    },
    #[error(transparent)]
    Render(#[from] glint_render::RenderError),
}

impl EditorWindow {
    /// Opens `frame`, saved at `path`, centred in `placement`'s work area.
    pub fn open(
        gpu: &Gpu,
        frame: Frame,
        path: &Path,
        placement: Placement,
        text: &'static EditorText,
    ) -> Result<Self, EditorError> {
        let scale = placement.capture_scale.max(1.0);
        let area = placement.work_area;
        let chrome = (48.0 * scale, 176.0 * scale);
        let width = (f64::from(frame.width) + chrome.0)
            .clamp(MIN_SIZE.0 * scale, f64::from(area.width()) * 0.9);
        let height = (f64::from(frame.height) + chrome.1)
            .clamp(MIN_SIZE.1 * scale, f64::from(area.height()) * 0.9);
        #[expect(clippy::cast_possible_truncation, reason = "window sizes in pixels")]
        let (width, height) = (width as i32, height as i32);
        let x = (area.left + area.right - width) / 2;
        let y = (area.top + area.bottom - height) / 2;
        let hwnd = create_window(x, y, width, height, &title(path))?;

        let (client_width, client_height) = client_size(hwnd);
        let handle =
            NonZeroIsize::new(hwnd.0 as isize).expect("CreateWindowExW never returns null");
        // SAFETY: the surface is dropped before the window, in `Drop`.
        let surface = unsafe { gpu.create_window_surface(handle, client_width, client_height) };
        let surface = match surface {
            Ok(surface) => surface,
            Err(error) => {
                // SAFETY: the window was created above and has no other owner yet.
                let _ = unsafe { DestroyWindow(hwnd) };
                return Err(error.into());
            }
        };
        let document = Document::new(frame.width, frame.height, placement.capture_scale);
        let mut window = Self {
            hwnd,
            surface: Some(surface),
            layer: None,
            blitter: wgpu::util::TextureBlitter::new(&gpu.device, glint_render::TARGET_FORMAT),
            size: (client_width, client_height),
            editor: Editor::new(document),
            painter: Painter::new(frame),
            typesetter: Typesetter::new(),
            toolbar: Toolbar::layout(
                f64::from(client_width),
                f64::from(client_height),
                window_scale(hwnd),
            ),
            camera: Camera::default(),
            path: path.to_owned(),
            text,
            saved: Contents::default(),
            hovered: None,
            pressed: None,
            drawing: false,
            panning: None,
            space_held: false,
            pointer: None,
            toast: None,
            prompt: None,
            style_panel: StylePanel::default(),
            styling: false,
            style_hovered: None,
            style_pressed: None,
            closing: false,
            pinned: None,
            last_frame: Instant::now(),
            dirty: true,
        };
        // SAFETY: shows the window this value owns.
        let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
        glint_platform::bring_to_front(hwnd);
        window.camera = Camera::opening(window.shown_area(), window.toolbar.canvas);
        window.update_cursor();
        Ok(window)
    }

    #[must_use]
    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    #[must_use]
    pub fn editor(&self) -> &Editor {
        &self.editor
    }

    #[must_use]
    pub fn toolbar(&self) -> &Toolbar {
        &self.toolbar
    }

    #[must_use]
    pub fn camera(&self) -> &Camera {
        &self.camera
    }

    /// Redraws on the next update, as after a theme change.
    pub fn refresh(&mut self) {
        self.dirty = true;
    }

    /// The presentation panel, when it is open.
    #[must_use]
    pub fn style_panel(&self) -> Option<&StylePanel> {
        self.styling.then_some(&self.style_panel)
    }

    /// Whether the "save changes?" sheet is up.
    #[must_use]
    pub fn is_asking(&self) -> bool {
        self.prompt.is_some()
    }

    /// Handles what the window received, redraws when needed, and reports a close.
    pub fn update(&mut self, gpu: &Gpu, renderer: &mut ChromeRenderer) -> Option<EditorEvent> {
        for input in take_inputs(self.hwnd) {
            self.handle(gpu, renderer, input);
            if self.closing {
                self.painter.release(renderer);
                return Some(EditorEvent::Closed);
            }
        }
        let now = Instant::now();
        let elapsed = now - self.last_frame;
        self.last_frame = now;
        if let Some(prompt) = &mut self.prompt
            && prompt.is_animating()
        {
            prompt.advance(elapsed);
            self.dirty = true;
        }
        if self
            .toast
            .as_ref()
            .is_some_and(|(_, shown)| shown.elapsed() > TOAST_TIME)
        {
            self.toast = None;
            self.dirty = true;
        }
        self.keep_timer();
        if self.dirty {
            if let Err(error) = self.render(gpu, renderer) {
                tracing::error!(%error, "editor frame failed");
            }
            self.dirty = false;
        }
        None
    }

    fn handle(&mut self, gpu: &Gpu, renderer: &mut ChromeRenderer, input: WindowInput) {
        if self.prompt.is_some() {
            self.handle_prompt(gpu, renderer, input);
            return;
        }
        match input {
            WindowInput::Down(point) => self.pointer_down(point),
            WindowInput::Move(point) => self.pointer_move(point),
            WindowInput::Up(point) => self.pointer_up(gpu, renderer, point),
            WindowInput::PanDown(point) => self.panning = Some(Panning { last: point }),
            WindowInput::PanUp => self.panning = None,
            WindowInput::Wheel {
                at,
                delta,
                horizontal,
                ctrl,
                shift,
            } => self.wheel(at, delta, horizontal, ctrl, shift),
            WindowInput::Key { key, ctrl, shift } => self.key(gpu, renderer, key, ctrl, shift),
            WindowInput::KeyUp(key) => {
                if key == VK_SPACE.0 {
                    self.space_held = false;
                    self.update_cursor();
                }
            }
            WindowInput::Char(character) => {
                if self.editor.typing().is_some() {
                    let mut buffer = [0; 4];
                    self.editor.type_text(character.encode_utf8(&mut buffer));
                    self.dirty = true;
                }
            }
            WindowInput::Resized => self.resize(gpu),
            WindowInput::Paint | WindowInput::Timer => self.dirty = true,
            WindowInput::Close => self.request_close(),
        }
    }

    fn handle_prompt(&mut self, gpu: &Gpu, renderer: &mut ChromeRenderer, input: WindowInput) {
        let Some(prompt) = &mut self.prompt else {
            return;
        };
        let choice = match input {
            WindowInput::Move(point) => {
                self.dirty |= prompt.pointer_moved(point);
                None
            }
            WindowInput::Down(point) => {
                prompt.pointer_down(point);
                None
            }
            WindowInput::Up(point) => prompt.pointer_up(point),
            WindowInput::Key { key, .. } if key == VK_RETURN.0 => Some(Choice::Save),
            WindowInput::Key { key, .. } if key == VK_ESCAPE.0 => Some(Choice::Cancel),
            WindowInput::Resized => {
                self.resize(gpu);
                None
            }
            WindowInput::Paint | WindowInput::Timer => {
                self.dirty = true;
                None
            }
            _ => None,
        };
        if let Some(choice) = choice {
            self.answer(gpu, renderer, choice);
        }
    }

    fn answer(&mut self, gpu: &Gpu, renderer: &mut ChromeRenderer, choice: Choice) {
        self.prompt = None;
        self.dirty = true;
        self.closing = match choice {
            Choice::Save => self.save(gpu, renderer),
            Choice::Discard => true,
            Choice::Cancel => false,
        };
    }

    fn shown_area(&self) -> Rect {
        let document = self.editor.document();
        if self.editor.tool() == Tool::Crop {
            let bounds = document.bounds();
            let room = bounds.width().max(bounds.height()) * 0.12;
            bounds
                .inflate(room, room)
                .union(document.visible())
                .intersect(document.crop_reach())
        } else {
            document.canvas()
        }
    }

    fn view(&self) -> View {
        self.camera.view(self.shown_area(), self.toolbar.canvas)
    }

    fn modifiers() -> Modifiers {
        Modifiers {
            shift: key_down(VK_SHIFT),
        }
    }

    fn sync_tolerance(&mut self) {
        self.editor.tolerance = 6.0 / self.view().zoom;
    }

    fn pointer_down(&mut self, point: Point) {
        self.pointer = Some(point);
        if self.styling {
            self.dirty = true;
            if self.style_panel.covers(point) {
                self.style_pressed = self.style_panel.hit(point);
                return;
            }
            if self.toolbar.hit(point) != Some(Control::Beautify) {
                self.styling = false;
                return;
            }
        }
        if self.space_held {
            self.panning = Some(Panning { last: point });
        } else if let Some(control) = self.toolbar.hit(point) {
            self.pressed = Some(control);
        } else if !self.toolbar.covers(point) {
            self.sync_tolerance();
            let image = self.view().to_image(point);
            self.editor.pointer_down(image, Self::modifiers());
            self.drawing = true;
        }
        self.dirty = true;
    }

    fn pointer_move(&mut self, point: Point) {
        self.pointer = Some(point);
        if let Some(panning) = &mut self.panning {
            let delta = point - panning.last;
            panning.last = point;
            self.camera
                .pan(delta, self.shown_area(), self.toolbar.canvas);
            self.dirty = true;
        } else if self.drawing {
            let image = self.view().to_image(point);
            self.editor.pointer_move(image, Self::modifiers());
            self.dirty = true;
        }
        let hovered = self.toolbar.hit(point);
        if hovered != self.hovered {
            self.hovered = hovered;
            self.dirty = true;
        }
        let style_hovered = self.style_panel.hit(point).filter(|_| self.styling);
        if style_hovered != self.style_hovered {
            self.style_hovered = style_hovered;
            self.dirty = true;
        }
        self.update_cursor();
    }

    fn pointer_up(&mut self, gpu: &Gpu, renderer: &mut ChromeRenderer, point: Point) {
        if let Some(control) = self.style_pressed.take() {
            if self.style_panel.hit(point) == Some(control) {
                let current = self.editor.document().contents.beautify;
                self.editor.set_beautify(control.apply(current));
            }
            self.dirty = true;
            return;
        }
        let panned = self.panning.take().is_some();
        if !panned && self.drawing {
            self.drawing = false;
            let image = self.view().to_image(point);
            self.editor.pointer_up(image, Self::modifiers());
        } else if !panned
            && let Some(control) = self.pressed.take()
            && self.toolbar.hit(point) == Some(control)
        {
            self.activate(gpu, renderer, control);
        }
        self.pressed = None;
        self.dirty = true;
        self.update_cursor();
    }

    fn wheel(&mut self, at: Point, delta: f64, horizontal: bool, ctrl: bool, shift: bool) {
        if !ctrl && !horizontal && !self.toolbar.covers(at) {
            let image = self.view().to_image(at);
            if let Some(zoom) = self.editor.zoom_lens_at(image, delta) {
                self.show_toast(format!("\u{d7}{zoom}"));
                self.dirty = true;
                return;
            }
        }
        let (shown, canvas) = (self.shown_area(), self.toolbar.canvas);
        if ctrl && !horizontal {
            self.camera
                .zoom_at(ZOOM_STEP.powf(delta), at, shown, canvas);
            self.show_zoom();
        } else {
            let step = delta * SCROLL_STEP * self.toolbar.scale;
            let along_x = horizontal != shift;
            let pan = if along_x {
                Vec2::new(if horizontal { -step } else { step }, 0.0)
            } else {
                Vec2::new(0.0, step)
            };
            self.camera.pan(pan, shown, canvas);
        }
        self.dirty = true;
    }

    fn zoom_by(&mut self, factor: f64) {
        let canvas = self.toolbar.canvas;
        self.camera
            .zoom_at(factor, canvas.center(), self.shown_area(), canvas);
        self.show_zoom();
    }

    fn show_zoom(&mut self) {
        let percent = (self.view().zoom * 100.0).round();
        self.show_toast(format!("{percent}%"));
    }

    fn activate(&mut self, gpu: &Gpu, renderer: &mut ChromeRenderer, control: Control) {
        match control {
            Control::Tool(Tool::Pixelate) if self.editor.tool() == Tool::Pixelate => {
                self.editor.toggle_redact_style();
            }
            Control::Tool(tool) => self.editor.set_tool(tool),
            Control::Color(index) => self.editor.set_color(index),
            Control::Weight(index) => self.editor.set_weight(index),
            Control::Beautify => {
                self.styling = !self.styling;
                self.layout_style_panel();
            }
            Control::Undo => self.editor.undo(),
            Control::Redo => self.editor.redo(),
            Control::Copy => self.copy(gpu, renderer),
            Control::Save => {
                self.save(gpu, renderer);
            }
        }
        self.dirty = true;
    }

    fn key(&mut self, gpu: &Gpu, renderer: &mut ChromeRenderer, key: u16, ctrl: bool, shift: bool) {
        self.dirty = true;
        let typing = self.editor.typing().is_some();
        let letter = |c: u8| key == u16::from(c);
        match (ctrl, shift) {
            (true, false) if letter(b'Z') => self.editor.undo(),
            (true, true) if letter(b'Z') => self.editor.redo(),
            (true, _) if letter(b'Y') => self.editor.redo(),
            (true, _) if letter(b'C') && !typing => self.copy(gpu, renderer),
            (true, _) if letter(b'S') => {
                self.editor.finish_text();
                self.save(gpu, renderer);
            }
            (true, _) if letter(b'P') => self.pinned = self.export(gpu, renderer),
            (true, _) if letter(b'0') => {
                self.camera.fit();
                self.show_zoom();
            }
            (true, _) if letter(b'1') => {
                self.camera
                    .actual_size(self.shown_area(), self.toolbar.canvas);
                self.show_zoom();
            }
            (true, _) if key == VK_OEM_PLUS.0 => self.zoom_by(ZOOM_STEP),
            (true, _) if key == VK_OEM_MINUS.0 => self.zoom_by(1.0 / ZOOM_STEP),
            (false, _) if key == VK_ESCAPE.0 => {
                if self.styling {
                    self.styling = false;
                } else if typing {
                    self.editor.finish_text();
                } else if self.editor.selected().is_some() {
                    self.editor.deselect();
                } else {
                    self.request_close();
                }
            }
            (false, _) if typing => {
                if key == VK_RETURN.0 {
                    self.editor.finish_text();
                } else if key == VK_BACK.0 {
                    self.editor.backspace();
                }
            }
            (false, _) if key == VK_SPACE.0 => {
                self.space_held = true;
                self.update_cursor();
            }
            (false, _) if key == VK_DELETE.0 || key == VK_BACK.0 => self.editor.delete_selected(),
            (false, _) if nudge_for_key(key).is_some() => {
                let step = if shift { 10.0 } else { 1.0 };
                if let Some(direction) = nudge_for_key(key) {
                    self.editor.nudge(direction * step);
                }
            }
            (false, false) => {
                if let Some(tool) = tool_for_key(key) {
                    if tool == Tool::Pixelate && self.editor.tool() == Tool::Pixelate {
                        self.editor.toggle_redact_style();
                    } else {
                        self.editor.set_tool(tool);
                    }
                } else if let Some(index) = color_for_key(key) {
                    self.editor.set_color(index);
                }
            }
            _ => {}
        }
    }

    /// The picture as the user asked to pin it to the screen since the last call.
    pub fn take_pinned(&mut self) -> Option<Frame> {
        self.pinned.take()
    }

    fn export(&mut self, gpu: &Gpu, renderer: &mut ChromeRenderer) -> Option<Frame> {
        self.editor.finish_text();
        match self.painter.export(gpu, renderer, self.editor.document()) {
            Ok(image) => Some(image),
            Err(error) => {
                tracing::error!(%error, "could not render the edited screenshot");
                None
            }
        }
    }

    fn copy(&mut self, gpu: &Gpu, renderer: &mut ChromeRenderer) {
        let Some(image) = self.export(gpu, renderer) else {
            return;
        };
        match glint_output::copy_image(&image) {
            Ok(()) => self.show_toast(self.text.copied.to_owned()),
            Err(error) => tracing::error!(%error, "could not copy the edited screenshot"),
        }
    }

    /// Writes the edited screenshot over its file; returns whether it was saved.
    fn save(&mut self, gpu: &Gpu, renderer: &mut ChromeRenderer) -> bool {
        let Some(image) = self.export(gpu, renderer) else {
            return false;
        };
        match glint_output::replace_png(&image, &self.path) {
            Ok(()) => {
                self.saved = self.editor.document().contents.clone();
                self.show_toast(self.text.saved.to_owned());
                tracing::info!(path = %self.path.display(), "edited screenshot saved");
                true
            }
            Err(error) => {
                tracing::error!(%error, "could not save the edited screenshot");
                self.show_toast(self.text.save_failed.to_owned());
                false
            }
        }
    }

    /// Closes at once when nothing is unsaved, otherwise asks first.
    fn request_close(&mut self) {
        self.editor.finish_text();
        self.drawing = false;
        self.panning = None;
        if self.editor.document().contents == self.saved {
            self.closing = true;
        } else {
            self.prompt = Some(Prompt::new(self.text.prompt));
            self.dirty = true;
        }
    }

    fn show_toast(&mut self, message: String) {
        self.toast = Some((message, Instant::now()));
        self.dirty = true;
    }

    /// Keeps a frame timer running while something on screen is still changing.
    fn keep_timer(&self) {
        let animating =
            self.toast.is_some() || self.prompt.as_ref().is_some_and(Prompt::is_animating);
        // SAFETY: a timer owned by this window.
        unsafe {
            if animating {
                SetTimer(Some(self.hwnd), FRAME_TIMER, 16, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), FRAME_TIMER);
            }
        }
    }

    fn update_cursor(&mut self) {
        let shape = match self.pointer {
            _ if self.space_held || self.panning.is_some() => IDC_HAND,
            Some(point)
                if self.toolbar.covers(point)
                    || (self.styling && self.style_panel.covers(point)) =>
            {
                IDC_ARROW
            }
            Some(point) => {
                self.sync_tolerance();
                let image = self.view().to_image(point);
                let editor = &self.editor;
                match editor.handle_at(image) {
                    Some(handle) => handle_cursor(handle),
                    None => match editor.tool() {
                        Tool::Select
                            if editor.document().hit(image, editor.tolerance).is_some() =>
                        {
                            IDC_SIZEALL
                        }
                        Tool::Select => IDC_ARROW,
                        Tool::Text => IDC_IBEAM,
                        _ => IDC_CROSS,
                    },
                }
            }
            None => IDC_ARROW,
        };
        // SAFETY: loads a shared system cursor.
        if let Ok(cursor) = unsafe { LoadCursorW(None, shape) } {
            CURSOR.set(cursor.0 as isize);
            // SAFETY: makes it current right away.
            unsafe { SetCursor(Some(cursor)) };
        }
    }

    fn resize(&mut self, gpu: &Gpu) {
        let (width, height) = client_size(self.hwnd);
        if width == 0 || height == 0 || (width, height) == self.size {
            self.dirty = true;
            return;
        }
        self.size = (width, height);
        if let Some(surface) = &self.surface
            && let Err(error) = gpu.configure_surface(surface, width, height)
        {
            tracing::error!(%error, "could not resize the editor surface");
        }
        self.toolbar =
            Toolbar::layout(f64::from(width), f64::from(height), window_scale(self.hwnd));
        self.dirty = true;
    }

    fn render(&mut self, gpu: &Gpu, renderer: &mut ChromeRenderer) -> Result<(), EditorError> {
        let (width, height) = self.size;
        if width == 0 || height == 0 {
            return Ok(());
        }
        if let Err(error) = self.painter.prepare(gpu, renderer, self.editor.document()) {
            tracing::error!(%error, "glass drops could not be rendered");
        }
        let scene = self.compose();
        let view = self.layer_view(gpu);
        renderer.render_to_view(gpu, &scene, &view, width, height)?;
        let Some(surface) = &self.surface else {
            return Ok(());
        };
        let (wgpu::CurrentSurfaceTexture::Success(output)
        | wgpu::CurrentSurfaceTexture::Suboptimal(output)) = surface.get_current_texture()
        else {
            self.resize(gpu);
            return Ok(());
        };
        let target = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("editor"),
            });
        self.blitter.copy(&gpu.device, &mut encoder, &view, &target);
        gpu.queue.submit([encoder.finish()]);
        gpu.queue.present(output);
        Ok(())
    }

    fn layer_view(&mut self, gpu: &Gpu) -> wgpu::TextureView {
        let (width, height) = self.size;
        if let Some((_, view, w, h)) = &self.layer
            && (*w, *h) == (width, height)
        {
            return view.clone();
        }
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("editor layer"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        self.layer = Some((texture, view.clone(), width, height));
        view
    }

    fn compose(&mut self) -> Scene {
        let mut scene = Scene::new();
        let (width, height) = (f64::from(self.size.0), f64::from(self.size.1));
        let window = Rect::new(0.0, 0.0, width, height);
        scene.fill(Fill::NonZero, Affine::IDENTITY, BACKGROUND, None, &window);

        let view = self.view();
        let shown = view.to_screen(self.shown_area());
        let s = self.toolbar.scale;
        scene.draw_blurred_rounded_rect(
            Affine::translate((0.0, 6.0 * s)),
            shown,
            CANVAS_SHADOW,
            2.0 * s,
            18.0 * s,
        );
        let cropping = self.editor.tool() == Tool::Crop;
        let overlay = Overlay {
            selected: self.editor.selected(),
            typing: self.editor.typing(),
            pixel: 1.0 / view.zoom,
            whole_image: cropping,
            window: Some(window),
        };
        self.painter
            .paint(&mut scene, self.editor.document(), view.transform, overlay);
        if cropping && let Some(crop) = self.editor.document().contents.crop {
            dim_outside(&mut scene, shown, view.to_screen(crop), s);
        }

        self.toolbar.draw(
            &mut scene,
            &mut self.typesetter,
            ToolbarState {
                tool: self.editor.tool(),
                color: self.editor.color(),
                weight: self.editor.weight(),
                can_undo: self.editor.can_undo(),
                can_redo: self.editor.can_redo(),
                beautified: self.editor.document().contents.beautify.is_some(),
                styling: self.styling,
                solid_redact: self.editor.solid_redact(),
                hovered: self.hovered,
            },
        );
        if self.styling {
            self.layout_style_panel();
            self.style_panel.draw(
                &mut scene,
                &mut self.typesetter,
                self.text.style,
                self.editor.document().contents.beautify,
                self.style_hovered,
                s,
            );
        }
        if let Some((message, shown_at)) = self.toast.clone() {
            self.draw_toast(&mut scene, &message, shown_at.elapsed());
        }
        if let Some(prompt) = &mut self.prompt {
            prompt.draw(&mut scene, &mut self.typesetter, (width, height), s);
        }
        scene
    }

    fn layout_style_panel(&mut self) {
        let Some(anchor) = self
            .toolbar
            .controls
            .iter()
            .find(|(control, _)| *control == Control::Beautify)
            .map(|(_, rect)| *rect)
        else {
            return;
        };
        let window = Rect::new(0.0, 0.0, f64::from(self.size.0), f64::from(self.size.1));
        self.style_panel.layout(anchor, window, self.toolbar.scale);
    }

    fn draw_toast(&mut self, scene: &mut Scene, message: &str, age: Duration) {
        let s = self.toolbar.scale;
        let remaining = TOAST_TIME.saturating_sub(age).as_secs_f32();
        let alpha = (remaining / 0.3).min(1.0);
        let line = self.typesetter.line(
            message,
            TextStyle {
                size: 13.0,
                weight: FontWeight::MEDIUM,
                tabular: true,
            },
            s,
        );
        let size = line.size();
        let center = Point::new(
            self.toolbar.actions.center().x,
            self.toolbar.actions.y0 - 28.0 * s,
        );
        let pill = Rect::from_center_size(center, (size.width + 28.0 * s, size.height + 14.0 * s));
        let shape = RoundedRect::from_rect(pill, pill.height() / 2.0);
        scene.fill(
            Fill::NonZero,
            Affine::IDENTITY,
            Color::from_rgba8(38, 38, 41, 240).multiply_alpha(alpha),
            None,
            &shape,
        );
        line.draw_centered(scene, center, Color::WHITE.multiply_alpha(alpha));
    }
}

fn dim_outside(scene: &mut Scene, shown: Rect, kept: Rect, s: f64) {
    let mut outside = BezPath::new();
    for rect in [shown, kept] {
        outside.move_to((rect.x0, rect.y0));
        outside.line_to((rect.x1, rect.y0));
        outside.line_to((rect.x1, rect.y1));
        outside.line_to((rect.x0, rect.y1));
        outside.close_path();
    }
    scene.fill(Fill::EvenOdd, Affine::IDENTITY, CROP_DIM, None, &outside);
    scene.stroke(
        &Stroke::new(1.5 * s),
        Affine::IDENTITY,
        Color::WHITE,
        None,
        &kept,
    );
}

impl Drop for EditorWindow {
    fn drop(&mut self) {
        self.surface = None;
        // SAFETY: the surface presenting into the window is gone; the window is this value's.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), FRAME_TIMER);
            let _ = DestroyWindow(self.hwnd);
        }
        let _ = take_inputs(self.hwnd);
    }
}

fn handle_cursor(handle: Handle) -> PCWSTR {
    match handle {
        Handle::Box { x, y } if x == y => IDC_SIZENWSE,
        Handle::Box { x, y } if x == -y => IDC_SIZENESW,
        Handle::Box { x: 0, .. } => IDC_SIZENS,
        Handle::Box { .. } => IDC_SIZEWE,
        Handle::Start | Handle::End | Handle::Bend => IDC_SIZEALL,
    }
}

fn nudge_for_key(key: u16) -> Option<Vec2> {
    match key {
        k if k == VK_LEFT.0 => Some(Vec2::new(-1.0, 0.0)),
        k if k == VK_RIGHT.0 => Some(Vec2::new(1.0, 0.0)),
        k if k == VK_UP.0 => Some(Vec2::new(0.0, -1.0)),
        k if k == VK_DOWN.0 => Some(Vec2::new(0.0, 1.0)),
        _ => None,
    }
}

fn tool_for_key(key: u16) -> Option<Tool> {
    let tool = match u8::try_from(key).ok()? {
        b'V' => Tool::Select,
        b'A' => Tool::Arrow,
        b'R' => Tool::Rect,
        b'E' => Tool::Ellipse,
        b'L' => Tool::Line,
        b'H' => Tool::Marker,
        b'P' => Tool::Freehand,
        b'T' => Tool::Text,
        b'N' => Tool::Counter,
        b'B' => Tool::Pixelate,
        b'S' => Tool::Spotlight,
        b'M' => Tool::Lens,
        b'C' => Tool::Crop,
        _ => return None,
    };
    Some(tool)
}

fn color_for_key(key: u16) -> Option<usize> {
    let digit = u8::try_from(key).ok()?.checked_sub(b'1')?;
    (usize::from(digit) < crate::PALETTE.len()).then_some(usize::from(digit))
}

fn title(path: &Path) -> String {
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    format!("{name} — Glint")
}

fn window_scale(hwnd: HWND) -> f64 {
    // SAFETY: queries this window's DPI.
    f64::from(unsafe { GetDpiForWindow(hwnd) }.max(96)) / 96.0
}

fn client_size(hwnd: HWND) -> (u32, u32) {
    let mut rect = RECT::default();
    // SAFETY: fills `rect` for a live window.
    let _ = unsafe { GetClientRect(hwnd, &raw mut rect) };
    (
        u32::try_from(rect.right - rect.left).unwrap_or(0),
        u32::try_from(rect.bottom - rect.top).unwrap_or(0),
    )
}

fn create_window(
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    title: &str,
) -> Result<HWND, EditorError> {
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    let win32 = |call| move |source| EditorError::Win32 { call, source };
    // SAFETY: registers the class once and creates a window owned by this thread.
    unsafe {
        let instance = GetModuleHandleW(None).map_err(win32("GetModuleHandleW"))?;
        let registered = *REGISTERED.get_or_init(|| {
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(window_proc),
                hInstance: instance.into(),
                lpszClassName: CLASS,
                ..WNDCLASSEXW::default()
            };
            RegisterClassExW(&raw const class) != 0
        });
        if !registered {
            return Err(EditorError::Win32 {
                call: "RegisterClassExW",
                source: windows::core::Error::from_thread(),
            });
        }
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            &HSTRING::from(title),
            WS_OVERLAPPEDWINDOW,
            x,
            y,
            width,
            height,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .map_err(win32("CreateWindowExW"))?;
        let dark: i32 = 1;
        let caption = CAPTION;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast(),
            size_of::<i32>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR,
            (&raw const caption).cast(),
            size_of::<COLORREF>() as u32,
        );
        let _ = SetWindowTextW(hwnd, &HSTRING::from(title));
        Ok(hwnd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_pick_tools_and_digits_pick_colours() {
        assert_eq!(tool_for_key(u16::from(b'A')), Some(Tool::Arrow));
        assert_eq!(tool_for_key(u16::from(b'B')), Some(Tool::Pixelate));
        assert_eq!(tool_for_key(u16::from(b'Q')), None);
        assert_eq!(tool_for_key(0x1_00), None);
        let mut keys: Vec<Tool> = b"VAREL HPTNBSMC"
            .iter()
            .filter_map(|&k| tool_for_key(u16::from(k)))
            .collect();
        keys.dedup();
        assert_eq!(keys.len(), Tool::ALL.len(), "every tool has a key");
        assert_eq!(color_for_key(u16::from(b'1')), Some(0));
        assert_eq!(color_for_key(u16::from(b'8')), Some(7));
        assert_eq!(color_for_key(u16::from(b'9')), None);
        assert_eq!(color_for_key(u16::from(b'0')), None);
    }

    #[test]
    fn arrow_keys_nudge_and_handles_pick_matching_cursors() {
        assert_eq!(nudge_for_key(VK_LEFT.0), Some(Vec2::new(-1.0, 0.0)));
        assert_eq!(nudge_for_key(VK_DOWN.0), Some(Vec2::new(0.0, 1.0)));
        assert_eq!(nudge_for_key(u16::from(b'A')), None);
        assert_eq!(handle_cursor(Handle::Box { x: 1, y: 1 }), IDC_SIZENWSE);
        assert_eq!(handle_cursor(Handle::Box { x: 1, y: -1 }), IDC_SIZENESW);
        assert_eq!(handle_cursor(Handle::Box { x: 0, y: 1 }), IDC_SIZENS);
        assert_eq!(handle_cursor(Handle::Box { x: -1, y: 0 }), IDC_SIZEWE);
        assert_eq!(handle_cursor(Handle::Bend), IDC_SIZEALL);
    }

    #[test]
    fn characters_outside_the_bmp_are_joined() {
        assert_eq!(decode_char(u16::from(b'a')), Some('a'));
        assert_eq!(decode_char(0xD83D), None);
        assert_eq!(decode_char(0xDE00), Some('😀'));
        assert_eq!(decode_char(0xDE00), None, "a lone low half is dropped");
    }

    #[test]
    fn title_names_the_file() {
        assert_eq!(
            title(Path::new(r"C:\x\Screenshot 1.png")),
            "Screenshot 1.png — Glint"
        );
    }

    #[test]
    fn both_languages_spell_out_the_prompt() {
        for text in [&EditorText::ENGLISH, &EditorText::RUSSIAN] {
            for words in [
                text.prompt.title,
                text.prompt.body,
                text.prompt.save,
                text.prompt.discard,
                text.prompt.cancel,
            ] {
                assert_ne!(words, "");
            }
        }
    }
}
