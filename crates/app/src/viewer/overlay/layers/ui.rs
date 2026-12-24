//! The side panel's "Layers" section: one row per layer, top layer first, with its on/off
//! switch, name (click to make it the layer you draw into, double-click to rename), order and
//! delete; under the active layer, its visibility rule and the view it belongs to.

use super::{AUTO_LAYER_FRAMES, Scene, rule_text, shown};
use eframe::egui::{self, Id, RichText, Ui};
use svr_core::Frame;
use svr_core::consts::format_frame_time;
use svr_core::types::{AnnotationLayer, LayerSource, Marker, Visibility, VisibleUntil};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq)]
pub enum LayerAction {
    /// Draw into this layer from now on.
    Select(Uuid),
    SetHidden(Uuid, bool),
    Rename(Uuid, String),
    /// Move up (towards the top, drawn over the others) or down.
    Raise(Uuid),
    Lower(Uuid),
    Delete(Uuid),
    SetVisibility(Uuid, Visibility),
    SetSource(Uuid, LayerSource),
}

/// What the panel needs besides the layers.
pub struct PanelState<'a> {
    pub active: Option<Uuid>,
    pub scene: &'a Scene<'a>,
    /// `false` while `H` hides everything.
    pub all_visible: bool,
    pub hide_key: Option<String>,
}

/// Key under which a row's control (`"eye"`, `"name"`, `"up"`, `"down"`, `"delete"`) stores its
/// rect in egui's temp data, so tests can click it.
pub fn row_id(panel: Id, layer: Uuid, what: &str) -> Id {
    panel.with((layer, what))
}

fn remember(ui: &Ui, key: Id, r: &egui::Response) {
    ui.ctx().data_mut(|d| d.insert_temp(key, r.rect));
}

/// The rule chosen in the "Shown" box.
#[derive(Clone, Copy, PartialEq, Eq)]
enum RuleKind {
    Always,
    Range,
    Marker,
}

pub fn panel(
    ui: &mut Ui,
    id: Id,
    layers: &[AnnotationLayer],
    state: &PanelState,
    renaming: &mut Option<(Uuid, String)>,
) -> Vec<LayerAction> {
    let mut out = Vec::new();
    if !state.all_visible {
        let text = match &state.hide_key {
            Some(k) => format!("All drawings are hidden ({k} shows them)."),
            None => "All drawings are hidden.".to_string(),
        };
        ui.colored_label(ui.visuals().warn_fg_color, text);
    }
    if layers.is_empty() {
        ui.label(
            RichText::new(
                "No drawings yet. D starts drawing; what you draw shows for 3 seconds from that frame. Its layer is then listed here, to change when it shows.",
            )
            .weak(),
        );
        return out;
    }
    let count = layers.len();
    for (pos, layer) in layers.iter().enumerate().rev() {
        let active = state.active == Some(layer.id);
        let now = shown(layer, state.scene);
        ui.horizontal(|ui| {
            // Buttons first (right to left), so a long name is cut short instead of covering them.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let del = ui.small_button("×");
                remember(ui, row_id(id, layer.id, "delete"), &del);
                if del.on_hover_text("Delete it (undo brings it back)").clicked() {
                    out.push(LayerAction::Delete(layer.id));
                }
                let down = ui.add_enabled(pos > 0, egui::Button::new("Down").small());
                remember(ui, row_id(id, layer.id, "down"), &down);
                if down.on_hover_text("Move down (under the others)").clicked() {
                    out.push(LayerAction::Lower(layer.id));
                }
                let up = ui.add_enabled(pos + 1 < count, egui::Button::new("Up").small());
                remember(ui, row_id(id, layer.id, "up"), &up);
                if up.on_hover_text("Move up (over the others)").clicked() {
                    out.push(LayerAction::Raise(layer.id));
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                    let mut on = !layer.hidden;
                    let eye = ui.checkbox(&mut on, "");
                    remember(ui, row_id(id, layer.id, "eye"), &eye);
                    if eye.on_hover_text("Show or hide this layer").changed() {
                        out.push(LayerAction::SetHidden(layer.id, !on));
                    }
                    if let Some(tag) = other_view_tag(layer.source, state.scene.source) {
                        let warn = ui.visuals().warn_fg_color;
                        let r = ui.label(RichText::new(tag).small().color(warn));
                        remember(ui, row_id(id, layer.id, "other-view"), &r);
                        r.on_hover_text(format!(
                            "Drawn over the {tag} view: hidden over this one (the camera differs, so it \
                             wouldn't point at the same things). Switch views (V) or set \"Over\" to \
                             \"any view\"."
                        ));
                    }
                    match renaming {
                        Some((rid, text)) if *rid == layer.id => {
                            let r = ui.add(egui::TextEdit::singleline(text).desired_width(140.0));
                            if !r.has_focus() && !r.lost_focus() && !r.gained_focus() {
                                r.request_focus();
                            }
                            if r.lost_focus() {
                                let escape = ui.input(|i| i.key_pressed(egui::Key::Escape));
                                if !escape && !text.trim().is_empty() {
                                    out.push(LayerAction::Rename(layer.id, text.trim().to_string()));
                                }
                                *renaming = None;
                            }
                        }
                        _ => {
                            let mut name = RichText::new(&layer.name);
                            if !now {
                                name = name.weak();
                            }
                            let r = ui.selectable_label(active, name);
                            remember(ui, row_id(id, layer.id, "name"), &r);
                            let hover = format!(
                                "{}\n{} ({} shape{}). {}. Click to draw into it, double-click to rename.",
                                layer.name,
                                if now { "Shown now" } else { "Not shown now" },
                                layer.shapes.len(),
                                if layer.shapes.len() == 1 { "" } else { "s" },
                                rule_text(&layer.visibility, state.scene.markers)
                            );
                            let r = r.on_hover_text(hover);
                            if r.double_clicked() {
                                *renaming = Some((layer.id, layer.name.clone()));
                            } else if r.clicked() {
                                out.push(LayerAction::Select(layer.id));
                            }
                        }
                    }
                });
            });
        });
        if active {
            ui.indent(id.with((layer.id, "details")), |ui| {
                details(ui, id, layer, state.scene, &mut out);
            });
        }
    }
    out
}

