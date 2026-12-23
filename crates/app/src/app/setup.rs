//! First-run setup (plan step 8.2): one "Welcome" window, shown until it is finished or closed
//! (`Settings::setup_done`), that gets a fresh install to a playable replay:
//!
//! 1. **Replays**: the replay folder list (1.1), prefilled from Slippi Launcher's settings on the
//!    first run (the settings service does that), with Slippi's default folders offered when they exist.
//! 2. **The disc** (6.1): what it is for and what was found.
//! 3. **Dolphin** (6.1): the same; optional, so what is missing is said without warning colours.
//!
//! It ends with "Open the newest replay", or "Done". Both save `setup_done`, so it isn't shown
//! again by itself; the same choices are in the top bar's "Settings", and "Help" opens it again.

use crate::app::dolphin::{DISC_FOR, DOLPHIN_FOR, Tone, dolphin_text, iso_text, tone_label};
use crate::app::help;
use crate::app::keybinds::Keymap;
use crate::app::keybinds::commands::CommandId;
use crate::app::keybinds::ui::keycap;
use crate::library::Library;
use crate::library::browser::model::Row;
use crate::library::settings::ReplayDirsWindow;
use eframe::egui::{self, RichText};
use std::path::PathBuf;
use svr_core::msg::{DolphinCommand, DolphinFound, DolphinStatus, IsoStatus, SettingsCommand};
use svr_core::settings::Settings;

/// What the app should do after the window was drawn.
#[derive(Debug, PartialEq)]
pub enum SetupAction {
    Settings(SettingsCommand),
    Dolphin(DolphinCommand),
    /// Ask for the disc image, or the Dolphin program, with a file dialog.
    ChooseDisc,
    ChooseDolphin,
    /// Open this replay in a viewer tab.
    OpenReplay(PathBuf),
}

/// The keys shown in the window, in this order.
pub const ESSENTIAL_KEYS: [CommandId; 7] = [
    CommandId::TogglePlay,
    CommandId::StepBack,
    CommandId::StepForward,
    CommandId::ToggleDrawMode,
    CommandId::AddMarker,
    CommandId::Shortcuts,
    CommandId::Help,
];

#[derive(Default)]
pub struct SetupWindow {
    pub open: bool,
    /// Esc was pressed: closed when next shown.
    dismissed: bool,
    /// Decided once, from the first settings that arrive.
    decided: bool,
    /// The Dolphin/ISO paths the last check was asked for.
    checked_for: Option<(Option<PathBuf>, Option<PathBuf>)>,
}

impl SetupWindow {
    /// `skip`: started for one job (`--replay`, `--session`, `--video`, `--smoke-test`): the window
    /// isn't shown this time, and setup isn't marked done.
    pub fn skipped(skip: bool) -> Self {
        Self {
            decided: skip,
            ..Default::default()
        }
    }

    /// Settings arrived. On the first load, opens the window unless setup was already done;
    /// returns whether it opened (the replay folders window then doesn't open by itself).
    pub fn on_loaded(&mut self, settings: &Settings) -> bool {
        if self.decided {
            return false;
        }
        self.decided = true;
        self.open = !settings.setup_done;
        self.open
    }

    /// Close the window as its "Go to the list" does (Esc). Returns whether it was open.
    pub fn dismiss(&mut self) -> bool {
        self.dismissed = self.open;
        self.open
    }

