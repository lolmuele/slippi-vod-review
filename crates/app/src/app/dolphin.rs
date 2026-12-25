//! The "Melee disc and Dolphin" window (plan step 6.1): which playback Dolphin and Melee ISO the app uses, found
//! from Slippi Launcher or chosen by the user, and the result of "Open in Dolphin".
//!
//! Everything slow runs in the Dolphin service (`svr_dolphin::run`); the window sends it
//! `DolphinCommand`s and shows the `DolphinEvent`s it answers with. Paths chosen here are saved
//! in the settings (`dolphin_path`, `iso_path`; `None` = Slippi Launcher's).

use crate::library::settings::background;
use crossbeam_channel::{Receiver, TryRecvError};
use eframe::egui::{self, RichText};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use svr_core::Frame;
use svr_core::consts::format_frame_time;
use svr_core::msg::{DolphinCommand, DolphinEvent, DolphinFound, DolphinStatus, IsoStatus, OpenProblem};
use svr_core::settings::Settings;

/// What the window asks the app to do.
#[derive(Clone, Debug, PartialEq)]
pub enum DolphinAction {
    Send(DolphinCommand),
    /// Save these settings (a path was chosen or reset).
    Save(Box<Settings>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pick {
    Dolphin,
    Iso,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Normal,
    Good,
    Warn,
    Error,
}

/// The window's title (messages elsewhere say "Settings > Melee disc and Dolphin").
const WINDOW: &str = "Melee disc and Dolphin";

/// What the disc is for.
pub const DISC_FOR: &str = "For the 3D view with the game's sounds, a more certain mistake analysis, and everything that \
     runs Dolphin. The app only reads it.";
/// What Dolphin is for.
pub const DOLPHIN_FOR: &str = "For HQ videos, \"Open in Dolphin\" and taking over a player. It comes with Slippi Launcher and \
     runs with a settings folder of its own, so your Dolphin settings stay as they are.";

/// How long the outcome of "Open in Dolphin" stays in the top bar.
const MESSAGE_FOR: Duration = Duration::from_secs(8);

#[derive(Default)]
pub struct DolphinWindow {
    pub open: bool,
    was_open: bool,
    status: Option<DolphinStatus>,
    /// The settings paths the last `Check` was sent for; a change sends a new one.
    checked_for: Option<(Option<PathBuf>, Option<PathBuf>)>,
    /// Why the window opened by itself (e.g. no ISO when "Open in Dolphin" was clicked).
    note: Option<String>,
    /// The outcome of the last "Open in Dolphin", shown next to the button.
    message: Option<(Tone, String)>,
    /// The message on screen, and since when.
    shown: (Option<(Tone, String)>, Option<Instant>),
    /// A replay waiting for an ISO to be chosen, opened once there is one.
    retry: Option<(PathBuf, Frame)>,
    picker: Option<(Pick, Receiver<Option<PathBuf>>)>,
}

/// The command that shows `replay` in Dolphin from `frame`, with the user's paths.
pub fn open_command(settings: Option<&Settings>, replay: &Path, frame: Frame) -> DolphinCommand {
    DolphinCommand::Open {
        replay: replay.to_path_buf(),
        frame,
        dolphin: settings.and_then(|s| s.dolphin_path.clone()),
        iso: settings.and_then(|s| s.iso_path.clone()),
    }
}

pub fn dolphin_text(found: &DolphinFound) -> (Tone, String) {
    match found {
        DolphinFound::Found { path, auto: true } => (
            Tone::Good,
            format!("Slippi Launcher's playback Dolphin: {}", path.display()),
        ),
        DolphinFound::Found { path, auto: false } => (Tone::Good, path.display().to_string()),
        DolphinFound::NotFound { searched } => {
            let place = match searched.first() {
                Some(dir) => format!(" in {}", dir.display()),
                None => String::new(),
            };
            (
                Tone::Warn,
                format!(
                    "Not found{place}. Install Slippi Launcher and watch any replay with it once: that downloads it. Or choose the program."
                ),
            )
        }
        DolphinFound::Invalid { path, reason } => (Tone::Error, format!("{}: {reason}", path.display())),
    }
}

pub fn iso_text(iso: &IsoStatus) -> (Tone, String) {
    match iso {
        IsoStatus::NotSet => (
            Tone::Warn,
            "Not chosen yet, and Slippi Launcher doesn't know one either.".into(),
        ),
        IsoStatus::Unreadable { path, reason } => (Tone::Error, format!("{}: {reason}", path.display())),
        IsoStatus::Wrong { path, found } => (
            Tone::Error,
            format!("{} isn't Melee NTSC 1.02 (it is {found}).", path.display()),
        ),
        IsoStatus::Ok { path, auto, vanilla } => {
            let from = if *auto { " (from Slippi Launcher)" } else { "" };
            match vanilla {
                Some(true) => (
                    Tone::Good,
                    format!("{}{from}: Melee NTSC 1.02, unmodified.", path.display()),
                ),
                Some(false) => (
                    Tone::Warn,
                    format!(
                        "{}{from}: Melee NTSC 1.02, but not the unmodified dump; replays may not play back correctly.",
                        path.display()
                    ),
                ),
                None => (Tone::Good, format!("{}{from}: Melee NTSC 1.02.", path.display())),
            }
        }
    }
}

impl DolphinWindow {
    /// An event from the Dolphin service. Returns a command to send (a retried open).
    pub fn on_event(&mut self, event: DolphinEvent, settings: Option<&Settings>) -> Option<DolphinCommand> {
        match event {
            DolphinEvent::Status(s) => {
                // An ISO became usable while an open waits for one: open now.
                let retry = match (&self.retry, &s.iso) {
                    (Some((replay, frame)), IsoStatus::Ok { .. })
                        if matches!(s.dolphin, DolphinFound::Found { .. }) =>
                    {
                        Some(open_command(settings, replay, *frame))
                    }
                    _ => None,
                };
                if retry.is_some() {
                    self.retry = None;
                    self.note = None;
                }
                self.status = Some(s);
                retry
            }
            DolphinEvent::Opened { frame, reused, .. } => {
                self.retry = None;
                let time = format_frame_time(frame);
                self.message = Some((
                    Tone::Normal,
                    if reused {
                        format!("Dolphin jumps to {time}")
                    } else {
                        format!("Starting Dolphin at {time}…")
                    },
                ));
                None
            }
            DolphinEvent::OpenFailed(problem) => {
                self.explain(&problem);
                match problem {
                    OpenProblem::NoDolphin(_) => {
                        self.message = Some((Tone::Error, "No playback Dolphin".into()));
                    }
                    OpenProblem::NoIso(_) => {
                        self.message = Some((Tone::Error, "No Melee disc".into()));
                    }
                    OpenProblem::Failed(e) => {
                        self.retry = None;
                        self.message = Some((Tone::Error, e));
                    }
                }
                None
            }
            // Renders have their own window (`app::render`).
            DolphinEvent::Render { .. }
            | DolphinEvent::RenderCache(_)
            | DolphinEvent::RenderLookup { .. } => None,
        }
    }

    /// Open the window if what's missing (Dolphin, the ISO) can be chosen there.
    pub fn explain(&mut self, problem: &OpenProblem) {
        self.note = Some(match problem {
            OpenProblem::NoDolphin(found) => {
                format!("This needs Slippi's playback Dolphin. {}", dolphin_text(found).1)
            }
            OpenProblem::NoIso(iso) => format!("This needs your Melee disc. {}", iso_text(iso).1),
            OpenProblem::Failed(_) => return,
        });
        self.open = true;
    }

    /// "Open in Dolphin" was clicked. If it fails for lack of an ISO, choosing one opens it.
    pub fn request_open(
        &mut self,
        settings: Option<&Settings>,
        replay: &Path,
        frame: Frame,
    ) -> DolphinCommand {
        self.retry = Some((replay.to_path_buf(), frame));
        self.message = Some((Tone::Normal, "Opening in Dolphin…".into()));
        open_command(settings, replay, frame)
    }

    pub fn show(&mut self, ctx: &egui::Context, settings: &Settings) -> Vec<DolphinAction> {
        let mut actions = Vec::new();
        self.poll_picker(settings, &mut actions);
        let closed = self.was_open && !self.open;
        self.was_open = self.open;
        if closed {
            // Given up: a disc chosen some other time doesn't open this replay.
            self.note = None;
            self.retry = None;
        }
        if !self.open {
            // Checking reads the ISO, so it only happens while the window is shown.
            self.checked_for = None;
            return actions;
        }
        let wanted = (settings.dolphin_path.clone(), settings.iso_path.clone());
        if self.checked_for.as_ref() != Some(&wanted) {
            actions.push(DolphinAction::Send(DolphinCommand::Check {
                dolphin: wanted.0.clone(),
                iso: wanted.1.clone(),
            }));
            self.checked_for = Some(wanted);
        }
        let mut open = self.open;
        crate::app::windows::centred(ctx, egui::Window::new(WINDOW))
            .collapsible(false)
            .open(&mut open)
            .default_width(560.0)
            .show(ctx, |ui| self.contents(ui, settings, &mut actions));
        self.open = open;
        actions
    }

    fn contents(&mut self, ui: &mut egui::Ui, settings: &Settings, actions: &mut Vec<DolphinAction>) {
        if let Some(note) = &self.note {
            ui.colored_label(ui.visuals().warn_fg_color, note);
            ui.separator();
        }
        let picking = self.picker.is_some();
        self.disc(ui, settings, picking, actions);
        ui.add_space(10.0);

        ui.horizontal(|ui| {
            ui.label(RichText::new("Slippi's playback Dolphin").strong());
            crate::app::help::button(ui, crate::app::help::Page::Dolphin);
        });
        ui.weak(DOLPHIN_FOR);
        match &self.status {
            Some(s) => tone_label(ui, dolphin_text(&s.dolphin)),
            None => {
                ui.weak("checking…");
            }
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!picking, egui::Button::new("Choose…"))
                .on_hover_text(
                    "Choose the program itself. Not needed when Slippi Launcher is installed the usual way.",
                )
                .clicked()
            {
                self.pick(ui.ctx(), Pick::Dolphin);
            }
            if settings.dolphin_path.is_some() && ui.button("Use Slippi Launcher's").clicked() {
                let mut s = settings.clone();
                s.dolphin_path = None;
                actions.push(DolphinAction::Save(Box::new(s)));
            }
        });
    }

