//! Opens the main window for a moment, captures it the way Glint captures any window and saves
//! the picture. Takes no input; the window closes on its own.
//!
//! `cargo run -p glint-home --example home_preview -- <recents folder> <out.png> [update label | all]`

use std::path::PathBuf;
use std::time::Duration;

use glint_home::{HomeText, HomeWindow};
use glint_platform::WindowId;
use glint_render::{ChromeRenderer, Gpu};
use glint_shell::{Icon, Settings};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
};

const SETTLE_FRAMES: u32 = 30;

fn main() {
    // SAFETY: called once before any window exists.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let mut args = std::env::args().skip(1);
    let folder = PathBuf::from(args.next().expect("recents folder"));
    let output = args.next().expect("output path");

    let monitor = glint_platform::enumerate_monitors()
        .expect("monitors")
        .into_iter()
        .find(|monitor| monitor.is_primary)
        .expect("a primary monitor");
    let gpu = Gpu::new().expect("GPU");
    let mut renderer = ChromeRenderer::new(&gpu).expect("renderer");
    let mut home = HomeWindow::open(
        &gpu,
        Settings::default(),
        true,
        &folder,
        None,
        monitor.work_area,
        &HomeText::ENGLISH,
    )
    .expect("home window");
    match args.next() {
        Some(page) if page == "all" => home.show_all_shots(),
        update => home.set_update(update),
    }
    let icons = (
        Icon::app(Icon::tray_size()).expect("small icon"),
        Icon::app(Icon::tray_size() * 2).expect("big icon"),
    );
    glint_shell::set_window_icons(home.hwnd(), &icons.0, &icons.1);

    for _ in 0..SETTLE_FRAMES {
        pump_messages();
        let _ = home.update(&gpu, &mut renderer);
        std::thread::sleep(Duration::from_millis(20));
    }

    let id = WindowId(home.hwnd().0 as isize);
    let frame = glint_platform::snapshot_windows(None)
        .expect("window list")
        .get(id)
        .expect("the home window is on screen")
        .frame;
    let capture = glint_capture::capture_window(id, frame).expect("window capture");
    drop(home);

    let rgba: Vec<u8> = capture
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[b, g, r, a]| [r, g, b, a])
        .collect();
    image::RgbaImage::from_raw(capture.width, capture.height, rgba)
        .expect("size")
        .save(&output)
        .expect("write");
    println!("{output}");
}

fn pump_messages() {
    let mut message = MSG::default();
    // SAFETY: standard message pump on the thread that owns the window.
    unsafe {
        while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&raw const message);
            DispatchMessageW(&raw const message);
        }
    }
}
