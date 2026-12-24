//! The session the open tabs belong to (4.1), and everything the user does with it: Save,
//! Save As, Open, New, "Save tab as session", the recent list, autosave and recovery.
//!
//! The files are read and written by the [`SessionWorker`]; this side only sends requests
//! and applies the replies, so the UI never waits on the disk. File dialogs run on threads of
//! their own.
//!
//! Unsaved changes: a tab has them per [`super::state::unsaved`]; the session has them when a
//! tab has, or when a tab of the saved session was closed. Leaving them (closing the window,
//! opening another session, "New session") asks first: Save / Don't save / Cancel.
//!
//! Autosave: while there are unsaved changes, the open tabs are written to the recovery file
//! every [`AUTOSAVE_EVERY`] (and when the window is asked to close). The file is deleted once
//! everything is saved or thrown away, so finding one at start means the app stopped with
//! unsaved work, and the user is offered to get it back.
//!
//! Moved replays (4.2): the worker relinks what it can find when a session is opened or
//! recovered. A relinked tab counts as unsaved (the file still has the old place) until the
//! session is saved. The rest are listed in the "Missing replays" window, where the user can
//! locate each one (which also finds the others in the folder picked) or search again.
//!
//! Packs (10.1): "Export to share…" writes the open tabs with their replays to one file, and opening such a
//! file unpacks it first. Both can take a while, so they run on threads of their own beside the worker.

use super::pack::{self, Packed, Unpacked};
use super::relink::{Check, Located, Trouble, Unfound};
use super::state::tabs_closed;
use super::worker::{RECENT_LIMIT, RecentSession, Recovery, Reply, Request, SessionPaths, SessionWorker};
use crate::app::keybinds::{CommandId, Keymap};
use crate::app::tabs::{OpenTabs, TabRequest};
use crate::library::settings::background;
use crossbeam_channel::{Receiver, TryRecvError};
use eframe::egui::{self, Ui};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use svr_core::session::{self, SCHEMA_VERSION, SessionFile};
use svr_core::types::{LibraryEntry, ViewerTabState};
use svr_dolphin::render::cache::RenderCache;
use svr_indexer::hash::Hasher;
use uuid::Uuid;

pub const AUTOSAVE_EVERY: Duration = Duration::from_secs(30);

/// How long a success message stays in the top bar.
const MESSAGE_FOR: Duration = Duration::from_secs(6);

/// What to do once unsaved changes are saved, or the user said to drop them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum After {
    Quit,
    /// Open the session at `path`, then the replays in `then` as new tabs (a drop, 2.7).
    Open {
        path: PathBuf,
        then: Vec<PathBuf>,
    },
    New,
}

/// What a file dialog is open for.
#[derive(Clone, Debug)]
pub(super) enum Pick {
    SaveAs {
        after: Option<After>,
    },
    SaveTab(Uuid),
    Open,
    /// A pack of the open tabs, with their HQ renders or without (10.1).
    Export {
        videos: bool,
    },
    /// The replay of this tab, which wasn't found.
    Locate(Uuid),
}

/// A save the worker hasn't answered yet.
#[derive(Debug)]
enum Saving {
    /// The open tabs, as the current session.
    Session { after: Option<After> },
    /// One tab, to a file of its own.
    Tab,
}

#[derive(Clone, Debug)]
struct Message {
    text: String,
    error: bool,
    at: Instant,
}

/// The ids of the session's prompts' buttons (for tests).
pub fn ask_id() -> egui::Id {
    egui::Id::unique("sessions.ask")
}

pub fn replace_id() -> egui::Id {
    egui::Id::unique("sessions.replace")
}

pub fn recovery_id() -> egui::Id {
    egui::Id::unique("sessions.recovery")
}

pub fn export_id() -> egui::Id {
    egui::Id::unique("sessions.export")
}

