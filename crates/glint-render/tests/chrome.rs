mod common;

use common::{composite, frame, pixel};
use glint_render::{Chrome, ChromeHighlight};
use vello::kurbo::Rect;

const W: u32 = 400;
const H: u32 = 300;
const GRAY: [u8; 4] = [128, 128, 128, 255];

fn gray() -> glint_capture::Frame {
    frame(W, H, |_, _| GRAY)
}

fn chrome(highlight: ChromeHighlight) -> Chrome {
    Chrome {
        width: W,
        height: H,
        scale: 1.0,
        dim: 0.22,
        highlight,
    }
}

fn dimmed_gray() -> u8 {
    (128.0_f32 * 0.78).round() as u8
}

fn near(actual: u8, expected: u8) -> bool {
    actual.abs_diff(expected) <= 2
}

#[test]
fn without_a_highlight_the_whole_monitor_is_dimmed() {
    let image = composite(&gray(), 0.0, Some(&chrome(ChromeHighlight::None)));
    for (x, y) in [(0, 0), (200, 150), (399, 299)] {
        let p = pixel(&image, W, x, y);
        assert!(
            p[..3].iter().all(|&c| near(c, dimmed_gray())),
            "{p:?} at {x},{y}"
        );
    }
}

#[test]
fn a_region_is_clear_inside_ringed_in_blue_and_labelled_above() {
    let image = composite(
        &gray(),
        0.0,
        Some(&chrome(ChromeHighlight::Region {
            rect: Rect::new(100.0, 120.0, 300.0, 250.0),
            label: "200 × 130".into(),
        })),
    );

    assert_eq!(pixel(&image, W, 200, 185), GRAY, "inside stays untouched");
    let outside = pixel(&image, W, 30, 280);
    assert!(
        outside[..3].iter().all(|&c| near(c, dimmed_gray())),
        "{outside:?}"
    );

    let [b, g, r, _] = pixel(&image, W, 98, 185);
    assert!(
        b > 200 && r < 120 && g > r,
        "ring is accent blue, got bgr {b},{g},{r}"
    );

    let badge_area: Vec<[u8; 4]> = (180..220)
        .flat_map(|x| (95..113).map(move |y| (x, y)))
        .map(|(x, y)| pixel(&image, W, x, y))
        .collect();
    assert!(
        badge_area.iter().any(|p| p[0] < 50),
        "badge background is dark"
    );
    assert!(
        badge_area.iter().any(|p| p[0] > 200 && p[2] > 200),
        "badge text is white"
    );
}

#[test]
fn a_window_highlight_tints_the_window_and_leaves_the_rest_dimmed() {
    let image = composite(
        &gray(),
        0.0,
        Some(&chrome(ChromeHighlight::Window {
            frame: Rect::new(50.0, 50.0, 350.0, 250.0),
            opacity: 1.0,
        })),
    );
    let [b, g, r, _] = pixel(&image, W, 200, 150);
    assert!(
        b > 128 && r < 128 && g > r,
        "inside is tinted blue, got bgr {b},{g},{r}"
    );
    let [b, g, r, _] = pixel(&image, W, 51, 150);
    assert!(
        b > 200 && r < 140,
        "edge carries the ring, got bgr {b},{g},{r}"
    );
    let corner = pixel(&image, W, 10, 10);
    assert!(
        corner[..3].iter().all(|&c| near(c, dimmed_gray())),
        "{corner:?}"
    );
}

#[test]
fn a_fading_window_highlight_is_dimmed_in_proportion() {
    let frame = Rect::new(50.0, 50.0, 350.0, 250.0);
    let hidden = composite(
        &gray(),
        0.0,
        Some(&chrome(ChromeHighlight::Window {
            frame,
            opacity: 0.0,
        })),
    );
    let inside = pixel(&hidden, W, 200, 150);
    assert!(
        inside[..3].iter().all(|&c| near(c, dimmed_gray())),
        "a hidden highlight leaves the window dimmed, got {inside:?}"
    );

    let half = composite(
        &gray(),
        0.0,
        Some(&chrome(ChromeHighlight::Window {
            frame,
            opacity: 0.5,
        })),
    );
    let [b, _, r, _] = pixel(&half, W, 200, 150);
    let full = composite(
        &gray(),
        0.0,
        Some(&chrome(ChromeHighlight::Window {
            frame,
            opacity: 1.0,
        })),
    );
    let [full_b, _, _, _] = pixel(&full, W, 200, 150);
    assert!(
        r < 128 && b > r && b < full_b,
        "half-faded tint, got b {b} r {r}"
    );
}
