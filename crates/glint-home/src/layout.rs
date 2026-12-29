use vello::kurbo::{Point, Rect};

/// Logical width of the window's content.
pub const WIDTH: f64 = 480.0;
pub(crate) const PADDING: f64 = 20.0;
const HERO_HEIGHT: f64 = 84.0;
const SECTION_GAP: f64 = 22.0;
const LABEL_HEIGHT: f64 = 22.0;
pub(crate) const RECENT_HEIGHT: f64 = 92.0;
pub(crate) const RECENT_GAP: f64 = 10.0;
const ROW_HEIGHT: f64 = 40.0;
const SWITCH: (f64, f64) = (38.0, 22.0);
const FIELD: (f64, f64) = (148.0, 28.0);
const BUTTON: (f64, f64) = (92.0, 28.0);
const UPDATE: (f64, f64) = (150.0, 26.0);
const ALL_SHOTS: (f64, f64) = (112.0, 24.0);

/// How many recent screenshots the window shows.
pub const RECENT_COUNT: usize = 3;

/// A preference with an on/off switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Switch {
    Autostart,
    Clipboard,
    Save,
    Preview,
    Flash,
    Sound,
    Updates,
}

/// One row of the settings group, top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Row {
    Hotkey,
    Switch(Switch),
    Folder,
}

impl Row {
    pub const ALL: [Self; 9] = [
        Self::Hotkey,
        Self::Switch(Switch::Autostart),
        Self::Switch(Switch::Clipboard),
        Self::Switch(Switch::Save),
        Self::Switch(Switch::Preview),
        Self::Switch(Switch::Flash),
        Self::Switch(Switch::Sound),
        Self::Switch(Switch::Updates),
        Self::Folder,
    ];
}

/// Something in the window that reacts to a click.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Control {
    Capture,
    Recent(usize),
    /// Opens the page with every screenshot.
    AllShots,
    /// A screenshot on that page.
    Shot(usize),
    /// Leaves that page.
    Back,
    /// The button that installs a newer version, while there is one.
    Update,
    /// The row's control on the right: hotkey field, switch or folder button.
    Row(Row),
}

/// Where everything sits, in window pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub scale: f64,
    pub size: (f64, f64),
    pub hero: Rect,
    pub recent_label: Point,
    pub recents: [Rect; RECENT_COUNT],
    pub all_shots: Rect,
    pub settings_label: Point,
    pub update: Rect,
    pub group: Rect,
    /// Each row's band and the control at its right end.
    pub rows: Vec<(Row, Rect, Rect)>,
}

impl Layout {
    #[must_use]
    pub fn new(scale: f64) -> Self {
        let s = scale;
        let inner = (WIDTH - PADDING * 2.0) * s;
        let left = PADDING * s;
        let mut y = PADDING * s;
        let hero = Rect::new(left, y, left + inner, y + HERO_HEIGHT * s);
        y = hero.y1 + SECTION_GAP * s;
        let recent_label = Point::new(left, y);
        let all_shots = Rect::new(
            left + inner - ALL_SHOTS.0 * s,
            y - 5.0 * s,
            left + inner,
            y + (ALL_SHOTS.1 - 5.0) * s,
        );
        y += LABEL_HEIGHT * s;
        let slot = (inner - RECENT_GAP * s * (RECENT_COUNT as f64 - 1.0)) / RECENT_COUNT as f64;
        let recents = std::array::from_fn(|index| {
            let x = left + index as f64 * (slot + RECENT_GAP * s);
            Rect::new(x, y, x + slot, y + RECENT_HEIGHT * s)
        });
        y += RECENT_HEIGHT * s + SECTION_GAP * s;
        let settings_label = Point::new(left, y);
        let update = Rect::new(
            left + inner - UPDATE.0 * s,
            y - 11.0 * s,
            left + inner,
            y + (UPDATE.1 - 11.0) * s,
        );
        y += LABEL_HEIGHT * s;
        let group_top = y;
        let right = left + inner - 14.0 * s;
        let rows = Row::ALL
            .iter()
            .map(|row| {
                let band = Rect::new(left, y, left + inner, y + ROW_HEIGHT * s);
                let (width, height) = match row {
                    Row::Hotkey => FIELD,
                    Row::Switch(_) => SWITCH,
                    Row::Folder => BUTTON,
                };
                let top = band.center().y - height * s / 2.0;
                let control = Rect::new(right - width * s, top, right, top + height * s);
                y = band.y1;
                (*row, band, control)
            })
            .collect();
        let group = Rect::new(left, group_top, left + inner, y);
        Self {
            scale,
            size: (WIDTH * s, y + PADDING * s),
            hero,
            recent_label,
            recents,
            all_shots,
            settings_label,
            update,
            group,
            rows,
        }
    }

