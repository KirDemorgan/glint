use vello::kurbo::{Point, Rect, Vec2};

use crate::document::{
    LENS_RADIUS, LENS_RADIUS_RANGE, LENS_ZOOM, PALETTE, WEIGHTS, step_lens_zoom,
};
use crate::handles::{Handle, reshape, snap_angle, square};
use crate::{AnnotationId, Beautify, Contents, Document, History, Shape, Style};

/// Shapes smaller than this many image pixels on both sides are taken for stray clicks.
const MIN_SHAPE: f64 = 3.0;
/// Freehand points closer than this to the previous one are dropped.
const FREEHAND_STEP: f64 = 1.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tool {
    Select,
    Arrow,
    Rect,
    Ellipse,
    Line,
    Marker,
    Freehand,
    Text,
    Counter,
    Pixelate,
    Spotlight,
    Lens,
    Crop,
}

impl Tool {
    /// Every tool, in toolbar order.
    pub const ALL: [Self; 13] = [
        Self::Select,
        Self::Arrow,
        Self::Rect,
        Self::Ellipse,
        Self::Line,
        Self::Marker,
        Self::Freehand,
        Self::Text,
        Self::Counter,
        Self::Pixelate,
        Self::Spotlight,
        Self::Lens,
        Self::Crop,
    ];
}

/// Keys held during a pointer gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modifiers {
    /// Keeps lines at 45° steps and boxes square.
    pub shift: bool,
}

#[derive(Debug, Clone)]
enum Gesture {
    Draw {
        id: AnnotationId,
        start: Point,
        before: Contents,
    },
    Move {
        id: AnnotationId,
        last: Point,
        before: Contents,
        moved: bool,
    },
    Crop {
        start: Point,
        before: Contents,
    },
    Reshape {
        id: AnnotationId,
        handle: Handle,
        original: Shape,
        before: Contents,
    },
}

/// A text annotation being typed, and the contents before typing began.
#[derive(Debug, Clone)]
struct Typing {
    id: AnnotationId,
    before: Contents,
}

/// Turns pointer and keyboard input into edits of a [`Document`], with undo.
#[derive(Debug, Clone)]
pub struct Editor {
    document: Document,
    history: History,
    tool: Tool,
    color: usize,
    weight: usize,
    selected: Option<AnnotationId>,
    /// The hide tool covers with a solid fill instead of a mosaic.
    solid_redact: bool,
    gesture: Option<Gesture>,
    typing: Option<Typing>,
    /// Magnification new glass drops start at: the one last picked with the wheel.
    lens_zoom: f64,
    /// The drop the wheel last changed and the contents it left; further turns over the same
    /// drop with nothing edited in between join the same undo step.
    wheel_lens: Option<(AnnotationId, Contents)>,
    /// Slack for hitting annotations, in image pixels; follows the zoom.
    pub tolerance: f64,
}

impl Editor {
    #[must_use]
    pub fn new(document: Document) -> Self {
        Self {
            document,
            history: History::default(),
            tool: Tool::Arrow,
            color: 0,
            weight: 1,
            selected: None,
            solid_redact: false,
            gesture: None,
            typing: None,
            lens_zoom: LENS_ZOOM,
            wheel_lens: None,
            tolerance: 4.0,
        }
    }

    #[must_use]
    pub fn document(&self) -> &Document {
        &self.document
    }

    #[must_use]
    pub fn tool(&self) -> Tool {
        self.tool
    }

    #[must_use]
    pub fn color(&self) -> usize {
        self.color
    }

    #[must_use]
    pub fn weight(&self) -> usize {
        self.weight
    }

    #[must_use]
    pub fn selected(&self) -> Option<AnnotationId> {
        self.selected
    }

