//! QR codes in a capture.

use glint_capture::Frame;
use rqrr::PreparedImage;

/// Blank pixels added around the capture, as a tight selection leaves a code no margin.
const MARGIN: usize = 16;
/// Captures up to this many pixels are also searched enlarged, for codes with tiny squares.
const SMALL: usize = 1_000_000;
const ENLARGED: usize = 3;
/// Codes taking up this share of a capture are what the user pointed at.
const MAIN_SHARE: f64 = 0.1;

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Codes {
    /// What the codes say, each once.
    pub(crate) contents: Vec<String>,
    /// Share of the capture they take up.
    share: f64,
}

impl Codes {
    pub(crate) fn find(image: &Frame) -> Self {
        let small = image.pixels.len() / Frame::BYTES_PER_PIXEL <= SMALL;
        [(1, false), (1, true), (ENLARGED, false), (ENLARGED, true)]
            .into_iter()
            .filter(|&(scale, _)| scale == 1 || small)
            .map(|(scale, inverted)| Self::find_at(image, scale, inverted))
            .find(|codes| !codes.contents.is_empty())
            .unwrap_or_default()
    }

    pub(crate) fn are_the_main_thing(&self) -> bool {
        self.share >= MAIN_SHARE
    }

    fn find_at(image: &Frame, scale: usize, inverted: bool) -> Self {
        let (width, height) = (image.width as usize, image.height as usize);
        let padded = |length: usize| length * scale + 2 * MARGIN;
        let luminance = |x: usize, y: usize| {
            let inside = |at: usize, length: usize| {
                at.checked_sub(MARGIN)
                    .map(|at| at / scale)
                    .filter(|&at| at < length)
            };
            let (Some(x), Some(y)) = (inside(x, width), inside(y, height)) else {
                return u8::MAX;
            };
            let at = y * image.stride() + x * Frame::BYTES_PER_PIXEL;
            let [blue, green, red] = [0, 1, 2].map(|channel| u32::from(image.pixels[at + channel]));
            let light = ((red * 77 + green * 150 + blue * 29) >> 8) as u8;
            if inverted { u8::MAX - light } else { light }
        };
        let mut prepared =
            PreparedImage::prepare_from_greyscale(padded(width), padded(height), luminance);
        let mut codes = Self::default();
        for grid in prepared.detect_grids() {
            let mut content = Vec::new();
            if grid.decode_to(&mut content).is_err() || content.is_empty() {
                continue;
            }
            let content = String::from_utf8_lossy(&content).into_owned();
            if codes.contents.contains(&content) {
                continue;
            }
            codes.contents.push(content);
            codes.share += area(&grid.bounds.map(|corner| (corner.x, corner.y)))
                / (padded(width) * padded(height)) as f64;
        }
        codes
    }
}

fn area(corners: &[(i32, i32); 4]) -> f64 {
    let twice: i64 = (0..4)
        .map(|at| {
            let ((ax, ay), (bx, by)) = (corners[at], corners[(at + 1) % 4]);
            i64::from(ax) * i64::from(by) - i64::from(bx) * i64::from(ay)
        })
        .sum();
    twice.unsigned_abs() as f64 / 2.0
}

/// The address in `content` when it is nothing but a web link.
pub(crate) fn web_link(content: &str) -> Option<&str> {
    let content = content.trim();
    let scheme = content.split_once("://")?.0;
    let is_web = scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http");
    let is_whole = !content.contains(|c: char| c.is_whitespace() || c.is_control());
    (is_web && is_whole).then_some(content)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_platform::{MonitorId, Rect};

    type Color = [u8; 4];
    const BLACK: Color = [20, 20, 20, 255];
    const WHITE: Color = [250, 250, 250, 255];

    struct Canvas(Frame);

    impl Canvas {
        fn new(width: u32, height: u32, background: Color) -> Self {
            Self(Frame {
                monitor: MonitorId(1),
                bounds: Rect::new(0, 0, width as i32, height as i32),
                width,
                height,
                pixels: background.repeat((width * height) as usize),
            })
        }

        fn draw(&mut self, content: &str, left: usize, top: usize, square: usize, ink: Color) {
            let code = qrcode::QrCode::new(content).unwrap();
            let count = code.width();
            for (at, color) in code.to_colors().into_iter().enumerate() {
                if color == qrcode::Color::Light {
                    continue;
                }
                let (x, y) = (left + at % count * square, top + at / count * square);
                for row in y..y + square {
                    for column in x..x + square {
                        let at = row * self.0.stride() + column * 4;
                        self.0.pixels[at..at + 4].copy_from_slice(&ink);
                    }
                }
            }
        }
    }

    #[test]
    fn a_tight_selection_around_a_code_is_enough() {
        let mut canvas = Canvas::new(25 * 6, 25 * 6, WHITE);
        canvas.draw("https://example.com/a", 0, 0, 6, BLACK);
        let codes = Codes::find(&canvas.0);
        assert_eq!(codes.contents, ["https://example.com/a"]);
        assert!(codes.are_the_main_thing());
    }

    #[test]
    fn light_on_dark_tiny_and_russian_codes_are_read() {
        let mut dark = Canvas::new(260, 260, BLACK);
        dark.draw("dark theme", 30, 30, 5, WHITE);
        assert_eq!(Codes::find(&dark.0).contents, ["dark theme"]);
        let mut tiny = Canvas::new(120, 120, WHITE);
        tiny.draw("tiny squares", 20, 20, 2, BLACK);
        assert_eq!(Codes::find(&tiny.0).contents, ["tiny squares"]);
        let mut russian = Canvas::new(300, 300, WHITE);
        russian.draw("Привет, мир", 30, 30, 5, BLACK);
        assert_eq!(Codes::find(&russian.0).contents, ["Привет, мир"]);
    }

    #[test]
    fn small_codes_on_a_large_capture_are_found_but_are_not_the_main_thing() {
        let mut canvas = Canvas::new(1600, 900, WHITE);
        canvas.draw("first", 100, 100, 4, BLACK);
        canvas.draw("second", 1300, 600, 4, BLACK);
        let mut codes = Codes::find(&canvas.0);
        codes.contents.sort();
        assert_eq!(codes.contents, ["first", "second"]);
        assert!(!codes.are_the_main_thing());
    }

    #[test]
    fn a_capture_without_codes_has_none() {
        assert_eq!(
            Codes::find(&Canvas::new(300, 200, WHITE).0),
            Codes::default()
        );
        assert_eq!(Codes::find(&Canvas::new(1, 1, BLACK).0), Codes::default());
    }

    #[test]
    fn only_a_whole_web_address_is_a_link() {
        assert_eq!(
            web_link("https://example.com/?q=1\n"),
            Some("https://example.com/?q=1")
        );
        assert_eq!(web_link("HTTP://EXAMPLE.COM"), Some("HTTP://EXAMPLE.COM"));
        for other in [
            "file:///C:/Windows/notepad.exe",
            "ms-settings://display",
            "WIFI:S:home;T:WPA;P:secret;;",
            "see https://example.com",
            "https://example.com and more",
            "example.com",
        ] {
            assert_eq!(web_link(other), None, "{other}");
        }
    }
}
