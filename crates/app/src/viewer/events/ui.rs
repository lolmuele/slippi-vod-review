//! The side panel's "Events" section: per event type, with its count and colour, whether it's on
//! the timeline and whether it pops up in the view (I.1); a row per type, one combined row or a
//! row per player, buttons for all / none / the defaults, and the
//! list of the shown events (filterable; click to watch, right-click to make a marker, or make
//! markers for every listed event at once).

use super::{Detection, EventLayout, EventPrefs, TabEvents, color32, in_registry_order, matches, watch_from};
use eframe::egui::{self, Color32, Id, RichText, Ui};
use svr_analysis::events::{EVENT_TYPES, event_type};
use svr_core::Frame;
use svr_core::consts::format_frame_time;
use svr_core::types::GameEvent;

/// What the user asked for in the section.
#[derive(Clone, Debug, PartialEq)]
pub enum EventsAction {
    /// Make the types shown now the default for new tabs (saved in the settings).
    SaveAsDefault {
        timeline: Vec<String>,
        popups: Vec<String>,
    },
    /// Seek here (an event, from a little before).
    Watch(Frame),
    /// A marker on this event, opened in the editor to name it.
    CreateMarker(GameEvent),
    /// A marker on each of these events.
    CreateMarkers(Vec<GameEvent>),
}

/// Where the replay is, for the list (its "you are here" row and where clicks seek).
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub frame: Frame,
    pub first: Frame,
    pub lead_in: Frame,
}

/// Key under which the list's row `index` (of the filtered list) stores its rect in egui's temp
/// data, so tests can click it.
pub fn row_id(list: Id, index: usize) -> Id {
    list.with(("row", index))
}

/// Show the section; changes to the tab's choices are applied to `events` directly.
/// `has_marker` says whether a frame already has a marker (making one there does nothing).
pub fn section(
    ui: &mut Ui,
    id: Id,
    events: &mut TabEvents,
    prefs: &EventPrefs,
    place: Option<Place>,
    has_marker: &dyn Fn(Frame) -> bool,
) -> Vec<EventsAction> {
    let mut out = Vec::new();
    ui.weak("What happened in the game. Tick what you want on the timeline, or popping up in the view.");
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
    let popups = events.popup_types(prefs);
    let ready = matches!(events.detection, Detection::Ready(..));
    let mut changes = Vec::new();
    egui::Grid::new(id.with("types"))
        .num_columns(3)
        .spacing([10.0, 2.0])
        .show(ui, |ui| {
            ui.label("");
            ui.label(RichText::new("Timeline").small().weak())
                .on_hover_text("Shown as a row (or in a row) under the view");
            ui.label(RichText::new("Pop-up").small().weak())
                .on_hover_text("Pops up in the corner of the view as it happens, for a moment");
            ui.end_row();
            for ty in &EVENT_TYPES {
                let n = counts.get(ty.id).copied().unwrap_or(0);
                ui.horizontal(|ui| {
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
                    let r = ui
                        .add(egui::Label::new(text).sense(egui::Sense::click()))
                        .on_hover_text(ty.description);
                    if ready && n > 0 {
                        r.context_menu(|ui| {
                            if ui
                                .button(format!("Create markers for all {n} ({})", ty.name))
                                .clicked()
                            {
                                let all = events.events().map(|e| e.as_slice()).unwrap_or_default();
                                let of_type = all.iter().filter(|e| e.kind == ty.id).cloned().collect();
                                out.push(EventsAction::CreateMarkers(of_type));
                            }
                        });
                    }
                });
                let mut on = enabled.iter().any(|id| id == ty.id);
                if ui
                    .checkbox(&mut on, "")
                    .on_hover_text(format!("{} on the timeline", ty.name))
                    .changed()
                {
                    changes.push((ty.id, false, on));
                }
                let mut pop = popups.iter().any(|id| id == ty.id);
                if ui
                    .checkbox(&mut pop, "")
                    .on_hover_text(format!("{} pops up in the view", ty.name))
                    .changed()
                {
                    changes.push((ty.id, true, pop));
                }
                ui.end_row();
            }
        });
    for (id, popup, on) in changes {
        if popup {
            events.set_popup(prefs, id, on);
        } else {
            events.set_enabled(prefs, id, on);
        }
    }
    ui.horizontal(|ui| {
        ui.label("Timeline rows:");
        for layout in EventLayout::ALL {
            ui.selectable_value(&mut events.layout, layout, layout.name())
                .on_hover_text(layout.description());
        }
    });
    ui.horizontal_wrapped(|ui| {
        if ui
            .small_button("All")
            .on_hover_text("Every type on the timeline")
            .clicked()
        {
            events.set_all(EVENT_TYPES.iter().map(|t| t.id.to_string()).collect());
        }
        if ui
            .small_button("None")
            .on_hover_text("No type on the timeline")
            .clicked()
        {
            events.set_all(Vec::new());
        }
        if ui
            .small_button("Defaults")
            .on_hover_text("The types new tabs show, on the timeline and as pop-ups")
            .clicked()
        {
            events.set_all(prefs.defaults.clone());
            events.set_popups(prefs.popup_defaults.clone());
        }
        let timeline = events.enabled(prefs);
        let popups = events.popup_types(prefs);
        let differs = timeline != in_registry_order(&prefs.defaults)
            || popups != in_registry_order(&prefs.popup_defaults);
        if ui
            .add_enabled(differs, egui::Button::new("Save as default").small())
            .on_hover_text("New tabs will show these types, on the timeline and as pop-ups")
            .clicked()
        {
            out.push(EventsAction::SaveAsDefault { timeline, popups });
        }
    });
    if ready {
        ui.add_space(4.0);
        list(ui, id.with("list"), events, prefs, place, has_marker, &mut out);
    }
    out
}

