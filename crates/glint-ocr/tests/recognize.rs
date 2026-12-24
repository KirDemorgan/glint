use glint_capture::Frame;
use glint_ocr::{OcrError, recognize};
use glint_platform::{MonitorId, Rect};
use glint_render::{ChromeRenderer, Gpu, TextStyle, Typesetter};
use vello::kurbo::{Affine, Point};
use vello::peniko::{Color, Fill};
use windows::Media::Ocr::OcrEngine;

fn picture(rows: &[&str], size: f32) -> Frame {
    let (width, height) = (720, 40 * u32::try_from(rows.len()).unwrap() + 20);
    let mut scene = vello::Scene::new();
    let page = vello::kurbo::Rect::new(0.0, 0.0, f64::from(width), f64::from(height));
    scene.fill(
        Fill::NonZero,
        Affine::IDENTITY,
        Color::from_rgb8(30, 30, 34),
        None,
        &page,
    );
    let mut typesetter = Typesetter::new();
    let style = TextStyle {
        size,
        weight: parley::FontWeight::NORMAL,
        tabular: false,
    };
    let mut y = 10.0;
    for row in rows {
        typesetter
            .line(row, style, 1.0)
            .draw(&mut scene, Point::new(8.0, y), Color::WHITE);
        y += 40.0;
    }
    let gpu = Gpu::new().unwrap();
    let mut pixels = ChromeRenderer::new(&gpu)
        .unwrap()
        .render_rgba(&gpu, &scene, width, height)
        .unwrap();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Frame {
        monitor: MonitorId(0),
        bounds: Rect::new(0, 0, width.cast_signed(), height.cast_signed()),
        width,
        height,
        pixels,
    }
}

fn reads(language: &str) -> bool {
    OcrEngine::AvailableRecognizerLanguages()
        .unwrap()
        .into_iter()
        .any(|found| {
            found
                .LanguageTag()
                .unwrap()
                .to_string_lossy()
                .starts_with(language)
        })
}

#[test]
fn interface_text_is_read_line_by_line() {
    let image = picture(&["Save to the Screenshots folder", "Open settings"], 14.0);
    match recognize(&image) {
        Ok(text) if reads("en") => {
            assert_eq!(text, "Save to the Screenshots folder\r\nOpen settings");
        }
        Err(OcrError::NoLanguage) => assert!(!reads("en")),
        other => assert!(!reads("en"), "{other:?}"),
    }
}

#[test]
fn russian_and_latin_words_mix_in_one_line() {
    if !(reads("en") && reads("ru")) {
        return;
    }
    let image = picture(&["Скачай GlintSetup.exe и запусти cargo build"], 15.0);
    assert_eq!(
        recognize(&image).unwrap(),
        "Скачай GlintSetup.exe и запусти cargo build"
    );
}

#[test]
fn a_blank_picture_has_no_text() {
    let image = picture(&[""], 14.0);
    match recognize(&image) {
        Ok(text) => assert_eq!(text, ""),
        Err(error) => assert!(matches!(error, OcrError::NoLanguage), "{error}"),
    }
}
