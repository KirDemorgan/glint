use std::f64::consts::PI;

use glint_render::{FontWeight, TextStyle, Typesetter};
use vello::Scene;
use vello::kurbo::{
    Affine, Arc, BezPath, Cap, Circle, Join, Line, Point, Rect, RoundedRect, Stroke, Vec2,
};
use vello::peniko::{Color, Fill};

use crate::{PALETTE, Tool, WEIGHTS};

const BUTTON: f64 = 36.0;
const SWATCH: f64 = 28.0;
const GAP: f64 = 2.0;
const PADDING: f64 = 4.0;
const DIVIDER: f64 = 13.0;
const RADIUS: f64 = 12.0;
const MARGIN: f64 = 12.0;
const CANVAS_GAP: f64 = 16.0;
const CANVAS_SIDE: f64 = 24.0;

const PLATE: Color = Color::from_rgba8(38, 38, 41, 240);
const PLATE_EDGE: Color = Color::from_rgba8(255, 255, 255, 22);
const SHADOW: Color = Color::from_rgba8(0, 0, 0, 90);
const ICON: Color = Color::from_rgba8(235, 235, 240, 255);
const HOVER: Color = Color::from_rgba8(255, 255, 255, 22);
const DISABLED_ALPHA: f32 = 0.32;

/// A clickable element of the toolbars.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Tool(Tool),
    Color(usize),
    Weight(usize),
    /// Opens the backdrop, padding, corners and shadow panel.
    Beautify,
    Undo,
    Redo,
    Copy,
    Save,
}

/// Which controls are active, for drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent on/off states of separate controls"
)]
pub struct ToolbarState {
    pub tool: Tool,
    pub color: usize,
    pub weight: usize,
    pub can_undo: bool,
    pub can_redo: bool,
    /// The screenshot sits on a backdrop.
    pub beautified: bool,
    /// The presentation panel is open.
    pub styling: bool,
    /// The hide tool covers with a solid fill.
    pub solid_redact: bool,
    pub hovered: Option<Control>,
}

/// Where the tool bar (top) and the style and action bar (bottom) sit, in window pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Toolbar {
    pub scale: f64,
    pub tools: Rect,
    pub actions: Rect,
    pub controls: Vec<(Control, Rect)>,
    pub dividers: Vec<Line>,
    pub canvas: Rect,
}

enum Slot {
    Control(Control, f64),
    Divider,
}

impl Toolbar {
    /// Lays the bars out for a `width` × `height` window at display `scale`.
    #[must_use]
    pub fn layout(width: f64, height: f64, scale: f64) -> Self {
        let s = scale;
        let mut controls = Vec::new();
        let mut dividers = Vec::new();

        let tool_slots: Vec<Slot> = Tool::ALL
            .iter()
            .map(|tool| Slot::Control(Control::Tool(*tool), BUTTON))
            .collect();
        let tools = place_row(
            &tool_slots,
            width / 2.0,
            MARGIN * s,
            s,
            &mut controls,
            &mut dividers,
        );

        let mut action_slots: Vec<Slot> = (0..PALETTE.len())
            .map(|index| Slot::Control(Control::Color(index), SWATCH))
            .collect();
        action_slots.push(Slot::Divider);
        action_slots
            .extend((0..WEIGHTS.len()).map(|index| Slot::Control(Control::Weight(index), BUTTON)));
        action_slots.push(Slot::Divider);
        action_slots.push(Slot::Control(Control::Beautify, BUTTON));
        action_slots.push(Slot::Divider);
        action_slots.extend([Control::Undo, Control::Redo].map(|c| Slot::Control(c, BUTTON)));
        action_slots.push(Slot::Divider);
        action_slots.extend([Control::Copy, Control::Save].map(|c| Slot::Control(c, BUTTON)));
        let bar_height = (BUTTON + PADDING * 2.0) * s;
        let actions = place_row(
            &action_slots,
            width / 2.0,
            height - MARGIN * s - bar_height,
            s,
            &mut controls,
            &mut dividers,
        );

        let canvas = Rect::new(
            CANVAS_SIDE * s,
            tools.y1 + CANVAS_GAP * s,
            (width - CANVAS_SIDE * s).max(CANVAS_SIDE * s + 1.0),
            (actions.y0 - CANVAS_GAP * s).max(tools.y1 + CANVAS_GAP * s + 1.0),
        );
        Self {
            scale,
            tools,
            actions,
            controls,
            dividers,
            canvas,
        }
    }

