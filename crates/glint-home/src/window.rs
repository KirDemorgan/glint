use std::cell::RefCell;
use std::num::NonZeroIsize;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use glint_render::{ChromeRenderer, FontWeight, Gpu, TextStyle, Typesetter};
use glint_shell::{Hotkey, Modifiers, Settings};
use vello::Scene;
use vello::kurbo::{
    Affine, BezPath, Cap, Circle, Join, Line, Point, Rect, RoundedRect, Shape, Stroke,
};
use vello::peniko::{
    Blob, Color, Fill, Gradient, ImageAlphaType, ImageBrush, ImageData, ImageFormat,
};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LWIN,
    VK_MENU, VK_NEXT, VK_PRIOR, VK_RWIN, VK_SHIFT, VK_SNAPSHOT, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, IDC_ARROW, IDC_HAND,
    LoadCursorW, PostMessageW, RegisterClassExW, SW_SHOW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER,
    SetCursor, SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_DPICHANGED,
    WM_ERASEBKGND, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_PAINT, WM_SETCURSOR, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_XBUTTONUP, WNDCLASSEXW, WS_CAPTION,
    WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::cache::Cache;
use crate::day::{self, DayText};
use crate::gallery::Gallery;
use crate::layout::{Control, Layout, RECENT_COUNT, Row, Switch};
use crate::loader::{Loader, Picture};
use crate::recent::{self, Shot};

const CLASS: PCWSTR = w!("GlintHome");
const BACKGROUND: Color = Color::from_rgb8(28, 28, 30);
const CAPTION: COLORREF = COLORREF(0x001E_1C1C);
const GROUP: Color = Color::from_rgba8(255, 255, 255, 12);
const DIVIDER: Color = Color::from_rgba8(255, 255, 255, 14);
const LABEL: Color = Color::from_rgba8(240, 240, 245, 235);
const SECONDARY: Color = Color::from_rgba8(235, 235, 240, 130);
const FIELD: Color = Color::from_rgba8(255, 255, 255, 18);
const FIELD_HOVER: Color = Color::from_rgba8(255, 255, 255, 32);
/// Posted by the loader once a thumbnail is ready.
const WM_THUMBNAIL: u32 = WM_APP + 1;
/// Distance of one wheel notch or arrow key, in logical pixels.
const SCROLL_STEP: f64 = 102.0;
const TRACK: Color = Color::from_rgba8(255, 255, 255, 30);

/// Words the window shows.
#[derive(Debug)]
pub struct HomeText {
    pub title: &'static str,
    pub capture: &'static str,
    pub capture_hint: &'static str,
    pub recent: &'static str,
    pub no_recent: &'static str,
    pub all_shots: &'static str,
    pub day: DayText,
    pub settings: &'static str,
    pub hotkey: &'static str,
    pub press_keys: &'static str,
    pub autostart: &'static str,
    pub clipboard: &'static str,
    pub save: &'static str,
    pub preview: &'static str,
    pub flash: &'static str,
    pub sound: &'static str,
    pub updates: &'static str,
    pub folder: &'static str,
    pub open: &'static str,
}

impl HomeText {
    pub const ENGLISH: Self = Self {
        title: "Glint",
        capture: "Take a screenshot",
        capture_hint: "A region, a window or the whole screen",
        recent: "Recent",
        no_recent: "Your screenshots will appear here",
        all_shots: "All screenshots",
        day: DayText {
            locale: "en-US",
            today: "Today",
            yesterday: "Yesterday",
            format: "MMMM d",
            format_with_year: "MMMM d, yyyy",
        },
        settings: "Settings",
        hotkey: "Screenshot shortcut",
        press_keys: "Press keys…",
        autostart: "Start with Windows",
        clipboard: "Copy to clipboard",
        save: "Save to the Screenshots folder",
        preview: "Show the preview card",
        flash: "Flash on capture",
        sound: "Shutter sound",
        updates: "Check for updates",
        folder: "Screenshots folder",
        open: "Open",
    };
    pub const RUSSIAN: Self = Self {
        title: "Glint",
        capture: "Сделать снимок",
        capture_hint: "Область, окно или весь экран",
        recent: "Недавние",
        no_recent: "Здесь появятся ваши снимки",
        all_shots: "Все снимки",
        day: DayText {
            locale: "ru-RU",
            today: "Сегодня",
            yesterday: "Вчера",
            format: "d MMMM",
            format_with_year: "d MMMM yyyy",
        },
        settings: "Настройки",
        hotkey: "Клавиша снимка",
        press_keys: "Нажмите сочетание…",
        autostart: "Запускать вместе с Windows",
        clipboard: "Копировать в буфер обмена",
        save: "Сохранять в папку снимков",
        preview: "Показывать карточку",
        flash: "Вспышка при снимке",
        sound: "Звук затвора",
        updates: "Проверять обновления",
        folder: "Папка снимков",
        open: "Открыть",
    };

    fn switch(&self, switch: Switch) -> &'static str {
        match switch {
            Switch::Autostart => self.autostart,
            Switch::Clipboard => self.clipboard,
            Switch::Save => self.save,
            Switch::Preview => self.preview,
            Switch::Flash => self.flash,
            Switch::Sound => self.sound,
            Switch::Updates => self.updates,
        }
    }
}

