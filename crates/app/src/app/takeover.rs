//! The "Take over" window (plan step 7.2): which player to take over at the frame on screen, what
//! the others do, how much earlier to start; then how the take-over is doing.
//!
//! `T` on a marker with a prepared take-over starts it without asking. The work is done by the
//! take-over service (`svr_takeover::run`).

use crate::viewer::sources::twod::paint::port_color;
use eframe::egui::{self, RichText};
use std::path::PathBuf;
use svr_core::Frame;
use svr_core::consts::format_frame_time;
use svr_core::msg::{OpenProblem, TakeOver, TakeOverCommand, TakeOverEvent, ViewSpot};
use svr_core::settings::Settings;
use svr_core::types::{After, Di, Reaction, TakeOverPoint, TakeOverRole, Tech};

/// The longest lead-in offered, in frames.
const MAX_LEAD_IN: u32 = 600;

/// The frame on screen, as far as a take-over cares.
#[derive(Clone, Debug, PartialEq)]
pub struct Here {
    pub replay: PathBuf,
    pub frame: Frame,
    pub players: Vec<PlayerHere>,
    /// What the marker on this frame has prepared.
    pub prepared: Option<TakeOverPoint>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlayerHere {
    pub port: u8,
    /// Character, and the player's name if known.
    pub name: String,
    /// A CPU reads no controller, so it can't be taken over.
    pub cpu: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TakeOverAction {
    Send(TakeOverCommand),
    /// Keep this on a marker at the frame on screen.
    Prepare(TakeOverPoint),
}

/// The choices in the window, kept for the next time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Choice {
    you: u8,
    /// What the players that aren't taken over do.
    others: [TakeOverRole; 4],
    lead_in: u32,
    reaction: Reaction,
}

impl Default for Choice {
    fn default() -> Self {
        Self {
            you: 0,
            others: [TakeOverRole::Replay; 4],
            lead_in: 60,
            reaction: Reaction::default(),
        }
    }
}

impl Choice {
    /// The choices for this replay's players; `None` if nobody can be taken over.
    fn fit(self, players: &[PlayerHere]) -> Option<Self> {
        let can = |port: u8| players.iter().any(|p| p.port == port && !p.cpu);
        let you = if can(self.you) {
            self.you
        } else {
            players.iter().find(|p| !p.cpu)?.port
        };
        Some(Self { you, ..self })
    }

