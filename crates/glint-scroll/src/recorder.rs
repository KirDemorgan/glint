//! Decides when to scroll, when the page has come to rest, and when it has ended.

use std::time::{Duration, Instant};

use glint_capture::Frame;

use crate::{Step, Stitcher};

/// A page is at rest once it looked the same for this long.
const REST: Duration = Duration::from_millis(50);
/// The same for a page on which something small keeps changing.
const NEAR_REST: Duration = Duration::from_millis(160);
/// Share of a page that may change while it still counts as being at rest.
const UNREST: f64 = 0.03;
/// A page that has not reacted for this long is at its end.
const REACTION: Duration = Duration::from_millis(450);
/// How long to wait for a page that never comes to rest, such as one with a video.
const RESTLESS: Duration = Duration::from_millis(900);
/// Wait before looking again at a page that could not be matched.
const SECOND_LOOK: Duration = Duration::from_millis(150);
/// Share of the visible height to move at once, so neighbouring captures overlap well.
const STRIDE: f64 = 0.55;
const MAX_NOTCHES: i32 = 12;
const STILLS_AT_THE_END: u8 = 2;
const LOOKS_WHEN_LOST: u8 = 3;

/// The area being captured.
pub trait Page {
    /// What it shows now, or `None` when it cannot be captured.
    fn capture(&mut self) -> Option<Frame>;
    /// Turns the wheel over it, down when `notches` is positive.
    fn scroll(&mut self, notches: i32);
    /// Whether turning the wheel now would reach this page and nothing else.
    fn is_reachable(&self) -> bool;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Scrolling,
    /// The pointer left the page, so it is not scrolled.
    Paused,
    /// The page does not react to the wheel: the user scrolls it.
    Manual,
    /// The user scrolled further than one screen and has to go back a little.
    TooFar,
    /// The page has ended, or the image is as large as it may get.
    Finished,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Phase {
    Ready,
    /// The wheel was turned at `since`; the page last changed at `changed`.
    Moving {
        since: Instant,
        changed: Option<Instant>,
        /// When more than something small last changed.
        stirred: Instant,
    },
    /// Looks once more at `at`.
    Again {
        at: Instant,
    },
    /// The page has to go back this many notches, all of them negative.
    Back(i32),
    ByHand,
    Done,
}

/// Captures a page while it is scrolled, by Glint or by the user.
#[derive(Debug)]
pub struct Recorder {
    stitcher: Stitcher,
    seen: Frame,
    phase: Phase,
    notches: i32,
    turned: i32,
    /// Pixels the page moves per notch, once known.
    pace: Option<f64>,
    moved: bool,
    stills: u8,
    losses: u8,
    status: Status,
}

impl Recorder {
    #[must_use]
    pub fn new(first: Frame) -> Self {
        Self {
            seen: first.clone(),
            stitcher: Stitcher::new(first),
            phase: Phase::Ready,
            notches: 1,
            turned: 0,
            pace: None,
            moved: false,
            stills: 0,
            losses: 0,
            status: Status::Scrolling,
        }
    }

    #[must_use]
    pub fn image(&self) -> &Stitcher {
        &self.stitcher
    }

    #[must_use]
    pub fn finish(self) -> Frame {
        self.stitcher.finish()
    }

    /// Does what is due at `now`. Call it about every 15 ms.
    pub fn tick(&mut self, page: &mut impl Page, now: Instant) -> Status {
        self.status = match self.phase {
            Phase::Done => Status::Finished,
            Phase::ByHand => self.follow(page),
            Phase::Ready | Phase::Back(_) if !page.is_reachable() => Status::Paused,
            Phase::Ready | Phase::Back(_) => {
                self.turned = match self.phase {
                    Phase::Back(notches) => notches,
                    _ => self.notches,
                };
                page.scroll(self.turned);
                self.phase = Phase::Moving {
                    since: now,
                    changed: None,
                    stirred: now,
                };
                Status::Scrolling
            }
            Phase::Moving {
                since,
                changed,
                stirred,
            } => {
                self.watch(page, now, since, changed, stirred);
                self.current()
            }
            Phase::Again { at } => {
                if now >= at
                    && let Some(frame) = page.capture()
                {
                    self.take(frame, now);
                }
                self.current()
            }
        };
        self.status
    }

    fn current(&self) -> Status {
        match self.phase {
            Phase::Done => Status::Finished,
            Phase::ByHand => Status::Manual,
            _ => Status::Scrolling,
        }
    }

    fn watch(
        &mut self,
        page: &mut impl Page,
        now: Instant,
        since: Instant,
        changed: Option<Instant>,
        stirred: Instant,
    ) {
        let Some(frame) = page.capture() else {
            return;
        };
        let difference = difference(&self.seen, &frame);
        let (changed, stirred) = if difference == 0.0 {
            (changed, stirred)
        } else {
            self.seen = frame.clone();
            (Some(now), if difference > UNREST { now } else { stirred })
        };
        let at_rest = match changed {
            Some(changed) => {
                now - changed >= REST
                    || (stirred > since && now - stirred >= NEAR_REST)
                    || now - since >= RESTLESS
            }
            None => now - since >= REACTION,
        };
        if at_rest {
            self.take(frame, now);
        } else {
            self.phase = Phase::Moving {
                since,
                changed,
                stirred,
            };
        }
    }

