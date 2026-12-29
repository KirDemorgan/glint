use glint_platform::{Point, Rect, WindowId, WindowInfo, WindowList};

/// A press that never travels this far in either axis is a click, which captures the window
/// under the cursor instead of a region.
pub const CLICK_SLOP: i32 = 4;

/// Regions thinner than this are treated as an accidental drag and discarded.
pub const MIN_REGION: u32 = 2;

/// Modifier keys held while dragging.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DragModifiers {
    /// Constrain the region to a square.
    pub square: bool,
    /// Grow the region symmetrically around the press point.
    pub from_center: bool,
    /// Move the region instead of resizing it.
    pub pan: bool,
}

/// What the user chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Region(Rect),
    Window {
        id: WindowId,
        frame: Rect,
    },
    /// A single pixel, for its color.
    Pixel(Point),
    Cancelled,
}

/// What the overlay should show right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Highlight {
    None,
    /// The window under the pointer; clicking captures it.
    Window(Rect),
    /// A region being dragged out.
    Region(Rect),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Hovering,
    Pressed {
        origin: Point,
        last: Point,
        region: Rect,
        /// Area the drag is confined to: the monitor it started on.
        limit: Rect,
        dragged: bool,
    },
}

/// Pointer interaction for one capture: hover picks a window, a drag picks a region.
#[derive(Debug, Clone)]
pub struct SelectionSession {
    windows: WindowList,
    monitors: Vec<Rect>,
    pointer: Option<Point>,
    phase: Phase,
}

impl SelectionSession {
    #[must_use]
    pub fn new(windows: WindowList, monitors: Vec<Rect>) -> Self {
        Self {
            windows,
            monitors,
            pointer: None,
            phase: Phase::Hovering,
        }
    }

    #[must_use]
    pub fn pointer(&self) -> Option<Point> {
        self.pointer
    }

    #[must_use]
    pub fn is_dragging(&self) -> bool {
        matches!(self.phase, Phase::Pressed { dragged: true, .. })
    }

    #[must_use]
    pub fn highlight(&self) -> Highlight {
        match self.phase {
            Phase::Pressed {
                region,
                dragged: true,
                ..
            } if !region.is_empty() => Highlight::Region(region),
            Phase::Pressed { dragged: true, .. } => Highlight::None,
            Phase::Hovering | Phase::Pressed { .. } => self
                .hovered_window()
                .map_or(Highlight::None, |window| Highlight::Window(window.frame)),
        }
    }

    pub fn pointer_moved(&mut self, point: Point, modifiers: DragModifiers) {
        self.pointer = Some(point);
        let Phase::Pressed {
            origin,
            last,
            region,
            limit,
            dragged,
        } = self.phase
        else {
            return;
        };
        let dragged = dragged || !within_click_slop(origin, point);
        let (origin, region) = if !dragged {
            (origin, region)
        } else if modifiers.pan && !region.is_empty() {
            let (dx, dy) = (point.x - last.x, point.y - last.y);
            let moved = keep_inside(region.translated(dx, dy), limit);
            let (dx, dy) = (moved.left - region.left, moved.top - region.top);
            (Point::new(origin.x + dx, origin.y + dy), moved)
        } else {
            let region = drag_region(origin, point, modifiers);
            (origin, region.intersection(limit).unwrap_or_default())
        };
        self.phase = Phase::Pressed {
            origin,
            last: point,
            region,
            limit,
            dragged,
        };
    }

    pub fn pointer_pressed(&mut self, point: Point) {
        self.pointer = Some(point);
        let limit = self
            .monitors
            .iter()
            .copied()
            .find(|monitor| monitor.contains(point))
            .unwrap_or_default();
        self.phase = Phase::Pressed {
            origin: point,
            last: point,
            region: Rect::default(),
            limit,
            dragged: false,
        };
    }

    /// Ends the press. Returns the outcome when it picked something; an empty click or a
    /// too-small region returns to hovering.
    pub fn pointer_released(&mut self, point: Point, modifiers: DragModifiers) -> Option<Outcome> {
        self.pointer_moved(point, modifiers);
        let Phase::Pressed {
            region, dragged, ..
        } = std::mem::replace(&mut self.phase, Phase::Hovering)
        else {
            return None;
        };
        if !dragged {
            return self.hovered_window().map(|window| Outcome::Window {
                id: window.id,
                frame: window.frame,
            });
        }
        (region.width() >= MIN_REGION && region.height() >= MIN_REGION)
            .then_some(Outcome::Region(region))
    }

