//! slippi-vod-review: a desktop app for reviewing Slippi replays with students.
//!
//! Usage: `slippi-vod-review [--video <file>] [--smoke-test] [--session <file.svrsession|file.svrpack>] [--replay <file.slp>... [--frame <n>] [--3d] [--hq-video <render.mp4> [--video-check]] [--screenshot <out.ppm>]]`
//!
//! The Library tab lists the replays; opening one shows it in a viewer tab of its own. The open
//! tabs can be saved as a session and opened again (`--session` opens one at start). `--video` plays
//! a video file in a test window (the libmpv path that HQ renders will use, 6.3). `--replay`
//! opens a replay in a viewer tab (give it several times for several tabs; the last one is
//! shown, at frame `n` with `--frame`); with `--screenshot` the app saves a
//! screenshot of the window once that frame is drawn and exits (a dev check for the viewer). `--smoke-test` plays the video (by default the
//! test clip in `test/media/`) until 30 frames were rendered with real pixels, prints a
//! summary and exits with 0 (or 1 after a 15 s timeout). It checks the libmpv → GL → egui path.
//! `--hq-video` shows the replay tabs' HQ video from that file (its sidecar `.json` next to it,
//! as 6.2's cache writes it); `--video-check` then runs the frame-sync self-check on a render with
//! a burned-in frame barcode (`viewer::sources::video::check`) and exits with 0 when it's exact.

// Unsafe code is only allowed in the libmpv glue module (viewer::sources::video::mpv_gl).
#![deny(unsafe_code)]
// No console window behind the app in release builds on Windows (8.1). Output still reaches a
// parent that redirects it (the packaging test does).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod audio;
mod library;
mod services;
mod session;
mod viewer;

use app::dolphin::{DolphinAction, DolphinWindow};
use app::file_drop::{DropAction, FileDrop};
use app::help::HelpWindow;
use app::keybinds::{self, CommandId, KeyContext, Keymap, ShortcutsWindow};
use app::render::Renders;
use app::setup::{SetupAction, SetupWindow};
use app::tabs::OpenTabs;
use app::takeover::{TakeOverAction, TakeOverWindow};
use eframe::egui;
use library::Library;
use library::browser::{Browser, BrowserAction};
use library::details::{DetailsAction, DetailsPanel};
use library::report::worker::Extras;
use library::report::{ReportAction, ReportView};
use library::settings::{ReplayDirsWindow, format_count};
use library::students::{StudentAction, StudentsView};
use services::{ServiceConfig, Services};
use session::manager::Sessions;
use session::worker::SessionPaths;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use svr_core::Frame;
use svr_core::msg::{
    Command, DolphinEvent, Event, IndexEvent, SettingsCommand, SettingsEvent, TakeOverEvent, ViewSpot,
};
use svr_core::settings::Settings;
use svr_core::types::SourceKind;
use viewer::analysis::service::Prefs;
use viewer::events::EventPrefs;
use viewer::sources::video::check::SyncCheck;
use viewer::sources::video::{GetProcAddress, Sound, VideoGl, VideoPlayer};
use viewer::tab::ViewerTab;
use viewer::tab::views::ViewerPrefs;

const APP_NAME: &str = "slippi-vod-review";
const PROBLEMS_URL: &str = "https://github.com/lolmuele/slippi-vod-review/issues";
/// How the warning about unsaved settings starts; it goes away with the next save that works.
const NOT_SAVED: &str = "Settings not saved";
const SMOKE_FRAMES: u64 = 30;
const SMOKE_TIMEOUT: Duration = Duration::from_secs(15);

/// The test clip shipped in the repo, used until there is a library to open replays from.
fn default_test_video() -> Option<PathBuf> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test/media/test-pattern.mp4");
    p.exists().then_some(p)
}

struct Args {
    video: Option<PathBuf>,
    smoke_test: bool,
    /// One viewer tab each; the last is shown.
    replays: Vec<PathBuf>,
    /// A session to open at start.
    session: Option<PathBuf>,
    frame: Option<Frame>,
    screenshot: Option<PathBuf>,
    /// Show the replay in the 3D view (6.6).
    three_d: bool,
    /// Show this HQ render in the replay tabs (6.3).
    hq_video: Option<PathBuf>,
    /// Run the HQ video sync self-check (6.3).
    video_check: bool,
}

const USAGE: &str = "usage: slippi-vod-review [--video <file>] [--smoke-test] [--session <file.svrsession|file.svrpack>] [--replay <file.slp>... [--frame <n>] [--3d] [--hq-video <render.mp4> [--video-check]] [--screenshot <out.ppm>]]";

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        video: None,
        smoke_test: false,
        replays: Vec::new(),
        session: None,
        frame: None,
        screenshot: None,
        three_d: false,
        hq_video: None,
        video_check: false,
    };
    let mut it = std::env::args_os().skip(1);
    while let Some(a) = it.next() {
        match a.to_str() {
            Some("--video") => args.video = Some(it.next().ok_or("--video needs a path")?.into()),
            Some("--smoke-test") => args.smoke_test = true,
            Some("--3d") => args.three_d = true,
            Some("--hq-video") => args.hq_video = Some(it.next().ok_or("--hq-video needs a path")?.into()),
            Some("--video-check") => args.video_check = true,
            Some("--session") => args.session = Some(it.next().ok_or("--session needs a path")?.into()),
            Some("--replay") => args
                .replays
                .push(it.next().ok_or("--replay needs a path")?.into()),
            Some("--frame") => {
                let n = it.next().ok_or("--frame needs a number")?;
                let n = n
                    .to_str()
                    .and_then(|n| n.parse().ok())
                    .ok_or("--frame needs a number")?;
                args.frame = Some(n);
            }
            Some("--screenshot") => {
                args.screenshot = Some(it.next().ok_or("--screenshot needs a path")?.into())
            }
            Some("-h" | "--help") => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            _ => return Err(format!("unknown argument {a:?} (try --help)")),
        }
    }
    if args.screenshot.is_some() && args.replays.is_empty() && args.session.is_none() {
        return Err("--screenshot needs --replay or --session".into());
    }
    if args.video_check && (args.hq_video.is_none() || args.replays.is_empty()) {
        return Err("--video-check needs --replay and --hq-video".into());
    }
    if args.smoke_test && args.video.is_none() {
        args.video = default_test_video();
    }
    Ok(args)
}

