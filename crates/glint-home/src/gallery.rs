//! Where every screenshot sits on the page that lists them all.

use std::ops::Range;

use vello::kurbo::{Point, Rect, Vec2};

use crate::layout::{PADDING, RECENT_GAP, RECENT_HEIGHT, WIDTH};
use crate::recent::Shot;

const HEADER_HEIGHT: f64 = 56.0;
const BACK_SIZE: f64 = 32.0;
const DAY_HEIGHT: f64 = 30.0;
const DAY_GAP: f64 = 14.0;
const COLUMNS: usize = 3;
const BAR_WIDTH: f64 = 4.0;
const SHORTEST_THUMB: f64 = 28.0;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Heading {
    pub(crate) day: String,
    pub(crate) origin: Point,
}

/// The scrolled list. Its own coordinates start at the top of the first day; [`Self::offset`]
/// takes them to the window.
#[derive(Debug, Clone)]
pub(crate) struct Gallery {
    pub(crate) scale: f64,
    pub(crate) back: Rect,
    pub(crate) header: Rect,
    /// The part of the window the list scrolls in.
    pub(crate) view: Rect,
    pub(crate) shots: Vec<Shot>,
    pub(crate) headings: Vec<Heading>,
    cells: Vec<Rect>,
    height: f64,
    scroll: f64,
}

impl Gallery {
    /// Lays out `shots`, newest first, each with the name of its day.
    pub(crate) fn new(shots: Vec<(Shot, String)>, scale: f64, size: (f64, f64)) -> Self {
        let s = scale;
        let (left, gap) = (PADDING * s, RECENT_GAP * s);
        let inner = (WIDTH - PADDING * 2.0) * s;
        let width = (inner - gap * (COLUMNS as f64 - 1.0)) / COLUMNS as f64;
        let height = RECENT_HEIGHT * s;
        let mut headings: Vec<Heading> = Vec::new();
        let mut cells = Vec::with_capacity(shots.len());
        let (mut top, mut column) = (0.0, 0);
        for (_, day) in &shots {
            if headings.last().is_none_or(|heading| heading.day != *day) {
                if !headings.is_empty() {
                    top += height + DAY_GAP * s;
                }
                headings.push(Heading {
                    day: day.clone(),
                    origin: Point::new(left, top),
                });
                top += DAY_HEIGHT * s;
                column = 0;
            } else if column == COLUMNS {
                top += height + gap;
                column = 0;
            }
            let x = left + column as f64 * (width + gap);
            cells.push(Rect::new(x, top, x + width, top + height));
            column += 1;
        }
        let header = Rect::new(0.0, 0.0, size.0, HEADER_HEIGHT * s);
        let back = Rect::from_center_size(
            (left + BACK_SIZE * s / 2.0, header.center().y),
            (BACK_SIZE * s, BACK_SIZE * s),
        );
        Self {
            scale,
            back,
            header,
            view: Rect::new(0.0, header.y1, size.0, size.1),
            shots: shots.into_iter().map(|(shot, _)| shot).collect(),
            headings,
            height: cells.last().map_or(0.0, |cell| cell.y1 + PADDING * s),
            cells,
            scroll: 0.0,
        }
    }

    pub(crate) fn offset(&self) -> Vec2 {
        Vec2::new(0.0, (self.view.y0 - self.scroll).round())
    }

    fn most(&self) -> f64 {
        (self.height - self.view.height()).max(0.0)
    }

    /// Scrolls down by `distance` pixels; returns whether anything moved.
    pub(crate) fn scroll_by(&mut self, distance: f64) -> bool {
        let before = self.scroll;
        self.scroll = (self.scroll + distance).clamp(0.0, self.most());
        self.scroll.to_bits() != before.to_bits()
    }

    pub(crate) fn scroll(&self) -> f64 {
        self.scroll
    }

    /// The screenshots at least partly in sight.
    pub(crate) fn visible(&self) -> Range<usize> {
        let (top, bottom) = (self.scroll, self.scroll + self.view.height());
        let start = self.cells.partition_point(|cell| cell.y1 <= top);
        let end = self.cells.partition_point(|cell| cell.y0 < bottom);
        start..end.max(start)
    }

