//! Why each punish happened, in the viewer, and the coach's review of it (plan 9.7): the verdicts of
//! `svr_analysis::attribution` (9.2) as timeline rows, as a list in the side panel to go through, confirm,
//! change or dismiss, and as a card over the view that shows the evidence with the player's controller.
//!
//! [`model`] is what is known about a game and lays the reviews over the verdicts; [`TabAnalysis`] is a
//! tab's part (pure, tested without egui); [`service`] computes it on a background thread; [`ui`] is the
//! side panel's section and the summary card the library's details panel shows too; [`evidence`] draws
//! over the view.
//!
//! The coach has the last word: a review stands instead of the detector's verdict everywhere, is saved
//! with the tab in the session file, and stays when the rules change.

pub mod evidence;
pub mod model;
pub mod service;
pub mod ui;

use crate::viewer::timeline::Track;
use crate::viewer::timeline::track::TrackItem;
use eframe::egui::Color32;
use model::{GameAnalysis, Judged, Key, judge, kind_name};
use service::{Outcome, Prefs, Request};
use std::sync::Arc;
use svr_analysis::attribution::{Attribution, Confidence, DECISION, EXECUTION, OUTPLAYED, TRADE};
use svr_core::Frame;
use svr_core::consts::format_frame_time;
use svr_core::types::{Marker, ReviewStatus, Rgba, VerdictReview};
use uuid::Uuid;

/// Ids of the rows start with this (`mistakes.p1`).
pub const TRACK_PREFIX: &str = "mistakes.p";

/// Where a tab's analysis is.
#[derive(Clone, Debug, Default)]
pub enum State {
    #[default]
    Idle,
    Waiting(Request),
    Ready(Request, Arc<GameAnalysis>),
    Failed(Request, String),
}

/// Which verdicts the list shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Which {
    /// Execution and decision mistakes.
    #[default]
    Mistakes,
    Class(&'static str),
    All,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    pub which: Which,
    /// Only this player's.
    pub port: Option<u8>,
    /// Only those the coach hasn't looked at.
    pub open: bool,
}

impl Filter {
    /// Dismissed ones only show under [`Which::All`] (to take the dismissal back), and the one
    /// that is selected always does (so it doesn't vanish under the coach's click).
    fn fits(&self, j: &Judged, selected: Option<Key>) -> bool {
        if self.port.is_some_and(|p| p != j.found.port) {
            return false;
        }
        if selected == Some(j.key()) {
            return true;
        }
        let which = match self.which {
            Which::Mistakes => j.is_mistake(),
            Which::Class(c) => j.class == c && !j.dismissed(),
            Which::All => true,
        };
        which && !(self.open && j.review.is_some())
    }
}

/// A tab's analysis and the coach's reviews.
#[derive(Clone, Debug)]
pub struct TabAnalysis {
    pub state: State,
    /// Every review, also of punishes that weren't found this time.
    reviews: Vec<VerdictReview>,
    /// The rows on the timeline, and the evidence over the view (saved with the tab).
    pub rows: bool,
    pub notes: bool,
    // Not saved:
    pub filter: Filter,
    /// The verdict opened in the list.
    pub selected: Option<Key>,
    /// Whether markers made from verdicts pause playback.
    pub pause_markers: bool,
    /// What the last "create markers" did.
    pub note: Option<String>,
    /// Counts the reviews' changes, so that what is drawn from them knows when to be made again.
    changes: u64,
}

impl Default for TabAnalysis {
    fn default() -> Self {
        Self {
            state: State::Idle,
            reviews: Vec::new(),
            rows: true,
            notes: true,
            filter: Filter::default(),
            selected: None,
            pause_markers: true,
            note: None,
            changes: 0,
        }
    }
}

/// What the timeline rows depend on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TracksKey(bool, usize, u64);

impl TabAnalysis {
    /// A tab opened from a session.
    pub fn new(reviews: Vec<VerdictReview>) -> Self {
        Self {
            reviews,
            ..Self::default()
        }
    }

    /// The same reviews and switches, nothing computed yet (a duplicated tab).
    pub fn duplicate(&self) -> Self {
        Self {
            rows: self.rows,
            notes: self.notes,
            pause_markers: self.pause_markers,
            ..Self::new(self.reviews.clone())
        }
    }

