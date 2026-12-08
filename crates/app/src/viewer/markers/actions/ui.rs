//! The "When playback reaches it" section of the marker editor: the marker's actions, each
//! editable and removable, and buttons to add more.

use crate::viewer::tab::transport::speed_label;
use eframe::egui::{self, Id, RichText, Ui};
use svr_core::consts::SPEED_PRESETS;
use svr_core::types::{Marker, MarkerAction};
use uuid::Uuid;

/// Longest auto-resume the editor offers, in seconds.
const MAX_RESUME_S: f32 = 60.0;

/// Key under which a control's rect is stored in egui's temp data, so tests can click it:
/// `"add-pause"`, `"add-show"`, `"add-hide"`, `"add-speed"`, or `("remove", index)` as
/// `remove-<index>`.
pub fn control_id(editor: Id, what: &str) -> Id {
    editor.with(("action", what))
}

fn remember(ui: &Ui, key: Id, r: &egui::Response) {
    ui.ctx().data_mut(|d| d.insert_temp(key, r.rect));
}

/// Edit `marker`'s actions; `layers` are the tab's layers (id, name), top first.
pub fn section(ui: &mut Ui, id: Id, marker: &mut Marker, layers: &[(Uuid, String)]) {
    ui.label(RichText::new("When playback reaches it").strong());
    if marker.actions.is_empty() {
        ui.label(RichText::new("Nothing happens yet.").weak());
    }
    let name = |layer: Uuid| {
        layers
            .iter()
            .find(|(l, _)| *l == layer)
            .map_or("a deleted layer".to_string(), |(_, n)| n.clone())
    };
    let mut remove = None;
    for (i, action) in marker.actions.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            match action {
                MarkerAction::Pause { auto_resume_after_ms } => {
                    ui.label("Pause");
                    let mut auto = auto_resume_after_ms.is_some();
                    if ui
                        .checkbox(&mut auto, "resume after")
                        .on_hover_text("Play on by itself after a while")
                        .changed()
                    {
                        *auto_resume_after_ms = auto.then_some(2000);
                    }
                    if let Some(ms) = auto_resume_after_ms {
                        let mut s = *ms as f32 / 1000.0;
                        let drag = egui::DragValue::new(&mut s)
                            .range(0.1..=MAX_RESUME_S)
                            .speed(0.1)
                            .max_decimals(2)
                            .suffix(" s");
                        if ui.add(drag).changed() {
                            *ms = (s * 1000.0).round() as u32;
                        }
                    }
                }
                MarkerAction::ShowLayer { layer_id } => {
                    ui.label("Show");
                    layer_choice(ui, id.with(("layer", i)), layer_id, layers, &name);
                }
                MarkerAction::HideLayer { layer_id } => {
                    ui.label("Hide");
                    layer_choice(ui, id.with(("layer", i)), layer_id, layers, &name);
                }
                MarkerAction::SetSpeed { speed } => {
                    ui.label("Play at");
                    egui::ComboBox::from_id_salt(id.with(("speed", i)))
                        .selected_text(speed_label(*speed))
                        .width(64.0)
                        .show_ui(ui, |ui| {
                            for p in SPEED_PRESETS {
                                ui.selectable_value(speed, p, speed_label(p));
                            }
                        });
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let r = ui.small_button("×");
                remember(ui, control_id(id, &format!("remove-{i}")), &r);
                if r.on_hover_text("Remove this action").clicked() {
                    remove = Some(i);
                }
            });
        });
    }
    if let Some(i) = remove {
        marker.actions.remove(i);
    }

    ui.horizontal_wrapped(|ui| {
        ui.label("Add:");
        let has_pause = marker
            .actions
            .iter()
            .any(|a| matches!(a, MarkerAction::Pause { .. }));
        let r = ui.add_enabled(!has_pause, egui::Button::new("Pause").small());
        remember(ui, control_id(id, "add-pause"), &r);
        if r.on_hover_text("Stop playback on this marker").clicked() {
            marker.actions.insert(
                0,
                MarkerAction::Pause {
                    auto_resume_after_ms: None,
                },
            );
        }
        let first = layers.first().map(|(l, _)| *l);
        let no_layers = "Draw something first: actions show and hide layers";
        for (what, label, tip) in [
            ("add-show", "Show", "Show a layer from here on"),
            ("add-hide", "Hide", "Hide a layer from here on"),
        ] {
            let r = ui.add_enabled(first.is_some(), egui::Button::new(label).small());
            remember(ui, control_id(id, what), &r);
            if r.on_hover_text(tip).on_disabled_hover_text(no_layers).clicked()
                && let Some(layer_id) = first
            {
                marker.actions.push(if what == "add-show" {
                    MarkerAction::ShowLayer { layer_id }
                } else {
                    MarkerAction::HideLayer { layer_id }
                });
            }
        }
        let r = ui.small_button("Speed");
        remember(ui, control_id(id, "add-speed"), &r);
        if r.on_hover_text("Change the playback speed").clicked() {
            marker.actions.push(MarkerAction::SetSpeed {
                speed: SPEED_PRESETS[1],
            });
        }
    });
}

fn layer_choice(
    ui: &mut Ui,
    id: Id,
    layer_id: &mut Uuid,
    layers: &[(Uuid, String)],
    name: &dyn Fn(Uuid) -> String,
) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(name(*layer_id))
        .width(150.0)
        .show_ui(ui, |ui| {
            for (l, n) in layers {
                ui.selectable_value(layer_id, *l, n);
            }
        });
}
