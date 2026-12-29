//! Joins captures of a scrolling area into one tall image.
//!
//! Only the part that moves is continued: headers stay at the top once, footers go to the end
//! once, menus beside the content are not repeated, the scroll bar is cut off, and buttons that
//! float over the content are painted over with what they covered.

use std::ops::Range;

use glint_capture::Frame;
use glint_platform::Rect;

use crate::shift::{Motion, Signatures, find_motion};

/// The image stops growing here: 240 MB of pixels.
const MAX_PIXELS: usize = 60_000_000;
/// Changes lower than this are a blinking caret, not scrolling.
const MIN_MOVING_ROWS: usize = 24;
/// Side of the squares that are checked for something floating over the content.
const TILE: usize = 16;
/// Pixels of a square that have to stand still over moving content to call it covered.
const COVERED_PIXELS: usize = 8;
/// The scroll bar is looked for in this many pixels at the right edge.
const SCROLL_BAR_REACH: usize = 40;
/// Empty columns on either side of the thumb inside its track.
const SCROLL_BAR_MARGIN: usize = 6;

/// What a capture added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// The content did not move.
    Still,
    /// The content moved up by this many pixels; negative when it moved down.
    Moved(i32),
    /// The capture does not continue the previous one and was not used.
    Lost,
    /// The image is as large as it may get.
    Full,
}

/// A tall image that grows with every capture of the same area.
pub struct Stitcher {
    first: Frame,
    previous: Frame,
    signatures: Signatures,
    /// The joined rows, `width` pixels each.
    pixels: Vec<u8>,
    /// Row of the joined image at the top of the previous capture.
    position: i64,
    /// Lowest row that has been seen to move, exclusive. Everything under it is a footer.
    moving_end: Option<usize>,
    /// The rows that moved last, and the menus that stood beside them.
    last_moving: Range<usize>,
    last_sides: Vec<Range<usize>>,
    /// First column of the scroll bar.
    scroll_bar: usize,
    last_shift: Option<i32>,
    max_pixels: usize,
}

impl std::fmt::Debug for Stitcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stitcher")
            .field("width", &self.first.width)
            .field("height", &self.height())
            .finish_non_exhaustive()
    }
}

impl Stitcher {
    #[must_use]
    pub fn new(first: Frame) -> Self {
        Self::with_limit(first, MAX_PIXELS)
    }

    fn with_limit(first: Frame, max_pixels: usize) -> Self {
        Self {
            signatures: Signatures::of(&first.pixels, first.width as usize),
            previous: first.clone(),
            pixels: first.pixels.clone(),
            position: 0,
            moving_end: None,
            last_moving: 0..0,
            last_sides: Vec::new(),
            scroll_bar: first.width as usize,
            last_shift: None,
            max_pixels,
            first,
        }
    }

    /// Height of the joined image so far.
    #[must_use]
    pub fn height(&self) -> u32 {
        let Some(end) = self.moving_end else {
            return self.first.height;
        };
        let shown = usize::try_from(self.position + end as i64).unwrap_or(0);
        (self.rows().max(shown) + self.first.height as usize - end) as u32
    }

    #[must_use]
    pub fn width(&self) -> u32 {
        self.first.width
    }

    /// Whether anything was added to the first capture.
    #[must_use]
    pub fn has_grown(&self) -> bool {
        self.height() > self.first.height
    }

    fn rows(&self) -> usize {
        self.pixels.len() / self.first.stride()
    }