/// The rule and view of the active layer.
fn details(ui: &mut Ui, id: Id, layer: &AnnotationLayer, scene: &Scene, out: &mut Vec<LayerAction>) {
    let frame = scene.frame;
    let markers = scene.markers;
    let kind = match layer.visibility {
        Visibility::Manual { .. } => RuleKind::Always,
        Visibility::Range { .. } => RuleKind::Range,
        Visibility::Marker { .. } => RuleKind::Marker,
    };
    ui.horizontal(|ui| {
        ui.label("Shown");
        let mut chosen = kind;
        egui::ComboBox::from_id_salt(id.with((layer.id, "rule")))
            .selected_text(match kind {
                RuleKind::Always => "always",
                RuleKind::Range => "for frames",
                RuleKind::Marker => "with a marker",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut chosen, RuleKind::Always, "always");
                ui.selectable_value(&mut chosen, RuleKind::Range, "for frames");
                ui.add_enabled_ui(!markers.is_empty(), |ui| {
                    ui.selectable_value(&mut chosen, RuleKind::Marker, "with a marker")
                        .on_disabled_hover_text("Add a marker first (M)");
                });
            });
        if chosen != kind {
            let rule = match chosen {
                RuleKind::Always => Some(Visibility::Manual { visible: true }),
                RuleKind::Range => Some(Visibility::Range {
                    from: frame,
                    to: frame + AUTO_LAYER_FRAMES,
                }),
                RuleKind::Marker => nearest_marker(markers, frame).map(|m| Visibility::Marker {
                    marker_id: m.id,
                    until: VisibleUntil::Resume,
                }),
            };
            if let Some(rule) = rule {
                out.push(LayerAction::SetVisibility(layer.id, rule));
            }
        }
    });
    match &layer.visibility {
        Visibility::Manual { .. } => {}
        Visibility::Range { from, to } => {
            let (mut a, mut b) = (*from, *to);
            let mut changed = false;
            changed |= frame_row(ui, "from", &mut a, frame);
            changed |= frame_row(ui, "to", &mut b, frame);
            if changed {
                out.push(LayerAction::SetVisibility(
                    layer.id,
                    Visibility::Range { from: a, to: b },
                ));
            }
        }
        Visibility::Marker { marker_id, until } => {
            let (mut m, mut u) = (*marker_id, *until);
            ui.horizontal(|ui| {
                ui.label("at");
                let current = markers.iter().find(|x| x.id == m);
                egui::ComboBox::from_id_salt(id.with((layer.id, "marker")))
                    .selected_text(current.map_or("(deleted)".to_string(), marker_text))
                    .show_ui(ui, |ui| {
                        let mut sorted: Vec<&Marker> = markers.iter().collect();
                        sorted.sort_by_key(|x| x.frame);
                        for x in sorted {
                            ui.selectable_value(&mut m, x.id, marker_text(x));
                        }
                    });
            });
            ui.horizontal(|ui| {
                let kind = |u: &VisibleUntil| match u {
                    VisibleUntil::Resume => 0,
                    VisibleUntil::NextMarker => 1,
                    VisibleUntil::Frame { .. } => 2,
                };
                let mut k = kind(&u);
                egui::ComboBox::from_id_salt(id.with((layer.id, "until")))
                    .selected_text(["until play", "until the next marker", "until a frame"][k])
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut k, 0, "until play");
                        ui.selectable_value(&mut k, 1, "until the next marker");
                        ui.selectable_value(&mut k, 2, "until a frame");
                    });
                if k != kind(&u) {
                    let start = markers.iter().find(|x| x.id == m).map_or(frame, |x| x.frame);
                    u = match k {
                        0 => VisibleUntil::Resume,
                        1 => VisibleUntil::NextMarker,
                        _ => VisibleUntil::Frame {
                            frame: start + AUTO_LAYER_FRAMES,
                        },
                    };
                }
            });
            if let VisibleUntil::Frame { frame: f } = &mut u {
                frame_row(ui, "last", f, frame);
            }
            if (m, u) != (*marker_id, *until) {
                out.push(LayerAction::SetVisibility(
                    layer.id,
                    Visibility::Marker {
                        marker_id: m,
                        until: u,
                    },
                ));
            }
        }
    }
    ui.horizontal(|ui| {
        ui.label("Over");
        let mut s = layer.source;
        egui::ComboBox::from_id_salt(id.with((layer.id, "source")))
            .selected_text(source_text(s))
            .show_ui(ui, |ui| {
                for v in [
                    LayerSource::Any,
                    LayerSource::TwoD,
                    LayerSource::ThreeD,
                    LayerSource::Video,
                ] {
                    ui.selectable_value(&mut s, v, source_text(v));
                }
            })
            .response
            .on_hover_text("The view this layer was drawn for: it only shows over that one");
        if s != layer.source {
            out.push(LayerAction::SetSource(layer.id, s));
        }
    });
}

