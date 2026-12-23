//! The replay browser (1.3): a virtualised table of the library with sorting, filters,
//! free-text search and pinned players. Only the visible rows are laid out; the filtered and
//! sorted list is rebuilt when the filter, the sort or the library changes (at most ~3×/s
//! while the indexer is still reading, so a first index doesn't make the list stutter).

pub mod model;

use crate::library::Library;
use crate::library::report::{self, worker::Job};
use crate::library::settings::format_count;
use eframe::egui::{self, Align, Color32, Key, Modifiers, RichText, Sense, TextEdit, Ui};
use egui_extras::{Column as TableColumn, TableBuilder};
use model::{Column, DateErrors, Filter, Row, Sort, ViewItem, build_view};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use svr_core::melee::{CHARACTERS, VERSUS_STAGES, stage_name};
use svr_core::settings::Settings;
use svr_core::types::{DamageKind, GameEndKind};

/// How often the list follows the library while the indexer is still reading.
const LIVE_REFRESH: Duration = Duration::from_millis(300);

/// What the browser asks the app to do.
#[derive(Clone, Debug, PartialEq)]
pub enum BrowserAction {
    /// Open the replay (Enter or double-click) in a viewer tab.
    Open(PathBuf),
    /// Store changed settings (pinned players).
    SaveSettings(Box<Settings>),
    /// Show the replay folders window.
    EditFolders,
    /// Make the filtered player's report over the listed games (9.8).
    Report(Box<Job>),
    /// It can't be made, and why.
    NoReport(String),
}

#[derive(Clone, PartialEq)]
struct ViewKey {
    generation: u64,
    filter: Filter,
    sort: Sort,
}

pub struct Browser {
    pub filter: Filter,
    sort: Sort,
    view: Vec<ViewItem>,
    view_key: Option<ViewKey>,
    built_at: Instant,
    date_errors: DateErrors,
    selected: Option<PathBuf>,
    /// Position of `selected` in `view`, found again on every rebuild.
    selected_pos: Option<usize>,
    scroll_to: Option<usize>,
}

impl Default for Browser {
    fn default() -> Self {
        Self {
            filter: Filter::default(),
            sort: Sort::default(),
            view: Vec::new(),
            view_key: None,
            built_at: Instant::now(),
            date_errors: DateErrors::default(),
            selected: None,
            selected_pos: None,
            scroll_to: None,
        }
    }
}

impl Browser {
    /// The selected replay (for the details panel, 1.4).
    pub fn selected(&self) -> Option<&Path> {
        self.selected.as_deref()
    }

    fn refresh(&mut self, ctx: &egui::Context, library: &Library) {
        let key = ViewKey {
            generation: library.generation,
            filter: self.filter.clone(),
            sort: self.sort,
        };
        let Some(old) = &self.view_key else {
            return self.rebuild(library, key);
        };
        if *old == key {
            return;
        }
        let only_library_changed = old.filter == key.filter && old.sort == key.sort;
        let wait = LIVE_REFRESH.saturating_sub(self.built_at.elapsed());
        if only_library_changed && library.progress.is_some() && !wait.is_zero() {
            ctx.request_repaint_after(wait);
            return;
        }
        self.rebuild(library, key);
    }

    fn rebuild(&mut self, library: &Library, key: ViewKey) {
        let (compiled, errors) = key.filter.compile(library.tz());
        self.date_errors = errors;
        self.view = build_view(library.rows(), &compiled, key.sort);
        self.selected_pos = self.selected.as_deref().and_then(|sel| {
            let rows = library.rows();
            self.view.iter().position(|v| rows[v.row].entry.path == sel)
        });
        self.view_key = Some(key);
        self.built_at = Instant::now();
    }