    /// Ask for the analysis when it isn't there for `path` and `prefs`, and pick it up.
    pub fn update(&mut self, ctx: &eframe::egui::Context, path: &std::path::Path, prefs: Prefs) {
        let want = Request {
            path: path.to_path_buf(),
            prefs,
        };
        let asked = match &self.state {
            State::Idle => None,
            State::Waiting(r) | State::Ready(r, _) | State::Failed(r, _) => Some(r),
        };
        if asked != Some(&want) {
            self.state = match service::request(ctx, want.clone()) {
                Ok(()) => State::Waiting(want),
                Err(e) => State::Failed(want, e),
            };
        }
        if let State::Waiting(r) = &self.state
            && let Some(outcome) = service::result(r)
        {
            self.state = Self::answered(r.clone(), outcome);
        }
    }

    fn answered(r: Request, outcome: Outcome) -> State {
        match outcome {
            Ok(a) => State::Ready(r, a),
            Err(e) => State::Failed(r, e),
        }
    }

    pub fn analysis(&self) -> Option<&Arc<GameAnalysis>> {
        match &self.state {
            State::Ready(_, a) => Some(a),
            _ => None,
        }
    }

    /// Every verdict as it stands, by frame.
    pub fn judged(&self) -> Vec<Judged<'_>> {
        self.analysis()
            .map(|a| judge(&a.verdicts, &self.reviews))
            .unwrap_or_default()
    }

    /// The list's verdicts.
    pub fn listed(&self) -> Vec<Judged<'_>> {
        let mut out = self.judged();
        out.retain(|j| self.filter.fits(j, self.selected));
        out
    }

    pub fn reviews(&self) -> &[VerdictReview] {
        &self.reviews
    }

    /// How many of the verdicts that are mistakes (or were, before the coach looked) have been
    /// looked at, and how many there are.
    pub fn progress(&self) -> (usize, usize) {
        let all = self.judged();
        let theirs = |j: &&Judged| [EXECUTION, DECISION].contains(&j.found.class.as_str()) || j.is_mistake();
        let seen = all.iter().filter(theirs).filter(|j| j.review.is_some()).count();
        (seen, all.iter().filter(theirs).count())
    }

    fn put(&mut self, at: Key, status: ReviewStatus, class: String, subcategory: Option<String>) {
        let review = VerdictReview {
            frame: at.0,
            port: at.1,
            status,
            class,
            subcategory,
        };
        match self.reviews.iter_mut().find(|r| (r.frame, r.port) == at) {
            Some(r) => *r = review,
            None => {
                self.reviews.push(review);
                self.reviews.sort_by_key(|r| (r.frame, r.port));
            }
        }
        self.changes += 1;
    }

    /// Say about the verdict `at` that it is right as it stands.
    pub fn confirm(&mut self, at: Key) {
        self.keep(at, None);
    }

    /// Say that it isn't worth mentioning.
    pub fn dismiss(&mut self, at: Key) {
        self.keep(at, Some(ReviewStatus::Dismissed));
    }

    fn keep(&mut self, at: Key, status: Option<ReviewStatus>) {
        let judged = self.judged();
        let Some(j) = judged.iter().find(|j| j.key() == at) else {
            return;
        };
        let (class, sub) = (j.class.to_string(), j.subcategory.map(str::to_string));
        let found = Self::same(j.found, &class, sub.as_deref());
        let status = status.unwrap_or(if found {
            ReviewStatus::Confirmed
        } else {
            ReviewStatus::Changed
        });
        self.put(at, status, class, sub);
    }

    fn same(found: &Attribution, class: &str, sub: Option<&str>) -> bool {
        found.class == class && found.subcategory.as_deref() == sub
    }

    /// Say what it was instead. (What the detector said counts as confirming it.)
    pub fn change(&mut self, at: Key, class: &str, sub: Option<&str>) {
        let verdicts = self.analysis().map(|a| a.verdicts.as_slice()).unwrap_or_default();
        let Some(found) = verdicts.iter().find(|a| model::key(a) == at) else {
            return;
        };
        let status = if Self::same(found, class, sub) {
            ReviewStatus::Confirmed
        } else {
            ReviewStatus::Changed
        };
        self.put(at, status, class.to_string(), sub.map(str::to_string));
    }

    /// Take the review back: the detector's verdict stands again.
    pub fn reset(&mut self, at: Key) {
        self.reviews.retain(|r| (r.frame, r.port) != at);
        self.changes += 1;
    }

    /// The listed verdict to go to after (`forward`) or before the selected one; from none selected,
    /// the first from `frame` on, or the last before it.
    pub fn step(&self, forward: bool, frame: Frame) -> Option<Judged<'_>> {
        let list = self.listed();
        let here = self.selected.and_then(|s| list.iter().position(|j| j.key() == s));
        let to = match (here, forward) {
            (Some(i), true) => Some(i + 1),
            (Some(i), false) => i.checked_sub(1),
            (None, true) => list.iter().position(|j| j.at() >= frame),
            (None, false) => list.iter().rposition(|j| j.at() < frame),
        };
        list.get(to?).copied()
    }

    pub fn tracks_key(&self) -> TracksKey {
        let analysis = self.analysis().map_or(0, |a| Arc::as_ptr(a) as usize);
        TracksKey(self.rows, analysis, self.changes)
    }

    /// A row per player with their mistakes, from where each began to the hit, coloured by class. A
    /// click goes to where it began. `players` are the stock rows (`stocks.pN`), for the colours.
    /// A game of two has both rows from the start, also while they are empty: rows that came later
    /// would push the buttons above the timeline away from under the pointer.
    pub fn tracks(&self, players: &[Track]) -> Vec<Track> {
        if !self.rows || players.len() != 2 {
            return Vec::new();
        }
        let judged = self.judged();
        players
            .iter()
            .filter_map(|p| {
                let n: u8 = p.id.strip_prefix("stocks.p")?.parse().ok()?;
                let mut t = Track::new(format!("{TRACK_PREFIX}{n}"), format!("P{n} mistakes"));
                t.label_color = p.label_color;
                t.items = judged
                    .iter()
                    .filter(|j| j.is_mistake() && j.found.port + 1 == n)
                    .map(item)
                    .collect();
                Some(t)
            })
            .collect()
    }
}