    fn take(&mut self, frame: Frame, now: Instant) {
        let expected = self.pace.map(|pace| (pace * f64::from(self.turned)) as i32);
        let height = f64::from(frame.height);
        self.phase = match self.stitcher.push(frame, expected) {
            Step::Moved(shift) => {
                if self.turned != 0 && shift.signum() == self.turned.signum() {
                    let pace = f64::from(shift) / f64::from(self.turned);
                    self.pace = Some(self.pace.map_or(pace, |known| known.max(pace)));
                }
                if self.losses == 0
                    && let Some(pace) = self.pace
                {
                    self.notches = ((height * STRIDE / pace) as i32).clamp(1, MAX_NOTCHES);
                }
                self.moved = true;
                self.stills = 0;
                Phase::Ready
            }
            Step::Still => {
                if self.turned > 0 {
                    self.stills += 1;
                }
                match (self.stills >= STILLS_AT_THE_END, self.moved) {
                    (false, _) => Phase::Ready,
                    (true, true) => Phase::Done,
                    (true, false) => Phase::ByHand,
                }
            }
            Step::Full => Phase::Done,
            Step::Lost => self.recover(now),
        };
    }

    /// Looks again a few times, since pictures may still be loading, then goes on in smaller
    /// steps from where the page was last recognised.
    fn recover(&mut self, now: Instant) -> Phase {
        self.losses += 1;
        if !self.losses.is_multiple_of(LOOKS_WHEN_LOST) {
            return Phase::Again {
                at: now + SECOND_LOOK,
            };
        }
        if self.turned > 1 {
            self.notches = self.turned / 2;
            return Phase::Back(-self.turned);
        }
        if self.moved {
            Phase::Done
        } else {
            Phase::ByHand
        }
    }