    fn point(self, players: &[PlayerHere]) -> TakeOverPoint {
        let mut roles = [TakeOverRole::Replay; 4];
        for p in players {
            let port = usize::from(p.port);
            if let (Some(role), Some(other)) = (roles.get_mut(port), self.others.get(port)) {
                *role = match (p.port == self.you, p.cpu) {
                    (true, _) => TakeOverRole::You,
                    (false, false) => *other,
                    (false, true) => TakeOverRole::Replay,
                };
            }
        }
        TakeOverPoint {
            roles,
            lead_in: self.lead_in,
            reaction: self.reaction,
        }
    }
}

/// The port the person takes over (0 = P1).
fn taken_port(point: &TakeOverPoint) -> Option<u8> {
    (0..4).find(|p| point.roles[usize::from(*p)] == TakeOverRole::You)
}

/// "Take over P2": what `T` does on a marker with `point`.
pub fn summary(point: &TakeOverPoint) -> String {
    match taken_port(point) {
        Some(p) => format!("Take over P{}", p + 1),
        None => "Take over".into(),
    }
}

/// Key under which a control's rect is stored in egui's temp data, so tests can click it:
/// `"start"`, `"prepare"`, `"again"`, `"stop"`, `"you-<port>"`, `"replays-<port>"`,
/// `"reacts-<port>"`, `"free-<port>"`, and for a player that reacts `"di-<n>"`, `"tech-<n>"`,
/// `"recover"`, `"after-<n>"`.
pub fn control_id(what: &str) -> egui::Id {
    egui::Id::unique("take-over").with(what)
}

fn remember(ui: &egui::Ui, what: &str, r: &egui::Response) {
    ui.ctx().data_mut(|d| d.insert_temp(control_id(what), r.rect));
}

/// What a player that isn't taken over can do: the choice, its text and id, and what it means.
const OTHERS: [(TakeOverRole, &str, &str, &str); 3] = [
    (
        TakeOverRole::Replay,
        "keeps replaying",
        "replays",
        "Does what it did in the replay, whatever you do, until the replay ends",
    ),
    (
        TakeOverRole::Reacts,
        "reacts once hit",
        "reacts",
        "Replays until you hit or grab it. From then on it plays by itself, as chosen below.",
    ),
    (
        TakeOverRole::Free,
        "is free",
        "free",
        "A second controller plays it. Without one it stands still.",
    ),
];

type Choices<T> = [(T, &'static str, &'static str)];

const DI: &Choices<Di> = &[
    (Di::Random, "random", "Another direction for each hit, or none"),
    (Di::Away, "away", "The stick away from you"),
    (Di::Toward, "toward you", "The stick toward you"),
    (Di::None, "none", "The stick is let go"),
];

const TECH: &Choices<Tech> = &[
    (Tech::Random, "random", "In place, left, right, or missed"),
    (Tech::Always, "always", "In place, left or right"),
    (
        Tech::Never,
        "never",
        "Lies there a moment, then gets up in some direction",
    ),
];

const AFTER: &Choices<After> = &[
    (
        After::Escapes,
        "shields or jumps",
        "For a moment, as soon as it can act: if you hit it before that, the combo was real",
    ),
    (After::Fights, "fights back", "The game's CPU plays it (level 9)"),
    (After::Nothing, "waits", "Stands there until you hit it again"),
];

fn choose<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    id: &str,
    label: &str,
    value: &mut T,
    choices: &Choices<T>,
) {
    ui.label(label);
    ui.horizontal(|ui| {
        for (n, (choice, text, hover)) in choices.iter().enumerate() {
            let r = ui.selectable_value(value, *choice, *text).on_hover_text(*hover);
            remember(ui, &format!("{id}-{n}"), &r);
        }
    });
    ui.end_row();
}

fn reaction(ui: &mut egui::Ui, r: &mut Reaction) {
    ui.label("Once hit:");
    ui.indent(control_id("reaction"), |ui| {
        egui::Grid::new(control_id("reaction-grid"))
            .num_columns(2)
            .spacing([16.0, 4.0])
            .show(ui, |ui| {
                choose(ui, "di", "DI", &mut r.di, DI);
                choose(ui, "tech", "Techs", &mut r.tech, TECH);
                choose(ui, "after", "Then", &mut r.after, AFTER);
                ui.label("Off stage");
                let c = ui
                    .checkbox(&mut r.recover, "recovers")
                    .on_hover_text("The game's CPU brings it back (on the six tournament stages)");
                remember(ui, "recover", &c);
                ui.end_row();
            });
    });
}

enum State {
    Starting,
    Running { again: bool },
    Failed(String),
}

struct Status {
    state: State,
    /// What was started, once the service says so.
    setup: Option<TakeOver>,
    notes: Vec<String>,
}

#[derive(Default)]
pub struct TakeOverWindow {
    choice: Choice,
    picking: bool,
    status: Option<Status>,
    /// Where the view is, for Dolphin's window.
    spot: Option<ViewSpot>,
    /// The same in points, to stay out of its way.
    pub view: Option<egui::Rect>,
}

impl TakeOverWindow {
    /// `T` or the button: start what the marker here has prepared, else ask.
    pub fn request(&mut self, here: &Here, settings: Option<&Settings>) -> Option<TakeOverCommand> {
        match &here.prepared {
            Some(point) => Some(self.start(here, *point, settings)),
            None => {
                self.picking = true;
                None
            }
        }
    }

    /// Where the view is now (call every pass). Returns what to tell a take-over that runs.
    pub fn set_spot(&mut self, spot: Option<ViewSpot>) -> Option<TakeOverCommand> {
        let moved = spot.filter(|_| spot != self.spot);
        self.spot = spot;
        moved
            .filter(|_| self.status.is_some())
            .map(TakeOverCommand::Place)
    }

