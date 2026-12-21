//! Renders the preview card for a PNG, plain and hovered, over a light and a dark backdrop, or
//! resting in the corner of a given picture of a desktop, cropped to that corner's quarter.
//!
//! `cargo run -p glint-render --example card_preview -- <screenshot.png> <out.png> [scale [desktop.png]]`

use glint_capture::Frame;
use glint_platform::{MonitorId, Rect};
use glint_render::{CardLayout, ChromeRenderer, Gpu, Thumbnail};

const TASKBAR_HEIGHT: f64 = 48.0;

fn main() {
    let mut args = std::env::args().skip(1);
    let input = args.next().expect("screenshot path");
    let output = args.next().unwrap_or_else(|| "card.png".into());
    let scale: f64 = args.next().map_or(1.5, |s| s.parse().expect("scale"));
    let desktop = args.next();

    let rgba = image::open(&input).expect("readable image").to_rgba8();
    let (width, height) = rgba.dimensions();
    let pixels = rgba
        .pixels()
        .flat_map(|p| [p[2], p[1], p[0], p[3]])
        .collect();
    let frame = Frame {
        monitor: MonitorId(0),
        bounds: Rect::new(0, 0, width as i32, height as i32),
        width,
        height,
        pixels,
    };

    let gpu = Gpu::new().expect("GPU");
    let mut renderer = ChromeRenderer::new(&gpu).expect("renderer");
    let layout = CardLayout::new(width, height, scale);
    let thumbnail = Thumbnail::of(&frame, layout.thumbnail_width, layout.thumbnail_height);
    let mut card = |hovered| {
        renderer
            .render_card(&gpu, &layout, &thumbnail, hovered)
            .expect("card")
    };

    let canvas = if let Some(desktop) = desktop {
        let mut canvas = image::open(&desktop).expect("readable desktop").to_rgba8();
        let (w, h) = canvas.dimensions();
        let taskbar = (TASKBAR_HEIGHT * scale).round() as i32;
        let work_area = Rect::new(0, 0, w as i32, h as i32 - taskbar);
        let (x, y) = layout.resting_origin(work_area);
        blend(&mut canvas, &card(false), layout.window_width, (x, y));
        image::imageops::crop_imm(&canvas, w / 2, h / 2, w / 2, h / 2).to_image()
    } else {
        let (cell_width, cell_height) = (layout.window_width, layout.window_height);
        let mut canvas = image::RgbaImage::new(cell_width * 2, cell_height * 2);
        for (row, backdrop) in [[236u8, 236, 240], [40, 44, 52]].into_iter().enumerate() {
            for (column, hovered) in [false, true].into_iter().enumerate() {
                let origin = (
                    (column as u32 * cell_width) as i32,
                    (row as u32 * cell_height) as i32,
                );
                fill(&mut canvas, origin, (cell_width, cell_height), backdrop);
                blend(&mut canvas, &card(hovered), cell_width, origin);
            }
        }
        canvas
    };
    canvas.save(&output).expect("write preview");
    println!("{output}");
}

fn fill(canvas: &mut image::RgbaImage, origin: (i32, i32), size: (u32, u32), color: [u8; 3]) {
    for y in 0..size.1 {
        for x in 0..size.0 {
            let [r, g, b] = color;
            canvas.put_pixel(
                origin.0 as u32 + x,
                origin.1 as u32 + y,
                image::Rgba([r, g, b, 255]),
            );
        }
    }
}

/// Draws a premultiplied BGRA `card` over `canvas` with its top-left corner at `origin`.
fn blend(canvas: &mut image::RgbaImage, card: &[u8], card_width: u32, origin: (i32, i32)) {
    for (index, px) in card.as_chunks::<4>().0.iter().enumerate() {
        let x = origin.0 + (index as u32 % card_width) as i32;
        let y = origin.1 + (index as u32 / card_width) as i32;
        if x < 0 || y < 0 || x as u32 >= canvas.width() || y as u32 >= canvas.height() {
            continue;
        }
        let under = canvas.get_pixel(x as u32, y as u32).0;
        let a = u32::from(px[3]);
        let over = |c: u8, b: u8| (u32::from(c) + u32::from(b) * (255 - a) / 255) as u8;
        canvas.put_pixel(
            x as u32,
            y as u32,
            image::Rgba([
                over(px[2], under[0]),
                over(px[1], under[1]),
                over(px[0], under[2]),
                255,
            ]),
        );
    }
}
