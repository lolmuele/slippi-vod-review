//! Annotation layers (plan 3.2): every drawing belongs to a layer, and each layer has a rule for
//! when it is shown ([`Visibility`]), the view it was drawn over ([`LayerSource`]) and an on/off
//! switch (`hidden`). `H` hides every layer on top of that, without changing any of them.
//!
//! This module is pure: which layers show at a moment ([`Scene`]), and new layers' defaults.
//! The panel is [`ui`]; drawing into layers happens in the overlay.

pub mod ui;

use svr_core::Frame;
use svr_core::consts::format_frame_time;
use svr_core::types::{AnnotationLayer, LayerSource, Marker, Visibility, VisibleUntil};
use uuid::Uuid;

/// How long a layer made by drawing on a frame stays up by default: 3 s from that frame.
pub const AUTO_LAYER_FRAMES: Frame = 180;

/// The moment the overlay is drawn for.
#[derive(Clone, Copy, Debug)]
pub struct Scene<'a> {
    pub frame: Frame,
    pub playing: bool,
    /// The tab's markers (for layers bound to one).
    pub markers: &'a [Marker],
    /// The view on screen (`TwoD` until the video source of 6.3).
    pub source: LayerSource,
    /// Layers shown (`true`) or hidden (`false`) by marker actions (3.4), whatever their rule.
    pub forced: &'a [(Uuid, bool)],
    /// The marker new drawings are bound to (paused on it with binding on, 3.4).
    pub bind_to: Option<Uuid>,
}

impl Scene<'_> {
    /// Paused on `frame` over the 2D view, no markers.
    #[cfg(test)]
    pub const fn still(frame: Frame) -> Scene<'static> {
        Scene {
            frame,
            playing: false,
            markers: &[],
            source: LayerSource::TwoD,
            forced: &[],
            bind_to: None,
        }
    }
}

/// Whether `layer` is shown at `scene` (ignoring `H`, which the overlay applies). The eye and
/// the view come first, then a marker action's show / hide, then the layer's rule.
pub fn shown(layer: &AnnotationLayer, scene: &Scene) -> bool {
    if layer.hidden {
        return false;
    }
    if layer.source != LayerSource::Any && layer.source != scene.source {
        return false;
    }
    if let Some(&(_, on)) = scene.forced.iter().rev().find(|(id, _)| *id == layer.id) {
        return on;
    }
    rule_holds(&layer.visibility, scene)
}

/// Whether `layer` is bound to marker `marker_id` until playback resumes (3.4's binding).
pub fn bound_until_resume(layer: &AnnotationLayer, marker_id: Uuid) -> bool {
    layer.visibility
        == Visibility::Marker {
            marker_id,
            until: VisibleUntil::Resume,
        }
}

/// Undo and redo bring back drawings and deleted layers. A layer's name, rule, view, eye and place aren't
/// undo steps, so those of the layers in `now` stay as they are there.
pub fn keep_settings(layers: &mut [AnnotationLayer], now: &[AnnotationLayer]) {
    let places: Vec<usize> = (0..layers.len())
        .filter(|&i| now.iter().any(|n| n.id == layers[i].id))
        .collect();
    let in_order: Vec<AnnotationLayer> = now
        .iter()
        .filter_map(|n| {
            let l = layers.iter().find(|l| l.id == n.id)?;
            Some(AnnotationLayer {
                shapes: l.shapes.clone(),
                ..n.clone()
            })
        })
        .collect();
    for (i, layer) in places.into_iter().zip(in_order) {
        layers[i] = layer;
    }
}

fn rule_holds(rule: &Visibility, scene: &Scene) -> bool {
    let frame = scene.frame;
    match rule {
        Visibility::Manual { visible } => *visible,
        Visibility::Range { from, to } => (*from.min(to)..=*from.max(to)).contains(&frame),
        Visibility::Marker { marker_id, until } => {
            let Some(m) = scene.markers.iter().find(|m| m.id == *marker_id) else {
                return false; // the marker was deleted
            };
            if frame < m.frame {
                return false;
            }
            match until {
                // Up while paused on the marker; playing on hides it. A pause action (3.4) stops
                // playback exactly there.
                VisibleUntil::Resume => !scene.playing && frame == m.frame,
                VisibleUntil::NextMarker => {
                    let next = scene
                        .markers
                        .iter()
                        .filter(|o| o.frame > m.frame)
                        .map(|o| o.frame)
                        .min();
                    next.is_none_or(|n| frame < n)
                }
                VisibleUntil::Frame { frame: last } => frame <= *last,
            }
        }
    }
}

