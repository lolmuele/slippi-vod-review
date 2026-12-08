//! The drawing overlay (plan 3.1): drawings painted over the viewport, and draw mode with its
//! tools, colours, widths and undo/redo. Each viewer tab owns one.
//!
//! Drawings are stored as [`svr_core::types::Shape`]s in coordinates normalised to the
//! viewport's aspect-ratio box ([`geom::fit_box`]), so they stay on the same spot of the game
//! picture when the window is resized. Until 3.2 adds layers, a tab's drawings are one list
//! that is shown on every frame; `H` hides them all.
//!
//! Draw mode is a clear state: a coloured border round the view, the toolbar at its top, a
//! crosshair (or eraser ring) cursor. Only then does the pointer draw; otherwise the view's
//! clicks play and pause as before.

pub mod geom;
pub mod history;
pub mod paint;
pub mod tools;

use crate::app::keybinds::{CommandId, Keymap};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, Event, FontId, Id, Key, Pos2, Rect, Sense, Stroke, Ui, vec2,
};
use geom::ViewBox;
use history::History;
use svr_core::types::{self, NPoint, Shape};
use tools::{Tool, ToolbarAction, ToolbarState, WIDTHS};

/// How many undo steps each tab keeps.
const UNDO_LIMIT: usize = 200;
/// The eraser's radius, px.
pub const ERASER_RADIUS: f32 = 10.0;
/// A pen point closer than this (px) to the previous one is skipped.
const MIN_PEN_STEP: f32 = 1.0;
/// Shapes dragged out smaller than this (px) are taken for a slip and dropped.
const MIN_SHAPE: f32 = 3.0;

/// A drag in progress. Points are normalised, so a resize while drawing changes nothing.
#[derive(Clone, Debug)]
enum Gesture {
    Pen(Vec<NPoint>),
    Drag {
        tool: Tool,
        from: NPoint,
        to: NPoint,
    },
    /// The shapes as they were when erasing started, for one undo step per drag.
    Erase {
        before: Vec<Shape>,
        last: NPoint,
    },
}

/// Text being typed (the text tool).
#[derive(Clone, Debug)]
struct TextDraft {
    at: NPoint,
    text: String,
    /// Focus has been given to the text field (on its first frame).
    focused: bool,
    /// The egui pass it was placed in. The field appears from the next pass on: shown in the
    /// pass of the click, egui would take its focus away again for that very click.
    placed: u64,
}

pub struct Overlay {
    id: Id,
    shapes: Vec<Shape>,
    history: History<Vec<Shape>>,
    draw_mode: bool,
    /// `H`: show or hide all drawings.
    visible: bool,
    tool: Tool,
    /// Index into [`tools::palette`].
    color: usize,
    /// Index into [`tools::WIDTHS`].
    width: usize,
    gesture: Option<Gesture>,
    text: Option<TextDraft>,
}

impl Overlay {
    pub fn new(id: Id) -> Self {
        Self {
            id,
            shapes: Vec::new(),
            history: History::new(UNDO_LIMIT),
            draw_mode: false,
            visible: true,
            tool: Tool::default(),
            color: tools::DEFAULT_COLOR,
            width: tools::DEFAULT_WIDTH,
            gesture: None,
            text: None,
        }
    }

    /// A copy for a duplicated tab: the same drawings and tool settings, a fresh undo history,
    /// not in draw mode.
    pub fn duplicate(&self, id: Id) -> Self {
        Self {
            shapes: self.shapes.clone(),
            visible: self.visible,
            tool: self.tool,
            color: self.color,
            width: self.width,
            ..Self::new(id)
        }
    }

    pub fn id(&self) -> Id {
        self.id
    }

    #[cfg(test)]
    pub fn shapes(&self) -> &[Shape] {
        &self.shapes
    }

    pub fn draw_mode(&self) -> bool {
        self.draw_mode
    }

    #[cfg(test)]
    pub fn visible(&self) -> bool {
        self.visible
    }

    #[cfg(test)]
    pub fn tool(&self) -> Tool {
        self.tool
    }

    /// Enter or leave draw mode. Leaving finishes typed text and drops a half-done drag.
    /// (The tab pauses playback when entering.)
    pub fn set_draw_mode(&mut self, on: bool) {
        if on == self.draw_mode {
            return;
        }
        self.draw_mode = on;
        self.finish_text();
        self.gesture = None;
        if on {
            self.visible = true;
        }
    }

    pub fn set_tool(&mut self, tool: Tool) {
        self.finish_text();
        self.gesture = None;
        self.tool = tool;
    }

