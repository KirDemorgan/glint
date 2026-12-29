//! Loads thumbnails away from the window's thread.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use glint_render::Thumbnail;

use crate::cache::Cache;
use crate::recent::{self, Shot};

const WORKERS: usize = 3;
/// Thumbnails kept in memory; those out of sight go first.
const KEPT: usize = 240;

#[derive(Default)]
struct Queue {
    waiting: VecDeque<Shot>,
    working: HashSet<Shot>,
    closed: bool,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    changed: Condvar,
}

impl Shared {
    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next screenshot to load, or `None` once the loader is gone.
    fn next(&self) -> Option<Shot> {
        let mut queue = self.queue();
        loop {
            if queue.closed {
                return None;
            }
            if let Some(shot) = queue.waiting.pop_front() {
                queue.working.insert(shot.clone());
                return Some(shot);
            }
            queue = self
                .changed
                .wait(queue)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// What there is to show for a screenshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Picture {
    Ready(Thumbnail),
    /// The file is online only and is left there.
    InCloud,
    /// The file is no picture.
    Unreadable,
}

/// Thumbnails of one size, loaded as they are asked for.
pub(crate) struct Loader {
    shared: Arc<Shared>,
    results: Receiver<(Shot, Picture)>,
    ready: HashMap<Shot, Picture>,
}

impl Loader {
    /// `wake` is called from another thread whenever a thumbnail is ready.
    pub(crate) fn new(
        size: (u32, u32),
        cache: Option<&Cache>,
        wake: impl Fn() + Clone + Send + 'static,
    ) -> Self {
        let shared = Arc::new(Shared::default());
        let (sender, results) = channel();
        for _ in 0..WORKERS {
            let (shared, sender, wake) = (shared.clone(), sender.clone(), wake.clone());
            let cache = cache.cloned();
            std::thread::spawn(move || {
                while let Some(shot) = shared.next() {
                    let picture = load(&shot, size, cache.as_ref());
                    let sent = sender.send((shot.clone(), picture));
                    shared.queue().working.remove(&shot);
                    if sent.is_err() {
                        return;
                    }
                    wake();
                }
            });
        }
        Self {
            shared,
            results,
            ready: HashMap::new(),
        }
    }

    pub(crate) fn get(&self, shot: &Shot) -> Option<&Picture> {
        self.ready.get(shot)
    }

    /// Asks for exactly these screenshots next, forgetting what was asked for before.
    pub(crate) fn want(&mut self, shots: &[Shot]) {
        self.ready.extend(self.results.try_iter());
        if self.ready.len() > KEPT {
            self.ready.retain(|shot, _| shots.contains(shot));
        }
        let mut queue = self.shared.queue();
        let waiting = shots
            .iter()
            .filter(|shot| !self.ready.contains_key(*shot) && !queue.working.contains(*shot))
            .cloned()
            .collect();
        queue.waiting = waiting;
        drop(queue);
        self.shared.changed.notify_all();
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        self.shared.queue().closed = true;
        self.shared.changed.notify_all();
    }
}

fn load(shot: &Shot, size: (u32, u32), cache: Option<&Cache>) -> Picture {
    if let Some(thumbnail) = cache.and_then(|cache| cache.load(shot)) {
        return Picture::Ready(thumbnail);
    }
    if shot.in_cloud {
        return Picture::InCloud;
    }
    let Some(thumbnail) = recent::thumbnail(&shot.path, size.0, size.1) else {
        return Picture::Unreadable;
    };
    if let Some(cache) = cache {
        cache.store(shot, &thumbnail);
    }
    Picture::Ready(thumbnail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn loads_what_is_wanted_once_and_leaves_online_files_alone() {
        let folder = std::env::temp_dir().join(format!("glint-loader-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for name in ["good.png", "cloud.png"] {
            image::RgbaImage::from_pixel(8, 8, image::Rgba([9, 8, 7, 255]))
                .save(folder.join(name))
                .unwrap();
        }
        std::fs::write(folder.join("bad.png"), b"no picture").unwrap();
        let shot = |name: &str| {
            let mut shots = recent::all(&folder).into_iter();
            shots.find(|shot| shot.path.ends_with(name)).unwrap()
        };
        let (good, bad) = (shot("good.png"), shot("bad.png"));
        let cloud = Shot {
            in_cloud: true,
            ..shot("cloud.png")
        };

        let (woken, wakes) = channel();
        let cache = Cache::new(&folder.join("cache"), (4, 4));
        let mut loader = Loader::new((4, 4), Some(&cache), move || {
            let _ = woken.send(());
        });
        let wanted = [good.clone(), bad.clone(), cloud.clone()];
        loader.want(&wanted);
        for _ in &wanted {
            wakes.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        loader.want(&wanted);
        let Some(Picture::Ready(thumbnail)) = loader.get(&good) else {
            panic!("the good picture is loaded");
        };
        assert_eq!(thumbnail.pixels[..4], [7, 8, 9, 255]);
        assert_eq!(cache.load(&good).as_ref(), Some(thumbnail));
        assert_eq!(loader.get(&bad), Some(&Picture::Unreadable));
        assert_eq!(loader.get(&cloud), Some(&Picture::InCloud));
        assert!(
            wakes.recv_timeout(Duration::from_millis(200)).is_err(),
            "nothing is loaded twice"
        );

        cache.store(&cloud, thumbnail);
        assert!(matches!(
            load(&cloud, (4, 4), Some(&cache)),
            Picture::Ready(_)
        ));
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
