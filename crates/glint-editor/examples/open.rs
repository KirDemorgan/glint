//! Opens the editor on a PNG without the rest of Glint, for trying the editor by hand.
//!
//! `cargo run -p glint-editor --example open -- <screenshot.png>`

use std::path::PathBuf;

use glint_capture::Frame;
use glint_editor::{EditorEvent, EditorText, EditorWindow, Placement};
use glint_platform::{MonitorId, Rect};
use glint_render::{ChromeRenderer, Gpu};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, MSG, TranslateMessage,
};

fn main() {
    // SAFETY: called once before any window exists.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let path = PathBuf::from(std::env::args().nth(1).expect("screenshot path"));
    let rgba = image::open(&path).expect("readable image").to_rgba8();
    let (width, height) = rgba.dimensions();
    let frame = Frame {
        monitor: MonitorId(0),
        bounds: Rect::new(0, 0, width as i32, height as i32),
        width,
        height,
        pixels: rgba
            .pixels()
            .flat_map(|p| [p[2], p[1], p[0], p[3]])
            .collect(),
    };
    let monitors = glint_platform::enumerate_monitors().expect("monitors");
    let primary = monitors
        .iter()
        .find(|m| m.is_primary)
        .unwrap_or(&monitors[0]);
    let placement = Placement {
        work_area: primary.work_area,
        capture_scale: f64::from(primary.scale()),
    };

    let gpu = Gpu::new().expect("GPU");
    let mut renderer = ChromeRenderer::new(&gpu).expect("renderer");
    let mut editor =
        EditorWindow::open(&gpu, frame, &path, placement, &EditorText::RUSSIAN).expect("editor");
    let mut message = MSG::default();
    // SAFETY: a plain message loop on the thread that owns the window.
    while unsafe { GetMessageW(&raw mut message, None, 0, 0) }.as_bool() {
        // SAFETY: `message` was just filled by GetMessageW.
        unsafe {
            let _ = TranslateMessage(&raw const message);
            DispatchMessageW(&raw const message);
        }
        if editor.update(&gpu, &mut renderer) == Some(EditorEvent::Closed) {
            break;
        }
    }
}
