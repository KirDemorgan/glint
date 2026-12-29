#![windows_subsystem = "windows"]

mod menu;
mod updates;

use std::time::Instant;

use glint_capture::Frame;
use glint_editor::{EditorEvent, EditorText, EditorWindow, Placement};
use glint_home::{HomeEvent, HomeText, HomeWindow};
use glint_overlay::{Outcome, Overlay, Renderers, SelectionSession};
use glint_pin::{Pin, PinAction};
use glint_platform::{Language, Monitor, Point, Rect};
use glint_preview::{Preview, PreviewAction};
use glint_render::{CaptureMode, Gpu, Loupe};
use glint_scroll::{Hold, ScrollText, Target};
use glint_shell::{
    Autostart, BACKGROUND_FLAG, Flash, HostWindow, HotkeyHook, Icon, Installation, RELEASES_PAGE,
    SILENT_FLAG, Settings, ShellEvent, SingleInstance, TrayIcon, UNINSTALL_FLAG, wants_install,
};
use menu::{Command, ShellText};
use tracing_subscriber::EnvFilter;
use updates::{News, Updates};
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetCursorPos, GetMessageW, KillTimer, MB_ICONERROR, MSG, MessageBoxW,
    PostQuitMessage, SetTimer, TranslateMessage,
};