enum Player {
    NotStarted,
    Running(Box<VideoPlayer>),
    Failed(String),
}

struct SmokeTest {
    started: Instant,
    passed: Arc<AtomicBool>,
    good_frames: u64,
}

/// `--screenshot`: save the window once the viewer shows the requested frame, then quit.
struct ScreenshotJob {
    path: PathBuf,
    /// The frame to capture (`--frame`); any frame when `None`.
    frame: Option<Frame>,
    requested: bool,
    started: Instant,
    ok: Arc<AtomicBool>,
}

/// `--video-check`: the sync self-check and where its result goes.
struct VideoCheckJob {
    check: SyncCheck,
    ok: Arc<AtomicBool>,
}

struct SvrApp {
    gpa: Option<GetProcAddress>,
    /// eframe's GL context and loader, for the viewer tabs' HQ video (6.3).
    video_gl: Option<VideoGl>,
    /// `--hq-video`: the render shown in every replay tab, with its sidecar.
    hq_video: Option<(PathBuf, svr_core::msg::RenderInfo)>,
    video_check: Option<VideoCheckJob>,
    video: Option<PathBuf>,
    player: Player,
    smoke: Option<SmokeTest>,
    services: Option<Services>,
    settings: Option<Settings>,
    /// Latest problem reported by a service, shown in the top bar.
    service_warning: Option<String>,
    replay_dirs: ReplayDirsWindow,
    library: Library,
    browser: Browser,
    details: DetailsPanel,
    report: ReportView,
    /// The coach's students (10.2).
    students: StudentsView,
    /// Short-lived message in the status bar.
    status: Option<String>,
    /// The open replays (viewer tabs) and which tab is shown.
    tabs: OpenTabs,
    /// The session the tabs belong to: saving, opening, autosave (4.1).
    sessions: Sessions,
    screenshot: Option<ScreenshotJob>,
    /// Keys from the settings (defaults until they're loaded).
    keymap: Keymap,
    shortcuts: ShortcutsWindow,
    help: HelpWindow,
    /// The `?` cheat sheet is shown.
    cheat_sheet: bool,
    /// Shortcut commands taken from the input in `raw_input_hook`, handled in `ui`.
    pending_keys: Vec<CommandId>,
    dolphin: DolphinWindow,
    /// Taking over a player (7.2).
    takeover: TakeOverWindow,
    /// Files dragged onto the window (2.7).
    file_drop: FileDrop,
    /// HQ renders (6.2).
    renders: Renders,
    /// The first-run setup window (8.2).
    setup: SetupWindow,
    /// Replays the indexer was asked to read whole (opened, found damaged, listed as sound).
    read_whole_asked: std::collections::HashSet<PathBuf>,
    /// The viewer's sound, view or page was changed and isn't saved yet: it's saved once the pointer is up,
    /// not on every step of a volume drag.
    viewer_unsaved: bool,
}

impl SvrApp {
    fn make_report(&mut self, ctx: &egui::Context, job: library::report::worker::Job) {
        let prefs = self.settings.as_ref().map(Prefs::from_settings);
        let extras = Extras {
            prefs: prefs.unwrap_or_default(),
            reviews: self.tabs.reviews(),
        };
        self.report.start(ctx, job, extras);
    }

    /// The open student's page, in place of the replay list (10.2).
    fn show_student(&mut self, ui: &mut egui::Ui) {
        let known = self.sessions.known();
        match self.students.show(ui, &self.library, &known) {
            Some(StudentAction::Replays(player)) => {
                self.browser.filter = library::browser::model::Filter {
                    player,
                    ..Default::default()
                };
            }
            Some(StudentAction::Report(job)) => self.make_report(ui.ctx(), *job),
            Some(StudentAction::NoReport(why)) => self.report.refuse(why),
            Some(StudentAction::OpenSession(path)) => self.sessions.open(ui.ctx(), &mut self.tabs, path),
            None => {}
        }
    }

    /// Store what the viewer remembers in the settings file, once the pointer is up.
    fn save_viewer(&mut self, ctx: &egui::Context) {
        if !self.viewer_unsaved || ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        if let (Some(settings), Some(services)) = (&self.settings, &self.services) {
            services.send(Command::Settings(SettingsCommand::Update(settings.clone())));
        }
        self.viewer_unsaved = false;
    }

    /// The shown replay turned out damaged but the library lists it as sound (the scan reads
    /// only a replay's start and end): have the indexer read it whole, once.
    fn correct_damaged_entry(&mut self) {
        let Some(services) = &self.services else { return };
        let Some(tab) = self.tabs.active_tab() else { return };
        if tab.damage().is_none() || self.read_whole_asked.contains(tab.path()) {
            return;
        }
        if self.library.listed_as_sound(tab.path()) {
            let path = tab.path().to_path_buf();
            services.send(Command::Index(svr_core::msg::IndexCommand::ReadWhole(
                path.clone(),
            )));
            self.read_whole_asked.insert(path);
        }
    }

