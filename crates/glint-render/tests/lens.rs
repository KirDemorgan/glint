use glint_render::{ChromeRenderer, GlassLens, Gpu};
use vello::Scene;
use vello::kurbo::{Affine, Point, Rect};
use vello::peniko::{Color, Fill};

const SIZE: u32 = 240;
const LEFT: Color = Color::from_rgb8(220, 40, 40);
const RIGHT: Color = Color::from_rgb8(30, 60, 210);

/// Red on the left, blue from `split` on, which shows where the glass gathers light from.
fn halves(split: f64) -> Scene {
    let mut scene = Scene::new();
    let size = f64::from(SIZE);
    scene.fill(
        Fill::NonZero,
        Affine::IDENTITY,
        LEFT,
        None,
        &Rect::new(0.0, 0.0, split, size),
    );
    scene.fill(
        Fill::NonZero,
        Affine::IDENTITY,
        RIGHT,
        None,
        &Rect::new(split, 0.0, size, size),
    );
    scene
}

fn pixel(rgba: &[u8], x: u32, y: u32) -> [u8; 4] {
    let offset = ((y * SIZE + x) * 4) as usize;
    rgba[offset..offset + 4].try_into().unwrap()
}

fn close(a: [u8; 4], b: Color, slack: u8) -> bool {
    let b = b.to_rgba8().to_u8_array();
    a.iter().zip(b).all(|(x, y)| x.abs_diff(y) <= slack)
}

fn render(gpu: &Gpu, renderer: &mut ChromeRenderer, under: &Scene, lens: &GlassLens) -> Vec<u8> {
    let layer = renderer.render_lens(gpu, None, lens, under).unwrap();
    let mut scene = Scene::new();
    scene.append(under, None);
    lens.draw(&mut scene, Affine::IDENTITY, &layer);
    let rgba = renderer.render_rgba(gpu, &scene, SIZE, SIZE).unwrap();
    renderer.release_lens(layer);
    rgba
}

#[test]
fn the_drop_magnifies_what_is_under_it_and_leaves_the_rest_alone() {
    let gpu = Gpu::new().expect("a DX12 adapter is available");
    let mut renderer = ChromeRenderer::new(&gpu).unwrap();
    let under = halves(130.0);
    let lens = GlassLens {
        center: Point::new(120.0, 120.0),
        radius: 60.0,
        zoom: 2.0,
        scale: 1.0,
    };
    let image = render(&gpu, &mut renderer, &under, &lens);

    assert!(
        close(pixel(&image, 120, 120), LEFT, 6),
        "the middle shows what is under it"
    );
    assert!(
        close(pixel(&image, 135, 120), LEFT, 6),
        "bare, this pixel would be blue: the glass doubles the distance to the split"
    );
    assert!(close(pixel(&image, 145, 120), RIGHT, 6));
    assert!(close(pixel(&image, 10, 10), LEFT, 0), "far away");
    assert!(close(pixel(&image, 230, 230), RIGHT, 0));

    let rim = pixel(&image, 97, 69);
    let inside = pixel(&image, 100, 120);
    assert!(
        rim[1] > inside[1] + 40,
        "the lit rim catches light: {rim:?} vs {inside:?}"
    );
}

#[test]
fn a_reused_layer_follows_the_drop_and_resizing_makes_a_new_one() {
    let gpu = Gpu::new().expect("a DX12 adapter is available");
    let mut renderer = ChromeRenderer::new(&gpu).unwrap();
    let under = halves(120.0);
    let mut lens = GlassLens {
        center: Point::new(60.0, 120.0),
        radius: 40.0,
        zoom: 2.0,
        scale: 1.0,
    };
    let first = renderer.render_lens(&gpu, None, &lens, &under).unwrap();
    let id = first.image().data.id();
    lens.center = Point::new(170.0, 120.0);
    let moved = renderer
        .render_lens(&gpu, Some(first), &lens, &under)
        .unwrap();
    assert_eq!(moved.image().data.id(), id, "same textures");

    let mut scene = Scene::new();
    scene.append(&under, None);
    lens.draw(&mut scene, Affine::IDENTITY, &moved);
    let image = renderer.render_rgba(&gpu, &scene, SIZE, SIZE).unwrap();
    assert!(
        close(pixel(&image, 170, 120), RIGHT, 6),
        "redrawn where it went"
    );
    assert!(
        close(pixel(&image, 60, 120), LEFT, 0),
        "nothing left behind"
    );

    lens.radius = 50.0;
    let bigger = renderer
        .render_lens(&gpu, Some(moved), &lens, &under)
        .unwrap();
    assert_ne!(bigger.image().data.id(), id);
    assert_eq!(bigger.image().width, lens.frame().width() as u32);
}