    /// Esc. Returns whether there was something to close.
    pub fn back(&mut self) -> bool {
        std::mem::take(&mut self.picking)
    }

    fn start(&mut self, here: &Here, point: TakeOverPoint, settings: Option<&Settings>) -> TakeOverCommand {
        self.picking = false;
        self.status = Some(Status {
            state: State::Starting,
            setup: None,
            notes: Vec::new(),
        });
        TakeOverCommand::Start {
            setup: TakeOver {
                replay: here.replay.clone(),
                frame: here.frame,
                lead_in: point.lead_in,
                reaction: point.reaction,
                roles: point.roles,
                controller: None,
            },
            dolphin: settings.and_then(|s| s.dolphin_path.clone()),
            iso: settings.and_then(|s| s.iso_path.clone()),
            spot: self.spot,
        }
    }

    pub fn on_event(&mut self, event: TakeOverEvent) {
        match event {
            TakeOverEvent::Starting { setup, notes } => {
                self.status = Some(Status {
                    state: State::Starting,
                    setup: Some(setup),
                    notes,
                });
            }
            TakeOverEvent::Running { again } => {
                if let Some(s) = &mut self.status {
                    s.state = State::Running { again };
                }
            }
            // Starting another one first closes the last: only its own end clears the window.
            TakeOverEvent::Ended => {
                if self.status.as_ref().is_some_and(|s| s.setup.is_some()) {
                    self.status = None;
                }
            }
            TakeOverEvent::Failed(problem) => {
                let why = match problem {
                    OpenProblem::NoDolphin(_) => {
                        "Slippi's playback Dolphin wasn't found (see Settings > Melee disc and Dolphin)."
                            .into()
                    }
                    OpenProblem::NoIso(_) => {
                        "There is no usable Melee disc (see Settings > Melee disc and Dolphin).".into()
                    }
                    OpenProblem::Failed(e) => e,
                };
                self.status = Some(Status {
                    state: State::Failed(why),
                    setup: None,
                    notes: Vec::new(),
                });
            }
        }
    }

