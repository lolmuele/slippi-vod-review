//! A player's report across the replays in the list (plan 9.8): made in the background ([`worker`]), shown in
//! the library in place of the list, every row opening the moments it counts, and saved as a page to send to
//! the student ([`page`]).

pub mod page;
pub mod trend;
pub mod worker;

use crate::library::browser::model::{Row as LibraryRow, ViewItem};
use crate::library::settings::background;
use crossbeam_channel::Receiver;
use eframe::egui::{self, Align2, Color32, FontId, Id, RichText, Sense, Ui, pos2, vec2};
use std::collections::HashSet;
use std::path::PathBuf;
use svr_analysis::report::{GameInfo, Moment, Report, Row};
use svr_core::Frame;
use worker::{Extras, Finished, Job, Running};

/// The newest games a report is made of; more take long and say little about how the player plays now.
pub const MAX_GAMES: usize = 500;
/// Other games that "usual" is worked out from (the newest).
const MAX_COMPARED: usize = 200;

#[derive(Clone, Debug, PartialEq)]
pub enum ReportAction {
    /// Open this replay at this frame.
    Open { path: PathBuf, frame: Frame },
}

/// The report on the filtered player over the list's games, or why there can't be one.
pub fn job(rows: &[LibraryRow], view: &[ViewItem], player: &str) -> Result<Job, String> {
    let player = player.trim();
    if player.is_empty() {
        return Err("Type the student's name or connect code under \"Player\" first".into());
    }
    let two = |r: &LibraryRow| r.players.len() == 2 && r.summary().is_some_and(|s| !s.is_teams);
    let mut theirs: Vec<(&LibraryRow, u8)> = view
        .iter()
        .filter_map(|v| Some((rows.get(v.row)?, v.focus?)))
        .filter(|(r, _)| two(r))
        .collect();
    if theirs.is_empty() {
        return Err(format!(
            "No games of two with {player} (and only them) in the list"
        ));
    }
    theirs.sort_by_key(|(r, _)| std::cmp::Reverse(r.date_ms));
    let left_out = theirs.len().saturating_sub(MAX_GAMES);
    theirs.truncate(MAX_GAMES);

    let characters = |r: &LibraryRow| -> [u8; 2] {
        let mut c = [0, 1].map(|i| r.players.get(i).map_or(u8::MAX, |p| p.character));
        c.sort_unstable();
        c
    };
    let matchups: HashSet<[u8; 2]> = theirs.iter().map(|(r, _)| characters(r)).collect();
    // Everything in the list is the player's own, also what was left out.
    let own: HashSet<usize> = view.iter().map(|v| v.row).collect();
    let mut others: Vec<&LibraryRow> = rows
        .iter()
        .enumerate()
        .filter(|(i, r)| !own.contains(i) && two(r) && matchups.contains(&characters(r)))
        .map(|(_, r)| r)
        .collect();
    others.sort_by_key(|r| std::cmp::Reverse(r.date_ms));

    let name = theirs
        .iter()
        .filter_map(|(r, port)| r.players.iter().find(|p| p.port == *port))
        .map(|p| p.label.as_str())
        .find(|l| !l.is_empty())
        .unwrap_or(player);
    Ok(Job {
        player: name.to_string(),
        left_out,
        games: theirs.iter().map(|(r, port)| info(r, *port)).collect(),
        compare: others
            .iter()
            .take(MAX_COMPARED)
            .map(|r| r.entry.path.clone())
            .collect(),
    })
}

fn info(r: &LibraryRow, port: u8) -> GameInfo {
    let named = |mine: bool| {
        let p = r.players.iter().find(|p| (p.port == port) == mine)?;
        Some(match p.label.as_str() {
            "" => p.character_short().to_string(),
            l if !mine => format!("{} {l}", p.character_short()),
            _ => p.character_short().to_string(),
        })
    };
    GameInfo {
        path: r.entry.path.clone(),
        played_at_ms: r.date_ms,
        label: format!(
            "{} {} vs {}",
            r.date,
            named(true).unwrap_or_default(),
            named(false).unwrap_or_default()
        ),
        port,
        won: r.outcome(port),
    }
}

#[derive(Default)]
enum State {
    #[default]
    Closed,
    Making(Running),
    Ready(Box<Finished>),
    Failed(String),
}

/// The report shown in the library.
#[derive(Default)]
pub struct ReportView {
    state: State,
    /// The opened row: section and row.
    open: Option<(usize, usize)>,
    saving: Option<Receiver<Option<Result<PathBuf, String>>>>,
    note: Option<Result<String, String>>,
}

const ROW_H: f32 = 20.0;
const NAME_W: f32 = 330.0;
const CELL_W: f32 = 170.0;

/// The id of a row, so tests can click it.
pub fn row_id(section: usize, row: usize) -> Id {
    Id::unique(("report-row", section, row))
}