    /// Adds what `frame`, a later capture of the same area, shows below the image. `expected` is
    /// how far the content probably moved.
    pub fn push(&mut self, frame: Frame, expected: Option<i32>) -> Step {
        if (frame.width, frame.height) != (self.first.width, self.first.height) {
            return Step::Lost;
        }
        let Some(moving) = changed_rows(&self.previous, &frame) else {
            return Step::Still;
        };
        if moving.len() < MIN_MOVING_ROWS {
            return Step::Still;
        }
        let signatures = Signatures::of(&frame.pixels, frame.width as usize);
        let expected = expected.or(self.last_shift);
        let shift = match find_motion(&self.signatures, &signatures, moving.clone(), expected) {
            Motion::Still => return Step::Still,
            Motion::Unknown => return Step::Lost,
            Motion::Shift(shift) => shift,
        };

        let kept = match self.moving_end {
            Some(_) => self.rows(),
            None => moving.end,
        };
        let position = self.position + i64::from(shift);
        let start = kept as i64 - position;
        if start < moving.start as i64 {
            return Step::Lost;
        }
        let added = moving.end.saturating_sub(start as usize);
        if (kept + added) * self.first.width as usize > self.max_pixels {
            return Step::Full;
        }
        self.pixels.truncate(kept * self.first.stride());
        self.position = position;
        self.moving_end = Some(self.moving_end.unwrap_or_default().max(moving.end));
        self.last_shift = Some(shift);
        if shift > 0 {
            self.find_scroll_bar(&frame, &moving, shift as usize);
        }
        let sides = fixed_sides(&self.previous, &frame, &moving, self.scroll_bar);
        if shift > 0 {
            self.uncover(&frame, &moving, shift as usize, &sides);
        }
        if added > 0 {
            self.append(&frame, start as usize..moving.end, &moving, &sides);
        }
        self.signatures = signatures;
        self.previous = frame;
        self.last_moving = moving;
        self.last_sides = sides;
        Step::Moved(shift)
    }

    /// The last `height` rows of the image, for showing how it grows.
    #[must_use]
    pub fn tail(&self, height: u32) -> Frame {
        let rows = self.rows();
        let from = rows.saturating_sub(height as usize);
        self.framed(self.pixels[from * self.first.stride()..].to_vec())
    }

    /// The whole image.
    #[must_use]
    pub fn finish(mut self) -> Frame {
        let Some(moving_end) = self.moving_end else {
            return self.first;
        };
        self.show_floating_parts(moving_end);
        let stride = self.first.stride();
        let height = self.first.height as usize;
        let start = usize::try_from(self.rows() as i64 - self.position).unwrap_or(moving_end);
        let rest = start.min(moving_end) * stride;
        self.pixels
            .extend_from_slice(&self.previous.pixels[rest..height * stride]);
        let pixels = std::mem::take(&mut self.pixels);
        let image = self.framed(pixels);
        if self.scroll_bar == self.first.width as usize {
            return image;
        }
        let bounds = Rect {
            right: image.bounds.left + self.scroll_bar as i32,
            ..image.bounds
        };
        image.crop(bounds).unwrap_or(image)
    }

    /// Repaints the end of the image as the last capture shows it: a button floating there may
    /// have been joined from two captures.
    fn show_floating_parts(&mut self, moving_end: usize) {
        if self.position + (moving_end as i64) < self.rows() as i64 {
            return;
        }
        let last = self.previous.clone();
        let left = self.last_sides.iter().find(|side| side.start == 0);
        let right = self.last_sides.iter().find(|side| side.start > 0);
        let across =
            left.map_or(0, |side| side.end)..right.map_or(self.scroll_bar, |side| side.start);
        self.repaint(&last, self.last_moving.clone(), &across);
    }

    fn framed(&self, pixels: Vec<u8>) -> Frame {
        let height = (pixels.len() / self.first.stride()) as u32;
        let bounds = self.first.bounds;
        Frame {
            monitor: self.first.monitor,
            bounds: Rect::new(
                bounds.left,
                bounds.top,
                bounds.right,
                bounds.top + height as i32,
            ),
            width: self.first.width,
            height,
            pixels,
        }
    }

    /// Appends `rows` of `frame`. What stands still beside the content gives way to its plain
    /// background there.
    fn append(
        &mut self,
        frame: &Frame,
        rows: Range<usize>,
        moving: &Range<usize>,
        sides: &[Range<usize>],
    ) {
        let stride = frame.stride();
        let fillers: Vec<(usize, &[u8])> = sides
            .iter()
            .map(|side| {
                let row = plainest_row(frame, moving.clone(), side);
                (side.start * 4, piece(frame, row, side))
            })
            .collect();
        for row in frame.pixels[rows.start * stride..rows.end * stride].chunks_exact(stride) {
            let at = self.pixels.len();
            self.pixels.extend_from_slice(row);
            for (offset, filler) in &fillers {
                self.pixels[at + offset..at + offset + filler.len()].copy_from_slice(filler);
            }
        }
    }

