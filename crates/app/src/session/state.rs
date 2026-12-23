//! What a saved tab holds beyond the core model, and when a tab or session has unsaved changes
//! (4.1). Pure: no egui, no files.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::Path;
use svr_core::types::{AnnotationLayer, Marker, SourceKind, VerdictReview, ViewerTabState};
use uuid::Uuid;

/// The 2D camera, as saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Camera {
    #[default]
    Fixed,
    Follow,
}

/// A tab's display options and switches, saved in `ViewState::display`. Missing or unreadable
/// values take the defaults a new tab has.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TabDisplay {
    pub camera: Camera,
    pub show_hud: bool,
    pub show_action_names: bool,
    pub show_items: bool,
    pub side_panel: bool,
    /// Marker actions run during playback (3.4).
    pub markers_armed: bool,
    /// New drawings are bound to the marker paused on (3.4).
    pub bind_drawings: bool,
    /// Marker notes are shown as captions while presenting (3.5).
    pub captions: bool,
    /// Events on one combined timeline track instead of one per type (5.2).
    pub combined_events: bool,
    /// Events on a row per player with their stock losses (I.1); wins over `combined_events`.
    pub events_by_player: bool,
    /// The user switched every event type off. Otherwise an empty `enabled_event_types` means
    /// the tab shows the settings' defaults (as tabs saved before 5.2 do) (5.2).
    pub no_event_types: bool,
    /// The players' mistakes on the timeline (9.7).
    pub mistake_rows: bool,
    /// A mistake's evidence over the view, with the player's controller (9.7).
    pub mistake_notes: bool,
}

impl Default for TabDisplay {
    fn default() -> Self {
        Self {
            camera: Camera::Fixed,
            show_hud: true,
            show_action_names: false,
            show_items: true,
            side_panel: true,
            markers_armed: true,
            bind_drawings: false,
            captions: true,
            combined_events: false,
            events_by_player: false,
            no_event_types: false,
            mistake_rows: true,
            mistake_notes: true,
        }
    }
}

impl TabDisplay {
    /// Read from a saved tab: each known key that holds a value of the right type is used,
    /// anything else keeps its default.
    pub fn from_map(map: &Map<String, Value>) -> Self {
        let mut out = Self::default();
        let Ok(Value::Object(mut defaults)) = serde_json::to_value(out) else {
            return out;
        };
        for (k, v) in defaults.iter_mut() {
            if let Some(saved) = map.get(k) {
                let mut one = Map::new();
                one.insert(k.clone(), saved.clone());
                // A key at a time, so one bad value doesn't reset the others.
                if serde_json::from_value::<TabDisplay>(Value::Object(one)).is_ok() {
                    *v = saved.clone();
                }
            }
        }
        if let Ok(d) = serde_json::from_value(Value::Object(defaults)) {
            out = d;
        }
        out
    }

    /// `base` (what the tab was opened with, which may hold keys from a newer version) with
    /// these options written over it.
    pub fn merge_into(&self, base: &Map<String, Value>) -> Map<String, Value> {
        let mut out = base.clone();
        if let Ok(Value::Object(mine)) = serde_json::to_value(self) {
            out.extend(mine);
        }
        out
    }
}

/// Key in a tab's `display` map for the event types it pops up in the view (I.1): a list of
/// ids; missing = the settings' defaults. Kept out of [`TabDisplay`], which holds flags.
pub const POPUP_KEY: &str = "popup_event_types";

/// The pop-up types a tab's `display` map holds (`None`: missing or unreadable → the defaults).
pub fn popup_types_in(display: &Map<String, Value>) -> Option<Vec<String>> {
    serde_json::from_value(display.get(POPUP_KEY)?.clone()).ok()
}

/// `display` with the pop-up types written in (or removed, for the defaults).
pub fn with_popup_types(mut display: Map<String, Value>, types: Option<Vec<String>>) -> Map<String, Value> {
    match types {
        Some(t) => {
            display.insert(POPUP_KEY.to_string(), Value::from(t));
        }
        None => {
            display.remove(POPUP_KEY);
        }
    }
    display
}

