//! Prints the text in a picture: `cargo run -p glint-ocr --example read -- <picture.png>`.

use glint_capture::Frame;
use glint_platform::{MonitorId, Rect};

fn main() {
    let path = std::env::args().nth(1).expect("a picture to read");
    let mut picture = image::open(path).expect("readable picture").to_rgba8();
    for pixel in picture.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    let (width, height) = picture.dimensions();
    let frame = Frame {
        monitor: MonitorId(0),
        bounds: Rect::new(0, 0, width.cast_signed(), height.cast_signed()),
        width,
        height,
        pixels: picture.into_raw(),
    };
    let started = std::time::Instant::now();
    let text = glint_ocr::recognize(&frame).expect("recognition");
    println!("{text}");
    eprintln!("{width}×{height} in {:?}", started.elapsed());
}