    /// The control under `point`.
    #[must_use]
    pub fn hit(&self, point: Point) -> Option<Control> {
        self.controls
            .iter()
            .find(|(_, rect)| rect.contains(point))
            .map(|(control, _)| *control)
    }

    /// Whether `point` is on either bar, buttons or not.
    #[must_use]
    pub fn covers(&self, point: Point) -> bool {
        self.tools.contains(point) || self.actions.contains(point)
    }

    pub fn draw(&self, scene: &mut Scene, text: &mut Typesetter, state: ToolbarState) {
        let s = self.scale;
        for bar in [self.tools, self.actions] {
            let shape = RoundedRect::from_rect(bar, RADIUS * s);
            scene.draw_blurred_rounded_rect(
                Affine::translate((0.0, 4.0 * s)),
                bar,
                SHADOW,
                RADIUS * s,
                10.0 * s,
            );
            scene.fill(Fill::NonZero, Affine::IDENTITY, PLATE, None, &shape);
            scene.stroke(&Stroke::new(s), Affine::IDENTITY, PLATE_EDGE, None, &shape);
        }
        for divider in &self.dividers {
            scene.stroke(&Stroke::new(s), Affine::IDENTITY, PLATE_EDGE, None, divider);
        }
        for (control, rect) in &self.controls {
            draw_control(scene, text, *control, *rect, s, state);
        }
    }
}

fn place_row(
    slots: &[Slot],
    center_x: f64,
    top: f64,
    s: f64,
    controls: &mut Vec<(Control, Rect)>,
    dividers: &mut Vec<Line>,
) -> Rect {
    let content: f64 = slots
        .iter()
        .map(|slot| match slot {
            Slot::Control(_, width) => width * s,
            Slot::Divider => DIVIDER * s,
        })
        .sum::<f64>()
        + GAP * s * (slots.len().saturating_sub(1)) as f64;
    let width = content + PADDING * 2.0 * s;
    let height = (BUTTON + PADDING * 2.0) * s;
    let bar = Rect::new(
        (center_x - width / 2.0).round(),
        top.round(),
        (center_x - width / 2.0).round() + width,
        top.round() + height,
    );
    let mut x = bar.x0 + PADDING * s;
    let y = bar.y0 + PADDING * s;
    for slot in slots {
        match slot {
            Slot::Control(control, slot_width) => {
                controls.push((
                    *control,
                    Rect::new(x, y, x + slot_width * s, y + BUTTON * s),
                ));
                x += slot_width * s;
            }
            Slot::Divider => {
                let mid = x + DIVIDER * s / 2.0;
                dividers.push(Line::new((mid, y + 8.0 * s), (mid, y + (BUTTON - 8.0) * s)));
                x += DIVIDER * s;
            }
        }
        x += GAP * s;
    }
    bar
}

