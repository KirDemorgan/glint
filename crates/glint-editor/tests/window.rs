use std::path::Path;
use std::time::{Duration, Instant};

use glint_capture::Frame;
use glint_editor::{
    Control, EditorEvent, EditorText, EditorWindow, Placement, Shape, StyleControl,
};
use glint_platform::{MonitorId, Rect};
use glint_render::{ChromeRenderer, Gpu};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, SendMessageW, WM_CHAR, WM_CLOSE, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
};

fn frame() -> Frame {
    let (width, height) = (640, 400);
    Frame {
        monitor: MonitorId(1),
        bounds: Rect::new(0, 0, width as i32, height as i32),
        width,
        height,
        pixels: vec![180; (width * height * 4) as usize],
    }
}

fn send(window: &EditorWindow, message: u32, wparam: usize, lparam: isize) {
    // SAFETY: a synthetic message to the editor's own window.
    unsafe {
        SendMessageW(
            window.hwnd(),
            message,
            Some(WPARAM(wparam)),
            Some(LPARAM(lparam)),
        )
    };
}

fn at(x: i32, y: i32) -> isize {
    ((x as u16) as isize) | (((y as u16) as isize) << 16)
}

fn pump(
    window: &mut EditorWindow,
    gpu: &Gpu,
    renderer: &mut ChromeRenderer,
) -> Option<EditorEvent> {
    let started = Instant::now();
    let mut event = None;
    while started.elapsed() < Duration::from_millis(120) {
        let mut message = MSG::default();
        // SAFETY: a plain message pump on the thread that owns the window.
        unsafe {
            while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&raw const message);
            }
        }
        event = event.or(window.update(gpu, renderer));
    }
    event
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one scripted session through the window"
)]
fn draws_with_keys_and_mouse_types_text_and_closes_when_nothing_is_unsaved() {
    // SAFETY: affects only this test thread.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let gpu = Gpu::new().expect("a DX12 adapter is available");
    let mut renderer = ChromeRenderer::new(&gpu).unwrap();
    let placement = Placement {
        work_area: Rect::new(0, 0, 1600, 1000),
        capture_scale: 1.0,
    };
    let mut window = EditorWindow::open(
        &gpu,
        frame(),
        Path::new(r"C:\missing\shot.png"),
        placement,
        &EditorText::ENGLISH,
    )
    .unwrap();
    assert_eq!(pump(&mut window, &gpu, &mut renderer), None);

    send(&window, WM_KEYDOWN, usize::from(b'R'), 0);
    send(&window, WM_LBUTTONDOWN, 0, at(400, 300));
    send(&window, WM_MOUSEMOVE, 1, at(500, 360));
    send(&window, WM_LBUTTONUP, 0, at(520, 380));
    send(&window, WM_KEYDOWN, usize::from(b'T'), 0);
    send(&window, WM_LBUTTONDOWN, 0, at(450, 450));
    send(&window, WM_LBUTTONUP, 0, at(450, 450));
    for unit in "Hi 😀".encode_utf16() {
        send(&window, WM_CHAR, usize::from(unit), 0);
    }
    send(&window, WM_KEYDOWN, 0x0D, 0);
    assert_eq!(pump(&mut window, &gpu, &mut renderer), None);

    let shapes: Vec<&Shape> = window
        .editor()
        .document()
        .contents
        .annotations
        .iter()
        .map(|a| &a.shape)
        .collect();
    assert!(matches!(shapes[0], Shape::Rect { .. }), "{shapes:?}");
    assert!(
        matches!(shapes[1], Shape::Text { text, .. } if text == "Hi 😀"),
        "{shapes:?}"
    );

    assert!(window.camera().is_fitted());
    send(
        &window,
        WM_MOUSEWHEEL,
        (120usize.wrapping_neg() & 0xFFFF) << 16,
        at(600, 400),
    );
    assert_eq!(pump(&mut window, &gpu, &mut renderer), None);
    assert!(!window.camera().is_fitted(), "the wheel scrolls the view");

    send(&window, WM_CLOSE, 0, 0);
    assert_eq!(
        pump(&mut window, &gpu, &mut renderer),
        None,
        "unsaved edits keep it open"
    );
    assert!(window.is_asking(), "and it asks inside the window");
    send(&window, WM_KEYDOWN, 0x1B, 0);
    assert_eq!(pump(&mut window, &gpu, &mut renderer), None);
    assert!(!window.is_asking(), "Escape keeps editing");

    let center_of = |window: &EditorWindow, wanted: Control| {
        window
            .toolbar()
            .controls
            .iter()
            .find(|(control, _)| *control == wanted)
            .map(|(_, rect)| rect.center())
            .unwrap()
    };
    let click = |window: &EditorWindow, x: f64, y: f64| {
        send(window, WM_LBUTTONDOWN, 0, at(x as i32, y as i32));
        send(window, WM_LBUTTONUP, 0, at(x as i32, y as i32));
    };
    let beautify = center_of(&window, Control::Beautify);
    click(&window, beautify.x, beautify.y);
    assert_eq!(pump(&mut window, &gpu, &mut renderer), None);
    let swatch = window
        .style_panel()
        .expect("the panel opened")
        .controls()
        .iter()
        .find(|(control, _)| *control == StyleControl::Backdrop(Some(2)))
        .map(|(_, rect)| rect.center())
        .unwrap();
    click(&window, swatch.x, swatch.y);
    assert_eq!(pump(&mut window, &gpu, &mut renderer), None);
    assert_eq!(
        window
            .editor()
            .document()
            .contents
            .beautify
            .map(|style| style.backdrop),
        Some(2)
    );
    click(&window, 5.0, 300.0);
    assert_eq!(pump(&mut window, &gpu, &mut renderer), None);
    assert!(
        window.style_panel().is_none(),
        "a click elsewhere closes the panel"
    );
    let undo_button = center_of(&window, Control::Undo);
    click(&window, undo_button.x, undo_button.y);
    assert_eq!(pump(&mut window, &gpu, &mut renderer), None);
    assert_eq!(window.editor().document().contents.beautify, None);

    let undo = window
        .toolbar()
        .controls
        .iter()
        .find(|(control, _)| *control == Control::Undo)
        .map(|(_, rect)| rect.center())
        .unwrap();
    for _ in 0..2 {
        send(&window, WM_LBUTTONDOWN, 0, at(undo.x as i32, undo.y as i32));
        send(&window, WM_LBUTTONUP, 0, at(undo.x as i32, undo.y as i32));
    }
    assert_eq!(pump(&mut window, &gpu, &mut renderer), None);
    assert_eq!(window.editor().document().contents.annotations, []);

    send(&window, WM_CLOSE, 0, 0);
    assert_eq!(
        pump(&mut window, &gpu, &mut renderer),
        Some(EditorEvent::Closed),
        "nothing unsaved, so no question"
    );
}
