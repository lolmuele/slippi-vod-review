//! Game events in the viewer (plan 5.2): the events 5.1 detects, as timeline tracks the user
//! switches per type, and the "Events" section of the side panel.
//!
//! [`TabEvents`] is a tab's choice of types and layout plus its detected events (pure, tested
//! without egui); [`service`] runs detection for all tabs on one background thread
//! (`svr_analysis::events::Worker`, cached by the replay's hash); [`ui`] is the side-panel section.

pub mod service;
pub mod ui;

use crate::viewer::timeline::Track;
use crate::viewer::timeline::track::TrackItem;
use eframe::egui::Color32;
use std::collections::BTreeMap;
use std::sync::Arc;
use svr_analysis::events::{EVENT_TYPES, EventType, event_type};
use svr_core::Frame;
use svr_core::consts::format_frame_time;
use svr_core::settings::{EventThresholds, Settings};
use svr_core::types::{GameEvent, Rgba};

/// Ids of the event tracks start with this (`events.edgeguard`, or `events` for the combined one).
pub const TRACK_PREFIX: &str = "events";

/// What the settings say about events, handed to each tab by the app (like the ISO path).
#[derive(Clone, Debug, PartialEq)]
pub struct EventPrefs {
    pub thresholds: EventThresholds,
    /// Types a tab shows until its user picks others.
    pub defaults: Vec<String>,
}

impl Default for EventPrefs {
    fn default() -> Self {
        Self {
            thresholds: EventThresholds::default(),
            defaults: svr_analysis::events::default_enabled(),
        }
    }
}

impl EventPrefs {
    pub fn from_settings(s: &Settings) -> Self {
        Self {
            thresholds: s.events.clone(),
            defaults: s
                .default_event_types
                .clone()
                .unwrap_or_else(svr_analysis::events::default_enabled),
        }
    }
}

/// Where a tab's events are.
#[derive(Clone, Debug, Default)]
pub enum Detection {
    /// Not asked for yet (the replay isn't loaded).
    #[default]
    Idle,
    /// Asked for with these thresholds.
    Waiting(EventThresholds),
    Ready(EventThresholds, Arc<Vec<GameEvent>>),
    Failed(EventThresholds, String),
}

impl Detection {
    fn thresholds(&self) -> Option<&EventThresholds> {
        match self {
            Self::Idle => None,
            Self::Waiting(t) | Self::Ready(t, _) | Self::Failed(t, _) => Some(t),
        }
    }
}

/// A tab's events: which types it shows, how, and what was found.
#[derive(Clone, Debug, Default)]
pub struct TabEvents {
    /// The types the user picked; `None` = whatever the settings' defaults are.
    chosen: Option<Vec<String>>,
    /// One combined track instead of one per type.
    pub combined: bool,
    pub detection: Detection,
}

impl TabEvents {
    /// A tab opened from a session: `chosen` is what it saved (`None` if it followed the defaults).
    pub fn new(chosen: Option<Vec<String>>, combined: bool) -> Self {
        Self {
            chosen,
            combined,
            detection: Detection::Idle,
        }
    }

    /// The same choices, nothing detected yet (a duplicated tab).
    pub fn duplicate(&self) -> Self {
        Self::new(self.chosen.clone(), self.combined)
    }

    /// The types shown, in registry order.
    pub fn enabled(&self, prefs: &EventPrefs) -> Vec<String> {
        in_registry_order(self.chosen.as_ref().unwrap_or(&prefs.defaults))
    }

    /// What the user picked, if they did.
    pub fn chosen(&self) -> Option<&[String]> {
        self.chosen.as_deref()
    }

    /// What a session saves: nothing while the tab follows the defaults, else the chosen types
    /// in registry order followed by ids this version doesn't know (from a newer version), kept.
    pub fn saved_list(&self, prefs: &EventPrefs) -> Vec<String> {
        if self.chosen.is_none() {
            return Vec::new();
        }
        let mut out = self.enabled(prefs);
        out.extend(self.unknown());
        out
    }

    fn unknown(&self) -> Vec<String> {
        let chosen = self.chosen.as_deref().unwrap_or_default();
        chosen
            .iter()
            .filter(|id| event_type(id).is_none())
            .cloned()
            .collect()
    }

    pub fn set_enabled(&mut self, prefs: &EventPrefs, id: &str, on: bool) {
        let mut list = self.enabled(prefs);
        list.retain(|t| t != id);
        if on {
            list.push(id.to_string());
        }
        self.set_all(list);
    }

    /// Show exactly these types (unknown ids already chosen are kept).
    pub fn set_all(&mut self, list: Vec<String>) {
        let mut list = in_registry_order(&list);
        list.extend(self.unknown());
        self.chosen = Some(list);
    }

