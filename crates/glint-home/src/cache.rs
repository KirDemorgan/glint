//! Thumbnails kept on disk, so a screenshot is unpacked only once.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use glint_render::Thumbnail;

use crate::recent::Shot;

/// Only the newest screenshots stay cached, which bounds the folder's size.
const KEPT: usize = 3000;
/// Letters of the part of a file name that stands for a screenshot.
const KEY_LENGTH: usize = 16;

/// Thumbnails of one size in a folder that belongs to Glint.
#[derive(Debug, Clone)]
pub(crate) struct Cache {
    folder: PathBuf,
    size: (u32, u32),
}

impl Cache {
    pub(crate) fn new(folder: &Path, size: (u32, u32)) -> Self {
        Self {
            folder: folder.to_owned(),
            size,
        }
    }

    fn file(&self, shot: &Shot) -> PathBuf {
        let (width, height) = self.size;
        self.folder
            .join(format!("{}-{width}x{height}.png", key(shot)))
    }

    pub(crate) fn load(&self, shot: &Shot) -> Option<Thumbnail> {
        let mut pixels = image::open(self.file(shot)).ok()?.into_rgba8();
        if pixels.dimensions() != self.size {
            return None;
        }
        swap_red_and_blue(&mut pixels);
        Some(Thumbnail {
            width: self.size.0,
            height: self.size.1,
            pixels: pixels.into_raw(),
        })
    }

    /// Saves a thumbnail. A failure only means it is made again next time.
    pub(crate) fn store(&self, shot: &Shot, thumbnail: &Thumbnail) {
        if let Err(error) = self.try_store(shot, thumbnail) {
            tracing::debug!(%error, "thumbnail not cached");
        }
    }

    fn try_store(&self, shot: &Shot, thumbnail: &Thumbnail) -> image::ImageResult<()> {
        let (width, height) = (thumbnail.width, thumbnail.height);
        let Some(mut pixels) = image::RgbaImage::from_raw(width, height, thumbnail.pixels.clone())
        else {
            return Ok(());
        };
        swap_red_and_blue(&mut pixels);
        std::fs::create_dir_all(&self.folder)?;
        let file = self.file(shot);
        let unfinished = file.with_extension("tmp");
        pixels.save_with_format(&unfinished, image::ImageFormat::Png)?;
        std::fs::rename(&unfinished, &file)?;
        Ok(())
    }

    /// Removes the thumbnails of screenshots that are deleted, changed or no longer among the
    /// newest. `shots` holds every screenshot, newest first.
    pub(crate) fn tidy(&self, shots: &[Shot]) {
        let Ok(files) = std::fs::read_dir(&self.folder) else {
            return;
        };
        let kept: HashSet<String> = shots.iter().take(KEPT).map(key).collect();
        for file in files.flatten() {
            if key_of_file(&file.file_name()).is_some_and(|key| !kept.contains(&key)) {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }
}

/// Stands for a screenshot in the state it is in: a file saved again gets another key.
fn key(shot: &Shot) -> String {
    let mut hasher = DefaultHasher::new();
    (&shot.path, shot.modified, shot.size).hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// The key in the name of a file this cache wrote, or `None` for any other file.
fn key_of_file(name: &OsStr) -> Option<String> {
    let name = name.to_str()?;
    let (key, rest) = name.split_at_checked(KEY_LENGTH)?;
    let is_ours = key.bytes().all(|letter| letter.is_ascii_hexdigit())
        && rest.starts_with('-')
        && [".png", ".tmp"].iter().any(|end| rest.ends_with(end));
    is_ours.then(|| key.to_owned())
}

fn swap_red_and_blue(pixels: &mut image::RgbaImage) {
    for pixel in pixels.pixels_mut() {
        pixel.0.swap(0, 2);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    fn shot(name: &str, seconds: u64) -> Shot {
        Shot {
            path: PathBuf::from(name),
            modified: UNIX_EPOCH + Duration::from_secs(seconds),
            size: 10,
            in_cloud: false,
        }
    }

    fn cache(name: &str) -> Cache {
        let folder = format!("glint-cache-{name}-{}", std::process::id());
        Cache::new(&std::env::temp_dir().join(folder), (2, 1))
    }

    fn thumbnail() -> Thumbnail {
        Thumbnail {
            width: 2,
            height: 1,
            pixels: vec![1, 2, 3, 255, 40, 50, 60, 128],
        }
    }

    #[test]
    fn a_thumbnail_comes_back_until_its_screenshot_changes() {
        let cache = cache("same");
        assert_eq!(cache.load(&shot("a", 1)), None);
        cache.store(&shot("a", 1), &thumbnail());
        assert_eq!(cache.load(&shot("a", 1)), Some(thumbnail()));
        assert_eq!(cache.load(&shot("a", 2)), None, "saved again");
        assert_eq!(cache.load(&shot("b", 1)), None);
        let downloaded = Shot {
            in_cloud: true,
            ..shot("a", 1)
        };
        assert_eq!(cache.load(&downloaded), Some(thumbnail()));
        std::fs::remove_dir_all(&cache.folder).unwrap();
    }

    #[test]
    fn tidying_drops_deleted_screenshots_and_leaves_other_files() {
        let cache = cache("tidy");
        for name in ["kept", "deleted"] {
            cache.store(&shot(name, 1), &thumbnail());
        }
        let foreign = cache.folder.join("notes.png");
        std::fs::write(&foreign, b"x").unwrap();
        cache.tidy(&[shot("kept", 1)]);
        assert!(cache.load(&shot("kept", 1)).is_some());
        assert!(cache.load(&shot("deleted", 1)).is_none());
        assert!(foreign.exists());
        std::fs::remove_dir_all(&cache.folder).unwrap();
    }

    #[test]
    fn only_the_newest_screenshots_stay_cached() {
        let cache = cache("newest");
        let shots: Vec<_> = (0..=KEPT as u64).rev().map(|at| shot("a", at)).collect();
        let (newest, oldest) = (&shots[0], &shots[KEPT]);
        cache.store(newest, &thumbnail());
        cache.store(oldest, &thumbnail());
        cache.tidy(&shots);
        assert!(cache.load(newest).is_some());
        assert!(cache.load(oldest).is_none());
        std::fs::remove_dir_all(&cache.folder).unwrap();
    }
}