    /// The control under `point`; recents and the way to all of them only count when there are
    /// screenshots, and the update button only when `has_update`.
    #[must_use]
    pub fn hit(&self, point: Point, recent_count: usize, has_update: bool) -> Option<Control> {
        if has_update && self.update.contains(point) {
            return Some(Control::Update);
        }
        if self.hero.contains(point) {
            return Some(Control::Capture);
        }
        if self.all_shots.contains(point) {
            return (recent_count > 0).then_some(Control::AllShots);
        }
        if let Some(index) = self.recents.iter().position(|rect| rect.contains(point)) {
            return (index < recent_count).then_some(Control::Recent(index));
        }
        self.rows
            .iter()
            .find(|(row, band, control)| {
                let whole_row = matches!(row, Row::Switch(_));
                if whole_row {
                    band.contains(point)
                } else {
                    control.contains(point)
                }
            })
            .map(|(row, ..)| Control::Row(*row))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sections_stack_from_the_top_and_size_the_window() {
        let layout = Layout::new(1.0);
        assert_eq!(layout.hero, Rect::new(20.0, 20.0, 460.0, 104.0));
        assert!(layout.recents[0].y0 > layout.recent_label.y);
        assert!(layout.group.y0 > layout.recents[0].y1);
        assert_eq!(layout.rows.len(), 9);
        assert_eq!(layout.size.1, layout.group.y1 + 20.0);
        assert!(
            (layout.recents[2].x1 - 460.0).abs() < 1e-9,
            "recents fill the width"
        );
    }

    #[test]
    fn controls_sit_at_the_right_end_of_their_rows() {
        let layout = Layout::new(1.5);
        for (row, band, control) in &layout.rows {
            assert!(band.contains(control.center()), "{row:?}");
            assert!((control.center().y - band.center().y).abs() < 1e-9);
            assert!((band.x1 - control.x1 - 21.0).abs() < 1e-9);
        }
    }

    #[test]
    fn clicks_find_the_hero_recents_and_rows() {
        let layout = Layout::new(1.0);
        assert_eq!(
            layout.hit(layout.hero.center(), 0, false),
            Some(Control::Capture)
        );
        assert_eq!(
            layout.hit(layout.recents[1].center(), 3, false),
            Some(Control::Recent(1))
        );
        assert_eq!(
            layout.hit(layout.recents[1].center(), 1, false),
            None,
            "an empty slot"
        );
        let (_, flash_band, _) = layout.rows[5];
        assert_eq!(
            layout.hit(
                Point::new(flash_band.x0 + 30.0, flash_band.center().y),
                0,
                false
            ),
            Some(Control::Row(Row::Switch(Switch::Flash))),
            "a switch row toggles anywhere along it"
        );
        let (_, hotkey_band, hotkey_field) = layout.rows[0];
        assert_eq!(
            layout.hit(
                Point::new(hotkey_band.x0 + 30.0, hotkey_band.center().y),
                0,
                false
            ),
            None
        );
        assert_eq!(
            layout.hit(hotkey_field.center(), 0, false),
            Some(Control::Row(Row::Hotkey))
        );
        assert_eq!(
            layout.hit(layout.update.center(), 0, true),
            Some(Control::Update)
        );
        assert_eq!(layout.hit(layout.update.center(), 0, false), None);
        assert!(layout.update.y0 > layout.recents[0].y1 && layout.update.y1 < layout.group.y0);
        let all = layout.all_shots.center();
        assert_eq!(layout.hit(all, 1, false), Some(Control::AllShots));
        assert_eq!(layout.hit(all, 0, false), None, "nothing to list");
        assert!(layout.all_shots.y1 < layout.recents[0].y0);
        assert_eq!(layout.hit(Point::new(1.0, 1.0), 0, false), None);
    }
}