/// What the window asks of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HomeEvent {
    Capture,
    Open(PathBuf),
    /// The preferences changed; the app saves and applies them.
    Settings(Settings),
    Autostart(bool),
    /// Install the newer version the window offers.
    Update,
    OpenFolder,
    /// The shortcut field is listening, so the global hotkey must step aside.
    RecordingHotkey(bool),
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Input {
    Down(Point),
    Move(Point),
    Up(Point),
    Key {
        key: u16,
        pressed: bool,
    },
    /// Notches of the wheel, positive away from the user.
    Wheel(f64),
    /// The mouse button that goes back.
    Back,
    Paint,
    Resized,
    Close,
}

thread_local! {
    static INPUTS: RefCell<Vec<(isize, Input)>> = const { RefCell::new(Vec::new()) };
    static HAND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn take_inputs(hwnd: HWND) -> Vec<Input> {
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
        reason = "signed words of a position"
    )]
    let (x, y) = (
        (lparam.0 & 0xFFFF) as i16,
        ((lparam.0 >> 16) & 0xFFFF) as i16,
    );
    Point::new(f64::from(x), f64::from(y))
}

fn classify(message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<Input> {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "virtual-key codes fit 16 bits"
    )]
    let key = wparam.0 as u16;
    Some(match message {
        WM_LBUTTONDOWN => Input::Down(point(lparam)),
        WM_LBUTTONUP => Input::Up(point(lparam)),
        WM_MOUSEMOVE => Input::Move(point(lparam)),
        WM_KEYDOWN | WM_SYSKEYDOWN => Input::Key { key, pressed: true },
        WM_KEYUP | WM_SYSKEYUP => Input::Key {
            key,
            pressed: false,
        },
        WM_MOUSEWHEEL => Input::Wheel(f64::from((wparam.0 >> 16) as u16 as i16) / 120.0),
        WM_XBUTTONUP if (wparam.0 >> 16) & 0xFFFF == 1 => Input::Back,
        WM_THUMBNAIL => Input::Paint,
        WM_CLOSE => Input::Close,
        WM_DPICHANGED => Input::Resized,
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
        WM_PAINT => {
            // SAFETY: the window repaints itself from its own state.
            let _ = unsafe { ValidateRect(Some(hwnd), None) };
            INPUTS.with_borrow_mut(|inputs| inputs.push((hwnd.0 as isize, Input::Paint)));
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_SETCURSOR if (lparam.0 & 0xFFFF) == 1 => {
            let shape = if HAND.get() { IDC_HAND } else { IDC_ARROW };
            // SAFETY: a shared system cursor.
            if let Ok(cursor) = unsafe { LoadCursorW(None, shape) } {
                // SAFETY: makes it current.
                unsafe { SetCursor(Some(cursor)) };
                return LRESULT(1);
            }
        }
        _ => {}
    }
    if let Some(input) = classify(message, wparam, lparam) {
        INPUTS.with_borrow_mut(|inputs| inputs.push((hwnd.0 as isize, input)));
        let system_key = matches!(message, WM_SYSKEYDOWN | WM_SYSKEYUP);
        if !system_key
            || input
                != (Input::Key {
                    key: VK_MENU.0,
                    pressed: true,
                })
        {
            return LRESULT(0);
        }
    }
    // SAFETY: default handling for everything else.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// The modifier keys as they are now.
fn held_modifiers() -> Modifiers {
    let down = |key: VIRTUAL_KEY| {
        // SAFETY: reads this thread's keyboard state.
        let state = unsafe { GetKeyState(i32::from(key.0)) };
        state < 0
    };
    Modifiers {
        ctrl: down(VK_CONTROL),
        alt: down(VK_MENU),
        shift: down(VK_SHIFT),
        win: down(VK_LWIN) || down(VK_RWIN),
    }
}

/// The shortcut a key event records, if it completes one. Modifier keys alone wait for more;
/// `PrintScreen` arrives only as a key release, so it completes on release.
fn recorded(key: u16, pressed: bool, modifiers: Modifiers) -> Option<Hotkey> {
    let modifier = [
        VK_CONTROL,
        VK_MENU,
        VK_SHIFT,
        VK_LWIN,
        VK_RWIN,
        VIRTUAL_KEY(0xA0),
        VIRTUAL_KEY(0xA1),
        VIRTUAL_KEY(0xA2),
        VIRTUAL_KEY(0xA3),
        VIRTUAL_KEY(0xA4),
        VIRTUAL_KEY(0xA5),
    ]
    .iter()
    .any(|vk| vk.0 == key);
    let completes = pressed != (key == VK_SNAPSHOT.0);
    (!modifier && completes && key != VK_ESCAPE.0).then_some(Hotkey { modifiers, key })
}

/// The main window: a capture button, recent screenshots and the settings.
pub struct HomeWindow {
    hwnd: HWND,
    surface: Option<wgpu::Surface<'static>>,
    layer: Option<(wgpu::Texture, wgpu::TextureView, u32, u32)>,
    blitter: wgpu::util::TextureBlitter,
    size: (u32, u32),
    layout: Layout,
    typesetter: Typesetter,
    text: &'static HomeText,
    settings: Settings,
    autostart: bool,
    folder: PathBuf,
    /// Where thumbnails are kept between runs.
    thumbnails: Option<PathBuf>,
    loader: Loader,
    recents: Vec<Shot>,
    /// The page with every screenshot, while it is open.
    all_shots: Option<Gallery>,
    /// What the update button says, while there is something to install.
    update: Option<String>,
    hovered: Option<Control>,
    pressed: Option<Control>,
    recording: bool,
    dirty: bool,
}

impl std::fmt::Debug for HomeWindow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HomeWindow")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum HomeError {
    #[error("Windows API call `{call}` failed")]
    Win32 {
        call: &'static str,
        #[source]
        source: windows::core::Error,
    },
    #[error(transparent)]
    Render(#[from] glint_render::RenderError),
}

impl HomeWindow {
    /// Opens the window centred in `work_area`. Thumbnails of the screenshots in `folder` are kept
    /// in `thumbnails`, a folder of Glint's own.
    pub fn open(
        gpu: &Gpu,
        settings: Settings,
        autostart: bool,
        folder: &Path,
        thumbnails: Option<&Path>,
        work_area: glint_platform::Rect,
        text: &'static HomeText,
    ) -> Result<Self, HomeError> {
        let hwnd = create_window(text.title)?;
        let scale = window_scale(hwnd);
        let layout = Layout::new(scale);
        fit_client(hwnd, layout.size, work_area);
        let (width, height) = client_size(hwnd);
        let handle =
            NonZeroIsize::new(hwnd.0 as isize).expect("CreateWindowExW never returns null");
        // SAFETY: the surface is dropped before the window, in `Drop`.
        let surface =
            match unsafe { gpu.create_window_surface(handle, width.max(1), height.max(1)) } {
                Ok(surface) => surface,
                Err(error) => {
                    // SAFETY: the window was created above and has no other owner.
                    let _ = unsafe { DestroyWindow(hwnd) };
                    return Err(error.into());
                }
            };
        let loader = load_thumbnails(hwnd, thumbnail_size(&layout), thumbnails);
        let mut window = Self {
            hwnd,
            surface: Some(surface),
            layer: None,
            blitter: wgpu::util::TextureBlitter::new(&gpu.device, glint_render::TARGET_FORMAT),
            size: (width, height),
            layout,
            typesetter: Typesetter::new(),
            text,
            settings,
            autostart,
            folder: folder.to_owned(),
            thumbnails: thumbnails.map(Path::to_owned),
            loader,
            recents: Vec::new(),
            all_shots: None,
            update: None,
            hovered: None,
            pressed: None,
            recording: false,
            dirty: true,
        };
        let shots = window.refresh_recents();
        if let Some(folder) = thumbnails {
            let cache = Cache::new(folder, thumbnail_size(&window.layout));
            std::thread::spawn(move || cache.tidy(&shots));
        }
        // SAFETY: shows the window this value owns.
        let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
        glint_platform::bring_to_front(hwnd);
        Ok(window)
    }

    #[must_use]
    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    #[must_use]
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    #[must_use]
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    #[must_use]
    pub fn is_recording(&self) -> bool {
        self.recording
    }

    /// Brings the window to the front again.
    pub fn activate(&self) {
        // SAFETY: shows the window this value owns.
        let _ = unsafe { ShowWindow(self.hwnd, SW_SHOW) };
        glint_platform::bring_to_front(self.hwnd);
    }

    /// Finds the newest screenshots again. Returns all of them, newest first.
    fn refresh_recents(&mut self) -> Vec<Shot> {
        let shots = recent::all(&self.folder);
        self.recents = shots.iter().take(RECENT_COUNT).cloned().collect();
        self.dirty = true;
        shots
    }

    /// Opens the page with every screenshot in the folder.
    pub fn show_all_shots(&mut self) {
        let now = std::time::SystemTime::now();
        let shots = recent::all(&self.folder)
            .into_iter()
            .map(|shot| {
                let day = day::name(shot.modified, now, &self.text.day);
                (shot, day)
            })
            .collect();
        let size = (f64::from(self.size.0), f64::from(self.size.1));
        self.all_shots = Some(Gallery::new(shots, self.layout.scale, size));
        self.hovered = None;
        self.dirty = true;
    }

    fn leave_all_shots(&mut self) {
        self.all_shots = None;
        self.hovered = None;
        self.dirty = true;
    }

    fn scroll(&mut self, distance: f64) {
        if let Some(gallery) = &mut self.all_shots
            && gallery.scroll_by(distance)
        {
            self.hovered = None;
            self.dirty = true;
        }
    }

    pub fn set_autostart(&mut self, enabled: bool) {
        self.autostart = enabled;
        self.dirty = true;
    }

    /// Shows the update button with `label`, or hides it.
    pub fn set_update(&mut self, label: Option<String>) {
        self.update = label;
        self.dirty = true;
    }

    fn control_at(&self, point: Point) -> Option<Control> {
        if let Some(gallery) = &self.all_shots {
            if gallery.back.contains(point) {
                return Some(Control::Back);
            }
            return gallery.hit(point).map(Control::Shot);
        }
        self.layout
            .hit(point, self.recents.len(), self.update.is_some())
    }

    /// Redraws on the next update, as after a theme change.
    pub fn refresh(&mut self) {
        self.dirty = true;
    }

    /// Handles what the window received and redraws when needed.
    pub fn update(&mut self, gpu: &Gpu, renderer: &mut ChromeRenderer) -> Vec<HomeEvent> {
        let mut events = Vec::new();
        for input in take_inputs(self.hwnd) {
            self.handle(gpu, input, &mut events);
        }
        if self.dirty {
            if let Err(error) = self.render(gpu, renderer) {
                tracing::error!(%error, "home window frame failed");
            }
            self.dirty = false;
        }
        events
    }

    fn handle(&mut self, gpu: &Gpu, input: Input, events: &mut Vec<HomeEvent>) {
        match input {
            Input::Move(point) => {
                let hovered = self.control_at(point);
                HAND.set(hovered.is_some());
                if hovered != self.hovered {
                    self.hovered = hovered;
                    self.dirty = true;
                }
            }
            Input::Down(point) => self.pressed = self.control_at(point),
            Input::Up(point) => {
                let released = self.control_at(point);
                if let Some(control) = self
                    .pressed
                    .take()
                    .filter(|pressed| Some(*pressed) == released)
                {
                    self.click(control, events);
                }
            }
            Input::Key { key, pressed } => self.key(key, pressed, events),
            Input::Wheel(notches) => self.scroll(-notches * SCROLL_STEP * self.layout.scale),
            Input::Back => self.leave_all_shots(),
            Input::Paint => self.dirty = true,
            Input::Resized => self.resize(gpu),
            Input::Close => {
                if self.recording {
                    events.push(HomeEvent::RecordingHotkey(false));
                }
                events.push(HomeEvent::Closed);
            }
        }
    }

    fn click(&mut self, control: Control, events: &mut Vec<HomeEvent>) {
        self.dirty = true;
        if self.recording && control != Control::Row(Row::Hotkey) {
            self.stop_recording(events);
        }
        match control {
            Control::Capture => events.push(HomeEvent::Capture),
            Control::Recent(index) => {
                if let Some(recent) = self.recents.get(index) {
                    events.push(HomeEvent::Open(recent.path.clone()));
                }
            }
            Control::AllShots => self.show_all_shots(),
            Control::Back => self.leave_all_shots(),
            Control::Shot(index) => {
                let shots = self.all_shots.as_ref().map(|gallery| &gallery.shots);
                if let Some(shot) = shots.and_then(|shots| shots.get(index)) {
                    events.push(HomeEvent::Open(shot.path.clone()));
                }
            }
            Control::Row(Row::Hotkey) => {
                if self.recording {
                    self.stop_recording(events);
                } else {
                    self.recording = true;
                    events.push(HomeEvent::RecordingHotkey(true));
                }
            }
            Control::Update => events.push(HomeEvent::Update),
            Control::Row(Row::Folder) => events.push(HomeEvent::OpenFolder),
            Control::Row(Row::Switch(Switch::Autostart)) => {
                self.autostart = !self.autostart;
                events.push(HomeEvent::Autostart(self.autostart));
            }
            Control::Row(Row::Switch(switch)) => {
                let flag = match switch {
                    Switch::Clipboard => &mut self.settings.copy_to_clipboard,
                    Switch::Save => &mut self.settings.save_to_folder,
                    Switch::Preview => &mut self.settings.show_preview,
                    Switch::Flash => &mut self.settings.flash,
                    Switch::Updates => &mut self.settings.check_updates,
                    Switch::Sound | Switch::Autostart => &mut self.settings.sound,
                };
                *flag = !*flag;
                events.push(HomeEvent::Settings(self.settings.clone()));
            }
        }
    }

    fn key(&mut self, key: u16, pressed: bool, events: &mut Vec<HomeEvent>) {
        if self.all_shots.is_some() {
            if pressed {
                self.gallery_key(VIRTUAL_KEY(key));
            }
            return;
        }
        if !self.recording {
            if pressed && key == VK_ESCAPE.0 {
                events.push(HomeEvent::Closed);
            }
            return;
        }
        if pressed && key == VK_ESCAPE.0 {
            self.stop_recording(events);
        } else if let Some(hotkey) = recorded(key, pressed, held_modifiers()) {
            self.settings.capture_hotkey = hotkey;
            self.stop_recording(events);
            events.push(HomeEvent::Settings(self.settings.clone()));
        }
    }

    fn gallery_key(&mut self, key: VIRTUAL_KEY) {
        let step = SCROLL_STEP * self.layout.scale;
        let page = f64::from(self.size.1) - 2.0 * step;
        match key {
            VK_ESCAPE | VK_BACK => self.leave_all_shots(),
            VK_UP => self.scroll(-step),
            VK_DOWN => self.scroll(step),
            VK_PRIOR => self.scroll(-page),
            VK_NEXT => self.scroll(page),
            VK_HOME => self.scroll(f64::NEG_INFINITY),
            VK_END => self.scroll(f64::INFINITY),
            _ => {}
        }
    }

    fn stop_recording(&mut self, events: &mut Vec<HomeEvent>) {
        self.recording = false;
        self.dirty = true;
        events.push(HomeEvent::RecordingHotkey(false));
    }

    fn resize(&mut self, gpu: &Gpu) {
        self.layout = Layout::new(window_scale(self.hwnd));
        let (width, height) = client_size(self.hwnd);
        if width > 0 && height > 0 && (width, height) != self.size {
            self.size = (width, height);
            if let Some(surface) = &self.surface {
                let _ = gpu.configure_surface(surface, width, height);
            }
        }
        let size = thumbnail_size(&self.layout);
        self.loader = load_thumbnails(self.hwnd, size, self.thumbnails.as_deref());
        self.refresh_recents();
        if self.all_shots.is_some() {
            self.show_all_shots();
        }
    }

    fn render(&mut self, gpu: &Gpu, renderer: &mut ChromeRenderer) -> Result<(), HomeError> {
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
            return Ok(());
        };
        let target = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("home"),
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
            label: Some("home layer"),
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
        let s = self.layout.scale;
        let window = Rect::new(0.0, 0.0, f64::from(self.size.0), f64::from(self.size.1));
        scene.fill(Fill::NonZero, Affine::IDENTITY, BACKGROUND, None, &window);
        if let Some(gallery) = self.all_shots.take() {
            self.draw_all_shots(&mut scene, &gallery);
            self.all_shots = Some(gallery);
            return scene;
        }
        self.draw_hero(&mut scene, s);
        self.draw_recents(&mut scene, s);
        self.draw_settings(&mut scene, s);
        scene
    }

    fn line(&mut self, text: &str, size: f32, weight: FontWeight) -> glint_render::Line {
        self.typesetter.line(
            text,
            TextStyle {
                size,
                weight,
                tabular: false,
            },
            self.layout.scale,
        )
    }

    fn draw_hero(&mut self, scene: &mut Scene, s: f64) {
        let theme = glint_render::theme();
        let hero = self.layout.hero;
        let shape = RoundedRect::from_rect(hero, 16.0 * s);
        let fill = if self.hovered == Some(Control::Capture) {
            theme.accent_hover
        } else {
            theme.accent
        };
        scene.draw_blurred_rounded_rect(
            Affine::translate((0.0, 6.0 * s)),
            hero,
            fill.with_alpha(0.35),
            16.0 * s,
            16.0 * s,
        );
        scene.fill(Fill::NonZero, Affine::IDENTITY, fill, None, &shape);
        let shine = Gradient::new_linear(hero.origin(), Point::new(hero.x0, hero.center().y))
            .with_stops([Color::WHITE.with_alpha(0.16), Color::WHITE.with_alpha(0.0)]);
        scene.fill(Fill::NonZero, Affine::IDENTITY, &shine, None, &shape);

        let title = self.line(self.text.capture, 17.0, FontWeight::SEMI_BOLD);
        let hint = self.line(self.text.capture_hint, 12.5, FontWeight::NORMAL);
        let block = title.size().height + 2.0 * s + hint.size().height;
        let left = hero.x0 + 22.0 * s;
        let top = (hero.center().y - block / 2.0).round();
        title.draw(scene, Point::new(left, top), theme.on_accent);
        hint.draw(
            scene,
            Point::new(left, top + title.size().height + 2.0 * s),
            theme.on_accent.with_alpha(0.78),
        );

        let shortcut = self.settings.capture_hotkey.to_string();
        let chip_text = self.line(&shortcut, 13.0, FontWeight::MEDIUM);
        let chip_size = chip_text.size();
        let chip = Rect::from_origin_size(
            (
                (hero.x1 - 20.0 * s - chip_size.width - 24.0 * s).round(),
                (hero.center().y - 15.0 * s).round(),
            ),
            ((chip_size.width + 24.0 * s).round(), (30.0 * s).round()),
        );
        scene.fill(
            Fill::NonZero,
            Affine::IDENTITY,
            Color::WHITE.with_alpha(0.2),
            None,
            &RoundedRect::from_rect(chip, 9.0 * s),
        );
        draw_centered(scene, &chip_text, chip, theme.on_accent);
    }

    fn draw_recents(&mut self, scene: &mut Scene, s: f64) {
        let label = self.line(self.text.recent, 12.5, FontWeight::MEDIUM);
        label.draw(scene, self.layout.recent_label, SECONDARY);
        let slots = self.layout.recents;
        if self.recents.is_empty() {
            let whole = slots[0].union(slots[RECENT_COUNT - 1]);
            scene.fill(
                Fill::NonZero,
                Affine::IDENTITY,
                GROUP,
                None,
                &RoundedRect::from_rect(whole, 12.0 * s),
            );
            let empty = self.line(self.text.no_recent, 13.0, FontWeight::NORMAL);
            draw_centered(scene, &empty, whole, SECONDARY);
            return;
        }
        self.loader.want(&self.recents);
        for (index, slot) in slots.iter().enumerate() {
            let shot = self.recents.get(index);
            let picture = shot.and_then(|shot| self.loader.get(shot));
            let hovered = self.hovered == Some(Control::Recent(index));
            draw_shot(scene, *slot, picture, hovered, s);
        }
        let button = self.layout.all_shots;
        let color = if self.hovered == Some(Control::AllShots) {
            LABEL
        } else {
            SECONDARY
        };
        let line = self.line(self.text.all_shots, 12.5, FontWeight::MEDIUM);
        let chevron = Point::new(
            button.x1 - 5.0 * s,
            self.layout.recent_label.y + line.size().height / 2.0,
        );
        draw_chevron(scene, chevron, 1.0, s, color);
        let left = button.x1 - 14.0 * s - line.size().width;
        line.draw(
            scene,
            Point::new(left.round(), self.layout.recent_label.y),
            color,
        );
    }

    fn draw_all_shots(&mut self, scene: &mut Scene, gallery: &Gallery) {
        let s = gallery.scale;
        let visible = gallery.visible();
        self.loader.want(&gallery.wanted());
        scene.push_clip_layer(Fill::NonZero, Affine::IDENTITY, &gallery.view);
        for heading in &gallery.headings {
            let origin = heading.origin + gallery.offset();
            if origin.y > gallery.view.y0 - 40.0 * s && origin.y < gallery.view.y1 {
                let line = self.line(&heading.day, 12.5, FontWeight::MEDIUM);
                line.draw(scene, origin + (0.0, 4.0 * s), SECONDARY);
            }
        }
        for index in visible {
            let picture = self.loader.get(&gallery.shots[index]);
            let hovered = self.hovered == Some(Control::Shot(index));
            draw_shot(scene, gallery.cell(index), picture, hovered, s);
        }
        scene.pop_layer();
        if let Some(thumb) = gallery.thumb() {
            let shape = RoundedRect::from_rect(thumb, thumb.width() / 2.0);
            scene.fill(Fill::NonZero, Affine::IDENTITY, TRACK, None, &shape);
        }

        if gallery.scroll() > 0.0 {
            let edge = gallery.header.y1;
            let divider = Line::new((0.0, edge), (gallery.header.x1, edge));
            scene.stroke(&Stroke::new(s), Affine::IDENTITY, DIVIDER, None, &divider);
        }
        let fill = if self.hovered == Some(Control::Back) {
            FIELD_HOVER
        } else {
            FIELD
        };
        let back = RoundedRect::from_rect(gallery.back, 9.0 * s);
        scene.fill(Fill::NonZero, Affine::IDENTITY, fill, None, &back);
        draw_chevron(scene, gallery.back.center(), -1.0, s, LABEL);
        let title = self.line(self.text.all_shots, 16.0, FontWeight::SEMI_BOLD);
        let top = (gallery.header.center().y - title.size().height / 2.0).round();
        title.draw(scene, Point::new(gallery.back.x1 + 12.0 * s, top), LABEL);
        let count = self.line(&gallery.shots.len().to_string(), 13.0, FontWeight::NORMAL);
        let left = gallery.header.x1 - gallery.back.x0 - count.size().width;
        let top = (gallery.header.center().y - count.size().height / 2.0).round();
        count.draw(scene, Point::new(left.round(), top), SECONDARY);
    }

    fn draw_settings(&mut self, scene: &mut Scene, s: f64) {
        let label = self.line(self.text.settings, 12.5, FontWeight::MEDIUM);
        label.draw(scene, self.layout.settings_label, SECONDARY);
        self.draw_update(scene);
        let group = self.layout.group;
        scene.fill(
            Fill::NonZero,
            Affine::IDENTITY,
            GROUP,
            None,
            &RoundedRect::from_rect(group, 12.0 * s),
        );
        let rows = self.layout.rows.clone();
        for (index, (row, band, control)) in rows.iter().enumerate() {
            if index > 0 {
                let divider = Line::new((band.x0 + 14.0 * s, band.y0), (band.x1, band.y0));
                scene.stroke(&Stroke::new(s), Affine::IDENTITY, DIVIDER, None, &divider);
            }
            let title = match row {
                Row::Hotkey => self.text.hotkey,
                Row::Switch(switch) => self.text.switch(*switch),
                Row::Folder => self.text.folder,
            };
            let line = self.line(title, 13.5, FontWeight::NORMAL);
            let origin = Point::new(
                band.x0 + 14.0 * s,
                (band.center().y - line.size().height / 2.0).round(),
            );
            line.draw(scene, origin, LABEL);
            let hovered = self.hovered == Some(Control::Row(*row));
            match row {
                Row::Hotkey => self.draw_hotkey_field(scene, *control, hovered, s),
                Row::Switch(switch) => draw_switch(scene, *control, self.switch_on(*switch), s),
                Row::Folder => {
                    let fill = if hovered { FIELD_HOVER } else { FIELD };
                    scene.fill(
                        Fill::NonZero,
                        Affine::IDENTITY,
                        fill,
                        None,
                        &RoundedRect::from_rect(*control, 8.0 * s),
                    );
                    let open = self.line(self.text.open, 13.0, FontWeight::MEDIUM);
                    draw_centered(scene, &open, *control, LABEL);
                }
            }
        }
    }

    fn draw_update(&mut self, scene: &mut Scene) {
        let Some(label) = self.update.clone() else {
            return;
        };
        let theme = glint_render::theme();
        let button = self.layout.update;
        let fill = if self.hovered == Some(Control::Update) {
            theme.accent_hover
        } else {
            theme.accent
        };
        let shape = RoundedRect::from_rect(button, button.height() / 2.0);
        scene.fill(Fill::NonZero, Affine::IDENTITY, fill, None, &shape);
        let line = self.line(&label, 12.5, FontWeight::MEDIUM);
        draw_centered(scene, &line, button, theme.on_accent);
    }

    fn draw_hotkey_field(&mut self, scene: &mut Scene, field: Rect, hovered: bool, s: f64) {
        let shape = RoundedRect::from_rect(field, 8.0 * s);
        let fill = if hovered || self.recording {
            FIELD_HOVER
        } else {
            FIELD
        };
        scene.fill(Fill::NonZero, Affine::IDENTITY, fill, None, &shape);
        if self.recording {
            scene.stroke(
                &Stroke::new(1.5 * s),
                Affine::IDENTITY,
                glint_render::theme().accent,
                None,
                &shape,
            );
            let prompt = self.line(self.text.press_keys, 12.5, FontWeight::NORMAL);
            draw_centered(scene, &prompt, field, SECONDARY);
        } else {
            let shortcut = self.settings.capture_hotkey.to_string();
            let line = self.line(&shortcut, 13.0, FontWeight::MEDIUM);
            draw_centered(scene, &line, field, LABEL);
        }
    }

    fn switch_on(&self, switch: Switch) -> bool {
        match switch {
            Switch::Autostart => self.autostart,
            Switch::Clipboard => self.settings.copy_to_clipboard,
            Switch::Save => self.settings.save_to_folder,
            Switch::Preview => self.settings.show_preview,
            Switch::Flash => self.settings.flash,
            Switch::Sound => self.settings.sound,
            Switch::Updates => self.settings.check_updates,
        }
    }
}

impl Drop for HomeWindow {
    fn drop(&mut self) {
        self.surface = None;
        // SAFETY: the surface presenting into the window is gone; the window is this value's.
        let _ = unsafe { DestroyWindow(self.hwnd) };
        let _ = take_inputs(self.hwnd);
    }
}

/// A screenshot in its place, or an empty place while there is none.
fn draw_shot(scene: &mut Scene, slot: Rect, picture: Option<&Picture>, hovered: bool, s: f64) {
    let shape = RoundedRect::from_rect(slot, 10.0 * s);
    if let Some(Picture::Ready(thumbnail)) = picture {
        let image = ImageData {
            data: Blob::from(thumbnail.pixels.clone()),
            format: ImageFormat::Bgra8,
            alpha_type: ImageAlphaType::Alpha,
            width: thumbnail.width,
            height: thumbnail.height,
        };
        scene.push_clip_layer(Fill::NonZero, Affine::IDENTITY, &shape);
        scene.fill(Fill::NonZero, Affine::IDENTITY, GROUP, None, &slot);
        scene.draw_image(
            &ImageBrush::new(image),
            Affine::translate(slot.origin().to_vec2()),
        );
        scene.pop_layer();
    } else {
        scene.fill(Fill::NonZero, Affine::IDENTITY, GROUP, None, &shape);
        if picture == Some(&Picture::InCloud) {
            draw_cloud(scene, slot.center(), s);
        }
    }
    let (edge, width) = if hovered {
        (glint_render::theme().accent, 2.0 * s)
    } else {
        (Color::WHITE.with_alpha(0.08), s)
    };
    scene.stroke(&Stroke::new(width), Affine::IDENTITY, edge, None, &shape);
}

/// Marks a screenshot that is kept online only.
fn draw_cloud(scene: &mut Scene, center: Point, s: f64) {
    let mut cloud = BezPath::new();
    for (x, y, radius) in [(-7.0, 2.0, 5.0), (-1.0, -2.0, 7.0), (7.0, 1.5, 5.5)] {
        cloud.extend(Circle::new(center + (x * s, y * s), radius * s).path_elements(0.1));
    }
    let base = Rect::new(-7.0 * s, 0.0, 7.0 * s, 7.0 * s) + center.to_vec2();
    cloud.extend(base.path_elements(0.1));
    scene.fill(Fill::NonZero, Affine::IDENTITY, SECONDARY, None, &cloud);
}

/// A chevron that points right with `direction` 1 and left with −1.
fn draw_chevron(scene: &mut Scene, center: Point, direction: f64, s: f64, color: Color) {
    let (dx, dy) = (2.25 * s * direction, 4.5 * s);
    let mut path = BezPath::new();
    path.move_to((center.x - dx, center.y - dy));
    path.line_to((center.x + dx, center.y));
    path.line_to((center.x - dx, center.y + dy));
    let stroke = Stroke::new(1.6 * s)
        .with_caps(Cap::Round)
        .with_join(Join::Round);
    scene.stroke(&stroke, Affine::IDENTITY, color, None, &path);
}

fn draw_centered(scene: &mut Scene, line: &glint_render::Line, area: Rect, color: Color) {
    let size = line.size();
    let origin = Point::new(
        (area.center().x - size.width / 2.0).round(),
        (area.center().y - size.height / 2.0).round(),
    );
    line.draw(scene, origin, color);
}

fn draw_switch(scene: &mut Scene, rect: Rect, on: bool, s: f64) {
    let track = RoundedRect::from_rect(rect, rect.height() / 2.0);
    let fill = if on {
        glint_render::theme().accent
    } else {
        TRACK
    };
    scene.fill(Fill::NonZero, Affine::IDENTITY, fill, None, &track);
    let x = if on {
        rect.x1 - rect.height() / 2.0
    } else {
        rect.x0 + rect.height() / 2.0
    };
    let knob = Circle::new((x, rect.center().y), rect.height() / 2.0 - 2.5 * s);
    scene.fill(Fill::NonZero, Affine::IDENTITY, Color::WHITE, None, &knob);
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

const STYLE: windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE =
    windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(
        WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0,
    );

/// Sizes the window so its client area is `size` and centres it in `work_area`.
fn fit_client(hwnd: HWND, size: (f64, f64), work_area: glint_platform::Rect) {
    #[expect(clippy::cast_possible_truncation, reason = "window sizes in pixels")]
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: size.0.round() as i32,
        bottom: size.1.round() as i32,
    };
    // SAFETY: adjusts a plain rectangle for this window's DPI, then moves the window.
    unsafe {
        let dpi = GetDpiForWindow(hwnd);
        let _ = AdjustWindowRectExForDpi(&raw mut rect, STYLE, false, WINDOW_EX_STYLE(0), dpi);
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        let x = (work_area.left + work_area.right - width) / 2;
        let y = (work_area.top + work_area.bottom - height) / 2;
        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        let _ = SWP_NOMOVE;
    }
}

fn thumbnail_size(layout: &Layout) -> (u32, u32) {
    let slot = layout.recents[0];
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "slot sizes in pixels"
    )]
    let size = (slot.width().round() as u32, slot.height().round() as u32);
    size
}

