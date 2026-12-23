//! Replay details panel (plan 1.4): the selected replay's stats (5.0) and the stocks it lost,
//! each a link into the viewer.
//!
//! Stats are computed on one background thread that only works on the latest request (moving
//! through the list with the arrow keys doesn't queue up every replay passed), and kept in a
//! small cache keyed by file, size and modification time.

pub mod model;

use crate::library::browser::model::{Row, format_duration};
use crate::viewer::analysis::model::{GameAnalysis, judge};
use crate::viewer::analysis::service::{Prefs, analyse_replay};
use crate::viewer::analysis::ui::{Named, summary};
use crate::viewer::sources::twod::paint::port_color;
use crossbeam_channel::{Receiver, Sender, unbounded};
use eframe::egui::{self, Color32, RichText, Sense, Ui};
use model::{Details, Kill, NONE, StockLoss};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use svr_core::Frame;
use svr_core::consts::FIRST_PLAYABLE_FRAME;
use svr_core::melee::character_short_name;

/// One version of a replay file: a file that changed on disk is computed again.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    path: PathBuf,
    size: u64,
    mtime_ms: i64,
    /// Counts the changes of what the analysis depends on besides the file.
    prefs: u32,
}

impl Key {
    fn of(row: &Row, prefs: u32) -> Self {
        Self {
            path: row.entry.path.clone(),
            size: row.entry.size,
            mtime_ms: row.entry.mtime_ms,
            prefs,
        }
    }
}

/// What was computed, and how long reading and computing took.
#[derive(Clone)]
struct Computed {
    details: Arc<Details>,
    /// Why each punish happened, habits and punish quality (9.7), or why there is none.
    analysis: Result<Arc<GameAnalysis>, String>,
    #[cfg_attr(not(test), allow(dead_code))] // (a test holds it to a second)
    took: Duration,
}

type Outcome = Result<Computed, String>;

/// Results kept; a few kilobytes each.
const CACHE_SIZE: usize = 64;

pub enum DetailsAction {
    /// Open the replay in the viewer at this frame.
    Open { path: PathBuf, frame: Frame },
}

#[derive(Default)]
pub struct DetailsPanel {
    worker: Option<Worker>,
    cache: HashMap<Key, Outcome>,
    /// Cache keys, oldest first.
    order: VecDeque<Key>,
    /// Asked for and not back yet.
    pending: Option<Key>,
    /// The settings the analysis uses, and how often they changed.
    prefs: Prefs,
    prefs_changes: u32,
}

struct Worker {
    requests: Sender<(Key, Prefs)>,
    results: Receiver<(Key, Outcome)>,
}

