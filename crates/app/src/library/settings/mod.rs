//! "Replay folders" window (plan step 1.1): add and remove the folders the library is built from,
//! choose per folder whether subfolders count, and see how many replays each one holds.
//!
//! Changes go to the settings service as [`SettingsCommand::Update`]; the window always shows the
//! settings the service echoes back. Everything slow (the folder picker, counting files, checking
//! the suggested folders) runs off the UI thread.

use crossbeam_channel::{Receiver, TryRecvError, bounded};
use eframe::egui;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use svr_core::msg::SettingsCommand;
use svr_core::settings::{ReplayDir, ReplayDirStatus, Settings};

/// Where Slippi saves replays by default: `~/Slippi` on Linux, `Documents\Slippi` on Windows
/// (and Documents on macOS). Both are offered, whichever exists.
fn default_slippi_dirs() -> Vec<PathBuf> {
    let Some(user) = directories::UserDirs::new() else {
        return Vec::new();
    };
    let mut dirs = vec![user.home_dir().join("Slippi")];
    if let Some(docs) = user.document_dir() {
        dirs.push(docs.join("Slippi"));
    }
    dirs.dedup();
    dirs
}

/// A typed path as the user meant it: whitespace and surrounding quotes removed (pasting from a
/// file manager often adds them), `~` expanded to the home folder.
pub fn expand_typed_path(text: &str, home: Option<&Path>) -> PathBuf {
    let t = text.trim();
    let t = t
        .strip_prefix('"')
        .and_then(|x| x.strip_suffix('"'))
        .or_else(|| t.strip_prefix('\'').and_then(|x| x.strip_suffix('\'')))
        .unwrap_or(t);
    match (t, home) {
        ("~", Some(h)) => h.to_path_buf(),
        (_, Some(h)) if t.starts_with("~/") || t.starts_with("~\\") => h.join(&t[2..]),
        _ => PathBuf::from(t),
    }
}

/// `25941` → `25,941`.
pub fn format_count(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Normal,
    Warn,
    Error,
}

/// The status column's text for a folder.
pub fn status_text(status: Option<&ReplayDirStatus>) -> (Tone, String) {
    match status {
        None => (Tone::Normal, "counting…".into()),
        Some(ReplayDirStatus::Ok {
            replays,
            unreadable_subdirs,
        }) => {
            let count = match replays {
                1 => "1 replay".to_string(),
                n => format!("{} replays", format_count(*n)),
            };
            match unreadable_subdirs {
                0 if *replays == 0 => (Tone::Warn, "no replays".into()),
                0 => (Tone::Normal, count),
                1 => (Tone::Warn, format!("{count}, 1 subfolder unreadable")),
                n => (Tone::Warn, format!("{count}, {n} subfolders unreadable")),
            }
        }
        Some(ReplayDirStatus::Missing) => (Tone::Error, "folder not found".into()),
        Some(ReplayDirStatus::NotAFolder) => (Tone::Error, "not a folder".into()),
        Some(ReplayDirStatus::Unreadable(e)) => (Tone::Error, format!("can't read: {e}")),
    }
}

/// Run `job` on its own thread; its result arrives on the returned channel and wakes the UI.
pub(crate) fn background<T: Send + 'static>(
    ctx: &egui::Context,
    name: &str,
    job: impl FnOnce() -> T + Send + 'static,
) -> Option<Receiver<T>> {
    let (tx, rx) = bounded(1);
    let ctx = ctx.clone();
    std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let _ = tx.send(job());
            ctx.request_repaint();
        })
        .ok()
        .map(|_| rx)
}

/// What the user is told after their last action.
enum Notice {
    Info(String),
    Error(String),
}