    fn select(&mut self, library: &Library, pos: usize) {
        if let Some(item) = self.view.get(pos) {
            self.selected = Some(library.rows()[item.row].entry.path.clone());
            self.selected_pos = Some(pos);
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        library: &Library,
        settings: Option<&Settings>,
    ) -> Vec<BrowserAction> {
        let mut actions = Vec::new();
        self.filter_bar(ui, settings, &mut actions);
        self.refresh(ui.ctx(), library);
        self.pinned_bar(ui, library, settings, &mut actions);
        ui.separator();

        if library.rows().is_empty() {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                if library.progress.is_some() {
                    ui.spinner();
                    ui.label("Reading replays…");
                } else if settings.is_some_and(|s| s.replay_dirs.is_empty()) {
                    ui.label(crate::library::settings::USUAL_PLACE);
                    ui.add_space(8.0);
                    if ui.button("Choose replay folders…").clicked() {
                        actions.push(BrowserAction::EditFolders);
                    }
                } else {
                    ui.label("There are no replays (.slp files) in your replay folders.");
                    if ui.button("Check the replay folders…").clicked() {
                        actions.push(BrowserAction::EditFolders);
                    }
                }
            });
            return actions;
        }
        self.keyboard(ui, library, &mut actions);
        self.table(ui, library, &mut actions);
        actions
    }

    fn filter_bar(&mut self, ui: &mut Ui, settings: Option<&Settings>, actions: &mut Vec<BrowserAction>) {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                TextEdit::singleline(&mut self.filter.search)
                    .hint_text("Search")
                    .desired_width(190.0),
            )
            .on_hover_text("Finds games by names, connect codes, characters, stages, results and file names: \"fox battlefield\"");
            ui.separator();
            ui.label("Player");
            ui.add(
                TextEdit::singleline(&mut self.filter.player)
                    .hint_text("name or ABC#123")
                    .desired_width(130.0),
            )
            .on_hover_text("A connect code (ABC#123) matches exactly; other text matches part of a name, code or tag. For any of several, put | between them.\nWith one player matched, results and stocks are shown from their side.");
            let player = self.filter.player.trim().to_string();
            let can_pin = settings.is_some_and(|s| {
                !player.is_empty() && !s.pinned_players.iter().any(|p| p.eq_ignore_ascii_case(&player))
            });
            if ui
                .add_enabled(can_pin, egui::Button::new("Pin"))
                .on_hover_text("Keep this player as a button below, for one-click filtering")
                .clicked()
                && let Some(s) = settings
            {
                let mut s = s.clone();
                s.pinned_players.push(player);
                actions.push(BrowserAction::SaveSettings(Box::new(s)));
            }

            let ch_text = self
                .filter
                .character
                .and_then(|c| CHARACTERS.get(usize::from(c)))
                .map_or("Any character", |c| c.0);
            egui::ComboBox::from_id_salt("browser-character")
                .selected_text(ch_text)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.filter.character, None, "Any character");
                    let mut chars: Vec<(u8, &str)> =
                        (0u8..).zip(CHARACTERS.iter().map(|c| c.0)).collect();
                    chars.sort_by_key(|c| c.1);
                    for (id, name) in chars {
                        ui.selectable_value(&mut self.filter.character, Some(id), name);
                    }
                });
            let stage_text = self
                .filter
                .stage
                .and_then(stage_name)
                .unwrap_or("Any stage");
            egui::ComboBox::from_id_salt("browser-stage")
                .selected_text(stage_text)
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.filter.stage, None, "Any stage");
                    for id in VERSUS_STAGES {
                        if let Some(name) = stage_name(id) {
                            ui.selectable_value(&mut self.filter.stage, Some(id), name);
                        }
                    }
                });
        });
        ui.horizontal_wrapped(|ui| {
            let err = ui.visuals().error_fg_color;
            for (label, text, bad) in [
                ("Played from", &mut self.filter.from, self.date_errors.from),
                ("to", &mut self.filter.to, self.date_errors.to),
            ] {
                ui.label(label);
                let mut edit = TextEdit::singleline(text)
                    .hint_text("YYYY-MM-DD")
                    .desired_width(100.0);
                if bad {
                    edit = edit.text_color(err);
                }
                ui.add(edit).on_hover_text(
                    "A day (2025-12-01), a month (2025-12) or a year (2025); both ends included",
                );
            }
            ui.checkbox(&mut self.filter.hide_short, "Hide < 30 s")
                .on_hover_text("Hide games shorter than 30 seconds (handwarmers, quick quits)");
            if ui
                .add_enabled(!self.filter.is_empty(), egui::Button::new("Clear filters"))
                .clicked()
            {
                self.filter = Filter::default();
            }
        });
    }

    fn pinned_bar(
        &mut self,
        ui: &mut Ui,
        library: &Library,
        settings: Option<&Settings>,
        actions: &mut Vec<BrowserAction>,
    ) {
        ui.horizontal(|ui| {
            let pinned = settings.map(|s| s.pinned_players.as_slice()).unwrap_or_default();
            if !pinned.is_empty() {
                ui.label("Pinned:");
            }
            for p in pinned {
                let active = self.filter.player.trim().eq_ignore_ascii_case(p);
                let chip = ui
                    .selectable_label(active, p)
                    .on_hover_text("Click to filter by this player; right-click to unpin");
                if chip.clicked() {
                    self.filter.player = if active { String::new() } else { p.clone() };
                }
                chip.context_menu(|ui| {
                    if ui.button("Unpin").clicked()
                        && let Some(s) = settings
                    {
                        let mut s = s.clone();
                        s.pinned_players.retain(|q| q != p);
                        actions.push(BrowserAction::SaveSettings(Box::new(s)));
                        ui.close();
                    }
                });
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                self.report_button(ui, library, actions);
                let total = library.rows().len();
                let text = if self.view.len() == total {
                    format!("{} replays", format_count(total as u64))
                } else {
                    format!(
                        "{} of {} replays",
                        format_count(self.view.len() as u64),
                        format_count(total as u64)
                    )
                };
                ui.label(text);
            });
        });
    }

    /// "Report…": how the filtered player does over the listed games (9.8).
    fn report_button(&self, ui: &mut Ui, library: &Library, actions: &mut Vec<BrowserAction>) {
        crate::app::help::button(ui, crate::app::help::Page::Library);
        let named = !self.filter.player.trim().is_empty();
        let r = ui
            .add_enabled(named, egui::Button::new("Player report…"))
            .on_hover_text("How this player does over the listed games: mistakes, technique, neutral, punishes, DI and habits, each with its moments. The filters above choose the games.")
            .on_disabled_hover_text("Type a player's name or connect code under \"Player\" first. The report then says how they do over all the games listed.");
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::unique("browser-report"), r.rect));
        if r.clicked() {
            match report::job(library.rows(), &self.view, &self.filter.player) {
                Ok(job) => actions.push(BrowserAction::Report(Box::new(job))),
                Err(why) => actions.push(BrowserAction::NoReport(why)),
            }
        }
    }

    fn keyboard(&mut self, ui: &mut Ui, library: &Library, actions: &mut Vec<BrowserAction>) {
        if ui.ctx().egui_wants_keyboard_input() || self.view.is_empty() {
            return;
        }
        let last = self.view.len() - 1;
        let page = 20;
        let cur = self.selected_pos;
        let mut target = None;
        ui.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                target = Some(cur.map_or(0, |c| (c + 1).min(last)));
            }
            if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                target = Some(cur.map_or(0, |c| c.saturating_sub(1)));
            }
            if i.consume_key(Modifiers::NONE, Key::PageDown) {
                target = Some(cur.map_or(0, |c| (c + page).min(last)));
            }
            if i.consume_key(Modifiers::NONE, Key::PageUp) {
                target = Some(cur.map_or(0, |c| c.saturating_sub(page)));
            }
            if i.consume_key(Modifiers::NONE, Key::Home) {
                target = Some(0);
            }
            if i.consume_key(Modifiers::NONE, Key::End) {
                target = Some(last);
            }
            if i.consume_key(Modifiers::NONE, Key::Enter)
                && let Some(p) = &self.selected
            {
                actions.push(BrowserAction::Open(p.clone()));
            }
        });
        if let Some(t) = target {
            self.select(library, t);
            self.scroll_to = Some(t);
        }
    }

    fn table(&mut self, ui: &mut Ui, library: &Library, actions: &mut Vec<BrowserAction>) {
        if self.view.is_empty() {
            ui.add_space(24.0);
            ui.vertical_centered(|ui| {
                ui.label("No replays match the filters.");
                if ui.button("Clear filters").clicked() {
                    self.filter = Filter::default();
                }
            });
            return;
        }
        let rows = library.rows();
        let row_height = ui.text_style_height(&egui::TextStyle::Body) + 8.0;
        // A row is clicked as a whole: selectable text would take the clicks on it (a
        // double-click on a name selected the word instead of opening the replay).
        ui.style_mut().interaction.selectable_labels = false;
        // What the other columns leave, so every one of them is in view at first.
        let players_w = (ui.available_width() - 640.0).clamp(220.0, 460.0);
        let mut table = TableBuilder::new(ui)
            .id_salt("replay-browser")
            .striped(true)
            .resizable(true)
            .sense(Sense::click())
            .cell_layout(egui::Layout::left_to_right(Align::Center))
            .column(TableColumn::initial(124.0).at_least(80.0).clip(true))
            .column(TableColumn::initial(90.0).at_least(40.0).clip(true))
            .column(TableColumn::initial(players_w).at_least(120.0).clip(true))
            .column(TableColumn::initial(150.0).at_least(60.0).clip(true))
            .column(TableColumn::initial(58.0).at_least(40.0))
            .column(TableColumn::initial(58.0).at_least(40.0))
            .column(TableColumn::remainder().at_least(60.0).clip(true));
        if let Some(t) = self.scroll_to.take() {
            table = table.scroll_to_row(t, None);
        }
        let mut clicked = None;
        let mut opened = None;
        table
            .header(row_height, |mut header| {
                for column in Column::ALL {
                    header.col(|ui| {
                        let r = ui
                            .add(egui::Button::new(RichText::new(column.title()).strong()).frame(false))
                            .on_hover_text(format!("{}\nClick to sort by it", column.explained()));
                        if self.sort.column == column {
                            sort_arrow(ui, self.sort.descending);
                        }
                        if r.clicked() {
                            self.sort = if self.sort.column == column {
                                Sort {
                                    column,
                                    descending: !self.sort.descending,
                                }
                            } else {
                                Sort {
                                    column,
                                    descending: column.descending_first(),
                                }
                            };
                        }
                    });
                }
            })
            .body(|body| {
                body.rows(row_height, self.view.len(), |mut table_row| {
                    let pos = table_row.index();
                    let item = self.view[pos];
                    let row = &rows[item.row];
                    table_row.set_selected(self.selected_pos == Some(pos));
                    row_cells(&mut table_row, row, item.focus);
                    let response = table_row.response();
                    if response.clicked() {
                        clicked = Some(pos);
                    }
                    if response.double_clicked() {
                        opened = Some(row.entry.path.clone());
                    }
                });
            });
        if let Some(pos) = clicked {
            self.select(library, pos);
        }
        if let Some(p) = opened {
            actions.push(BrowserAction::Open(p));
        }
    }
}

