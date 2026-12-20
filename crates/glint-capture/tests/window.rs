use std::time::{Duration, Instant};

use glint_capture::capture_window;
use glint_platform::{Rect, WindowId};
use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, HBRUSH};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW,
    RegisterClassExW, SW_SHOWNOACTIVATE, ShowWindow, WINDOW_EX_STYLE, WNDCLASSEXW,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR};

unsafe extern "system" fn plain(
    hwnd: HWND,
    message: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    // SAFETY: default handling, which paints the class background.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

fn window(
    class: &str,
    color: u32,
    ex: WINDOW_EX_STYLE,
    style: u32,
    rect: (i32, i32, i32, i32),
) -> HWND {
    let name = HSTRING::from(class);
    // SAFETY: registers a class and creates a window owned by this test thread.
    unsafe {
        let instance = GetModuleHandleW(None).unwrap();
        let brush: HBRUSH = CreateSolidBrush(COLORREF(color));
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(plain),
            hInstance: instance.into(),
            hbrBackground: brush,
            lpszClassName: PCWSTR(name.as_ptr()),
            ..WNDCLASSEXW::default()
        };
        RegisterClassExW(&raw const class);
        let hwnd = CreateWindowExW(
            ex,
            PCWSTR(name.as_ptr()),
            &name,
            windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE(style),
            rect.0,
            rect.1,
            rect.2,
            rect.3,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .unwrap();
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        hwnd
    }
}

fn pump(duration: Duration) {
    let started = Instant::now();
    while started.elapsed() < duration {
        let mut message = MSG::default();
        // SAFETY: a plain message pump for this test's windows.
        unsafe {
            while PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&raw const message);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn frame_bounds(hwnd: HWND) -> Rect {
    let mut rect = RECT::default();
    // SAFETY: fills `rect` for a live window.
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut rect).cast(),
            size_of::<RECT>() as u32,
        )
        .unwrap();
    }
    Rect::new(rect.left, rect.top, rect.right, rect.bottom)
}

#[test]
fn a_covered_window_is_captured_whole_with_round_transparent_corners() {
    // SAFETY: affects only this test thread.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let red = window(
        "GlintTestRed",
        0x0000_00FF,
        WINDOW_EX_STYLE(0),
        WS_OVERLAPPEDWINDOW.0,
        (200, 200, 600, 400),
    );
    let blue = window(
        "GlintTestBlue",
        0x00FF_0000,
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
        WS_POPUP.0,
        (350, 300, 150, 120),
    );
    pump(Duration::from_millis(400));

    let bounds = frame_bounds(red);
    let image = capture_window(WindowId(red.0 as isize), bounds).unwrap();
    let pixel = |x: u32, y: u32| {
        let offset = ((y * image.width + x) * 4) as usize;
        <[u8; 4]>::try_from(&image.pixels[offset..offset + 4]).unwrap()
    };
    assert_eq!(
        (image.width as i32, image.height as i32),
        (bounds.width() as i32, bounds.height() as i32)
    );
    assert_eq!(image.bounds.left, bounds.left);

    let covered = pixel(250 - 200 + 10, 200);
    assert!(
        covered[2] > 200 && covered[0] < 60,
        "the red window shows through the blue one: {covered:?}"
    );
    let corner = pixel(0, 0);
    println!(
        "corner pixel {corner:?}, centre {:?}",
        pixel(image.width / 2, image.height / 2)
    );
    assert!(
        corner[3] < 128,
        "Windows 11 corners are transparent: {corner:?}"
    );

    // SAFETY: the windows belong to this test.
    unsafe {
        let _ = DestroyWindow(blue);
        let _ = DestroyWindow(red);
    }
}