/// A tab as it was last saved (or opened from a session).
#[derive(Clone, Debug, PartialEq)]
pub struct Baseline {
    pub state: ViewerTabState,
    pub display: TabDisplay,
}

impl Baseline {
    pub fn new(state: ViewerTabState) -> Self {
        let display = TabDisplay::from_map(&state.view.display);
        Self { state, display }
    }
}

/// The parts of an open tab that count as its content, borrowed (checked every frame).
pub struct TabContent<'a> {
    /// The replay shown (a replay found somewhere else (4.2) is a change to save).
    pub replay: &'a Path,
    /// The name the user gave the tab, if any.
    pub custom_title: Option<&'a str>,
    pub markers: &'a [Marker],
    pub layers: &'a [AnnotationLayer],
    /// The coach's word on the verdicts (9.7).
    pub reviews: &'a [VerdictReview],
    pub display: TabDisplay,
    pub source: SourceKind,
    pub event_types: &'a [String],
    /// The event types popped up, `None` while following the defaults.
    pub popup_types: Option<&'a [String]>,
}

/// Whether a tab has changes that saving would keep.
///
/// Where playback is (frame, speed) is saved but doesn't count: playing or scrubbing a
/// prepared tab shouldn't make the app ask about unsaved changes. A tab that was never saved
/// counts only once it has something of the user's in it (a name, markers, drawings, a verdict looked at), so
/// browsing replays never asks.
pub fn unsaved(now: &TabContent, saved: Option<&Baseline>) -> bool {
    let Some(b) = saved else {
        return now.custom_title.is_some()
            || !now.markers.is_empty()
            || !now.layers.is_empty()
            || !now.reviews.is_empty();
    };
    let title_changed = match now.custom_title {
        Some(t) => !b.state.custom_title || b.state.title != t,
        None => b.state.custom_title,
    };
    title_changed
        || now.replay != b.state.replay.path
        || now.markers != b.state.markers.as_slice()
        || now.layers != b.state.layers.as_slice()
        || now.reviews != b.state.reviews.as_slice()
        || now.display != b.display
        || now.source != b.state.view.source
        || now.event_types != b.state.view.enabled_event_types.as_slice()
        || now.popup_types != popup_types_in(&b.state.view.display).as_deref()
}