/// Starts loading thumbnails for the window, which repaints as they arrive.
fn load_thumbnails(hwnd: HWND, size: (u32, u32), folder: Option<&Path>) -> Loader {
    let cache = folder.map(|folder| Cache::new(folder, size));
    let hwnd = hwnd.0 as isize;
    Loader::new(size, cache.as_ref(), move || {
        // SAFETY: only posts a message; a window that is gone by now ignores it.
        let _ = unsafe {
            PostMessageW(
                Some(HWND(hwnd as *mut _)),
                WM_THUMBNAIL,
                WPARAM(0),
                LPARAM(0),
            )
        };
    })
}

fn create_window(title: &str) -> Result<HWND, HomeError> {
    static REGISTERED: OnceLock<bool> = OnceLock::new();
    let win32 = |call| move |source| HomeError::Win32 { call, source };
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
            return Err(HomeError::Win32 {
                call: "RegisterClassExW",
                source: windows::core::Error::from_thread(),
            });
        }
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            &HSTRING::from(title),
            STYLE,
            0,
            0,
            100,
            100,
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
        Ok(hwnd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL_SHIFT: Modifiers = Modifiers {
        ctrl: true,
        alt: false,
        shift: true,
        win: false,
    };

    #[test]
    fn recording_waits_for_a_real_key_and_takes_print_screen_on_release() {
        assert_eq!(
            recorded(VK_SHIFT.0, true, CTRL_SHIFT),
            None,
            "a modifier alone"
        );
        assert_eq!(
            recorded(VIRTUAL_KEY(0xA2).0, true, CTRL_SHIFT),
            None,
            "left Ctrl"
        );
        assert_eq!(
            recorded(u16::from(b'S'), true, CTRL_SHIFT),
            Some(Hotkey {
                modifiers: CTRL_SHIFT,
                key: u16::from(b'S')
            })
        );
        assert_eq!(
            recorded(u16::from(b'S'), false, CTRL_SHIFT),
            None,
            "a letter completes on press"
        );
        assert_eq!(recorded(VK_SNAPSHOT.0, true, Modifiers::default()), None);
        assert_eq!(
            recorded(VK_SNAPSHOT.0, false, Modifiers::default()),
            Some(Hotkey::PRINT_SCREEN)
        );
        assert_eq!(recorded(VK_ESCAPE.0, true, Modifiers::default()), None);
    }

    #[test]
    fn mouse_and_key_messages_become_inputs() {
        let lparam = LPARAM(0x000A | (0x0014 << 16));
        assert_eq!(
            classify(WM_LBUTTONDOWN, WPARAM(0), lparam),
            Some(Input::Down(Point::new(10.0, 20.0)))
        );
        assert_eq!(
            classify(WM_SYSKEYUP, WPARAM(usize::from(VK_SNAPSHOT.0)), LPARAM(0)),
            Some(Input::Key {
                key: VK_SNAPSHOT.0,
                pressed: false
            })
        );
        let notch_down = WPARAM(usize::from((-120_i16) as u16) << 16);
        assert_eq!(
            classify(WM_MOUSEWHEEL, notch_down, LPARAM(0)),
            Some(Input::Wheel(-1.0))
        );
        assert_eq!(
            classify(WM_XBUTTONUP, WPARAM(1 << 16), LPARAM(0)),
            Some(Input::Back)
        );
        assert_eq!(classify(WM_CLOSE, WPARAM(0), LPARAM(0)), Some(Input::Close));
        assert_eq!(classify(0x0010 + 1, WPARAM(0), LPARAM(0)), None);
    }

    #[test]
    fn both_languages_name_every_switch() {
        for text in [&HomeText::ENGLISH, &HomeText::RUSSIAN] {
            for switch in [
                Switch::Autostart,
                Switch::Clipboard,
                Switch::Save,
                Switch::Preview,
                Switch::Flash,
                Switch::Sound,
                Switch::Updates,
            ] {
                assert_ne!(text.switch(switch), "");
            }
        }
    }
}
