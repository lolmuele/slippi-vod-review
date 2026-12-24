//! The markers' side-panel list and their editor window.

use super::{Markers, color32, rgba};
use eframe::egui::{self, Id, RichText, Sense, Ui};
use svr_core::Frame;
use svr_core::consts::format_frame_time;
use uuid::Uuid;

/// What the user asked for in the list or the editor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MarkerAction {
    Jump(Frame),
    Edit(Uuid),
    Delete(Uuid),
}

/// Key under which a row's button (`"jump"`, `"edit"`, `"delete"`) stores its rect in egui's
/// temp data, so tests can click it.
pub fn row_id(list: Id, marker: Uuid, what: &str) -> Id {
    list.with((marker, what))
}

fn remember(ui: &Ui, key: Id, r: &egui::Response) {
    ui.ctx().data_mut(|d| d.insert_temp(key, r.rect));
}

/// Room the Edit and × buttons of a row take.
const BUTTONS_W: f32 = 64.0;

/// The side panel's list: markers sorted by frame, each with jump, edit and delete. `layers`
/// (id, name) name the layers in the hover text's actions.
pub fn list(
    ui: &mut Ui,
    id: Id,
    markers: &Markers,
    add_key: Option<&str>,
    layers: &[(Uuid, String)],
) -> Vec<MarkerAction> {
    let mut out = Vec::new();
    if markers.is_empty() {
        let hint = match add_key {
            Some(k) => format!("No markers yet. {k} adds one on the frame you see."),
            None => "No markers yet.".to_string(),
        };
        ui.label(RichText::new(hint).weak());
        return out;
    }
    for i in markers.sorted() {
        let m = &markers.all()[i];
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 5.0, color32(m.color));
            let text = format!("{}  {}", format_frame_time(m.frame), m.label);
            // Leave room for Edit and ×: long labels (made from events) are cut short.
            let width = (ui.available_width() - BUTTONS_W).max(40.0);
            let jump = ui
                .allocate_ui(egui::vec2(width, ui.spacing().interact_size.y), |ui| {
                    ui.add(egui::Button::selectable(false, text).truncate())
                })
                .inner;
            remember(ui, row_id(id, m.id, "jump"), &jump);
            let note = m.note.clone().filter(|n| !n.is_empty());
            let mut tip = format!("{}\n{}", m.label, note.as_deref().unwrap_or("Jump here"));
            if !m.actions.is_empty() {
                let name = |l: Uuid| layers.iter().find(|(i, _)| *i == l).map(|(_, n)| n.clone());
                let what = super::actions::summary(&m.actions, name);
                tip = format!("{tip}\nWhen reached: {what}");
            }
            if let Some(point) = &m.take_over {
                tip = format!("{tip}\nPrepared: {}", crate::app::takeover::summary(point));
            }
            let jump = jump.on_hover_text(tip);
            if jump.clicked() {
                out.push(MarkerAction::Jump(m.frame));
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let del = ui.small_button("×");
                remember(ui, row_id(id, m.id, "delete"), &del);
                if del.on_hover_text("Delete").clicked() {
                    out.push(MarkerAction::Delete(m.id));
                }
                let edit = ui.small_button("Edit");
                remember(ui, row_id(id, m.id, "edit"), &edit);
                if edit
                    .on_hover_text("Change its name, colour and note, and what happens there")
                    .clicked()
                {
                    out.push(MarkerAction::Edit(m.id));
                }
            });
        });
    }
    out
}

/// The editor window for marker `editing`; sets it to `None` when closed. Changes apply as
/// they are typed. `layers` (id, name; top first) are what show / hide actions can pick.
pub fn editor(
    ctx: &egui::Context,
    id: Id,
    markers: &mut Markers,
    editing: &mut Option<Uuid>,
    layers: &[(Uuid, String)],
) -> Vec<MarkerAction> {
    let mut out = Vec::new();
    let Some(marker_id) = *editing else {
        return out;
    };
    let Some(m) = markers.get_mut(marker_id) else {
        *editing = None;
        return out;
    };
    let mut open = true;
    let mut close = false;
    egui::Window::new("Edit marker")
        .id(id.with("editor"))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_width(320.0)
        .show(ctx, |ui| {
            egui::Grid::new(id.with("editor-grid"))
                .num_columns(2)
                .show(ui, |ui| {
                    ui.label("Name");
                    // Ids per marker: egui keeps the undo history by id, and `Ctrl+Z` must not
                    // bring in another marker's text.
                    ui.add(egui::TextEdit::singleline(&mut m.label).id(id.with(("editor-label", marker_id))));
                    ui.end_row();
                    ui.label("Colour");
                    let mut c = color32(m.color);
                    if ui.color_edit_button_srgba(&mut c).changed() {
                        m.color = rgba(c);
                    }
                    ui.end_row();
                    ui.label("Frame");
                    ui.label(format!("{} · frame {}", format_frame_time(m.frame), m.frame));
                    ui.end_row();
                });
            ui.label("Note");
            let mut note = m.note.clone().unwrap_or_default();
            if ui
                .add(
                    egui::TextEdit::multiline(&mut note)
                        .id(id.with(("editor-note", marker_id)))
                        .desired_rows(3)
                        .desired_width(f32::INFINITY),
                )
                .changed()
            {
                m.note = (!note.is_empty()).then_some(note);
            }
            ui.separator();
            super::actions::ui::section(ui, id.with("editor-actions"), m, layers);
            if let Some(point) = m.take_over {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(format!(
                        "{} from here (T), {} frames of lead-in",
                        crate::app::takeover::summary(&point),
                        point.lead_in
                    ));
                    if ui
                        .small_button("×")
                        .on_hover_text("Forget the take-over")
                        .clicked()
                    {
                        m.take_over = None;
                    }
                });
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Jump here").clicked() {
                    out.push(MarkerAction::Jump(m.frame));
                }
                if ui.button("Delete").clicked() {
                    out.push(MarkerAction::Delete(m.id));
                    close = true;
                }
                if ui.button("Done").clicked() {
                    close = true;
                }
            });
        });
    if !open || close {
        *editing = None;
    }
    out
}