    pub fn show(
        &mut self,
        ctx: &egui::Context,
        settings: &Settings,
        folders: &mut ReplayDirsWindow,
        dolphin: Option<&DolphinStatus>,
        library: &Library,
        keymap: &Keymap,
    ) -> Vec<SetupAction> {
        let mut actions = Vec::new();
        if !self.open {
            return actions;
        }
        let wanted = (settings.dolphin_path.clone(), settings.iso_path.clone());
        if self.checked_for.as_ref() != Some(&wanted) {
            actions.push(SetupAction::Dolphin(DolphinCommand::Check {
                dolphin: wanted.0.clone(),
                iso: wanted.1.clone(),
            }));
            self.checked_for = Some(wanted);
        }
        let mut open = true;
        let mut finished = std::mem::take(&mut self.dismissed);
        egui::Window::new("Welcome to Slippi VOD Review")
            .open(&mut open)
            .collapsible(false)
            .default_width(680.0)
            .max_width((ctx.content_rect().width() - 32.0).max(320.0))
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                // The steps scroll; the way out stays in view below them.
                egui::ScrollArea::vertical()
                    .max_height(ctx.content_rect().height() * 0.74)
                    .show(ui, |ui| {
                        self.steps(ui, settings, folders, dolphin, keymap, &mut actions);
                    });
                ui.separator();
                finished |= finish_row(ui, settings, library, &mut actions);
            });
        if !open || finished {
            self.open = false;
            let mut done = settings.clone();
            done.setup_done = true;
            actions.push(SetupAction::Settings(SettingsCommand::Update(done)));
        }
        actions
    }

    fn steps(
        &mut self,
        ui: &mut egui::Ui,
        settings: &Settings,
        folders: &mut ReplayDirsWindow,
        dolphin: Option<&DolphinStatus>,
        keymap: &Keymap,
        actions: &mut Vec<SetupAction>,
    ) {
        ui.label(
            "Watch your Slippi replays frame by frame, see why each punish happened, draw and take notes on them, and \
             save it all to go through with somebody.",
        );
        ui.add_space(8.0);

        ui.label(RichText::new("1. Your replays").strong());
        actions.extend(
            folders
                .show_inline(ui, settings)
                .into_iter()
                .map(SetupAction::Settings),
        );
        ui.add_space(8.0);
        ui.separator();

        ui.label(RichText::new("2. Your Melee disc (recommended)").strong());
        ui.label(DISC_FOR);
        ui.weak(
            "It is the same .iso file you play Slippi with. Without it you still have the simple 2D view.",
        );
        let text = dolphin.map(|s| match &s.iso {
            IsoStatus::NotSet => (Tone::Normal, "Not chosen yet.".to_string()),
            iso => iso_text(iso),
        });
        if status_row(ui, text) {
            actions.push(SetupAction::ChooseDisc);
        }
        ui.add_space(8.0);
        ui.separator();

        ui.label(RichText::new("3. Slippi's playback Dolphin (optional)").strong());
        ui.label(DOLPHIN_FOR);
        let text = dolphin.map(|s| match &s.dolphin {
            DolphinFound::NotFound { .. } => (
                Tone::Normal,
                "Not found. Install Slippi Launcher and watch any replay with it once: that downloads it."
                    .to_string(),
            ),
            found => dolphin_text(found),
        });
        if status_row(ui, text) {
            actions.push(SetupAction::ChooseDolphin);
        }
        ui.add_space(8.0);
        ui.separator();

        ui.label(RichText::new("Good to know").strong());
        ui.horizontal_wrapped(|ui| {
            ui.label("While watching:");
            for (cmd, key) in essential_keys(keymap) {
                keycap(ui, &key);
                ui.label(cmd.def().label);
                ui.add_space(6.0);
            }
        });
        ui.label(
            "Everything here can be changed later in the top bar's Settings; Help brings this window back.",
        );
        if ui
            .button("Read the first steps")
            .on_hover_text(
                "The guide's first page: from here to your first saved review, in about ten minutes",
            )
            .clicked()
        {
            help::open(ui.ctx(), help::Page::FirstSteps);
        }
    }
}

/// What was found, with a button to choose it. Returns whether that was pressed.
fn status_row(ui: &mut egui::Ui, text: Option<(Tone, String)>) -> bool {
    let chosen = matches!(text, Some((Tone::Good | Tone::Warn, _)));
    match text {
        Some(t) => tone_label(ui, t),
        None => {
            ui.weak("looking…");
        }
    }
    ui.button(if chosen { "Choose another…" } else { "Choose…" })
        .clicked()
}