#[derive(Default)]
pub struct ReplayDirsWindow {
    pub open: bool,
    was_open: bool,
    /// Opened once by itself when there are no folders yet.
    auto_opened: bool,
    typed_path: String,
    notice: Option<Notice>,
    /// The native folder picker while it's open.
    picker: Option<Receiver<Option<PathBuf>>>,
    /// Latest count per folder and recursive flag (results for an old flag don't overwrite).
    statuses: HashMap<(PathBuf, bool), ReplayDirStatus>,
    /// Slippi's default folders that exist, with their replay counts.
    suggestions: Vec<(PathBuf, ReplayDirStatus)>,
    suggestions_job: Option<Receiver<Vec<(PathBuf, ReplayDirStatus)>>>,
    suggestions_checked: bool,
    /// The folder list was drawn inside the first-run setup window (8.2) at least once.
    inline_started: bool,
}

impl ReplayDirsWindow {
    /// New settings arrived from the service.
    pub fn on_loaded(&mut self, settings: &Settings) {
        if !self.auto_opened && settings.replay_dirs.is_empty() {
            self.open = true;
        }
        self.auto_opened = true;
    }

    pub fn on_checked(&mut self, dir: ReplayDir, status: ReplayDirStatus) {
        self.statuses.insert((dir.path, dir.recursive), status);
    }

    /// Total replays over all folders whose count is known (for the top bar).
    pub fn total_replays(&self, settings: &Settings) -> Option<u64> {
        let mut total = 0;
        for d in &settings.replay_dirs {
            match self.statuses.get(&(d.path.clone(), d.recursive)) {
                Some(ReplayDirStatus::Ok { replays, .. }) => total += replays,
                Some(_) => {}
                None => return None,
            }
        }
        Some(total)
    }

    /// Draw the window. Returns the commands to send to the settings service.
    pub fn show(&mut self, ctx: &egui::Context, settings: &Settings) -> Vec<SettingsCommand> {
        let mut commands = Vec::new();
        let just_opened = self.open && !self.was_open;
        self.was_open = self.open;
        if !self.open {
            return commands;
        }
        if just_opened {
            self.start(ctx, &mut commands);
        }
        self.poll_jobs(settings, &mut commands);

        let mut open = self.open;
        egui::Window::new("Replay folders")
            .open(&mut open)
            .collapsible(false)
            .default_width(620.0)
            .show(ctx, |ui| self.contents(ui, settings, &mut commands));
        self.open = open;
        commands
    }

    /// The same folder list inside another window (the first-run setup, 8.2).
    pub fn show_inline(&mut self, ui: &mut egui::Ui, settings: &Settings) -> Vec<SettingsCommand> {
        let mut commands = Vec::new();
        if !self.inline_started {
            self.inline_started = true;
            self.start(ui.ctx(), &mut commands);
        }
        self.poll_jobs(settings, &mut commands);
        self.contents(ui, settings, &mut commands);
        commands
    }

    /// When the list is first shown: count the folders again and look for Slippi's default ones.
    fn start(&mut self, ctx: &egui::Context, commands: &mut Vec<SettingsCommand>) {
        commands.push(SettingsCommand::CheckReplayDirs);
        if !self.suggestions_checked {
            self.suggestions_checked = true;
            self.suggestions_job = background(ctx, "ui-suggest-dirs", || {
                default_slippi_dirs()
                    .into_iter()
                    .filter_map(|path| {
                        let status = svr_indexer::check_replay_dir(&ReplayDir {
                            path: path.clone(),
                            recursive: true,
                        });
                        matches!(status, ReplayDirStatus::Ok { .. }).then_some((path, status))
                    })
                    .collect()
            });
        }
    }