#[derive(Debug, thiserror::Error)]
enum AppError {
    #[error(transparent)]
    Platform(#[from] glint_platform::PlatformError),
    #[error(transparent)]
    Capture(#[from] glint_capture::CaptureError),
    #[error(transparent)]
    Render(#[from] glint_render::RenderError),
    #[error(transparent)]
    Overlay(#[from] glint_overlay::OverlayError),
    #[error(transparent)]
    Scroll(#[from] glint_scroll::ScrollError),
    #[error(transparent)]
    Output(#[from] glint_output::OutputError),
    #[error(transparent)]
    Ocr(#[from] glint_ocr::OcrError),
    #[error(transparent)]
    Shell(#[from] glint_shell::ShellError),
}

fn main() {
    init_logging();
    enable_per_monitor_dpi();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let silent = args.iter().any(|arg| arg == SILENT_FLAG);
    if args.iter().any(|arg| arg == UNINSTALL_FLAG) {
        report_setup(uninstall(), silent);
        return;
    }
    if let Ok(exe) = std::env::current_exe()
        && wants_install(&exe, &args)
    {
        report_setup(install(&exe, silent), silent);
        return;
    }
    let background = args.iter().any(|arg| arg == BACKGROUND_FLAG);
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        background,
        "glint started"
    );

    let instance = match SingleInstance::claim("Glint") {
        Ok(Some(instance)) => instance,
        Ok(None) => {
            let woken = HostWindow::wake_running_instance();
            tracing::info!(woken, "another Glint is running; asked it to capture");
            return;
        }
        Err(error) => {
            tracing::error!(%error, "cannot check for a running Glint");
            return;
        }
    };
    match App::start() {
        Ok(app) => app.run(!background),
        Err(error) => tracing::error!(%error, "Glint could not start"),
    }
    drop(instance);
}

/// How often the message loop wakes to see whether a daily check is due.
const UPDATE_TIMER_MS: u32 = 30 * 60 * 1000;

/// How long setup lets a running Glint finish before ending it.
const QUIT_PATIENCE: std::time::Duration = std::time::Duration::from_secs(15);

/// Glint while it waits in the notification area.
struct App {
    window: HostWindow,
    tray: TrayIcon,
    _icon: Icon,
    hook: Option<HotkeyHook>,
    settings: Settings,
    /// The main window, while it is open.
    home: Option<HomeWindow>,
    /// The flash over the last capture and the thread timer that fades it.
    flash: Option<(Flash, usize)>,
    updates: Updates,
    /// Whether the notification on screen offers the newer version.
    offering_update: bool,
    /// The web address that clicking the last notification opens.
    offered_link: Option<String>,
    /// Setup of the newer version, waiting for the editors to close before it replaces Glint.
    downloaded_setup: Option<std::path::PathBuf>,
    text: &'static ShellText,
    gpu: Gpu,
    renderers: Renderers,
    preview: Option<Preview>,
    /// The capture the preview card shows, kept to open it in the editor.
    last_capture: Option<LastCapture>,
    editors: Vec<EditorWindow>,
    pins: Vec<Pin>,
    window_icons: (Icon, Icon),
}

/// A capture and where it was saved, ready for the editor.
struct LastCapture {
    image: Frame,
    path: std::path::PathBuf,
    placement: Placement,
    /// Where it was taken on the desktop.
    place: Rect,
}

impl App {
    fn start() -> Result<Self, AppError> {
        let started = Instant::now();
        apply_accent();
        let text = ShellText::for_language(Language::of_user_interface());
        clear_scratch_folder();
        let settings = load_settings();
        let hotkey = settings.capture_hotkey;

        let window = HostWindow::create()?;
        let icon = Icon::app(Icon::tray_size())?;
        let tray = TrayIcon::add(&window, &icon, &text.tooltip(hotkey))?;
        let hook = match HotkeyHook::install(vec![hotkey], &window) {
            Ok(hook) => Some(hook),
            Err(error) => {
                tracing::error!(%error, "global hotkey unavailable");
                tray.notify(text.hotkey_failed_title, &error.to_string());
                None
            }
        };
        refresh_autostart();
        tracing::info!(elapsed = ?started.elapsed(), %hotkey, "tray ready");

        let gpu = Gpu::new()?;
        let renderers = Renderers::new(&gpu)?;
        tracing::info!(elapsed = ?started.elapsed(), "renderer ready");
        let updates = Updates::new(window.waker());
        Ok(Self {
            window,
            tray,
            _icon: icon,
            hook,
            settings,
            home: None,
            flash: None,
            updates,
            offering_update: false,
            offered_link: None,
            downloaded_setup: None,
            text,
            gpu,
            renderers,
            preview: None,
            last_capture: None,
            editors: Vec::new(),
            pins: Vec::new(),
            window_icons: (
                Icon::app(Icon::tray_size())?,
                Icon::app(Icon::tray_size() * 2)?,
            ),
        })
    }

    fn run(mut self, open_home: bool) {
        if open_home {
            self.open_home();
        }
        // SAFETY: a thread timer that wakes the message loop now and then to look for updates.
        unsafe { SetTimer(None, 0, UPDATE_TIMER_MS, None) };
        let mut message = MSG::default();
        // SAFETY: the app's message loop; every window it serves belongs to this thread.
        while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.as_bool() {
            // SAFETY: `message` was just filled by GetMessageW.
            unsafe {
                let _ = TranslateMessage(&raw const message);
                DispatchMessageW(&raw const message);
            }
            for event in HostWindow::drain_events() {
                self.handle(event);
            }
            self.update_preview();
            self.update_editors();
            self.update_pins();
            self.update_home();
            self.update_flash();
            self.start_downloaded_setup();
            if self.settings.check_updates {
                self.updates.check_when_due();
            }
        }
        tracing::info!("glint exiting");
        drop(self.tray);
        // Windows frees the GPU objects with the process. Releasing them one by one can take tens
        // of seconds on the software adapter, and setup waits for this process to be gone.
        std::process::exit(0);
    }

    fn handle(&mut self, event: ShellEvent) {
        match event {
            ShellEvent::Hotkey(_) => self.capture_now(),
            ShellEvent::TrayActivated | ShellEvent::CaptureRequested => self.open_home(),
            ShellEvent::TrayMenu { x, y } => self.show_menu(x, y),
            ShellEvent::AppearanceChanged => {
                apply_accent();
                self.editors.iter_mut().for_each(EditorWindow::refresh);
                self.pins.iter_mut().for_each(Pin::refresh);
                if let Some(home) = &mut self.home {
                    home.refresh();
                }
            }
            // SAFETY: ends this thread's message loop.
            ShellEvent::QuitRequested => unsafe { PostQuitMessage(0) },
            ShellEvent::NotificationClicked => {
                if std::mem::take(&mut self.offering_update) {
                    self.install_update();
                } else if let Some(link) = self.offered_link.take()
                    && let Err(error) = glint_shell::open_link(&link)
                {
                    tracing::error!(%error, "could not open the link");
                }
            }
            ShellEvent::BackgroundWork => self.hear_update_news(),
            ShellEvent::TaskbarRestarted => {
                if let Err(error) = self.tray.show() {
                    tracing::warn!(%error, "could not restore the tray icon");
                }
            }
        }
    }

    fn capture_and_deliver(&mut self) {
        self.preview = None;
        match capture(&self.gpu, &mut self.renderers) {
            Ok(Some(Captured::Color(color))) => self.copy_color(&color),
            Ok(Some(Captured::Image {
                image,
                mode: CaptureMode::Text,
                ..
            })) => self.copy_text_from(&image),
            Ok(Some(Captured::Image { image, place, .. })) => {
                self.signal_capture(place);
                match deliver(&image, &self.settings) {
                    Ok(path) if self.settings.show_preview => {
                        self.show_preview(&image, &path, place);
                    }
                    Ok(_) => {}
                    Err(error) => tracing::error!(%error, "could not hand over the screenshot"),
                }
            }
            Ok(None) => tracing::info!("capture cancelled"),
            Err(error) => tracing::error!(%error, "capture failed"),
        }
    }

    fn notify(&mut self, title: &str, body: &str) {
        self.offering_update = false;
        self.offered_link = None;
        self.tray.notify(title, body);
    }

    fn hear_update_news(&mut self) {
        while let Some(news) = self.updates.next() {
            match news {
                News::Found(release) => {
                    tracing::info!(version = %release.version, "a newer version is out");
                    let title = format!("Glint {} {}", release.version, self.text.update_ready);
                    self.notify(&title, self.text.update_hint);
                    self.offering_update = true;
                    self.show_update_in_home();
                }
                News::Downloaded(setup) => self.downloaded_setup = Some(setup),
                News::DownloadFailed(error) => self.report_failed_update(&error),
                News::CheckFailed => {}
            }
        }
    }

    fn start_downloaded_setup(&mut self) {
        if self.editors.is_empty()
            && let Some(setup) = self.downloaded_setup.take()
            && let Err(error) = start_setup(&setup)
        {
            self.report_failed_update(&error);
        }
    }

    fn show_update_in_home(&mut self) {
        let label = self
            .updates
            .available()
            .map(|version| self.text.update_label(version));
        if let Some(home) = &mut self.home {
            home.set_update(label);
        }
    }

    fn report_failed_update(&mut self, error: &glint_shell::ShellError) {
        tracing::error!(%error, "could not update");
        self.notify(self.text.update_failed, &error.to_string());
    }

    /// Downloads the newer version, whose setup then replaces this one. A copy that was never
    /// installed is not touched: its user gets the download page.
    fn install_update(&mut self) {
        if !is_installed_copy() {
            if let Err(error) = glint_shell::open_path(std::path::Path::new(RELEASES_PAGE)) {
                tracing::error!(%error, "could not open the download page");
            }
            return;
        }
        if self.updates.download(&scratch_folder()) {
            self.notify("Glint", self.text.updating);
        }
    }

    fn copy_color(&mut self, color: &str) {
        match glint_output::copy_text(color) {
            Ok(()) => self.notify(self.text.color_copied, color),
            Err(error) => tracing::error!(%error, "could not copy the color"),
        }
    }

    /// Copies the text in `image` and shows how it begins, since there is no picture to look at.
    fn copy_text_from(&mut self, image: &Frame) {
        let started = Instant::now();
        let copied = glint_ocr::read(image)
            .map_err(AppError::from)
            .and_then(|reading| {
                if !reading.text.is_empty() {
                    glint_output::copy_text(&reading.text)?;
                }
                Ok(reading)
            });
        match copied {
            Ok(reading) if reading.text.is_empty() => {
                self.notify(self.text.no_text, self.text.no_text_hint);
            }
            Ok(reading) => {
                tracing::info!(letters = reading.text.chars().count(), code = reading.is_code, elapsed = ?started.elapsed(), "text copied");
                self.signal_capture(image.bounds);
                let title = if reading.is_code {
                    self.text.code_copied
                } else {
                    self.text.text_copied
                };
                let mut body = excerpt(&reading.text);
                if let Some(link) = &reading.link {
                    if !reading.is_code {
                        body = excerpt(link);
                    }
                    body = format!("{body}\n{}", self.text.link_hint);
                }
                self.notify(title, &body);
                self.offered_link = reading.link;
            }
            Err(error) => {
                tracing::error!(%error, "could not copy the text");
                let reason = match error {
                    AppError::Ocr(glint_ocr::OcrError::NoLanguage) => {
                        self.text.no_text_language.to_owned()
                    }
                    other => other.to_string(),
                };
                self.notify(self.text.text_failed, &reason);
            }
        }
    }

    /// The flash and the shutter sound, as the user chose. Never fails the capture.
    fn signal_capture(&mut self, place: Rect) {
        if self.settings.sound {
            glint_shell::play_shutter();
        }
        if self.settings.flash {
            match Flash::show(place) {
                Ok(flash) => {
                    // SAFETY: a thread timer that wakes the message loop to fade the flash.
                    let timer = unsafe { SetTimer(None, 0, 15, None) };
                    self.flash = Some((flash, timer));
                }
                Err(error) => tracing::warn!(%error, "no flash"),
            }
        }
    }

    fn update_flash(&mut self) {
        if let Some((flash, timer)) = &self.flash
            && !flash.update()
        {
            // SAFETY: stops the thread timer started with the flash.
            let _ = unsafe { KillTimer(None, *timer) };
            self.flash = None;
        }
    }

    fn show_preview(&mut self, image: &Frame, path: &std::path::Path, place: Rect) {
        let monitors = match glint_platform::enumerate_monitors() {
            Ok(monitors) => monitors,
            Err(error) => {
                tracing::warn!(%error, "no monitors for the preview card");
                return;
            }
        };
        let Some(monitor) = home_monitor(&monitors, place) else {
            return;
        };
        let scale = f64::from(monitor.scale());
        self.last_capture = Some(LastCapture {
            image: image.clone(),
            path: path.to_owned(),
            placement: Placement {
                work_area: monitor.work_area,
                capture_scale: scale,
            },
            place,
        });
        match Preview::show(
            &self.gpu,
            &mut self.renderers.chrome,
            image,
            path,
            monitor.work_area,
            scale,
        ) {
            Ok(preview) => {
                let layout = preview.state().layout();
                tracing::info!(
                    origin = ?preview.origin(),
                    card = ?layout.card,
                    "preview card shown"
                );
                self.preview = Some(preview);
            }
            Err(error) => tracing::error!(%error, "could not show the preview card"),
        }
    }

    fn update_preview(&mut self) {
        let Some(preview) = &mut self.preview else {
            return;
        };
        let action = preview.update();
        if preview.is_finished() {
            self.preview = None;
        }
        match action {
            Some(PreviewAction::Open(path)) => self.open_editor(&path),
            Some(PreviewAction::Pin(path)) => {
                let capture = self.last_capture.as_ref().filter(|c| c.path == path);
                if let Some((image, place)) = capture.map(|c| (c.image.clone(), c.place)) {
                    self.pin(image, Some(place));
                }
            }
            None => {}
        }
    }

    /// Captures now, then handles whatever else arrived while the overlay was open.
    fn capture_now(&mut self) {
        self.home = None;
        self.capture_and_deliver();
        for event in events_after_capture(HostWindow::drain_events()) {
            self.handle(event);
        }
    }

    fn open_home(&mut self) {
        if let Some(home) = &self.home {
            home.activate();
            return;
        }
        let Some(monitor) = primary_monitor() else {
            return;
        };
        let folder = glint_output::screenshots_folder().unwrap_or_else(|_| scratch_folder());
        let text = match Language::of_user_interface() {
            Language::Russian => &HomeText::RUSSIAN,
            Language::English => &HomeText::ENGLISH,
        };
        let autostart = Autostart::glint().is_enabled().unwrap_or(false);
        match HomeWindow::open(
            &self.gpu,
            self.settings.clone(),
            autostart,
            &folder,
            thumbnail_folder().as_deref(),
            monitor.work_area,
            text,
        ) {
            Ok(home) => {
                glint_shell::set_window_icons(
                    home.hwnd(),
                    &self.window_icons.0,
                    &self.window_icons.1,
                );
                self.home = Some(home);
                self.show_update_in_home();
            }
            Err(error) => tracing::error!(%error, "could not open the main window"),
        }
    }

    fn update_home(&mut self) {
        let Some(home) = &mut self.home else {
            return;
        };
        let events = home.update(&self.gpu, &mut self.renderers.chrome);
        for event in events {
            match event {
                HomeEvent::Capture => {
                    self.capture_now();
                    return;
                }
                HomeEvent::Open(path) => self.open_editor(&path),
                HomeEvent::Settings(settings) => self.apply_settings(settings),
                HomeEvent::Autostart(enabled) => {
                    if let Err(error) = set_autostart(enabled) {
                        tracing::error!(%error, "could not change autostart");
                    }
                }
                HomeEvent::Update => self.install_update(),
                HomeEvent::OpenFolder => open_screenshots_folder(),
                HomeEvent::RecordingHotkey(true) => self.hook = None,
                HomeEvent::RecordingHotkey(false) => self.install_hook(),
                HomeEvent::Closed => {
                    self.home = None;
                    return;
                }
            }
        }
    }

    fn apply_settings(&mut self, settings: Settings) {
        let hotkey_changed = settings.capture_hotkey != self.settings.capture_hotkey;
        self.settings = settings;
        if let Err(error) = Settings::default_path().and_then(|path| self.settings.save(&path)) {
            tracing::error!(%error, "could not save the settings");
        }
        if hotkey_changed {
            self.install_hook();
        }
        tracing::info!(settings = ?self.settings, "settings changed");
    }

    fn install_hook(&mut self) {
        self.hook = None;
        match HotkeyHook::install(vec![self.settings.capture_hotkey], &self.window) {
            Ok(hook) => self.hook = Some(hook),
            Err(error) => tracing::error!(%error, "global hotkey unavailable"),
        }
    }

    fn open_editor(&mut self, path: &std::path::Path) {
        let opened = match self.last_capture.as_ref().filter(|c| c.path == path) {
            Some(capture) => Some((capture.image.clone(), capture.placement)),
            None => load_for_editor(path),
        };
        let Some((image, placement)) = opened else {
            tracing::warn!(path = %path.display(), "the screenshot cannot be read");
            return;
        };
        let text = match Language::of_user_interface() {
            Language::Russian => &EditorText::RUSSIAN,
            Language::English => &EditorText::ENGLISH,
        };
        match EditorWindow::open(&self.gpu, image, path, placement, text) {
            Ok(editor) => {
                glint_shell::set_window_icons(
                    editor.hwnd(),
                    &self.window_icons.0,
                    &self.window_icons.1,
                );
                tracing::info!(path = %path.display(), "editor opened");
                self.editors.push(editor);
            }
            Err(error) => tracing::error!(%error, "could not open the editor"),
        }
    }

    fn update_editors(&mut self) {
        let (gpu, renderer) = (&self.gpu, &mut self.renderers.chrome);
        self.editors
            .retain_mut(|editor| editor.update(gpu, renderer) != Some(EditorEvent::Closed));
        let pinned: Vec<Frame> = self
            .editors
            .iter_mut()
            .filter_map(EditorWindow::take_pinned)
            .collect();
        for image in pinned {
            self.pin(image, None);
        }
    }

    /// Keeps `image` on the screen above other windows, where it was taken if that is known.
    fn pin(&mut self, image: Frame, place: Option<Rect>) {
        let monitors = glint_platform::enumerate_monitors().unwrap_or_default();
        let cursor = cursor_position();
        let around = place.unwrap_or(Rect::new(cursor.x, cursor.y, cursor.x + 1, cursor.y + 1));
        let Some(monitor) = home_monitor(&monitors, around) else {
            return;
        };
        let pinned = Pin::new(
            &self.gpu,
            &mut self.renderers.chrome,
            image,
            place,
            monitor.work_area,
            f64::from(monitor.scale()),
        );
        match pinned {
            Ok(pin) => {
                tracing::info!(area = ?pin.state().area(), "capture pinned");
                self.pins.push(pin);
            }
            Err(error) => tracing::error!(%error, "could not pin the capture"),
        }
    }

    fn update_pins(&mut self) {
        let (gpu, renderer) = (&self.gpu, &mut self.renderers.chrome);
        self.pins.retain_mut(|pin| match pin.update(gpu, renderer) {
            Some(PinAction::Close) => false,
            Some(PinAction::Copy) => {
                if let Err(error) = glint_output::copy_image(pin.image()) {
                    tracing::error!(%error, "could not copy the pinned capture");
                }
                true
            }
            None => true,
        });
    }

    fn show_menu(&mut self, x: i32, y: i32) {
        let autostart = Autostart::glint().is_enabled().unwrap_or(false);
        let entries = self.text.menu(
            self.settings.capture_hotkey,
            autostart,
            self.updates.available(),
        );
        let chosen = glint_shell::show_menu(&self.window, &entries, Some((x, y)));
        match chosen.and_then(Command::from_id) {
            Some(Command::Capture) => self.capture_now(),
            Some(Command::Update) => self.install_update(),
            Some(Command::OpenFolder) => open_screenshots_folder(),
            Some(Command::ToggleAutostart) => {
                if let Err(error) = set_autostart(!autostart) {
                    tracing::error!(%error, "could not change autostart");
                }
            }
            // SAFETY: ends this thread's message loop.
            Some(Command::Quit) => unsafe { PostQuitMessage(0) },
            None => {}
        }
    }
}

fn open_screenshots_folder() {
    let opened = glint_output::screenshots_folder()
        .map_err(AppError::from)
        .and_then(|folder| Ok(glint_shell::open_path(&folder)?));
    if let Err(error) = opened {
        tracing::error!(%error, "could not open the screenshots folder");
    }
}

fn primary_monitor() -> Option<Monitor> {
    let monitors = glint_platform::enumerate_monitors().ok()?;
    monitors
        .iter()
        .find(|monitor| monitor.is_primary)
        .or(monitors.first())
        .cloned()
}

/// A saved screenshot read back for the editor, placed on the primary monitor.
fn load_for_editor(path: &std::path::Path) -> Option<(Frame, Placement)> {
    let rgba = image::open(path).ok()?.to_rgba8();
    let (width, height) = rgba.dimensions();
    let frame = Frame {
        monitor: glint_platform::MonitorId(0),
        bounds: Rect::new(
            0,
            0,
            i32::try_from(width).ok()?,
            i32::try_from(height).ok()?,
        ),
        width,
        height,
        pixels: rgba
            .pixels()
            .flat_map(|p| [p[2], p[1], p[0], p[3]])
            .collect(),
    };
    let monitor = primary_monitor()?;
    let placement = Placement {
        work_area: monitor.work_area,
        capture_scale: f64::from(monitor.scale()),
    };
    Some((frame, placement))
}

/// Requests that arrive while the overlay is open are answered by that overlay, so only
/// the other events survive it.
fn events_after_capture(events: Vec<ShellEvent>) -> Vec<ShellEvent> {
    events
        .into_iter()
        .filter(|event| {
            !matches!(
                event,
                ShellEvent::Hotkey(_) | ShellEvent::TrayActivated | ShellEvent::CaptureRequested
            )
        })
        .collect()
}

fn is_installed_copy() -> bool {
    let installation = Installation::for_user();
    let exe = std::env::current_exe();
    matches!((installation, exe), (Ok(installation), Ok(exe)) if installation.contains(&exe))
}

/// Runs the setup of a newer version, which closes this Glint and starts the new one.
fn start_setup(setup: &std::path::Path) -> Result<(), glint_shell::ShellError> {
    std::process::Command::new(setup).arg(SILENT_FLAG).spawn()?;
    tracing::info!(setup = %setup.display(), "update started");
    Ok(())
}

/// Installs this executable for the current user and starts the installed copy, which stays in
/// the notification area after a silent setup.
fn install(exe: &std::path::Path, silent: bool) -> Result<(), AppError> {
    let installation = Installation::for_user()?;
    HostWindow::close_running_instance(QUIT_PATIENCE)?;
    let installed = installation.install(exe, env!("CARGO_PKG_VERSION"))?;
    tracing::info!(path = %installed.display(), "installed");
    std::process::Command::new(&installed)
        .args(silent.then_some(BACKGROUND_FLAG))
        .spawn()
        .map_err(glint_shell::ShellError::from)?;
    Ok(())
}

/// Removes Glint for the current user, as Settings › Apps asks.
fn uninstall() -> Result<(), AppError> {
    let installation = Installation::for_user()?;
    HostWindow::close_running_instance(QUIT_PATIENCE)?;
    Autostart::glint().disable()?;
    installation.uninstall()?;
    if let Some(thumbnails) = thumbnail_folder() {
        let _ = std::fs::remove_dir_all(thumbnails);
    }
    glint_shell::remove_folder_after_exit(&installation.folder)?;
    tracing::info!("uninstalled");
    Ok(())
}

/// Setup has no window of its own, so a failure is shown in a message box, or only in the exit
/// code of a silent setup.
fn report_setup(result: Result<(), AppError>, silent: bool) {
    let Err(error) = result else {
        return;
    };
    tracing::error!(%error, "setup failed");
    if !silent {
        let message = format!("Glint: {error}");
        // SAFETY: a plain modal message with no owner window.
        unsafe {
            MessageBoxW(
                None,
                &windows::core::HSTRING::from(message),
                windows::core::w!("Glint"),
                MB_ICONERROR,
            );
        }
    }
    std::process::exit(1);
}

/// Builds Glint's colours from the Windows accent the user has now.
fn apply_accent() {
    let accent = glint_platform::accent_color();
    let theme = glint_render::Theme::from_accent(accent);
    if theme != glint_render::theme() {
        tracing::info!(?accent, "accent colour applied");
    }
    glint_render::set_theme(theme);
}

fn load_settings() -> Settings {
    let path = match Settings::default_path() {
        Ok(path) => path,
        Err(error) => {
            tracing::warn!(%error, "no settings folder; using defaults");
            return Settings::default();
        }
    };
    if !path.exists()
        && let Err(error) = Settings::default().save(&path)
    {
        tracing::warn!(%error, path = %path.display(), "could not write default settings");
    }
    Settings::load(&path).unwrap_or_else(|error| {
        tracing::warn!(%error, path = %path.display(), "settings unreadable; using defaults");
        Settings::default()
    })
}

fn set_autostart(enabled: bool) -> Result<(), AppError> {
    let entry = Autostart::glint();
    if enabled {
        let exe = std::env::current_exe().map_err(glint_shell::ShellError::from)?;
        entry.enable(&Autostart::command_for(&exe))?;
    } else {
        entry.disable()?;
    }
    tracing::info!(enabled, "autostart changed");
    Ok(())
}

/// Keeps an enabled autostart entry pointing at this executable after it moves.
fn refresh_autostart() {
    let entry = Autostart::glint();
    let Ok(Some(registered)) = entry.command() else {
        return;
    };
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let current = Autostart::command_for(&exe);
    if registered != current
        && let Err(error) = entry.enable(&current)
    {
        tracing::warn!(%error, "could not update the autostart entry");
    }
}

/// The monitor showing most of `bounds`, where the preview card appears; the primary one when
/// none shows any of it.
fn home_monitor(monitors: &[Monitor], bounds: Rect) -> Option<&Monitor> {
    let area = |monitor: &&Monitor| {
        monitor.bounds.intersection(bounds).map_or(0, |shared| {
            i64::from(shared.width()) * i64::from(shared.height())
        })
    };
    monitors
        .iter()
        .filter(|monitor| area(monitor) > 0)
        .max_by_key(area)
        .or_else(|| monitors.iter().find(|monitor| monitor.is_primary))
        .or(monitors.first())
}

/// Copies the screenshot to the clipboard and saves it to the Screenshots folder.
fn deliver(image: &Frame, settings: &Settings) -> Result<std::path::PathBuf, AppError> {
    let started = Instant::now();
    if settings.copy_to_clipboard {
        glint_output::copy_image(image)?;
    }
    let copied = started.elapsed();
    let folder = if settings.save_to_folder {
        glint_output::screenshots_folder()?
    } else {
        scratch_folder()
    };
    let path = glint_output::save_png(image, &folder, glint_output::Timestamp::now())?;
    tracing::info!(
        path = %path.display(),
        width = image.width,
        height = image.height,
        ?copied,
        total = ?started.elapsed(),
        clipboard = settings.copy_to_clipboard,
        "screenshot delivered"
    );
    Ok(path)
}

/// Where captures go when they are not saved to the Screenshots folder: the preview card and
/// the editor still need a file to drag and to save over.
fn scratch_folder() -> std::path::PathBuf {
    std::env::temp_dir().join("Glint")
}

/// Removes the captures and the setup file a previous run left in the scratch folder.
fn clear_scratch_folder() {
    let Ok(entries) = std::fs::read_dir(scratch_folder()) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "png" || extension == "exe")
        {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The beginning of a longer text on one line, for a notification.
fn excerpt(text: &str) -> String {
    const LETTERS: usize = 120;
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(LETTERS) {
        Some((end, _)) => format!("{}…", line[..end].trim_end()),
        None => line,
    }
}

/// The pixels the user picked, cut from the frozen frames and trimmed to the desktop.
fn picked_image(outcome: Outcome, frames: &[Frame]) -> Option<Frame> {
    let region = match outcome {
        Outcome::Region(region) | Outcome::Window { frame: region, .. } => region,
        Outcome::Pixel(_) | Outcome::Cancelled => return None,
    };
    let desktop = frames
        .iter()
        .map(|frame| frame.bounds)
        .reduce(Rect::union)?;
    glint_capture::compose(frames, region.intersection(desktop)?)
}

/// What the user took from the screen.
#[derive(Debug, PartialEq, Eq)]
enum Captured {
    Image {
        image: Frame,
        mode: CaptureMode,
        /// Where it was taken on the desktop; a scrolled page is taller than that.
        place: Rect,
    },
    /// The color of one pixel as `#RRGGBB`.
    Color(String),
}

impl Captured {
    fn whole(image: Frame, mode: CaptureMode) -> Self {
        let place = image.bounds;
        Self::Image { image, mode, place }
    }
}

fn color_at(point: Point, frames: &[Frame]) -> Option<String> {
    let frame = frames.iter().find(|frame| frame.bounds.contains(point))?;
    let origin = frame.bounds.origin();
    Some(Loupe::sample(frame, (point.x - origin.x, point.y - origin.y)).center_hex())
}

/// Lets the user pick a part of the screen and what to do with it.
fn capture(gpu: &Gpu, renderers: &mut Renderers) -> Result<Option<Captured>, AppError> {
    let started = Instant::now();
    let monitors = glint_platform::enumerate_monitors()?;
    let frames = glint_capture::freeze_monitors(&monitors)?;
    let windows = glint_platform::snapshot_windows(Some(std::process::id()))?;
    let cursor = cursor_position();

    let bounds = monitors.iter().map(|monitor| monitor.bounds).collect();
    let mut session = SelectionSession::new(windows, bounds);
    session.pointer_moved(cursor, glint_overlay::DragModifiers::default());
    let mut overlay = Overlay::open(gpu, renderers, &monitors, &frames, &session)?;
    overlay.focus_at(cursor);
    tracing::info!(elapsed = ?started.elapsed(), "overlay shown");
    let outcome = overlay.run(gpu, renderers, &mut session)?;
    let mode = overlay.mode();
    drop(overlay);
    tracing::info!(?outcome, ?mode, "selection made");
    if let Outcome::Pixel(point) = outcome {
        return Ok(color_at(point, &frames).map(Captured::Color));
    }
    if mode == CaptureMode::Scrolling {
        let clicked = session.pointer().unwrap_or(cursor);
        return scroll_page(gpu, renderers, &monitors, outcome, clicked);
    }
    if let Outcome::Window { id, frame } = outcome {
        match glint_capture::capture_window(id, frame) {
            Ok(image) => {
                tracing::info!(
                    width = image.width,
                    height = image.height,
                    "window captured whole"
                );
                return Ok(Some(Captured::whole(image, mode)));
            }
            Err(error) => {
                tracing::warn!(%error, "window capture failed; cutting it from the frozen screen");
            }
        }
    }
    Ok(picked_image(outcome, &frames).map(|image| Captured::whole(image, mode)))
}

/// Scrolls what the user picked to its end and returns it as one image.
fn scroll_page(
    gpu: &Gpu,
    renderers: &mut Renderers,
    monitors: &[Monitor],
    picked: Outcome,
    clicked: Point,
) -> Result<Option<Captured>, AppError> {
    let target = match picked {
        Outcome::Window { id, .. } => Target::in_window(id, clicked, monitors),
        Outcome::Region(region) => Target::in_region(region, monitors),
        Outcome::Pixel(_) | Outcome::Cancelled => None,
    };
    let Some(target) = target else {
        return Ok(None);
    };
    let Some(monitor) = monitors.iter().find(|monitor| monitor.id == target.monitor) else {
        return Ok(None);
    };
    let text = match Language::of_user_interface() {
        Language::Russian => &ScrollText::RUSSIAN,
        Language::English => &ScrollText::ENGLISH,
    };
    let started = Instant::now();
    let _hold = Hold::on(&target);
    let mut page = target;
    let outcome = glint_scroll::record(
        gpu,
        &mut renderers.chrome,
        &target,
        &mut page,
        monitor,
        text,
    )?;
    tracing::info!(?target, elapsed = ?started.elapsed(), "page scrolled");
    Ok(match outcome {
        glint_scroll::Outcome::Image(image) => Some(Captured::Image {
            image,
            mode: CaptureMode::Scrolling,
            place: target.area,
        }),
        glint_scroll::Outcome::Cancelled => None,
    })
}

fn cursor_position() -> Point {
    let mut point = POINT::default();
    // SAFETY: `point` is a live out-parameter.
    if let Err(error) = unsafe { GetCursorPos(&raw mut point) } {
        tracing::warn!(%error, "cursor position unavailable");
    }
    Point::new(point.x, point.y)
}

/// A log larger than this is kept as the previous log when Glint starts.
const LOG_LIMIT: u64 = 2 * 1024 * 1024;

/// Logs to the console and to `%LOCALAPPDATA%\Glint\glint.log`, which keeps the last run or two.
fn init_logging() {
    use tracing_subscriber::fmt::writer::MakeWriterExt;
    let filter = EnvFilter::try_from_env("GLINT_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false);
    match open_log() {
        Some(file) => builder
            .with_writer(std::io::stdout.and(std::sync::Mutex::new(file)))
            .init(),
        None => builder.init(),
    }
}

/// `%LOCALAPPDATA%\Glint`, where Glint keeps its own files.
fn data_folder() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Glint"))
}

fn thumbnail_folder() -> Option<std::path::PathBuf> {
    Some(data_folder()?.join("thumbnails"))
}

fn open_log() -> Option<std::fs::File> {
    let folder = data_folder()?;
    std::fs::create_dir_all(&folder).ok()?;
    let path = folder.join("glint.log");
    rotate_log(&path, &folder.join("glint.old.log"), LOG_LIMIT);
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()
}

/// Moves `log` aside to `old` once it grows past `limit` bytes.
fn rotate_log(log: &std::path::Path, old: &std::path::Path, limit: u64) {
    if std::fs::metadata(log).is_ok_and(|meta| meta.len() > limit) {
        let _ = std::fs::rename(log, old);
    }
}

fn enable_per_monitor_dpi() {
    // SAFETY: called once at startup before any window exists.
    if let Err(error) =
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) }
    {
        tracing::warn!(%error, "per-monitor DPI awareness was already set");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_platform::{MonitorId, WindowId};

    fn frame(bounds: Rect) -> Frame {
        let pixels = vec![255; (bounds.width() * bounds.height() * 4) as usize];
        Frame {
            monitor: MonitorId(1),
            bounds,
            width: bounds.width(),
            height: bounds.height(),
            pixels,
        }
    }

    fn monitor(bounds: Rect, is_primary: bool) -> Monitor {
        Monitor {
            id: MonitorId(bounds.left as isize),
            device_name: String::new(),
            bounds,
            work_area: bounds,
            dpi: 96,
            refresh_hz: 60.0,
            hdr_enabled: false,
            is_primary,
        }
    }

    #[test]
    fn the_card_goes_to_the_monitor_showing_most_of_the_capture() {
        let monitors = [
            monitor(Rect::new(-1920, 363, 0, 1443), false),
            monitor(Rect::new(0, 0, 2560, 1440), true),
        ];
        let mostly_left = Rect::new(-1000, 400, 200, 800);
        assert_eq!(
            home_monitor(&monitors, mostly_left).unwrap().bounds.left,
            -1920
        );
        let mostly_right = Rect::new(-100, 400, 900, 800);
        assert_eq!(
            home_monitor(&monitors, mostly_right).unwrap().bounds.left,
            0
        );
        let nowhere = Rect::new(9000, 9000, 9100, 9100);
        assert!(home_monitor(&monitors, nowhere).unwrap().is_primary);
        assert!(home_monitor(&[], mostly_left).is_none());
    }

    #[test]
    fn a_large_log_is_moved_aside_and_a_small_one_kept() {
        let folder = std::env::temp_dir().join(format!("glint-log-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (log, old) = (folder.join("glint.log"), folder.join("glint.old.log"));
        std::fs::write(&log, vec![b'x'; 10]).unwrap();
        rotate_log(&log, &old, 100);
        assert!(log.exists() && !old.exists());
        std::fs::write(&log, vec![b'x'; 200]).unwrap();
        rotate_log(&log, &old, 100);
        assert!(!log.exists() && old.exists());
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn only_non_capture_events_survive_a_capture() {
        let events = vec![
            ShellEvent::Hotkey(0),
            ShellEvent::TaskbarRestarted,
            ShellEvent::CaptureRequested,
            ShellEvent::TrayActivated,
            ShellEvent::TrayMenu { x: 1, y: 2 },
        ];
        assert_eq!(
            events_after_capture(events),
            [
                ShellEvent::TaskbarRestarted,
                ShellEvent::TrayMenu { x: 1, y: 2 }
            ]
        );
    }

    #[test]
    fn a_notification_shows_only_the_beginning_of_a_long_text() {
        assert_eq!(excerpt("one\r\n  two"), "one two");
        let long = "слово ".repeat(40);
        let shown = excerpt(&long);
        assert!(shown.ends_with("слово…"), "{shown}");
        assert_eq!(shown.chars().count(), 120);
    }

    #[test]
    fn a_picked_pixel_becomes_its_color() {
        let mut left = frame(Rect::new(-10, 0, 0, 10));
        let right = frame(Rect::new(0, 0, 10, 10));
        let at = (3 * 10 + 8) * 4;
        left.pixels[at..at + 4].copy_from_slice(&[0x33, 0x22, 0x11, 255]);
        let frames = [left, right];
        assert_eq!(
            color_at(Point::new(-2, 3), &frames).as_deref(),
            Some("#112233")
        );
        assert_eq!(
            color_at(Point::new(2, 3), &frames).as_deref(),
            Some("#FFFFFF")
        );
        assert_eq!(color_at(Point::new(50, 3), &frames), None);
    }

    #[test]
    fn picked_image_follows_the_outcome_and_trims_off_screen_parts() {
        let frames = [frame(Rect::new(0, 0, 100, 80))];
        let region = picked_image(Outcome::Region(Rect::new(10, 10, 40, 30)), &frames).unwrap();
        assert_eq!((region.width, region.height), (30, 20));

        let window = Outcome::Window {
            id: WindowId(1),
            frame: Rect::new(-20, 50, 60, 120),
        };
        let image = picked_image(window, &frames).unwrap();
        assert_eq!(image.bounds, Rect::new(0, 50, 60, 80));

        assert_eq!(picked_image(Outcome::Cancelled, &frames), None);
        assert_eq!(
            picked_image(Outcome::Region(Rect::new(200, 200, 210, 210)), &frames),
            None
        );
        assert_eq!(
            picked_image(Outcome::Region(Rect::new(0, 0, 5, 5)), &[]),
            None
        );
    }
}