/// A small triangle after the sorted column's title (the default fonts have no arrow glyphs).
fn sort_arrow(ui: &mut Ui, descending: bool) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
    let c = rect.center();
    let (w, h) = (4.0, 3.0);
    let points = if descending {
        vec![
            c + egui::vec2(-w, -h),
            c + egui::vec2(w, -h),
            c + egui::vec2(0.0, h),
        ]
    } else {
        vec![
            c + egui::vec2(-w, h),
            c + egui::vec2(w, h),
            c + egui::vec2(0.0, -h),
        ]
    };
    let color = ui.visuals().strong_text_color();
    ui.painter()
        .add(egui::Shape::convex_polygon(points, color, egui::Stroke::NONE));
}

fn port_color(port: u8) -> Color32 {
    match port {
        0 => Color32::from_rgb(230, 70, 70),
        1 => Color32::from_rgb(70, 120, 235),
        2 => Color32::from_rgb(235, 190, 50),
        _ => Color32::from_rgb(70, 180, 90),
    }
}

fn win_color(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(110, 210, 120)
    } else {
        Color32::from_rgb(20, 130, 40)
    }
}

fn loss_color(ui: &Ui) -> Color32 {
    if ui.visuals().dark_mode {
        Color32::from_rgb(235, 110, 100)
    } else {
        Color32::from_rgb(180, 40, 30)
    }
}

