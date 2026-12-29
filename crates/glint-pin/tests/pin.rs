use glint_capture::Frame;
use glint_pin::{Pin, PinAction};
use glint_platform::{Rect, enumerate_monitors};
use glint_render::{ChromeRenderer, Gpu};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RIGHT};
use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_KEYDOWN};

#[test]
fn a_pinned_capture_is_on_the_screen_pixel_for_pixel_until_escape() {
    // SAFETY: affects only this test thread.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let monitors = enumerate_monitors().unwrap();
    let monitor = &monitors[0];
    let (left, top) = (monitor.work_area.left + 60, monitor.work_area.top + 60);
    let place = Rect::new(left, top, left + 120, top + 90);
    let image = Frame {
        monitor: monitor.id,
        bounds: place,
        width: 120,
        height: 90,
        pixels: (0..90_u32)
            .flat_map(|y| (0..120_u32).map(move |x| [(x * 2) as u8, (y * 2) as u8, 77, 255]))
            .flatten()
            .collect(),
    };
    let gpu = Gpu::new().expect("a DX12 adapter is available");
    let mut renderer = ChromeRenderer::new(&gpu).unwrap();
    let mut pin = Pin::new(
        &gpu,
        &mut renderer,
        image.clone(),
        Some(place),
        monitor.work_area,
        f64::from(monitor.scale()),
    )
    .unwrap();

    let inner = Rect::new(left + 20, top + 20, left + 60, top + 70);
    let shown = |inner: Rect| {
        std::thread::sleep(std::time::Duration::from_millis(150));
        glint_capture::capture_region(monitor.id, inner)
            .unwrap()
            .pixels
    };
    assert_eq!(shown(inner), image.crop(inner).unwrap().pixels);

    let press = |pin: &Pin, key: u16| {
        // SAFETY: a key message for this test's own window.
        unsafe {
            SendMessageW(
                pin.hwnd(),
                WM_KEYDOWN,
                Some(WPARAM(key.into())),
                Some(LPARAM(0)),
            )
        };
    };
    press(&pin, VK_RIGHT.0);
    assert_eq!(pin.update(&gpu, &mut renderer), None);
    let moved = Rect::new(inner.left + 1, inner.top, inner.right + 1, inner.bottom);
    assert_eq!(shown(moved), image.crop(inner).unwrap().pixels);

    press(&pin, VK_ESCAPE.0);
    assert_eq!(pin.update(&gpu, &mut renderer), Some(PinAction::Close));
}