/// The id of an opened row's example.
pub fn moment_id(index: usize) -> Id {
    Id::unique(("report-moment", index))
}

impl ReportView {
    /// Whether it takes the place of the list.
    pub fn is_open(&self) -> bool {
        !matches!(self.state, State::Closed)
    }

    pub fn start(&mut self, ctx: &egui::Context, job: Job, extras: Extras) {
        self.close();
        self.state = match Running::start(ctx, job, extras) {
            Ok(r) => State::Making(r),
            Err(e) => State::Failed(e),
        };
    }

    /// Say why there is no report.
    pub fn refuse(&mut self, why: String) {
        self.close();
        self.state = State::Failed(why);
    }

    pub fn close(&mut self) {
        if let State::Making(r) = &self.state {
            r.progress.cancel();
        }
        *self = Self::default();
    }

    #[cfg(test)]
    pub fn finished(&self) -> Option<&Finished> {
        match &self.state {
            State::Ready(f) => Some(f),
            _ => None,
        }
    }

    pub fn show(&mut self, ui: &mut Ui) -> Option<ReportAction> {
        if let State::Making(r) = &self.state
            && let Some(done) = r.poll()
        {
            self.state = match done {
                Ok(f) => State::Ready(Box::new(f)),
                Err(e) => State::Failed(e),
            };
        }
        if let Some(rx) = &self.saving
            && let Ok(saved) = rx.try_recv()
        {
            self.saving = None;
            self.note = saved.map(|r| r.map(|p| format!("Saved to {}", p.display())));
        }
        let mut close = false;
        let mut save = false;
        ui.horizontal(|ui| {
            close = ui.button("Back").clicked();
            if let State::Ready(f) = &self.state {
                ui.heading(format!("{} – {} games", f.player, f.report.games.len()));
                save = ui
                    .add_enabled(self.saving.is_none(), egui::Button::new("Save as a page…"))
                    .on_hover_text("One HTML file to send to the student: it opens in any browser, and can be printed or saved as PDF from there")
                    .clicked();
            }
            crate::app::help::button(ui, crate::app::help::REPORT);
            match &self.note {
                Some(Ok(t)) => {
                    ui.label(t);
                }
                Some(Err(e)) => {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                None => {}
            }
        });
        ui.separator();
        if save {
            self.save(ui.ctx());
        }
        let mut action = None;
        match &self.state {
            State::Closed => {}
            State::Failed(e) => {
                ui.colored_label(ui.visuals().error_fg_color, format!("No report: {e}"));
            }
            State::Making(r) => {
                ui.add_space(24.0);
                ui.vertical_centered(|ui| {
                    ui.label(format!("Going through {}'s games…", r.player));
                    ui.add(
                        egui::ProgressBar::new(r.progress.share())
                            .desired_width(320.0)
                            .show_percentage(),
                    );
                });
            }
            State::Ready(f) => {
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .show(ui, |ui| action = body(ui, f, &mut self.open));
            }
        }
        if close {
            self.close();
        }
        action
    }

    fn save(&mut self, ctx: &egui::Context) {
        let State::Ready(f) = &self.state else { return };
        let page = page::page(f);
        let plain = |c: char| {
            if c.is_alphanumeric() || " -_".contains(c) {
                c
            } else {
                '_'
            }
        };
        let name: String = f.player.chars().map(plain).collect();
        self.note = None;
        self.saving = background(ctx, "report-dialog", move || {
            let path = rfd::FileDialog::new()
                .set_title("Save the report")
                .add_filter("Web page", &["html"])
                .set_file_name(format!("Report {name}.html"))
                .save_file()?;
            Some(match std::fs::write(&path, page) {
                Ok(()) => Ok(path),
                Err(e) => Err(format!("can't save {}: {e}", path.display())),
            })
        });
    }
}

fn body(ui: &mut Ui, f: &Finished, open: &mut Option<(usize, usize)>) -> Option<ReportAction> {
    let r = &f.report;
    let mut action = None;
    if f.left_out > 0 {
        ui.label(format!(
            "The newest {MAX_GAMES} games; {} older ones are left out.",
            f.left_out
        ));
    }
    if !f.skipped.is_empty() {
        let list: Vec<String> = f.skipped.iter().map(|(g, why)| format!("{g}: {why}")).collect();
        ui.colored_label(
            ui.visuals().warn_fg_color,
            format!("{} games couldn't be used.", list.len()),
        )
        .on_hover_text(list.join("\n"));
    }
    if r.games.is_empty() {
        ui.label("None of the games could be used.");
        return None;
    }
    let drawable = r.trends.iter().any(|t| trend::Plot::new(t).is_some());
    if drawable {
        ui.horizontal_wrapped(|ui| {
            for t in &r.trends {
                if let Some(game) = trend::show(ui, r, t).and_then(|g| r.games.get(g)) {
                    action = Some(ReportAction::Open {
                        path: game.path.clone(),
                        frame: svr_core::consts::FIRST_FRAME,
                    });
                }
            }
        });
        ui.label(RichText::new(trend::ABOUT).weak().small());
    }
    for (i, s) in r.sections.iter().enumerate() {
        ui.add_space(12.0);
        ui.heading(s.title);
        ui.label(RichText::new(s.about).weak());
        line(ui, None, "", false, s.columns.iter().copied(), false);
        for (j, row) in s.rows.iter().enumerate() {
            let here = *open == Some((i, j));
            let resp = line(
                ui,
                Some(row_id(i, j)),
                &row.name,
                row.part,
                row.cells.iter().map(String::as_str),
                here,
            );
            let hint = match (row.hint.as_str(), row.moments.len()) {
                (h, 0) => h.to_string(),
                ("", n) => format!("Click to list {n}"),
                (h, n) => format!("{h}\nClick to list {n}"),
            };
            if resp.clicked() && !row.moments.is_empty() {
                *open = (!here).then_some((i, j));
            }
            if !hint.is_empty() {
                resp.on_hover_text(hint);
            }
            if here {
                action = examples(ui, r, row).or(action);
            }
        }
    }
    ui.add_space(12.0);
    let usual = match r.compared_with {
        0 => String::new(),
        n => format!(" \"Usual\" is from {n} other games in your library with the same characters."),
    };
    ui.label(
        RichText::new(format!(
            "Made in {:.1} s.{usual} Verdicts you changed in the open tabs count as you changed them.",
            f.took.as_secs_f32()
        ))
        .weak(),
    );
    action
}

/// One line of a table, clickable as a whole when it has an id.
fn line<'a>(
    ui: &mut Ui,
    id: Option<Id>,
    name: &str,
    part: bool,
    cells: impl Iterator<Item = &'a str> + Clone,
    open: bool,
) -> egui::Response {
    let width = NAME_W + CELL_W * cells.clone().count() as f32;
    let (rect, _) = ui.allocate_exact_size(vec2(width, ROW_H), Sense::hover());
    let resp = match id {
        Some(id) => ui
            .interact(rect, id, Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand),
        None => ui.interact(rect, ui.next_auto_id(), Sense::hover()),
    };
    let v = ui.visuals();
    if open {
        ui.painter().rect_filled(rect, 3.0, v.selection.bg_fill);
    } else if id.is_some() && resp.hovered() {
        ui.painter()
            .rect_filled(rect, 3.0, v.widgets.hovered.weak_bg_fill);
    }
    let color: Color32 = match (id, open, part) {
        (None, ..) => v.weak_text_color(),
        (_, true, _) => v.selection.stroke.color,
        (_, _, true) => v.text_color(),
        (_, _, false) => v.strong_text_color(),
    };
    let font = FontId::proportional(if part { 12.5 } else { 14.0 });
    let text = |x: f32, s: &str, room: f32| {
        // (a long name ends at its column)
        let clip = egui::Rect::from_min_size(pos2(x, rect.top()), vec2(room, rect.height()));
        ui.painter().with_clip_rect(clip.intersect(ui.clip_rect())).text(
            pos2(x, rect.center().y),
            Align2::LEFT_CENTER,
            s,
            font.clone(),
            color,
        );
    };
    let indent = if part { 22.0 } else { 6.0 };
    text(rect.left() + indent, name, NAME_W - indent - 6.0);
    for (i, c) in cells.enumerate() {
        text(rect.left() + NAME_W + CELL_W * i as f32, c, CELL_W - 6.0);
    }
    resp
}

/// The moments of the opened row, newest first.
fn examples(ui: &mut Ui, r: &Report, row: &Row) -> Option<ReportAction> {
    let mut action = None;
    ui.indent("examples", |ui| {
        let h = ui.spacing().interact_size.y;
        let n = row.moments.len();
        egui::ScrollArea::vertical()
            .id_salt("examples")
            .max_height(h * 10.0)
            .min_scrolled_height(h * n.clamp(1, 10) as f32)
            .auto_shrink([false, true])
            .show_rows(ui, h, n, |ui, shown| {
                for i in shown {
                    let m: &Moment = &row.moments[n - 1 - i];
                    let resp = ui
                        .add(egui::Button::selectable(false, page::where_at(r, m)).truncate())
                        .on_hover_text("Open the replay at this moment");
                    ui.ctx().data_mut(|d| d.insert_temp(moment_id(i), resp.rect));
                    if resp.clicked()
                        && let Some(g) = r.games.get(m.game)
                    {
                        action = Some(ReportAction::Open {
                            path: g.path.clone(),
                            frame: m.frame,
                        });
                    }
                }
            });
    });
    action
}

#[cfg(test)]
mod tests;