    /// Confirms with the keyboard: the region being dragged, else the hovered window.
    #[must_use]
    pub fn confirm(&self) -> Option<Outcome> {
        match self.highlight() {
            Highlight::Region(region) => Some(Outcome::Region(region)),
            Highlight::Window(frame) => self.hovered_window().map(|window| Outcome::Window {
                id: window.id,
                frame,
            }),
            Highlight::None => None,
        }
    }

    fn hovered_window(&self) -> Option<&WindowInfo> {
        self.windows.topmost_at(self.pointer?)
    }
}

fn within_click_slop(origin: Point, point: Point) -> bool {
    (point.x - origin.x).abs() < CLICK_SLOP && (point.y - origin.y).abs() < CLICK_SLOP
}

/// The rectangle spanned by a drag, with the end point's pixel included.
fn drag_region(origin: Point, current: Point, modifiers: DragModifiers) -> Rect {
    let (mut dx, mut dy) = (current.x - origin.x, current.y - origin.y);
    if modifiers.square {
        let side = dx.abs().max(dy.abs());
        dx = if dx < 0 { -side } else { side };
        dy = if dy < 0 { -side } else { side };
    }
    if modifiers.from_center {
        let (rx, ry) = (dx.abs(), dy.abs());
        return Rect::new(origin.x - rx, origin.y - ry, origin.x + rx, origin.y + ry);
    }
    Rect::from_corners(origin, Point::new(origin.x + dx, origin.y + dy))
}

