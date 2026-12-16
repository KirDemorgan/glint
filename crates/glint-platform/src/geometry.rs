use windows::Win32::Foundation::RECT;

/// A point in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    #[must_use]
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

/// A size in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl Size {
    #[must_use]
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }
}

/// An axis-aligned rectangle in physical pixels with an exclusive right and bottom edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    #[must_use]
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    #[must_use]
    pub const fn from_origin_size(origin: Point, size: Size) -> Self {
        Self {
            left: origin.x,
            top: origin.y,
            right: origin.x + size.width as i32,
            bottom: origin.y + size.height as i32,
        }
    }

    /// Normalized rectangle spanned by two corner points, in any order.
    #[must_use]
    pub fn from_corners(a: Point, b: Point) -> Self {
        Self {
            left: a.x.min(b.x),
            top: a.y.min(b.y),
            right: a.x.max(b.x),
            bottom: a.y.max(b.y),
        }
    }

    #[must_use]
    pub const fn origin(self) -> Point {
        Point::new(self.left, self.top)
    }

    #[must_use]
    pub const fn width(self) -> u32 {
        if self.right > self.left {
            (self.right - self.left) as u32
        } else {
            0
        }
    }

    #[must_use]
    pub const fn height(self) -> u32 {
        if self.bottom > self.top {
            (self.bottom - self.top) as u32
        } else {
            0
        }
    }

    #[must_use]
    pub const fn size(self) -> Size {
        Size::new(self.width(), self.height())
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.width() == 0 || self.height() == 0
    }

    #[must_use]
    pub const fn contains(self, point: Point) -> bool {
        point.x >= self.left && point.x < self.right && point.y >= self.top && point.y < self.bottom
    }

    #[must_use]
    pub fn intersection(self, other: Self) -> Option<Self> {
        let rect = Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        };
        (!rect.is_empty()).then_some(rect)
    }

    #[must_use]
    pub fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    /// The same rectangle expressed relative to `origin`.
    #[must_use]
    pub const fn relative_to(self, origin: Point) -> Self {
        Self {
            left: self.left - origin.x,
            top: self.top - origin.y,
            right: self.right - origin.x,
            bottom: self.bottom - origin.y,
        }
    }

    #[must_use]
    pub const fn translated(self, dx: i32, dy: i32) -> Self {
        Self {
            left: self.left + dx,
            top: self.top + dy,
            right: self.right + dx,
            bottom: self.bottom + dy,
        }
    }
}

impl From<RECT> for Rect {
    fn from(rect: RECT) -> Self {
        Self::new(rect.left, rect.top, rect.right, rect.bottom)
    }
}

impl From<Rect> for RECT {
    fn from(rect: Rect) -> Self {
        Self {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_are_normalized_in_any_order() {
        let rect = Rect::from_corners(Point::new(30, -5), Point::new(-10, 20));
        assert_eq!(rect, Rect::new(-10, -5, 30, 20));
        assert_eq!(rect.size(), Size::new(40, 25));
    }

    #[test]
    fn right_and_bottom_edges_are_exclusive() {
        let rect = Rect::new(0, 0, 10, 10);
        assert!(rect.contains(Point::new(9, 9)));
        assert!(!rect.contains(Point::new(10, 5)));
        assert!(!rect.contains(Point::new(5, 10)));
    }

    #[test]
    fn intersection_of_touching_rects_is_none() {
        let left = Rect::new(0, 0, 1920, 1080);
        let right = Rect::new(1920, 0, 4480, 1440);
        assert_eq!(left.intersection(right), None);
    }

    #[test]
    fn monitor_left_of_primary_has_negative_coordinates() {
        let secondary = Rect::new(-2560, -200, 0, 1240);
        let selection = Rect::new(-100, 100, 300, 400);
        let local = selection
            .intersection(secondary)
            .unwrap()
            .relative_to(secondary.origin());
        assert_eq!(local, Rect::new(2460, 300, 2560, 600));
    }

    #[test]
    fn inverted_rect_reports_zero_size() {
        let rect = Rect::new(10, 10, 5, 20);
        assert_eq!(rect.width(), 0);
        assert!(rect.is_empty());
    }

    #[test]
    fn union_spans_both_monitors() {
        let primary = Rect::new(0, 0, 1920, 1080);
        let secondary = Rect::new(-2560, -200, 0, 1240);
        assert_eq!(primary.union(secondary), Rect::new(-2560, -200, 1920, 1240));
    }

    #[test]
    fn origin_and_size_round_trip() {
        let rect = Rect::from_origin_size(Point::new(-1920, 363), Size::new(1920, 1080));
        assert_eq!(rect, Rect::new(-1920, 363, 0, 1443));
        assert_eq!(rect.origin(), Point::new(-1920, 363));
        assert_eq!(rect.size(), Size::new(1920, 1080));
        assert!(!rect.size().is_empty());
        assert!(Size::new(0, 10).is_empty());
    }

    #[test]
    fn translation_moves_every_edge() {
        assert_eq!(
            Rect::new(0, 0, 10, 20).translated(-5, 7),
            Rect::new(-5, 7, 5, 27)
        );
    }

    #[test]
    fn converts_to_and_from_win32_rect() {
        let rect = Rect::new(-1, 2, 300, 400);
        let win32: RECT = rect.into();
        assert_eq!(
            (win32.left, win32.top, win32.right, win32.bottom),
            (-1, 2, 300, 400)
        );
        assert_eq!(Rect::from(win32), rect);
    }
}
