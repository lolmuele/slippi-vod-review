//! Game events in the viewer (plan 5.2, 5.3): the events 5.1 detects, as timeline tracks the
//! user switches per type, the "Events" section of the side panel (switches and a filterable list
//! that turns events into markers), and `E` / `Shift+E` to go from event to event.
//!
//! [`TabEvents`] is a tab's choice of types and layout plus its detected events (pure, tested
//! without egui); [`service`] runs detection for all tabs on one background thread
//! (`svr_analysis::events::Worker`, cached by the replay's hash); [`ui`] is the side-panel section.

pub mod popup;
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
use svr_core::types::{GameEvent, Marker, Rgba};
use uuid::Uuid;

/// Ids of the event tracks start with this (`events.edgeguard`, or `events` for the combined one).
pub const TRACK_PREFIX: &str = "events";

/// What the settings say about events, handed to each tab by the app (like the ISO path).
#[derive(Clone, Debug, PartialEq)]
pub struct EventPrefs {
    pub thresholds: EventThresholds,
    /// Types a tab shows until its user picks others.
    pub defaults: Vec<String>,
    /// Types a tab pops up in the view until its user picks others.
    pub popup_defaults: Vec<String>,
}

/// Types that pop up in the view by default: frequent ones that would crowd the timeline
/// (the owner's examples in `issues.txt`).
pub const DEFAULT_POPUPS: [&str; 4] = ["neutral-win", "missed-tech", "ledge-option", "punished-habit"];

fn default_popups() -> Vec<String> {
    DEFAULT_POPUPS.iter().map(|s| s.to_string()).collect()
}

impl Default for EventPrefs {
    fn default() -> Self {
        Self {
            thresholds: EventThresholds::default(),
            defaults: svr_analysis::events::default_enabled(),
            popup_defaults: default_popups(),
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
            popup_defaults: s.default_popup_event_types.clone().unwrap_or_else(default_popups),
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

/// How the events are laid out on the timeline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EventLayout {
    /// A row per event type (5.2).
    #[default]
    ByType,
    /// One row for every type, coloured by type (5.2).
    Combined,
    /// A row per player, in place of the stock rows: their stock losses and every event they did
    /// (or that happened to them, when nobody did it), coloured by type (I.1). Shows at a glance
    /// who won the exchanges.
    ByPlayer,
}

impl EventLayout {
    pub const ALL: [EventLayout; 3] = [Self::ByType, Self::Combined, Self::ByPlayer];

    pub fn name(self) -> &'static str {
        match self {
            Self::ByType => "By type",
            Self::Combined => "One row",
            Self::ByPlayer => "By player",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::ByType => "A timeline row per event type",
            Self::Combined => "All events in one timeline row, coloured by type",
            Self::ByPlayer => {
                "A row per player with their stock losses and everything they did (punishes, neutral wins, \
                 stocks taken, …) or that happened to them (missed techs, self-destructs, …), coloured by type"
            }
        }
    }

    /// From a saved tab's two flags (`by_player` wins).
    pub fn from_flags(combined: bool, by_player: bool) -> Self {
        match (combined, by_player) {
            (_, true) => Self::ByPlayer,
            (true, false) => Self::Combined,
            (false, false) => Self::ByType,
        }
    }
}

/// A tab's events: which types it shows, how, and what was found.
#[derive(Clone, Debug, Default)]
pub struct TabEvents {
    /// The types the user picked; `None` = whatever the settings' defaults are.
    chosen: Option<Vec<String>>,
    /// The types popped up in the view (I.1); `None` = the settings' defaults.
    popups: Option<Vec<String>>,
    pub layout: EventLayout,
    pub detection: Detection,
    /// The list's filter text (not saved).
    pub filter: String,
    /// Whether markers made from events pause playback (not saved).
    pub pause_markers: bool,
    /// What the last "create markers" did, shown under the list.
    pub note: Option<String>,
}

impl TabEvents {
    /// A tab opened from a session: `chosen` is what it saved (`None` if it followed the defaults).
    pub fn new(chosen: Option<Vec<String>>, layout: EventLayout) -> Self {
        Self {
            chosen,
            layout,
            ..Self::default()
        }
    }