fn draw_control(
    scene: &mut Scene,
    text: &mut Typesetter,
    control: Control,
    rect: Rect,
    s: f64,
    state: ToolbarState,
) {
    let selected = match control {
        Control::Tool(tool) => tool == state.tool,
        Control::Weight(index) => index == state.weight,
        Control::Beautify => state.beautified,
        _ => false,
    };
    let enabled = match control {
        Control::Undo => state.can_undo,
        Control::Redo => state.can_redo,
        _ => true,
    };
    let button = RoundedRect::from_rect(rect, 8.0 * s);
    if selected {
        scene.fill(
            Fill::NonZero,
            Affine::IDENTITY,
            glint_render::theme().accent,
            None,
            &button,
        );
    } else if (enabled && state.hovered == Some(control))
        || (control == Control::Beautify && state.styling)
    {
        scene.fill(Fill::NonZero, Affine::IDENTITY, HOVER, None, &button);
    }
    let ink = if enabled {
        ICON
    } else {
        ICON.multiply_alpha(DISABLED_ALPHA)
    };
    let center = rect.center();
    match control {
        Control::Tool(Tool::Pixelate) if state.solid_redact => {
            let block = RoundedRect::from_rect(
                Rect::from_center_size(center, (16.0 * s, 12.0 * s)),
                2.5 * s,
            );
            scene.fill(Fill::NonZero, Affine::IDENTITY, ink, None, &block);
        }
        Control::Tool(tool) => draw_tool_icon(scene, text, tool, center, s, ink),
        Control::Color(index) => {
            let dot = Circle::new(center, 9.0 * s);
            scene.fill(Fill::NonZero, Affine::IDENTITY, PALETTE[index], None, &dot);
            scene.stroke(&Stroke::new(s), Affine::IDENTITY, PLATE_EDGE, None, &dot);
            if index == state.color {
                let ring = Circle::new(center, 12.5 * s);
                scene.stroke(&Stroke::new(2.0 * s), Affine::IDENTITY, ICON, None, &ring);
            }
        }
        Control::Weight(index) => {
            let width = [2.0, 3.5, 6.0][index.min(2)] * s;
            let line = Line::new(
                center - Vec2::new(9.0 * s, 0.0),
                center + Vec2::new(9.0 * s, 0.0),
            );
            scene.stroke(
                &Stroke::new(width).with_caps(Cap::Round),
                Affine::IDENTITY,
                ink,
                None,
                &line,
            );
        }
        Control::Undo | Control::Redo => {
            draw_history_icon(scene, center, s, ink, control == Control::Redo);
        }
        Control::Beautify | Control::Copy | Control::Save => {
            draw_action_icon(scene, control, center, s, ink);
        }
    }
}

fn draw_action_icon(scene: &mut Scene, control: Control, center: Point, s: f64, ink: Color) {
    match control {
        Control::Beautify => {
            let frame = Rect::from_center_size(center, (18.0 * s, 14.0 * s));
            let pen = Stroke::new(1.6 * s);
            scene.stroke(
                &pen,
                Affine::IDENTITY,
                ink,
                None,
                &RoundedRect::from_rect(frame, 3.0 * s),
            );
            let picture = frame.inset(-3.5 * s);
            scene.fill(
                Fill::NonZero,
                Affine::IDENTITY,
                ink,
                None,
                &RoundedRect::from_rect(picture, 1.5 * s),
            );
        }
        Control::Copy => {
            let back = RoundedRect::new(
                center.x - 7.0 * s,
                center.y - 8.0 * s,
                center.x + 4.0 * s,
                center.y + 4.0 * s,
                2.5 * s,
            );
            let front = RoundedRect::new(
                center.x - 3.0 * s,
                center.y - 4.0 * s,
                center.x + 8.0 * s,
                center.y + 8.0 * s,
                2.5 * s,
            );
            let pen = Stroke::new(1.6 * s);
            scene.stroke(&pen, Affine::IDENTITY, ink, None, &back);
            scene.fill(Fill::NonZero, Affine::IDENTITY, PLATE, None, &front);
            scene.stroke(&pen, Affine::IDENTITY, ink, None, &front);
        }
        Control::Save => {
            let pen = Stroke::new(1.7 * s)
                .with_caps(Cap::Round)
                .with_join(Join::Round);
            let mut path = BezPath::new();
            path.move_to(center + Vec2::new(0.0, -8.0 * s));
            path.line_to(center + Vec2::new(0.0, 3.0 * s));
            path.move_to(center + Vec2::new(-4.5 * s, -1.5 * s));
            path.line_to(center + Vec2::new(0.0, 3.0 * s));
            path.line_to(center + Vec2::new(4.5 * s, -1.5 * s));
            path.move_to(center + Vec2::new(-8.0 * s, 3.0 * s));
            path.line_to(center + Vec2::new(-8.0 * s, 8.0 * s));
            path.line_to(center + Vec2::new(8.0 * s, 8.0 * s));
            path.line_to(center + Vec2::new(8.0 * s, 3.0 * s));
            scene.stroke(&pen, Affine::IDENTITY, ink, None, &path);
        }
        _ => {}
    }
}

