//! Loads thumbnails away from the window's thread.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

use glint_render::Thumbnail;

use crate::recent;

const WORKERS: usize = 3;
/// Thumbnails kept in memory; those out of sight go first.
const KEPT: usize = 240;

#[derive(Default)]
struct Queue {
    waiting: VecDeque<PathBuf>,
    working: HashSet<PathBuf>,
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

    /// The next file to load, or `None` once the loader is gone.
    fn next(&self) -> Option<PathBuf> {
        let mut queue = self.queue();
        loop {
            if queue.closed {
                return None;
            }
            if let Some(path) = queue.waiting.pop_front() {
                queue.working.insert(path.clone());
                return Some(path);
            }
            queue = self
                .changed
                .wait(queue)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

type Loaded = (PathBuf, Option<Thumbnail>);

/// Thumbnails of one size, loaded as they are asked for.
pub(crate) struct Loader {
    shared: Arc<Shared>,
    results: Receiver<Loaded>,
    /// `None` for files that are no pictures.
    ready: HashMap<PathBuf, Option<Thumbnail>>,
}

impl Loader {
    /// `wake` is called from another thread whenever a thumbnail is ready.
    pub(crate) fn new(size: (u32, u32), wake: impl Fn() + Clone + Send + 'static) -> Self {
        let shared = Arc::new(Shared::default());
        let (sender, results) = channel();
        for _ in 0..WORKERS {
            let (shared, sender, wake) = (shared.clone(), sender.clone(), wake.clone());
            std::thread::spawn(move || work(&shared, &sender, size, &wake));
        }
        Self {
            shared,
            results,
            ready: HashMap::new(),
        }
    }

    pub(crate) fn get(&self, path: &Path) -> Option<&Thumbnail> {
        self.ready.get(path)?.as_ref()
    }

    /// Asks for exactly these files next, forgetting what was asked for before.
    pub(crate) fn want(&mut self, paths: &[PathBuf]) {
        self.ready.extend(self.results.try_iter());
        if self.ready.len() > KEPT {
            self.ready.retain(|path, _| paths.contains(path));
        }
        let mut queue = self.shared.queue();
        let waiting = paths
            .iter()
            .filter(|path| !self.ready.contains_key(*path) && !queue.working.contains(*path))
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

fn work(shared: &Shared, sender: &Sender<Loaded>, size: (u32, u32), wake: &impl Fn()) {
    while let Some(path) = shared.next() {
        let thumbnail = recent::load(&path, size.0, size.1).map(|recent| recent.thumbnail);
        let sent = sender.send((path.clone(), thumbnail));
        shared.queue().working.remove(&path);
        if sent.is_err() {
            return;
        }
        wake();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn loads_what_is_wanted_and_wakes_the_window() {
        let folder = std::env::temp_dir().join(format!("glint-loader-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (good, bad) = (folder.join("good.png"), folder.join("bad.png"));
        image::RgbaImage::from_pixel(8, 8, image::Rgba([9, 8, 7, 255]))
            .save(&good)
            .unwrap();
        std::fs::write(&bad, b"no picture").unwrap();

        let (woken, wakes) = channel();
        let mut loader = Loader::new((4, 4), move || {
            let _ = woken.send(());
        });
        let wanted = [good.clone(), bad.clone()];
        loader.want(&wanted);
        for _ in &wanted {
            wakes.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        loader.want(&wanted);
        assert_eq!(loader.get(&good).unwrap().pixels[..4], [7, 8, 9, 255]);
        assert!(loader.get(&bad).is_none());
        assert!(
            wakes.recv_timeout(Duration::from_millis(200)).is_err(),
            "nothing is loaded twice"
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