    /// The same choices, nothing detected yet (a duplicated tab).
    pub fn duplicate(&self) -> Self {
        Self::new(self.chosen.clone(), self.layout).with_popups(self.popups.clone())
    }

    /// With these pop-up types (`None`: the defaults), e.g. as a session saved them.
    pub fn with_popups(mut self, popups: Option<Vec<String>>) -> Self {
        self.popups = popups;
        self
    }

    /// The types popped up in the view, in registry order.
    pub fn popup_types(&self, prefs: &EventPrefs) -> Vec<String> {
        in_registry_order(self.popups.as_ref().unwrap_or(&prefs.popup_defaults))
    }

    /// What a session saves: `None` while the tab follows the defaults, else the picked types
    /// (ids this version doesn't know kept at the end).
    pub fn saved_popups(&self, prefs: &EventPrefs) -> Option<Vec<String>> {
        let picked = self.popups.as_ref()?;
        let mut out = self.popup_types(prefs);
        out.extend(picked.iter().filter(|id| event_type(id).is_none()).cloned());
        Some(out)
    }

    pub fn set_popup(&mut self, prefs: &EventPrefs, id: &str, on: bool) {
        let mut list = self.popup_types(prefs);
        list.retain(|t| t != id);
        if on {
            list.push(id.to_string());
        }
        self.set_popups(list);
    }