    /// The text annotation taking keystrokes.
    #[must_use]
    pub fn typing(&self) -> Option<AnnotationId> {
        self.typing.as_ref().map(|typing| typing.id)
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// The style new annotations get.
    #[must_use]
    pub fn style(&self) -> Style {
        Style {
            color: PALETTE[self.color],
            width: WEIGHTS[self.weight] * self.document.scale,
        }
    }

    /// Whether the hide tool covers with a solid fill rather than a mosaic.
    #[must_use]
    pub fn solid_redact(&self) -> bool {
        self.solid_redact
    }

    /// Switches the hide tool between a mosaic and a solid fill.
    pub fn toggle_redact_style(&mut self) {
        self.solid_redact = !self.solid_redact;
    }

    /// Clears the selection and ends typing, keeping the tool.
    pub fn deselect(&mut self) {
        self.set_tool(self.tool);
    }

    /// The shape a drag from `start` to `end` draws with the current tool.
    fn drawn_shape(&self, start: Point, end: Point, modifiers: Modifiers) -> Shape {
        match shape_from(self.tool, start, end, modifiers) {
            Shape::Pixelate { rect } if self.solid_redact => Shape::Redact { rect },
            Shape::Lens { center, radius, .. } => Shape::Lens {
                center,
                radius,
                zoom: self.lens_zoom,
            },
            shape => shape,
        }
    }

    pub fn set_tool(&mut self, tool: Tool) {
        self.finish_text();
        self.gesture = None;
        self.selected = None;
        self.tool = tool;
    }

    /// Picks a palette colour for new annotations and recolours the selected one.
    pub fn set_color(&mut self, index: usize) {
        self.color = index.min(PALETTE.len() - 1);
        let color = PALETTE[self.color];
        self.restyle(|style| style.color = color);
    }

    /// Picks a stroke weight for new annotations and applies it to the selected one.
    pub fn set_weight(&mut self, index: usize) {
        self.weight = index.min(WEIGHTS.len() - 1);
        let width = WEIGHTS[self.weight] * self.document.scale;
        self.restyle(|style| style.width = width);
    }

    /// Changes how the screenshot is presented, as one undoable step.
    pub fn set_beautify(&mut self, beautify: Option<Beautify>) {
        self.finish_text();
        if self.document.contents.beautify == beautify {
            return;
        }
        let before = self.document.contents.clone();
        self.document.contents.beautify = beautify;
        self.history.record(before);
    }

    fn restyle(&mut self, change: impl Fn(&mut Style)) {
        let Some(id) = self.selected.or_else(|| self.typing()) else {
            return;
        };
        let before = self.document.contents.clone();
        if let Some(annotation) = self.document.get_mut(id) {
            change(&mut annotation.style);
        }
        if self.typing.is_none() {
            self.history.record(before);
        }
    }

    /// The handle of the selected annotation under `point`.
    #[must_use]
    pub fn handle_at(&self, point: Point) -> Option<Handle> {
        let annotation = self.document.get(self.selected?)?;
        annotation.handle_at(point, self.tolerance * 1.6)
    }

    pub fn pointer_down(&mut self, point: Point, modifiers: Modifiers) {
        self.finish_text();
        let before = self.document.contents.clone();
        if let (Some(id), Some(handle)) = (self.selected, self.handle_at(point))
            && let Some(annotation) = self.document.get(id)
        {
            self.gesture = Some(Gesture::Reshape {
                id,
                handle,
                original: annotation.shape.clone(),
                before,
            });
            return;
        }
        if self.tool != Tool::Select {
            self.selected = None;
        }
        match self.tool {
            Tool::Select => {
                self.selected = self.document.hit(point, self.tolerance);
                self.gesture = self.selected.map(|id| Gesture::Move {
                    id,
                    last: point,
                    before,
                    moved: false,
                });
            }
            Tool::Text => self.start_text(point, before),
            Tool::Counter => {
                let number = self.document.next_counter();
                self.document.add(
                    Shape::Counter {
                        center: point,
                        number,
                    },
                    self.style(),
                );
                self.history.record(before);
            }
            Tool::Crop => {
                self.gesture = Some(Gesture::Crop {
                    start: self.clamp(point),
                    before,
                });
            }
            _ => {
                let shape = self.drawn_shape(point, point, modifiers);
                let id = self.document.add(shape, self.style());
                self.gesture = Some(Gesture::Draw {
                    id,
                    start: point,
                    before,
                });
            }
        }
    }

    pub fn pointer_move(&mut self, point: Point, modifiers: Modifiers) {
        let clamped = self.clamp(point);
        let redrawn = match &self.gesture {
            Some(Gesture::Draw { start, .. }) => Some(self.drawn_shape(*start, point, modifiers)),
            _ => None,
        };
        match &mut self.gesture {
            Some(Gesture::Draw { id, .. }) => {
                let id = *id;
                let Some(annotation) = self.document.get_mut(id) else {
                    return;
                };
                if let Shape::Freehand { points } = &mut annotation.shape {
                    if points
                        .last()
                        .is_none_or(|last| last.distance(point) >= FREEHAND_STEP)
                    {
                        points.push(point);
                    }
                } else if let Some(shape) = redrawn {
                    annotation.shape = shape;
                }
            }
            Some(Gesture::Move {
                id, last, moved, ..
            }) => {
                let delta = point - *last;
                *last = point;
                *moved |= delta != Vec2::ZERO;
                let id = *id;
                if let Some(annotation) = self.document.get_mut(id) {
                    annotation.translate(delta);
                }
            }
            Some(Gesture::Crop { start, .. }) => {
                self.document.contents.crop = Some(Rect::from_points(*start, clamped));
            }
            Some(Gesture::Reshape {
                id,
                handle,
                original,
                ..
            }) => {
                let shape = reshape(original, *handle, point, modifiers.shift, self.tolerance);
                let id = *id;
                if let Some(annotation) = self.document.get_mut(id) {
                    annotation.shape = shape;
                }
            }
            None => {}
        }
    }

    pub fn pointer_up(&mut self, point: Point, modifiers: Modifiers) {
        self.pointer_move(point, modifiers);
        match self.gesture.take() {
            Some(Gesture::Draw { id, before, .. }) => {
                self.settle_lens(id);
                let keep = self.document.get(id).is_some_and(|annotation| {
                    let bounds = annotation.bounds();
                    let freehand =
                        matches!(&annotation.shape, Shape::Freehand { points } if points.len() > 1);
                    freehand || bounds.width() >= MIN_SHAPE || bounds.height() >= MIN_SHAPE
                });
                if keep {
                    self.history.record(before);
                    self.selected = Some(id);
                } else {
                    self.document.remove(id);
                }
            }
            Some(Gesture::Move { before, moved, .. }) => {
                if moved {
                    self.history.record(before);
                }
            }
            Some(Gesture::Reshape { before, .. }) => {
                if self.document.contents != before {
                    self.history.record(before);
                }
            }
            Some(Gesture::Crop { before, .. }) => {
                let crop = self.document.contents.crop;
                if crop.is_some_and(|rect| rect.width() >= MIN_SHAPE && rect.height() >= MIN_SHAPE)
                {
                    self.history.record(before);
                } else {
                    self.document.contents = before;
                }
            }
            None => {}
        }
    }

    /// A click with the glass tool places a drop of the usual size; a drag sets its radius.
    fn settle_lens(&mut self, id: AnnotationId) {
        let usual = LENS_RADIUS * self.document.scale;
        if let Some(Shape::Lens { radius, .. }) = self.document.get_mut(id).map(|a| &mut a.shape) {
            *radius = if *radius < MIN_SHAPE {
                usual
            } else {
                radius.clamp(*LENS_RADIUS_RANGE.start(), *LENS_RADIUS_RANGE.end())
            };
        }
    }

    fn start_text(&mut self, point: Point, before: Contents) {
        let existing = self.document.hit(point, self.tolerance).filter(|id| {
            matches!(
                self.document.get(*id).map(|a| &a.shape),
                Some(Shape::Text { .. })
            )
        });
        let id = existing.unwrap_or_else(|| {
            let style = self.style();
            let height = style.width * 5.0 * 1.3;
            self.document.add(
                Shape::Text {
                    origin: point - Vec2::new(0.0, height / 2.0),
                    text: String::new(),
                },
                style,
            )
        });
        self.typing = Some(Typing { id, before });
    }

    /// Steps the magnification of the topmost glass drop under `point` by one wheel notch in
    /// the direction of `notches`, and returns the new magnification. New drops start at it.
    pub fn zoom_lens_at(&mut self, point: Point, notches: f64) -> Option<f64> {
        let id = self
            .document
            .contents
            .annotations
            .iter()
            .rev()
            .find(|a| matches!(a.shape, Shape::Lens { .. }) && a.hit(point, 0.0))?
            .id;
        let before = self.document.contents.clone();
        let Some(Shape::Lens { zoom, .. }) = self.document.get_mut(id).map(|a| &mut a.shape) else {
            return None;
        };
        let stepped = step_lens_zoom(*zoom, notches);
        if (stepped - *zoom).abs() < f64::EPSILON {
            return Some(stepped);
        }
        *zoom = stepped;
        self.lens_zoom = stepped;
        let continues = self
            .wheel_lens
            .as_ref()
            .is_some_and(|(last, after)| *last == id && *after == before);
        if !continues {
            self.history.record(before);
        }
        self.wheel_lens = Some((id, self.document.contents.clone()));
        Some(stepped)
    }

    /// Adds typed characters to the text being edited.
    pub fn type_text(&mut self, typed: &str) {
        let Some(id) = self.typing() else {
            return;
        };
        if let Some(Shape::Text { text, .. }) = self.document.get_mut(id).map(|a| &mut a.shape) {
            text.extend(typed.chars().filter(|c| !c.is_control()));
        }
    }

    /// Removes the last character of the text being edited.
    pub fn backspace(&mut self) {
        let Some(id) = self.typing() else {
            return;
        };
        if let Some(Shape::Text { text, .. }) = self.document.get_mut(id).map(|a| &mut a.shape) {
            text.pop();
        }
    }

    /// Ends typing. Empty text is removed as if it was never started.
    pub fn finish_text(&mut self) {
        let Some(Typing { id, before }) = self.typing.take() else {
            return;
        };
        let empty = matches!(
            self.document.get(id).map(|a| &a.shape),
            Some(Shape::Text { text, .. }) if text.is_empty()
        );
        if empty {
            self.document.remove(id);
        }
        if self.document.contents != before {
            self.history.record(before);
        }
    }

    /// Moves the selected annotation by `delta` image pixels.
    pub fn nudge(&mut self, delta: Vec2) {
        let Some(id) = self.selected else {
            return;
        };
        let before = self.document.contents.clone();
        if let Some(annotation) = self.document.get_mut(id) {
            annotation.translate(delta);
            self.history.record(before);
        }
    }

    pub fn delete_selected(&mut self) {
        let Some(id) = self.selected.take() else {
            return;
        };
        let before = self.document.contents.clone();
        if self.document.remove(id).is_some() {
            self.history.record(before);
        }
    }

    pub fn undo(&mut self) {
        self.finish_text();
        if let Some(previous) = self.history.undo(self.document.contents.clone()) {
            self.document.contents = previous;
            self.selected = None;
        }
    }

    pub fn redo(&mut self) {
        self.finish_text();
        if let Some(next) = self.history.redo(self.document.contents.clone()) {
            self.document.contents = next;
            self.selected = None;
        }
    }

    fn clamp(&self, point: Point) -> Point {
        let bounds = self.document.crop_reach();
        Point::new(
            point.x.clamp(bounds.x0, bounds.x1),
            point.y.clamp(bounds.y0, bounds.y1),
        )
    }
}

/// The shape a drag from `start` to `end` draws with `tool`.
fn shape_from(tool: Tool, start: Point, end: Point, modifiers: Modifiers) -> Shape {
    let box_end = if modifiers.shift {
        square(start, end)
    } else {
        end
    };
    let line_end = if modifiers.shift {
        snap_angle(start, end)
    } else {
        end
    };
    let rect = Rect::from_points(start, box_end);
    match tool {
        Tool::Arrow => Shape::Arrow {
            from: start,
            to: line_end,
            bend: None,
        },
        Tool::Line => Shape::Line {
            from: start,
            to: line_end,
        },
        Tool::Ellipse => Shape::Ellipse { rect },
        Tool::Marker => Shape::Marker { rect },
        Tool::Pixelate => Shape::Pixelate { rect },
        Tool::Spotlight => Shape::Spotlight { rect },
        Tool::Freehand => Shape::Freehand {
            points: vec![start],
        },
        Tool::Lens => Shape::Lens {
            center: start,
            radius: start.distance(end).min(*LENS_RADIUS_RANGE.end()),
            zoom: LENS_ZOOM,
        },
        Tool::Rect | Tool::Select | Tool::Text | Tool::Counter | Tool::Crop => Shape::Rect { rect },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::LENS_ZOOM_RANGE;

    const PLAIN: Modifiers = Modifiers { shift: false };
    const SHIFT: Modifiers = Modifiers { shift: true };

    fn editor() -> Editor {
        Editor::new(Document::new(400, 300, 1.0))
    }

    fn drag(editor: &mut Editor, from: (f64, f64), to: (f64, f64), modifiers: Modifiers) {
        editor.pointer_down(from.into(), modifiers);
        editor.pointer_move(
            (f64::midpoint(from.0, to.0), f64::midpoint(from.1, to.1)).into(),
            modifiers,
        );
        editor.pointer_up(to.into(), modifiers);
    }

    fn shapes(editor: &Editor) -> Vec<Shape> {
        editor
            .document()
            .contents
            .annotations
            .iter()
            .map(|a| a.shape.clone())
            .collect()
    }

    #[test]
    fn dragging_draws_the_current_tool_and_a_stray_click_draws_nothing() {
        let mut editor = editor();
        drag(&mut editor, (10.0, 10.0), (110.0, 60.0), PLAIN);
        assert_eq!(
            shapes(&editor),
            [Shape::Arrow {
                from: Point::new(10.0, 10.0),
                to: Point::new(110.0, 60.0),
                bend: None,
            }]
        );
        drag(&mut editor, (50.0, 50.0), (51.0, 51.0), PLAIN);
        assert_eq!(shapes(&editor).len(), 1);
        assert!(editor.can_undo());
        editor.undo();
        assert_eq!(shapes(&editor), []);
        editor.redo();
        assert_eq!(shapes(&editor).len(), 1);
    }

    #[test]
    fn shift_snaps_lines_to_45_degrees_and_boxes_to_squares() {
        let mut editor = editor();
        editor.set_tool(Tool::Line);
        drag(&mut editor, (0.0, 0.0), (100.0, 10.0), SHIFT);
        let Shape::Line { to, .. } = shapes(&editor)[0] else {
            panic!("a line");
        };
        assert!((to.y).abs() < 1e-9 && (to.x - 100.5).abs() < 0.01, "{to:?}");

        editor.set_tool(Tool::Rect);
        drag(&mut editor, (100.0, 100.0), (160.0, 80.0), SHIFT);
        assert_eq!(
            shapes(&editor)[1],
            Shape::Rect {
                rect: Rect::new(100.0, 40.0, 160.0, 100.0)
            }
        );
    }

    #[test]
    fn every_drag_tool_makes_its_shape() {
        for (tool, matches) in [
            (
                Tool::Ellipse,
                (|s: &Shape| matches!(s, Shape::Ellipse { .. })) as fn(&Shape) -> bool,
            ),
            (Tool::Marker, |s| matches!(s, Shape::Marker { .. })),
            (Tool::Pixelate, |s| matches!(s, Shape::Pixelate { .. })),
            (Tool::Spotlight, |s| matches!(s, Shape::Spotlight { .. })),
            (Tool::Rect, |s| matches!(s, Shape::Rect { .. })),
        ] {
            let mut editor = editor();
            editor.set_tool(tool);
            drag(&mut editor, (20.0, 20.0), (80.0, 90.0), PLAIN);
            assert!(matches(&shapes(&editor)[0]), "{tool:?}");
        }
    }

    #[test]
    fn a_drawn_shape_stays_selected_and_its_handles_reshape_it_with_undo() {
        let mut editor = editor();
        editor.set_tool(Tool::Rect);
        drag(&mut editor, (10.0, 10.0), (60.0, 60.0), PLAIN);
        assert!(editor.selected().is_some());
        assert_eq!(
            editor.handle_at(Point::new(60.0, 60.0)),
            Some(Handle::Box { x: 1, y: 1 })
        );
        drag(&mut editor, (60.0, 60.0), (100.0, 80.0), PLAIN);
        assert_eq!(
            shapes(&editor),
            [Shape::Rect {
                rect: Rect::new(10.0, 10.0, 100.0, 80.0)
            }]
        );
        editor.undo();
        assert_eq!(
            shapes(&editor),
            [Shape::Rect {
                rect: Rect::new(10.0, 10.0, 60.0, 60.0)
            }]
        );

        editor.set_tool(Tool::Arrow);
        drag(&mut editor, (100.0, 200.0), (300.0, 200.0), PLAIN);
        drag(&mut editor, (200.0, 200.0), (200.0, 160.0), PLAIN);
        assert!(matches!(
            &shapes(&editor)[1],
            Shape::Arrow { bend: Some(_), .. }
        ));
        drag(&mut editor, (200.0, 160.0), (200.0, 160.0), PLAIN);
        let steps_before = editor.can_undo();
        assert!(steps_before);
        drag(&mut editor, (150.0, 100.0), (250.0, 120.0), PLAIN);
        assert_eq!(
            shapes(&editor).len(),
            3,
            "away from the handles a new arrow is drawn"
        );
    }

    #[test]
    fn nudging_moves_the_selection_one_step_at_a_time() {
        let mut editor = editor();
        editor.nudge(Vec2::new(1.0, 0.0));
        editor.set_tool(Tool::Ellipse);
        drag(&mut editor, (10.0, 10.0), (30.0, 30.0), PLAIN);
        editor.nudge(Vec2::new(10.0, 0.0));
        editor.nudge(Vec2::new(0.0, -1.0));
        assert_eq!(
            shapes(&editor),
            [Shape::Ellipse {
                rect: Rect::new(20.0, 9.0, 40.0, 29.0)
            }]
        );
        editor.undo();
        assert_eq!(
            shapes(&editor),
            [Shape::Ellipse {
                rect: Rect::new(20.0, 10.0, 40.0, 30.0)
            }]
        );
    }

    #[test]
    fn beautify_changes_the_canvas_and_undoes_in_one_step() {
        let mut editor = editor();
        assert_eq!(
            editor.document().canvas(),
            Rect::new(0.0, 0.0, 400.0, 300.0)
        );
        editor.set_beautify(Some(Beautify::default()));
        editor.set_beautify(Some(Beautify::default()));
        assert_eq!(
            editor.document().canvas(),
            Rect::new(-28.0, -28.0, 428.0, 328.0)
        );
        editor.set_beautify(None);
        editor.undo();
        assert!(editor.document().contents.beautify.is_some());
        editor.undo();
        assert_eq!(editor.document().contents.beautify, None);
        assert!(!editor.can_undo(), "the repeated setting added no step");
    }

    #[test]
    fn the_hide_tool_switches_between_mosaic_and_solid_fill() {
        let mut editor = editor();
        editor.set_tool(Tool::Pixelate);
        drag(&mut editor, (10.0, 10.0), (60.0, 40.0), PLAIN);
        editor.toggle_redact_style();
        assert!(editor.solid_redact());
        drag(&mut editor, (100.0, 10.0), (160.0, 40.0), PLAIN);
        assert!(matches!(shapes(&editor)[0], Shape::Pixelate { .. }));
        assert_eq!(
            shapes(&editor)[1],
            Shape::Redact {
                rect: Rect::new(100.0, 10.0, 160.0, 40.0)
            }
        );
        editor.deselect();
        assert_eq!((editor.selected(), editor.tool()), (None, Tool::Pixelate));
    }

    #[test]
    fn freehand_keeps_points_that_are_far_enough_apart() {
        let mut editor = editor();
        editor.set_tool(Tool::Freehand);
        editor.pointer_down((0.0, 0.0).into(), PLAIN);
        for x in 1..=20 {
            editor.pointer_move((f64::from(x) * 0.5, 0.0).into(), PLAIN);
        }
        editor.pointer_up((10.0, 0.0).into(), PLAIN);
        let Shape::Freehand { points } = &shapes(&editor)[0] else {
            panic!("freehand");
        };
        assert_eq!(points.len(), 7);
    }

    #[test]
    fn counters_number_themselves_on_click() {
        let mut editor = editor();
        editor.set_tool(Tool::Counter);
        for x in [10.0, 60.0, 110.0] {
            editor.pointer_down((x, 10.0).into(), PLAIN);
            editor.pointer_up((x, 10.0).into(), PLAIN);
        }
        let numbers: Vec<u32> = shapes(&editor)
            .iter()
            .filter_map(|s| match s {
                Shape::Counter { number, .. } => Some(*number),
                _ => None,
            })
            .collect();
        assert_eq!(numbers, [1, 2, 3]);
        editor.undo();
        assert_eq!(shapes(&editor).len(), 2);
    }

    #[test]
    fn typing_text_is_one_undo_step_and_empty_text_disappears() {
        let mut editor = editor();
        editor.set_tool(Tool::Text);
        editor.pointer_down((50.0, 50.0).into(), PLAIN);
        editor.pointer_up((50.0, 50.0).into(), PLAIN);
        assert!(editor.typing().is_some());
        editor.type_text("Hi!\u{8}");
        editor.type_text("x");
        editor.backspace();
        editor.finish_text();
        assert!(matches!(&shapes(&editor)[0], Shape::Text { text, .. } if text == "Hi!"));
        editor.undo();
        assert_eq!(shapes(&editor), []);

        editor.redo();
        editor.pointer_down((300.0, 200.0).into(), PLAIN);
        editor.pointer_up((300.0, 200.0).into(), PLAIN);
        editor.set_tool(Tool::Arrow);
        assert_eq!(shapes(&editor).len(), 1, "an empty text box leaves nothing");
        editor.undo();
        assert_eq!(shapes(&editor), [], "and no undo step");
    }

    #[test]
    fn clicking_existing_text_edits_it() {
        let mut editor = editor();
        editor.set_tool(Tool::Text);
        editor.pointer_down((50.0, 50.0).into(), PLAIN);
        editor.type_text("ab");
        editor.pointer_down((52.0, 50.0).into(), PLAIN);
        editor.type_text("c");
        editor.finish_text();
        assert_eq!(shapes(&editor).len(), 1);
        assert!(matches!(&shapes(&editor)[0], Shape::Text { text, .. } if text == "abc"));
        editor.backspace();
        editor.type_text("ignored");
        assert!(matches!(&shapes(&editor)[0], Shape::Text { text, .. } if text == "abc"));
    }

    #[test]
    fn select_moves_recolours_resizes_and_deletes() {
        let mut editor = editor();
        editor.set_tool(Tool::Rect);
        drag(&mut editor, (10.0, 10.0), (60.0, 60.0), PLAIN);
        editor.set_tool(Tool::Select);
        drag(&mut editor, (30.0, 30.0), (130.0, 40.0), PLAIN);
        assert_eq!(
            shapes(&editor)[0],
            Shape::Rect {
                rect: Rect::new(110.0, 20.0, 160.0, 70.0)
            }
        );
        let id = editor.selected().expect("the moved rect stays selected");
        editor.set_color(4);
        editor.set_weight(2);
        let style = editor.document().get(id).unwrap().style;
        assert_eq!(style.color, PALETTE[4]);
        assert_eq!(style.width, WEIGHTS[2]);
        editor.delete_selected();
        assert_eq!(shapes(&editor), []);
        editor.undo();
        editor.undo();
        editor.undo();
        assert_eq!(
            editor.document().contents.annotations[0].style.color,
            PALETTE[0]
        );
        editor.undo();
        assert_eq!(
            shapes(&editor)[0],
            Shape::Rect {
                rect: Rect::new(10.0, 10.0, 60.0, 60.0)
            }
        );

        editor.pointer_down((300.0, 250.0).into(), PLAIN);
        assert_eq!(
            editor.selected(),
            None,
            "clicking nothing clears the selection"
        );
        editor.delete_selected();
        editor.pointer_up((300.0, 250.0).into(), PLAIN);
    }

    #[test]
    fn crop_can_reach_past_the_image_within_limits_and_tiny_crops_are_ignored() {
        let mut editor = editor();
        editor.set_tool(Tool::Crop);
        drag(&mut editor, (20.0, 20.0), (200.0, 280.0), PLAIN);
        assert!(!editor.document().is_extended());
        drag(&mut editor, (-50.0, 20.0), (200.0, 900.0), PLAIN);
        assert_eq!(
            editor.document().contents.crop,
            Some(Rect::new(-50.0, 20.0, 200.0, 500.0)),
            "half the longer side is the most blank space added"
        );
        assert!(editor.document().is_extended());
        drag(&mut editor, (10.0, 10.0), (11.0, 40.0), PLAIN);
        assert_eq!(
            editor.document().contents.crop,
            Some(Rect::new(-50.0, 20.0, 200.0, 500.0)),
            "a sliver keeps the previous crop"
        );
        editor.undo();
        editor.undo();
        assert_eq!(editor.document().contents.crop, None);
    }

    fn lens(editor: &Editor, index: usize) -> (Point, f64, f64) {
        match shapes(editor)[index] {
            Shape::Lens {
                center,
                radius,
                zoom,
            } => (center, radius, zoom),
            ref other => panic!("a glass drop, not {other:?}"),
        }
    }

    #[test]
    fn dragging_out_from_a_detail_sizes_a_glass_drop_over_it() {
        let mut editor = editor();
        editor.set_tool(Tool::Lens);
        drag(&mut editor, (100.0, 100.0), (130.0, 140.0), SHIFT);
        assert_eq!(lens(&editor, 0), (Point::new(100.0, 100.0), 50.0, 2.0));
        assert!(editor.selected().is_some());
        editor.undo();
        assert_eq!(shapes(&editor), []);
    }

    #[test]
    fn a_click_places_a_drop_of_the_usual_size_and_tiny_drags_grow_to_the_minimum() {
        let mut editor = Editor::new(Document::new(800, 600, 1.5));
        editor.set_tool(Tool::Lens);
        drag(&mut editor, (200.0, 200.0), (201.0, 200.0), PLAIN);
        assert_eq!(lens(&editor, 0).1, LENS_RADIUS * 1.5);
        drag(&mut editor, (500.0, 400.0), (505.0, 400.0), PLAIN);
        assert_eq!(lens(&editor, 1).1, *LENS_RADIUS_RANGE.start());
        drag(&mut editor, (0.0, 0.0), (5000.0, 0.0), PLAIN);
        assert_eq!(lens(&editor, 2).1, *LENS_RADIUS_RANGE.end());
    }

    #[test]
    fn a_drop_moves_resizes_from_its_edge_and_keeps_its_zoom() {
        let mut editor = editor();
        editor.set_tool(Tool::Lens);
        drag(&mut editor, (100.0, 100.0), (140.0, 100.0), PLAIN);
        assert_eq!(
            editor.handle_at(Point::new(100.0, 60.0)),
            Some(Handle::Box { x: 0, y: -1 })
        );
        drag(&mut editor, (140.0, 100.0), (160.0, 100.0), PLAIN);
        assert_eq!(lens(&editor, 0), (Point::new(100.0, 100.0), 60.0, 2.0));
        editor.set_tool(Tool::Select);
        drag(&mut editor, (110.0, 110.0), (150.0, 90.0), PLAIN);
        assert_eq!(lens(&editor, 0), (Point::new(140.0, 80.0), 60.0, 2.0));
        editor.undo();
        assert_eq!(lens(&editor, 0).0, Point::new(100.0, 100.0));
    }

    #[test]
    fn the_wheel_over_a_drop_steps_its_zoom_as_one_undo_step() {
        let mut editor = editor();
        assert_eq!(editor.zoom_lens_at(Point::new(50.0, 50.0), 1.0), None);
        editor.set_tool(Tool::Lens);
        drag(&mut editor, (100.0, 100.0), (150.0, 100.0), PLAIN);
        drag(&mut editor, (300.0, 200.0), (330.0, 200.0), PLAIN);
        let below = Point::new(60.0, 100.0);
        assert_eq!(editor.zoom_lens_at(below, 1.0), Some(2.5));
        assert_eq!(editor.zoom_lens_at(below, 3.0), Some(3.0));
        assert_eq!(editor.zoom_lens_at(below, 0.0), Some(3.0));
        assert_eq!(lens(&editor, 0).2, 3.0);
        assert_eq!(lens(&editor, 1).2, 2.0, "only the drop under the pointer");
        editor.undo();
        assert_eq!(lens(&editor, 0).2, 2.0, "every turn undone at once");
        editor.redo();

        for _ in 0..10 {
            editor.zoom_lens_at(Point::new(300.0, 200.0), -1.0);
        }
        assert_eq!(lens(&editor, 1).2, *LENS_ZOOM_RANGE.start());
        editor.set_tool(Tool::Select);
        drag(&mut editor, (300.0, 200.0), (301.0, 200.0), PLAIN);
        editor.zoom_lens_at(Point::new(301.0, 200.0), 1.0);
        editor.undo();
        assert_eq!(
            lens(&editor, 1).2,
            *LENS_ZOOM_RANGE.start(),
            "a new step after an edit"
        );

        editor.set_tool(Tool::Lens);
        drag(&mut editor, (50.0, 250.0), (70.0, 250.0), PLAIN);
        assert_eq!(lens(&editor, 2).2, 2.0, "new drops start at the last zoom");
    }

    #[test]
    fn style_follows_the_capture_scale_and_clamps_choices() {
        let mut editor = Editor::new(Document::new(10, 10, 1.5));
        editor.set_weight(9);
        editor.set_color(42);
        assert_eq!(editor.weight(), WEIGHTS.len() - 1);
        assert_eq!(editor.color(), PALETTE.len() - 1);
        assert_eq!(editor.style().width, WEIGHTS[2] * 1.5);
        assert_eq!(editor.tool(), Tool::Arrow);
        assert!(!editor.can_redo());
        assert_eq!(Tool::ALL.len(), 13);
    }
}