fn row_cells(table_row: &mut egui_extras::TableRow<'_, '_>, row: &Row, focus: Option<u8>) {
    table_row.col(|ui| {
        let label = ui.label(if row.date_from_file {
            RichText::new(&row.date).weak()
        } else {
            RichText::new(&row.date)
        });
        if row.date_from_file {
            label.on_hover_text("File date: the replay has no start time");
        }
    });
    table_row.col(|ui| {
        ui.label(&row.stage_name);
    });
    table_row.col(|ui| players_cell(ui, row, focus));
    table_row.col(|ui| {
        let text = row.result_text(focus);
        let mut rich = RichText::new(text);
        match focus.and_then(|f| row.outcome(f)) {
            Some(true) => rich = rich.color(win_color(ui)),
            Some(false) => rich = rich.color(loss_color(ui)),
            None => {}
        }
        if let Some(d) = row.summary().and_then(|s| s.damaged) {
            let why = match d {
                DamageKind::Truncated => "The replay is cut short (crash, disconnect or still recording).",
                DamageKind::Corrupt => "The replay is damaged; it can be watched up to the damage.",
            };
            ui.label(RichText::new("!").strong().color(ui.visuals().warn_fg_color))
                .on_hover_text(why);
        }
        let r = ui.label(rich);
        match &row.entry.replay {
            Err(e) => {
                r.on_hover_text(e);
            }
            Ok(s) => {
                if let Some(how) = end_explained(&s.end) {
                    r.on_hover_text(how);
                }
            }
        }
    });
    table_row.col(|ui| {
        if let Some(d) = row.stock_diff(focus) {
            let text = if d > 0 { format!("+{d}") } else { d.to_string() };
            let mut rich = RichText::new(text).monospace();
            // Coloured by sign only from a player's side: an LRAS can be won while behind.
            if focus.is_some() {
                match d.signum() {
                    1 => rich = rich.color(win_color(ui)),
                    -1 => rich = rich.color(loss_color(ui)),
                    _ => {}
                }
            }
            ui.label(rich);
        }
    });
    table_row.col(|ui| {
        ui.label(RichText::new(&row.duration).monospace());
    });
    table_row.col(|ui| {
        ui.label(&row.folder)
            .on_hover_text(row.entry.path.display().to_string());
    });
}