    /// Handle a drawing command. Returns `false` if `cmd` isn't one.
    pub fn command(&mut self, cmd: CommandId) -> bool {
        match cmd {
            CommandId::ToggleDrawings => self.visible = !self.visible,
            CommandId::Undo => self.undo(),
            CommandId::Redo => self.redo(),
            c => match Tool::from_command(c) {
                Some(tool) => self.set_tool(tool),
                None => return false,
            },
        }
        true
    }

    pub fn undo(&mut self) {
        self.gesture = None;
        self.text = None;
        self.history.undo(&mut self.shapes);
    }

    pub fn redo(&mut self) {
        self.gesture = None;
        self.text = None;
        self.history.redo(&mut self.shapes);
    }

    fn commit(&mut self, shape: Shape) {
        self.history.record(self.shapes.clone());
        self.shapes.push(shape);
        self.visible = true;
    }

    fn stroke(&self) -> types::Stroke {
        types::Stroke {
            color: paint::rgba(tools::palette()[self.color].1),
            width: WIDTHS[self.width].stroke,
        }
    }

    /// Draw the overlay over the source shown in `view` (the aspect-ratio box), and in draw
    /// mode take the pointer there and show the toolbar.
    pub fn show(&mut self, ui: &mut Ui, view: Rect, keys: &Keymap) {
        let vb = ViewBox(view);
        let painter = ui.painter_at(view);
        let mut erasing_over = Vec::new();
        if self.draw_mode {
            let response = ui.interact(view, self.id.with("canvas"), Sense::click_and_drag());
            self.pointer(ui, &response, vb);
            if let Some(p) = response.hover_pos() {
                match self.tool {
                    Tool::Eraser => {
                        ui.ctx().set_cursor_icon(CursorIcon::None);
                        erasing_over = self.touched(&painter, vb, p);
                    }
                    Tool::Text => ui.ctx().set_cursor_icon(CursorIcon::Text),
                    _ => ui.ctx().set_cursor_icon(CursorIcon::Crosshair),
                }
            }
        }

        if self.visible {
            for (i, s) in self.shapes.iter().enumerate() {
                paint::shape(&painter, vb, s, erasing_over.contains(&i));
            }
        } else if !self.shapes.is_empty() {
            let text = match keys.label(CommandId::ToggleDrawings) {
                Some(k) => format!("Drawings hidden ({k} shows them)"),
                None => "Drawings hidden".to_string(),
            };
            paint::corner_note(&painter, vb, &text);
        }
        if let Some(g) = &self.gesture {
            self.paint_gesture(&painter, vb, g, ui.input(|i| i.modifiers.shift));
        }

        if self.draw_mode {
            let accent = ui.visuals().selection.bg_fill;
            painter.rect_stroke(view, 0.0, Stroke::new(3.0, accent), egui::StrokeKind::Inside);
            if self.tool == Tool::Eraser
                && let Some(p) = ui.ctx().pointer_hover_pos().filter(|p| view.contains(*p))
            {
                painter.circle_stroke(p, ERASER_RADIUS, Stroke::new(1.5, Color32::WHITE));
                painter.circle_stroke(p, ERASER_RADIUS + 1.5, Stroke::new(1.0, Color32::BLACK));
            }
            self.text_field(ui, vb);
            self.toolbar(ui, view, keys);
        }
    }