    fn handle_events(&mut self) {
        let Some(services) = &self.services else { return };
        for event in services.poll() {
            match event {
                Event::Settings(SettingsEvent::Loaded { settings, warnings }) => {
                    self.replay_dirs.on_loaded(&settings);
                    if self.setup.on_loaded(&settings) {
                        // The setup window shows the folder list itself.
                        self.replay_dirs.open = false;
                    }
                    self.keymap = Keymap::from_overrides(&settings.keybind_overrides);
                    self.settings = Some(settings);
                    if let Some(w) = warnings.into_iter().next() {
                        self.service_warning = Some(w);
                    } else if self
                        .service_warning
                        .as_ref()
                        .is_some_and(|w| w.starts_with(NOT_SAVED))
                    {
                        self.service_warning = None; // saved now
                    }
                }
                Event::Settings(SettingsEvent::SaveFailed(e)) => {
                    self.service_warning = Some(format!("{NOT_SAVED}: {e}"));
                }
                Event::Settings(SettingsEvent::ReplayDirChecked { dir, status }) => {
                    self.replay_dirs.on_checked(dir, status);
                }
                Event::Index(e) => {
                    if let IndexEvent::Upserted(es) | IndexEvent::Reset(es) = &e {
                        self.sessions.library_found(es);
                    }
                    if let Some(w) = self.library.apply(e) {
                        self.service_warning = Some(w);
                    }
                }
                Event::Dolphin(DolphinEvent::Render { replay, state }) => {
                    self.renders.on_update(replay, state)
                }
                Event::Dolphin(DolphinEvent::RenderCache(usage)) => self.renders.on_usage(usage),
                Event::Dolphin(DolphinEvent::RenderLookup { replay, video }) => {
                    self.renders.on_found(replay, video)
                }
                Event::Dolphin(e) => {
                    if let Some(retry) = self.dolphin.on_event(e, self.settings.as_ref()) {
                        services.send(Command::Dolphin(retry));
                    }
                }
                Event::TakeOver(e) => {
                    if let TakeOverEvent::Failed(problem) = &e {
                        self.dolphin.explain(problem);
                    }
                    self.takeover.on_event(e);
                }
            }
        }
    }

    /// Show the open replay in playback Dolphin from the frame on screen (6.1).
    fn open_in_dolphin(&mut self) {
        let Some(v) = self.tabs.active_tab_mut() else {
            return;
        };
        let Some(frame) = v.shown_frame() else { return };
        v.pause();
        let cmd = self.dolphin.request_open(self.settings.as_ref(), v.path(), frame);
        if let Some(services) = &self.services {
            services.send(Command::Dolphin(cmd));
        }
    }

    /// Take over a player at the frame on screen: at once if its marker has it prepared, else ask
    /// how (7.2).
    fn take_over(&mut self) {
        let Some(v) = self.tabs.active_tab_mut() else {
            return;
        };
        let Some(here) = v.take_over_here() else { return };
        v.pause();
        if let Some(cmd) = self.takeover.request(&here, self.settings.as_ref())
            && let Some(services) = &self.services
        {
            services.send(Command::TakeOver(cmd));
        }
    }

    /// Where the view is in our window, for Dolphin's.
    fn view_spot(&self, ctx: &egui::Context, frame: &eframe::Frame) -> Option<ViewSpot> {
        let rect = self.tabs.active_tab()?.view_rect?;
        let scale = ctx.pixels_per_point();
        let px = |v: f32| (v * scale).round() as i32;
        // In points; unknown on Wayland.
        let ours = ctx.input(|i| i.viewport().inner_rect);
        Some(ViewSpot {
            x11_window: x11_window(frame),
            offset: [px(rect.min.x), px(rect.min.y)],
            size: [px(rect.width()).max(1) as u32, px(rect.height()).max(1) as u32],
            screen: ours.map(|o| [px(o.min.x + rect.min.x), px(o.min.y + rect.min.y)]),
        })
    }

    /// The take-over window, over the viewer (also when it fills the screen).
    fn take_over_window(&mut self, ctx: &egui::Context) {
        let here = self.tabs.active_tab().and_then(|v| v.take_over_here());
        self.takeover.view = self.tabs.active_tab().and_then(|v| v.view_rect);
        for action in self.takeover.show(ctx, self.settings.as_ref(), here.as_ref()) {
            match action {
                TakeOverAction::Send(c) => {
                    if let Some(services) = &self.services {
                        services.send(Command::TakeOver(c));
                    }
                }
                TakeOverAction::Prepare(point) => {
                    if let Some(v) = self.tabs.active_tab_mut() {
                        v.prepare_take_over(point);
                    }
                }
            }
        }
    }

    /// What can be done with the replay shown (when a replay tab is), and how it went.
    fn replay_buttons(&mut self, ui: &mut egui::Ui) {
        if self.tabs.active_tab().is_some_and(|v| v.shown_frame().is_some()) {
            ui.separator();
            let prepared = self
                .tabs
                .active_tab()
                .and_then(|v| v.take_over_here())
                .and_then(|h| h.prepared);
            let text = match &prepared {
                Some(point) => app::takeover::summary(point),
                None => "Take over…".into(),
            };
            let key = self.keymap.label(CommandId::TakeOver);
            if ui
                .button(text)
                .on_hover_text(format!(
                    "Play on from this moment yourself, with your controller, in Slippi's playback Dolphin{}",
                    key.map(|k| format!(" ({k})")).unwrap_or_default()
                ))
                .clicked()
            {
                self.take_over();
            }
            if ui
                .button("Open in Dolphin")
                .on_hover_text("Watch this replay in the real game, from the moment on screen, in Slippi's playback Dolphin")
                .clicked()
            {
                self.open_in_dolphin();
            }
            if let Some(m) = self.dolphin.message(ui.ctx()) {
                app::dolphin::tone_label(ui, m);
            }
            let replay = self.tabs.active_tab().map(|v| v.path().to_path_buf());
            if let Some(replay) = replay
                && let Some(cmd) = self.renders.button(ui, self.settings.as_ref(), &replay)
                && let Some(services) = &self.services
            {
                services.send(Command::Dolphin(cmd));
            }
        } else if self.renders.active() > 0
            && ui
                .button(format!("Making HQ videos ({})", self.renders.active()))
                .clicked()
        {
            self.renders.open = true;
        }
    }