/// How a game ended, in words, when it wasn't the usual way.
fn end_explained(end: &GameEndKind) -> Option<&'static str> {
    Some(match end {
        GameEndKind::Ko => return None,
        GameEndKind::Time => "The 8 minutes ran out: more stocks, then less percent, wins.",
        GameEndKind::Quit { .. } => "LRAS: a player quit with L + R + A + Start.",
        GameEndKind::Unfinished => "The recording has no end: the winner is who was ahead when it stopped.",
        GameEndKind::Other { .. } => "The game ended in a way the app doesn't know.",
    })
}

fn players_cell(ui: &mut Ui, row: &Row, focus: Option<u8>) {
    ui.spacing_mut().item_spacing.x = 4.0;
    let sides = row.sides(focus);
    for (si, side) in sides.iter().enumerate() {
        if si > 0 {
            ui.label(RichText::new("vs").weak());
        }
        for (pi, p) in side.iter().enumerate() {
            if pi > 0 {
                ui.label(RichText::new("&").weak());
            }
            let (rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), Sense::hover());
            ui.painter().rect_filled(rect, 2.0, port_color(p.port));
            let winner = row.is_winner(p.port);
            let mut ch = RichText::new(p.character_short()).strong();
            if winner {
                ch = ch.color(win_color(ui));
            }
            let mut name = RichText::new(&p.label);
            if winner {
                name = name.color(win_color(ui));
            }
            if focus == Some(p.port) {
                name = name.underline();
            }
            ui.label(ch).on_hover_text(format!(
                "P{} {}{}",
                p.port + 1,
                svr_core::melee::character_name(p.character),
                if winner { " (winner)" } else { "" }
            ));
            if !p.label.is_empty() {
                ui.label(name);
            }
        }
    }
}