    /// Pointer input in draw mode: start, continue and finish drags; place text.
    fn pointer(&mut self, ui: &Ui, response: &egui::Response, vb: ViewBox) {
        let (pressed, down, origin, moves) = ui.input(|i| {
            let moves: Vec<Pos2> = i
                .events
                .iter()
                .filter_map(|e| match e {
                    Event::PointerMoved(p) => Some(*p),
                    _ => None,
                })
                .collect();
            (
                i.pointer.primary_pressed(),
                i.pointer.primary_down(),
                i.pointer.press_origin(),
                moves,
            )
        });
        if self.tool == Tool::Text {
            if response.clicked()
                && let Some(at) = response.interact_pointer_pos()
            {
                if self.text.is_some() {
                    // A click elsewhere finishes the text being typed (and starts nothing).
                    self.finish_text();
                } else {
                    self.text = Some(TextDraft {
                        at: vb.to_norm(at),
                        text: String::new(),
                        focused: false,
                        placed: ui.ctx().cumulative_pass_nr(),
                    });
                    ui.ctx().request_repaint();
                }
            }
            return;
        }
        if pressed
            && response.hovered()
            && let Some(at) = origin
        {
            let n = vb.to_norm(at);
            self.gesture = match self.tool {
                Tool::Pen => Some(Gesture::Pen(vec![n])),
                Tool::Arrow | Tool::Line | Tool::Rectangle | Tool::Ellipse => Some(Gesture::Drag {
                    tool: self.tool,
                    from: n,
                    to: n,
                }),
                Tool::Eraser => {
                    let before = self.shapes.clone();
                    self.erase_along(ui.painter(), vb, at, at);
                    Some(Gesture::Erase { before, last: n })
                }
                Tool::Text => None,
            };
        }
        let Some(mut gesture) = self.gesture.take() else {
            return;
        };
        for p in moves {
            match &mut gesture {
                Gesture::Pen(points) => {
                    let last = points.last().map(|&l| vb.to_screen(l));
                    if last.is_none_or(|l| l.distance(p) >= MIN_PEN_STEP) {
                        points.push(vb.to_norm(p));
                    }
                }
                Gesture::Drag { to, .. } => *to = vb.to_norm(p),
                Gesture::Erase { last, .. } => {
                    let from = vb.to_screen(*last);
                    self.erase_along(ui.painter(), vb, from, p);
                    *last = vb.to_norm(p);
                }
            }
        }
        if down {
            self.gesture = Some(gesture);
        } else {
            let shift = ui.input(|i| i.modifiers.shift);
            self.finish(gesture, vb, shift);
        }
    }

    fn finish(&mut self, gesture: Gesture, vb: ViewBox, shift: bool) {
        match gesture {
            Gesture::Pen(points) => {
                let screen: Vec<_> = points.iter().map(|&n| vb.to_screen(n)).collect();
                let smooth = geom::smooth_stroke(&screen);
                let points = smooth.into_iter().map(|p| vb.to_norm(p)).collect();
                let stroke = self.stroke();
                self.commit(Shape::Pen { points, stroke });
            }
            Gesture::Drag { tool, from, to } => {
                if let Some(shape) = self.drag_shape(tool, from, to, vb, shift) {
                    self.commit(shape);
                }
            }
            Gesture::Erase { before, .. } => {
                if before != self.shapes {
                    self.history.record(before);
                }
            }
        }
    }

    /// The shape a drag from `from` to `to` makes (`None` if it's too small to be meant).
    fn drag_shape(&self, tool: Tool, from: NPoint, to: NPoint, vb: ViewBox, shift: bool) -> Option<Shape> {
        let (a, mut b) = (vb.to_screen(from), vb.to_screen(to));
        if shift {
            b = geom::constrain(a, b, matches!(tool, Tool::Rectangle | Tool::Ellipse));
        }
        let d = b - a;
        let small = match tool {
            Tool::Rectangle | Tool::Ellipse => d.x.abs() < MIN_SHAPE || d.y.abs() < MIN_SHAPE,
            _ => d.length() < MIN_SHAPE,
        };
        if small {
            return None;
        }
        let (from, to) = (vb.to_norm(a), vb.to_norm(b));
        let stroke = self.stroke();
        let corners = || {
            let r = Rect::from_two_pos(a, b);
            (vb.to_norm(r.min), vb.to_norm(r.max))
        };
        Some(match tool {
            Tool::Arrow => Shape::Arrow { from, to, stroke },
            Tool::Line => Shape::Line { from, to, stroke },
            Tool::Rectangle => {
                let (min, max) = corners();
                Shape::Rect { min, max, stroke }
            }
            Tool::Ellipse => {
                let (min, max) = corners();
                Shape::Ellipse { min, max, stroke }
            }
            Tool::Pen | Tool::Text | Tool::Eraser => return None,
        })
    }

    fn paint_gesture(&self, painter: &egui::Painter, vb: ViewBox, g: &Gesture, shift: bool) {
        match g {
            Gesture::Pen(points) => {
                let screen: Vec<_> = points.iter().map(|&n| vb.to_screen(n)).collect();
                let stroke = self.stroke();
                let s = Stroke::new(vb.px(stroke.width).max(1.0), paint::color32(stroke.color));
                paint::polyline(painter, geom::chaikin(&screen, 2), s);
            }
            Gesture::Drag { tool, from, to } => {
                if let Some(shape) = self.drag_shape(*tool, *from, *to, vb, shift) {
                    paint::shape(painter, vb, &shape, false);
                }
            }
            Gesture::Erase { .. } => {}
        }
    }