    /// The screenshots to load: those in sight, then as many again below and above.
    pub(crate) fn wanted(&self) -> Vec<Shot> {
        let visible = self.visible();
        let count = visible.len();
        let below = visible.end..(visible.end + count).min(self.shots.len());
        let above = visible.start.saturating_sub(count)..visible.start;
        [visible, below, above]
            .into_iter()
            .flat_map(|range| self.shots[range].iter().cloned())
            .collect()
    }

    /// The place of a screenshot in the window.
    pub(crate) fn cell(&self, index: usize) -> Rect {
        self.cells[index] + self.offset()
    }

    pub(crate) fn hit(&self, point: Point) -> Option<usize> {
        if !self.view.contains(point) {
            return None;
        }
        self.visible()
            .find(|&index| self.cell(index).contains(point))
    }

    /// The handle that shows how far the list is scrolled, when it does not fit.
    pub(crate) fn thumb(&self) -> Option<Rect> {
        let most = self.most();
        if most <= 0.0 {
            return None;
        }
        let track = self.view.height();
        let length = (track * track / self.height).max(SHORTEST_THUMB * self.scale);
        let top = self.view.y0 + (track - length) * self.scroll / most;
        let right = self.view.x1 - 4.0 * self.scale;
        Some(Rect::new(
            right - BAR_WIDTH * self.scale,
            top,
            right,
            top + length,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::UNIX_EPOCH;

    fn gallery(days: &[(&str, usize)]) -> Gallery {
        let shots = days
            .iter()
            .flat_map(|(day, count)| {
                (0..*count).map(move |at| {
                    let shot = Shot {
                        path: PathBuf::from(format!("{day}{at}")),
                        modified: UNIX_EPOCH,
                        size: 0,
                        in_cloud: false,
                    };
                    (shot, (*day).to_owned())
                })
            })
            .collect();
        Gallery::new(shots, 1.0, (480.0, 456.0))
    }

    #[test]
    fn days_start_on_their_own_rows() {
        let gallery = gallery(&[("a", 4), ("b", 1)]);
        let names: Vec<_> = gallery.headings.iter().map(|h| h.day.as_str()).collect();
        assert_eq!(names, ["a", "b"]);
        assert_eq!(gallery.cells[0].origin(), Point::new(20.0, 30.0));
        assert_eq!(gallery.cells[2].x1, 460.0);
        assert_eq!(gallery.cells[3].origin(), Point::new(20.0, 132.0));
        assert_eq!(gallery.headings[1].origin.y, 132.0 + 92.0 + 14.0);
        assert_eq!(gallery.cells[4].x0, 20.0);
    }

    #[test]
    fn scrolling_stops_at_both_ends() {
        let mut short = gallery(&[("a", 2)]);
        assert!(!short.scroll_by(50.0));
        assert_eq!(short.thumb(), None);

        let mut long = gallery(&[("a", 60)]);
        assert!(!long.scroll_by(-10.0));
        assert!(long.scroll_by(1e9));
        assert_eq!(long.visible().end, 60);
        assert!((long.cell(59).y1 - (456.0 - 20.0)).abs() <= 1.0);
        let thumb = long.thumb().unwrap();
        assert!((thumb.y1 - long.view.y1).abs() < 1e-6);
    }

    #[test]
    fn what_is_in_sight_loads_before_its_surroundings() {
        let mut gallery = gallery(&[("a", 90)]);
        gallery.scroll_by(1000.0);
        let visible = gallery.visible();
        let wanted = gallery.wanted();
        assert_eq!(wanted[..visible.len()], gallery.shots[visible.clone()]);
        assert_eq!(wanted[visible.len()], gallery.shots[visible.end]);
        assert_eq!(wanted.len(), 3 * visible.len());
        gallery.scroll_by(1e9);
        assert_eq!(gallery.wanted().len(), 2 * gallery.visible().len());
    }

    #[test]
    fn clicks_find_what_is_in_sight() {
        let mut gallery = gallery(&[("a", 60)]);
        let place = gallery.cell(4).center();
        assert_eq!(gallery.hit(place), Some(4));
        gallery.scroll_by(102.0);
        assert_eq!(gallery.hit(place), Some(7));
        assert!(gallery.visible().contains(&0), "a strip of it");
        gallery.scroll_by(30.0);
        assert!(!gallery.visible().contains(&0));
        assert_eq!(gallery.hit(Point::new(100.0, 20.0)), None, "the header");
        assert_eq!(self::gallery(&[]).visible(), 0..0);
    }
}