    /// Repaints what a floating button hid in the previous capture, now that the content has
    /// moved out from under it.
    fn uncover(
        &mut self,
        frame: &Frame,
        moving: &Range<usize>,
        shift: usize,
        sides: &[Range<usize>],
    ) {
        let width = frame.width as usize;
        let end = self.moving_end.unwrap_or(moving.end);
        let overlap = moving.start..end.saturating_sub(shift);
        let (columns, lines) = (width.div_ceil(TILE), overlap.len().div_ceil(TILE));
        let tile = |line: usize, column: usize| {
            let top = overlap.start + line * TILE;
            (
                top..(top + TILE).min(overlap.end),
                column * TILE..((column + 1) * TILE).min(width),
            )
        };
        let beside = |column: usize| sides.iter().any(|side| side.contains(&(column * TILE)));
        let mut covered = vec![false; columns * lines];
        let mut doubtful = vec![false; columns * lines];
        for line in 0..lines {
            for column in (0..columns).filter(|&column| !beside(column)) {
                let (rows, across) = tile(line, column);
                let (mut hidden, mut hiding, mut changed) = (0, 0, false);
                for row in rows.clone() {
                    let old = piece(&self.previous, row + shift, &across);
                    let new = piece(frame, row, &across);
                    if old == new {
                        continue;
                    }
                    let under_old = piece(frame, row + shift, &across);
                    let under_new = piece(&self.previous, row, &across);
                    for at in (0..old.len()).step_by(4) {
                        let pixel = at..at + 4;
                        if old[pixel.clone()] != new[pixel.clone()] {
                            changed = true;
                            hidden += usize::from(old[pixel.clone()] == under_old[pixel.clone()]);
                            hiding += usize::from(new[pixel.clone()] == under_new[pixel]);
                        }
                    }
                }
                let below = end - (rows.start + shift);
                let above = rows.start - moving.start;
                let near_the_edge = below < above + shift;
                doubtful[line * columns + column] = changed && near_the_edge;
                covered[line * columns + column] = hidden >= COVERED_PIXELS
                    && (hidden > 2 * hiding || (2 * hidden > hiding && near_the_edge));
            }
        }
        spread(&mut covered, &doubtful, columns);
        for line in 0..lines {
            for column in (0..columns).filter(|&column| !beside(column)) {
                let near = (line.saturating_sub(1)..(line + 2).min(lines)).any(|line| {
                    (column.saturating_sub(1)..(column + 2).min(columns))
                        .any(|column| covered[line * columns + column])
                });
                if near {
                    let (rows, across) = tile(line, column);
                    self.repaint(frame, rows, &across);
                }
            }
        }
    }

    /// Copies a part of `frame` to its place in the image, as far as the image reaches.
    fn repaint(&mut self, frame: &Frame, rows: Range<usize>, across: &Range<usize>) {
        let stride = frame.stride();
        for row in rows {
            let Ok(target) = usize::try_from(self.position + row as i64) else {
                continue;
            };
            let at = target * stride + across.start * 4;
            if let Some(place) = self.pixels.get_mut(at..at + across.len() * 4) {
                place.copy_from_slice(piece(frame, row, across));
            }
        }
    }

    /// Looks for a scroll bar: columns at the right edge that do not follow the content.
    fn find_scroll_bar(&mut self, frame: &Frame, moving: &Range<usize>, shift: usize) {
        let width = frame.width as usize;
        let overlap = moving.start..moving.end.saturating_sub(shift);
        if !has_room_for_a_scroll_bar(width) || overlap.is_empty() {
            return;
        }
        let strays = |column: usize| {
            let across = column..column + 1;
            let count = overlap
                .clone()
                .filter(|&row| {
                    piece(&self.previous, row + shift, &across) != piece(frame, row, &across)
                })
                .count();
            count * 33 > overlap.len()
        };
        let reach = width - SCROLL_BAR_REACH..width;
        let mut first = width;
        for column in reach.clone().rev() {
            if first - column > SCROLL_BAR_MARGIN {
                break;
            }
            if strays(column) {
                first = column;
            }
        }
        if first == width || first < reach.start + SCROLL_BAR_MARGIN {
            return;
        }
        let track = piece(frame, moving.start, &(first - 1..first));
        let is_track = |column: usize| {
            moving
                .clone()
                .all(|row| piece(frame, row, &(column..column + 1)) == track)
        };
        let start = (reach.start..first)
            .rev()
            .take_while(|&c| is_track(c))
            .last();
        let start = start.filter(|&start| start > reach.start).unwrap_or(first);
        self.scroll_bar = self.scroll_bar.min(start);
    }
}

