//! slippi-vod-review: a desktop app for reviewing Slippi replays with students.
//!
//! Usage: `slippi-vod-review [--video <file>] [--smoke-test]`
//!
//! The main view is the replay library. `--video` plays a video file in a test window (the
//! libmpv path that HQ renders will use, 6.3). `--smoke-test` plays the video (by default the
//! test clip in `test/media/`) until 30 frames were rendered with real pixels, prints a
//! summary and exits with 0 (or 1 after a 15 s timeout). It checks the libmpv → GL → egui path.

// Unsafe code is only allowed in the libmpv glue module (viewer::sources::video::mpv_gl).
#![deny(unsafe_code)]

mod library;
mod services;
mod viewer;

use eframe::egui;
use library::Library;
use library::browser::{Browser, BrowserAction};
use library::settings::{ReplayDirsWindow, format_count};
use services::{ServiceConfig, Services};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use svr_core::msg::{Command, Event, SettingsCommand, SettingsEvent};
use svr_core::settings::Settings;
use viewer::sources::video::{GetProcAddress, VideoPlayer};

const APP_NAME: &str = "slippi-vod-review";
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
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        video: None,
        smoke_test: false,
    };
    let mut it = std::env::args_os().skip(1);
    while let Some(a) = it.next() {
        match a.to_str() {
            Some("--video") => args.video = Some(it.next().ok_or("--video needs a path")?.into()),
            Some("--smoke-test") => args.smoke_test = true,
            Some("-h" | "--help") => {
                println!("usage: {APP_NAME} [--video <file>] [--smoke-test]");
                std::process::exit(0);
            }
            _ => return Err(format!("unknown argument {a:?} (try --help)")),
        }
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

struct SvrApp {
    gpa: Option<GetProcAddress>,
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
    /// Short-lived message in the status bar.
    status: Option<String>,
}

impl SvrApp {
    fn handle_events(&mut self) {
        let Some(services) = &self.services else { return };
        for event in services.poll() {
            match event {
                Event::Settings(SettingsEvent::Loaded { settings, warnings }) => {
                    self.replay_dirs.on_loaded(&settings);
                    self.settings = Some(settings);
                    if let Some(w) = warnings.into_iter().next() {
                        self.service_warning = Some(w);
                    }
                }
                Event::Settings(SettingsEvent::SaveFailed(e)) => {
                    self.service_warning = Some(format!("Settings not saved: {e}"));
                }
                Event::Settings(SettingsEvent::ReplayDirChecked { dir, status }) => {
                    self.replay_dirs.on_checked(dir, status);
                }
                Event::Index(e) => {
                    if let Some(w) = self.library.apply(e) {
                        self.service_warning = Some(w);
                    }
                }
            }
        }
    }

    fn start_player(&mut self, ui: &egui::Ui, frame: &mut eframe::Frame) {
        let Some(path) = self.video.clone() else {
            return;
        };
        let Some(gpa) = self.gpa.clone() else {
            self.player = Player::Failed("no OpenGL loader from eframe".into());
            return;
        };
        let started = VideoPlayer::new(frame, gpa, ui.ctx().clone()).and_then(|p| {
            p.set_property("loop-file", "inf")?;
            p.set_property("mute", "yes")?;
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
            eprintln!(
                "smoke test failed: only {} good frames after {SMOKE_TIMEOUT:?}",
                smoke.good_frames
            );
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ui.ctx().request_repaint();
    }
}

impl eframe::App for SvrApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.handle_events();
        if matches!(self.player, Player::NotStarted) {
            self.start_player(ui, frame);
        }
        let new_frame = match &mut self.player {
            Player::Running(p) => p.update(),
            _ => false,
        };
        self.check_smoke_test(ui, new_frame);

        egui::Panel::top("title").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading(APP_NAME);
                ui.separator();
                match &self.player {
                    Player::Running(p) => {
                        ui.label(format!("video: {} frames rendered", p.frames_rendered()));
                        ui.separator();
                    }
                    Player::Failed(e) => {
                        ui.colored_label(ui.visuals().error_fg_color, e);
                        ui.separator();
                    }
                    Player::NotStarted => {}
                };
                match &self.settings {
                    Some(s) => {
                        let text = match (s.replay_dirs.len(), self.replay_dirs.total_replays(s)) {
                            (0, _) => "Add replay folders…".to_string(),
                            (n, Some(total)) => format!("{} replays in {n} folder(s)", format_count(total)),
                            (n, None) => format!("{n} replay folder(s)"),
                        };
                        if ui
                            .button(text)
                            .on_hover_text("Choose where replays are listed from")
                            .clicked()
                        {
                            self.replay_dirs.open = true;
                        }
                    }
                    None => {
                        ui.label("loading settings…");
                    }
                }
                ui.separator();
                let (replays, damaged, unreadable) = self.library.counts();
                let mut text = format!("library: {} replays", format_count(replays as u64));
                if damaged > 0 {
                    text += &format!(", {} incomplete", format_count(damaged as u64));
                }
                if unreadable > 0 {
                    text += &format!(", {} unreadable", format_count(unreadable as u64));
                }
                ui.label(text);
                if let Some((done, total)) = self.library.progress {
                    ui.spinner();
                    ui.label(format!(
                        "reading {} / {}",
                        format_count(done as u64),
                        format_count(total as u64)
                    ));
                }
                if let Some(w) = &self.service_warning {
                    ui.colored_label(ui.visuals().warn_fg_color, w);
                }
            });
        });
        if let Some(settings) = &self.settings {
            for command in self.replay_dirs.show(ui.ctx(), settings) {
                if let Some(services) = &self.services {
                    services.send(Command::Settings(command));
                }
            }
        }
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.horizontal(|ui| {
                match self.browser.selected().and_then(|p| self.library.get(p)) {
                    Some(row) => ui
                        .label(row.status_line())
                        .on_hover_text(row.entry.path.display().to_string()),
                    None => ui.weak("Click a replay to select it; double-click or Enter opens it."),
                };
                if let Some(s) = &self.status {
                    ui.separator();
                    ui.label(s);
                }
            });
        });
        if let Player::Running(p) = &self.player
            && let Some(size) = p.video_size()
        {
            egui::Window::new("Video test")
                .default_size([480.0, 270.0])
                .show(ui.ctx(), |ui| {
                    let image =
                        egui::Image::new((p.texture_id(), size)).fit_to_exact_size(ui.available_size());
                    ui.add(image.maintain_aspect_ratio(true));
                });
        }
        egui::CentralPanel::default().show(ui, |ui| {
            for action in self.browser.show(ui, &self.library, self.settings.as_ref()) {
                match action {
                    BrowserAction::Open(path) => {
                        let name = path
                            .file_name()
                            .map(|f| f.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        // Viewer tabs come with steps 2.3 / 2.6.
                        self.status = Some(format!("Opening {name}: the replay viewer isn't built yet"));
                    }
                    BrowserAction::SaveSettings(s) => {
                        if let Some(services) = &self.services {
                            services.send(Command::Settings(SettingsCommand::Update(s)));
                        }
                    }
                    BrowserAction::EditFolders => self.replay_dirs.open = true,
                }
            }
        });
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // mpv's render context must be freed while the GL context is still current.
        self.player = Player::NotStarted;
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

    let options = eframe::NativeOptions {
        // libmpv's render API needs OpenGL, so always use the glow renderer.
        renderer: eframe::Renderer::Glow,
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
            Ok(Box::new(SvrApp {
                gpa: cc.get_proc_address.clone(),
                video: args.video,
                player: Player::NotStarted,
                smoke,
                services,
                settings: None,
                service_warning,
                replay_dirs: ReplayDirsWindow::default(),
                library: Library::default(),
                browser: Browser::default(),
                status: None,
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
    std::process::ExitCode::SUCCESS
}
