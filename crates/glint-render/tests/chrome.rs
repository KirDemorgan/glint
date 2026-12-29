mod common;

use common::{composite, composite_with_glass, frame, pixel};
use glint_render::{
    CaptureMode, Chrome, ChromeHighlight, ChromeRenderer, Gpu, PanelText, PanelsView,
};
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
        dim: 0.26,
        highlight,
        panels: None,
        loupe: None,
    }
}

fn dimmed_gray() -> u8 {
    (128.0_f32 * 0.74).round() as u8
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
        b > 128 && b > r + 8,
        "inside is tinted towards the accent, got bgr {b},{g},{r}"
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

fn with_panels(opacity: f32) -> (Vec<u8>, glint_render::PanelLayout) {
    const PW: u32 = 640;
    const PH: u32 = 360;
    let gpu = Gpu::new().unwrap();
    let layout = ChromeRenderer::new(&gpu).unwrap().panel_layout(
        Rect::new(0.0, 0.0, f64::from(PW), f64::from(PH)),
        1.0,
        &PanelText::ENGLISH,
    );
    let chrome = Chrome {
        width: PW,
        height: PH,
        scale: 1.0,
        dim: 0.26,
        highlight: ChromeHighlight::None,
        loupe: None,
        panels: Some(PanelsView {
            layout: layout.clone(),
            selected: CaptureMode::Screenshot,
            hovered: None,
            opacity,
        }),
    };
    let source = frame(PW, PH, |_, _| GRAY);
    let glass = layout.glass(opacity, CaptureMode::Screenshot);
    (
        composite_with_glass(&source, 0.0, Some(&chrome), &glass),
        layout,
    )
}

#[test]
fn panels_draw_a_dark_plate_with_an_accent_on_the_selected_mode() {
    let (image, layout) = with_panels(1.0);
    let at = |point: vello::kurbo::Point| pixel(&image, 640, point.x as u32, point.y as u32);

    let gap = at(vello::kurbo::Point::new(
        layout.modes[0].x1 + 1.0,
        layout.modes[0].center().y,
    ));
    assert!(
        gap[..3].iter().all(|&c| c < 60),
        "plate between buttons, got {gap:?}"
    );

    let selected = at(layout.modes[0].center() + vello::kurbo::Vec2::new(-50.0, 0.0));
    let plain = at(layout.modes[1].center() + vello::kurbo::Vec2::new(-50.0, 0.0));
    assert!(
        selected[0] > plain[0] + 10 && selected[0] > selected[2],
        "selected mode is tinted blue: {selected:?} vs {plain:?}"
    );
    let outside = at(vello::kurbo::Point::new(320.0, 100.0));
    assert!(outside[..3].iter().all(|&c| near(c, dimmed_gray())));
}

#[test]
fn faded_out_panels_leave_only_the_dim() {
    let (image, layout) = with_panels(0.0);
    let center = layout.bar.center();
    let p = pixel(&image, 640, center.x as u32, center.y as u32);
    assert!(p[..3].iter().all(|&c| near(c, dimmed_gray())), "{p:?}");
}
