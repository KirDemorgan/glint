use glint_capture::Frame;
use image::ImageEncoder;
use image::codecs::png::{CompressionType, FilterType, PngEncoder};

use crate::Result;

const BI_BITFIELDS: u32 = 3;
const LCS_SRGB: u32 = u32::from_be_bytes(*b"sRGB");
const LCS_GM_IMAGES: u32 = 4;
const DIB_V5_HEADER_SIZE: u32 = 124;

/// Encodes the image as an RGBA PNG. Fast compression keeps saving well under a frame's
/// worth of time per megapixel; screenshots compress well regardless.
pub fn encode_png(image: &Frame) -> Result<Vec<u8>> {
    let rgba: Vec<u8> = image
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[b, g, r, a]| [r, g, b, a])
        .collect();
    let mut png = Vec::new();
    PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::Adaptive)
        .write_image(
            &rgba,
            image.width,
            image.height,
            image::ExtendedColorType::Rgba8,
        )?;
    Ok(png)
}

/// The image as a packed `CF_DIBV5`: a `BITMAPV5HEADER` with explicit BGRA masks, tagged
/// sRGB, followed by bottom-up rows, the layout clipboard readers handle most reliably.
#[must_use]
pub fn dib_v5(image: &Frame) -> Vec<u8> {
    let stride = image.stride();
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a monitor image is far below 4 GiB"
    )]
    let size_image = image.pixels.len() as u32;
    #[expect(
        clippy::cast_possible_wrap,
        reason = "image sides are far below i32::MAX"
    )]
    let (width, height) = (image.width as i32, image.height as i32);

    let mut dib = Vec::with_capacity(DIB_V5_HEADER_SIZE as usize + image.pixels.len());
    let mut put = |bytes: &[u8]| dib.extend_from_slice(bytes);
    put(&DIB_V5_HEADER_SIZE.to_le_bytes());
    put(&width.to_le_bytes());
    put(&height.to_le_bytes());
    put(&1u16.to_le_bytes());
    put(&32u16.to_le_bytes());
    put(&BI_BITFIELDS.to_le_bytes());
    put(&size_image.to_le_bytes());
    put(&[0; 16]);
    for mask in [0x00FF_0000u32, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000] {
        put(&mask.to_le_bytes());
    }
    put(&LCS_SRGB.to_le_bytes());
    put(&[0; 36 + 12]);
    put(&LCS_GM_IMAGES.to_le_bytes());
    put(&[0; 12]);
    for row in image.pixels.chunks_exact(stride).rev() {
        dib.extend_from_slice(row);
    }
    dib
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_platform::{MonitorId, Rect};

    fn image() -> Frame {
        Frame {
            monitor: MonitorId(1),
            bounds: Rect::new(0, 0, 2, 2),
            width: 2,
            height: 2,
            pixels: vec![
                1, 2, 3, 255, 4, 5, 6, 255, //
                7, 8, 9, 255, 10, 11, 12, 0,
            ],
        }
    }

    fn u32_at(bytes: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
    }

    #[test]
    fn dib_v5_header_describes_bgra_with_alpha_in_srgb() {
        let dib = dib_v5(&image());
        assert_eq!(u32_at(&dib, 0), 124);
        assert_eq!(u32_at(&dib, 4), 2);
        assert_eq!(u32_at(&dib, 8), 2, "positive height: rows run bottom-up");
        assert_eq!(&dib[12..16], &[1, 0, 32, 0]);
        assert_eq!(u32_at(&dib, 16), BI_BITFIELDS);
        assert_eq!(u32_at(&dib, 20), 16);
        assert_eq!(
            [40, 44, 48, 52].map(|offset| u32_at(&dib, offset)),
            [0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000]
        );
        assert_eq!(u32_at(&dib, 56), LCS_SRGB);
        assert_eq!(u32_at(&dib, 108), LCS_GM_IMAGES);
        assert_eq!(dib.len(), 124 + 16);
    }

    #[test]
    fn dib_v5_stores_the_bottom_row_first() {
        let dib = dib_v5(&image());
        assert_eq!(&dib[124..132], &[7, 8, 9, 255, 10, 11, 12, 0]);
        assert_eq!(&dib[132..140], &[1, 2, 3, 255, 4, 5, 6, 255]);
    }

    #[test]
    fn png_round_trips_colour_and_alpha() {
        let png = encode_png(&image()).unwrap();
        let decoded = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(decoded.dimensions(), (2, 2));
        assert_eq!(decoded.get_pixel(0, 0).0, [3, 2, 1, 255]);
        assert_eq!(decoded.get_pixel(1, 1).0, [12, 11, 10, 0]);
    }
}