    /// Indexes of the shapes the eraser at `p` touches.
    fn touched(&self, painter: &egui::Painter, vb: ViewBox, p: Pos2) -> Vec<usize> {
        self.shapes
            .iter()
            .enumerate()
            .filter(|(_, s)| match s {
                Shape::Text { at, text, size, .. } => paint::text_rect(painter, vb, *at, text, *size)
                    .expand(ERASER_RADIUS)
                    .contains(p),
                s => geom::touches(s, vb, p, ERASER_RADIUS),
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// Remove every shape the eraser touches moving from `a` to `b` (sampled, so a quick
    /// swipe doesn't jump over thin strokes).
    fn erase_along(&mut self, painter: &egui::Painter, vb: ViewBox, a: Pos2, b: Pos2) {
        let steps = ((a.distance(b) / (ERASER_RADIUS / 2.0)).ceil() as usize).max(1);
        for i in 0..=steps {
            let p = a.lerp(b, i as f32 / steps as f32);
            let hit = self.touched(painter, vb, p);
            for i in hit.into_iter().rev() {
                self.shapes.remove(i);
            }
        }
    }

    fn text_id(&self) -> Id {
        self.id.with("text")
    }

    /// Commit the text being typed (if it isn't empty).
    fn finish_text(&mut self) {
        if let Some(d) = self.text.take()
            && !d.text.trim().is_empty()
        {
            let shape = Shape::Text {
                at: d.at,
                text: d.text.trim_end().to_string(),
                color: paint::rgba(tools::palette()[self.color].1),
                size: WIDTHS[self.width].text,
            };
            self.commit(shape);
        }
    }

    /// The text field of the text tool, at the clicked spot, in the size and colour it will
    /// have. Enter or a click elsewhere keeps the text, Esc drops it.
    fn text_field(&mut self, ui: &mut Ui, vb: ViewBox) {
        let id = self.text_id();
        let color = tools::palette()[self.color].1;
        let size = vb.px(WIDTHS[self.width].text).max(6.0);
        let pass = ui.ctx().cumulative_pass_nr();
        let Some(draft) = self.text.as_mut().filter(|d| d.placed != pass) else {
            return;
        };
        let pos = vb.to_screen(draft.at);
        let galley_w = ui
            .painter()
            .layout_no_wrap(
                format!("{} ", draft.text),
                FontId::proportional(size),
                Color32::PLACEHOLDER,
            )
            .size()
            .x;
        let first = !draft.focused;
        if first {
            ui.memory_mut(|m| m.request_focus(id));
        }
        // Put straight into the viewport's ui (a new `Area` takes an invisible first pass, which
        // loses the focus). Added after the canvas, it wins the pointer over its own rect.
        let rect = Rect::from_min_size(pos, vec2(galley_w.max(size), size * 1.25));
        let edit = egui::TextEdit::singleline(&mut draft.text)
            .id(id)
            .font(FontId::proportional(size))
            .text_color(color)
            .frame(egui::Frame::NONE)
            .margin(egui::Margin::ZERO)
            .desired_width(rect.width());
        let response = ui.put(rect, edit);
        ui.painter().rect_stroke(
            response.rect.expand(3.0),
            2.0,
            Stroke::new(1.0, Color32::from_white_alpha(160)),
            egui::StrokeKind::Outside,
        );
        draft.focused = true;
        if response.lost_focus() || (!first && !response.has_focus()) {
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                self.text = None;
            } else {
                self.finish_text();
            }
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, view: Rect, keys: &Keymap) {
        let state = ToolbarState {
            tool: self.tool,
            color: self.color,
            width: self.width,
            can_undo: self.history.can_undo(),
            can_redo: self.history.can_redo(),
        };
        let area = egui::Area::new(self.id.with("toolbar"))
            .fixed_pos(view.center_top() + vec2(0.0, 8.0))
            .pivot(Align2::CENTER_TOP)
            .order(egui::Order::Foreground);
        let actions = area
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .inner_margin(4.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| tools::toolbar(ui, self.id, &state, keys))
                            .inner
                    })
                    .inner
            })
            .inner;
        for a in actions {
            match a {
                ToolbarAction::Tool(t) => self.set_tool(t),
                ToolbarAction::Color(c) => self.color = c,
                ToolbarAction::Width(w) => self.width = w,
                ToolbarAction::Undo => self.undo(),
                ToolbarAction::Redo => self.redo(),
                ToolbarAction::Done => self.set_draw_mode(false),
            }
        }
    }
}

#[cfg(test)]
mod tests;