    fn disc(
        &mut self,
        ui: &mut egui::Ui,
        settings: &Settings,
        picking: bool,
        actions: &mut Vec<DolphinAction>,
    ) {
        ui.label(RichText::new("Melee disc (ISO)").strong());
        ui.weak(DISC_FOR);
        match &self.status {
            Some(s) => {
                tone_label(ui, iso_text(&s.iso));
                if matches!(s.iso, IsoStatus::Ok { vanilla: None, .. }) {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.weak("checking that it is unmodified…");
                    });
                }
            }
            None => {
                ui.weak("checking…");
            }
        }
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!picking, egui::Button::new("Choose…"))
                .on_hover_text("Choose your copy of Super Smash Bros. Melee: the North American version 1.02, as an .iso file")
                .clicked()
            {
                self.pick(ui.ctx(), Pick::Iso);
            }
            if settings.iso_path.is_some() && ui.button("Use Slippi Launcher's").clicked() {
                let mut s = settings.clone();
                s.iso_path = None;
                actions.push(DolphinAction::Save(Box::new(s)));
            }
        });
    }

    /// Ask for the disc image with a file dialog (also from the first-run window).
    pub fn choose_disc(&mut self, ctx: &egui::Context) {
        if self.picker.is_none() {
            self.pick(ctx, Pick::Iso);
        }
    }

    /// Ask for the Dolphin program with a file dialog.
    pub fn choose_dolphin(&mut self, ctx: &egui::Context) {
        if self.picker.is_none() {
            self.pick(ctx, Pick::Dolphin);
        }
    }

    /// What came of the last "Open in Dolphin", for a while.
    pub fn message(&mut self, ctx: &egui::Context) -> Option<(Tone, String)> {
        if self.message != self.shown.0 {
            self.shown = (self.message.clone(), Some(Instant::now()));
        }
        let left = MESSAGE_FOR.saturating_sub(self.shown.1?.elapsed());
        if left.is_zero() {
            return None;
        }
        ctx.request_repaint_after(left);
        self.message.clone()
    }

    fn pick(&mut self, ctx: &egui::Context, what: Pick) {
        let job = move || {
            let dialog = rfd::FileDialog::new();
            let dialog = match what {
                Pick::Iso => dialog
                    .set_title("Melee NTSC 1.02 ISO")
                    .add_filter("GameCube disc image", &["iso", "gcm", "ciso", "gcz"]),
                Pick::Dolphin => dialog.set_title("Slippi playback Dolphin"),
            };
            dialog.pick_file()
        };
        self.picker = background(ctx, "dolphin-picker", job).map(|rx| (what, rx));
    }

    fn poll_picker(&mut self, settings: &Settings, actions: &mut Vec<DolphinAction>) {
        let Some((what, rx)) = &self.picker else { return };
        let picked = match rx.try_recv() {
            Ok(p) => p,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => None,
        };
        let what = *what;
        self.picker = None;
        if let Some(path) = picked {
            actions.push(DolphinAction::Save(Box::new(with_path(settings, what, path))));
        }
    }

    /// The last Dolphin and ISO check (also shown by the first-run setup, 8.2).
    pub fn status(&self) -> Option<&DolphinStatus> {
        self.status.as_ref()
    }
}