impl Worker {
    fn start(ctx: &egui::Context) -> Option<Self> {
        let (requests, jobs) = unbounded::<(Key, Prefs)>();
        let (done, results) = unbounded();
        let ctx = ctx.clone();
        std::thread::Builder::new()
            .name("details".into())
            .spawn(move || {
                while let Ok(mut job) = jobs.recv() {
                    // Only the latest request matters.
                    while let Ok(newer) = jobs.try_recv() {
                        job = newer;
                    }
                    let (key, prefs) = job;
                    let outcome = compute(&key.path, &prefs);
                    if done.send((key, outcome)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
            })
            .ok()?;
        Some(Self { requests, results })
    }
}

/// Read a replay and compute what the panel shows (on the worker thread).
fn compute(path: &Path, prefs: &Prefs) -> Outcome {
    let start = Instant::now();
    let replay = svr_replay::read_frames(path).map_err(|e| e.to_string())?;
    // The stats are a port of JavaScript that never ran on every odd replay: a panic must not
    // take the worker down with it.
    let details = std::panic::catch_unwind(|| {
        use svr_analysis::stats::{Game, compute};
        let game = Game::from_replay(&replay);
        let ports = game.players.iter().map(|p| p.index).collect();
        Details::new(&compute(&game), ports)
    })
    .map_err(|_| "computing the stats failed on this replay".to_string())?;
    let analysis = analyse_replay(&replay, prefs).map(Arc::new);
    Ok(Computed {
        details: Arc::new(details),
        analysis,
        took: start.elapsed(),
    })
}

impl DetailsPanel {
    /// The settings the analysis uses (the app sets them before [`DetailsPanel::show`]).
    pub fn set_prefs(&mut self, prefs: Prefs) {
        if self.prefs != prefs {
            self.prefs = prefs;
            self.prefs_changes += 1;
        }
    }

    fn remember(&mut self, key: Key, outcome: Outcome) {
        if self.pending.as_ref() == Some(&key) {
            self.pending = None;
        }
        if self.cache.insert(key.clone(), outcome).is_none() {
            self.order.push_back(key);
        }
        while self.order.len() > CACHE_SIZE {
            if let Some(old) = self.order.pop_front() {
                self.cache.remove(&old);
            }
        }
    }

    /// The result for `row`, asking the worker for it if needed; `None` while it's computed.
    fn get(&mut self, ctx: &egui::Context, row: &Row) -> Option<&Outcome> {
        if self.worker.is_none() {
            self.worker = Worker::start(ctx);
        }
        let mut arrived = Vec::new();
        if let Some(w) = &self.worker {
            arrived.extend(w.results.try_iter());
        }
        for (k, o) in arrived {
            self.remember(k, o);
        }
        let key = Key::of(row, self.prefs_changes);
        if !self.cache.contains_key(&key) && self.pending.as_ref() != Some(&key) {
            match &self.worker {
                Some(w) if w.requests.send((key.clone(), self.prefs.clone())).is_ok() => {
                    self.pending = Some(key.clone())
                }
                _ => self.remember(key.clone(), Err("couldn't start the stats thread".into())),
            }
        }
        self.cache.get(&key)
    }

    /// The panel for the selected replay, if there is one.
    pub fn show(&mut self, ui: &mut Ui, row: Option<&Row>) -> Option<DetailsAction> {
        let mut action = None;
        let Some(row) = row else {
            ui.add_space(8.0);
            ui.weak("Click a replay in the list to see its stats here: how each stock was lost, the mistakes, and the numbers.");
            return None;
        };
        egui::ScrollArea::vertical().show(ui, |ui| {
            header(ui, row);
            if row.entry.replay.is_ok() {
                let b = ui.button(RichText::new("Watch this replay").strong());
                if b.on_hover_text("Or double-click it in the list").clicked() {
                    action = Some(DetailsAction::Open {
                        path: row.entry.path.clone(),
                        frame: svr_core::consts::FIRST_FRAME,
                    });
                }
            }
            ui.separator();
            if let Err(e) = &row.entry.replay {
                ui.label(format!("Can't read this replay: {e}"));
                return;
            }
            match self.get(ui.ctx(), row) {
                None => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Computing stats…");
                    });
                }
                Some(Err(e)) => {
                    ui.label(format!("No stats: {e}"));
                }
                Some(Ok(c)) => {
                    let c = c.clone();
                    action = body(ui, row, &c).or(action.take());
                }
            }
        });
        action
    }
}

/// `P1 Roy`
fn player_name(row: &Row, port: u8) -> String {
    let ch = row
        .players
        .iter()
        .find(|p| p.port == port)
        .map_or("?", |p| character_short_name(p.character));
    format!("P{} {ch}", port + 1)
}

fn player_label(ui: &mut Ui, row: &Row, port: u8) -> egui::Response {
    let text = RichText::new(player_name(row, port))
        .color(port_color(port))
        .strong();
    let r = ui.label(text);
    match row.players.iter().find(|p| p.port == port) {
        Some(p) if !p.label.is_empty() => r.on_hover_text(&p.label),
        _ => r,
    }
}

fn header(ui: &mut Ui, row: &Row) {
    for p in &row.players {
        ui.horizontal(|ui| {
            player_label(ui, row, p.port);
            if !p.label.is_empty() {
                ui.label(&p.label);
            }
        });
    }
    ui.label(format!(
        "{} · {} · {}",
        row.result_text(None),
        row.stage_name,
        row.duration
    ));
    ui.weak(&row.date);
}

fn body(ui: &mut Ui, row: &Row, c: &Computed) -> Option<DetailsAction> {
    let d = &*c.details;
    if !d.complete {
        ui.weak(format!(
            "The replay has no Game End: stats cover the game up to {}.",
            format_duration(d.last_frame - FIRST_PLAYABLE_FRAME)
        ));
    }
    if !d.singles {
        ui.weak("Punish, neutral, technique and stock stats are for 1v1 games only, as in Slippi Launcher.");
    }
    let mut action = None;
    if d.singles {
        ui.label(RichText::new("Stocks lost").strong())
            .on_hover_text("Click one to watch how it happened");
        if d.stock_losses.is_empty() {
            ui.weak("None.");
        }
        for s in &d.stock_losses {
            if stock_row(ui, row, s).clicked() {
                action = Some(DetailsAction::Open {
                    path: row.entry.path.clone(),
                    frame: s.jump_to,
                });
            }
        }
        ui.add_space(8.0);
        why_punished(ui, row, c);
        ui.add_space(8.0);
    }
    egui::Grid::new("details-stats")
        .num_columns(d.ports.len() + 1)
        .striped(true)
        .spacing([12.0, 4.0])
        .show(ui, |ui| {
            ui.label("");
            for &p in &d.ports {
                player_label(ui, row, p);
            }
            ui.end_row();
            for s in &d.sections {
                ui.label(RichText::new(s.title).strong());
                ui.end_row();
                for r in &s.rows {
                    ui.label(r.label).on_hover_text(r.hint);
                    for v in &r.values {
                        if v == NONE {
                            ui.weak(v);
                        } else {
                            ui.label(v);
                        }
                    }
                    ui.end_row();
                }
            }
        });
    action
}

