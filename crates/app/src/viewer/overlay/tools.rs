//! The drawing tools, the colour palette and stroke widths, and the toolbar shown over the
//! viewport in draw mode.

use crate::app::keybinds::{CommandId, Keymap};
use crate::viewer::sources::twod::paint::port_color;
use eframe::egui::{self, Color32, FontId, Id, Painter, Rect, Response, Sense, Stroke, Ui, pos2, vec2};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Pen,
    Arrow,
    Line,
    Rectangle,
    Ellipse,
    Text,
    Eraser,
}

impl Tool {
    pub const ALL: [Tool; 7] = [
        Tool::Pen,
        Tool::Arrow,
        Tool::Line,
        Tool::Rectangle,
        Tool::Ellipse,
        Tool::Text,
        Tool::Eraser,
    ];

    pub fn command(self) -> CommandId {
        match self {
            Tool::Pen => CommandId::ToolPen,
            Tool::Arrow => CommandId::ToolArrow,
            Tool::Line => CommandId::ToolLine,
            Tool::Rectangle => CommandId::ToolRectangle,
            Tool::Ellipse => CommandId::ToolEllipse,
            Tool::Text => CommandId::ToolText,
            Tool::Eraser => CommandId::ToolEraser,
        }
    }

    pub fn from_command(cmd: CommandId) -> Option<Tool> {
        Tool::ALL.into_iter().find(|t| t.command() == cmd)
    }

    fn hint(self) -> &'static str {
        match self {
            Tool::Pen => "Pen: draw freehand",
            Tool::Arrow => "Arrow: drag from tail to tip (Shift: 45° steps)",
            Tool::Line => "Line (Shift: 45° steps)",
            Tool::Rectangle => "Rectangle (Shift: square)",
            Tool::Ellipse => "Ellipse (Shift: circle)",
            Tool::Text => "Text: click where it goes, type, Enter",
            Tool::Eraser => "Eraser: drag over drawings to remove them",
        }
    }
}

/// The colours to draw with: the four port colours of the 2D view, then white and black.
pub fn palette() -> [(&'static str, Color32); 6] {
    [
        ("P1 red", port_color(0)),
        ("P2 blue", port_color(1)),
        ("P3 yellow", port_color(2)),
        ("P4 green", port_color(3)),
        ("White", Color32::WHITE),
        ("Black", Color32::from_gray(16)),
    ]
}

/// The colour a new tab draws with (yellow stands out on the dark 2D view).
pub const DEFAULT_COLOR: usize = 2;

/// A stroke width: line width and text size, both as fractions of the viewport height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Width {
    pub name: &'static str,
    pub stroke: f32,
    pub text: f32,
}

pub const WIDTHS: [Width; 3] = [
    Width {
        name: "Thin",
        stroke: 0.003,
        text: 0.035,
    },
    Width {
        name: "Medium",
        stroke: 0.006,
        text: 0.05,
    },
    Width {
        name: "Thick",
        stroke: 0.012,
        text: 0.07,
    },
];

pub const DEFAULT_WIDTH: usize = 1;

/// What the toolbar asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolbarAction {
    Tool(Tool),
    Color(usize),
    Width(usize),
    Undo,
    Redo,
    Done,
}

/// What the toolbar shows.
pub struct ToolbarState {
    pub tool: Tool,
    pub color: usize,
    pub width: usize,
    pub can_undo: bool,
    pub can_redo: bool,
}

/// Stable ids of the toolbar's buttons (for tests).
pub fn button_id(overlay: Id, action: ToolbarAction) -> Id {
    overlay.with(("toolbar", format!("{action:?}")))
}

const BUTTON: f32 = 26.0;

/// Draw the toolbar's buttons into `ui` (a horizontal row) and return what was clicked.
pub fn toolbar(ui: &mut Ui, id: Id, s: &ToolbarState, keys: &Keymap) -> Vec<ToolbarAction> {
    let mut out = Vec::new();
    let tip = |text: &str, cmd: CommandId| match keys.label(cmd) {
        Some(k) => format!("{text} ({k})"),
        None => text.to_string(),
    };
    ui.spacing_mut().item_spacing.x = 2.0;
    for tool in Tool::ALL {
        let action = ToolbarAction::Tool(tool);
        let r = square_button(ui, button_id(id, action), tool == s.tool, true, |p, r, c| {
            tool_icon(p, r, tool, c)
        });
        if r.on_hover_text(tip(tool.hint(), tool.command())).clicked() {
            out.push(action);
        }
    }
    ui.separator();
    for (i, (name, color)) in palette().into_iter().enumerate() {
        let action = ToolbarAction::Color(i);
        let r = square_button(ui, button_id(id, action), i == s.color, true, |p, r, _| {
            p.circle_filled(r.center(), 7.0, color);
            p.circle_stroke(r.center(), 7.0, Stroke::new(1.0, Color32::from_gray(90)));
        });
        if r.on_hover_text(name).clicked() {
            out.push(action);
        }
    }
    ui.separator();
    for (i, w) in WIDTHS.iter().enumerate() {
        let action = ToolbarAction::Width(i);
        let radius = [1.5, 3.0, 5.0][i];
        let r = square_button(ui, button_id(id, action), i == s.width, true, |p, r, c| {
            p.circle_filled(r.center(), radius, c);
        });
        if r.on_hover_text(w.name).clicked() {
            out.push(action);
        }
    }
    ui.separator();
    for (action, enabled, text, cmd) in [
        (ToolbarAction::Undo, s.can_undo, "Undo", CommandId::Undo),
        (ToolbarAction::Redo, s.can_redo, "Redo", CommandId::Redo),
    ] {
        let r = square_button(ui, button_id(id, action), false, enabled, |p, r, c| {
            undo_icon(p, r, action == ToolbarAction::Redo, c)
        });
        if r.on_hover_text(tip(text, cmd)).clicked() && enabled {
            out.push(action);
        }
    }
    ui.separator();
    let r = text_button(ui, button_id(id, ToolbarAction::Done), "Done");
    if r.on_hover_text(tip("Leave draw mode", CommandId::ToggleDrawMode))
        .clicked()
    {
        out.push(ToolbarAction::Done);
    }
    out
}