    fn follow(&mut self, page: &mut impl Page) -> Status {
        let Some(frame) = page.capture() else {
            return self.status;
        };
        if frame.pixels == self.seen.pixels {
            return self.status;
        }
        self.seen = frame.clone();
        match self.stitcher.push(frame, None) {
            Step::Full => {
                self.phase = Phase::Done;
                Status::Finished
            }
            Step::Lost => Status::TooFar,
            Step::Moved(_) => Status::Manual,
            Step::Still => self.status,
        }
    }
}

/// Share of the picture that is not the same in both captures.
fn difference(before: &Frame, after: &Frame) -> f64 {
    const PIECE: usize = 64;
    let pieces = after.pixels.chunks(PIECE);
    let count = pieces.len().max(1);
    let changed = before
        .pixels
        .chunks(PIECE)
        .zip(pieces)
        .filter(|(before, after)| before != after)
        .count();
    changed as f64 / count as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_platform::{MonitorId, Rect};

    const VIEW: i32 = 300;
    const TICK: Duration = Duration::from_millis(15);

    /// A page that glides to where the wheel sent it.
    struct Fake {
        length: i32,
        shown: i32,
        target: i32,
        pace: i32,
        reachable: bool,
        turns: Vec<i32>,
        /// Rows from here on look different until the page is seen again.
        loading: Option<(i32, u32)>,
        /// Draws a small animation that never rests.
        spinner: Option<u8>,
    }

    impl Fake {
        fn new(length: i32, pace: i32) -> Self {
            Self {
                length,
                shown: 0,
                target: 0,
                pace,
                reachable: true,
                turns: Vec::new(),
                loading: None,
                spinner: None,
            }
        }

        fn frame(&self) -> Frame {
            let ink = |x: i32, y: i32| {
                let seed = (x / 6) as u64 * 7919 + (y / 4) as u64 * 104_729;
                let mixed = (seed ^ (seed >> 9)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                ((mixed ^ (mixed >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9) >> 56) as u8
            };
            let pixels = (0..VIEW)
                .flat_map(|y| (0..160).map(move |x| (x, y)))
                .flat_map(|(x, y)| {
                    let v = ink(x, y + self.shown);
                    [v, v, v, 255]
                })
                .collect();
            Frame {
                monitor: MonitorId(1),
                bounds: Rect::new(0, 0, 160, VIEW),
                width: 160,
                height: VIEW as u32,
                pixels,
            }
        }

        fn image(&self, height: u32) -> Vec<u8> {
            let mut whole = Vec::new();
            for start in (0..height as i32).step_by(VIEW as usize) {
                let page = Self {
                    shown: start,
                    ..Self::new(self.length, 1)
                };
                whole.extend(page.frame().pixels);
            }
            whole.truncate(height as usize * 160 * 4);
            whole
        }
    }

    impl Page for Fake {
        fn capture(&mut self) -> Option<Frame> {
            let rest = self.target - self.shown;
            self.shown += (rest / 3).clamp(-60, 60) + rest.signum();
            if rest == 0 {
                self.shown = self.target;
            }
            let mut frame = self.frame();
            if let Some((from, looks)) = &mut self.loading
                && self.shown >= *from
                && *looks > 0
            {
                *looks -= 1;
                let salt = *looks as u8;
                for (index, byte) in frame.pixels.iter_mut().enumerate() {
                    *byte = byte.wrapping_mul(31) ^ (index / 640 % 251) as u8 ^ salt;
                }
            }
            if let Some(phase) = &mut self.spinner {
                *phase = phase.wrapping_add(37);
                for row in 200..212 {
                    frame.pixels[row * 640..row * 640 + 40].fill(*phase);
                }
            }
            Some(frame)
        }

        fn scroll(&mut self, notches: i32) {
            self.turns.push(notches);
            self.target = (self.target + notches * self.pace).clamp(0, self.length - VIEW);
        }

        fn is_reachable(&self) -> bool {
            self.reachable
        }
    }

    fn run(page: &mut Fake, recorder: &mut Recorder, start: Instant) -> (Status, Duration) {
        let mut now = start;
        for _ in 0..4000 {
            let status = recorder.tick(page, now);
            if !matches!(status, Status::Scrolling) {
                return (status, now - start);
            }
            now += TICK;
        }
        panic!("the recorder never stopped");
    }

    #[test]
    fn a_page_is_scrolled_to_its_end_in_wide_steps() {
        let mut page = Fake::new(2500, 40);
        let mut recorder = Recorder::new(page.frame());
        let (status, took) = run(&mut page, &mut recorder, Instant::now());
        assert_eq!(status, Status::Finished);
        assert_eq!(page.turns[..2], [1, 4], "one notch to learn the pace");
        assert!(took < Duration::from_secs(6), "{took:?}");
        let image = recorder.finish();
        assert_eq!(image.height, 2500);
        assert!(image.pixels == page.image(2500));
    }

    #[test]
    fn a_small_animation_does_not_slow_the_capture_down() {
        let mut page = Fake::new(2500, 40);
        page.spinner = Some(0);
        let mut recorder = Recorder::new(page.frame());
        let (status, took) = run(&mut page, &mut recorder, Instant::now());
        assert_eq!(status, Status::Finished);
        assert_eq!(recorder.image().height(), 2500);
        assert!(took < Duration::from_secs(9), "{took:?}");
    }

    #[test]
    fn a_page_deaf_to_the_wheel_is_followed_by_hand() {
        let mut page = Fake::new(2000, 0);
        let mut recorder = Recorder::new(page.frame());
        let start = Instant::now();
        let (status, took) = run(&mut page, &mut recorder, start);
        assert_eq!(status, Status::Manual);
        let mut now = start + took;
        let mut follow = |page: &mut Fake, recorder: &mut Recorder, to: i32| {
            page.target = to;
            page.shown = to;
            now += TICK;
            recorder.tick(page, now)
        };
        assert_eq!(follow(&mut page, &mut recorder, 120), Status::Manual);
        assert_eq!(follow(&mut page, &mut recorder, 1200), Status::TooFar);
        assert_eq!(follow(&mut page, &mut recorder, 300), Status::Manual);
        assert_eq!(recorder.image().height(), 600);
    }

    #[test]
    fn nothing_is_scrolled_while_the_pointer_is_elsewhere() {
        let mut page = Fake::new(1000, 50);
        page.reachable = false;
        let mut recorder = Recorder::new(page.frame());
        let now = Instant::now();
        assert_eq!(recorder.tick(&mut page, now), Status::Paused);
        assert_eq!(page.turns, [0; 0]);
        page.reachable = true;
        assert_eq!(recorder.tick(&mut page, now), Status::Scrolling);
        assert_eq!(page.turns, [1]);
    }

    #[test]
    fn a_page_still_loading_is_looked_at_again() {
        let mut page = Fake::new(1200, 40);
        page.loading = Some((200, 5));
        let mut recorder = Recorder::new(page.frame());
        assert_eq!(
            run(&mut page, &mut recorder, Instant::now()).0,
            Status::Finished
        );
        let image = recorder.finish();
        assert_eq!(image.height, 1200);
        assert!(image.pixels == page.image(1200));
    }

    #[test]
    fn after_too_wide_a_step_the_page_goes_back_and_continues_slower() {
        let mut page = Fake::new(3000, 40);
        let mut recorder = Recorder::new(page.frame());
        let start = Instant::now();
        let mut now = start;
        while page.turns.len() < 3 {
            recorder.tick(&mut page, now);
            now += TICK;
        }
        page.pace = 90;
        page.target += 200;
        loop {
            if recorder.tick(&mut page, now) == Status::Finished {
                break;
            }
            now += TICK;
            assert!(now - start < Duration::from_secs(60));
        }
        assert!(page.turns.iter().any(|&turn| turn < 0));
        let image = recorder.finish();
        assert_eq!(image.height, 3000);
        assert!(image.pixels == page.image(3000));
    }
}