/// The summary of why each player was punished (9.7), as found: the coach's reviews are in their
/// session files.
fn why_punished(ui: &mut Ui, row: &Row, c: &Computed) {
    ui.label(RichText::new("Mistakes").strong())
        .on_hover_text("As found by the app. Open the replay to go through them and correct them.");
    match &c.analysis {
        Ok(a) => {
            let named = |&port: &u8| Named {
                port,
                name: player_name(row, port),
                color: port_color(port),
            };
            let players: Vec<Named> = c.details.ports.iter().map(named).collect();
            let judged = judge(&a.verdicts, &[]);
            summary(ui, egui::Id::unique("details-mistakes"), a, &judged, &players);
        }
        Err(e) => {
            ui.weak(format!("No analysis: {e}"));
        }
    }
}

/// The id of a lost stock's row.
pub fn stock_id(s: &StockLoss) -> egui::Id {
    egui::Id::unique(("details-stock", s.port, s.frame))
}

/// One lost stock, clickable as a whole: `0:42  P2 Puff  87%  Forward Smash by P1 Roy  ↑`.
fn stock_row(ui: &mut Ui, row: &Row, s: &StockLoss) -> egui::Response {
    let time = format_duration(s.frame - FIRST_PLAYABLE_FRAME);
    let how = match &s.kill {
        Kill::By { port, move_name, .. } => format!("{move_name} by {}", player_name(row, *port)),
        Kill::SelfDestruct => "Self-destruct".to_string(),
    };
    let dir = s.direction.map_or("", |d| d.arrow());
    let inner = ui
        .horizontal(|ui| {
            // The whole row is the link: its text isn't selectable.
            ui.style_mut().interaction.selectable_labels = false;
            ui.monospace(time);
            ui.label(RichText::new(player_name(row, s.port)).color(port_color(s.port)));
            ui.label(format!("{}%", s.percent));
            ui.label(how);
            // The proportional font has no arrows; the monospace one does.
            ui.monospace(dir);
        })
        .response;
    let resp = ui.interact(inner.rect, stock_id(s), Sense::click());
    if resp.hovered() {
        ui.painter().rect_stroke(
            inner.rect.expand(2.0),
            3.0,
            (1.0, Color32::GRAY),
            egui::StrokeKind::Outside,
        );
    }
    let lost = match s.count {
        1 => "their last stock".to_string(),
        n => format!("a stock ({} left)", n - 1),
    };
    let through = s
        .direction
        .map(|d| format!(" through the {}", d.word()))
        .unwrap_or_default();
    resp.on_hover_text(format!(
        "{} lost {lost}{through} at frame {}.\nClick to open the replay just before the {} (frame {}).",
        player_name(row, s.port),
        s.frame,
        if matches!(s.kill, Kill::SelfDestruct) {
            "loss"
        } else {
            "hit"
        },
        s.jump_to,
    ))
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};
    use jiff::tz::TimeZone;
    use svr_indexer::walk::FoundReplay;

    fn row(name: &str) -> Row {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../test/fixtures")
            .join(format!("{name}.slp"));
        let size = std::fs::metadata(&path).unwrap().len();
        let entry = svr_indexer::read_entry(&FoundReplay {
            path,
            size,
            mtime_ms: 1,
        });
        Row::new(entry, &TimeZone::UTC, None)
    }

    struct Harness {
        ctx: egui::Context,
        panel: DetailsPanel,
        time: f64,
    }

    impl Harness {
        fn new() -> Self {
            Self {
                ctx: egui::Context::default(),
                panel: DetailsPanel::default(),
                time: 0.0,
            }
        }

        fn frame(&mut self, row: &Row, events: Vec<Event>) -> Option<DetailsAction> {
            self.time += 1.0 / 60.0;
            let raw = RawInput {
                time: Some(self.time),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(600.0, 1400.0))),
                events,
                ..Default::default()
            };
            let mut action = None;
            let mut out = self.ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| action = self.panel.show(ui, Some(row)));
            });
            out.textures_delta.clear();
            action
        }

        /// Frames until the stats are in.
        fn wait(&mut self, row: &Row) {
            let start = Instant::now();
            while !self.panel.cache.contains_key(&Key::of(row, 0)) {
                assert!(start.elapsed() < Duration::from_secs(30), "stats timed out");
                std::thread::sleep(Duration::from_millis(5));
                self.frame(row, Vec::new());
            }
            self.frame(row, Vec::new());
        }

        fn click(&mut self, row: &Row, id: egui::Id) -> Option<DetailsAction> {
            let pos = self
                .ctx
                .read_response(id)
                .unwrap_or_else(|| panic!("no widget {id:?}"))
                .rect
                .center();
            let ev = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(row, vec![Event::PointerMoved(pos)]);
            let a = self.frame(row, vec![ev(true)]);
            let b = self.frame(row, vec![ev(false)]);
            a.or(b)
        }
    }

    #[test]
    fn shows_stats_and_links_stocks_into_the_viewer() {
        let row = row("ko-ps-roy-puff-v3.19.1");
        let mut h = Harness::new();
        h.frame(&row, Vec::new());
        assert!(h.panel.pending.is_some(), "asked the worker");
        h.wait(&row);
        let Some(Ok(Computed {
            details: d,
            analysis,
            took,
        })) = h.panel.cache.get(&Key::of(&row, 0)).cloned()
        else {
            panic!("no stats")
        };
        assert!(took < Duration::from_secs(1), "{took:?}");
        assert_eq!(d.stock_losses.len(), 4);
        let analysis = analysis.expect("an analysis");
        assert!(!analysis.verdicts.is_empty() && analysis.players.len() == 2);
        let target = &d.stock_losses[2];
        match h.click(&row, stock_id(target)) {
            Some(DetailsAction::Open { path, frame }) => {
                assert_eq!(path, row.entry.path);
                assert_eq!(frame, target.jump_to);
            }
            None => panic!("clicking a stock opened nothing"),
        }
        // Shown again from the cache, without asking the worker.
        h.frame(&row, Vec::new());
        assert!(h.panel.pending.is_none());
    }

    #[test]
    fn only_the_latest_request_is_computed_and_results_are_cached() {
        let rows: Vec<Row> = [
            "ko-fd-puff-falcon-v3.20",
            "lras-fod-fox-puff-v3.19.0",
            "doubles-lras-v3.19.1",
        ]
        .into_iter()
        .map(row)
        .collect();
        let mut h = Harness::new();
        for r in &rows {
            h.frame(r, Vec::new());
        }
        h.wait(&rows[2]);
        // The first may have started before the others arrived; the middle one was skipped
        // unless the worker was quick enough to take it alone.
        assert!(h.panel.cache.contains_key(&Key::of(&rows[2], 0)));
        // A file that changed on disk is a new key.
        let mut changed = rows[2].clone();
        changed.entry.mtime_ms += 1;
        h.frame(&changed, Vec::new());
        assert_eq!(h.panel.pending, Some(Key::of(&changed, 0)));
        h.wait(&changed);
    }

    #[test]
    fn fonts_have_the_glyphs() {
        use model::Direction;
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(RawInput::default(), |_| {});
        out.textures_delta.clear();
        for d in [Direction::Up, Direction::Down, Direction::Left, Direction::Right] {
            assert!(ctx.fonts_mut(|f| f.has_glyphs(&egui::FontId::monospace(12.0), d.arrow())));
        }
        for t in [NONE, "Computing stats…"] {
            assert!(
                ctx.fonts_mut(|f| f.has_glyphs(&egui::FontId::proportional(13.0), t)),
                "{t}"
            );
        }
    }

    #[test]
    fn cache_keeps_the_newest_results() {
        let mut p = DetailsPanel::default();
        let key = |i: i64| Key {
            path: "/r.slp".into(),
            size: 1,
            mtime_ms: i,
            prefs: 0,
        };
        for i in 0..(CACHE_SIZE as i64 + 5) {
            p.remember(key(i), Err("x".into()));
        }
        assert_eq!(p.cache.len(), CACHE_SIZE);
        assert_eq!(p.order.len(), CACHE_SIZE);
        assert!(!p.cache.contains_key(&key(4)));
        assert!(p.cache.contains_key(&key(5)));
    }

    #[test]
    fn unreadable_replays_say_so() {
        let mut r = row("ko-fd-puff-falcon-v3.20");
        r.entry.replay = Err("not a replay".into());
        let mut h = Harness::new();
        h.frame(&r, Vec::new());
        assert!(h.panel.pending.is_none(), "nothing to compute");
    }
}