    fn poll_jobs(&mut self, settings: &Settings, commands: &mut Vec<SettingsCommand>) {
        if let Some(rx) = &self.picker {
            match rx.try_recv() {
                Ok(Some(path)) => {
                    self.picker = None;
                    self.add(settings, path, commands);
                }
                Ok(None) | Err(TryRecvError::Disconnected) => self.picker = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(rx) = &self.suggestions_job
            && let Ok(found) = rx.try_recv()
        {
            self.suggestions = found;
            self.suggestions_job = None;
        }
    }

    fn add(&mut self, settings: &Settings, path: PathBuf, commands: &mut Vec<SettingsCommand>) {
        let mut new = settings.clone();
        match new.add_replay_dir(path.clone()) {
            Ok(()) => {
                commands.push(SettingsCommand::Update(new));
                self.typed_path.clear();
                self.notice = Some(Notice::Info(format!("Added {}", path.display())));
            }
            Err(e) => self.notice = Some(Notice::Error(e.to_string())),
        }
    }

    fn contents(&mut self, ui: &mut egui::Ui, settings: &Settings, commands: &mut Vec<SettingsCommand>) {
        ui.label("Replays are listed from these folders. Slippi saves one subfolder per month, so subfolders are included by default.");
        ui.add_space(6.0);

        if settings.replay_dirs.is_empty() {
            ui.weak("No replay folders yet. Add the folder Slippi saves replays to.");
        } else {
            let mut changed: Option<Settings> = None;
            egui::Grid::new("replay-dirs")
                .num_columns(4)
                .striped(true)
                .spacing([12.0, 6.0])
                .show(ui, |ui| {
                    for (i, dir) in settings.replay_dirs.iter().enumerate() {
                        ui.label(dir.path.display().to_string());
                        let mut recursive = dir.recursive;
                        if ui
                            .checkbox(&mut recursive, "subfolders")
                            .on_hover_text("Also list replays in folders inside this one")
                            .changed()
                        {
                            let mut new = settings.clone();
                            new.replay_dirs[i].recursive = recursive;
                            changed = Some(new);
                        }
                        let status = self.statuses.get(&(dir.path.clone(), dir.recursive));
                        let (tone, text) = status_text(status);
                        let color = match tone {
                            Tone::Normal => ui.visuals().text_color(),
                            Tone::Warn => ui.visuals().warn_fg_color,
                            Tone::Error => ui.visuals().error_fg_color,
                        };
                        ui.colored_label(color, text);
                        if ui.button("Remove").clicked() {
                            let mut new = settings.clone();
                            new.replay_dirs.remove(i);
                            self.notice = Some(Notice::Info(format!(
                                "Removed {} (the replays themselves are untouched)",
                                dir.path.display()
                            )));
                            changed = Some(new);
                        }
                        ui.end_row();
                    }
                });
            if let Some(new) = changed {
                commands.push(SettingsCommand::Update(new));
            }
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let picking = self.picker.is_some();
            if ui
                .add_enabled(!picking, egui::Button::new("Browse…"))
                .on_hover_text("Choose a folder")
                .clicked()
            {
                let start = settings
                    .replay_dirs
                    .first()
                    .map(|d| d.path.clone())
                    .or_else(|| directories::UserDirs::new().map(|u| u.home_dir().to_path_buf()));
                self.picker = background(ui.ctx(), "ui-folder-picker", move || {
                    let mut dialog = rfd::FileDialog::new().set_title("Add replay folder");
                    if let Some(s) = start {
                        dialog = dialog.set_directory(s);
                    }
                    dialog.pick_folder()
                });
            }
            if picking {
                ui.spinner();
            }
            ui.label("or path:");
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.typed_path)
                    .hint_text("/path/to/replays")
                    .desired_width(300.0),
            );
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui.button("Add").clicked() || enter) && !self.typed_path.trim().is_empty() {
                let home = directories::UserDirs::new().map(|u| u.home_dir().to_path_buf());
                let path = expand_typed_path(&self.typed_path, home.as_deref());
                self.add(settings, path, commands);
            }
        });

        let suggestions: Vec<_> = self
            .suggestions
            .iter()
            .filter(|(p, _)| !settings.replay_dirs.iter().any(|d| d.covers(p)))
            .cloned()
            .collect();
        if !suggestions.is_empty() {
            ui.add_space(6.0);
            ui.label("Slippi's default folder:");
            for (path, status) in suggestions {
                ui.horizontal(|ui| {
                    ui.label(path.display().to_string());
                    ui.weak(status_text(Some(&status)).1);
                    if ui.button("Add").clicked() {
                        self.add(settings, path.clone(), commands);
                    }
                });
            }
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui
                .button("Recount")
                .on_hover_text("Count the replays in every folder again")
                .clicked()
            {
                commands.push(SettingsCommand::CheckReplayDirs);
            }
            match &self.notice {
                Some(Notice::Info(t)) => {
                    ui.weak(t);
                }
                Some(Notice::Error(t)) => {
                    ui.colored_label(ui.visuals().error_fg_color, t);
                }
                None => {}
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_paths_are_cleaned_up() {
        let home = Path::new("/home/me");
        assert_eq!(expand_typed_path("  /a/b  ", Some(home)), PathBuf::from("/a/b"));
        assert_eq!(expand_typed_path("\"/a b\"", Some(home)), PathBuf::from("/a b"));
        assert_eq!(expand_typed_path("'/a b'", Some(home)), PathBuf::from("/a b"));
        assert_eq!(expand_typed_path("~", Some(home)), PathBuf::from("/home/me"));
        assert_eq!(expand_typed_path("~/Slippi", Some(home)), home.join("Slippi"));
        assert_eq!(expand_typed_path("~/Slippi", None), PathBuf::from("~/Slippi"));
        assert_eq!(expand_typed_path("~user/x", Some(home)), PathBuf::from("~user/x"));
    }

    #[test]
    fn counts_have_thousands_separators() {
        assert_eq!(format_count(0), "0");
        assert_eq!(format_count(999), "999");
        assert_eq!(format_count(1000), "1,000");
        assert_eq!(format_count(25941), "25,941");
        assert_eq!(format_count(1234567), "1,234,567");
    }

    #[test]
    fn status_texts() {
        let ok = |replays, unreadable_subdirs| ReplayDirStatus::Ok {
            replays,
            unreadable_subdirs,
        };
        assert_eq!(status_text(None), (Tone::Normal, "counting…".into()));
        assert_eq!(status_text(Some(&ok(1, 0))), (Tone::Normal, "1 replay".into()));
        assert_eq!(
            status_text(Some(&ok(25941, 0))),
            (Tone::Normal, "25,941 replays".into())
        );
        assert_eq!(status_text(Some(&ok(0, 0))), (Tone::Warn, "no replays".into()));
        assert_eq!(
            status_text(Some(&ok(3, 2))),
            (Tone::Warn, "3 replays, 2 subfolders unreadable".into())
        );
        assert_eq!(status_text(Some(&ReplayDirStatus::Missing)).0, Tone::Error);
    }

    #[test]
    fn total_waits_for_every_folder() {
        let mut w = ReplayDirsWindow::default();
        let s = Settings {
            replay_dirs: vec![
                ReplayDir {
                    path: "/a".into(),
                    recursive: true,
                },
                ReplayDir {
                    path: "/b".into(),
                    recursive: false,
                },
            ],
            ..Default::default()
        };
        assert_eq!(w.total_replays(&s), None);
        w.on_checked(
            s.replay_dirs[0].clone(),
            ReplayDirStatus::Ok {
                replays: 10,
                unreadable_subdirs: 0,
            },
        );
        // A result for the other recursive setting doesn't count.
        w.on_checked(
            ReplayDir {
                path: "/b".into(),
                recursive: true,
            },
            ReplayDirStatus::Missing,
        );
        assert_eq!(w.total_replays(&s), None);
        w.on_checked(s.replay_dirs[1].clone(), ReplayDirStatus::Missing);
        assert_eq!(w.total_replays(&s), Some(10));
    }

    #[test]
    fn opens_by_itself_only_once_and_only_without_folders() {
        let mut w = ReplayDirsWindow::default();
        w.on_loaded(&Settings::default());
        assert!(w.open);
        w.open = false;
        w.on_loaded(&Settings::default());
        assert!(!w.open);

        let mut w = ReplayDirsWindow::default();
        let mut s = Settings::default();
        s.replay_dirs.push(ReplayDir {
            path: "/a".into(),
            recursive: true,
        });
        w.on_loaded(&s);
        assert!(!w.open);
    }
}