    /// The events, once detected.
    pub fn events(&self) -> Option<&Arc<Vec<GameEvent>>> {
        match &self.detection {
            Detection::Ready(_, e) => Some(e),
            _ => None,
        }
    }

    /// Whether detection must be asked for (again): never asked, or the thresholds changed.
    pub fn needs_request(&self, t: &EventThresholds) -> bool {
        self.detection.thresholds() != Some(t)
    }

    /// How many events of each type were found.
    pub fn counts(&self) -> BTreeMap<String, usize> {
        let mut out = BTreeMap::new();
        for e in self.events().map(|e| e.as_slice()).unwrap_or_default() {
            *out.entry(e.kind.clone()).or_insert(0) += 1;
        }
        out
    }

    /// The timeline tracks for the enabled types (empty until events are detected). A click on
    /// an item seeks `lead_in` frames before the event, but not before `first_frame`.
    pub fn tracks(&self, prefs: &EventPrefs, lead_in: Frame, first_frame: Frame) -> Vec<Track> {
        let Some(events) = self.events() else {
            return Vec::new();
        };
        let enabled = self.enabled(prefs);
        let shown = |e: &&GameEvent| enabled.contains(&e.kind);
        let item = |e: &GameEvent| {
            item(
                e,
                event_type(&e.kind),
                (e.frame_start - lead_in.max(0)).max(first_frame),
            )
        };
        if self.combined {
            if enabled.is_empty() {
                return Vec::new();
            }
            let mut t = Track::new(TRACK_PREFIX, "Events");
            t.items = events.iter().filter(shown).map(item).collect();
            return vec![t];
        }
        enabled
            .iter()
            .filter_map(|id| event_type(id))
            .map(|ty| {
                let mut t = Track::new(track_id(ty.id), ty.name);
                t.label_color = Some(color32(ty.color));
                t.items = events.iter().filter(|e| e.kind == ty.id).map(item).collect();
                t
            })
            .collect()
    }
}

/// The known ids of `list`, in registry order, once each.
pub fn in_registry_order(list: &[String]) -> Vec<String> {
    EVENT_TYPES
        .iter()
        .filter(|t| list.iter().any(|id| id == t.id))
        .map(|t| t.id.to_string())
        .collect()
}

pub fn track_id(type_id: &str) -> String {
    format!("{TRACK_PREFIX}.{type_id}")
}

/// Whether a timeline track is one of the event tracks.
pub fn is_event_track(id: &str) -> bool {
    id == TRACK_PREFIX || id.strip_prefix(TRACK_PREFIX).is_some_and(|r| r.starts_with('.'))
}

