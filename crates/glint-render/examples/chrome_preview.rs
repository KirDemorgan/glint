//! Renders the capture overlay to a PNG, over a fresh screenshot of the primary monitor or over a
//! given picture of a desktop.
//!
//! `cargo run -p glint-render --example chrome_preview -- <out.png> [desktop.png scale [en [picker]]]`

#[path = "../tests/common/mod.rs"]
mod common;

use glint_capture::Frame;
use glint_platform::MonitorId;
use glint_render::{
    CaptureMode, Chrome, ChromeHighlight, ChromeRenderer, Gpu, Loupe, PanelControl, PanelText,
    PanelsView,
};
use vello::kurbo::Rect;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

const TASKBAR_HEIGHT: f64 = 48.0;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // SAFETY: called once before any monitor query.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let mut args = std::env::args().skip(1);
    let out = args
        .next()
        .ok_or("usage: chrome_preview <out.png> [desktop.png scale [en [picker]]]")?;
    let (frame, scale, work_area) = match args.next() {
        Some(desktop) => {
            let scale: f64 = args.next().ok_or("scale after the desktop")?.parse()?;
            let frame = desktop_frame(&desktop)?;
            let (w, h) = (f64::from(frame.width), f64::from(frame.height));
            let taskbar = (TASKBAR_HEIGHT * scale).round();
            (frame, scale, Rect::new(0.0, 0.0, w, h - taskbar))
        }
        None => primary_monitor()?,
    };
    let text = if args.next().as_deref() == Some("en") {
        &PanelText::ENGLISH
    } else {
        &PanelText::RUSSIAN
    };

    let picking = args.next().as_deref() == Some("picker");
    let selected = if picking {
        CaptureMode::ColorPicker
    } else {
        CaptureMode::Screenshot
    };

    let (w, h) = (f64::from(frame.width), f64::from(frame.height));
    let rect = Rect::new(w * 0.3, h * 0.3, w * 0.62, h * 0.66).round();
    let layout = ChromeRenderer::new(&Gpu::new()?)?.panel_layout(work_area, scale, text);
    let glass = layout.glass(1.0, selected);
    let chrome = Chrome {
        width: frame.width,
        height: frame.height,
        scale,
        dim: if picking { 0.0 } else { 0.26 },
        highlight: if picking {
            ChromeHighlight::None
        } else {
            ChromeHighlight::Region {
                rect,
                label: format!("{} × {}", rect.width(), rect.height()),
            }
        },
        loupe: picking.then(|| {
            let middle = (
                frame.width.cast_signed() / 2,
                frame.height.cast_signed() / 2,
            );
            Loupe::sample(&frame, middle)
        }),
        panels: Some(PanelsView {
            layout,
            selected,
            hovered: Some(PanelControl::FullScreen),
            opacity: 1.0,
        }),
    };

    let bgra = common::composite_with_glass(&frame, 0.0, Some(&chrome), &glass);
    let rgba: Vec<u8> = bgra
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[2], p[1], p[0], p[3]])
        .collect();
    image::save_buffer(
        &out,
        &rgba,
        frame.width,
        frame.height,
        image::ColorType::Rgba8,
    )?;
    Ok(())
}

fn primary_monitor() -> Result<(Frame, f64, Rect), Box<dyn std::error::Error>> {
    let monitor = glint_platform::enumerate_monitors()?
        .into_iter()
        .find(|m| m.is_primary)
        .ok_or("no primary monitor")?;
    let frame = glint_capture::freeze_monitors(std::slice::from_ref(&monitor))?.remove(0);
    let area = monitor.work_area.relative_to(monitor.bounds.origin());
    let work_area = Rect::new(
        f64::from(area.left),
        f64::from(area.top),
        f64::from(area.right),
        f64::from(area.bottom),
    );
    Ok((frame, f64::from(monitor.scale()), work_area))
}

fn desktop_frame(path: &str) -> Result<Frame, Box<dyn std::error::Error>> {
    let rgba = image::open(path)?.to_rgba8();
    let (width, height) = rgba.dimensions();
    Ok(Frame {
        monitor: MonitorId(0),
        bounds: glint_platform::Rect::new(0, 0, width.cast_signed(), height.cast_signed()),
        width,
        height,
        pixels: rgba
            .pixels()
            .flat_map(|p| [p[2], p[1], p[0], p[3]])
            .collect(),
    })
}
