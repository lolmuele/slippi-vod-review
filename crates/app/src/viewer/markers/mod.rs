//! Markers (plan 3.3): named frames in a replay. `M` adds one at the current frame, `N` /
//! `Shift+N` jump between them, the timeline shows them on their own track (click to jump, drag
//! to move, double-click to edit), and the side panel lists them.
//!
//! [`Markers`] is pure bookkeeping (tested without egui); [`ui`] holds the side-panel list and
//! the editor window. What markers do when playback reaches them (pause, show a layer, …) is
//! [`actions`] (3.4).

pub mod actions;
pub mod ui;

use crate::viewer::timeline::Track;
use crate::viewer::timeline::track::TrackItem;
use eframe::egui::Color32;
use svr_core::Frame;
use svr_core::consts::format_frame_time;
use svr_core::types::{Marker, Rgba};
use uuid::Uuid;

/// Id of the markers' timeline track.
pub const TRACK_ID: &str = "markers";

/// Colours new markers cycle through (readable on the dark timeline).
pub const PALETTE: [Rgba; 6] = [
    Rgba([250, 200, 60, 255]),
    Rgba([90, 200, 250, 255]),
    Rgba([240, 110, 170, 255]),
    Rgba([130, 220, 120, 255]),
    Rgba([250, 140, 70, 255]),
    Rgba([180, 150, 250, 255]),
];

/// A tab's markers, in the order they were made (the timeline track's item indices follow
/// this order, so an item keeps its index while it is dragged past others).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Markers {
    list: Vec<Marker>,
    /// Number for the next default label ("Marker 3").
    next_number: u32,
}