fn color32(c: Rgba) -> Color32 {
    let [r, g, b, a] = c.0;
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// Failed attempts (an edgeguard the target survived) are drawn fainter.
const FAILED_ALPHA: u8 = 110;

fn item(e: &GameEvent, ty: Option<&EventType>, seek: Frame) -> TrackItem {
    let mut c = ty.map_or(Color32::GRAY, |t| color32(t.color));
    if e.data.get("result").and_then(|r| r.as_str()) == Some("fail") {
        c = Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), FAILED_ALPHA);
    }
    let base = match e.frame_end {
        Some(end) if end > e.frame_start => TrackItem::range(e.frame_start, end, c),
        _ => TrackItem::at(e.frame_start, c),
    };
    let kind = ty.map_or(e.kind.as_str(), |t| t.name);
    base.seek_to(seek).tooltip(format!(
        "{}\n{kind} · {}\nClick to watch it from a little before",
        e.label,
        format_frame_time(e.frame_start)
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(kind: &str, start: Frame, end: Option<Frame>, result: Option<&str>) -> GameEvent {
        let mut data = serde_json::Map::new();
        if let Some(r) = result {
            data.insert("result".into(), r.into());
        }
        GameEvent {
            kind: kind.into(),
            frame_start: start,
            frame_end: end,
            actor_port: Some(1),
            target_port: Some(0),
            label: format!("{kind} at {start}"),
            data,
        }
    }

    fn ready(events: Vec<GameEvent>) -> TabEvents {
        TabEvents {
            detection: Detection::Ready(EventThresholds::default(), Arc::new(events)),
            ..TabEvents::default()
        }
    }

    fn sample() -> Vec<GameEvent> {
        vec![
            ev("stock-taken", 500, None, None),
            ev("edgeguard", 1000, Some(1200), Some("fail")),
            ev("edgeguard", 2000, Some(2100), Some("success")),
            ev("punish", 2500, Some(2600), None),
            ev("stock-taken", 3000, None, None),
        ]
    }

    #[test]
    fn defaults_until_the_user_picks_then_their_choice_in_registry_order() {
        let prefs = EventPrefs {
            defaults: vec!["edgeguard".into(), "stock-taken".into()],
            ..EventPrefs::default()
        };
        let mut e = TabEvents::default();
        assert_eq!(e.enabled(&prefs), ["stock-taken", "edgeguard"]);
        assert_eq!(e.chosen(), None);
        e.set_enabled(&prefs, "punish", true);
        e.set_enabled(&prefs, "stock-taken", false);
        assert_eq!(e.enabled(&prefs), ["punish", "edgeguard"]);
        // Later changes to the defaults no longer matter for this tab.
        let other = EventPrefs::default();
        assert_eq!(e.enabled(&other), ["punish", "edgeguard"]);
        e.set_all(Vec::new());
        assert!(e.enabled(&prefs).is_empty());
        assert_eq!(e.chosen(), Some(&[][..]));
    }

    #[test]
    fn ids_from_a_newer_version_are_kept() {
        let prefs = EventPrefs::default();
        let mut e = TabEvents::new(Some(vec!["future-thing".into(), "edgeguard".into()]), false);
        assert_eq!(e.enabled(&prefs), ["edgeguard"]);
        e.set_enabled(&prefs, "stock-taken", true);
        assert_eq!(e.saved_list(&prefs), ["stock-taken", "edgeguard", "future-thing"]);
        assert!(
            TabEvents::default().saved_list(&prefs).is_empty(),
            "following the defaults saves none"
        );
    }

    #[test]
    fn one_track_per_enabled_type_with_counts_and_lead_in_seeks() {
        let prefs = EventPrefs {
            defaults: vec!["stock-taken".into(), "edgeguard".into(), "tech-chase".into()],
            ..EventPrefs::default()
        };
        let e = ready(sample());
        let tracks = e.tracks(&prefs, 60, -123);
        let ids: Vec<_> = tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(
            ids,
            ["events.stock-taken", "events.edgeguard", "events.tech-chase"]
        );
        assert!(
            tracks[2].items.is_empty(),
            "a type with no events keeps its (empty) row"
        );
        let eg = &tracks[1];
        assert_eq!(eg.label, "Edgeguard");
        assert_eq!(
            (eg.items[0].start, eg.items[0].end, eg.items[0].seek),
            (1000, Some(1200), Some(940))
        );
        assert_eq!(
            eg.items[0].color.a(),
            FAILED_ALPHA,
            "failed edgeguards are fainter"
        );
        assert_eq!(eg.items[1].color.a(), 255);
        assert!(
            eg.items[0]
                .tooltip
                .as_deref()
                .unwrap()
                .starts_with("edgeguard at 1000\nEdgeguard · ")
        );
        assert_eq!(e.counts().get("stock-taken"), Some(&2));
        assert_eq!(e.counts().get("tech-chase"), None);

        // Never seeks before the first frame.
        assert_eq!(e.tracks(&prefs, 1000, -123)[0].items[0].seek, Some(-123));
    }

    #[test]
    fn combined_track_holds_every_enabled_type_in_its_colour() {
        let prefs = EventPrefs {
            defaults: vec!["stock-taken".into(), "punish".into()],
            ..EventPrefs::default()
        };
        let mut e = ready(sample());
        e.combined = true;
        let tracks = e.tracks(&prefs, 60, -123);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].id, TRACK_PREFIX);
        let starts: Vec<_> = tracks[0].items.iter().map(|i| i.start).collect();
        assert_eq!(starts, [500, 2500, 3000]);
        assert_ne!(tracks[0].items[0].color, tracks[0].items[1].color);
        e.set_all(Vec::new());
        assert!(e.tracks(&prefs, 60, -123).is_empty());
    }

    #[test]
    fn nothing_until_detected_and_requests_follow_the_thresholds() {
        let mut e = TabEvents::default();
        let t = EventThresholds::default();
        assert!(e.tracks(&EventPrefs::default(), 60, -123).is_empty());
        assert!(e.needs_request(&t));
        e.detection = Detection::Waiting(t.clone());
        assert!(!e.needs_request(&t));
        let changed = EventThresholds {
            long_punish_min_hits: 6,
            ..t
        };
        assert!(e.needs_request(&changed));
    }

    #[test]
    fn event_track_ids() {
        assert!(is_event_track("events") && is_event_track("events.edgeguard"));
        assert!(!is_event_track("eventsx") && !is_event_track("markers") && !is_event_track("stocks.p1"));
        assert_eq!(track_id("trade"), "events.trade");
    }
}