/// The shown events, filtered, from the first to the last.
fn list(
    ui: &mut Ui,
    id: Id,
    events: &mut TabEvents,
    prefs: &EventPrefs,
    place: Option<Place>,
    has_marker: &dyn Fn(Frame) -> bool,
    out: &mut Vec<EventsAction>,
) {
    ui.horizontal(|ui| {
        ui.label("Find");
        ui.add(
            egui::TextEdit::singleline(&mut events.filter)
                .id(id.with("filter"))
                .hint_text("player, move, type…")
                .desired_width(f32::INFINITY),
        )
        .on_hover_text("Shows the events whose description has every word typed here");
    });
    let shown: Vec<GameEvent> = events
        .shown(prefs)
        .into_iter()
        .filter(|e| matches(e, &events.filter))
        .cloned()
        .collect();
    if shown.is_empty() {
        let why = if events.enabled(prefs).is_empty() {
            "Tick a type above to list its events."
        } else if events.filter.trim().is_empty() {
            "No events of the ticked types in this game."
        } else {
            "No event matches."
        };
        ui.label(RichText::new(why).weak());
    }
    // "You are here": the last event started (watched from) at or before the playhead.
    let here = place.and_then(|p| {
        shown
            .iter()
            .rposition(|e| watch_from(e, p.lead_in, p.first) <= p.frame)
    });
    let row_h = ui.spacing().interact_size.y;
    egui::ScrollArea::vertical()
        .id_salt(id.with("scroll"))
        .max_height(row_h * 10.0)
        // Inside the side panel's own scrolling, the space left on screen can be a row or two:
        // keep up to ten rows tall regardless (the panel scrolls to show them).
        .min_scrolled_height(row_h * shown.len().clamp(1, 10) as f32)
        .auto_shrink([false, true])
        .show_rows(ui, row_h, shown.len(), |ui, rows| {
            for i in rows {
                let e = &shown[i];
                ui.horizontal(|ui| {
                    let ty = event_type(&e.kind);
                    let colour = ty.map_or(Color32::GRAY, |t| color32(t.color));
                    let (rect, _) = ui.allocate_exact_size(egui::vec2(6.0, 14.0), egui::Sense::hover());
                    ui.painter().rect_filled(rect, 2.0, colour);
                    let text = format!("{}  {}", format_frame_time(e.frame_start), e.label);
                    let r = ui.add(egui::Button::selectable(here == Some(i), text).truncate());
                    ui.ctx().data_mut(|d| d.insert_temp(row_id(id, i), r.rect));
                    let kind = ty.map_or(e.kind.as_str(), |t| t.name);
                    let marked = has_marker(e.frame_start);
                    let r = r.on_hover_text(format!(
                        "{}\n{kind}\nClick to watch it from a little before; right-click to make a marker{}",
                        e.label,
                        if marked { " (this frame has one)" } else { "" }
                    ));
                    if r.clicked()
                        && let Some(p) = place
                    {
                        out.push(EventsAction::Watch(watch_from(e, p.lead_in, p.first)));
                    }
                    r.context_menu(|ui| {
                        if ui.button("Watch from a little before").clicked()
                            && let Some(p) = place
                        {
                            out.push(EventsAction::Watch(watch_from(e, p.lead_in, p.first)));
                        }
                        let make = ui
                            .add_enabled(!marked, egui::Button::new("Create marker here…"))
                            .on_hover_text("A marker on the event's first frame, named after it")
                            .on_disabled_hover_text("This frame already has a marker");
                        if make.clicked() {
                            out.push(EventsAction::CreateMarker(e.clone()));
                        }
                    });
                });
            }
        });
    ui.checkbox(&mut events.pause_markers, "Markers made here pause playback")
        .on_hover_text("Markers made from events get a pause action (change it in the marker's editor)");
    let n = shown.len();
    let bulk = ui
        .add_enabled(n > 0, egui::Button::new(format!("Create markers for these {n}")))
        .on_hover_text("A marker on each listed event (frames that have one are skipped)");
    ui.ctx().data_mut(|d| d.insert_temp(id.with("bulk"), bulk.rect));
    if bulk.clicked() {
        out.push(EventsAction::CreateMarkers(shown));
    }
    if let Some(note) = &events.note {
        ui.label(RichText::new(note).weak());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::viewer::events::Detection;
    use eframe::egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, pos2, vec2};
    use std::sync::Arc;
    use svr_core::settings::EventThresholds;

    fn ev(kind: &str, start: Frame, label: &str) -> GameEvent {
        GameEvent {
            kind: kind.into(),
            frame_start: start,
            frame_end: None,
            actor_port: Some(0),
            target_port: Some(1),
            label: label.into(),
            data: serde_json::Map::new(),
        }
    }

    struct Ui1 {
        ctx: egui::Context,
        events: TabEvents,
        prefs: EventPrefs,
        time: f64,
    }

    impl Ui1 {
        fn frame(&mut self, input: Vec<Event>) -> Vec<EventsAction> {
            self.time += 1.0 / 60.0;
            let raw = RawInput {
                time: Some(self.time),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(400.0, 1400.0))),
                events: input,
                ..Default::default()
            };
            let mut out = Vec::new();
            let place = Place {
                frame: 1000,
                first: -123,
                lead_in: 60,
            };
            let mut output = self.ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    out = section(
                        ui,
                        Id::unique("ev"),
                        &mut self.events,
                        &self.prefs,
                        Some(place),
                        &|f| f == 2000,
                    );
                });
            });
            output.textures_delta.clear();
            out
        }

        fn click(&mut self, key: Id) -> Vec<EventsAction> {
            let at = self.ctx.data(|d| d.get_temp::<Rect>(key)).expect("rect").center();
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(at)]);
            self.frame(vec![button(true)]);
            let out = self.frame(vec![button(false)]);
            self.time += 1.0;
            self.frame(vec![Event::PointerMoved(pos2(399.0, 1399.0))]);
            out
        }
    }

    #[test]
    fn list_watches_filters_and_makes_markers() {
        let all = vec![
            ev(
                "stock-taken",
                500,
                "Fox takes a stock from Marth (up smash, 120%)",
            ),
            ev("punish", 900, "Fox punishes Marth — 3 hits, 40%"),
            ev("stock-taken", 2000, "Marth takes a stock from Fox (fair, 90%)"),
        ];
        let mut ui = Ui1 {
            ctx: egui::Context::default(),
            events: TabEvents {
                detection: Detection::Ready(EventThresholds::default(), Arc::new(all.clone())),
                ..TabEvents::default()
            },
            prefs: EventPrefs {
                defaults: vec!["stock-taken".into()],
                ..EventPrefs::default()
            },
            time: 0.0,
        };
        ui.frame(Vec::new());
        ui.frame(Vec::new());
        let list = Id::unique("ev").with("list");
        // Only the shown type is listed; a row watches its event from a second before.
        assert_eq!(ui.click(row_id(list, 1)), [EventsAction::Watch(1940)]);
        assert!(ui.ctx.data(|d| d.get_temp::<Rect>(row_id(list, 2))).is_none());
        assert_eq!(
            ui.click(list.with("bulk")),
            [EventsAction::CreateMarkers(vec![all[0].clone(), all[2].clone()])]
        );
        ui.events.filter = "marth FOX up".into();
        ui.frame(Vec::new());
        assert_eq!(
            ui.click(list.with("bulk")),
            [EventsAction::CreateMarkers(vec![all[0].clone()])]
        );
    }
}