/// A frame field with a "now" button; returns whether it changed.
fn frame_row(ui: &mut Ui, label: &str, value: &mut Frame, now: Frame) -> bool {
    ui.horizontal(|ui| {
        ui.label(label);
        let mut changed = ui
            .add(
                egui::DragValue::new(value)
                    .range(svr_core::consts::FIRST_FRAME..=svr_core::session::MAX_FRAME)
                    .custom_formatter(|v, _| format!("{} ({v})", format_frame_time(v as Frame))),
            )
            .changed();
        if ui
            .small_button("now")
            .on_hover_text("Set to the frame on screen")
            .clicked()
        {
            *value = now;
            changed = true;
        }
        changed
    })
    .inner
}

fn marker_text(m: &Marker) -> String {
    format!("{} ({})", m.label, format_frame_time(m.frame))
}

/// The tag for a layer drawn over another view than the one on screen (6.4), if it is.
pub fn other_view_tag(layer: LayerSource, on_screen: LayerSource) -> Option<&'static str> {
    (layer != LayerSource::Any && layer != on_screen).then(|| source_text(layer))
}

fn source_text(s: LayerSource) -> &'static str {
    match s {
        LayerSource::Any => "any view",
        LayerSource::TwoD => "2D",
        LayerSource::ThreeD => "3D",
        LayerSource::Video => "HQ video",
    }
}

/// The marker at or before `frame` that is closest, else the first after it.
fn nearest_marker(markers: &[Marker], frame: Frame) -> Option<&Marker> {
    markers
        .iter()
        .filter(|m| m.frame <= frame)
        .max_by_key(|m| m.frame)
        .or_else(|| markers.iter().min_by_key(|m| m.frame))
}

#[cfg(test)]
mod tests {
    use super::*;
    use svr_core::types::Rgba;

    #[test]
    fn layers_drawn_over_the_other_view_are_tagged() {
        use LayerSource::{Any, ThreeD, TwoD, Video};
        assert_eq!(other_view_tag(TwoD, ThreeD), Some("2D"));
        assert_eq!(other_view_tag(ThreeD, TwoD), Some("3D"));
        assert_eq!(other_view_tag(Video, TwoD), Some("HQ video"));
        assert_eq!(other_view_tag(TwoD, Video), Some("2D"));
        assert_eq!(other_view_tag(TwoD, TwoD), None);
        assert_eq!(other_view_tag(Any, Video), None);
    }

    #[test]
    fn labels_have_glyphs() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
        out.textures_delta.clear();
        // (The default fonts have ← → but no ↑ ↓, hence "Up" / "Down".)
        for s in ["×", "–"] {
            assert!(
                ctx.fonts_mut(|f| f.has_glyphs(&egui::FontId::proportional(13.0), s)),
                "{s}"
            );
        }
    }

    #[test]
    fn nearest_marker_prefers_the_one_before() {
        let m = |frame| Marker {
            id: Uuid::new_v4(),
            frame,
            label: String::new(),
            color: Rgba::WHITE,
            note: None,
            actions: Vec::new(),
            take_over: None,
        };
        let ms = [m(500), m(100), m(300)];
        assert_eq!(nearest_marker(&ms, 400).unwrap().frame, 300);
        assert_eq!(nearest_marker(&ms, 50).unwrap().frame, 100);
        assert!(nearest_marker(&[], 50).is_none());
    }
}