/// Moves `rect` the least distance needed to lie inside `limit`.
fn keep_inside(rect: Rect, limit: Rect) -> Rect {
    let dx = (limit.left - rect.left).max(0) - (rect.right - limit.right).max(0);
    let dy = (limit.top - rect.top).max(0) - (rect.bottom - limit.bottom).max(0);
    rect.translated(dx, dy)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITOR: Rect = Rect::new(0, 0, 1920, 1080);
    const LEFT_MONITOR: Rect = Rect::new(-1920, 0, 0, 1080);

    fn window(id: isize, frame: Rect) -> WindowInfo {
        WindowInfo {
            id: WindowId(id),
            title: String::new(),
            class_name: String::new(),
            process_id: 1,
            frame,
        }
    }

    fn session() -> SelectionSession {
        SelectionSession::new(
            WindowList::new(vec![
                window(1, Rect::new(100, 100, 500, 400)),
                window(2, Rect::new(0, 0, 1920, 1040)),
            ]),
            vec![MONITOR, LEFT_MONITOR],
        )
    }

    fn plain() -> DragModifiers {
        DragModifiers::default()
    }

    fn drag(session: &mut SelectionSession, from: Point, to: Point, modifiers: DragModifiers) {
        session.pointer_pressed(from);
        session.pointer_moved(to, modifiers);
    }

    #[test]
    fn hovering_highlights_the_topmost_window_under_the_pointer() {
        let mut s = session();
        assert_eq!(s.highlight(), Highlight::None);
        s.pointer_moved(Point::new(200, 200), plain());
        assert_eq!(
            s.highlight(),
            Highlight::Window(Rect::new(100, 100, 500, 400))
        );
        s.pointer_moved(Point::new(1000, 200), plain());
        assert_eq!(
            s.highlight(),
            Highlight::Window(Rect::new(0, 0, 1920, 1040))
        );
        s.pointer_moved(Point::new(1000, 1060), plain());
        assert_eq!(s.highlight(), Highlight::None);
        assert_eq!(s.pointer(), Some(Point::new(1000, 1060)));
    }

    #[test]
    fn a_click_captures_the_hovered_window() {
        let mut s = session();
        s.pointer_pressed(Point::new(200, 200));
        s.pointer_moved(Point::new(203, 197), plain());
        assert!(!s.is_dragging());
        assert_eq!(
            s.highlight(),
            Highlight::Window(Rect::new(100, 100, 500, 400))
        );
        assert_eq!(
            s.pointer_released(Point::new(202, 198), plain()),
            Some(Outcome::Window {
                id: WindowId(1),
                frame: Rect::new(100, 100, 500, 400)
            })
        );
    }

    #[test]
    fn a_click_on_bare_desktop_picks_nothing_and_keeps_hovering() {
        let mut s = session();
        s.pointer_pressed(Point::new(1000, 1060));
        assert_eq!(s.pointer_released(Point::new(1000, 1060), plain()), None);
        assert_eq!(s.highlight(), Highlight::None);
    }

    #[test]
    fn dragging_past_the_slop_selects_a_region_instead() {
        let mut s = session();
        drag(&mut s, Point::new(200, 200), Point::new(204, 203), plain());
        assert!(s.is_dragging());
        assert_eq!(
            s.highlight(),
            Highlight::Region(Rect::new(200, 200, 204, 203))
        );
        assert_eq!(
            s.pointer_released(Point::new(260, 150), plain()),
            Some(Outcome::Region(Rect::new(200, 150, 260, 200)))
        );
        assert!(!s.is_dragging());
    }

    #[test]
    fn a_region_stays_on_the_monitor_where_the_drag_began() {
        let mut s = session();
        drag(
            &mut s,
            Point::new(-100, 500),
            Point::new(300, 1500),
            plain(),
        );
        assert_eq!(
            s.highlight(),
            Highlight::Region(Rect::new(-100, 500, 0, 1080))
        );
    }

    #[test]
    fn a_hairline_region_is_discarded() {
        let mut s = session();
        drag(&mut s, Point::new(200, 200), Point::new(300, 201), plain());
        assert_eq!(s.pointer_released(Point::new(300, 201), plain()), None);
        drag(&mut s, Point::new(200, 200), Point::new(200, 300), plain());
        assert_eq!(s.highlight(), Highlight::None);
    }

    #[test]
    fn square_modifier_uses_the_longer_side_in_the_drag_direction() {
        let square = DragModifiers {
            square: true,
            ..plain()
        };
        let mut s = session();
        drag(&mut s, Point::new(500, 500), Point::new(400, 560), square);
        assert_eq!(
            s.highlight(),
            Highlight::Region(Rect::new(400, 500, 500, 600))
        );
        drag(&mut s, Point::new(500, 500), Point::new(500, 440), square);
        assert_eq!(
            s.highlight(),
            Highlight::Region(Rect::new(500, 440, 560, 500))
        );
    }

    #[test]
    fn from_center_modifier_grows_both_ways() {
        let modifiers = DragModifiers {
            from_center: true,
            ..plain()
        };
        let mut s = session();
        drag(
            &mut s,
            Point::new(500, 500),
            Point::new(530, 480),
            modifiers,
        );
        assert_eq!(
            s.highlight(),
            Highlight::Region(Rect::new(470, 480, 530, 520))
        );
    }

    #[test]
    fn pan_moves_the_region_without_resizing_and_stops_at_the_monitor_edge() {
        let pan = DragModifiers {
            pan: true,
            ..plain()
        };
        let mut s = session();
        drag(&mut s, Point::new(100, 100), Point::new(300, 200), plain());
        s.pointer_moved(Point::new(350, 260), pan);
        assert_eq!(
            s.highlight(),
            Highlight::Region(Rect::new(150, 160, 350, 260))
        );
        s.pointer_moved(Point::new(-500, 260), pan);
        assert_eq!(
            s.highlight(),
            Highlight::Region(Rect::new(0, 160, 200, 260))
        );
        s.pointer_moved(Point::new(400, 300), plain());
        assert_eq!(
            s.highlight(),
            Highlight::Region(Rect::new(0, 160, 400, 300))
        );
    }

    #[test]
    fn keyboard_confirm_takes_the_region_or_the_hovered_window() {
        let mut s = session();
        assert_eq!(s.confirm(), None);
        s.pointer_moved(Point::new(200, 200), plain());
        assert_eq!(
            s.confirm(),
            Some(Outcome::Window {
                id: WindowId(1),
                frame: Rect::new(100, 100, 500, 400)
            })
        );
        drag(&mut s, Point::new(10, 10), Point::new(50, 60), plain());
        assert_eq!(
            s.confirm(),
            Some(Outcome::Region(Rect::new(10, 10, 50, 60)))
        );
    }

    #[test]
    fn release_without_press_is_ignored() {
        let mut s = session();
        assert_eq!(s.pointer_released(Point::new(200, 200), plain()), None);
    }

    #[test]
    fn press_outside_every_monitor_selects_nothing() {
        let mut s = session();
        drag(
            &mut s,
            Point::new(5000, 5000),
            Point::new(5100, 5100),
            plain(),
        );
        assert_eq!(s.highlight(), Highlight::None);
    }
}