impl Markers {
    /// Markers read from a session (4.1). New markers are numbered after the highest
    /// "Marker N" there is.
    pub fn from_list(list: Vec<Marker>) -> Self {
        let highest = list
            .iter()
            .filter_map(|m| m.label.strip_prefix("Marker ")?.parse::<u32>().ok())
            .max()
            .unwrap_or(0);
        Self {
            next_number: highest.max(list.len() as u32),
            list,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.list.len()
    }

    /// In the order they were made.
    pub fn all(&self) -> &[Marker] {
        &self.list
    }

    #[cfg(test)]
    pub fn get(&self, id: Uuid) -> Option<&Marker> {
        self.list.iter().find(|m| m.id == id)
    }

    pub fn get_mut(&mut self, id: Uuid) -> Option<&mut Marker> {
        self.list.iter_mut().find(|m| m.id == id)
    }

    /// The marker at this position of [`Markers::all`] (a timeline item index).
    pub fn at_index(&self, index: usize) -> Option<&Marker> {
        self.list.get(index)
    }

    /// Indices into [`Markers::all`], sorted by frame (then by creation).
    pub fn sorted(&self) -> Vec<usize> {
        let mut order: Vec<usize> = (0..self.list.len()).collect();
        order.sort_by_key(|&i| self.list[i].frame);
        order
    }

    /// Add a marker at `frame` with the next default label and colour and return its id. If
    /// there already is a marker on that frame, nothing is added and its id is returned.
    pub fn add(&mut self, frame: Frame) -> Uuid {
        if let Some(m) = self.list.iter().find(|m| m.frame == frame) {
            return m.id;
        }
        self.next_number += 1;
        let n = self.next_number;
        let marker = Marker {
            id: Uuid::new_v4(),
            frame,
            label: format!("Marker {n}"),
            color: PALETTE[(n as usize - 1) % PALETTE.len()],
            note: None,
            actions: Vec::new(),
            take_over: None,
        };
        let id = marker.id;
        self.list.push(marker);
        id
    }

    /// Add a marker made elsewhere (from an event, 5.3) and return its id; `None` if there
    /// already is a marker on its frame (nothing is added then).
    pub fn insert(&mut self, marker: Marker) -> Option<Uuid> {
        if self.list.iter().any(|m| m.frame == marker.frame) {
            return None;
        }
        let id = marker.id;
        self.list.push(marker);
        Some(id)
    }

    /// Whether a marker sits on `frame`.
    pub fn has_frame(&self, frame: Frame) -> bool {
        self.list.iter().any(|m| m.frame == frame)
    }

    /// The marker on `frame`, if there is one.
    pub fn on_frame(&self, frame: Frame) -> Option<&Marker> {
        self.list.iter().find(|m| m.frame == frame)
    }

    /// Remove a marker; returns whether there was one.
    pub fn remove(&mut self, id: Uuid) -> bool {
        let before = self.list.len();
        self.list.retain(|m| m.id != id);
        self.list.len() != before
    }

    /// Move a marker to `frame`, kept inside `first..=last`.
    pub fn move_to(&mut self, id: Uuid, frame: Frame, first: Frame, last: Frame) {
        if let Some(m) = self.get_mut(id) {
            m.frame = frame.clamp(first, last.max(first));
        }
    }

    /// The first marker after `frame` (for `N`).
    pub fn next_after(&self, frame: Frame) -> Option<Frame> {
        self.list.iter().map(|m| m.frame).filter(|&f| f > frame).min()
    }

    /// The last marker before `frame` (for `Shift+N`).
    pub fn previous_before(&self, frame: Frame) -> Option<Frame> {
        self.list.iter().map(|m| m.frame).filter(|&f| f < frame).max()
    }

    /// The markers' timeline track: one draggable item per marker, in [`Markers::all`] order.
    pub fn track(&self) -> Track {
        let mut track = Track::new(TRACK_ID, "Markers");
        track.items = self
            .list
            .iter()
            .map(|m| {
                let mut tip = format!("{} · {}", m.label, format_frame_time(m.frame));
                if let Some(note) = m.note.as_deref().filter(|n| !n.is_empty()) {
                    tip = format!("{tip}\n{note}");
                }
                TrackItem::at(m.frame, color32(m.color))
                    .label(m.label.clone())
                    .tooltip(format!("{tip}\nDrag to move, double-click to edit"))
                    .draggable()
            })
            .collect();
        track
    }
}

pub fn color32(c: Rgba) -> Color32 {
    let [r, g, b, a] = c.0;
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

pub fn rgba(c: Color32) -> Rgba {
    Rgba(c.to_srgba_unmultiplied())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_numbers_labels_cycles_colours_and_skips_duplicates() {
        let mut m = Markers::default();
        let a = m.add(100);
        let b = m.add(50);
        assert_eq!(m.len(), 2);
        assert_eq!(m.get(a).unwrap().label, "Marker 1");
        assert_eq!(m.get(b).unwrap().label, "Marker 2");
        assert_ne!(m.get(a).unwrap().color, m.get(b).unwrap().color);
        assert_eq!(m.add(100), a, "same frame: no second marker");
        assert_eq!(m.len(), 2);
        // Removing doesn't reuse a number.
        assert!(m.remove(b));
        assert!(!m.remove(b));
        let c = m.add(70);
        assert_eq!(m.get(c).unwrap().label, "Marker 3");
        for _ in 0..PALETTE.len() {
            m.add(1000 + m.len() as Frame);
        }
        let colour = |label: &str| m.all().iter().find(|x| x.label == label).unwrap().color;
        assert_eq!(
            colour("Marker 1"),
            colour(&format!("Marker {}", PALETTE.len() + 1)),
            "colours cycle"
        );
    }

    #[test]
    fn markers_from_a_session_number_on_after_the_highest() {
        let mut saved = Markers::default();
        for f in [10, 20, 30] {
            saved.add(f);
        }
        let first = saved.all()[0].id;
        saved.remove(first);
        saved.get_mut(saved.all()[0].id).unwrap().label = "edgeguard".into();
        let mut m = Markers::from_list(saved.all().to_vec());
        assert_eq!(m.all(), saved.all());
        let id = m.add(40);
        assert_eq!(m.get(id).unwrap().label, "Marker 4");
        let mut renamed = Markers::from_list(vec![saved.all()[0].clone()]);
        let id = renamed.add(50);
        assert_eq!(
            renamed.get(id).unwrap().label,
            "Marker 2",
            "no number: after the count"
        );
    }

    #[test]
    fn insert_keeps_the_marker_and_skips_taken_frames() {
        let mut m = Markers::default();
        m.add(100);
        let mut made = m.all()[0].clone();
        made.id = Uuid::new_v4();
        made.label = "Roy takes a stock".into();
        assert_eq!(m.insert(made.clone()), None, "frame 100 has one");
        made.frame = 200;
        assert_eq!(m.insert(made.clone()), Some(made.id));
        assert_eq!(m.get(made.id), Some(&made));
        assert!(m.has_frame(200) && !m.has_frame(300));
        let next = m.add(300);
        assert_eq!(m.get(next).unwrap().label, "Marker 2", "numbering goes on");
    }

    #[test]
    fn navigation_finds_the_neighbours() {
        let mut m = Markers::default();
        assert_eq!(m.next_after(0), None);
        for f in [300, -50, 120] {
            m.add(f);
        }
        assert_eq!(m.next_after(-123), Some(-50));
        assert_eq!(m.next_after(-50), Some(120), "strictly after");
        assert_eq!(m.next_after(300), None);
        assert_eq!(m.previous_before(1000), Some(300));
        assert_eq!(m.previous_before(120), Some(-50), "strictly before");
        assert_eq!(m.previous_before(-50), None);
    }

    #[test]
    fn sorted_and_track_keep_creation_order_for_items() {
        let mut m = Markers::default();
        let a = m.add(300);
        m.add(-50);
        m.add(120);
        let sorted: Vec<_> = m.sorted().into_iter().map(|i| m.all()[i].frame).collect();
        assert_eq!(sorted, [-50, 120, 300]);
        let t = m.track();
        assert_eq!(t.id, TRACK_ID);
        let frames: Vec<_> = t.items.iter().map(|i| i.start).collect();
        assert_eq!(frames, [300, -50, 120], "item index = position in all()");
        assert!(t.items.iter().all(|i| i.draggable));
        assert_eq!(t.items[0].label.as_deref(), Some("Marker 1"));

        // Moving past another marker keeps its index.
        m.move_to(a, -100, -123, 500);
        assert_eq!(m.at_index(0).unwrap().id, a);
        assert_eq!(m.at_index(0).unwrap().frame, -100);
        m.move_to(a, 9999, -123, 500);
        assert_eq!(m.get(a).unwrap().frame, 500, "clamped to the replay");
        m.move_to(a, -9999, -123, 500);
        assert_eq!(m.get(a).unwrap().frame, -123);
    }

    #[test]
    fn tooltip_has_label_time_and_note() {
        let mut m = Markers::default();
        let id = m.add(svr_core::consts::FIRST_PLAYABLE_FRAME + 60 * 65 + 30);
        m.get_mut(id).unwrap().note = Some("missed tech chase".into());
        let tip = m.track().items[0].tooltip.clone().unwrap();
        assert!(tip.starts_with("Marker 1 · 1:05.30\nmissed tech chase"), "{tip}");
    }

    #[test]
    fn colours_round_trip() {
        for c in PALETTE {
            assert_eq!(rgba(color32(c)), c);
        }
    }
}