/// Whether a timeline row is one of these.
pub fn is_track(id: &str) -> bool {
    id.starts_with(TRACK_PREFIX)
}

/// The colour of a class.
pub fn color(class: &str) -> Rgba {
    Rgba(match class {
        EXECUTION => [240, 150, 40, 255],
        DECISION => [170, 110, 240, 255],
        OUTPLAYED => [70, 170, 190, 255],
        TRADE => [200, 200, 90, 255],
        _ => [150, 150, 150, 255],
    })
}

pub fn color32(class: &str) -> Color32 {
    let [r, g, b, a] = color(class).0;
    Color32::from_rgba_unmultiplied(r, g, b, a)
}

/// Verdicts the detector isn't sure of and the coach hasn't looked at are drawn fainter.
const UNSURE_ALPHA: u8 = 130;

fn unsure(j: &Judged) -> bool {
    j.found.confidence == Confidence::Low && j.review.is_none()
}

fn item(j: &Judged) -> TrackItem {
    let mut c = color32(j.class);
    if unsure(j) {
        c = Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), UNSURE_ALPHA);
    }
    let base = if j.at() < j.found.frame {
        TrackItem::range(j.at(), j.found.frame, c)
    } else {
        TrackItem::at(j.at(), c)
    };
    base.seek_to(j.at())
        .tooltip(format!("{}\nClick to go to where it began", describe(j)))
}

/// A verdict in full: what it is, the sentence, and the evidence with its times.
pub fn describe(j: &Judged) -> String {
    let mut out = format!("{}: {}", model::class_name(j.class), j.name());
    match j.review {
        Some(ReviewStatus::Confirmed) => out += " (confirmed)",
        Some(ReviewStatus::Changed) => {
            let was = kind_name(&j.found.class, j.found.subcategory.as_deref());
            out += &format!(" (your verdict; found: {was})");
        }
        Some(ReviewStatus::Dismissed) => out += " (dismissed)",
        None if unsure(j) => out += " (not sure)",
        None => {}
    }
    // (the sentence argues for the detector's verdict)
    if j.review != Some(ReviewStatus::Changed) {
        out += &format!("\n{}", j.found.text);
    }
    for e in &j.found.evidence {
        out += &format!("\n{}  {}", format_frame_time(e.frame), e.note);
    }
    out
}

/// A marker where the mistake began, with the evidence as its note; with `pause`, playback stops there.
pub fn marker_for(j: &Judged, pause: bool) -> Marker {
    let mut m = Marker {
        id: Uuid::new_v4(),
        frame: j.at(),
        label: format!("P{}: {}", j.found.port + 1, j.name()),
        color: color(j.class),
        note: Some(evidence::notes(j)),
        actions: Vec::new(),
        take_over: None,
    };
    if pause {
        crate::viewer::markers::actions::ensure_pause(&mut m);
    }
    m
}

#[cfg(test)]
mod tests;
