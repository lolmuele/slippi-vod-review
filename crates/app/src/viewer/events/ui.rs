//! The side panel's "Events" section: a checkbox per event type with its count and colour,
//! one track per type or one combined track, and buttons for all / none / the defaults.

use super::{Detection, EventPrefs, TabEvents, color32, in_registry_order};
use eframe::egui::{self, Color32, RichText, Ui};
use svr_analysis::events::EVENT_TYPES;

/// What the user changed in the section.
#[derive(Clone, Debug, PartialEq)]
pub enum EventsAction {
    /// Make the types shown now the default for new tabs (saved in the settings).
    SaveAsDefault(Vec<String>),
}

/// Show the section; changes to the tab's choices are applied to `events` directly.
pub fn section(ui: &mut Ui, events: &mut TabEvents, prefs: &EventPrefs) -> Vec<EventsAction> {
    let mut out = Vec::new();
    ui.heading("Events");
    match &events.detection {
        Detection::Idle | Detection::Waiting(_) => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Finding events…").weak());
            });
        }
        Detection::Failed(_, e) => {
            ui.colored_label(ui.visuals().warn_fg_color, format!("No events: {e}"));
        }
        Detection::Ready(..) => {}
    }
    let counts = events.counts();
    let enabled = events.enabled(prefs);
    let ready = matches!(events.detection, Detection::Ready(..));
    for ty in &EVENT_TYPES {
        let mut on = enabled.iter().any(|id| id == ty.id);
        let n = counts.get(ty.id).copied().unwrap_or(0);
        let changed = ui
            .horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 14.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, 2.0, color32(ty.color));
                let text = if ready {
                    format!("{} ({n})", ty.name)
                } else {
                    ty.name.to_string()
                };
                let text = if ready && n == 0 {
                    RichText::new(text).color(Color32::GRAY)
                } else {
                    RichText::new(text)
                };
                ui.checkbox(&mut on, text).on_hover_text(ty.description).changed()
            })
            .inner;
        if changed {
            events.set_enabled(prefs, ty.id, on);
        }
    }
    ui.checkbox(&mut events.combined, "One track for all types")
        .on_hover_text("Show the events in one timeline row, coloured by type, instead of a row per type");
    ui.horizontal_wrapped(|ui| {
        if ui.small_button("All").clicked() {
            events.set_all(EVENT_TYPES.iter().map(|t| t.id.to_string()).collect());
        }
        if ui.small_button("None").clicked() {
            events.set_all(Vec::new());
        }
        if ui
            .small_button("Defaults")
            .on_hover_text("The types new tabs show")
            .clicked()
        {
            events.set_all(prefs.defaults.clone());
        }
        let current = events.enabled(prefs);
        let differs = current != in_registry_order(&prefs.defaults);
        if ui
            .add_enabled(differs, egui::Button::new("Save as default").small())
            .on_hover_text("New tabs will show these types")
            .clicked()
        {
            out.push(EventsAction::SaveAsDefault(current));
        }
    });
    out
}