#[cfg(test)]
mod click_tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect, vec2};
    use jiff::tz::TimeZone;
    use svr_core::msg::IndexEvent;
    use svr_indexer::walk::FoundReplay;

    fn library() -> Library {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures");
        let entries = ["ko-fd-puff-falcon-v3.20", "ko-ps-roy-puff-v3.19.1"]
            .map(|name| {
                let path = dir.join(format!("{name}.slp"));
                let size = std::fs::metadata(&path).unwrap().len();
                svr_indexer::read_entry(&FoundReplay {
                    path,
                    size,
                    mtime_ms: 1,
                })
            })
            .to_vec();
        let mut library = Library::new(TimeZone::UTC, None);
        library.apply(IndexEvent::Reset(entries));
        library
    }

    struct Harness {
        width: f32,
        ctx: egui::Context,
        browser: Browser,
        library: Library,
        time: f64,
    }

    impl Harness {
        /// Runs a frame; returns the actions and where each text was drawn.
        fn frame(&mut self, events: Vec<Event>) -> (Vec<BrowserAction>, Vec<(String, Rect)>) {
            self.time += 1.0 / 60.0;
            let raw = RawInput {
                time: Some(self.time),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(self.width, 600.0))),
                events,
                ..Default::default()
            };
            let mut actions = Vec::new();
            let mut out = self.ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default()
                    .show(ui, |ui| actions = self.browser.show(ui, &self.library, None));
            });
            out.textures_delta.clear();
            let texts = out
                .shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.visual_bounding_rect())),
                    _ => None,
                })
                .collect();
            (actions, texts)
        }

        fn text_pos(&mut self, text: &str) -> Pos2 {
            let (_, texts) = self.frame(Vec::new());
            texts
                .iter()
                .find(|(t, _)| t == text)
                .unwrap_or_else(|| panic!("{text:?} not drawn"))
                .1
                .center()
        }

        fn click(&mut self, pos: Pos2) -> Vec<BrowserAction> {
            let ev = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            let mut actions = self.frame(vec![Event::PointerMoved(pos)]).0;
            actions.extend(self.frame(vec![ev(true)]).0);
            actions.extend(self.frame(vec![ev(false)]).0);
            actions
        }
    }

    #[test]
    fn clicking_a_rows_text_selects_it_and_a_double_click_opens_it() {
        let mut h = Harness {
            width: 1280.0,
            ctx: egui::Context::default(),
            browser: Browser::default(),
            library: library(),
            time: 0.0,
        };
        h.frame(Vec::new());
        let row = |h: &Harness, pos: usize| {
            let r = &h.library.rows()[h.browser.view[pos].row];
            (r.entry.path.clone(), r.date.clone(), r.stage_name.clone())
        };
        let (first, _, first_stage) = row(&h, 0);
        let (second, second_date, _) = row(&h, 1);

        let date = h.text_pos(&second_date);
        h.click(date);
        assert_eq!(h.browser.selected(), Some(second.as_path()));
        h.time += 1.0; // the next click starts a new gesture

        let stage = h.text_pos(&first_stage);
        let mut actions = h.click(stage);
        assert_eq!(h.browser.selected(), Some(first.as_path()));
        actions.extend(h.click(stage));
        assert_eq!(actions, vec![BrowserAction::Open(first)]);
    }

    #[test]
    fn every_column_is_in_view_beside_the_details_in_a_1280_px_window() {
        let mut h = Harness {
            width: 1280.0 - 360.0,
            ctx: egui::Context::default(),
            browser: Browser::default(),
            library: library(),
            time: 0.0,
        };
        h.frame(Vec::new());
        let (_, texts) = h.frame(Vec::new());
        for c in Column::ALL {
            let (_, rect) = texts.iter().find(|(t, _)| t == c.title()).expect("a heading");
            assert!(rect.right() < h.width, "{} ends at {}", c.title(), rect.right());
        }
    }
}