    fn settings_menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Settings", |ui| {
            let item = |ui: &mut egui::Ui, text: &str, hover: &str, open: &mut bool| {
                if ui.button(text).on_hover_text(hover).clicked() {
                    *open = true;
                    ui.close();
                }
            };
            item(
                ui,
                "Replay folders…",
                "Where the replays in the library come from",
                &mut self.replay_dirs.open,
            );
            item(
                ui,
                "Melee disc and Dolphin…",
                "Your Melee .iso file (3D view, frame data) and Slippi's playback Dolphin (HQ videos, take-over)",
                &mut self.dolphin.open,
            );
            item(
                ui,
                "HQ videos…",
                "The recordings being made, and the space the finished ones take",
                &mut self.renders.open,
            );
            item(
                ui,
                "Keyboard shortcuts…",
                "Every key, and how to change it",
                &mut self.shortcuts.open,
            );
        });
    }

    fn help_menu(&mut self, ui: &mut egui::Ui) {
        ui.menu_button("Help", |ui| {
            let mut keys = egui::Button::new("All keys at a glance");
            if let Some(k) = self.keymap.label(CommandId::Shortcuts) {
                keys = keys.shortcut_text(k);
            }
            if ui.add(keys).clicked() {
                self.cheat_sheet = true;
                ui.close();
            }
            let mut guide = egui::Button::new("Guide");
            if let Some(k) = self.keymap.label(CommandId::Help) {
                guide = guide.shortcut_text(k);
            }
            if ui.add(guide).clicked() {
                self.help.open = true;
                ui.close();
            }
            if ui
                .button("Welcome window…")
                .on_hover_text(
                    "The window from the first start: replays, disc and Dolphin, one after the other",
                )
                .clicked()
            {
                self.setup.open = true;
                ui.close();
            }
            ui.separator();
            ui.hyperlink_to("Report a problem", PROBLEMS_URL)
                .on_hover_text("Opens the project's page in your browser");
            ui.weak(format!("Version {}", env!("CARGO_PKG_VERSION")));
        });
    }

    /// Esc closes the app's window that is open, before it does anything in the viewer.
    fn close_window(&mut self, ctx: &egui::Context) -> bool {
        // The others aren't on screen while only the viewer is.
        let chrome = self.chrome(ctx);
        let windows = [
            (true, &mut self.help.open),
            (true, &mut self.shortcuts.open),
            (chrome, &mut self.dolphin.open),
            (chrome, &mut self.renders.open),
            (chrome, &mut self.replay_dirs.open),
        ];
        match windows.into_iter().find(|(shown, open)| *shown && **open) {
            Some((_, open)) => {
                *open = false;
                true
            }
            None => chrome && self.setup.dismiss(),
        }
    }

    /// Whether the app's bars and windows are shown: fullscreen and presentation mode show only the viewer.
    fn chrome(&self, ctx: &egui::Context) -> bool {
        let presenting = self.tabs.active_tab().is_some_and(ViewerTab::presenting);
        !(self.tabs.viewer_shown() && (ViewerTab::is_fullscreen(ctx) || presenting))
    }

    /// Handle the shortcut keys taken from this frame's input. App commands (cheat sheet, tabs)
    /// are handled here; the viewer's are returned for the shown viewer tab.
    fn shortcuts(&mut self, ctx: &egui::Context) -> Vec<CommandId> {
        let mut viewer = Vec::new();
        for cmd in std::mem::take(&mut self.pending_keys) {
            match cmd {
                CommandId::Shortcuts => self.cheat_sheet = !self.cheat_sheet,
                CommandId::Help => self.help.open = !self.help.open,
                CommandId::Back if self.cheat_sheet => self.cheat_sheet = false,
                CommandId::Back if self.takeover.back() => {}
                CommandId::Back if self.close_window(ctx) => {}
                CommandId::TakeOver => self.take_over(),
                _ if self.tabs.command(ctx, cmd) => {}
                _ if self.sessions.command(ctx, &self.tabs, cmd) => {}
                _ if self.tabs.viewer_shown() => viewer.push(cmd),
                _ => {}
            }
        }
        viewer
    }

    /// Open what was dropped on the window, whichever tab is shown (2.7).
    fn dropped_files(&mut self, ctx: &egui::Context) {
        for action in self.file_drop.update(ctx, self.settings.as_ref()) {
            match action {
                DropAction::OpenReplays(paths) => {
                    for path in paths {
                        self.tabs.open(ctx, path, None);
                    }
                }
                DropAction::OpenSession { session, then } => {
                    self.sessions.open_then(ctx, &mut self.tabs, session, then);
                }
                DropAction::AddFolder(path) => {
                    let Some(settings) = &self.settings else { continue };
                    let mut new = settings.clone();
                    match new.add_replay_dir(path) {
                        Ok(()) => {
                            if let Some(services) = &self.services {
                                services.send(Command::Settings(SettingsCommand::Update(new)));
                            }
                        }
                        Err(e) => self.service_warning = Some(e.to_string()),
                    }
                }
            }
        }
    }

    /// The shortcuts window and the cheat sheet; saves changed keys.
    fn show_shortcuts(&mut self, ctx: &egui::Context) {
        self.help.show(ctx);
        if self.cheat_sheet && keybinds::ui::cheat_sheet(ctx, &self.keymap, &mut self.cheat_sheet) {
            self.shortcuts.open = true;
        }
        let overrides = self.settings.as_ref().map(|s| &s.keybind_overrides);
        if let Some(new) = self.shortcuts.show(ctx, &self.keymap, overrides)
            && let Some(settings) = &mut self.settings
        {
            // Use the new keys right away; the service saves them and echoes them back.
            self.keymap = Keymap::from_overrides(&new);
            settings.keybind_overrides = new;
            if let Some(services) = &self.services {
                services.send(Command::Settings(SettingsCommand::Update(settings.clone())));
            }
        }
    }

    fn check_screenshot(&mut self, ui: &egui::Ui) {
        let Some(job) = &mut self.screenshot else { return };
        let ctx = ui.ctx();
        if job.requested {
            return; // The callback saves the image and closes the window.
        }
        let viewer = self.tabs.active_tab();
        // A tab's error, else (no tab yet) why the session didn't open.
        let error = match viewer {
            Some(v) => v.error().map(str::to_owned),
            None => self.sessions.error().map(str::to_owned),
        };
        if let Some(e) = error {
            eprintln!("screenshot failed: {e}");
            // Once: the window takes a frame or two to close.
            self.screenshot = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        let shown = viewer.and_then(ViewerTab::shown_frame);
        // playback clamps a frame past either end of the replay to that end
        let want = job.frame.map(|f| match viewer.and_then(ViewerTab::frame_range) {
            Some((first, last)) => f.clamp(first, last.max(first)),
            None => f,
        });
        let ready = shown.is_some()
            && (want.is_none() || shown == want)
            && !viewer.is_some_and(ViewerTab::is_3d_loading);
        // Give the window a moment to settle (layout, fonts) before capturing.
        if ready && job.started.elapsed() > Duration::from_millis(500) {
            job.requested = true;
            let (path, ok, close) = (job.path.clone(), job.ok.clone(), ctx.clone());
            let callback = egui::ScreenshotCallback::new(move |image| {
                match write_ppm(&path, &image) {
                    Ok(()) => {
                        println!("screenshot saved to {}", path.display());
                        ok.store(true, Ordering::SeqCst);
                    }
                    Err(e) => eprintln!("couldn't save the screenshot: {e}"),
                }
                close.send_viewport_cmd(egui::ViewportCommand::Close);
                close.request_repaint();
            });
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(callback));
        } else if job.started.elapsed() > SMOKE_TIMEOUT {
            eprintln!("screenshot failed: the replay wasn't shown after {SMOKE_TIMEOUT:?}");
            self.screenshot = None;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint();
    }

    /// `--video-check`: run the sync self-check on the shown tab, then print and quit.
    fn check_video(&mut self, ctx: &egui::Context) {
        let Some(job) = &mut self.video_check else { return };
        let Some(tab) = self.tabs.active_tab_mut() else {
            return;
        };
        if let Some((summary, ok)) = job.check.update(tab) {
            println!("{summary}");
            job.ok.store(ok, Ordering::SeqCst);
            self.video_check = None;
            self.sessions.quit_without_asking();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint();
    }

    fn start_player(&mut self, ui: &egui::Ui, frame: &mut eframe::Frame) {
        let Some(path) = self.video.clone() else {
            return;
        };
        let Some(gpa) = self.gpa.clone() else {
            self.player = Player::Failed("no OpenGL loader from eframe".into());
            return;
        };
        let Some(gl) = frame.gl().cloned() else {
            self.player = Player::Failed("eframe is not using the glow renderer".into());
            return;
        };
        let started = VideoPlayer::new(gl, gpa, ui.ctx().clone()).and_then(|p| {
            p.set_property("loop-file", "inf")?;
            p.set_property("mute", "yes")?;
            p.set_property("pause", "no")?;
            p.load(&path)?;
            Ok(p)
        });
        self.player = match started {
            Ok(p) => Player::Running(Box::new(p)),
            Err(e) => Player::Failed(e),
        };
    }

    fn check_smoke_test(&mut self, ui: &egui::Ui, new_frame: bool) {
        let Some(smoke) = &mut self.smoke else { return };
        if let Player::Running(p) = &self.player {
            // A real frame has some non-black pixel in the middle of the test pattern.
            let size = p.video_size().unwrap_or_default();
            let lit = p
                .read_pixel(size.x as i32 / 2, size.y as i32 / 2)
                .is_some_and(|px| px[..3].iter().any(|&c| c > 16));
            if new_frame && lit {
                smoke.good_frames += 1;
            }
            if smoke.good_frames >= SMOKE_FRAMES {
                println!(
                    "smoke test ok: {} frames rendered ({}x{}), hwdec={:?}, {:.1} s",
                    p.frames_rendered(),
                    size.x,
                    size.y,
                    p.property_string("hwdec-current"),
                    smoke.started.elapsed().as_secs_f64()
                );
                smoke.passed.store(true, Ordering::SeqCst);
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                self.smoke = None;
                return;
            }
        }
        if let Player::Failed(e) = &self.player {
            eprintln!("smoke test failed: {e}");
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        } else if smoke.started.elapsed() > SMOKE_TIMEOUT {
            let (rendered, centre) = match &self.player {
                Player::Running(p) => {
                    let size = p.video_size().unwrap_or_default();
                    let centre = p.read_pixel(size.x as i32 / 2, size.y as i32 / 2);
                    (p.frames_rendered(), centre)
                }
                _ => (0, None),
            };
            eprintln!(
                "smoke test failed: only {} good frames after {SMOKE_TIMEOUT:?} ({rendered} rendered, centre pixel {centre:?})",
                smoke.good_frames
            );
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ui.ctx().request_repaint();
    }
}

#[cfg(target_os = "linux")]
fn x11_window(frame: &eframe::Frame) -> Option<u32> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    match frame.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(h) => u32::try_from(h.window).ok(),
        RawWindowHandle::Xcb(h) => Some(h.window.get()),
        _ => None,
    }
}

