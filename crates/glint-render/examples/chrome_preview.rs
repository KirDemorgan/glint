//! Renders the capture overlay over a fresh screenshot of the primary monitor to a PNG.

#[path = "../tests/common/mod.rs"]
mod common;

use glint_render::{
    CaptureMode, Chrome, ChromeHighlight, ChromeRenderer, Gpu, PanelControl, PanelText, PanelsView,
};
use vello::kurbo::Rect;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // SAFETY: called once before any monitor query.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let out = std::env::args()
        .nth(1)
        .ok_or("usage: chrome_preview <out.png>")?;

    let monitor = glint_platform::enumerate_monitors()?
        .into_iter()
        .find(|m| m.is_primary)
        .ok_or("no primary monitor")?;
    let frame = glint_capture::freeze_monitors(std::slice::from_ref(&monitor))?.remove(0);
    let (w, h) = (f64::from(frame.width), f64::from(frame.height));
    let rect = Rect::new(w * 0.3, h * 0.3, w * 0.62, h * 0.66).round();
    let scale = f64::from(monitor.scale());
    let area = monitor.work_area.relative_to(monitor.bounds.origin());
    let layout = ChromeRenderer::new(&Gpu::new()?)?.panel_layout(
        Rect::new(
            f64::from(area.left),
            f64::from(area.top),
            f64::from(area.right),
            f64::from(area.bottom),
        ),
        scale,
        &PanelText::RUSSIAN,
    );
    let glass = layout.glass(1.0);
    let chrome = Chrome {
        width: frame.width,
        height: frame.height,
        scale,
        dim: 0.26,
        highlight: ChromeHighlight::Region {
            rect,
            label: format!("{} × {}", rect.width(), rect.height()),
        },
        loupe: None,
        panels: Some(PanelsView {
            layout,
            selected: CaptureMode::Screenshot,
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
