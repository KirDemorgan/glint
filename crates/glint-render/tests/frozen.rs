mod common;

use common::{composite, composite_with_glass, frame, pixel};
use glint_render::{GlassPane, MAX_GLASS_PANES};

fn checker() -> glint_capture::Frame {
    frame(70, 3, |x, y| [(x * 3) as u8, (y * 80) as u8, 200, 255])
}

#[test]
fn undimmed_frame_is_reproduced_pixel_for_pixel() {
    assert_eq!(composite(&checker(), 0.0, None), checker().pixels);
}

#[test]
fn dim_darkens_color_in_gamma_space_and_keeps_alpha_opaque() {
    let source = checker().pixels;
    let dimmed = composite(&checker(), 0.22, None);
    for (out, original) in dimmed
        .as_chunks::<4>()
        .0
        .iter()
        .zip(source.as_chunks::<4>().0)
    {
        for channel in 0..3 {
            let expected = f32::from(original[channel]) * 0.78;
            assert!(
                (f32::from(out[channel]) - expected).abs() <= 1.0,
                "{out:?} vs {original:?}"
            );
        }
        assert_eq!(out[3], 255);
    }
}

#[test]
fn out_of_range_dim_is_clamped() {
    let black = composite(&checker(), 3.0, None);
    assert!(black.as_chunks::<4>().0.iter().all(|p| p[..3] == [0, 0, 0]));
    assert_eq!(composite(&checker(), -1.0, None), checker().pixels);
}

fn stripes() -> glint_capture::Frame {
    frame(64, 64, |x, _| {
        if x % 2 == 0 {
            [255, 255, 255, 255]
        } else {
            [0, 0, 0, 255]
        }
    })
}

fn pane(opacity: f32) -> GlassPane {
    GlassPane {
        left: 16.0,
        top: 16.0,
        right: 48.0,
        bottom: 48.0,
        radius: 6.0,
        opacity,
    }
}

#[test]
fn glass_frosts_only_the_pane_and_softens_detail_under_it() {
    let source = stripes();
    let image = composite_with_glass(&source, 0.0, None, &[pane(1.0)]);

    let [b, g, r, a] = pixel(&image, 64, 32, 32);
    assert_eq!(a, 255);
    for channel in [b, g, r] {
        assert!(
            (100..=155).contains(&channel),
            "stripes blur to gray, got {channel}"
        );
    }
    assert_eq!(pixel(&image, 64, 4, 32), [255, 255, 255, 255]);
    assert_eq!(pixel(&image, 64, 5, 32), [0, 0, 0, 255]);
    assert_eq!(
        pixel(&image, 64, 16, 16),
        pixel(&source.pixels, 64, 16, 16),
        "the rounded corner stays clear"
    );
}

#[test]
fn invisible_glass_changes_nothing() {
    let source = stripes();
    assert_eq!(
        composite_with_glass(&source, 0.0, None, &[pane(0.0)]),
        source.pixels
    );
}

#[test]
fn panes_past_the_limit_are_ignored() {
    let source = stripes();
    let panes = vec![pane(0.0); MAX_GLASS_PANES];
    let mut with_extra = panes.clone();
    with_extra.push(pane(1.0));
    assert_eq!(
        composite_with_glass(&source, 0.0, None, &with_extra),
        source.pixels
    );
}
