//! The drawing overlay (plan 3.1): drawings painted over the viewport, and draw mode with its
//! tools, colours, widths and undo/redo. Each viewer tab owns one.
//!
//! Drawings are stored as [`svr_core::types::Shape`]s in coordinates normalised to the
//! viewport's aspect-ratio box ([`geom::fit_box`]), so they stay on the same spot of the game
//! picture when the window is resized. Every shape belongs to a layer ([`layers`], 3.2) with
//! its own rule for when it shows; `H` hides them all without changing the rules. Drawing goes
//! into the active layer if it shows on this frame, otherwise into a new layer made there.
//!
//! Draw mode is a clear state: a coloured border round the view, the toolbar at its top, a
//! crosshair (or eraser ring) cursor. Only then does the pointer draw; otherwise the view's
//! clicks play and pause as before.

pub mod geom;
pub mod history;
pub mod layers;
pub mod paint;
pub mod tools;

use crate::app::keybinds::{CommandId, Keymap};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, Event, FontId, Id, Key, Pos2, Rect, Sense, Stroke, Ui, vec2,
};
use geom::ViewBox;
use history::History;
use layers::Scene;
use layers::ui::{LayerAction, PanelState};
use svr_core::types::{self, AnnotationLayer, LayerSource, NPoint, Shape};
use tools::{Tool, ToolbarAction, ToolbarState, WIDTHS};
use uuid::Uuid;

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
    /// The layers as they were when erasing started, for one undo step per drag.
    Erase {
        before: Vec<AnnotationLayer>,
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
    /// Bottom first: later layers are drawn over earlier ones.
    layers: Vec<AnnotationLayer>,
    /// The layer drawing goes into (while it shows).
    active: Option<Uuid>,
    history: History<Vec<AnnotationLayer>>,
    draw_mode: bool,
    /// `H`: show or hide all drawings.
    visible: bool,
    /// Indexes of the layers whose rules show them this pass, and of those on screen (none
    /// while `H` hides them).
    rule_shown: Vec<usize>,
    shown: Vec<usize>,
    /// The frame and view of the last pass, for layers made by drawing.
    frame: svr_core::Frame,
    source: LayerSource,
    /// The marker new drawings are bound to this pass (3.4), if any.
    bind_to: Option<types::Marker>,
    /// A layer name being edited in the panel.
    renaming: Option<(Uuid, String)>,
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
            layers: Vec::new(),
            active: None,
            history: History::new(UNDO_LIMIT),
            draw_mode: false,
            visible: true,
            rule_shown: Vec::new(),
            shown: Vec::new(),
            frame: 0,
            source: LayerSource::TwoD,
            bind_to: None,
            renaming: None,
            tool: Tool::default(),
            color: tools::DEFAULT_COLOR,
            width: tools::DEFAULT_WIDTH,
            gesture: None,
            text: None,
        }
    }

    /// A copy for a duplicated tab: the same layers and tool settings, a fresh undo history,
    /// not in draw mode.
    pub fn duplicate(&self, id: Id) -> Self {
        Self {
            layers: self.layers.clone(),
            active: self.active,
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

    /// Replace the layers (a tab opened from a session, 4.1), with a fresh undo history.
    pub fn set_layers(&mut self, layers: Vec<AnnotationLayer>) {
        self.finish_text();
        self.gesture = None;
        self.layers = layers;
        self.active = None;
        self.history = History::new(UNDO_LIMIT);
    }

    /// Every shape of every layer, bottom layer first.
    #[cfg(test)]
    pub fn shapes(&self) -> Vec<Shape> {
        self.layers.iter().flat_map(|l| l.shapes.clone()).collect()
    }

    /// Bottom layer first.
    pub fn layers(&self) -> &[AnnotationLayer] {
        &self.layers
    }

    #[cfg(test)]
    pub fn active(&self) -> Option<Uuid> {
        self.active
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
        self.drop_gesture();
        if on {
            self.visible = true;
        }
    }

    pub fn set_tool(&mut self, tool: Tool) {
        self.finish_text();
        self.drop_gesture();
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

    /// Drop a half-done drag. What the eraser took away already is gone, so that is an undo step.
    fn drop_gesture(&mut self) {
        if let Some(Gesture::Erase { before, .. }) = self.gesture.take()
            && before != self.layers
        {
            self.history.record(before);
        }
    }

    pub fn undo(&mut self) {
        self.drop_gesture();
        self.text = None;
        let now = self.layers.clone();
        if self.history.undo(&mut self.layers) {
            layers::keep_settings(&mut self.layers, &now);
        }
    }

    pub fn redo(&mut self) {
        self.drop_gesture();
        self.text = None;
        let now = self.layers.clone();
        if self.history.redo(&mut self.layers) {
            layers::keep_settings(&mut self.layers, &now);
        }
    }

    /// Delete the layer drawn into if it's shown, else the top one shown. Returns its name.
    pub fn delete_shown(&mut self) -> Option<String> {
        let active = self.shown.iter().find(|&&i| {
            self.layers
                .get(i)
                .is_some_and(|l| Some(l.id) == self.active && !l.shapes.is_empty())
        });
        let i = *active.or_else(|| self.shown.iter().max())?;
        let (id, name) = self.layers.get(i).map(|l| (l.id, l.name.clone()))?;
        self.drop_gesture();
        self.text = None;
        self.shown.clear();
        self.rule_shown.clear();
        self.apply(LayerAction::Delete(id));
        Some(name)
    }

    fn commit(&mut self, shape: Shape) {
        self.history.record(self.layers.clone());
        let i = self.target_layer();
        self.layers[i].shapes.push(shape);
        self.visible = true;
    }

    /// The layer a new shape goes into: the active one if its rule shows it on this frame,
    /// otherwise a new one made here (which becomes active). While bound to a marker (3.4) only
    /// a layer bound to it until resume qualifies: the active one, else the top one shown, else
    /// a new one.
    fn target_layer(&mut self) -> usize {
        let bound = self.bind_to.as_ref().map(|m| m.id);
        let fits = |l: &AnnotationLayer| bound.is_none_or(|m| layers::bound_until_resume(l, m));
        let active = self
            .active
            .and_then(|id| self.index(id))
            .filter(|i| self.rule_shown.contains(i) && fits(&self.layers[*i]));
        if let Some(i) = active {
            return i;
        }
        if bound.is_some()
            && let Some(&i) = self.rule_shown.iter().rev().find(|&&i| fits(&self.layers[i]))
        {
            self.active = Some(self.layers[i].id);
            return i;
        }
        let layer = match &self.bind_to {
            Some(m) => layers::marker_layer(m, self.source),
            None => layers::auto_layer(self.frame, self.source),
        };
        self.active = Some(layer.id);
        self.layers.push(layer);
        self.layers.len() - 1
    }

    /// Which layers show at `scene` (none while `H` hides them).
    fn update_shown(&mut self, scene: &Scene) {
        self.frame = scene.frame;
        self.source = scene.source;
        self.bind_to = scene
            .bind_to
            .and_then(|id| scene.markers.iter().find(|m| m.id == id))
            .cloned();
        self.rule_shown = (0..self.layers.len())
            .filter(|&i| layers::shown(&self.layers[i], scene))
            .collect();
        self.shown = if self.visible {
            self.rule_shown.clone()
        } else {
            Vec::new()
        };
    }

    fn stroke(&self) -> types::Stroke {
        types::Stroke {
            color: paint::rgba(tools::palette()[self.color].1),
            width: WIDTHS[self.width].stroke,
        }
    }

    /// Draw the overlay over the source shown in `view` (the aspect-ratio box), and in draw
    /// mode take the pointer there and show the toolbar.
    pub fn show(&mut self, ui: &mut Ui, view: Rect, keys: &Keymap, scene: &Scene) {
        self.update_shown(scene);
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

        // Drawing may have made a layer, or erasing changed one.
        self.update_shown(scene);
        if self.visible {
            for &li in &self.shown {
                for (si, s) in self.layers[li].shapes.iter().enumerate() {
                    paint::shape(&painter, vb, s, erasing_over.contains(&(li, si)));
                }
            }
        } else if self.layers.iter().any(|l| !l.shapes.is_empty()) {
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
                    let before = self.layers.clone();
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
                if before != self.layers {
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

    /// `(layer, shape)` indexes of the shapes on screen the eraser at `p` touches.
    fn touched(&self, painter: &egui::Painter, vb: ViewBox, p: Pos2) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for &li in &self.shown {
            for (si, s) in self.layers[li].shapes.iter().enumerate() {
                let hit = match s {
                    Shape::Text { at, text, size, .. } => paint::text_rect(painter, vb, *at, text, *size)
                        .expand(ERASER_RADIUS)
                        .contains(p),
                    s => geom::touches(s, vb, p, ERASER_RADIUS),
                };
                if hit {
                    out.push((li, si));
                }
            }
        }
        out
    }

    /// Remove every shape the eraser touches moving from `a` to `b` (sampled, so a quick
    /// swipe doesn't jump over thin strokes).
    fn erase_along(&mut self, painter: &egui::Painter, vb: ViewBox, a: Pos2, b: Pos2) {
        let steps = ((a.distance(b) / (ERASER_RADIUS / 2.0)).ceil() as usize).max(1);
        for i in 0..=steps {
            let p = a.lerp(b, i as f32 / steps as f32);
            let hit = self.touched(painter, vb, p);
            for (li, si) in hit.into_iter().rev() {
                self.layers[li].shapes.remove(si);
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

    /// The side panel's "Layers" section.
    pub fn layers_panel(&mut self, ui: &mut Ui, keys: &Keymap, scene: &Scene) {
        let state = PanelState {
            active: self.active,
            scene,
            all_visible: self.visible,
            hide_key: keys.label(CommandId::ToggleDrawings),
        };
        let actions = layers::ui::panel(ui, self.panel_id(), &self.layers, &state, &mut self.renaming);
        for a in actions {
            self.apply(a);
        }
    }

    pub fn panel_id(&self) -> Id {
        self.id.with("layers")
    }

    fn index(&self, id: Uuid) -> Option<usize> {
        self.layers.iter().position(|l| l.id == id)
    }

    pub fn apply(&mut self, action: LayerAction) {
        match action {
            LayerAction::Select(id) => self.active = Some(id),
            LayerAction::Delete(id) => {
                if let Some(i) = self.index(id) {
                    self.history.record(self.layers.clone());
                    self.layers.remove(i);
                    if self.active == Some(id) {
                        self.active = None;
                    }
                }
            }
            LayerAction::Raise(id) => {
                if let Some(i) = self.index(id).filter(|&i| i + 1 < self.layers.len()) {
                    self.layers.swap(i, i + 1);
                }
            }
            LayerAction::Lower(id) => {
                if let Some(i) = self.index(id).filter(|&i| i > 0) {
                    self.layers.swap(i, i - 1);
                }
            }
            LayerAction::SetHidden(id, hidden) => {
                if let Some(i) = self.index(id) {
                    self.layers[i].hidden = hidden;
                }
            }
            LayerAction::Rename(id, name) => {
                if let Some(i) = self.index(id) {
                    self.layers[i].name = name;
                }
            }
            LayerAction::SetVisibility(id, rule) => {
                if let Some(i) = self.index(id) {
                    self.layers[i].visibility = rule;
                }
            }
            LayerAction::SetSource(id, source) => {
                if let Some(i) = self.index(id) {
                    self.layers[i].source = source;
                }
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
                        let actions = ui
                            .horizontal(|ui| tools::toolbar(ui, self.id, &state, keys))
                            .inner;
                        if let Some(m) = &self.bind_to {
                            ui.label(
                                egui::RichText::new(format!(
                                    "New drawings show at {} until playback resumes",
                                    m.label
                                ))
                                .small(),
                            );
                        }
                        actions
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