/// Marks the `doubtful` squares that touch a covered one, directly or through each other: the
/// shadow of a button cannot be told by its pixels once it falls on something colourful.
fn spread(covered: &mut [bool], doubtful: &[bool], columns: usize) {
    let mut open: Vec<usize> = (0..covered.len()).filter(|&at| covered[at]).collect();
    while let Some(at) = open.pop() {
        let (line, column) = (at / columns, at % columns);
        for line in line.saturating_sub(1)..(line + 2).min(covered.len() / columns) {
            for column in column.saturating_sub(1)..(column + 2).min(columns) {
                let next = line * columns + column;
                if doubtful[next] && !covered[next] {
                    covered[next] = true;
                    open.push(next);
                }
            }
        }
    }
}

fn piece<'a>(frame: &'a Frame, row: usize, across: &Range<usize>) -> &'a [u8] {
    let at = row * frame.stride();
    &frame.pixels[at + across.start * 4..at + across.end * 4]
}

fn has_room_for_a_scroll_bar(width: usize) -> bool {
    width >= 3 * SCROLL_BAR_REACH
}

/// The rows from the first to the last one that differs. A scroll bar does not count: it also
/// moves beside headers.
fn changed_rows(before: &Frame, after: &Frame) -> Option<Range<usize>> {
    let width = after.width as usize;
    let content = 0..if has_room_for_a_scroll_bar(width) {
        width - SCROLL_BAR_REACH
    } else {
        width
    };
    let differs = |row: &usize| piece(before, *row, &content) != piece(after, *row, &content);
    let start = (0..after.height as usize).find(differs)?;
    let last = (start..after.height as usize).rev().find(differs)?;
    Some(start..last + 1)
}

/// Menus that stand still to the left and right of the content. An empty margin is none, and
/// neither is one with a button floating in its lower half.
fn fixed_sides(
    before: &Frame,
    after: &Frame,
    moving: &Range<usize>,
    right: usize,
) -> Vec<Range<usize>> {
    let tiles: Vec<Range<usize>> = (0..right)
        .step_by(TILE)
        .map(|start| start..(start + TILE).min(right))
        .collect();
    let stands = |tile: &&Range<usize>| {
        moving
            .clone()
            .all(|row| piece(before, row, tile) == piece(after, row, tile))
    };
    let has_content = |side: &Range<usize>| {
        let first = piece(after, moving.start, side);
        (moving.start..moving.start + moving.len() / 2).any(|row| piece(after, row, side) != first)
    };
    let left = tiles.iter().take_while(stands).last().map(|t| 0..t.end);
    let other = tiles.iter().rev().take_while(stands).last();
    let other = other.map(|t| t.start..right);
    [left, other]
        .into_iter()
        .flatten()
        .filter(|side| side.len() < right && has_content(side))
        .collect()
}