fn with_path(settings: &Settings, what: Pick, path: PathBuf) -> Settings {
    let mut s = settings.clone();
    match what {
        Pick::Dolphin => s.dolphin_path = Some(path),
        Pick::Iso => s.iso_path = Some(path),
    }
    s
}

pub fn tone_label(ui: &mut egui::Ui, (tone, text): (Tone, String)) {
    let color = match tone {
        Tone::Normal => ui.visuals().text_color(),
        Tone::Good => ui.visuals().text_color(),
        Tone::Warn => ui.visuals().warn_fg_color,
        Tone::Error => ui.visuals().error_fg_color,
    };
    // Wrapped even in a grid row, where labels don't wrap by default: a long path made the
    // window wider than the screen.
    ui.add(egui::Label::new(egui::RichText::new(text).color(color)).wrap());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One headless pass of the window (egui wants the texture updates taken before the output
    /// is dropped).
    fn show(ctx: &egui::Context, w: &mut DolphinWindow, s: &Settings) -> Vec<DolphinAction> {
        let mut actions = Vec::new();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| actions = w.show(ui.ctx(), s));
        out.textures_delta.clear();
        actions
    }

    fn found() -> DolphinFound {
        DolphinFound::Found {
            path: "/d/Slippi_Playback.AppImage".into(),
            auto: true,
        }
    }

    #[test]
    fn texts() {
        assert_eq!(dolphin_text(&found()).0, Tone::Good);
        let (tone, t) = dolphin_text(&DolphinFound::NotFound {
            searched: vec!["/c/Slippi Launcher/playback".into()],
        });
        assert_eq!(tone, Tone::Warn);
        assert!(t.contains("/c/Slippi Launcher/playback"), "{t}");
        let (tone, t) = iso_text(&IsoStatus::Wrong {
            path: "/m.iso".into(),
            found: "GALE01 revision 0".into(),
        });
        assert_eq!(tone, Tone::Error);
        assert_eq!(t, "/m.iso isn't Melee NTSC 1.02 (it is GALE01 revision 0).");
        let ok = |vanilla| IsoStatus::Ok {
            path: "/m.iso".into(),
            auto: true,
            vanilla,
        };
        assert_eq!(iso_text(&ok(Some(true))).0, Tone::Good);
        assert_eq!(iso_text(&ok(Some(false))).0, Tone::Warn);
        assert!(iso_text(&ok(None)).1.contains("(from Slippi Launcher)"));
    }

    #[test]
    fn a_missing_iso_opens_the_window_and_choosing_one_retries() {
        let mut w = DolphinWindow::default();
        let settings = Settings::default();
        let cmd = w.request_open(Some(&settings), Path::new("/r/a.slp"), 1234);
        assert!(matches!(
            cmd,
            DolphinCommand::Open {
                frame: 1234,
                iso: None,
                ..
            }
        ));
        assert!(!w.open);
        w.on_event(
            DolphinEvent::OpenFailed(OpenProblem::NoIso(IsoStatus::NotSet)),
            Some(&settings),
        );
        assert!(w.open);
        assert!(
            w.note
                .as_deref()
                .unwrap()
                .starts_with("This needs your Melee disc")
        );
        assert_eq!(w.message.as_ref().unwrap().0, Tone::Error);

        // The window asks the service to check, with the current settings.
        let ctx = egui::Context::default();
        let mut actions = show(&ctx, &mut w, &settings);
        assert_eq!(
            actions,
            vec![DolphinAction::Send(DolphinCommand::Check {
                dolphin: None,
                iso: None
            })]
        );
        // The user picks an ISO; the settings echo it back, the check finds it fine: open again.
        let mut chosen = settings.clone();
        chosen.iso_path = Some("/m.iso".into());
        actions = show(&ctx, &mut w, &chosen);
        assert!(matches!(
            &actions[..],
            [DolphinAction::Send(DolphinCommand::Check { iso: Some(_), .. })]
        ));
        let status = DolphinStatus {
            dolphin: found(),
            iso: IsoStatus::Ok {
                path: "/m.iso".into(),
                auto: false,
                vanilla: None,
            },
        };
        let retry = w.on_event(DolphinEvent::Status(status.clone()), Some(&chosen));
        assert_eq!(
            retry,
            Some(DolphinCommand::Open {
                replay: "/r/a.slp".into(),
                frame: 1234,
                dolphin: None,
                iso: Some("/m.iso".into()),
            })
        );
        assert_eq!(w.status(), Some(&status));
        assert!(w.note.is_none());
        // Only once.
        assert_eq!(w.on_event(DolphinEvent::Status(status), Some(&chosen)), None);

        w.on_event(
            DolphinEvent::Opened {
                replay: "/r/a.slp".into(),
                frame: 1234,
                reused: false,
            },
            Some(&chosen),
        );
        assert_eq!(w.message.as_ref().unwrap().1, "Starting Dolphin at 0:21.13…");
    }

    #[test]
    fn checks_only_while_open() {
        let mut w = DolphinWindow::default();
        let ctx = egui::Context::default();
        let s = Settings::default();
        let mut actions = show(&ctx, &mut w, &s);
        assert!(actions.is_empty());
        w.open = true;
        actions = show(&ctx, &mut w, &s);
        assert_eq!(actions.len(), 1);
        actions = show(&ctx, &mut w, &s);
        assert!(actions.is_empty(), "not again for the same settings");
    }
}
