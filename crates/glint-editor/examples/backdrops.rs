//! Renders every backdrop side by side, for judging them by eye.
//!
//! `cargo run -p glint-editor --example backdrops -- <out.png>`

use glint_editor::BACKDROPS;
use glint_render::{ChromeRenderer, Gpu};
use vello::Scene;
use vello::kurbo::{Affine, Rect, RoundedRect};
use vello::peniko::{Color, Fill};

fn main() {
    let output = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "backdrops.png".into());
    let (tile_width, tile_height, gap) = (360.0, 240.0, 16.0);
    let columns = 3.0;
    let rows = (BACKDROPS.len() as f64 / columns).ceil();
    let width = columns * tile_width + (columns + 1.0) * gap;
    let height = rows * tile_height + (rows + 1.0) * gap;
    let mut scene = Scene::new();
    scene.fill(
        Fill::NonZero,
        Affine::IDENTITY,
        Color::from_rgb8(28, 28, 30),
        None,
        &Rect::new(0.0, 0.0, width, height),
    );
    for (index, backdrop) in BACKDROPS.iter().enumerate() {
        let column = (index % 3) as f64;
        let row = (index / 3) as f64;
        let x = gap + column * (tile_width + gap);
        let y = gap + row * (tile_height + gap);
        let tile = Rect::new(x, y, x + tile_width, y + tile_height);
        backdrop.paint(&mut scene, Affine::IDENTITY, &tile);
        let card = tile.inset(-36.0);
        scene.draw_blurred_rounded_rect(
            Affine::translate((0.0, 6.0)),
            card,
            Color::from_rgba8(0, 0, 0, 100),
            8.0,
            14.0,
        );
        scene.fill(
            Fill::NonZero,
            Affine::IDENTITY,
            Color::from_rgb8(245, 245, 247),
            None,
            &RoundedRect::from_rect(card, 8.0),
        );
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
    println!("{output}");
}
