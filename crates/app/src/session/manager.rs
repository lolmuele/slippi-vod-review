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

use super::state::tabs_closed;
use super::worker::{RecentSession, Recovery, Reply, Request, SessionPaths, SessionWorker};
use crate::app::keybinds::{CommandId, Keymap};
use crate::app::tabs::{OpenTabs, TabRequest};
use crate::library::settings::background;
use crossbeam_channel::{Receiver, TryRecvError};
use eframe::egui::{self, Ui};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use svr_core::session::{self, SCHEMA_VERSION, SessionFile};
use svr_core::types::ViewerTabState;
use uuid::Uuid;

pub const AUTOSAVE_EVERY: Duration = Duration::from_secs(30);

/// How long a success message stays in the top bar.
const MESSAGE_FOR: Duration = Duration::from_secs(6);

/// What to do once unsaved changes are saved, or the user said to drop them.
#[derive(Clone, Debug, PartialEq, Eq)]
enum After {
    Quit,
    Open(PathBuf),
    New,
}

/// What a file dialog is open for.
#[derive(Clone, Debug)]
enum Pick {
    SaveAs { after: Option<After> },
    SaveTab(Uuid),
    Open,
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

pub fn recovery_id() -> egui::Id {
    egui::Id::unique("sessions.recovery")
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
    /// The unsaved-changes prompt is open; what to do after it.
    ask: Option<After>,
    /// A recovery file found at start, waiting for the user's answer. It isn't overwritten
    /// (or deleted) until then.
    recovery: Option<Recovery>,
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
            }
        });
        Self {
            worker: Some(SessionWorker::start(paths, move || wake.request_repaint())),
            path: None,
            created_at: None,
            saved_ids: Vec::new(),
            recent: Vec::new(),
            next_id: 0,
            saving: Vec::new(),
            picker: None,
            ask: None,
            recovery: None,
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
        !self.saving.is_empty()
    }

    /// Whether leaving the open tabs would lose something.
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

        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_close && self.unsaved(tabs) {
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
                            self.run(ctx, tabs, after);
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
            Reply::Loaded { path, file } => {
                tabs.replace(ctx, &file, true);
                self.path = Some(path);
                self.created_at = Some(file.created_at.clone());
                self.saved_ids = file.tabs.iter().map(|t| t.id).collect();
                let n = file.tabs.len();
                self.say(
                    format!(
                        "Opened \u{201c}{}\u{201d} ({n} tab{})",
                        self.name(),
                        if n == 1 { "" } else { "s" }
                    ),
                    false,
                );
            }
            Reply::LoadFailed { path, error } => {
                self.say(format!("Couldn't open {}: {error}", path.display()), true);
            }
            Reply::Recovery(r) => {
                if r.session.tabs.is_empty() {
                    self.send(Request::ClearRecovery);
                } else {
                    self.recovery = Some(r);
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
        match pick {
            Pick::SaveAs { after } => self.save_to(tabs, session::with_extension(path), after),
            Pick::SaveTab(uuid) => self.save_tab_to(tabs, uuid, session::with_extension(path)),
            Pick::Open => self.request(ctx, tabs, After::Open(path)),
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

    fn run(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs, after: After) {
        match after {
            After::Quit => {
                self.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            After::Open(path) => self.send(Request::Load(path)),
            After::New => {
                tabs.clear(ctx);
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
        });
    }

    /// Open the session at `path` (asking about unsaved changes first).
    pub fn open(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs, path: PathBuf) {
        self.request(ctx, tabs, After::Open(path));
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

    fn pick(&mut self, ctx: &egui::Context, pick: Pick) {
        if self.picker.is_some() {
            return; // one dialog at a time
        }
        let dir = self.dialog_dir();
        let file_name = match &pick {
            Pick::SaveAs { .. } => Some(format!("{}.{}", self.name(), session::EXTENSION)),
            _ => None,
        };
        let (title, save) = match &pick {
            Pick::SaveAs { .. } => ("Save session", true),
            Pick::SaveTab(_) => ("Save tab as session", true),
            Pick::Open => ("Open session", false),
        };
        let job = move || {
            let mut d = rfd::FileDialog::new()
                .set_title(title)
                .add_filter("Review session", &[session::EXTENSION]);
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
        self.send(Request::WriteRecovery(r));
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
            } else {
                self.send(Request::ClearRecovery);
            }
        }
        if let Some(mut w) = self.worker.take() {
            w.shutdown();
        }
    }

    /// The "Session" menu for the top bar, and the last message.
    pub fn menu(&mut self, ui: &mut Ui, tabs: &mut OpenTabs, keys: &Keymap) {
        let unsaved = self.unsaved(tabs);
        let label = if unsaved {
            format!("Session: {} •", self.name())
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
            None => "The open tabs aren't saved in a session file yet".to_string(),
        };
        if unsaved {
            hover += "\nUnsaved changes";
        }
        menu.response.on_hover_text(hover);
        if self.picker.is_some() || !self.saving.is_empty() {
            ui.spinner();
        }
        if let Some(m) = &self.message {
            if m.error {
                ui.colored_label(ui.visuals().error_fg_color, &m.text);
            } else if m.at.elapsed() < MESSAGE_FOR {
                ui.label(&m.text);
                ui.ctx().request_repaint_after(MESSAGE_FOR);
            }
        }
    }

    /// The recent sessions as buttons; returns the one clicked.
    fn recent_rows(&mut self, ui: &mut Ui) -> Option<PathBuf> {
        let mut clicked = None;
        let mut forget = None;
        for r in &self.recent {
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
                        .small_button("✕")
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
                        .on_hover_text("Open a saved review session (.svrsession)")
                        .clicked()
                    {
                        self.pick(&ctx, Pick::Open);
                    }
                    if !self.recent.is_empty() {
                        ui.weak("Recent:");
                    }
                });
                if self.recent.is_empty() {
                    ui.weak("Sessions you save or open are listed here.");
                }
                if let Some(path) = self.recent_rows(ui) {
                    self.open(&ctx, tabs, path);
                }
            });
    }

    /// The prompts: unsaved changes, and recovery after a crash.
    pub fn windows(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs) {
        self.ask_window(ctx, tabs);
        self.recovery_window(ctx, tabs);
    }

    fn ask_window(&mut self, ctx: &egui::Context, tabs: &mut OpenTabs) {
        let Some(after) = self.ask.clone() else { return };
        let detail = match &after {
            After::Quit => {
                "Markers, drawings and tab names that aren't saved will be lost if you quit without saving."
            }
            After::Open(_) => "Opening another session closes the open tabs.",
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
        let Some(r) = &self.recovery else { return };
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
                "The app stopped without saving {n} tab{}{session}. They were last autosaved on {when}.",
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
                let Some(r) = self.recovery.take() else { return };
                tabs.replace(ctx, &r.session, false);
                self.path = r.session_path;
                self.created_at = Some(r.session.created_at);
                self.saved_ids.clear();
                self.recovery_on_disk = true;
                self.say("Recovered the unsaved tabs; save them to keep them.", false);
            }
            Some(false) => {
                self.recovery = None;
                self.send(Request::ClearRecovery);
            }
            None => {}
        }
    }
}
