//! Writes the app icon at common tray and taskbar sizes, side by side, to a PNG.

fn main() {
    let path = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "glint-icon.png".into());
    let sizes = [16u32, 20, 24, 32, 48, 64, 256];
    let gap = 16;
    let width = sizes.iter().sum::<u32>() + gap * (sizes.len() as u32 + 1);
    let height = 256 + gap * 2;
    let mut canvas = image::RgbaImage::from_pixel(width, height, image::Rgba([243, 243, 243, 255]));
    let mut left = gap;
    for size in sizes {
        let pixels = glint_shell::app_icon_pixels(size);
        let top = gap + (256 - size) / 2;
        for (index, bgra) in pixels.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (index as u32 % size, index as u32 / size);
            let alpha = u32::from(bgra[3]);
            let under = canvas.get_pixel(left + x, top + y).0;
            let blend =
                |c: u8, u: u8| ((u32::from(c) * alpha + u32::from(u) * (255 - alpha)) / 255) as u8;
            canvas.put_pixel(
                left + x,
                top + y,
                image::Rgba([
                    blend(bgra[2], under[0]),
                    blend(bgra[1], under[1]),
                    blend(bgra[0], under[2]),
                    255,
                ]),
            );
        }
        left += size + gap;
    }
    canvas.save(&path).expect("write preview");
    println!("{path}");
}
