//! First-run setup (plan step 8.2): one "Welcome" window, shown until it is finished or closed
//! (`Settings::setup_done`), that gets a fresh install to a playable replay:
//!
//! 1. **Replays**: the replay folder list (1.1), prefilled from Slippi Launcher's settings on the
//!    first run (the settings service does that), with Slippi's default folders offered when they exist.
//! 2. **Dolphin and ISO** (6.1): what was found, for "Open in Dolphin" and HQ videos; optional.
//! 3. **Shortcuts**: the few keys a review needs, and the full list.
//!
//! It ends with "Open the newest replay", or "Done". Both save `setup_done`, so it isn't shown
//! again; the same choices stay in the top bar's "Replay folders", "Dolphin" and "Shortcuts".

use crate::app::dolphin::{Tone, dolphin_text, iso_text, tone_label};
use crate::app::keybinds::Keymap;
use crate::app::keybinds::commands::CommandId;
use crate::library::Library;
use crate::library::browser::model::Row;
use crate::library::settings::ReplayDirsWindow;
use eframe::egui::{self, RichText};
use std::path::PathBuf;
use svr_core::msg::{DolphinCommand, DolphinStatus, SettingsCommand};
use svr_core::settings::Settings;

/// What the app should do after the window was drawn.
#[derive(Debug, PartialEq)]
pub enum SetupAction {
    Settings(SettingsCommand),
    Dolphin(DolphinCommand),
    OpenDolphinWindow,
    OpenShortcuts,
    /// Open this replay in a viewer tab.
    OpenReplay(PathBuf),
}

/// The keys shown in the window, in this order.
pub const ESSENTIAL_KEYS: [CommandId; 9] = [
    CommandId::TogglePlay,
    CommandId::StepBack,
    CommandId::StepForward,
    CommandId::SkipBack,
    CommandId::SkipForward,
    CommandId::ToggleDrawMode,
    CommandId::AddMarker,
    CommandId::Fullscreen,
    CommandId::Shortcuts,
];

#[derive(Default)]
pub struct SetupWindow {
    pub open: bool,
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
        let mut finished = false;
        egui::Window::new("Welcome to Slippi VOD Review")
            .open(&mut open)
            .collapsible(false)
            .default_width(680.0)
            .max_width((ctx.content_rect().width() - 32.0).max(320.0))
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .show(ctx, |ui| {
                // The steps scroll; the way out stays in view below them.
                egui::ScrollArea::vertical()
                    .max_height(ctx.content_rect().height() * 0.65)
                    .show(ui, |ui| {
                        self.steps(ui, settings, folders, dolphin, keymap, &mut actions);
                    });
                ui.separator();
                finished = finish_row(ui, settings, library, &mut actions);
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
            "Three things to check, then open a replay. All of them can be changed later from the top bar.",
        );
        ui.add_space(8.0);

        ui.label(RichText::new("1. Where your replays are").strong());
        actions.extend(
            folders
                .show_inline(ui, settings)
                .into_iter()
                .map(SetupAction::Settings),
        );
        ui.add_space(10.0);
        ui.separator();

        ui.label(RichText::new("2. Slippi's playback Dolphin and your Melee ISO (optional)").strong());
        ui.weak("Only needed for \"Open in Dolphin\" and HQ videos. The 2D viewer works without them.");
        egui::Grid::new("setup-dolphin")
            .num_columns(2)
            .spacing([12.0, 4.0])
            .show(ui, |ui| {
                ui.label("Dolphin");
                match dolphin {
                    Some(s) => tone_label(ui, optional(dolphin_text(&s.dolphin))),
                    None => {
                        ui.weak("checking…");
                    }
                }
                ui.end_row();
                ui.label("ISO");
                match dolphin {
                    Some(s) => tone_label(ui, optional(iso_text(&s.iso))),
                    None => {
                        ui.weak("checking…");
                    }
                }
                ui.end_row();
            });
        if ui.button("Choose Dolphin or ISO…").clicked() {
            actions.push(SetupAction::OpenDolphinWindow);
        }
        ui.add_space(10.0);
        ui.separator();

        ui.label(RichText::new("3. Keys for the viewer").strong());
        egui::Grid::new("setup-keys")
            .num_columns(2)
            .spacing([16.0, 2.0])
            .show(ui, |ui| {
                for (cmd, key) in essential_keys(keymap) {
                    ui.label(RichText::new(key).monospace());
                    ui.label(cmd.def().label);
                    ui.end_row();
                }
            });
        if ui.button("All shortcuts…").clicked() {
            actions.push(SetupAction::OpenShortcuts);
        }
    }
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
            if ui.button("Done").clicked() {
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
                    ui.weak("Add a replay folder to see your replays.");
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

/// Problems with Dolphin or the ISO don't block anything here: shown as warnings, not errors.
fn optional((tone, text): (Tone, String)) -> (Tone, String) {
    match tone {
        Tone::Error => (Tone::Warn, text),
        t => (t, text),
    }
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
            dolphin: svr_core::msg::DolphinFound::NotFound { searched: vec![long] },
            iso: svr_core::msg::IsoStatus::NotSet,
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
            texts.iter().any(|(t, _)| t.starts_with("Not found in")),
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
