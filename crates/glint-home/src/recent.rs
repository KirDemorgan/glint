use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use glint_capture::Frame;
use glint_platform::{MonitorId, Rect};
use glint_render::Thumbnail;

/// A picture this many times higher than wide is a page and is shown from its beginning.
const PAGE_ASPECT: u32 = 3;

/// Attributes of a file whose contents Windows would first have to fetch: `OFFLINE`,
/// `RECALL_ON_OPEN` and `RECALL_ON_DATA_ACCESS`.
const NOT_ON_THIS_PC: u32 = 0x1000 | 0x4_0000 | 0x40_0000;

/// A screenshot as its folder lists it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Shot {
    pub(crate) path: PathBuf,
    pub(crate) modified: SystemTime,
    pub(crate) size: u64,
    /// The file is kept online only, and reading it would download it.
    pub(crate) in_cloud: bool,
}

/// The PNG files in `folder`, newest first.
pub(crate) fn all(folder: &Path) -> Vec<Shot> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut shots: Vec<Shot> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let is_png = path.extension()?.eq_ignore_ascii_case("png");
            // The listing already carries this; asking for each file by path is 50 times slower.
            let listed = is_png.then(|| entry.metadata())?.ok()?;
            Some(Shot {
                path,
                modified: listed.modified().ok()?,
                size: listed.len(),
                in_cloud: listed.file_attributes() & NOT_ON_THIS_PC != 0,
            })
        })
        .collect();
    shots.sort_by_key(|shot| std::cmp::Reverse(shot.modified));
    shots
}

/// Loads `path` and shrinks it to fill `width` × `height`, cutting the overflow evenly.
pub(crate) fn thumbnail(path: &Path, width: u32, height: u32) -> Option<Thumbnail> {
    let rgba = image::open(path).ok()?.to_rgba8();
    let frame = Frame {
        monitor: MonitorId(0),
        bounds: Rect::new(
            0,
            0,
            i32::try_from(rgba.width()).ok()?,
            i32::try_from(rgba.height()).ok()?,
        ),
        width: rgba.width(),
        height: rgba.height(),
        pixels: rgba
            .pixels()
            .flat_map(|p| [p[2], p[1], p[0], p[3]])
            .collect(),
    };
    let cropped = cover(&frame, width, height)?;
    Some(Thumbnail::of(&cropped, width, height))
}

/// The middle part of `frame`, or the top of a long page, with the aspect ratio of `width` × `height`.
fn cover(frame: &Frame, width: u32, height: u32) -> Option<Frame> {
    if width == 0 || height == 0 || frame.width == 0 || frame.height == 0 {
        return None;
    }
    let wanted = f64::from(width) / f64::from(height);
    let actual = f64::from(frame.width) / f64::from(frame.height);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "within the frame"
    )]
    let (crop_width, crop_height) = if actual > wanted {
        (
            (f64::from(frame.height) * wanted).round() as u32,
            frame.height,
        )
    } else {
        (
            frame.width,
            (f64::from(frame.width) / wanted).round() as u32,
        )
    };
    let (crop_width, crop_height) = (
        crop_width.clamp(1, frame.width),
        crop_height.clamp(1, frame.height),
    );
    let left = (frame.width - crop_width) / 2;
    let is_page = frame.height > frame.width.saturating_mul(PAGE_ASPECT);
    let top = if is_page {
        0
    } else {
        (frame.height - crop_height) / 2
    };
    let row = frame.width as usize * 4;
    let pixels = frame
        .pixels
        .chunks_exact(row)
        .skip(top as usize)
        .take(crop_height as usize)
        .flat_map(|line| &line[left as usize * 4..(left + crop_width) as usize * 4])
        .copied()
        .collect();
    Some(Frame {
        monitor: frame.monitor,
        bounds: Rect::new(
            0,
            0,
            i32::try_from(crop_width).ok()?,
            i32::try_from(crop_height).ok()?,
        ),
        width: crop_width,
        height: crop_height,
        pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(width: u32, height: u32) -> Frame {
        let pixels = (0..height)
            .flat_map(|y| (0..width).map(move |x| [x as u8, y as u8, 0, 255]))
            .flatten()
            .collect();
        Frame {
            monitor: MonitorId(1),
            bounds: Rect::new(0, 0, width as i32, height as i32),
            width,
            height,
            pixels,
        }
    }

    #[test]
    fn cover_keeps_the_middle_at_the_wanted_aspect() {
        let wide = cover(&frame(200, 100), 100, 100).unwrap();
        assert_eq!((wide.width, wide.height), (100, 100));
        assert_eq!(
            &wide.pixels[..4],
            &[50, 0, 0, 255],
            "50 px cut from each side"
        );
        let tall = cover(&frame(100, 200), 200, 100).unwrap();
        assert_eq!((tall.width, tall.height), (100, 50));
        assert_eq!(&tall.pixels[..4], &[0, 75, 0, 255]);
        let page = cover(&frame(20, 200), 20, 10).unwrap();
        assert_eq!(
            &page.pixels[..4],
            &[0, 0, 0, 255],
            "a page starts at its top"
        );
        assert!(cover(&frame(10, 10), 0, 5).is_none());
    }

    #[test]
    fn lists_newest_pngs_first_and_loads_thumbnails() {
        let folder = std::env::temp_dir().join(format!("glint-recent-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        for (index, name) in ["a.png", "b.txt", "c.png", "d.PNG"].iter().enumerate() {
            let image =
                image::RgbaImage::from_pixel(8, 4, image::Rgba([index as u8 * 60, 0, 0, 255]));
            if name.ends_with("txt") {
                std::fs::write(folder.join(name), b"x").unwrap();
            } else {
                image
                    .save_with_format(folder.join(name), image::ImageFormat::Png)
                    .unwrap();
            }
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        let offline = std::process::Command::new("attrib")
            .arg("+O")
            .arg(folder.join("a.png"))
            .status()
            .unwrap();
        assert!(offline.success());
        let shots: Vec<_> = all(&folder)
            .into_iter()
            .map(|shot| {
                let name = shot
                    .path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                (name, shot.in_cloud)
            })
            .collect();
        let expected = [("d.PNG", false), ("c.png", false), ("a.png", true)];
        assert_eq!(
            shots,
            expected.map(|(name, cloud)| (name.to_owned(), cloud))
        );
        let small = thumbnail(&folder.join("c.png"), 4, 4).unwrap();
        assert_eq!((small.width, small.height), (4, 4));
        assert_eq!(&small.pixels[..4], &[0, 0, 120, 255]);
        assert!(thumbnail(&folder.join("b.txt"), 4, 4).is_none());
        assert_eq!(all(&folder.join("missing")), []);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