/// The layer drawing on `frame` makes when no layer to draw into is active:
/// "Drawing @ 0:21.13", shown for [`AUTO_LAYER_FRAMES`] from that frame, over the view on screen.
pub fn auto_layer(frame: Frame, source: LayerSource) -> AnnotationLayer {
    AnnotationLayer {
        id: Uuid::new_v4(),
        name: format!("Drawing @ {}", format_frame_time(frame)),
        source,
        visibility: Visibility::Range {
            from: frame,
            to: frame + AUTO_LAYER_FRAMES,
        },
        hidden: false,
        shapes: Vec::new(),
    }
}

/// The layer drawing makes while paused on `marker` with binding on (3.4): shown when playback
/// reaches the marker, hidden when it resumes.
pub fn marker_layer(marker: &Marker, source: LayerSource) -> AnnotationLayer {
    AnnotationLayer {
        id: Uuid::new_v4(),
        name: format!("Drawing @ {}", marker.label),
        source,
        visibility: Visibility::Marker {
            marker_id: marker.id,
            until: VisibleUntil::Resume,
        },
        hidden: false,
        shapes: Vec::new(),
    }
}

/// A short description of a layer's rule for the panel ("0:21.13 – 0:24.13", "with Marker 2").
pub fn rule_text(rule: &Visibility, markers: &[Marker]) -> String {
    match rule {
        Visibility::Manual { visible: true } => "always".into(),
        Visibility::Manual { visible: false } => "never".into(),
        Visibility::Range { from, to } => format!(
            "{} – {}",
            format_frame_time(*from.min(to)),
            format_frame_time(*from.max(to))
        ),
        Visibility::Marker { marker_id, until } => {
            let name = markers
                .iter()
                .find(|m| m.id == *marker_id)
                .map_or("a deleted marker", |m| m.label.as_str());
            let until = match until {
                VisibleUntil::Resume => "until play".to_string(),
                VisibleUntil::NextMarker => "until the next marker".to_string(),
                VisibleUntil::Frame { frame } => format!("until {}", format_frame_time(*frame)),
            };
            format!("at {name}, {until}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use svr_core::types::Rgba;

    fn marker(frame: Frame) -> Marker {
        Marker {
            id: Uuid::new_v4(),
            frame,
            label: format!("M{frame}"),
            color: Rgba::WHITE,
            note: None,
            actions: Vec::new(),
            take_over: None,
        }
    }

    fn layer(visibility: Visibility) -> AnnotationLayer {
        AnnotationLayer {
            visibility,
            ..auto_layer(0, LayerSource::Any)
        }
    }

    #[test]
    fn manual_range_hidden_and_source() {
        let at = |f| Scene::still(f);
        assert!(shown(&layer(Visibility::Manual { visible: true }), &at(5)));
        assert!(!shown(&layer(Visibility::Manual { visible: false }), &at(5)));
        let r = layer(Visibility::Range { from: 20, to: 10 });
        assert!(!shown(&r, &at(9)));
        assert!(
            shown(&r, &at(10)) && shown(&r, &at(20)),
            "inclusive, either order"
        );
        assert!(!shown(&r, &at(21)));
        let off = AnnotationLayer {
            hidden: true,
            ..layer(Visibility::Manual { visible: true })
        };
        assert!(!shown(&off, &at(5)), "the eye wins over the rule");
        let video = AnnotationLayer {
            source: LayerSource::Video,
            ..layer(Visibility::Manual { visible: true })
        };
        assert!(!shown(&video, &at(5)), "drawn over the video: not over 2D");
        assert!(shown(
            &video,
            &Scene {
                source: LayerSource::Video,
                ..at(5)
            }
        ));
    }

    #[test]
    fn bound_to_a_marker() {
        let (a, b) = (marker(100), marker(300));
        let markers = [b.clone(), a.clone()];
        let scene = |frame, playing| Scene {
            frame,
            playing,
            markers: &markers,
            ..Scene::still(0)
        };
        let until = |until| {
            layer(Visibility::Marker {
                marker_id: a.id,
                until,
            })
        };

        let resume = until(VisibleUntil::Resume);
        assert!(shown(&resume, &scene(100, false)), "paused on the marker");
        assert!(!shown(&resume, &scene(100, true)), "playing on hides it");
        assert!(!shown(&resume, &scene(101, false)));
        assert!(!shown(&resume, &scene(99, false)));

        let next = until(VisibleUntil::NextMarker);
        assert!(!shown(&next, &scene(99, false)));
        assert!(shown(&next, &scene(100, true)) && shown(&next, &scene(299, true)));
        assert!(!shown(&next, &scene(300, true)));
        let last = layer(Visibility::Marker {
            marker_id: b.id,
            until: VisibleUntil::NextMarker,
        });
        assert!(shown(&last, &scene(5000, true)), "no next marker: to the end");

        let to = until(VisibleUntil::Frame { frame: 150 });
        assert!(shown(&to, &scene(150, true)) && !shown(&to, &scene(151, true)));

        let gone = layer(Visibility::Marker {
            marker_id: Uuid::new_v4(),
            until: VisibleUntil::NextMarker,
        });
        assert!(!shown(&gone, &scene(200, false)), "its marker was deleted");
    }

    #[test]
    fn marker_actions_override_the_rule_but_not_the_eye_or_the_view() {
        let never = layer(Visibility::Manual { visible: false });
        let always = layer(Visibility::Manual { visible: true });
        let forced = [(never.id, true), (always.id, false)];
        let scene = Scene {
            forced: &forced,
            ..Scene::still(5)
        };
        assert!(shown(&never, &scene), "shown by an action");
        assert!(!shown(&always, &scene), "hidden by an action");
        let later = [(never.id, true), (never.id, false)];
        let scene2 = Scene {
            forced: &later,
            ..Scene::still(5)
        };
        assert!(!shown(&never, &scene2), "the last action wins");
        let off = AnnotationLayer {
            hidden: true,
            ..never.clone()
        };
        assert!(!shown(&off, &scene), "the eye still wins");
        let video = AnnotationLayer {
            source: LayerSource::Video,
            ..never
        };
        assert!(!shown(&video, &scene), "so does the view");
    }

    #[test]
    fn marker_layers_are_bound_until_resume() {
        let m = marker(100);
        let l = marker_layer(&m, LayerSource::TwoD);
        assert_eq!(l.name, "Drawing @ M100");
        assert!(bound_until_resume(&l, m.id));
        assert!(!bound_until_resume(&l, Uuid::new_v4()));
        assert!(!bound_until_resume(&auto_layer(100, LayerSource::TwoD), m.id));
        let markers = [m];
        let at = |frame, playing| Scene {
            frame,
            playing,
            markers: &markers,
            ..Scene::still(0)
        };
        assert!(shown(&l, &at(100, false)) && !shown(&l, &at(100, true)));
    }

    #[test]
    fn auto_layers_and_rule_texts() {
        let l = auto_layer(1234, LayerSource::TwoD);
        assert_eq!(l.name, "Drawing @ 0:21.13");
        assert_eq!(
            l.visibility,
            Visibility::Range {
                from: 1234,
                to: 1234 + AUTO_LAYER_FRAMES
            }
        );
        assert_eq!(rule_text(&l.visibility, &[]), "0:21.13 – 0:24.13");
        let m = marker(100);
        let rule = Visibility::Marker {
            marker_id: m.id,
            until: VisibleUntil::Resume,
        };
        assert_eq!(rule_text(&rule, &[m]), "at M100, until play");
        assert_eq!(rule_text(&rule, &[]), "at a deleted marker, until play");
    }
}