    /// Draw the window. `here` is the frame on screen, if a replay is shown.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        settings: Option<&Settings>,
        here: Option<&Here>,
    ) -> Vec<TakeOverAction> {
        let mut actions = Vec::new();
        if self.picking {
            match here {
                Some(here) => self.picker(ctx, settings, here, &mut actions),
                None => self.picking = false,
            }
        } else if self.status.is_some() {
            self.progress(ctx, &mut actions);
        }
        actions
    }

    fn picker(
        &mut self,
        ctx: &egui::Context,
        settings: Option<&Settings>,
        here: &Here,
        actions: &mut Vec<TakeOverAction>,
    ) {
        let mut open = true;
        let mut start = false;
        let mut prepare = false;
        let choice = self.choice.fit(&here.players);
        // In the view's corner: the moment it is about stays visible.
        let corner = self.view.map_or(ctx.content_rect().min, |v| v.min);
        egui::Window::new("Take over")
            .id(control_id("picker"))
            .default_pos(corner + egui::vec2(16.0, 16.0))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(380.0)
            .show(ctx, |ui| {
                let Some(mut c) = choice else {
                    ui.label("There is no player to take over in this replay.");
                    return;
                };
                crate::app::help::button(ui, crate::app::help::TAKE_OVER);
                ui.label(format!(
                    "Play on from {} (frame {}) in Dolphin, with your controller.",
                    format_frame_time(here.frame),
                    here.frame
                ));
                ui.add_space(4.0);
                egui::Grid::new(control_id("players"))
                    .num_columns(2)
                    .spacing([16.0, 4.0])
                    .show(ui, |ui| {
                        for p in &here.players {
                            let text = RichText::new(format!("P{} {}", p.port + 1, p.name))
                                .color(port_color(p.port));
                            let r = ui.add_enabled(!p.cpu, egui::RadioButton::new(c.you == p.port, text));
                            remember(ui, &format!("you-{}", p.port), &r);
                            if r.clicked() {
                                c.you = p.port;
                            }
                            if c.you == p.port {
                                ui.label(RichText::new("you").strong());
                            } else if p.cpu {
                                ui.weak("CPU, keeps replaying");
                            } else if let Some(role) = c.others.get_mut(usize::from(p.port)) {
                                ui.horizontal(|ui| {
                                    for (value, text, id, hover) in OTHERS {
                                        let r = ui.selectable_value(role, value, text).on_hover_text(hover);
                                        remember(ui, &format!("{id}-{}", p.port), &r);
                                    }
                                });
                            }
                            ui.end_row();
                        }
                    });
                if c.point(&here.players).roles.contains(&TakeOverRole::Reacts) {
                    ui.add_space(4.0);
                    reaction(ui, &mut c.reaction);
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Start");
                    ui.add(
                        egui::DragValue::new(&mut c.lead_in)
                            .range(0..=MAX_LEAD_IN)
                            .suffix(" frames"),
                    );
                    ui.label(format!(
                        "earlier ({:.1} s to get ready)",
                        f64::from(c.lead_in) / 60.0
                    ));
                });
                ui.add_space(4.0);
                ui.weak("Plug your controller in first. With a GameCube adapter, close Slippi Dolphin too.");
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let r = ui.button("Take over (Enter)");
                    remember(ui, "start", &r);
                    start = r.clicked()
                        || !ui.ctx().text_edit_focused()
                            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
                    let r = ui
                        .button("Save on a marker")
                        .on_hover_text("Then T starts it at once when you are on the marker");
                    remember(ui, "prepare", &r);
                    prepare = r.clicked();
                });
                self.choice = c;
            });
        self.picking &= open;
        let Some(choice) = self.choice.fit(&here.players) else {
            return;
        };
        let point = choice.point(&here.players);
        if start {
            actions.push(TakeOverAction::Send(self.start(here, point, settings)));
        } else if prepare {
            self.picking = false;
            actions.push(TakeOverAction::Prepare(point));
        }
    }

    fn progress(&mut self, ctx: &egui::Context, actions: &mut Vec<TakeOverAction>) {
        let Some(status) = &self.status else { return };
        let failed = matches!(status.state, State::Failed(_));
        let mut open = true;
        // The room beside the view, less the window's distance from the edge.
        let beside = self
            .view
            .map_or(0.0, |v| ctx.content_rect().right() - v.right() - 8.0);
        let width = if beside < 160.0 { 300.0 } else { beside.min(400.0) };
        let mut window = egui::Window::new("Take over")
            .id(control_id("progress"))
            .default_width(width)
            .min_width(width)
            .max_width(width)
            .collapsible(true)
            .resizable(false)
            // Beside the view, which Dolphin covers.
            .anchor(egui::Align2::RIGHT_TOP, [-8.0, 64.0]);
        if failed {
            window = window.open(&mut open);
        }
        window.show(ctx, |ui| {
            match &status.state {
                State::Failed(e) => {
                    ui.add(egui::Label::new(RichText::new(e).color(ui.visuals().error_fg_color)).wrap());
                    return;
                }
                State::Starting => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        let text = "Dolphin is starting and running up to the moment (5 to 30 seconds).";
                        ui.add(egui::Label::new(text).wrap());
                    });
                }
                State::Running { again } => {
                    if let Some(s) = &status.setup {
                        let port = (1..).zip(s.roles).find(|(_, r)| *r == TakeOverRole::You);
                        if let Some((port, _)) = port {
                            let from = format_frame_time(s.frame);
                            ui.label(RichText::new(format!("P{port} is yours from {from}.")).strong());
                        }
                    }
                    if !again {
                        ui.label("The start couldn't be saved: press F2 in Dolphin before F1.");
                    }
                }
            }
            for note in &status.notes {
                ui.add(egui::Label::new(format!("• {note}")).wrap());
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let can = matches!(status.state, State::Running { again: true });
                let r = ui.add_enabled(can, egui::Button::new("Again"));
                remember(ui, "again", &r);
                if r.on_hover_text("Go back to the start of the take-over (F1 in Dolphin)")
                    .clicked()
                {
                    actions.push(TakeOverAction::Send(TakeOverCommand::Again));
                }
                let r = ui.button("Close Dolphin");
                remember(ui, "stop", &r);
                if r.clicked() {
                    actions.push(TakeOverAction::Send(TakeOverCommand::Stop));
                }
            });
        });
        if !open {
            self.status = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use TakeOverRole::{Free, Reacts, Replay, You};
    use egui::{Event, PointerButton};

    fn here(players: &[(u8, bool)]) -> Here {
        Here {
            replay: "/r/a.slp".into(),
            frame: 1234,
            players: players
                .iter()
                .map(|&(port, cpu)| PlayerHere {
                    port,
                    name: "Fox".into(),
                    cpu,
                })
                .collect(),
            prepared: None,
        }
    }

    struct App {
        ctx: egui::Context,
        window: TakeOverWindow,
        here: Here,
    }

    impl App {
        fn new(here: Here) -> Self {
            Self {
                ctx: egui::Context::default(),
                window: TakeOverWindow::default(),
                here,
            }
        }

        fn frame(&mut self, events: Vec<Event>) -> Vec<TakeOverAction> {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 700.0),
                )),
                events,
                ..Default::default()
            };
            let mut actions = Vec::new();
            let mut out = self.ctx.run_ui(input, |ui| {
                actions = self.window.show(ui.ctx(), None, Some(&self.here));
            });
            out.textures_delta.clear();
            actions
        }

        fn click(&mut self, what: &str) -> Vec<TakeOverAction> {
            // A window takes a few passes to settle in place.
            for _ in 0..3 {
                self.frame(Vec::new());
            }
            let rect: egui::Rect = self
                .ctx
                .data(|d| d.get_temp(control_id(what)))
                .unwrap_or_else(|| panic!("no {what}"));
            let pos = rect.center();
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            };
            self.frame(vec![Event::PointerMoved(pos)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)])
        }
    }

    fn started(actions: &[TakeOverAction]) -> &TakeOver {
        match actions {
            [TakeOverAction::Send(TakeOverCommand::Start { setup, .. })] => setup,
            other => panic!("not a start: {other:?}"),
        }
    }

    #[test]
    fn picking_a_player_and_starting() {
        let mut app = App::new(here(&[(0, false), (1, false)]));
        assert!(app.frame(Vec::new()).is_empty());
        assert_eq!(app.window.request(&app.here, None), None);
        assert!(app.click("you-1").is_empty());
        assert!(app.click("free-0").is_empty());
        let actions = app.click("start");
        let setup = started(&actions);
        assert_eq!(setup.roles, [Free, You, Replay, Replay]);
        assert_eq!((setup.frame, setup.lead_in), (1234, 60));
        assert!(!app.window.back(), "the picker is closed");
        // The choices stay for the next time.
        app.window.request(&app.here, None);
        let enter = Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default(),
        };
        app.frame(Vec::new());
        assert_eq!(
            started(&app.frame(vec![enter])).roles,
            [Free, You, Replay, Replay]
        );
    }

    #[test]
    fn choices_fit_the_replay() {
        let c = Choice {
            you: 1,
            others: [Free, Replay, Free, Reacts],
            lead_in: 30,
            reaction: Reaction::default(),
        };
        let point = |players: &[(u8, bool)]| {
            let players = here(players).players;
            c.fit(&players).map(|c| c.point(&players).roles)
        };
        assert_eq!(
            point(&[(0, false), (1, false)]),
            Some([Free, You, Replay, Replay])
        );
        assert_eq!(
            point(&[(2, false), (3, false)]),
            Some([Replay, Replay, You, Reacts])
        );
        assert_eq!(
            point(&[(0, true), (3, false)]),
            Some([Replay, Replay, Replay, You])
        );
        assert_eq!(point(&[(0, true), (2, true)]), None);
        let p = c.point(&here(&[(0, false), (1, false)]).players);
        assert_eq!(summary(&p), "Take over P2");
    }

    #[test]
    fn a_prepared_marker_starts_at_once() {
        let mut app = App::new(here(&[(0, false), (1, false)]));
        app.window.request(&app.here, None);
        let actions = app.click("prepare");
        let [TakeOverAction::Prepare(point)] = actions[..] else {
            panic!("{actions:?}");
        };
        assert!(!app.window.back());
        app.here.prepared = Some(point);
        let cmd = app.window.request(&app.here, None).unwrap();
        assert_eq!(started(&[TakeOverAction::Send(cmd)]).roles, point.roles);
    }

    #[test]
    fn a_player_that_reacts_and_how() {
        let mut app = App::new(here(&[(0, false), (1, false)]));
        app.window.request(&app.here, None);
        assert!(app.click("reacts-1").is_empty());
        for control in ["di-1", "tech-2", "after-1", "recover"] {
            assert!(app.click(control).is_empty());
        }
        let want = Reaction {
            di: Di::Away,
            tech: Tech::Never,
            recover: false,
            after: After::Fights,
        };
        let actions = app.click("prepare");
        let [TakeOverAction::Prepare(point)] = actions[..] else {
            panic!("{actions:?}");
        };
        assert_eq!(
            (point.roles, point.reaction),
            ([You, Reacts, Replay, Replay], want)
        );
        // And from the marker it starts the same way.
        app.here.prepared = Some(point);
        let cmd = app.window.request(&app.here, None).unwrap();
        let actions = [TakeOverAction::Send(cmd)];
        let setup = started(&actions);
        assert_eq!((setup.roles, setup.reaction), (point.roles, want));
    }

    #[test]
    fn a_moved_view_is_reported_while_it_runs() {
        let mut app = App::new(here(&[(0, false), (1, false)]));
        let spot = |y| ViewSpot {
            x11_window: Some(7),
            offset: [0, y],
            size: [900, 600],
            screen: None,
        };
        assert_eq!(app.window.set_spot(Some(spot(40))), None, "nothing runs");
        app.window.request(&app.here, None);
        let actions = app.click("start");
        assert!(matches!(
            actions[..],
            [TakeOverAction::Send(TakeOverCommand::Start { spot: Some(s), .. })] if s == spot(40)
        ));
        assert_eq!(app.window.set_spot(Some(spot(40))), None);
        assert_eq!(app.window.set_spot(None), None, "the library is shown");
        assert_eq!(
            app.window.set_spot(Some(spot(80))),
            Some(TakeOverCommand::Place(spot(80)))
        );
    }

    #[test]
    fn progress_and_problems() {
        let mut app = App::new(here(&[(0, false), (1, false)]));
        app.here.prepared = Some(TakeOverPoint {
            roles: [You, Replay, Replay, Replay],
            lead_in: 60,
            reaction: Reaction::default(),
        });
        let Some(TakeOverCommand::Start { setup, .. }) = app.window.request(&app.here, None) else {
            panic!("no start");
        };
        // The end of a take-over that ran before this one.
        app.window.on_event(TakeOverEvent::Ended);
        assert!(app.window.status.is_some());
        app.window.on_event(TakeOverEvent::Starting {
            setup,
            notes: vec!["a note".into()],
        });
        assert!(app.click("again").is_empty(), "not running yet");
        app.window.on_event(TakeOverEvent::Running { again: true });
        let send = |c| vec![TakeOverAction::Send(c)];
        assert_eq!(app.click("again"), send(TakeOverCommand::Again));
        assert_eq!(app.click("stop"), send(TakeOverCommand::Stop));
        app.window.on_event(TakeOverEvent::Ended);
        assert!(app.window.status.is_none());
        app.window
            .on_event(TakeOverEvent::Failed(OpenProblem::Failed("why".into())));
        assert!(app.frame(Vec::new()).is_empty());
        assert!(matches!(&app.window.status, Some(Status { state: State::Failed(e), .. }) if e == "why"));
    }
}