/// The lowest of the rows with the least detail in `side`.
fn plainest_row(frame: &Frame, rows: Range<usize>, side: &Range<usize>) -> usize {
    let end = rows.end;
    rows.rev()
        .min_by_key(|&row| {
            let pixels = piece(frame, row, side).as_chunks::<4>().0;
            pixels
                .windows(2)
                .map(|pair| {
                    let [a, b] = [pair[0], pair[1]];
                    a.iter()
                        .zip(b)
                        .map(|(&a, b)| u32::from(a.abs_diff(b)))
                        .sum::<u32>()
                })
                .sum::<u32>()
        })
        .unwrap_or(end - 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_platform::MonitorId;

    const WIDTH: usize = 640;
    const VIEW: usize = 400;

    /// A page of text-like marks, different on every row.
    struct Page {
        height: usize,
    }

    impl Page {
        fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
            assert!(y < self.height);
            if !(200..560).contains(&x) || y % 20 > 11 {
                return [250, 250, 250, 255];
            }
            let seed = (x / 5) as u64 * 7919 + (y / 20) as u64 * 104_729 + (y % 20 / 3) as u64;
            let mixed = (seed ^ (seed >> 7)).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 56;
            let ink = if mixed > 128 { 30 } else { 250 };
            [ink, ink, ink, 255]
        }
    }

    type Pixel = [u8; 4];

    fn view(page: &Page, offset: usize, over: impl Fn(usize, usize) -> Option<Pixel>) -> Frame {
        let pixels = (0..VIEW)
            .flat_map(|y| (0..WIDTH).map(move |x| (x, y)))
            .flat_map(|(x, y)| over(x, y).unwrap_or_else(|| page.pixel(x, offset + y)))
            .collect();
        Frame {
            monitor: MonitorId(1),
            bounds: Rect::new(100, 50, 100 + WIDTH as i32, 50 + VIEW as i32),
            width: WIDTH as u32,
            height: VIEW as u32,
            pixels,
        }
    }

    fn assert_page(image: &Frame, page: &Page, rows: Range<usize>, columns: Range<usize>) {
        for y in rows {
            for x in columns.clone() {
                assert_eq!(
                    image.pixel(x as u32, y as u32),
                    Some(page.pixel(x, y)),
                    "at {x}, {y}"
                );
            }
        }
    }

    #[test]
    fn a_page_comes_out_whole_whatever_the_steps() {
        let page = Page { height: 1300 };
        let plain = |_: usize, _: usize| None;
        let mut stitcher = Stitcher::new(view(&page, 0, plain));
        assert!(!stitcher.has_grown());
        let mut last = 0;
        for offset in [7, 100, 333, 580, 900] {
            assert_eq!(
                stitcher.push(view(&page, offset, plain), None),
                Step::Moved((offset - last) as i32)
            );
            last = offset;
        }
        assert_eq!(stitcher.push(view(&page, 900, plain), None), Step::Still);
        assert_eq!(stitcher.height(), 1300);
        let tail = stitcher.tail(50);
        assert_eq!((tail.width, tail.height), (640, 50));
        let image = stitcher.finish();
        assert_eq!((image.width, image.height), (640, 1300));
        assert_eq!(image.bounds, Rect::new(100, 50, 740, 1350));
        assert_page(&image, &page, 0..1300, 0..WIDTH);
    }

    #[test]
    fn scrolling_back_adds_nothing_twice() {
        let page = Page { height: 1000 };
        let plain = |_: usize, _: usize| None;
        let mut stitcher = Stitcher::new(view(&page, 100, plain));
        assert_eq!(
            stitcher.push(view(&page, 300, plain), None),
            Step::Moved(200)
        );
        assert_eq!(
            stitcher.push(view(&page, 50, plain), None),
            Step::Moved(-250)
        );
        assert_eq!(
            stitcher.push(view(&page, 350, plain), None),
            Step::Moved(300)
        );
        let image = stitcher.finish();
        assert_eq!(image.height, 650);
        for y in [0, 199, 400, 649] {
            assert_eq!(image.pixel(333, y), Some(page.pixel(333, 100 + y as usize)));
        }
    }

    #[test]
    fn headers_footers_menus_and_the_scroll_bar_are_not_repeated() {
        let page = Page { height: 1500 };
        let header = [200, 80, 40, 255];
        let footer = [40, 80, 200, 255];
        let menu = [90, 90, 90, 255];
        let over = |offset: usize| {
            move |x: usize, y: usize| {
                if y < 40 {
                    return Some(if x % 18 < 9 { header } else { menu });
                }
                if y >= VIEW - 30 {
                    return Some(if x % 14 < 7 { footer } else { menu });
                }
                if x >= WIDTH - 14 {
                    let thumb = 40 + offset / 5;
                    let on_thumb = (thumb..thumb + 90).contains(&y) && x >= WIDTH - 10;
                    return Some(if on_thumb { menu } else { [230, 230, 230, 255] });
                }
                (x < 150).then_some(if y % 30 < 10 && x < 90 {
                    menu
                } else {
                    [240, 240, 240, 255]
                })
            }
        };
        let mut stitcher = Stitcher::new(view(&page, 0, over(0)));
        for offset in [60, 260, 470, 700] {
            let step = stitcher.push(view(&page, offset, over(offset)), None);
            assert!(matches!(step, Step::Moved(_)), "{step:?} at {offset}");
        }
        let image = stitcher.finish();
        assert_eq!(image.height as usize, 700 + VIEW);
        assert_eq!(
            image.width as usize,
            WIDTH - 14,
            "the scroll bar is cut off"
        );
        let end = 700 + VIEW - 30;
        assert_page(&image, &page, 40..end, 200..560);
        for y in 0..image.height as usize {
            let pixel = image.pixel(0, y as u32).unwrap();
            assert_eq!(pixel == header, y < 40, "header at {y}");
            assert_eq!(pixel == footer, y >= end, "footer at {y}");
            if (VIEW - 30..end).contains(&y) {
                assert_eq!(pixel, [240, 240, 240, 255], "menu again at {y}");
            }
        }
    }

    #[test]
    fn a_button_floating_near_the_scroll_bar_stays_only_at_the_end() {
        let page = Page { height: 1500 };
        let blue = [255, 100, 20, 255];
        let over = |offset: usize| {
            move |x: usize, y: usize| {
                let thumb = offset / 4..offset / 4 + 80;
                if x >= WIDTH - 15 {
                    let on_thumb = (WIDTH - 11..WIDTH - 4).contains(&x) && thumb.contains(&y);
                    return Some([if on_thumb { 160 } else { 40 }; 4]);
                }
                ((556..612).contains(&x) && (320..375).contains(&y)).then_some(blue)
            }
        };
        let mut stitcher = Stitcher::new(view(&page, 0, over(0)));
        for offset in [90, 300, 510, 690, 720] {
            let step = stitcher.push(view(&page, offset, over(offset)), None);
            assert!(matches!(step, Step::Moved(_)), "{step:?}");
        }
        let image = stitcher.finish();
        assert_eq!(image.width as usize, WIDTH - 15);
        assert_page(&image, &page, 0..720 + 320, 0..WIDTH - 15);
        for y in 320..375 {
            assert_eq!(image.pixel(580, 720 + y), Some(blue), "button at {y}");
        }
    }

    #[test]
    fn a_shadow_at_the_very_bottom_is_uncovered_over_blank_rows() {
        let page = Page { height: 1500 };
        let over = |x: usize, y: usize| {
            ((580..620).contains(&x) && y >= 384).then_some([225, 225, 225, 255])
        };
        let mut stitcher = Stitcher::new(view(&page, 0, over));
        for offset in [95, 295, 500, 713] {
            let step = stitcher.push(view(&page, offset, over), None);
            assert!(matches!(step, Step::Moved(_)), "{step:?}");
        }
        assert_page(&stitcher.finish(), &page, 0..713 + 384, 0..WIDTH);
    }

    #[test]
    fn a_soft_shadow_over_text_is_uncovered() {
        let page = Page { height: 1500 };
        let shaded = |offset: usize| {
            let page = &page;
            move |x: usize, y: usize| {
                let under = page.pixel(x, offset + y);
                ((500..560).contains(&x) && (340..380).contains(&y)).then_some([
                    under[0] - 20,
                    under[1] - 20,
                    under[2] - 20,
                    255,
                ])
            }
        };
        let mut stitcher = Stitcher::new(view(&page, 0, shaded(0)));
        for offset in [97, 301, 513, 720] {
            let step = stitcher.push(view(&page, offset, shaded(offset)), None);
            assert!(matches!(step, Step::Moved(_)), "{step:?}");
        }
        assert_page(&stitcher.finish(), &page, 0..720 + 340, 0..WIDTH);
    }

    #[test]
    fn a_shadow_that_falls_on_something_colourful_goes_with_its_button() {
        let page = Page { height: 1500 };
        let below = |x: usize, y: usize| {
            if x >= 440 && (400..700).contains(&y) {
                [(x % 200) as u8 + 20, ((y - 400) / 2) as u8 + 60, 90, 255]
            } else {
                page.pixel(x, y)
            }
        };
        let over = |offset: usize| {
            move |x: usize, y: usize| {
                let under = below(x, offset + y);
                Some(if (500..540).contains(&x) && (310..345).contains(&y) {
                    [255, 100, 20, 255]
                } else if (470..570).contains(&x) && (300..390).contains(&y) {
                    [under[0] - 15, under[1] - 15, under[2] - 15, 255]
                } else {
                    under
                })
            }
        };
        let mut stitcher = Stitcher::new(view(&page, 0, over(0)));
        for offset in [100, 300, 500, 710] {
            let step = stitcher.push(view(&page, offset, over(offset)), None);
            assert!(matches!(step, Step::Moved(_)), "{step:?}");
        }
        let image = stitcher.finish();
        for y in 0..710 + 300 {
            for x in 200..WIDTH {
                let pixel = image.pixel(x as u32, y as u32);
                assert_eq!(pixel, Some(below(x, y)), "at {x}, {y}");
            }
        }
    }

    #[test]
    fn identical_rows_are_told_apart_by_the_expected_step() {
        let page = Page { height: 20 };
        let row = |offset: usize| {
            let mut frame = view(&Page { height: 400 }, 0, |_, _| None);
            for (index, pixel) in frame.pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (x, y) = (index % WIDTH, index / WIDTH);
                *pixel = page.pixel(x, (offset + y) % 20);
            }
            frame
        };
        let mut stitcher = Stitcher::new(row(0));
        assert_eq!(stitcher.push(row(105), Some(100)), Step::Moved(105));
        assert_eq!(stitcher.push(row(212), None), Step::Moved(107));
    }

    #[test]
    fn a_blinking_caret_is_not_scrolling_and_a_new_page_is_lost() {
        let page = Page { height: 3000 };
        let plain = |_: usize, _: usize| None;
        let mut stitcher = Stitcher::new(view(&page, 0, plain));
        let caret = |x: usize, y: usize| {
            ((300..302).contains(&x) && (100..118).contains(&y)).then_some([0, 0, 0, 255])
        };
        assert_eq!(stitcher.push(view(&page, 0, caret), None), Step::Still);
        let banner = |x: usize, y: usize| {
            let on = (400..500).contains(&x) && (100..160).contains(&y);
            on.then_some([(x * y % 251) as u8, 9, 9, 255])
        };
        assert_eq!(stitcher.push(view(&page, 0, banner), None), Step::Still);
        assert_eq!(stitcher.push(view(&page, 2000, plain), None), Step::Lost);
        assert!(!stitcher.has_grown());
        assert_eq!(
            stitcher.push(view(&page, 150, plain), None),
            Step::Moved(150)
        );
    }

    #[test]
    fn the_image_stops_growing_at_its_limit() {
        let page = Page { height: 3000 };
        let plain = |_: usize, _: usize| None;
        let mut stitcher = Stitcher::with_limit(view(&page, 0, plain), WIDTH * 700);
        assert_eq!(
            stitcher.push(view(&page, 250, plain), None),
            Step::Moved(250)
        );
        assert_eq!(stitcher.push(view(&page, 500, plain), None), Step::Full);
        assert_eq!(stitcher.finish().height, 650);
    }

    #[test]
    fn a_capture_that_never_scrolled_is_returned_as_it_was() {
        let page = Page { height: 400 };
        let first = view(&page, 0, |_, _| None);
        assert_eq!(Stitcher::new(first.clone()).finish(), first);
        let mut other = Stitcher::new(first.clone());
        let mut narrow = first.crop(Rect::new(100, 50, 300, 450)).unwrap();
        narrow.monitor = MonitorId(2);
        assert_eq!(other.push(narrow, None), Step::Lost);
    }
}