fn draw_history_icon(scene: &mut Scene, center: Point, s: f64, ink: Color, redo: bool) {
    let flip = if redo { -1.0 } else { 1.0 };
    let at = |x: f64, y: f64| center + Vec2::new(x * s * flip, y * s);
    let mut path = BezPath::new();
    path.move_to(at(-6.0, -3.0));
    path.line_to(at(3.0, -3.0));
    path.quad_to(at(8.0, -3.0), at(8.0, 2.0));
    path.quad_to(at(8.0, 7.0), at(3.0, 7.0));
    path.line_to(at(-2.0, 7.0));
    path.move_to(at(-2.5, -7.0));
    path.line_to(at(-6.5, -3.0));
    path.line_to(at(-2.5, 1.0));
    let pen = Stroke::new(1.7 * s)
        .with_caps(Cap::Round)
        .with_join(Join::Round);
    scene.stroke(&pen, Affine::IDENTITY, ink, None, &path);
}

fn draw_tool_icon(
    scene: &mut Scene,
    text: &mut Typesetter,
    tool: Tool,
    center: Point,
    s: f64,
    ink: Color,
) {
    let at = |x: f64, y: f64| center + Vec2::new(x * s, y * s);
    let pen = Stroke::new(1.7 * s)
        .with_caps(Cap::Round)
        .with_join(Join::Round);
    match tool {
        Tool::Rect => {
            let frame =
                RoundedRect::from_rect(Rect::from_points(at(-8.0, -6.0), at(8.0, 6.0)), 2.5 * s);
            scene.stroke(&pen, Affine::IDENTITY, ink, None, &frame);
        }
        Tool::Ellipse => {
            scene.stroke(
                &pen,
                Affine::IDENTITY,
                ink,
                None,
                &Circle::new(center, 7.5 * s),
            );
        }
        Tool::Marker => {
            let bar = Line::new(at(-7.0, 4.0), at(7.0, -4.0));
            let thick = Stroke::new(6.0 * s).with_caps(Cap::Round);
            scene.stroke(
                &thick,
                Affine::IDENTITY,
                ink.multiply_alpha(0.45),
                None,
                &bar,
            );
            scene.stroke(
                &pen,
                Affine::IDENTITY,
                ink,
                None,
                &Line::new(at(-7.0, 8.0), at(7.0, 8.0)),
            );
        }
        Tool::Text | Tool::Counter => {
            let (label, size) = if tool == Tool::Text {
                ("T", 17.0)
            } else {
                ("1", 11.0)
            };
            if tool == Tool::Counter {
                scene.stroke(
                    &pen,
                    Affine::IDENTITY,
                    ink,
                    None,
                    &Circle::new(center, 8.0 * s),
                );
            }
            let style = TextStyle {
                size,
                weight: FontWeight::SEMI_BOLD,
                tabular: true,
            };
            text.line(label, style, s).draw_centered(scene, center, ink);
        }
        Tool::Spotlight => {
            let outer = Rect::from_center_size(center, (18.0 * s, 16.0 * s));
            scene.fill(
                Fill::NonZero,
                Affine::IDENTITY,
                ink.multiply_alpha(0.35),
                None,
                &RoundedRect::from_rect(outer, 3.0 * s),
            );
            let hole = Circle::new(center, 4.5 * s);
            scene.fill(Fill::NonZero, Affine::IDENTITY, PLATE, None, &hole);
            scene.stroke(&pen, Affine::IDENTITY, ink, None, &hole);
        }
        Tool::Lens => draw_lens_icon(scene, center, s, ink, &pen),
        Tool::Pixelate => {
            for row in 0..3 {
                for column in 0..3 {
                    let alpha = if (row + column) % 2 == 0 { 1.0 } else { 0.4 };
                    let x = -7.5 + f64::from(column) * 5.0;
                    let y = -7.5 + f64::from(row) * 5.0;
                    let cell = Rect::from_points(at(x, y), at(x + 4.5, y + 4.5));
                    scene.fill(
                        Fill::NonZero,
                        Affine::IDENTITY,
                        ink.multiply_alpha(alpha),
                        None,
                        &cell,
                    );
                }
            }
        }
        Tool::Select | Tool::Arrow | Tool::Line | Tool::Freehand | Tool::Crop => {
            scene.stroke(&pen, Affine::IDENTITY, ink, None, &line_icon(tool, at));
        }
    }
}

