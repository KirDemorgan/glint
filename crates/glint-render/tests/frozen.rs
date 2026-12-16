mod common;

use common::{composite, frame};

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
