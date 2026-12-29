//! Captures the page in an open window to its end.
//!
//! `cargo run --release -p glint-scroll --example page -- <part of the window title> <out.png> [post]`
//!
//! With `post` the wheel is sent to the window as messages, and the pointer stays where it is.

use std::time::Instant;

use glint_capture::Frame;
use glint_platform::{Point, enumerate_monitors, snapshot_windows};
use glint_render::{ChromeRenderer, Gpu};
use glint_scroll::{Hold, Outcome, Page, ScrollText, Target, record};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_MOUSEWHEEL};

struct Posted(Target);

impl Page for Posted {
    fn capture(&mut self) -> Option<Frame> {
        self.0.capture()
    }

    fn scroll(&mut self, notches: i32) {
        let center = self.0.center();
        let position = (center.x & 0xFFFF) as isize | ((center.y & 0xFFFF) as isize) << 16;
        let wheel = ((-notches * 120) as i16 as u16 as usize) << 16;
        // SAFETY: a wheel message for a window that may already be gone.
        let _ = unsafe {
            PostMessageW(
                Some(self.0.window.hwnd()),
                WM_MOUSEWHEEL,
                WPARAM(wheel),
                LPARAM(position),
            )
        };
    }

    fn is_reachable(&self) -> bool {
        true
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // SAFETY: called once before any window query.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let mut args = std::env::args().skip(1);
    let (Some(title), Some(out)) = (args.next(), args.next()) else {
        return Err("usage: page <part of the window title> <out.png> [post]".into());
    };
    let post = args.next().as_deref() == Some("post");

    let monitors = enumerate_monitors()?;
    let windows = snapshot_windows(None)?;
    let window = windows
        .iter()
        .find(|window| window.title.contains(&title))
        .ok_or("no such window")?;
    let center = Point::new(
        i32::midpoint(window.frame.left, window.frame.right),
        i32::midpoint(window.frame.top, window.frame.bottom),
    );
    let target = Target::in_window(window.id, center, &monitors).ok_or("nothing to scroll")?;
    let monitor = monitors
        .iter()
        .find(|monitor| monitor.id == target.monitor)
        .ok_or("no monitor")?;
    println!("{} at {:?}", window.title, target.area);

    let gpu = Gpu::new()?;
    let mut renderer = ChromeRenderer::new(&gpu)?;
    let started = Instant::now();
    let text = &ScrollText::ENGLISH;
    let outcome = if post {
        let mut page = Posted(target);
        record(&gpu, &mut renderer, &target, &mut page, monitor, text)?
    } else {
        let _hold = Hold::on(&target);
        let mut page = target;
        record(&gpu, &mut renderer, &target, &mut page, monitor, text)?
    };
    let Outcome::Image(image) = outcome else {
        return Err("cancelled".into());
    };
    println!(
        "{} × {} in {:?}",
        image.width,
        image.height,
        started.elapsed()
    );
    let rgba: Vec<u8> = image
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[b, g, r, a]| [r, g, b, a])
        .collect();
    image::save_buffer(
        out,
        &rgba,
        image.width,
        image.height,
        image::ColorType::Rgba8,
    )?;
    Ok(())
}