#[cfg(not(target_os = "linux"))]
fn x11_window(_: &eframe::Frame) -> Option<u32> {
    None
}

impl eframe::App for SvrApp {
    /// Shortcut keys are taken out of the input before egui sees it (see
    /// `keybinds::take_commands`); the shortcuts window takes the next key when rebinding.
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if self.shortcuts.is_capturing() {
            self.shortcuts.capture(raw);
            return;
        }
        let kctx = KeyContext {
            viewer: self.tabs.viewer_shown(),
            draw_mode: self.tabs.draw_mode(),
        };
        let keys = keybinds::take_commands(ctx, &self.keymap, kctx, raw);
        self.pending_keys.extend(keys);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.handle_events();
        self.sessions.update(ui.ctx(), &mut self.tabs);
        self.students.update(ui.ctx());
        if matches!(self.player, Player::NotStarted) {
            self.start_player(ui, frame);
        }
        let new_frame = match &mut self.player {
            Player::Running(p) => p.update(),
            _ => false,
        };
        self.check_smoke_test(ui, new_frame);
        let viewer_commands = self.shortcuts(ui.ctx());
        self.dropped_files(ui.ctx());
        let chrome = self.chrome(ui.ctx());

        if chrome {
            egui::Panel::top("title").show(ui, |ui| {
                ui.horizontal(|ui| {
                    self.sessions.menu(ui, &mut self.tabs, &self.keymap);
                    self.settings_menu(ui);
                    self.help_menu(ui);
                    match &self.player {
                        Player::Running(p) => {
                            ui.separator();
                            ui.label(format!("video: {} frames rendered", p.frames_rendered()));
                        }
                        Player::Failed(e) => {
                            ui.separator();
                            ui.colored_label(ui.visuals().error_fg_color, e);
                        }
                        Player::NotStarted => {}
                    };
                    self.replay_buttons(ui);
                    if self.settings.is_none() && self.services.is_some() {
                        ui.label("loading settings…");
                    }
                    if let Some((done, total)) = self.library.progress {
                        ui.spinner();
                        ui.label(format!(
                            "Reading replays: {} of {}",
                            format_count(done as u64),
                            format_count(total as u64)
                        ));
                    }
                    if let Some(w) = &self.service_warning {
                        ui.colored_label(ui.visuals().warn_fg_color, w);
                    }
                });
            });
            let requests = egui::Panel::top("tabs")
                .show(ui, |ui| self.tabs.show_bar(ui, &self.keymap))
                .inner;
            for r in requests {
                self.sessions.tab_request(ui.ctx(), r);
            }
        } else {
            self.tabs.show_confirm(ui.ctx());
        }
        // After the keys and the tab bar, which can switch tabs: hidden tabs pause.
        self.tabs.update();
        self.take_over_window(ui.ctx());
        self.correct_damaged_entry();
        let in_viewer = self.tabs.viewer_shown();
        // The app's windows wait while only the viewer is shown.
        if chrome && let Some(settings) = &self.settings {
            let actions = self.setup.show(
                ui.ctx(),
                settings,
                &mut self.replay_dirs,
                self.dolphin.status(),
                &self.library,
                &self.keymap,
            );
            for action in actions {
                match action {
                    SetupAction::Settings(c) => {
                        if let Some(services) = &self.services {
                            services.send(Command::Settings(c));
                        }
                    }
                    SetupAction::Dolphin(c) => {
                        if let Some(services) = &self.services {
                            services.send(Command::Dolphin(c));
                        }
                    }
                    SetupAction::ChooseDisc => self.dolphin.choose_disc(ui.ctx()),
                    SetupAction::ChooseDolphin => self.dolphin.choose_dolphin(ui.ctx()),
                    SetupAction::OpenReplay(path) => self.tabs.open(ui.ctx(), path, None),
                }
            }
            for command in self.replay_dirs.show(ui.ctx(), settings) {
                if let Some(services) = &self.services {
                    services.send(Command::Settings(command));
                }
            }
            let tabs = if self.renders.open {
                self.tabs.replay_paths()
            } else {
                Vec::new()
            };
            for cmd in self.renders.show(ui.ctx(), Some(settings), &tabs) {
                if let Some(services) = &self.services {
                    services.send(Command::Dolphin(cmd));
                }
            }
            for action in self.dolphin.show(ui.ctx(), settings) {
                let Some(services) = &self.services else { break };
                match action {
                    DolphinAction::Send(c) => services.send(Command::Dolphin(c)),
                    DolphinAction::Save(s) => services.send(Command::Settings(SettingsCommand::Update(*s))),
                }
            }
        }
        if !in_viewer {
            egui::Panel::bottom("status").show(ui, |ui| {
                ui.horizontal(|ui| {
                    match self.browser.selected().and_then(|p| self.library.get(p)) {
                        Some(row) => ui
                            .label(row.status_line())
                            .on_hover_text(row.entry.path.display().to_string()),
                        None => ui.weak("Click a replay for its stats; double-click it (or press Enter) to watch it."),
                    };
                    let (_, damaged, unreadable) = self.library.counts();
                    let odd = [(damaged, "incomplete"), (unreadable, "unreadable")];
                    let odd: Vec<String> = odd
                        .into_iter()
                        .filter(|(n, _)| *n > 0)
                        .map(|(n, what)| format!("{} {what}", format_count(n as u64)))
                        .collect();
                    if !odd.is_empty() {
                        ui.separator();
                        ui.weak(odd.join(", ")).on_hover_text(
                            "Incomplete: the recording stops early (a crash, a disconnect, or a game still being played); it can be \
                             watched up to there. Unreadable: not a Slippi replay the app understands.",
                        );
                    }
                    if let Some(s) = &self.status {
                        ui.separator();
                        ui.label(s);
                    }
                });
            });
        }
        if let Player::Running(p) = &self.player
            && let Some(size) = p.video_size()
        {
            egui::Window::new("Video test")
                .default_size([480.0, 270.0])
                .show(ui.ctx(), |ui| {
                    let avail = ui.available_size();
                    let scale = (avail.x / size.x).min(avail.y / size.y).max(0.01);
                    let (rect, _) = ui.allocate_exact_size(size * scale, egui::Sense::hover());
                    p.paint(ui.painter(), rect);
                });
        }
        if !in_viewer {
            // Always there in the library, so the list doesn't move when a replay is selected.
            let row = self.browser.selected().and_then(|p| self.library.get(p));
            let mut open = None;
            if let Some(s) = &self.settings {
                self.details.set_prefs(Prefs::from_settings(s));
            }
            egui::Panel::right("details")
                .resizable(true)
                .default_size(360.0)
                .min_size(240.0)
                .show(ui, |ui| {
                    self.sessions.library_section(ui, &mut self.tabs);
                    ui.separator();
                    if self
                        .students
                        .section(ui, &self.library, &self.browser.filter.player)
                    {
                        self.report.close();
                    }
                    ui.separator();
                    open = self.details.show(ui, row);
                });
            if let Some(DetailsAction::Open { path, frame }) = open {
                self.tabs.open(ui.ctx(), path, Some(frame));
            }
        }
        if let Some(v) = self.tabs.active_tab_mut() {
            v.iso = self.settings.as_ref().and_then(|s| s.iso_path.clone());
            v.video_gl = self.video_gl.clone();
            if self.hq_video.is_none()
                && let Some(cmd) = self.renders.find(v.path())
                && let Some(services) = &self.services
            {
                services.send(Command::Dolphin(cmd));
            }
            v.hq_video = match &self.hq_video {
                Some(given) => Some(given.clone()),
                None => self
                    .renders
                    .video(v.path())
                    .map(|(p, info)| (p.to_path_buf(), info.clone())),
            };
            v.hq_state = self.renders.state(v.path()).cloned();
            if let Some(s) = &self.settings {
                v.event_prefs = EventPrefs::from_settings(s);
                v.sound = Sound::from_settings(s);
                v.prefs = Some(ViewerPrefs::from_settings(s));
            }
            v.show(ui, &self.keymap, &viewer_commands);
            if v.take_render_request() {
                let cmd = self.renders.request(self.settings.as_ref(), v.path());
                if let Some(services) = &self.services {
                    services.send(Command::Dolphin(cmd));
                }
            }
            if v.take_disc_request() {
                self.dolphin.open = true;
            }
            if let Some(prefs) = v.take_prefs_request()
                && let Some(settings) = &mut self.settings
            {
                prefs.store(settings);
                self.viewer_unsaved = true;
            }
            if let Some(sound) = v.take_sound_request()
                && let Some(settings) = &mut self.settings
            {
                sound.store(settings);
                self.viewer_unsaved = true;
            }
            if let Some((types, popups)) = v.take_default_events_request()
                && let Some(settings) = &mut self.settings
            {
                settings.default_event_types = Some(types);
                settings.default_popup_event_types = Some(popups);
                if let Some(services) = &self.services {
                    services.send(Command::Settings(SettingsCommand::Update(settings.clone())));
                }
            }
        } else {
            egui::CentralPanel::default().show(ui, |ui| {
                if self.report.is_open() {
                    if let Some(ReportAction::Open { path, frame }) = self.report.show(ui) {
                        self.tabs.open(ui.ctx(), path, Some(frame));
                    }
                    return;
                }
                if self.students.is_open() {
                    self.show_student(ui);
                    return;
                }
                for action in self.browser.show(ui, &self.library, self.settings.as_ref()) {
                    match action {
                        BrowserAction::Open(path) => self.tabs.open(ui.ctx(), path, None),
                        BrowserAction::SaveSettings(s) => {
                            if let Some(services) = &self.services {
                                services.send(Command::Settings(SettingsCommand::Update(*s)));
                            }
                        }
                        BrowserAction::EditFolders => self.replay_dirs.open = true,
                        BrowserAction::Report(job) => {
                            self.make_report(ui.ctx(), *job);
                        }
                        BrowserAction::NoReport(why) => self.report.refuse(why),
                    }
                }
            });
        }
        // After the layout: this pass's place, not the last one's.
        if self.tabs.active_tab().and_then(|v| v.view_rect) != self.takeover.view {
            // The take-over window was placed beside the old view.
            ui.ctx().request_repaint();
        }
        let spot = self.view_spot(ui.ctx(), frame);
        if let Some(cmd) = self.takeover.set_spot(spot)
            && let Some(services) = &self.services
        {
            services.send(Command::TakeOver(cmd));
        }
        self.show_shortcuts(ui.ctx());
        self.sessions.windows(ui.ctx(), &mut self.tabs);
        self.check_screenshot(ui);
        self.save_viewer(ui.ctx());
        self.check_video(ui.ctx());
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.sessions.on_exit(&self.tabs);
        self.students.on_exit();
        // mpv's render context must be freed while the GL context is still current.
        self.player = Player::NotStarted;
        self.tabs.release_video();
        if let Some(services) = self.services.take() {
            services.shutdown();
        }
    }
}

