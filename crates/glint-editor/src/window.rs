use std::cell::{Cell, RefCell};
use std::num::NonZeroIsize;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use glint_capture::Frame;
use glint_render::{ChromeRenderer, FontWeight, Gpu, TextStyle, Typesetter};
use vello::Scene;
use vello::kurbo::{Affine, Point, Rect, RoundedRect, Stroke};
use vello::peniko::{Color, Fill};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DELETE,
    VK_ESCAPE, VK_RETURN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, HCURSOR, IDC_ARROW, IDC_CROSS,
    IDC_IBEAM, IDC_SIZEALL, IDNO, IDYES, KillTimer, LoadCursorW, MB_ICONQUESTION, MB_YESNOCANCEL,
    MINMAXINFO, MessageBoxW, RegisterClassExW, SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER, SetCursor,
    SetForegroundWindow, SetTimer, SetWindowPos, SetWindowTextW, ShowWindow, WINDOW_EX_STYLE,
    WM_CHAR, WM_CLOSE, WM_DPICHANGED, WM_ERASEBKGND, WM_GETMINMAXINFO, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_PAINT, WM_SETCURSOR, WM_SIZE, WM_TIMER, WNDCLASSEXW,
    WS_OVERLAPPEDWINDOW,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::toolbar::{Control, Toolbar, ToolbarState};
use crate::view::View;
use crate::{Contents, Document, Editor, Modifiers, Overlay, Painter, Tool};

const CLASS: PCWSTR = w!("GlintEditor");
const BACKGROUND: Color = Color::from_rgb8(28, 28, 30);
/// The title bar matches the background, as COLORREF (0x00BBGGRR).
const CAPTION: COLORREF = COLORREF(0x001E_1C1C);
const CROP_DIM: Color = Color::from_rgba8(0, 0, 0, 150);
const CANVAS_SHADOW: Color = Color::from_rgba8(0, 0, 0, 120);
const TOAST_TIMER: usize = 1;
const TOAST_TIME: Duration = Duration::from_millis(1400);
const MIN_SIZE: (f64, f64) = (720.0, 480.0);

/// Words the editor shows.
#[derive(Debug)]
pub struct EditorText {
    pub copied: &'static str,
    pub saved: &'static str,
    pub save_failed: &'static str,
    pub unsaved_title: &'static str,
    pub unsaved_body: &'static str,
}