    /// Pop up exactly these types (unknown ids already picked are kept).
    pub fn set_popups(&mut self, list: Vec<String>) {
        let unknown: Vec<String> = self
            .popups
            .iter()
            .flatten()
            .filter(|id| event_type(id).is_none())
            .cloned()
            .collect();
        let mut list = in_registry_order(&list);
        list.extend(unknown);
        self.popups = Some(list);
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

    /// The events of the shown types (on the timeline or popped up), by start frame
    /// (detection's order is kept for ties).
    pub fn shown(&self, prefs: &EventPrefs) -> Vec<&GameEvent> {
        let mut enabled = self.enabled(prefs);
        enabled.extend(self.popup_types(prefs));
        let mut out: Vec<&GameEvent> = self
            .events()
            .map(|e| e.as_slice())
            .unwrap_or_default()
            .iter()
            .filter(|e| enabled.contains(&e.kind))
            .collect();
        out.sort_by_key(|e| e.frame_start);
        out
    }

    /// Where `E` goes from `frame`: the nearest shown event watched from after `frame` (see
    /// [`watch_from`]).
    pub fn next_after(
        &self,
        prefs: &EventPrefs,
        frame: Frame,
        lead_in: Frame,
        first: Frame,
    ) -> Option<Frame> {
        self.shown(prefs)
            .into_iter()
            .map(|e| watch_from(e, lead_in, first))
            .filter(|&f| f > frame)
            .min()
    }

    /// Where `Shift+E` goes from `frame`: the last shown event watched from before `frame` (a
    /// moment into an event, that's its own start, like a media player's "previous").
    pub fn previous_before(
        &self,
        prefs: &EventPrefs,
        frame: Frame,
        lead_in: Frame,
        first: Frame,
    ) -> Option<Frame> {
        self.shown(prefs)
            .into_iter()
            .map(|e| watch_from(e, lead_in, first))
            .filter(|&f| f < frame)
            .max()
    }

    /// The timeline tracks for the enabled types (empty until events are detected). A click on
    /// an item seeks `lead_in` frames before the event, but not before `first_frame`.
    ///
    /// `players` are the stock-loss rows (`stocks.pN`, 2.5): [`EventLayout::ByPlayer`] makes a
    /// row from each of them (`events.pN`, same label and colour, its stock losses kept) and adds
    /// the player's events; the tab then shows those rows in place of the stock rows.
    pub fn tracks(
        &self,
        prefs: &EventPrefs,
        lead_in: Frame,
        first_frame: Frame,
        players: &[Track],
    ) -> Vec<Track> {
        let Some(events) = self.events() else {
            return Vec::new();
        };
        let enabled = self.enabled(prefs);
        let shown = |e: &&GameEvent| enabled.contains(&e.kind);
        let item = |e: &GameEvent| item(e, event_type(&e.kind), watch_from(e, lead_in, first_frame));
        match self.layout {
            EventLayout::ByType => {}
            EventLayout::Combined => {
                if enabled.is_empty() {
                    return Vec::new();
                }
                let mut t = Track::new(TRACK_PREFIX, "Events");
                t.items = events.iter().filter(shown).map(item).collect();
                return vec![t];
            }
            EventLayout::ByPlayer => {
                let mut out: Vec<Track> = players
                    .iter()
                    .filter_map(|p| Some((stock_track_port(&p.id)?, p)))
                    .map(|(port, p)| {
                        let mut t = Track::new(player_track_id(port), p.label.clone());
                        t.label_color = p.label_color;
                        t.items = p.items.clone();
                        t.items.extend(
                            events
                                .iter()
                                .filter(shown)
                                .filter(|e| row_port(e) == Some(port))
                                .map(item),
                        );
                        stack_for_drawing(&mut t.items);
                        t
                    })
                    .collect();
                // Events that belong to no player row (none of the 1v1 types today).
                let mut rest: Vec<TrackItem> = events
                    .iter()
                    .filter(shown)
                    .filter(|e| !row_port(e).is_some_and(|p| out.iter().any(|t| t.id == player_track_id(p))))
                    .map(item)
                    .collect();
                if !rest.is_empty() {
                    rest.sort_by_key(|i| i.start);
                    let mut t = Track::new(TRACK_PREFIX, "Other events");
                    t.items = rest;
                    out.push(t);
                }
                return out;
            }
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

/// Where watching an event starts: `lead_in` frames before it, but not before `first`.
pub fn watch_from(e: &GameEvent, lead_in: Frame, first: Frame) -> Frame {
    (e.frame_start - lead_in.max(0)).max(first)
}

/// Whether an event fits the list's filter: every word of `query` is in its label or its
/// type's name, ignoring case ("puff edge" finds Puff's edgeguards).
pub fn matches(e: &GameEvent, query: &str) -> bool {
    let kind = event_type(&e.kind).map_or(e.kind.as_str(), |t| t.name);
    let text = format!("{} {kind}", e.label).to_lowercase();
    query.to_lowercase().split_whitespace().all(|w| text.contains(w))
}

/// A marker on an event's first frame, labelled and coloured like it; with `pause`, playback
/// stops there.
pub fn marker_for(e: &GameEvent, pause: bool) -> Marker {
    let color = event_type(&e.kind).map_or(Rgba([160, 160, 160, 255]), |t| t.color);
    let mut m = Marker {
        id: Uuid::new_v4(),
        frame: e.frame_start,
        label: e.label.clone(),
        color,
        note: None,
        actions: Vec::new(),
        take_over: None,
    };
    if pause {
        crate::viewer::markers::actions::ensure_pause(&mut m);
    }
    m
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

/// The id of a player's row in [`EventLayout::ByPlayer`]: `events.p1` for port index 0.
pub fn player_track_id(port: u8) -> String {
    format!("{TRACK_PREFIX}.p{}", u16::from(port) + 1)
}

/// The port index of a stock row (`stocks.p2` → 1).
fn stock_track_port(id: &str) -> Option<u8> {
    let n: u8 = id.strip_prefix("stocks.p")?.parse().ok()?;
    n.checked_sub(1)
}

/// The player whose row an event goes on: whoever did it (the punisher, the one who took the
/// stock, the edgeguarder, the self-destructing player), else whoever it happened to (a missed
/// tech, a stock lost to nobody).
pub fn row_port(e: &GameEvent) -> Option<u8> {
    e.actor_port.or(e.target_port)
}

/// Draw order within a row: ranges first, the longest at the bottom, then single frames on top,
/// so a neutral win or a stock loss isn't hidden under the punish it starts.
fn stack_for_drawing(items: &mut [TrackItem]) {
    items.sort_by_key(|i| match i.end {
        Some(end) => (0, -(end - i.start), i.start),
        None => (1, 0, i.start),
    });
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
        let mut e = TabEvents::new(
            Some(vec!["future-thing".into(), "edgeguard".into()]),
            EventLayout::ByType,
        );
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
        let tracks = e.tracks(&prefs, 60, -123, &[]);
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
        assert_eq!(e.tracks(&prefs, 1000, -123, &[])[0].items[0].seek, Some(-123));
    }

    #[test]
    fn combined_track_holds_every_enabled_type_in_its_colour() {
        let prefs = EventPrefs {
            defaults: vec!["stock-taken".into(), "punish".into()],
            ..EventPrefs::default()
        };
        let mut e = ready(sample());
        e.layout = EventLayout::Combined;
        let tracks = e.tracks(&prefs, 60, -123, &[]);
        assert_eq!(tracks.len(), 1);
        assert_eq!(tracks[0].id, TRACK_PREFIX);
        let starts: Vec<_> = tracks[0].items.iter().map(|i| i.start).collect();
        assert_eq!(starts, [500, 2500, 3000]);
        assert_ne!(tracks[0].items[0].color, tracks[0].items[1].color);
        e.set_all(Vec::new());
        assert!(e.tracks(&prefs, 60, -123, &[]).is_empty());
    }

    #[test]
    fn by_player_rows_keep_the_stock_losses_and_add_what_each_player_did() {
        let prefs = EventPrefs {
            defaults: vec![
                "stock-taken".into(),
                "punish".into(),
                "missed-tech".into(),
                "self-destruct".into(),
            ],
            ..EventPrefs::default()
        };
        let mut events = sample(); // all done by P2 (port 1) to P1
        let mut missed = ev("missed-tech", 1500, None, None);
        missed.actor_port = None; // nobody did it: P1's row
        events.push(missed);
        let mut sd = ev("self-destruct", 4000, None, None);
        sd.actor_port = Some(0);
        sd.target_port = None;
        events.push(sd);
        let mut e = ready(events);
        e.layout = EventLayout::ByPlayer;
        let mut p1 = Track::new("stocks.p1", "P1 Puff");
        p1.label_color = Some(Color32::RED);
        p1.items = vec![TrackItem::at(3000, Color32::RED)];
        let p2 = Track::new("stocks.p2", "P2 Falcon");
        let tracks = e.tracks(&prefs, 60, -123, &[p1, p2]);
        let ids: Vec<_> = tracks.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["events.p1", "events.p2"]);
        assert!(tracks.iter().all(|t| is_event_track(&t.id)));
        assert_eq!(tracks[0].label, "P1 Puff");
        assert_eq!(tracks[0].label_color, Some(Color32::RED));
        let starts = |t: &Track| t.items.iter().map(|i| i.start).collect::<Vec<_>>();
        // P1: the stock loss kept, the missed tech nobody caused, the self-destruct.
        assert_eq!(starts(&tracks[0]), [1500, 3000, 4000]);
        // P2: the punish range drawn first (under), then the stocks they took.
        assert_eq!(starts(&tracks[1]), [2500, 500, 3000]);
        assert_eq!(tracks[1].items[0].end, Some(2600));
        // Off-player events (none here) would get their own row; a type switched off is gone.
        e.set_enabled(&prefs, "punish", false);
        assert_eq!(
            starts(&e.tracks(&prefs, 60, -123, &[])[0]),
            [500, 1500, 3000, 4000],
            "no player rows: all in one"
        );
    }

    #[test]
    fn layouts_round_trip_through_the_saved_flags() {
        for l in EventLayout::ALL {
            let (combined, by_player) = (l == EventLayout::Combined, l == EventLayout::ByPlayer);
            assert_eq!(EventLayout::from_flags(combined, by_player), l);
        }
        assert_eq!(EventLayout::from_flags(true, true), EventLayout::ByPlayer);
        assert_eq!(stock_track_port("stocks.p2"), Some(1));
        assert_eq!(stock_track_port("stocks.p0"), None);
        assert_eq!(stock_track_port("markers"), None);
        assert_eq!(player_track_id(0), "events.p1");
    }

    #[test]
    fn nothing_until_detected_and_requests_follow_the_thresholds() {
        let mut e = TabEvents::default();
        let t = EventThresholds::default();
        assert!(e.tracks(&EventPrefs::default(), 60, -123, &[]).is_empty());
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
    fn e_and_shift_e_go_between_shown_events_with_the_lead_in() {
        let prefs = EventPrefs {
            defaults: vec!["stock-taken".into(), "edgeguard".into()],
            ..EventPrefs::default()
        };
        let e = ready(sample());
        let starts: Vec<_> = e.shown(&prefs).iter().map(|e| e.frame_start).collect();
        assert_eq!(starts, [500, 1000, 2000, 3000], "punish isn't shown");
        assert_eq!(e.next_after(&prefs, -123, 60, -123), Some(440));
        assert_eq!(e.next_after(&prefs, 440, 60, -123), Some(940));
        assert_eq!(e.next_after(&prefs, 2950, 60, -123), None);
        assert_eq!(
            e.previous_before(&prefs, 1000, 60, -123),
            Some(940),
            "into an event: its start"
        );
        assert_eq!(e.previous_before(&prefs, 940, 60, -123), Some(440));
        assert_eq!(e.previous_before(&prefs, 440, 60, -123), None);
        // With a long lead-in the first event starts at the first frame (not after it): the next is 1000 − 1000.
        assert_eq!(e.next_after(&prefs, -123, 1000, -123), Some(0));
        assert_eq!(
            TabEvents::default().next_after(&prefs, 0, 60, -123),
            None,
            "not detected yet"
        );
    }

    #[test]
    fn the_filter_wants_every_word_in_label_or_type() {
        let mut e = ev("edgeguard", 0, None, None);
        e.label = "Fox edgeguards Marth — success, 2 hits, 38%".into();
        assert!(matches(&e, ""));
        assert!(matches(&e, "marth"));
        assert!(matches(&e, "FOX  success"));
        assert!(matches(&e, "edgeguard"), "the type's name");
        assert!(!matches(&e, "fox fail"));
        let s = ev("stock-taken", 0, None, None);
        assert!(matches(&s, "stock taken"), "type name: Stock taken");
    }

    #[test]
    fn markers_from_events() {
        let mut e = ev("edgeguard", 1000, Some(1200), Some("success"));
        e.label = "Fox edgeguards Marth — success".into();
        let m = marker_for(&e, false);
        assert_eq!(
            (m.frame, m.label.as_str()),
            (1000, "Fox edgeguards Marth — success")
        );
        assert_eq!(m.color, event_type("edgeguard").unwrap().color);
        assert!(m.actions.is_empty());
        let p = marker_for(&e, true);
        assert!(matches!(
            p.actions[..],
            [svr_core::types::MarkerAction::Pause { .. }]
        ));
        assert_ne!(m.id, p.id);
    }

    #[test]
    fn event_track_ids() {
        assert!(is_event_track("events") && is_event_track("events.edgeguard"));
        assert!(!is_event_track("eventsx") && !is_event_track("markers") && !is_event_track("stocks.p1"));
        assert_eq!(track_id("trade"), "events.trade");
    }
}