fn square_button(
    ui: &mut Ui,
    id: Id,
    selected: bool,
    enabled: bool,
    icon: impl FnOnce(&Painter, Rect, Color32),
) -> Response {
    let (rect, _) = ui.allocate_exact_size(vec2(BUTTON, BUTTON), Sense::hover());
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let response = ui.interact(rect, id, sense);
    if ui.is_rect_visible(rect) {
        let v = ui.visuals();
        let fill = if selected {
            v.selection.bg_fill
        } else if response.hovered() && enabled {
            v.widgets.hovered.weak_bg_fill
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, 4.0, fill);
        let color = if !enabled {
            v.weak_text_color()
        } else if selected {
            v.selection.stroke.color
        } else {
            v.text_color()
        };
        icon(ui.painter(), rect.shrink(6.0), color);
    }
    response
}

fn text_button(ui: &mut Ui, id: Id, text: &str) -> Response {
    let g = ui
        .painter()
        .layout_no_wrap(text.to_string(), FontId::proportional(13.0), Color32::PLACEHOLDER);
    let (rect, _) = ui.allocate_exact_size(vec2(g.size().x + 16.0, BUTTON), Sense::hover());
    let response = ui.interact(rect, id, Sense::click());
    let v = ui.visuals();
    let fill = if response.hovered() {
        v.widgets.hovered.weak_bg_fill
    } else {
        v.widgets.inactive.weak_bg_fill
    };
    ui.painter().rect_filled(rect, 4.0, fill);
    let pos = rect.center() - g.size() / 2.0;
    ui.painter().galley(pos, g, v.text_color());
    response
}

/// The tools' icons, painted (the default fonts have no such glyphs).
pub fn tool_icon(p: &Painter, r: Rect, tool: Tool, c: Color32) {
    let s = Stroke::new(1.6, c);
    let at = |x: f32, y: f32| pos2(r.left() + x * r.width(), r.top() + y * r.height());
    match tool {
        Tool::Pen => {
            let pts: Vec<_> = (0..=12)
                .map(|i| {
                    let t = i as f32 / 12.0;
                    at(t, 0.5 - 0.3 * (t * std::f32::consts::TAU).sin())
                })
                .collect();
            p.add(egui::Shape::line(pts, s));
        }
        Tool::Arrow => super::paint::arrow(p, at(0.05, 0.95), at(0.95, 0.05), Stroke::new(1.6, c)),
        Tool::Line => {
            p.line_segment([at(0.05, 0.95), at(0.95, 0.05)], s);
        }
        Tool::Rectangle => {
            p.rect_stroke(r.shrink2(vec2(0.0, 2.0)), 0.0, s, egui::StrokeKind::Middle);
        }
        Tool::Ellipse => {
            p.add(egui::Shape::ellipse_stroke(
                r.center(),
                vec2(r.width() * 0.5, r.height() * 0.375),
                s,
            ));
        }
        Tool::Text => {
            p.text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                "T",
                FontId::proportional(15.0),
                c,
            );
        }
        Tool::Eraser => {
            // A tilted block, its lower half filled.
            let pts = [at(0.35, 0.05), at(0.95, 0.45), at(0.6, 0.95), at(0.05, 0.55)];
            let mid = [at(0.2, 0.3), at(0.775, 0.7)];
            p.add(egui::Shape::convex_polygon(
                vec![mid[0], mid[1], pts[2], pts[3]],
                c,
                Stroke::NONE,
            ));
            p.add(egui::Shape::closed_line(pts.to_vec(), s));
        }
    }
}

/// A curved arrow: anticlockwise for undo, mirrored for redo.
fn undo_icon(p: &Painter, r: Rect, redo: bool, c: Color32) {
    let flip = |x: f32| if redo { r.right() - (x - r.left()) } else { x };
    let center = pos2(r.center().x, r.center().y + r.height() * 0.15);
    let radius = r.width() * 0.38;
    let pts: Vec<_> = (0..=10)
        .map(|i| {
            let a = std::f32::consts::PI * (1.0 + i as f32 / 10.0);
            pos2(flip(center.x + radius * a.cos()), center.y + radius * a.sin())
        })
        .collect();
    let start = pts[0];
    p.add(egui::Shape::line(pts, Stroke::new(1.6, c)));
    let k = r.width() * 0.25;
    let dx = if redo { -1.0 } else { 1.0 };
    p.add(egui::Shape::convex_polygon(
        vec![
            pos2(start.x - k * 0.6 * dx, start.y - k * 0.6),
            pos2(start.x + k * 0.6 * dx, start.y - k * 0.6),
            pos2(start.x, start.y + k * 0.5),
        ],
        c,
        Stroke::NONE,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_map_to_their_keys() {
        for t in Tool::ALL {
            assert_eq!(Tool::from_command(t.command()), Some(t));
        }
        assert_eq!(Tool::from_command(CommandId::TogglePlay), None);
    }
}