/// "Open the newest replay" / "Done". Returns true when the user is done.
fn finish_row(
    ui: &mut egui::Ui,
    settings: &Settings,
    library: &Library,
    actions: &mut Vec<SetupAction>,
) -> bool {
    let mut done = false;
    ui.horizontal(|ui| match newest_playable(library.rows()) {
        Some(row) => {
            if ui
                .button(RichText::new("Open the newest replay").strong())
                .on_hover_text(row.entry.path.display().to_string())
                .clicked()
            {
                actions.push(SetupAction::OpenReplay(row.entry.path.clone()));
                done = true;
            }
            ui.weak(describe(row));
            if ui.button("Go to the list").clicked() {
                done = true;
            }
        }
        None => {
            match library.progress {
                Some((n, total)) => {
                    ui.spinner();
                    ui.weak(format!("reading replays: {n} / {total}"));
                }
                None if settings.replay_dirs.is_empty() => {
                    ui.weak("Choose a replay folder above to see your replays.");
                }
                None => {
                    ui.weak("No replays found in these folders yet.");
                }
            }
            if ui.button("Done").clicked() {
                done = true;
            }
        }
    });
    done
}

/// The keys to show: each essential command that has a key, with the key's label.
pub fn essential_keys(keymap: &Keymap) -> Vec<(CommandId, String)> {
    ESSENTIAL_KEYS
        .iter()
        .filter_map(|&c| keymap.label(c).map(|k| (c, k)))
        .collect()
}

/// The replay to offer first: the newest readable, complete one; failing that, the newest
/// readable one (an incomplete replay still plays up to where it stops).
pub fn newest_playable(rows: &[Row]) -> Option<&Row> {
    let readable = || rows.iter().filter(|r| r.entry.replay.is_ok());
    readable()
        .filter(|r| r.entry.replay.as_ref().is_ok_and(|s| s.damaged.is_none()))
        .max_by_key(|r| r.date_ms)
        .or_else(|| readable().max_by_key(|r| r.date_ms))
}

