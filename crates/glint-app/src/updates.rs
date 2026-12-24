use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use glint_shell::{Release, Result, ShellError, Version, Waker};

/// How often a running Glint asks whether there is a newer one.
const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// How soon it asks again when there was no answer, as right after waking without a network.
const RETRY: Duration = Duration::from_secs(60 * 60);

/// What a background task found out.
#[derive(Debug)]
pub enum News {
    /// There is a newer version than the running one.
    Found(Release),
    /// GitHub did not answer.
    CheckFailed,
    /// The setup file of the newer version is on the disk.
    Downloaded(PathBuf),
    DownloadFailed(ShellError),
}

/// Looks for newer versions and downloads them without blocking the message loop.
#[derive(Debug)]
pub struct Updates {
    waker: Waker,
    sender: Sender<News>,
    receiver: Receiver<News>,
    /// When to ask next; right away while there is no time set.
    next_check: Option<Instant>,
    available: Option<Release>,
    downloading: bool,
}

impl Updates {
    pub fn new(waker: Waker) -> Self {
        let (sender, receiver) = channel();
        Self {
            waker,
            sender,
            receiver,
            next_check: None,
            available: None,
            downloading: false,
        }
    }

    /// The newer version, once one was found.
    pub fn available(&self) -> Option<Version> {
        self.available.as_ref().map(|release| release.version)
    }

    /// Checks again if the last time was long enough ago.
    pub fn check_when_due(&mut self) {
        let now = Instant::now();
        if !is_due(self.next_check, now) {
            return;
        }
        self.next_check = Some(now + INTERVAL);
        self.work(|| match running_version().and_then(Release::newer_than) {
            Ok(release) => release.map(News::Found),
            Err(error) => {
                tracing::info!(%error, "could not check for a newer version");
                Some(News::CheckFailed)
            }
        });
    }

    /// Starts downloading the newer version into `folder`. False when there is none or it is
    /// already on its way.
    pub fn download(&mut self, folder: &Path) -> bool {
        let Some(release) = self.available.clone().filter(|_| !self.downloading) else {
            return false;
        };
        self.downloading = true;
        let folder = folder.to_owned();
        self.work(move || {
            Some(match release.download(&folder) {
                Ok(setup) => News::Downloaded(setup),
                Err(error) => News::DownloadFailed(error),
            })
        });
        true
    }

    /// The next thing the background tasks found out. A version already known is not news.
    pub fn next(&mut self) -> Option<News> {
        while let Ok(news) = self.receiver.try_recv() {
            match &news {
                News::Found(release) if self.available() == Some(release.version) => continue,
                News::Found(release) => self.available = Some(release.clone()),
                News::CheckFailed => {
                    self.next_check = Some(Instant::now() + RETRY);
                    continue;
                }
                News::Downloaded(_) | News::DownloadFailed(_) => self.downloading = false,
            }
            return Some(news);
        }
        None
    }

    fn work(&self, task: impl FnOnce() -> Option<News> + Send + 'static) {
        let (sender, waker) = (self.sender.clone(), self.waker);
        std::thread::spawn(move || {
            if let Some(news) = task()
                && sender.send(news).is_ok()
            {
                waker.wake();
            }
        });
    }
}

fn running_version() -> Result<Version> {
    env!("CARGO_PKG_VERSION").parse()
}

fn is_due(next_check: Option<Instant>, now: Instant) -> bool {
    next_check.is_none_or(|time| now >= time)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn updates() -> Updates {
        let window = glint_shell::HostWindow::create().unwrap();
        Updates::new(window.waker())
    }

    #[test]
    fn the_running_version_is_a_valid_one() {
        assert_eq!(
            running_version().unwrap().to_string(),
            env!("CARGO_PKG_VERSION")
        );
    }

    #[test]
    fn a_check_is_due_at_start_and_then_at_its_time() {
        let now = Instant::now();
        assert!(is_due(None, now));
        assert!(!is_due(Some(now + RETRY), now));
        assert!(is_due(Some(now), now + RETRY));
    }

    #[test]
    fn a_failed_check_is_repeated_sooner_and_is_no_news() {
        let mut updates = updates();
        updates.next_check = Some(Instant::now() + INTERVAL);
        updates.sender.send(News::CheckFailed).unwrap();
        assert!(updates.next().is_none());
        assert!(updates.next_check.unwrap() <= Instant::now() + RETRY);
    }

    #[test]
    fn a_failed_download_can_be_tried_again() {
        let mut updates = updates();
        updates.downloading = true;
        updates
            .sender
            .send(News::DownloadFailed(ShellError::HttpStatus(503)))
            .unwrap();
        assert!(matches!(updates.next(), Some(News::DownloadFailed(_))));
        assert!(!updates.downloading);
        assert!(updates.next().is_none());
    }

    #[test]
    fn there_is_nothing_to_download_before_a_version_is_found() {
        let mut updates = updates();
        assert_eq!(updates.available(), None);
        assert!(!updates.download(Path::new("unused")));
    }
}