pub fn missing_id() -> egui::Id {
    egui::Id::unique("sessions.missing")
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// `Exported “lesson” (3 replays, 12.4 MB)`, and what isn't in it.
fn exported_text(name: &str, p: &Packed) -> String {
    let mut inside = plural(p.replays, "replay", "replays");
    if p.videos > 0 {
        inside += &format!(", {}", plural(p.videos, "HQ video", "HQ videos"));
    }
    let mut text = format!(
        "Exported \u{201c}{name}\u{201d} ({inside}, {:.1} MB)",
        p.bytes as f64 / 1e6
    );
    if !p.missing.is_empty() {
        text += &format!(
            ". Not in it, because the file wasn't found or has changed: {}",
            p.missing.join(", ")
        );
    }
    text
}

pub struct Sessions {
    worker: Option<SessionWorker>,
    /// The file the open tabs were opened from or last saved to.
    path: Option<PathBuf>,
    created_at: Option<String>,
    /// The tabs in that file (by id), to notice when one is closed.
    saved_ids: Vec<Uuid>,
    recent: Vec<RecentSession>,
    next_id: u64,
    saving: Vec<(u64, Saving)>,
    picker: Option<(Pick, Receiver<Option<PathBuf>>)>,
    /// The worker's files and folders.
    paths: SessionPaths,
    /// A pack being written, and one being unpacked, with the file's name.
    exporting: Option<(String, Receiver<Result<Packed, String>>)>,
    unpacking: Option<(PathBuf, Receiver<Result<Unpacked, String>>)>,
    /// The "Export to share" window is open; whether HQ videos go in.
    export_window: Option<bool>,
    /// Said when the unpacked session is open.
    unpacked: Option<Unpacked>,
    /// The unsaved-changes prompt is open; what to do after it.
    ask: Option<After>,
    /// The tabs' content the user said to drop for the session being opened. What is made after that (opening
    /// can take a while) isn't dropped without asking again.
    dropped: Option<Vec<ViewerTabState>>,
    /// Replays to open once the session being loaded is open (or couldn't be read).
    then_open: Vec<PathBuf>,
    /// A file to be written has this name, which the file dialog didn't ask about (it was without the ending).
    replace: Option<(Pick, PathBuf)>,
    /// The window closes once the export is done.
    quit_after_export: bool,
    /// A recovery file found at start, waiting for the user's answer. It isn't overwritten
    /// (or deleted) until then. With what checking its replays found.
    recovery: Option<(Recovery, Check)>,
    /// Open tabs whose replay wasn't found (4.2).
    unfound: Vec<Unfound>,
    /// The "Missing replays" window is open.
    show_missing: bool,
    /// A search for the missing replays is running.
    searching: bool,
    autosave_every: Duration,
    /// When the open tabs got unsaved changes (`None` while there are none).
    unsaved_since: Option<Instant>,
    last_autosave: Option<Instant>,
    /// What the last autosave wrote, so an unchanged state isn't written again.
    autosaved: Option<(Option<PathBuf>, Vec<ViewerTabState>)>,
    /// The recovery file may hold something (we wrote it, or the user recovered it).
    recovery_on_disk: bool,
    message: Option<Message>,
    /// The window may close: the user answered the prompt (or nothing was unsaved).
    allow_close: bool,
    /// The user chose "Don't save" when quitting: no recovery file is left behind.
    discard: bool,
    window_title: String,
}

impl Sessions {
    /// Start the worker with `paths` (`None`: no data folder; saving still works, autosave and
    /// the recent list don't survive a restart).
    pub fn new(ctx: &egui::Context, paths: Option<SessionPaths>) -> Self {
        let wake = ctx.clone();
        let paths = paths.unwrap_or_else(|| {
            let tmp = std::env::temp_dir().join(format!("{}-{}", crate::APP_NAME, std::process::id()));
            SessionPaths {
                recovery: tmp.join("recovery.json"),
                recent: tmp.join("recent-sessions.json"),
                hash_cache: None,
                packs: tmp.join("packs"),
                renders: None,
            }
        });
        Self {
            worker: Some(SessionWorker::start(paths.clone(), move || {
                wake.request_repaint()
            })),
            paths,
            exporting: None,
            unpacking: None,
            export_window: None,
            unpacked: None,
            path: None,
            created_at: None,
            saved_ids: Vec::new(),
            recent: Vec::new(),
            next_id: 0,
            saving: Vec::new(),
            picker: None,
            ask: None,
            dropped: None,
            then_open: Vec::new(),
            replace: None,
            quit_after_export: false,
            recovery: None,
            unfound: Vec::new(),
            show_missing: false,
            searching: false,
            autosave_every: AUTOSAVE_EVERY,
            unsaved_since: None,
            last_autosave: None,
            autosaved: None,
            recovery_on_disk: false,
            message: None,
            allow_close: false,
            discard: false,
            window_title: String::new(),
        }
    }

    /// The session's name: its file name, or "Unsaved session".
    pub fn name(&self) -> String {
        match &self.path {
            Some(p) => session::name_from_path(p),
            None => "Unsaved session".into(),
        }
    }

    #[cfg(test)]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    #[cfg(test)]
    pub fn set_autosave_every(&mut self, every: Duration) {
        self.autosave_every = every;
    }

    #[cfg(test)]
    pub fn recovery_offered(&self) -> bool {
        self.recovery.is_some()
    }

    #[cfg(test)]
    pub fn asking(&self) -> bool {
        self.ask.is_some()
    }

    #[cfg(test)]
    pub fn busy(&self) -> bool {
        !self.saving.is_empty() || self.searching || self.exporting.is_some() || self.unpacking.is_some()
    }

    /// Open tabs whose replay wasn't found.
    #[cfg(test)]
    pub fn unfound(&self) -> &[Unfound] {
        &self.unfound
    }

    /// The user picked `path` for the replay of tab `uuid` (Locate… without the dialog).
    #[cfg(test)]
    pub fn locate(&mut self, uuid: Uuid, path: PathBuf) {
        self.locate_as(uuid, path);
    }

    /// Whether leaving the open tabs would lose something.
    /// Let the window close without asking about unsaved tabs (the dev self-checks, which
    /// change their tab and quit by themselves).
    pub fn quit_without_asking(&mut self) {
        self.allow_close = true;
    }

    pub fn unsaved(&self, tabs: &OpenTabs) -> bool {
        tabs.any_unsaved() || tabs_closed(&self.saved_ids, &tabs.uuids())
    }

    fn send(&self, r: Request) {
        if let Some(w) = &self.worker {
            w.send(r);
        }
    }

    fn say(&mut self, text: impl Into<String>, error: bool) {
        self.message = Some(Message {
            text: text.into(),
            error,
            at: Instant::now(),
        });
    }

    /// Once per frame, before the tabs are drawn: apply the worker's replies and finished file
    /// dialogs, autosave, and catch the window closing with unsaved changes.
    pub fn update(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs) {
        let replies = self.worker.as_ref().map(SessionWorker::poll).unwrap_or_default();
        for reply in replies {
            self.on_reply(ctx, tabs, reply);
        }
        self.poll_picker(ctx, tabs);
        self.poll_packs(ctx, tabs);
        if !self.unfound.is_empty() {
            let open = tabs.uuids();
            self.unfound.retain(|u| open.contains(&u.tab));
        }

        let closing = ctx.input(|i| i.viewport().close_requested()) && !self.allow_close;
        if closing && self.exporting.is_some() && !self.quit_after_export {
            // Closing a second time doesn't wait.
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.quit_after_export = true;
            self.say("The app closes when the export is done.", false);
        } else if closing && self.unsaved(tabs) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.autosave_now(tabs);
            self.ask = Some(After::Quit);
        }
        self.autosave(ctx, tabs);

        let mut title = format!("{} – {}", self.name(), crate::APP_NAME);
        if self.unsaved(tabs) {
            title.insert_str(0, "• ");
        }
        if title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
    }

    fn on_reply(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs, reply: Reply) {
        match reply {
            Reply::Saved { id, path, file } => {
                let Some(i) = self.saving.iter().position(|(s, _)| *s == id) else {
                    return;
                };
                let (_, kind) = self.saving.remove(i);
                match kind {
                    Saving::Session { after } => {
                        self.path = Some(path);
                        self.created_at = Some(file.created_at.clone());
                        self.saved_ids = file.tabs.iter().map(|t| t.id).collect();
                        tabs.mark_saved(&file);
                        self.say(format!("Saved \u{201c}{}\u{201d}", self.name()), false);
                        if let Some(after) = after {
                            // (asks again if something was changed while it was being written)
                            self.request(ctx, tabs, after);
                        }
                    }
                    Saving::Tab => {
                        self.say(format!("Saved the tab as \u{201c}{}\u{201d}", file.name), false);
                    }
                }
            }
            Reply::SaveFailed { id, path, error } => {
                self.saving.retain(|(s, _)| *s != id);
                self.say(format!("Couldn't save {}: {error}", path.display()), true);
            }
            Reply::Loaded { path, .. } if self.changed_since_asked(tabs) => {
                let then = std::mem::take(&mut self.then_open);
                self.ask = Some(After::Open { path, then });
            }
            Reply::Loaded { path, file, check } => {
                tabs.replace(ctx, &file, true);
                for r in &check.relinked {
                    tabs.saved_with_replay(r.tab, r.from.clone());
                }
                self.path = Some(path);
                self.created_at = Some(file.created_at.clone());
                self.saved_ids = file.tabs.iter().map(|t| t.id).collect();
                let mut text = format!(
                    "Opened \u{201c}{}\u{201d} ({})",
                    self.name(),
                    plural(file.tabs.len(), "tab", "tabs")
                );
                if !check.relinked.is_empty() {
                    text += &format!(
                        "; found {} in another place (save to remember where)",
                        plural(check.relinked.len(), "moved replay", "moved replays")
                    );
                }
                if self.unpacked.take().is_some_and(|u| u.again) {
                    text += "; this pack was opened before, so this is your copy with what you changed";
                }
                self.say(text, false);
                self.set_unfound(check.unfound);
                self.open_waiting(ctx, tabs);
            }
            Reply::LoadFailed { path, error } => {
                self.dropped = None;
                self.unpacked = None;
                self.say(format!("Couldn't open {}: {error}", path.display()), true);
                self.open_waiting(ctx, tabs);
            }
            Reply::Recovery { recovery, check } => {
                if recovery.session.tabs.is_empty() {
                    self.send(Request::ClearRecovery);
                } else {
                    self.recovery = Some((recovery, check));
                }
            }
            Reply::Located(l) => self.on_located(ctx, tabs, l),
            Reply::Searched { check, by_user } => {
                if by_user {
                    self.searching = false;
                }
                let n = check.relinked.len();
                for r in check.relinked {
                    self.unfound.retain(|u| u.tab != r.tab);
                    tabs.relink(ctx, r.tab, r.to);
                }
                let left = self.unfound.len();
                if n > 0 {
                    self.say(
                        format!(
                            "Found {} in the library; save the session to remember where.",
                            plural(n, "missing replay", "missing replays")
                        ),
                        false,
                    );
                } else if by_user && left > 0 {
                    self.say(
                        format!("{} still not found.", plural(left, "replay", "replays")),
                        false,
                    );
                }
            }
            Reply::Recent(list) => self.recent = list,
            Reply::Warning(w) => self.say(w, true),
        }
    }

    fn poll_picker(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs) {
        let Some((pick, rx)) = &self.picker else { return };
        let picked = match rx.try_recv() {
            Ok(p) => p,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => None,
        };
        let pick = pick.clone();
        self.picker = None;
        let Some(path) = picked else { return };
        self.picked(ctx, tabs, pick, path);
    }

    /// The user picked `path`. A file gets its ending if the dialog left it out; if there is one of that name
    /// already, the dialog hasn't asked whether to replace it.
    pub(super) fn picked(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs, pick: Pick, path: PathBuf) {
        let ending = match &pick {
            Pick::SaveAs { .. } | Pick::SaveTab(_) => session::EXTENSION,
            Pick::Export { .. } => pack::EXTENSION,
            Pick::Open | Pick::Locate(_) => return self.go_on(ctx, tabs, pick, path),
        };
        let full = session::with_ending(path.clone(), ending);
        if full != path && full.exists() {
            self.replace = Some((pick, full));
        } else {
            self.go_on(ctx, tabs, pick, full);
        }
    }

    /// Do what the file dialog was for.
    fn go_on(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs, pick: Pick, path: PathBuf) {
        match pick {
            Pick::SaveAs { after } => self.save_to(tabs, path, after),
            Pick::SaveTab(uuid) => self.save_tab_to(tabs, uuid, path),
            Pick::Open => self.request(
                ctx,
                tabs,
                After::Open {
                    path,
                    then: Vec::new(),
                },
            ),
            Pick::Locate(uuid) => self.locate_as(uuid, path),
            Pick::Export { videos } => self.export_to(ctx, tabs, path, videos),
        }
    }

    /// The library found (or loaded) these replays: look among them for the missing ones of
    /// the same size, so a session opened while the library was still being indexed finds them.
    pub fn library_found(&mut self, entries: &[LibraryEntry]) {
        let sizes: Vec<u64> = self
            .unfound
            .iter()
            .filter(|u| !u.wanted.sha256.is_empty())
            .map(|u| u.wanted.size)
            .collect();
        let (more, found_sizes): (Vec<PathBuf>, Vec<u64>) = entries
            .iter()
            .filter(|e| sizes.contains(&e.size))
            .map(|e| (e.path.clone(), e.size))
            .unzip();
        if more.is_empty() {
            return;
        }
        let unfound = self
            .unfound
            .iter()
            .filter(|u| found_sizes.contains(&u.wanted.size))
            .cloned()
            .collect();
        self.send(Request::Search {
            unfound,
            near: self.path.as_deref().map(session::base_dir),
            more,
            by_user: false,
        });
    }

    /// Tabs whose replays weren't found: listed in the "Missing replays" window, shown now.
    fn set_unfound(&mut self, unfound: Vec<Unfound>) {
        self.show_missing = !unfound.is_empty();
        self.unfound = unfound;
        self.searching = false;
    }

    /// Ask the worker whether `picked` is the replay of tab `uuid` (and look for the other
    /// missing ones next to it).
    fn locate_as(&mut self, uuid: Uuid, picked: PathBuf) {
        let Some(first) = self.unfound.iter().find(|u| u.tab == uuid) else {
            return; // the tab was closed meanwhile
        };
        let mut missing = vec![(first.tab, first.wanted.clone())];
        missing.extend(
            self.unfound
                .iter()
                .filter(|u| u.tab != uuid && u.trouble == Trouble::Missing)
                .map(|u| (u.tab, u.wanted.clone())),
        );
        self.send(Request::Locate { picked, missing });
    }

    fn on_located(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs, l: Located) {
        let n = l.found.len();
        for (uuid, replay) in l.found {
            self.unfound.retain(|u| u.tab != uuid);
            tabs.relink(ctx, uuid, replay);
        }
        if let Some((uuid, replay)) = l.different
            && let Some(u) = self.unfound.iter_mut().find(|u| u.tab == uuid)
        {
            u.offered = Some(replay);
        }
        if let Some(e) = l.error {
            self.say(e, true);
        } else if n > 0 {
            self.say(
                format!(
                    "Found {}; save the session to remember where.",
                    plural(n, "replay", "replays")
                ),
                false,
            );
        }
    }

    /// Do `after` now, or first ask about unsaved changes.
    fn request(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs, after: After) {
        if self.unsaved(tabs) {
            self.ask = Some(after);
        } else {
            self.run(ctx, tabs, after);
        }
    }

    /// What the tabs hold, but for where playback is.
    fn content(tabs: &OpenTabs) -> Vec<ViewerTabState> {
        let mut states = tabs.session_tabs().0;
        for s in &mut states {
            s.view.frame = 0;
            s.view.speed = 1.0;
            if !s.custom_title {
                s.title.clear(); // (it changes when the replay has been read)
            }
        }
        states
    }

    /// Whether the open tabs have unsaved changes other than those the user said to drop.
    fn changed_since_asked(&mut self, tabs: &OpenTabs) -> bool {
        let dropped = self.dropped.take();
        self.unsaved(tabs) && dropped != Some(Self::content(tabs))
    }

    /// The worker read the session at `path` (tests, which can't time it).
    #[cfg(test)]
    pub fn loaded(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs, path: PathBuf, file: SessionFile) {
        let check = Check::default();
        self.on_reply(ctx, tabs, Reply::Loaded { path, file, check });
    }

    fn run(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs, after: After) {
        match after {
            After::Quit => {
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            After::Open { path, then } => {
                self.then_open = then;
                self.dropped = self.unsaved(tabs).then(|| Self::content(tabs));
                if pack::is_pack(&path) {
                    self.unpack(ctx, tabs, path);
                } else {
                    self.send(Request::Load(path));
                }
            }
            After::New => {
                tabs.clear(ctx);
                self.set_unfound(Vec::new());
                self.path = None;
                self.created_at = None;
                self.saved_ids.clear();
            }
        }
    }

    /// Save the open tabs to the session's file (Ctrl+S); asks for a file the first time.
    pub fn save(&mut self, ctx: &egui::Context, tabs: &OpenTabs) {
        self.save_then(ctx, tabs, None);
    }

    fn save_then(&mut self, ctx: &egui::Context, tabs: &OpenTabs, after: Option<After>) {
        match self.path.clone() {
            Some(p) => self.save_to(tabs, p, after),
            None => self.pick(ctx, Pick::SaveAs { after }),
        }
    }

    fn unfound_tabs(&self) -> Vec<Uuid> {
        self.unfound.iter().map(|u| u.tab).collect()
    }

    fn now() -> String {
        jiff::Timestamp::now().to_string()
    }

    /// Save the open tabs to `path`, which becomes the session's file (Save As without the
    /// dialog, for tests).
    #[cfg(test)]
    pub fn save_as(&mut self, tabs: &OpenTabs, path: PathBuf) {
        self.save_to(tabs, path, None);
    }

    /// Save the open tabs to `path`, which becomes the session's file.
    fn save_to(&mut self, tabs: &OpenTabs, path: PathBuf, after: Option<After>) {
        let (states, active) = tabs.session_tabs();
        let now = Self::now();
        let file = SessionFile {
            schema_version: SCHEMA_VERSION,
            name: session::name_from_path(&path),
            tabs: states,
            active_tab: active,
            created_at: self.created_at.clone().unwrap_or_else(|| now.clone()),
            updated_at: now,
        };
        self.next_id += 1;
        self.saving.push((self.next_id, Saving::Session { after }));
        self.send(Request::Save {
            id: self.next_id,
            path,
            file,
            remember: true,
            unfound: self.unfound_tabs(),
        });
    }

    /// Save one tab to a session file of its own; the open session is unchanged.
    fn save_tab_to(&mut self, tabs: &OpenTabs, uuid: Uuid, path: PathBuf) {
        let Some(state) = tabs.tab_state(uuid) else {
            self.say("That tab was closed before it could be saved.", true);
            return;
        };
        let now = Self::now();
        let file = SessionFile {
            schema_version: SCHEMA_VERSION,
            name: session::name_from_path(&path),
            tabs: vec![state],
            active_tab: Some(0),
            created_at: now.clone(),
            updated_at: now,
        };
        self.next_id += 1;
        self.saving.push((self.next_id, Saving::Tab));
        self.send(Request::Save {
            id: self.next_id,
            path,
            file,
            remember: true,
            unfound: self.unfound_tabs(),
        });
    }

    /// Write the open tabs and their replays to a pack at `to` (10.1). The open session stays as it is.
    pub fn export_to(&mut self, ctx: &egui::Context, tabs: &OpenTabs, to: PathBuf, videos: bool) {
        let (states, active) = tabs.session_tabs();
        let now = Self::now();
        let name = session::name_from_path(&to);
        let file = SessionFile {
            schema_version: SCHEMA_VERSION,
            name: name.clone(),
            tabs: states,
            active_tab: active,
            created_at: self.created_at.clone().unwrap_or_else(|| now.clone()),
            updated_at: now,
        };
        let renders = self
            .paths
            .renders
            .clone()
            .filter(|_| videos)
            .map(RenderCache::new);
        let hashes = self.paths.hash_cache.clone();
        let job = move || {
            let mut hasher = Hasher::new(hashes.as_deref());
            pack::export(&to, &file, renders.as_ref(), &mut hasher).map_err(|e| e.to_string())
        };
        self.exporting = background(ctx, "session-export", job).map(|rx| (name, rx));
        if self.exporting.is_none() {
            self.say("Couldn't start the export.", true);
        }
    }

    /// Unpack the pack at `path`, then open the session in it.
    fn unpack(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs, path: PathBuf) {
        let into = self.paths.packs.clone();
        let renders = self.paths.renders.clone().map(RenderCache::new);
        let from = path.clone();
        let job = move || pack::import(&from, &into, renders.as_ref()).map_err(|e| e.to_string());
        self.unpacking = background(ctx, "session-unpack", job).map(|rx| (path, rx));
        if self.unpacking.is_none() {
            self.say("Couldn't start unpacking.", true);
            self.open_waiting(ctx, tabs);
        }
    }

    fn poll_packs(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs) {
        const GONE: &str = "it stopped halfway";
        let done = self
            .exporting
            .as_ref()
            .and_then(|(name, rx)| match rx.try_recv() {
                Ok(r) => Some((name.clone(), r)),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some((name.clone(), Err(GONE.into()))),
            });
        if let Some((name, done)) = done {
            self.exporting = None;
            if std::mem::take(&mut self.quit_after_export) && done.is_ok() {
                self.request(ctx, tabs, After::Quit);
            }
            match done {
                Ok(p) => self.say(exported_text(&name, &p), !p.missing.is_empty()),
                Err(e) => self.say(format!("Couldn't export \u{201c}{name}\u{201d}: {e}"), true),
            }
        }
        let done = self
            .unpacking
            .as_ref()
            .and_then(|(path, rx)| match rx.try_recv() {
                Ok(r) => Some((path.clone(), r)),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some((path.clone(), Err(GONE.into()))),
            });
        if let Some((path, done)) = done {
            self.unpacking = None;
            match done {
                Ok(u) => {
                    self.send(Request::Load(u.session.clone()));
                    self.unpacked = Some(u);
                }
                Err(e) => {
                    self.say(format!("Couldn't open {}: {e}", path.display()), true);
                    self.open_waiting(ctx, tabs);
                }
            }
        }
    }

    /// What is being packed or unpacked, for the top bar.
    fn pack_progress(&self) -> Vec<String> {
        let out = self
            .exporting
            .iter()
            .map(|(n, _)| format!("Exporting \u{201c}{n}\u{201d}…"));
        let into = self.unpacking.iter();
        out.chain(into.map(|(p, _)| format!("Unpacking \u{201c}{}\u{201d}…", session::name_from_path(p))))
            .collect()
    }

    /// "Export to share…": what goes in, before the file dialog.
    fn show_export_window(&mut self, ctx: &egui::Context) {
        let Some(mut videos) = self.export_window else {
            return;
        };
        let (mut open, mut go, mut cancel) = (true, false, false);
        egui::Window::new("Export to share")
            .id(export_id())
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_max_width(420.0);
                ui.label(
                    "Makes one file with every open tab and its replay. Opened in this app on another computer, it \
                     shows the same tabs, drawings, markers and reviews.",
                );
                ui.add_space(4.0);
                ui.weak("Your notes are in it, and the players' names and connect codes, which are part of the replays.");
                ui.add_space(4.0);
                ui.checkbox(&mut videos, "Include the HQ videos made so far (much bigger)");
                ui.separator();
                ui.horizontal(|ui| {
                    let b = ui.button("Choose where…");
                    ctx.data_mut(|d| d.insert_temp(export_id().with("go"), b.rect));
                    go = b.clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        self.export_window = (open && !go && !cancel).then_some(videos);
        if go {
            self.pick(ctx, Pick::Export { videos });
        }
    }

    /// Open the session at `path` (asking about unsaved changes first).
    pub fn open(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs, path: PathBuf) {
        self.open_then(ctx, tabs, path, Vec::new());
    }

    /// Open the session at `path` like [`Self::open`], then the replays in `then` as new tabs
    /// (also when the session can't be read; not when the user cancels). The last one is shown.
    pub fn open_then(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs, path: PathBuf, then: Vec<PathBuf>) {
        self.request(ctx, tabs, After::Open { path, then });
    }

    /// Open the replays a session was opened with (`open_then`).
    fn open_waiting(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs) {
        for path in std::mem::take(&mut self.then_open) {
            tabs.open(ctx, path, None);
        }
    }

    /// A session key (Ctrl+S, Ctrl+Shift+S, Ctrl+O). Returns whether `cmd` was one.
    pub fn command(&mut self, ctx: &egui::Context, tabs: &OpenTabs, cmd: CommandId) -> bool {
        match cmd {
            CommandId::SaveSession => self.save(ctx, tabs),
            CommandId::SaveSessionAs => self.pick(ctx, Pick::SaveAs { after: None }),
            CommandId::OpenSession => self.pick(ctx, Pick::Open),
            _ => return false,
        }
        true
    }

    /// Something the tab bar asked for.
    pub fn tab_request(&mut self, ctx: &egui::Context, request: TabRequest) {
        match request {
            TabRequest::SaveAsSession(uuid) => self.pick(ctx, Pick::SaveTab(uuid)),
        }
    }

    /// Where file dialogs start: the session's folder, else the newest recent one's, else
    /// the documents folder.
    fn dialog_dir(&self) -> Option<PathBuf> {
        let parent = |p: &Path| p.parent().map(Path::to_path_buf);
        self.path
            .as_deref()
            .and_then(parent)
            .or_else(|| {
                self.recent
                    .iter()
                    .find(|r| r.exists)
                    .and_then(|r| parent(&r.path))
            })
            .or_else(|| directories::UserDirs::new().and_then(|u| u.document_dir().map(Path::to_path_buf)))
    }

    /// Where "Locate…" starts: the closest folder of the replay's old place that's still
    /// there, else the session's folder.
    fn locate_dir(&self, uuid: Uuid) -> Option<PathBuf> {
        let wanted = &self.unfound.iter().find(|u| u.tab == uuid)?.wanted.path;
        wanted
            .ancestors()
            .skip(1)
            .find(|d| !d.as_os_str().is_empty() && d.is_dir())
            .map(Path::to_path_buf)
            .or_else(|| self.dialog_dir())
    }

    fn pick(&mut self, ctx: &egui::Context, pick: Pick) {
        if self.picker.is_some() {
            return; // one dialog at a time
        }
        let dir = match &pick {
            Pick::Locate(uuid) => self.locate_dir(*uuid),
            _ => self.dialog_dir(),
        };
        let file_name = match &pick {
            Pick::SaveAs { .. } => Some(format!("{}.{}", self.name(), session::EXTENSION)),
            Pick::Export { .. } => Some(format!("{}.{}", self.name(), pack::EXTENSION)),
            _ => None,
        };
        let (title, save) = match &pick {
            Pick::SaveAs { .. } => ("Save session", true),
            Pick::SaveTab(_) => ("Save tab as session", true),
            Pick::Open => ("Open session", false),
            Pick::Locate(_) => ("Locate replay", false),
            Pick::Export { .. } => ("Export to share", true),
        };
        let filter: (_, &'static [&'static str]) = match &pick {
            Pick::Locate(_) => ("Slippi replay", &["slp"]),
            Pick::Open => ("Review session", &[session::EXTENSION, pack::EXTENSION]),
            Pick::Export { .. } => ("Shared session", &[pack::EXTENSION]),
            _ => ("Review session", &[session::EXTENSION]),
        };
        let job = move || {
            let mut d = rfd::FileDialog::new()
                .set_title(title)
                .add_filter(filter.0, filter.1);
            if let Some(dir) = dir {
                d = d.set_directory(dir);
            }
            if let Some(name) = file_name {
                d = d.set_file_name(name);
            }
            if save { d.save_file() } else { d.pick_file() }
        };
        if let Some(rx) = background(ctx, "session-dialog", job) {
            self.picker = Some((pick, rx));
        }
    }

    /// Write the recovery file now if the open tabs have unsaved changes that weren't written.
    fn autosave_now(&mut self, tabs: &OpenTabs) {
        if self.recovery.is_some() || !self.unsaved(tabs) {
            return; // an unanswered recovery offer keeps the old file
        }
        let (states, active) = tabs.session_tabs();
        let snapshot = (self.path.clone(), states.clone());
        self.last_autosave = Some(Instant::now());
        if self.autosaved.as_ref() == Some(&snapshot) {
            return;
        }
        let now = Self::now();
        let r = Recovery {
            saved_at: now.clone(),
            session_path: self.path.clone(),
            session: SessionFile {
                schema_version: SCHEMA_VERSION,
                name: self.name(),
                tabs: states,
                active_tab: active,
                created_at: self.created_at.clone().unwrap_or_else(|| now.clone()),
                updated_at: now,
            },
        };
        self.send(Request::WriteRecovery {
            recovery: r,
            unfound: self.unfound_tabs(),
        });
        self.autosaved = Some(snapshot);
        self.recovery_on_disk = true;
    }

    fn autosave(&mut self, ctx: &egui::Context, tabs: &OpenTabs) {
        if self.recovery.is_some() {
            return;
        }
        if !self.unsaved(tabs) {
            self.unsaved_since = None;
            if self.recovery_on_disk {
                self.send(Request::ClearRecovery);
                self.recovery_on_disk = false;
                self.autosaved = None;
            }
            return;
        }
        let now = Instant::now();
        let since = *self.unsaved_since.get_or_insert(now);
        let from = self.last_autosave.map_or(since, |t| t.max(since));
        let due = from + self.autosave_every;
        if now >= due {
            self.autosave_now(tabs);
            ctx.request_repaint_after(self.autosave_every);
        } else {
            ctx.request_repaint_after(due - now);
        }
    }

    /// The app is closing: keep unsaved work in the recovery file (unless the user threw it
    /// away), else remove the file; then stop the worker once it has written everything.
    pub fn on_exit(&mut self, tabs: &OpenTabs) {
        if self.recovery.is_none() {
            if !self.discard && self.unsaved(tabs) {
                self.autosaved = None;
                self.autosave_now(tabs);
            } else if self.recovery_on_disk {
                // (else a file there is may be one that wasn't offered yet: checking its replays takes a moment)
                self.send(Request::ClearRecovery);
            }
        }
        if let Some(mut w) = self.worker.take() {
            w.shutdown();
        }
    }

    /// The session files the app knows of and that are there, newest first (10.2).
    pub fn known(&self) -> Vec<PathBuf> {
        let there = self.recent.iter().filter(|r| r.exists);
        there.map(|r| r.path.clone()).collect()
    }

    /// The last message, if it reports an error (e.g. why `--session` didn't open).
    pub fn error(&self) -> Option<&str> {
        self.message.as_ref().filter(|m| m.error).map(|m| m.text.as_str())
    }

    /// The "Session" menu for the top bar, and the last message.
    pub fn menu(&mut self, ui: &mut Ui, tabs: &mut OpenTabs, keys: &Keymap) {
        let unsaved = self.unsaved(tabs);
        let label = if unsaved {
            format!("Session: {} •", self.name())
        } else if self.path.is_none() && tabs.uuids().is_empty() {
            "Session".to_string()
        } else {
            format!("Session: {}", self.name())
        };
        let ctx = ui.ctx().clone();
        let with_key = |text: &'static str, cmd: CommandId| {
            let b = egui::Button::new(text);
            match keys.label(cmd) {
                Some(k) => b.shortcut_text(k),
                None => b,
            }
        };
        let menu = ui.menu_button(label, |ui| {
            if ui
                .button("New session")
                .on_hover_text("Close every tab and start a new session")
                .clicked()
            {
                self.request(&ctx, tabs, After::New);
                ui.close();
            }
            if ui.add(with_key("Open…", CommandId::OpenSession)).clicked() {
                self.pick(&ctx, Pick::Open);
                ui.close();
            }
            ui.add_enabled_ui(!self.recent.is_empty(), |ui| {
                ui.menu_button("Open recent", |ui| {
                    if let Some(path) = self.recent_rows(ui) {
                        self.open(&ctx, tabs, path);
                        ui.close();
                    }
                });
            });
            ui.separator();
            if ui.add(with_key("Save", CommandId::SaveSession)).clicked() {
                self.save(&ctx, tabs);
                ui.close();
            }
            if ui.add(with_key("Save as…", CommandId::SaveSessionAs)).clicked() {
                self.pick(&ctx, Pick::SaveAs { after: None });
                ui.close();
            }
            let some = !tabs.uuids().is_empty() && self.exporting.is_none();
            if ui
                .add_enabled(some, egui::Button::new("Export to share…"))
                .on_hover_text(
                    "One file with the open tabs and their replays, for somebody who has none of them",
                )
                .clicked()
            {
                self.export_window = Some(false);
                ui.close();
            }
            if !self.unfound.is_empty() {
                ui.separator();
                if ui
                    .button(format!("Missing replays ({})…", self.unfound.len()))
                    .on_hover_text("Replays of this session that weren't found: locate them")
                    .clicked()
                {
                    self.show_missing = true;
                    ui.close();
                }
            }
            let shown = tabs.active_tab().map(|t| t.uuid());
            if ui
                .add_enabled(shown.is_some(), egui::Button::new("Save this tab as session…"))
                .on_hover_text("Save just the shown tab to a session file of its own")
                .clicked()
                && let Some(uuid) = shown
            {
                self.pick(&ctx, Pick::SaveTab(uuid));
                ui.close();
            }
        });
        let mut hover = match &self.path {
            Some(p) => p.display().to_string(),
            None => "A session is the open replays with everything you added to them: markers, drawings, notes, reviews. Not \
                     saved in a file yet."
                .to_string(),
        };
        if unsaved {
            hover += "\nUnsaved changes";
        }
        menu.response.on_hover_text(hover);
        if self.picker.is_some() || !self.saving.is_empty() || self.searching {
            ui.spinner();
        }
        for text in self.pack_progress() {
            ui.spinner();
            ui.label(text);
        }
        if let Some(m) = &self.message {
            if m.error {
                let color = ui.visuals().error_fg_color;
                message_label(ui, egui::RichText::new(&m.text).color(color), &m.text);
            } else if m.at.elapsed() < MESSAGE_FOR {
                message_label(ui, egui::RichText::new(&m.text), &m.text);
                ui.ctx().request_repaint_after(MESSAGE_FOR);
            }
        }
    }

    /// The recent sessions as buttons; returns the one clicked.
    fn recent_rows(&mut self, ui: &mut Ui) -> Option<PathBuf> {
        let mut clicked = None;
        let mut forget = None;
        for r in self.recent.iter().take(RECENT_LIMIT) {
            ui.horizontal(|ui| {
                let text = if r.exists {
                    egui::RichText::new(&r.name)
                } else {
                    egui::RichText::new(format!("{} (missing)", r.name)).weak()
                };
                let b = ui
                    .add_enabled(r.exists, egui::Button::new(text).frame(false))
                    .on_hover_text(r.path.display().to_string())
                    .on_disabled_hover_text(format!("{}\nThe file isn't there any more.", r.path.display()));
                if b.clicked() {
                    clicked = Some(r.path.clone());
                }
                if !r.exists
                    && ui
                        .small_button("×")
                        .on_hover_text("Remove from the list")
                        .clicked()
                {
                    forget = Some(r.path.clone());
                }
            });
        }
        if let Some(p) = forget {
            self.send(Request::ForgetRecent(p));
        }
        clicked
    }

    /// The Library's "Sessions" section: Open… and the recent sessions.
    pub fn library_section(&mut self, ui: &mut Ui, tabs: &mut OpenTabs) {
        let ctx = ui.ctx().clone();
        egui::CollapsingHeader::new("Sessions")
            .id_salt("library-sessions")
            .default_open(true)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui
                        .button("Open session…")
                        .on_hover_text(
                            "Open a saved review session (.svrsession) or one somebody shared (.svrpack)",
                        )
                        .clicked()
                    {
                        self.pick(&ctx, Pick::Open);
                    }
                    crate::app::help::button(ui, crate::app::help::Page::Sessions);
                    if !self.recent.is_empty() {
                        ui.weak("Recent:");
                    }
                });
                if self.recent.is_empty() {
                    ui.weak("Save the open replays with your notes and drawings as a session (Ctrl+S): it is listed here.");
                }
                if let Some(path) = self.recent_rows(ui) {
                    self.open(&ctx, tabs, path);
                }
            });
    }

    /// The prompts: unsaved changes, and recovery after a crash.
    pub fn windows(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs) {
        self.ask_window(ctx, tabs);
        self.replace_window(ctx, tabs);
        self.recovery_window(ctx, tabs);
        self.missing_window(ctx, tabs);
        self.show_export_window(ctx);
    }

    fn missing_window(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs) {
        if self.unfound.is_empty() {
            self.show_missing = false;
        }
        if !self.show_missing {
            return;
        }
        let mut open = true;
        let mut locate = None;
        let mut keep = None;
        let mut use_offered = None;
        let mut search = false;
        let mut close = false;
        egui::Window::new("Missing replays")
            .id(missing_id())
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_max_width(460.0);
                let n = self.unfound.len();
                ui.label(format!(
                    "{} of this session {} found where {} saved, nor in the library. The tabs \
                     keep their markers and drawings; locate a replay to see it again (the \
                     others in the same folder are found with it).",
                    plural(n, "replay", "replays"),
                    if n == 1 { "wasn't" } else { "weren't" },
                    if n == 1 { "it was" } else { "they were" },
                ));
                ui.add_space(6.0);
                egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                    for u in &self.unfound {
                        ui.separator();
                        ui.strong(&u.title);
                        ui.weak(u.wanted.path.display().to_string());
                        ui.label(match u.trouble {
                            Trouble::Missing => "Not found.",
                            Trouble::Changed => "A different replay is at this place now.",
                        });
                        if let Some(o) = &u.offered {
                            ui.colored_label(
                                ui.visuals().warn_fg_color,
                                format!("{} isn't the replay this tab was saved with.", o.path.display()),
                            );
                        }
                        ui.horizontal(|ui| {
                            let b = ui.button("Locate…").on_hover_text("Pick the replay file");
                            ctx.data_mut(|d| d.insert_temp(missing_id().with(("locate", u.tab)), b.rect));
                            if b.clicked() {
                                locate = Some(u.tab);
                            }
                            if let Some(o) = &u.offered
                                && ui
                                    .button("Use it anyway")
                                    .on_hover_text("Show that file in this tab")
                                    .clicked()
                            {
                                use_offered = Some((u.tab, o.clone()));
                            }
                            if u.trouble == Trouble::Changed
                                && ui
                                    .button("Keep this file")
                                    .on_hover_text("Keep showing the file that is at this place now")
                                    .clicked()
                            {
                                keep = Some(u.tab);
                            }
                        });
                    }
                });
                ui.separator();
                ui.horizontal(|ui| {
                    let b = ui
                        .add_enabled(!self.searching, egui::Button::new("Search the library again"))
                        .on_hover_text("For replays added to the library since the session was opened");
                    ctx.data_mut(|d| d.insert_temp(missing_id().with("search"), b.rect));
                    search = b.clicked();
                    if self.searching {
                        ui.spinner();
                    }
                    close = ui.button("Close").clicked();
                });
            });
        if !open || close {
            self.show_missing = false;
        }
        if let Some(uuid) = locate {
            self.pick(ctx, Pick::Locate(uuid));
        }
        if let Some(uuid) = keep {
            self.unfound.retain(|u| u.tab != uuid);
        }
        if let Some((uuid, replay)) = use_offered {
            self.unfound.retain(|u| u.tab != uuid);
            tabs.relink(ctx, uuid, replay);
        }
        if search {
            self.searching = true;
            self.send(Request::Search {
                unfound: self.unfound.clone(),
                near: self.path.as_deref().map(session::base_dir),
                more: Vec::new(),
                by_user: true,
            });
        }
    }

    fn replace_window(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs) {
        let Some((_, path)) = &self.replace else { return };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let mut answer = None;
        let modal = egui::Modal::new(replace_id()).show(ctx, |ui| {
            ui.set_max_width(380.0);
            ui.strong(format!("Replace \u{201c}{name}\u{201d}?"));
            ui.label("There is a file of this name already.");
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                for (text, which) in [("Replace", 0), ("Choose another name…", 1), ("Cancel", 2)] {
                    let b = ui.button(text);
                    ctx.data_mut(|d| d.insert_temp(replace_id().with(which), b.rect));
                    if b.clicked() {
                        answer = Some(which);
                    }
                }
            });
        });
        if modal.should_close() && answer.is_none() {
            answer = Some(2);
        }
        if answer.is_none() {
            return;
        }
        let Some((pick, path)) = self.replace.take() else {
            return;
        };
        match answer {
            Some(0) => self.go_on(ctx, tabs, pick, path),
            Some(1) => self.pick(ctx, pick),
            _ => {}
        }
    }

    fn ask_window(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs) {
        let Some(after) = self.ask.clone() else { return };
        let detail = match &after {
            After::Quit => {
                "Markers, drawings and tab names that aren't saved will be lost if you quit without saving."
            }
            After::Open { .. } => "Opening another session closes the open tabs.",
            After::New => "A new session closes the open tabs.",
        };
        let mut answer = None;
        let modal = egui::Modal::new(ask_id()).show(ctx, |ui| {
            ui.set_max_width(380.0);
            ui.strong(format!("Save changes to \u{201c}{}\u{201d}?", self.name()));
            ui.label(detail);
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                for (text, which) in [("Save", 0), ("Don't save", 1), ("Cancel", 2)] {
                    let b = ui.button(text);
                    ctx.data_mut(|d| d.insert_temp(ask_id().with(which), b.rect));
                    if b.clicked() {
                        answer = Some(which);
                    }
                }
            });
        });
        if modal.should_close() && answer.is_none() {
            answer = Some(2);
        }
        match answer {
            Some(0) => {
                self.ask = None;
                self.save_then(ctx, tabs, Some(after));
            }
            Some(1) => {
                self.ask = None;
                if after == After::Quit {
                    self.discard = true;
                }
                self.run(ctx, tabs, after);
            }
            Some(_) => self.ask = None,
            None => {}
        }
    }

    fn recovery_window(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs) {
        let Some((r, _)) = &self.recovery else { return };
        let when = r
            .saved_at
            .parse::<jiff::Timestamp>()
            .ok()
            .map(|t| {
                t.to_zoned_datetime(jiff::tz::TimeZone::system())
                    .strftime("%a %-d %b %Y, %H:%M")
                    .to_string()
            })
            .unwrap_or_else(|| r.saved_at.clone());
        let n = r.session.tabs.len();
        let session = match &r.session_path {
            Some(p) => format!(" of \u{201c}{}\u{201d}", session::name_from_path(p)),
            None => String::new(),
        };
        let mut answer = None;
        egui::Modal::new(recovery_id()).show(ctx, |ui| {
            ui.set_max_width(400.0);
            ui.strong("Recover unsaved work?");
            ui.label(format!(
                "The app stopped without saving {n} tab{}{session}. The last automatic copy is from {when}.",
                if n == 1 { "" } else { "s" }
            ));
            for t in r.session.tabs.iter().take(8) {
                ui.weak(format!("• {}", t.title));
            }
            if n > 8 {
                ui.weak(format!("and {} more", n - 8));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                for (text, which) in [("Recover", true), ("Discard", false)] {
                    let b = ui.button(text);
                    ctx.data_mut(|d| d.insert_temp(recovery_id().with(which), b.rect));
                    if b.clicked() {
                        answer = Some(which);
                    }
                }
            });
        });
        match answer {
            Some(true) => {
                let Some((r, check)) = self.recovery.take() else {
                    return;
                };
                tabs.replace(ctx, &r.session, false);
                self.path = r.session_path;
                self.created_at = Some(r.session.created_at);
                self.saved_ids.clear();
                self.recovery_on_disk = true;
                self.say("Recovered the unsaved tabs; save them to keep them.", false);
                self.set_unfound(check.unfound);
            }
            Some(false) => {
                self.recovery = None;
                self.send(Request::ClearRecovery);
            }
            None => {}
        }
    }
}

/// Widest a message may be in the top bar: a long one ("Couldn't open …/a/long/path: …") pushed
/// the bar's other buttons off the window. Cut with "…"; the whole text is in the tooltip.
const MESSAGE_MAX_WIDTH: f32 = 360.0;

fn message_label(ui: &mut Ui, text: egui::RichText, full: &str) {
    ui.scope(|ui| {
        ui.set_max_width(MESSAGE_MAX_WIDTH);
        ui.add(egui::Label::new(text).truncate()).on_hover_text(full);
    });
}

#[cfg(test)]
mod message_tests {
    use super::*;
    use egui::{Pos2, RawInput, Rect, vec2};

    #[test]
    fn a_long_message_leaves_room_for_the_buttons_after_it() {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1024.0, 300.0));
        let long = format!("Couldn't open {}: no such file", "/a/very/long/folder".repeat(20));
        let mut after = Rect::NOTHING;
        for i in 0..3 {
            let raw = RawInput {
                time: Some(f64::from(i)),
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                ui.horizontal(|ui| {
                    message_label(ui, egui::RichText::new(&long), &long);
                    after = ui.button("Shortcuts").rect;
                });
            });
            out.textures_delta.clear();
        }
        assert!(after.right() < 500.0, "{after:?}");
    }
}