/// `2026-11-20 22:03 · Final Destination · Puff vs Falcon` for the button's note.
fn describe(row: &Row) -> String {
    let players: Vec<&str> = row
        .players
        .iter()
        .map(|p| p.label.as_str())
        .filter(|l| !l.is_empty())
        .collect();
    let mut s = format!("{} · {}", row.date, row.stage_name);
    if !players.is_empty() {
        s += &format!(" · {}", players.join(" vs "));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::tz::TimeZone;
    use svr_core::types::{DamageKind, GameEndKind, LibraryEntry, MatchMode, ReplaySummary};

    fn row(path: &str, played_at_ms: i64, ok: bool, damaged: bool) -> Row {
        let entry = LibraryEntry {
            path: path.into(),
            size: 1,
            mtime_ms: played_at_ms,
            replay: if ok {
                Ok(ReplaySummary {
                    played_at_ms: Some(played_at_ms),
                    stage: 32,
                    last_frame: Some(100),
                    is_teams: false,
                    players: Vec::new(),
                    end: GameEndKind::Unfinished,
                    winners: Vec::new(),
                    stock_diff: None,
                    version: "3.19.1".into(),
                    mode: MatchMode::Offline,
                    damaged: damaged.then_some(DamageKind::Truncated),
                })
            } else {
                Err("unreadable".into())
            },
        };
        Row::new(entry, &TimeZone::UTC, None)
    }

    #[test]
    fn shown_once_unless_already_done() {
        let mut w = SetupWindow::default();
        assert!(w.on_loaded(&Settings::default()));
        assert!(w.open);
        // Later loads (every settings change echoes one) don't reopen it.
        w.open = false;
        assert!(!w.on_loaded(&Settings::default()));
        assert!(!w.open);

        let mut w = SetupWindow::skipped(true);
        assert!(!w.on_loaded(&Settings::default()));
        assert!(!w.open);

        let mut w = SetupWindow::default();
        let done = Settings {
            setup_done: true,
            ..Default::default()
        };
        assert!(!w.on_loaded(&done));
        assert!(!w.open);
    }

    #[test]
    fn the_newest_complete_replay_is_offered() {
        let rows = vec![
            row("/old.slp", 1_000, true, false),
            row("/newer-broken.slp", 3_000, false, false),
            row("/newer-incomplete.slp", 2_500, true, true),
            row("/new.slp", 2_000, true, false),
        ];
        assert_eq!(
            newest_playable(&rows).map(|r| r.entry.path.clone()),
            Some("/new.slp".into())
        );
        // Only incomplete ones: the newest of them.
        let rows = vec![
            row("/a.slp", 1_000, true, true),
            row("/b.slp", 2_000, true, true),
            row("/c.slp", 3_000, false, false),
        ];
        assert_eq!(
            newest_playable(&rows).map(|r| r.entry.path.clone()),
            Some("/b.slp".into())
        );
        assert!(newest_playable(&[row("/x.slp", 1, false, false)]).is_none());
        assert!(newest_playable(&[]).is_none());
    }

    #[test]
    fn esc_closes_it_and_marks_the_setup_done() {
        let ctx = egui::Context::default();
        let mut w = SetupWindow::default();
        assert!(!w.dismiss(), "nothing to close");
        w.on_loaded(&Settings::default());
        assert!(w.dismiss());
        let (library, keymap) = (Library::new(TimeZone::UTC, None), Keymap::defaults());
        let mut folders = ReplayDirsWindow::default();
        let mut actions = Vec::new();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            actions.extend(w.show(
                ui.ctx(),
                &Settings::default(),
                &mut folders,
                None,
                &library,
                &keymap,
            ));
        });
        out.textures_delta.clear();
        assert!(!w.open);
        let done =
            |a: &SetupAction| matches!(a, SetupAction::Settings(SettingsCommand::Update(s)) if s.setup_done);
        assert!(actions.iter().any(done), "{actions:?}");
    }

    #[test]
    fn essential_keys_have_default_bindings() {
        let keys = essential_keys(&Keymap::default());
        assert_eq!(keys.len(), ESSENTIAL_KEYS.len(), "{keys:?}");
        assert_eq!(keys[0].0, CommandId::TogglePlay);
        assert!(keys.iter().all(|(_, k)| !k.is_empty()));
    }

    #[test]
    fn a_long_dolphin_path_wraps_inside_a_small_screen() {
        use egui::{Pos2, RawInput, Rect, vec2};
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1024.0, 640.0));
        let long = std::path::PathBuf::from(format!(
            "/home/someone/{}/Slippi Launcher/playback",
            "very-long-folder-name/".repeat(8)
        ));
        let status = DolphinStatus {
            dolphin: DolphinFound::Invalid {
                path: long,
                reason: "it can't be run".into(),
            },
            iso: IsoStatus::NotSet,
        };
        let mut setup = SetupWindow::default();
        setup.on_loaded(&Settings::default());
        let mut folders = ReplayDirsWindow::default();
        let library = Library::new(TimeZone::UTC, None);
        let keymap = Keymap::defaults();
        let mut texts = Vec::new();
        for i in 0..5 {
            let raw = RawInput {
                time: Some(f64::from(i) / 60.0),
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                setup.show(
                    ui.ctx(),
                    &Settings::default(),
                    &mut folders,
                    Some(&status),
                    &library,
                    &keymap,
                );
            });
            out.textures_delta.clear();
            texts = out
                .shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t) if !t.galley.text().is_empty() => {
                        Some((t.galley.text().to_owned(), t.visual_bounding_rect()))
                    }
                    _ => None,
                })
                .collect();
        }
        assert!(
            texts.iter().any(|(t, _)| t.ends_with("it can't be run")),
            "{texts:?}"
        );
        for (text, rect) in &texts {
            assert!(
                screen.contains_rect(*rect),
                "{text:?} at {rect:?} is off the screen"
            );
        }
    }
}