impl EditorText {
    pub const ENGLISH: Self = Self {
        copied: "Copied",
        saved: "Saved",
        save_failed: "Could not save",
        unsaved_title: "Glint",
        unsaved_body: "Save your changes to the screenshot?",
    };
    pub const RUSSIAN: Self = Self {
        copied: "Скопировано",
        saved: "Сохранено",
        save_failed: "Не удалось сохранить",
        unsaved_title: "Glint",
        unsaved_body: "Сохранить изменения в снимке?",
    };
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum WindowInput {
    Down(Point),
    Move(Point),
    Up(Point),
    Key { key: u16, ctrl: bool, shift: bool },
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

fn point(lparam: LPARAM) -> Point {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "signed words of the position"
    )]
    let (x, y) = (
        (lparam.0 & 0xFFFF) as i16,
        ((lparam.0 >> 16) & 0xFFFF) as i16,
    );
    Point::new(f64::from(x), f64::from(y))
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

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let input = match message {
        WM_LBUTTONDOWN => {
            // SAFETY: keeps drags going when the pointer leaves the window.
            unsafe { SetCapture(hwnd) };
            Some(WindowInput::Down(point(lparam)))
        }
        WM_LBUTTONUP => {
            // SAFETY: ends the capture taken on button down.
            let _ = unsafe { ReleaseCapture() };
            Some(WindowInput::Up(point(lparam)))
        }
        WM_MOUSEMOVE => Some(WindowInput::Move(point(lparam))),
        WM_KEYDOWN => Some(WindowInput::Key {
            key: (wparam.0 & 0xFFFF) as u16,
            ctrl: key_down(VK_CONTROL),
            shift: key_down(VK_SHIFT),
        }),
        WM_CHAR => decode_char((wparam.0 & 0xFFFF) as u16).map(WindowInput::Char),
        WM_SIZE => Some(WindowInput::Resized),
        WM_PAINT => {
            // SAFETY: the editor repaints the whole window from its own state.
            let _ = unsafe { ValidateRect(Some(hwnd), None) };
            Some(WindowInput::Paint)
        }
        WM_TIMER => Some(WindowInput::Timer),
        WM_CLOSE => Some(WindowInput::Close),
        WM_ERASEBKGND => return LRESULT(1),
        WM_SETCURSOR if (lparam.0 & 0xFFFF) == 1 => {
            let cursor = CURSOR.get();
            if cursor != 0 {
                // SAFETY: a shared system cursor loaded by `cursor_for`.
                unsafe { SetCursor(Some(HCURSOR(cursor as *mut _))) };
                return LRESULT(1);
            }
            None
        }
        WM_GETMINMAXINFO => {
            // SAFETY: lparam points at the MINMAXINFO for this window.
            unsafe {
                let scale = f64::from(GetDpiForWindow(hwnd).max(96)) / 96.0;
                let info = &mut *(lparam.0 as *mut MINMAXINFO);
                info.ptMinTrackSize.x = (MIN_SIZE.0 * scale) as i32;
                info.ptMinTrackSize.y = (MIN_SIZE.1 * scale) as i32;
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
            Some(WindowInput::Resized)
        }
        _ => None,
    };
    if let Some(input) = input {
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

/// A window editing one screenshot.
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
    path: PathBuf,
    text: &'static EditorText,
    saved: Contents,
    hovered: Option<Control>,
    pressed: Option<Control>,
    drawing: bool,
    toast: Option<(&'static str, Instant)>,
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
        let window_scale = window_scale(hwnd);
        let window = Self {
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
                window_scale,
            ),
            path: path.to_owned(),
            text,
            saved: Contents::default(),
            hovered: None,
            pressed: None,
            drawing: false,
            toast: None,
            dirty: true,
        };
        // SAFETY: shows the window this value owns.
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
        window.update_cursor(None);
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

    /// Handles what the window received, redraws when needed, and reports a close.
    pub fn update(&mut self, gpu: &Gpu, renderer: &mut ChromeRenderer) -> Option<EditorEvent> {
        for input in take_inputs(self.hwnd) {
            match input {
                WindowInput::Down(point) => self.pointer_down(point),
                WindowInput::Move(point) => self.pointer_move(point),
                WindowInput::Up(point) => self.pointer_up(gpu, renderer, point),
                WindowInput::Key { key, ctrl, shift } => {
                    if self.key(gpu, renderer, key, ctrl, shift) {
                        return Some(EditorEvent::Closed);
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
                WindowInput::Close => {
                    if self.close_requested(gpu, renderer) {
                        return Some(EditorEvent::Closed);
                    }
                }
            }
        }
        if self
            .toast
            .is_some_and(|(_, shown)| shown.elapsed() > TOAST_TIME)
        {
            self.toast = None;
            // SAFETY: stops this window's toast timer.
            let _ = unsafe { KillTimer(Some(self.hwnd), TOAST_TIMER) };
            self.dirty = true;
        }
        if self.dirty {
            if let Err(error) = self.render(gpu, renderer) {
                tracing::error!(%error, "editor frame failed");
            }
            self.dirty = false;
        }
        None
    }

    fn view(&self) -> View {
        View::fit(self.shown_area(), self.toolbar.canvas)
    }

    fn shown_area(&self) -> Rect {
        let document = self.editor.document();
        if self.editor.tool() == Tool::Crop {
            document.bounds()
        } else {
            document.visible()
        }
    }

    fn modifiers() -> Modifiers {
        Modifiers {
            shift: key_down(VK_SHIFT),
        }
    }

    fn pointer_down(&mut self, point: Point) {
        if let Some(control) = self.toolbar.hit(point) {
            self.pressed = Some(control);
        } else if !self.toolbar.covers(point) {
            let view = self.view();
            self.editor.tolerance = 6.0 / view.zoom;
            self.editor
                .pointer_down(view.to_image(point), Self::modifiers());
            self.drawing = true;
        }
        self.dirty = true;
    }

    fn pointer_move(&mut self, point: Point) {
        if self.drawing {
            let image = self.view().to_image(point);
            self.editor.pointer_move(image, Self::modifiers());
            self.dirty = true;
        }
        let hovered = self.toolbar.hit(point);
        if hovered != self.hovered {
            self.hovered = hovered;
            self.dirty = true;
        }
        self.update_cursor(Some(point));
    }

    fn pointer_up(&mut self, gpu: &Gpu, renderer: &mut ChromeRenderer, point: Point) {
        if self.drawing {
            self.drawing = false;
            let image = self.view().to_image(point);
            self.editor.pointer_up(image, Self::modifiers());
        } else if let Some(control) = self.pressed.take()
            && self.toolbar.hit(point) == Some(control)
        {
            self.activate(gpu, renderer, control);
        }
        self.pressed = None;
        self.dirty = true;
    }

    fn activate(&mut self, gpu: &Gpu, renderer: &mut ChromeRenderer, control: Control) {
        match control {
            Control::Tool(tool) => self.editor.set_tool(tool),
            Control::Color(index) => self.editor.set_color(index),
            Control::Weight(index) => self.editor.set_weight(index),
            Control::Undo => self.editor.undo(),
            Control::Redo => self.editor.redo(),
            Control::Copy => self.copy(gpu, renderer),
            Control::Save => {
                self.save(gpu, renderer);
            }
        }
        self.dirty = true;
    }

    /// Handles a key; returns whether the window should close.
    fn key(
        &mut self,
        gpu: &Gpu,
        renderer: &mut ChromeRenderer,
        key: u16,
        ctrl: bool,
        shift: bool,
    ) -> bool {
        self.dirty = true;
        let typing = self.editor.typing().is_some();
        match (key, ctrl, shift) {
            (k, true, false) if k == u16::from(b'Z') => self.editor.undo(),
            (k, true, true) if k == u16::from(b'Z') => self.editor.redo(),
            (k, true, _) if k == u16::from(b'Y') => self.editor.redo(),
            (k, true, _) if k == u16::from(b'C') && !typing => self.copy(gpu, renderer),
            (k, true, _) if k == u16::from(b'S') => {
                self.editor.finish_text();
                self.save(gpu, renderer);
            }
            (k, false, _) if k == VK_ESCAPE.0 => {
                if typing {
                    self.editor.finish_text();
                } else if self.editor.selected().is_some() {
                    self.editor.set_tool(self.editor.tool());
                } else {
                    return self.close_requested(gpu, renderer);
                }
            }
            (k, false, _) if k == VK_RETURN.0 && typing => self.editor.finish_text(),
            (k, false, _) if k == VK_BACK.0 && typing => self.editor.backspace(),
            (k, false, _) if (k == VK_DELETE.0 || k == VK_BACK.0) && !typing => {
                self.editor.delete_selected();
            }
            (k, false, false) if !typing => {
                if let Some(tool) = tool_for_key(k) {
                    self.editor.set_tool(tool);
                } else if let Some(index) = color_for_key(k) {
                    self.editor.set_color(index);
                }
            }
            _ => {}
        }
        false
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
            Ok(()) => self.show_toast(self.text.copied),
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
                self.show_toast(self.text.saved);
                tracing::info!(path = %self.path.display(), "edited screenshot saved");
                true
            }
            Err(error) => {
                tracing::error!(%error, "could not save the edited screenshot");
                self.show_toast(self.text.save_failed);
                false
            }
        }
    }

    /// Asks about unsaved changes; returns whether the window may close.
    fn close_requested(&mut self, gpu: &Gpu, renderer: &mut ChromeRenderer) -> bool {
        self.editor.finish_text();
        if self.editor.document().contents == self.saved {
            return true;
        }
        // SAFETY: a modal question owned by this window.
        let answer = unsafe {
            MessageBoxW(
                Some(self.hwnd),
                &HSTRING::from(self.text.unsaved_body),
                &HSTRING::from(self.text.unsaved_title),
                MB_YESNOCANCEL | MB_ICONQUESTION,
            )
        };
        match answer {
            IDYES => self.save(gpu, renderer),
            IDNO => true,
            _ => false,
        }
    }

    fn show_toast(&mut self, message: &'static str) {
        self.toast = Some((message, Instant::now()));
        // SAFETY: a timer on this window that wakes it to fade the toast out.
        unsafe { SetTimer(Some(self.hwnd), TOAST_TIMER, 50, None) };
        self.dirty = true;
    }

    fn update_cursor(&self, point: Option<Point>) {
        let shape = match point {
            Some(point) if self.toolbar.covers(point) => IDC_ARROW,
            Some(point) => match self.editor.tool() {
                Tool::Select => {
                    let image = self.view().to_image(point);
                    if self
                        .editor
                        .document()
                        .hit(image, 6.0 / self.view().zoom)
                        .is_some()
                    {
                        IDC_SIZEALL
                    } else {
                        IDC_ARROW
                    }
                }
                Tool::Text => IDC_IBEAM,
                _ => IDC_CROSS,
            },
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
        let (width, height) = self.size;
        let window = Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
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
        };
        self.painter
            .paint(&mut scene, self.editor.document(), view.transform, overlay);
        if cropping && let Some(crop) = self.editor.document().contents.crop {
            let kept = view.to_screen(crop);
            let mut outside = vello::kurbo::BezPath::new();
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

        self.toolbar.draw(
            &mut scene,
            &mut self.typesetter,
            ToolbarState {
                tool: self.editor.tool(),
                color: self.editor.color(),
                weight: self.editor.weight(),
                can_undo: self.editor.can_undo(),
                can_redo: self.editor.can_redo(),
                hovered: self.hovered,
            },
        );
        if let Some((message, shown_at)) = self.toast {
            self.draw_toast(&mut scene, message, shown_at.elapsed());
        }
        scene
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
                tabular: false,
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

impl Drop for EditorWindow {
    fn drop(&mut self) {
        self.surface = None;
        // SAFETY: the surface presenting into the window is gone; the window is this value's.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TOAST_TIMER);
            let _ = DestroyWindow(self.hwnd);
        }
        let _ = take_inputs(self.hwnd);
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
        let mut keys: Vec<Tool> = b"VAREL HPTNBC"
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
}