fn draw_lens_icon(scene: &mut Scene, center: Point, s: f64, ink: Color, pen: &Stroke) {
    let drop = Circle::new(center, 7.5 * s);
    scene.fill(
        Fill::NonZero,
        Affine::IDENTITY,
        ink.multiply_alpha(0.14),
        None,
        &drop,
    );
    scene.stroke(pen, Affine::IDENTITY, ink, None, &drop);
    let glint = Arc::new(center, (4.2 * s, 4.2 * s), PI * 1.08, PI * 0.36, 0.0);
    scene.stroke(
        &Stroke::new(1.5 * s).with_caps(Cap::Round),
        Affine::IDENTITY,
        ink,
        None,
        &glint,
    );
}

/// Outlines of the tools whose icons are a single stroked path.
fn line_icon(tool: Tool, at: impl Fn(f64, f64) -> Point) -> BezPath {
    let mut path = BezPath::new();
    let mut polyline = |points: &[(f64, f64)]| {
        path.move_to(at(points[0].0, points[0].1));
        for &(x, y) in &points[1..] {
            path.line_to(at(x, y));
        }
    };
    match tool {
        Tool::Select => {
            polyline(&[
                (-5.0, -8.0),
                (6.0, 2.0),
                (1.0, 2.5),
                (3.5, 8.0),
                (1.0, 9.0),
                (-1.5, 3.5),
                (-5.0, 7.0),
            ]);
            path.close_path();
        }
        Tool::Arrow => {
            polyline(&[(-7.0, 7.0), (7.0, -7.0)]);
            polyline(&[(0.0, -7.0), (7.0, -7.0), (7.0, 0.0)]);
        }
        Tool::Freehand => {
            path.move_to(at(-8.0, 4.0));
            path.curve_to(at(-4.0, -8.0), at(-1.0, 8.0), at(2.0, 0.0));
            path.curve_to(at(4.0, -5.0), at(6.0, -4.0), at(8.0, -6.0));
        }
        Tool::Crop => {
            polyline(&[(-4.0, -9.0), (-4.0, 4.0), (9.0, 4.0)]);
            polyline(&[(-9.0, -4.0), (4.0, -4.0), (4.0, 9.0)]);
        }
        _ => polyline(&[(-7.0, 7.0), (7.0, -7.0)]),
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_are_centred_with_every_control_inside() {
        let toolbar = Toolbar::layout(1600.0, 1000.0, 1.0);
        assert!((toolbar.tools.center().x - 800.0).abs() <= 1.0);
        assert!((toolbar.actions.center().x - 800.0).abs() <= 1.0);
        assert_eq!(toolbar.tools.y0, 12.0);
        assert_eq!(toolbar.actions.y1, 1000.0 - 12.0);
        assert_eq!(toolbar.controls.len(), Tool::ALL.len() + 8 + 3 + 1 + 4);
        assert_eq!(toolbar.dividers.len(), 4);
        for (control, rect) in &toolbar.controls {
            let bar = if matches!(control, Control::Tool(_)) {
                toolbar.tools
            } else {
                toolbar.actions
            };
            assert!(
                bar.contains(rect.origin()) && rect.x1 <= bar.x1,
                "{control:?}"
            );
        }
    }

    #[test]
    fn canvas_sits_between_the_bars() {
        let toolbar = Toolbar::layout(1200.0, 800.0, 1.5);
        assert_eq!(toolbar.canvas.y0, toolbar.tools.y1 + 24.0);
        assert_eq!(toolbar.canvas.y1, toolbar.actions.y0 - 24.0);
        assert_eq!(toolbar.canvas.x0, 36.0);
        let tiny = Toolbar::layout(100.0, 100.0, 1.0);
        assert!(tiny.canvas.width() > 0.0 && tiny.canvas.height() > 0.0);
    }

    #[test]
    fn hit_finds_controls_and_covers_includes_padding() {
        let toolbar = Toolbar::layout(1600.0, 1000.0, 1.0);
        for (control, rect) in &toolbar.controls {
            assert_eq!(toolbar.hit(rect.center()), Some(*control));
        }
        let padding = Point::new(toolbar.tools.x0 + 1.0, toolbar.tools.center().y);
        assert_eq!(toolbar.hit(padding), None);
        assert!(toolbar.covers(padding));
        assert!(!toolbar.covers(toolbar.canvas.center()));
    }
}