/// Whether a tab of the saved session was closed since (`saved` are the session's tab ids).
pub fn tabs_closed(saved: &[Uuid], open: &[Uuid]) -> bool {
    saved.iter().any(|id| !open.contains(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use svr_core::types::{ReplayRef, ReviewStatus, Rgba, ViewState};

    fn state() -> ViewerTabState {
        ViewerTabState {
            id: Uuid::new_v4(),
            title: "Fox vs Puff – FoD".into(),
            custom_title: false,
            replay: ReplayRef {
                path: "a.slp".into(),
                sha256: String::new(),
                size: 0,
            },
            markers: vec![Marker {
                id: Uuid::new_v4(),
                frame: 100,
                label: "Marker 1".into(),
                color: Rgba::WHITE,
                note: None,
                actions: Vec::new(),
                take_over: None,
            }],
            layers: Vec::new(),
            reviews: Vec::new(),
            view: ViewState::default(),
        }
    }

    fn content(s: &ViewerTabState) -> TabContent<'_> {
        TabContent {
            replay: &s.replay.path,
            custom_title: s.custom_title.then_some(s.title.as_str()),
            markers: &s.markers,
            layers: &s.layers,
            reviews: &s.reviews,
            display: TabDisplay::from_map(&s.view.display),
            source: s.view.source,
            event_types: &s.view.enabled_event_types,
            popup_types: None,
        }
    }

    #[test]
    fn display_options_round_trip_and_keep_unknown_keys() {
        let d = TabDisplay {
            camera: Camera::Follow,
            show_hud: false,
            markers_armed: false,
            captions: false,
            ..TabDisplay::default()
        };
        let base = json!({"fromTheFuture": 3, "show_hud": true});
        let map = d.merge_into(base.as_object().unwrap());
        assert_eq!(map["fromTheFuture"], json!(3));
        assert_eq!(map["camera"], json!("follow"));
        assert_eq!(map["show_hud"], json!(false));
        assert_eq!(TabDisplay::from_map(&map), d);
    }

    #[test]
    fn bad_display_values_fall_back_one_by_one() {
        let map = json!({"camera": "sideways", "show_hud": false, "captions": "yes"});
        let d = TabDisplay::from_map(map.as_object().unwrap());
        assert_eq!(d.camera, Camera::Fixed);
        assert!(!d.show_hud, "the good value is kept");
        assert!(d.captions);
        assert_eq!(TabDisplay::from_map(&Map::new()), TabDisplay::default());
    }

    #[test]
    fn a_new_tab_is_unsaved_only_with_content() {
        let mut s = state();
        s.markers.clear();
        assert!(!unsaved(&content(&s), None), "a replay just opened");
        let mut moved = s.clone();
        moved.view.frame = 500;
        moved.view.display = TabDisplay {
            camera: Camera::Follow,
            ..TabDisplay::default()
        }
        .merge_into(&Map::new());
        assert!(!unsaved(&content(&moved), None), "options alone don't ask");
        assert!(unsaved(&content(&state()), None), "a marker");
        s.custom_title = true;
        assert!(unsaved(&content(&s), None), "a name");
    }

    #[test]
    fn a_saved_tab_is_unsaved_after_changes_but_not_after_playing() {
        let saved = state();
        let b = Baseline::new(saved.clone());
        assert!(!unsaved(&content(&saved), Some(&b)));

        let mut played = saved.clone();
        played.view.frame = 4000;
        played.view.speed = 0.25;
        played.title = "another automatic title".into();
        played.replay.sha256 = "ab".repeat(32); // filled in when saving
        assert!(!unsaved(&content(&played), Some(&b)));

        let changes: [fn(&mut ViewerTabState); 9] = [
            |s| s.replay.path = "moved/a.slp".into(),
            |s| s.markers[0].frame = 101,
            |s| s.markers.clear(),
            |s| {
                s.layers.push(AnnotationLayer {
                    id: Uuid::nil(),
                    name: "arrows".into(),
                    source: Default::default(),
                    visibility: Default::default(),
                    hidden: false,
                    shapes: Vec::new(),
                })
            },
            |s| {
                s.reviews.push(VerdictReview {
                    frame: 500,
                    port: 1,
                    status: ReviewStatus::Dismissed,
                    class: "decision".into(),
                    subcategory: None,
                })
            },
            |s| s.custom_title = true,
            |s| s.view.source = SourceKind::Video,
            |s| s.view.enabled_event_types.push("stockTaken".into()),
            |s| s.view.display = json!({"side_panel": false}).as_object().cloned().unwrap(),
        ];
        for (i, change) in changes.iter().enumerate() {
            let mut s = saved.clone();
            change(&mut s);
            assert!(unsaved(&content(&s), Some(&b)), "change {i}");
        }

        // A renamed tab: changing or dropping the name is a change, keeping it isn't.
        let mut named = saved.clone();
        named.custom_title = true;
        named.title = "the edgeguard".into();
        let b = Baseline::new(named.clone());
        assert!(!unsaved(&content(&named), Some(&b)));
        let mut renamed = named.clone();
        renamed.title = "the other edgeguard".into();
        assert!(unsaved(&content(&renamed), Some(&b)));
        assert!(unsaved(&content(&saved), Some(&b)), "back to the automatic title");
    }

    #[test]
    fn closing_a_saved_tab_is_a_change() {
        let (a, b, c) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
        assert!(!tabs_closed(&[a, b], &[b, a, c]));
        assert!(tabs_closed(&[a, b], &[a, c]));
        assert!(!tabs_closed(&[], &[a]));
    }
}