fn main() -> std::process::ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return std::process::ExitCode::from(2);
        }
    };
    let passed = Arc::new(AtomicBool::new(false));
    let smoke = args.smoke_test.then(|| SmokeTest {
        started: Instant::now(),
        passed: passed.clone(),
        good_frames: 0,
    });

    let screenshot_ok = Arc::new(AtomicBool::new(false));
    let screenshot = args.screenshot.clone().map(|path| ScreenshotJob {
        path,
        frame: args.frame,
        requested: false,
        started: Instant::now(),
        ok: screenshot_ok.clone(),
    });
    let wants_screenshot = screenshot.is_some();
    // Started for one job: no first-run setup window this time (8.2).
    let skip_setup =
        !args.replays.is_empty() || args.session.is_some() || args.video.is_some() || args.smoke_test;

    let hq_video = match &args.hq_video {
        Some(path) => match read_render_info(path) {
            Ok(info) => Some((path.clone(), info)),
            Err(e) => {
                eprintln!("{e}");
                return std::process::ExitCode::from(2);
            }
        },
        None => None,
    };
    let video_check_ok = Arc::new(AtomicBool::new(false));
    let video_check = args.video_check.then(|| VideoCheckJob {
        check: SyncCheck::default(),
        ok: video_check_ok.clone(),
    });

    let options = eframe::NativeOptions {
        // libmpv's render API needs OpenGL, so always use the glow renderer.
        renderer: eframe::Renderer::Glow,
        // the 3D view (6.6) needs a depth buffer
        depth_buffer: 24,
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_NAME)
            .with_app_id(APP_NAME)
            .with_inner_size([1280.0, 800.0]),
        ..Default::default()
    };
    let result = eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_fonts(app::fonts::fonts());
            let ctx = cc.egui_ctx.clone();
            let (services, service_warning) = match ServiceConfig::platform_default() {
                None => (
                    None,
                    Some("No home/config folder found; settings can't be stored.".to_string()),
                ),
                Some(config) => match Services::start(config, Arc::new(move || ctx.request_repaint())) {
                    Ok(s) => (Some(s), None),
                    Err(e) => (None, Some(format!("Couldn't start background services: {e}"))),
                },
            };
            if let Some(s) = &services {
                s.send(Command::Settings(SettingsCommand::Get));
            }
            let mut tabs = OpenTabs::default();
            let last = args.replays.len().saturating_sub(1);
            for (i, path) in args.replays.into_iter().enumerate() {
                tabs.open(&cc.egui_ctx, path, (i == last).then_some(args.frame).flatten());
                if args.three_d
                    && let Some(t) = tabs.active_tab_mut()
                {
                    t.set_view(SourceKind::ThreeD);
                }
                if args.hq_video.is_some()
                    && let Some(t) = tabs.active_tab_mut()
                {
                    t.set_view(SourceKind::Video);
                }
            }
            // The dev screenshot and video check never show (or touch) the real recovery file.
            let keep_files = !(wants_screenshot || video_check.is_some());
            let session_paths = keep_files.then(SessionPaths::platform_default).flatten();
            let mut sessions = Sessions::new(&cc.egui_ctx, session_paths);
            if let Some(path) = args.session {
                sessions.open(&cc.egui_ctx, &mut tabs, path);
            }
            let video_gl = match (&cc.gl, &cc.get_proc_address) {
                (Some(gl), Some(gpa)) => Some(VideoGl {
                    gl: gl.clone(),
                    gpa: gpa.clone(),
                }),
                _ => None,
            };
            Ok(Box::new(SvrApp {
                gpa: cc.get_proc_address.clone(),
                video_gl,
                hq_video,
                video_check,
                video: args.video,
                player: Player::NotStarted,
                smoke,
                services,
                settings: None,
                service_warning,
                replay_dirs: ReplayDirsWindow::default(),
                library: Library::default(),
                browser: Browser::default(),
                details: DetailsPanel::default(),
                report: ReportView::default(),
                // (nor do they touch the real students)
                students: StudentsView::new(
                    &cc.egui_ctx,
                    keep_files.then(StudentsView::platform_path).flatten(),
                ),
                status: None,
                tabs,
                sessions,
                screenshot,
                keymap: Keymap::defaults(),
                shortcuts: ShortcutsWindow::default(),
                help: HelpWindow::default(),
                cheat_sheet: false,
                pending_keys: Vec::new(),
                dolphin: DolphinWindow::default(),
                takeover: TakeOverWindow::default(),
                file_drop: FileDrop::default(),
                renders: Renders::default(),
                setup: SetupWindow::skipped(skip_setup),
                read_whole_asked: Default::default(),
                viewer_unsaved: false,
            }))
        }),
    );
    if let Err(e) = result {
        eprintln!("{APP_NAME}: {e}");
        return std::process::ExitCode::FAILURE;
    }
    if args.smoke_test && !passed.load(Ordering::SeqCst) {
        return std::process::ExitCode::FAILURE;
    }
    if wants_screenshot && !screenshot_ok.load(Ordering::SeqCst) {
        return std::process::ExitCode::FAILURE;
    }
    if args.video_check && !video_check_ok.load(Ordering::SeqCst) {
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

/// The sidecar of an HQ render (`<name>.json` next to `<name>.mp4`, as 6.2's cache writes it).
fn read_render_info(video: &Path) -> Result<svr_core::msg::RenderInfo, String> {
    let sidecar = video.with_extension("json");
    let text = std::fs::read_to_string(&sidecar)
        .map_err(|e| format!("--hq-video: can't read {}: {e}", sidecar.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("--hq-video: {}: {e}", sidecar.display()))
}

/// Save an image as binary PPM (no image-encoding dependency needed for a dev check).
fn write_ppm(path: &Path, image: &egui::ColorImage) -> std::io::Result<()> {
    let [w, h] = image.resolution();
    let mut out = format!("P6\n{w} {h}\n255\n").into_bytes();
    out.reserve(w * h * 3);
    for px in image.pixels() {
        out.extend_from_slice(&[px.r(), px.g(), px.b()]);
    }
    std::fs::write(path, out)
}
