//! Renders the liquid-glass magnifier over a small settings panel, light and dark side by side.
//!
//! `cargo run -p glint-render --example lens_preview -- [out.png] [scale] [zoom]`

use glint_render::{ChromeRenderer, FontWeight, GlassLens, Gpu, Oklch, TextStyle, Typesetter};
use vello::Scene;
use vello::kurbo::{Affine, Circle, Point, Rect, RoundedRect};
use vello::peniko::{Color, Fill};

const CELL: (f64, f64) = (420.0, 300.0);

struct Palette {
    page: Color,
    card: Color,
    ink: Color,
    muted: Color,
    rule: Color,
}

fn main() {
    let mut args = std::env::args().skip(1);
    let output = args.next().unwrap_or_else(|| "lens.png".into());
    let scale: f64 = args.next().map_or(1.5, |s| s.parse().expect("scale"));
    let zoom: f64 = args.next().map_or(2.5, |s| s.parse().expect("zoom"));

    let gpu = Gpu::new().expect("GPU");
    let mut renderer = ChromeRenderer::new(&gpu).expect("renderer");
    let mut text = Typesetter::new();
    let light = Palette {
        page: Color::from_rgb8(242, 242, 246),
        card: Color::WHITE,
        ink: Color::from_rgb8(28, 28, 32),
        muted: Color::from_rgb8(120, 120, 130),
        rule: Color::from_rgb8(228, 228, 234),
    };
    let dark = Palette {
        page: Color::from_rgb8(24, 25, 30),
        card: Color::from_rgb8(38, 40, 47),
        ink: Color::from_rgb8(236, 236, 242),
        muted: Color::from_rgb8(150, 152, 165),
        rule: Color::from_rgb8(56, 58, 68),
    };

    let (width, height) = ((CELL.0 * 2.0 * scale) as u32, (CELL.1 * scale) as u32);
    let mut scene = Scene::new();
    let mut layers = Vec::new();
    for (column, palette) in [light, dark].iter().enumerate() {
        let origin = Point::new(column as f64 * CELL.0 * scale, 0.0);
        let mut under = Scene::new();
        panel(&mut under, &mut text, palette, origin, scale);
        let lens = GlassLens {
            center: Point::new(origin.x + 282.0 * scale, origin.y + 137.0 * scale),
            radius: 58.0 * scale,
            zoom,
            scale,
        };
        let layer = renderer
            .render_lens(&gpu, None, &lens, &under)
            .expect("lens");
        scene.append(&under, None);
        lens.draw(&mut scene, Affine::IDENTITY, &layer);
        layers.push(layer);
    }
    let rgba = renderer
        .render_rgba(&gpu, &scene, width, height)
        .expect("render");
    image::RgbaImage::from_raw(width, height, rgba)
        .expect("whole image")
        .save(&output)
        .expect("write preview");
    println!("{output}");
}

fn panel(scene: &mut Scene, text: &mut Typesetter, palette: &Palette, origin: Point, s: f64) {
    let at = |x: f64, y: f64| Point::new(origin.x + x * s, origin.y + y * s);
    let cell = Rect::from_origin_size(origin, (CELL.0 * s, CELL.1 * s));
    scene.fill(Fill::NonZero, Affine::IDENTITY, palette.page, None, &cell);
    let card = Rect::from_points(at(24.0, 24.0), at(CELL.0 - 24.0, CELL.1 - 24.0));
    scene.fill(
        Fill::NonZero,
        Affine::IDENTITY,
        palette.card,
        None,
        &RoundedRect::from_rect(card, 12.0 * s),
    );
    let style = |size: f32, weight| TextStyle {
        size,
        weight,
        tabular: false,
    };
    text.line("Display", style(15.0, FontWeight::SEMI_BOLD), s)
        .draw(scene, at(44.0, 42.0), palette.ink);
    let rows = [
        ("Resolution", "2560 × 1440", 0.0),
        ("Refresh rate", "165 Hz", 145.0),
        ("HDR", "On", 256.0),
        ("Night light", "21:00 – 07:00", 302.0),
    ];
    for (index, (label, value, hue)) in rows.into_iter().enumerate() {
        let y = 82.0 + index as f64 * 46.0;
        let accent = Oklch::new(0.68, 0.17, hue).to_color();
        scene.fill(
            Fill::NonZero,
            Affine::IDENTITY,
            accent,
            None,
            &RoundedRect::from_rect(
                Rect::from_center_size(at(56.0, y + 8.0), (22.0 * s, 22.0 * s)),
                6.0 * s,
            ),
        );
        text.line(label, style(12.5, FontWeight::NORMAL), s)
            .draw(scene, at(78.0, y), palette.ink);
        text.line(value, style(9.5, FontWeight::NORMAL), s).draw(
            scene,
            at(250.0, y + 2.0),
            palette.muted,
        );
        scene.fill(
            Fill::NonZero,
            Affine::IDENTITY,
            accent,
            None,
            &Circle::new(at(350.0, y + 8.0), 4.0 * s),
        );
        if index < 3 {
            scene.fill(
                Fill::NonZero,
                Affine::IDENTITY,
                palette.rule,
                None,
                &Rect::from_points(at(78.0, y + 30.0), at(CELL.0 - 44.0, y + 31.0)),
            );
        }
    }
}
