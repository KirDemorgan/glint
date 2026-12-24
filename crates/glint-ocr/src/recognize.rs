use glint_capture::Frame;
use image::RgbaImage;
use image::imageops::FilterType;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};

use crate::merge::{Line, Word, merge, plain};
use crate::{OcrError, Result, WinRtContext};

/// Interface text is small for the recognizer, which reads it far better at twice the size.
const ENLARGE: u32 = 2;
/// Captures that would grow past this many pixels are read as they are.
const ENLARGED_PIXELS: u64 = 16_000_000;
/// Blank space around the text, which the recognizer needs to see letters at the very edge.
const MARGIN: u32 = 24;

/// Reads the text in `image`, line by line. Empty when there is none.
pub fn recognize(image: &Frame) -> Result<String> {
    // The recognizer blocks, which the message loop's single-threaded apartment must not do.
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                // SAFETY: a fresh thread enters an apartment and leaves it once done.
                unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.context("RoInitialize")?;
                let text = read(image);
                // SAFETY: matches the successful call above.
                unsafe { RoUninitialize() };
                text
            })
            .join()
            .unwrap_or(Err(OcrError::Stopped))
    })
}

fn read(image: &Frame) -> Result<String> {
    let engines = Engines::installed()?;
    let limit = OcrEngine::MaxImageDimension().context("MaxImageDimension")?;
    let bitmap = bitmap(&prepared(image, limit))?;
    match (&engines.native, &engines.latin) {
        (Some(native), Some(latin)) => Ok(merge(&lines(native, &bitmap)?, &lines(latin, &bitmap)?)),
        (Some(only), None) | (None, Some(only)) => Ok(plain(&lines(only, &bitmap)?)),
        (None, None) => Err(OcrError::NoLanguage),
    }
}

/// Windows reads one language at a time, and each recognizer garbles the other's alphabet.
struct Engines {
    /// For a language with its own script, such as Russian.
    native: Option<OcrEngine>,
    latin: Option<OcrEngine>,
}

impl Engines {
    fn installed() -> Result<Self> {
        let preferred = OcrEngine::TryCreateFromUserProfileLanguages()
            .and_then(|engine| engine.RecognizerLanguage())
            .ok();
        let available = OcrEngine::AvailableRecognizerLanguages()
            .context("AvailableRecognizerLanguages")?
            .into_iter();
        let languages: Vec<Language> = preferred.into_iter().chain(available).collect();
        let engine = |latin: bool| {
            languages
                .iter()
                .find(|language| is_latin(language) == latin)
                .and_then(|language| OcrEngine::TryCreateFromLanguage(language).ok())
        };
        Ok(Self {
            native: engine(false),
            latin: engine(true),
        })
    }
}

fn is_latin(language: &Language) -> bool {
    language.Script().is_ok_and(|script| script == "Latn")
}

fn lines(engine: &OcrEngine, bitmap: &SoftwareBitmap) -> Result<Vec<Line>> {
    let result = engine
        .RecognizeAsync(bitmap)
        .context("RecognizeAsync")?
        .join()
        .context("OcrResult")?;
    result
        .Lines()
        .context("OcrResult::Lines")?
        .into_iter()
        .map(|line| {
            line.Words()
                .context("OcrLine::Words")?
                .into_iter()
                .map(|word| {
                    let rect = word.BoundingRect().context("OcrWord::BoundingRect")?;
                    Ok(Word {
                        text: word.Text().context("OcrWord::Text")?.to_string_lossy(),
                        left: rect.X,
                        top: rect.Y,
                        right: rect.X + rect.Width,
                        bottom: rect.Y + rect.Height,
                    })
                })
                .collect()
        })
        .collect()
}

/// The capture sized for reading, on an opaque margin that continues its background.
fn prepared(image: &Frame, limit: u32) -> RgbaImage {
    let mut pixels = image.pixels.clone();
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    let source = RgbaImage::from_raw(image.width, image.height, pixels)
        .expect("a frame has four bytes per pixel");
    let (width, height) = reading_size(image.width, image.height, limit - 2 * MARGIN);
    let sized = if (width, height) == source.dimensions() {
        source
    } else {
        image::imageops::resize(&source, width, height, FilterType::Triangle)
    };
    let background = *sized.get_pixel(0, 0);
    let mut framed = RgbaImage::from_pixel(width + 2 * MARGIN, height + 2 * MARGIN, background);
    image::imageops::replace(&mut framed, &sized, i64::from(MARGIN), i64::from(MARGIN));
    framed
}

fn reading_size(width: u32, height: u32, limit: u32) -> (u32, u32) {
    let longest = width.max(height);
    let enlarged = u64::from(width) * u64::from(height) * u64::from(ENLARGE * ENLARGE);
    if longest * ENLARGE <= limit && enlarged <= ENLARGED_PIXELS {
        return (width * ENLARGE, height * ENLARGE);
    }
    if longest <= limit {
        return (width, height);
    }
    let fit = |side: u32| {
        u32::try_from(u64::from(side) * u64::from(limit) / u64::from(longest))
            .unwrap_or(limit)
            .max(1)
    };
    (fit(width), fit(height))
}

fn bitmap(image: &RgbaImage) -> Result<SoftwareBitmap> {
    let writer = DataWriter::new().context("DataWriter")?;
    writer
        .WriteBytes(image.as_raw())
        .context("DataWriter::WriteBytes")?;
    let buffer = writer.DetachBuffer().context("DataWriter::DetachBuffer")?;
    SoftwareBitmap::CreateCopyFromBuffer(
        &buffer,
        BitmapPixelFormat::Bgra8,
        image.width().cast_signed(),
        image.height().cast_signed(),
    )
    .context("SoftwareBitmap::CreateCopyFromBuffer")
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_platform::{MonitorId, Rect};

    #[test]
    fn small_captures_are_enlarged_and_huge_ones_shrunk_to_the_limit() {
        assert_eq!(reading_size(400, 100, 9952), (800, 200));
        assert_eq!(reading_size(2560, 1440, 9952), (5120, 2880));
        assert_eq!(reading_size(3840, 2160, 9952), (3840, 2160));
        assert_eq!(reading_size(6000, 40, 9952), (6000, 40));
        assert_eq!(reading_size(19904, 200, 9952), (9952, 100));
        assert_eq!(reading_size(30000, 1, 9952), (9952, 1));
    }

    #[test]
    fn the_capture_gets_an_opaque_margin_in_its_own_background() {
        let frame = Frame {
            monitor: MonitorId(0),
            bounds: Rect::new(0, 0, 2, 1),
            width: 2,
            height: 1,
            pixels: vec![10, 20, 30, 0, 10, 20, 30, 128],
        };
        let image = prepared(&frame, 10_000);
        assert_eq!(image.dimensions(), (4 + 48, 2 + 48));
        assert!(image.pixels().all(|pixel| pixel.0 == [10, 20, 30, 255]));
    }
}
