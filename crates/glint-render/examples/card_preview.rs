//! Renders the preview card for a PNG, plain and hovered, over a light and a dark backdrop.
//!
//! `cargo run -p glint-render --example card_preview -- <screenshot.png> <out.png> [scale]`

use glint_capture::Frame;
use glint_platform::{MonitorId, Rect};
use glint_render::{CardLayout, ChromeRenderer, Gpu, Thumbnail};

fn main() {
    let mut args = std::env::args().skip(1);
    let input = args.next().expect("screenshot path");
    let output = args.next().unwrap_or_else(|| "card.png".into());
    let scale: f64 = args.next().map_or(1.5, |s| s.parse().expect("scale"));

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
    let (cell_width, cell_height) = (layout.window_width, layout.window_height);
    let mut canvas = image::RgbaImage::new(cell_width * 2, cell_height * 2);
    for (row, backdrop) in [[236u8, 236, 240], [40, 44, 52]].into_iter().enumerate() {
        for (column, hovered) in [false, true].into_iter().enumerate() {
            let card = renderer
                .render_card(&gpu, &layout, &thumbnail, hovered)
                .expect("card");
            for (index, px) in card.as_chunks::<4>().0.iter().enumerate() {
                let (x, y) = (index as u32 % cell_width, index as u32 / cell_width);
                let a = u32::from(px[3]);
                let over = |c: u8, b: u8| (u32::from(c) + u32::from(b) * (255 - a) / 255) as u8;
                canvas.put_pixel(
                    column as u32 * cell_width + x,
                    row as u32 * cell_height + y,
                    image::Rgba([
                        over(px[2], backdrop[0]),
                        over(px[1], backdrop[1]),
                        over(px[0], backdrop[2]),
                        255,
                    ]),
                );
            }
        }
    }
    canvas.save(&output).expect("write preview");
    println!("{output}");
}
