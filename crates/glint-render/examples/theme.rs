//! Prints the Glint theme for an accent colour and renders swatches of it.
//!
//! `cargo run -p glint-render --example theme -- <out.png> [RRGGBB ...]`

use glint_render::{ChromeRenderer, Gpu, Oklch, Theme};
use vello::Scene;
use vello::kurbo::{Affine, Rect, RoundedRect};
use vello::peniko::{Color, Fill};

fn hex(color: Color) -> String {
    let c = color.to_rgba8();
    format!("#{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}

fn main() {
    let mut args = std::env::args().skip(1);
    let output = args.next().unwrap_or_else(|| "theme.png".into());
    let accents: Vec<Option<[u8; 3]>> = args
        .map(|text| {
            let value = u32::from_str_radix(&text, 16).expect("RRGGBB");
            let [_, r, g, b] = value.to_be_bytes();
            Some([r, g, b])
        })
        .collect();
    let rows = accents.len().max(1);
    let (cell, gap) = (120.0, 12.0);
    let width = 4.0 * cell + 5.0 * gap;
    let height = rows as f64 * (cell * 0.5 + gap) + gap;
    let mut scene = Scene::new();
    scene.fill(
        Fill::NonZero,
        Affine::IDENTITY,
        Color::from_rgb8(28, 28, 30),
        None,
        &Rect::new(0.0, 0.0, width, height),
    );
    for (row, accent) in accents
        .iter()
        .copied()
        .chain(std::iter::once(None))
        .take(rows)
        .enumerate()
    {
        let theme = Theme::from_accent(accent);
        let source = accent.map_or(Color::from_rgb8(90, 90, 90), |[r, g, b]| {
            Color::from_rgb8(r, g, b)
        });
        println!(
            "accent {:?} (hue {:.0}) -> accent {} hover {} glow {}",
            accent.map(|[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}")),
            accent.map_or(f64::NAN, |rgb| Oklch::from_srgb(rgb).h),
            hex(theme.accent),
            hex(theme.accent_hover),
            hex(theme.glow)
        );
        let y = gap + row as f64 * (cell * 0.5 + gap);
        for (column, color) in [source, theme.accent, theme.accent_hover, theme.glow]
            .into_iter()
            .enumerate()
        {
            let x = gap + column as f64 * (cell + gap);
            let swatch = RoundedRect::new(x, y, x + cell, y + cell * 0.5, 10.0);
            scene.fill(Fill::NonZero, Affine::IDENTITY, color, None, &swatch);
        }
    }
    let gpu = Gpu::new().expect("GPU");
    let mut renderer = ChromeRenderer::new(&gpu).expect("renderer");
    let rgba = renderer
        .render_rgba(&gpu, &scene, width as u32, height as u32)
        .expect("render");
    image::RgbaImage::from_raw(width as u32, height as u32, rgba)
        .expect("size")
        .save(&output)
        .expect("write");
}
