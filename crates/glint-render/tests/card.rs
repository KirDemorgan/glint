mod common;

use glint_render::{CardLayout, ChromeRenderer, Gpu, Thumbnail};

fn render(hovered: bool) -> (CardLayout, Vec<u8>) {
    let source = common::frame(1600, 900, |x, y| [(x / 7) as u8, (y / 4) as u8, 180, 255]);
    let layout = CardLayout::new(source.width, source.height, 1.5);
    let thumbnail = Thumbnail::of(&source, layout.thumbnail_width, layout.thumbnail_height);
    let gpu = Gpu::new().expect("a DX12 adapter is available");
    let mut renderer = ChromeRenderer::new(&gpu).unwrap();
    let pixels = renderer
        .render_card(&gpu, &layout, &thumbnail, hovered)
        .unwrap();
    assert_eq!(
        pixels.len(),
        (layout.window_width * layout.window_height * 4) as usize
    );
    (layout, pixels)
}

fn at(layout: &CardLayout, pixels: &[u8], x: f64, y: f64) -> [u8; 4] {
    common::pixel(pixels, layout.window_width, x as u32, y as u32)
}

#[test]
fn card_shows_the_thumbnail_inside_a_soft_shadow() {
    let (layout, pixels) = render(false);
    assert_eq!(
        at(&layout, &pixels, 0.0, 0.0),
        [0, 0, 0, 0],
        "window corner is clear"
    );

    let middle = layout.card.center();
    let inside = at(&layout, &pixels, middle.x, middle.y);
    assert_eq!(inside[3], 255);
    assert!(
        (i32::from(inside[2]) - 180).abs() <= 3 && (i32::from(inside[0]) - 114).abs() <= 3,
        "thumbnail colour, got {inside:?}"
    );

    let below = at(&layout, &pixels, middle.x, layout.card.y1 + 12.0);
    assert!(
        below[3] > 20 && below[3] < 160,
        "shadow under the card, got {below:?}"
    );
    assert!(below[..3].iter().all(|&c| c == 0), "shadow is black");

    let corner = at(&layout, &pixels, layout.card.x0 + 1.0, layout.card.y0 + 1.0);
    assert!(
        corner[3] < 200,
        "rounded corner lets the shadow through, got {corner:?}"
    );
}

#[test]
fn hovered_card_darkens_and_shows_a_close_button() {
    let (layout, plain) = render(false);
    let (_, hovered) = render(true);
    let middle = layout.card.center();
    let before = at(&layout, &plain, middle.x, middle.y);
    let after = at(&layout, &hovered, middle.x, middle.y);
    assert!(
        after[0] < before[0] && after[2] < before[2],
        "{before:?} -> {after:?}"
    );

    let close = layout.close.center();
    let cross = at(&layout, &hovered, close.x, close.y);
    assert!(
        cross[..3].iter().all(|&c| c > 200),
        "white cross, got {cross:?}"
    );
    let ring = at(
        &layout,
        &hovered,
        close.x - layout.close.width() * 0.32,
        close.y,
    );
    assert!(
        ring[..3].iter().all(|&c| c < 60),
        "dark button, got {ring:?}"
    );
    let plain_close = at(&layout, &plain, close.x, close.y);
    assert_ne!(plain_close, cross, "no button until hovered");
}
