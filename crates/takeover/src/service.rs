//! The take-over service thread: answers [`TakeOverCommand`]s with [`TakeOverEvent`]s.

use crate::code::{self, Plan};
use crate::remote::{self, Button, Remote};
use crate::setup::{self, Sources};
use crossbeam_channel::{Receiver, Sender, after, never, select, unbounded};
use peppi::game::PlayerType;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Child;
use std::time::Duration;
use svr_core::Frame;
use svr_core::consts::FIRST_FRAME;
use svr_core::msg::{
    DolphinFound, OpenProblem, TakeOver, TakeOverCommand, TakeOverEvent, TakeOverRole, ViewSpot,
};
use svr_dolphin::DolphinConfig;
use svr_dolphin::comm::CommFile;
use svr_dolphin::launch::{self, LaunchSpec};
use svr_dolphin::locate;
use svr_dolphin::render::cout::{self, CoutLine};
use svr_dolphin::service::{check_iso, resolve_dolphin};
use svr_dolphin::userdir::UserDir;

/// How long Dolphin gets to close before it is killed.
const STOP_LIMIT: Duration = Duration::from_secs(4);
/// How often Dolphin's window is moved to where the view is.
const FOLLOW_EVERY: Duration = Duration::from_millis(30);
const SLIPPI_CODES: &str = "GALE01r2.ini";

#[derive(Clone, Debug)]
pub struct TakeOverConfig {
    /// Where Dolphin, the ISO and our files are.
    pub dolphin: DolphinConfig,
    /// Save every take-over as a replay in this folder (from the start of the game).
    pub record_to: Option<PathBuf>,
}

/// What Dolphin's output says.
enum Output {
    /// The lead-in is on screen.
    Shown,
    Closed,
}

struct Running {
    child: Child,
    remote: Option<Remote>,
    output: Receiver<Output>,
    shown: bool,
    #[cfg(target_os = "linux")]
    window: Option<crate::window::Placer>,
}

/// The players in a replay by port, and its last frame.
struct Game {
    players: [Option<PlayerType>; 4],
    last: Frame,
    stage: u16,
}

/// |x| of the ledges, where both are at the same distance. (Out there a player that reacts recovers.)
fn edge(stage: u16) -> Option<f32> {
    Some(match stage {
        2 => 63.35,
        3 => 87.75,
        8 => 56.0,
        28 => 77.27,
        31 => 68.4,
        32 => 85.57,
        _ => return None,
    })
}

fn read_game(replay: &Path) -> Result<Game, String> {
    let overview =
        svr_replay::read_overview(replay).map_err(|e| format!("couldn't read {}: {e}", replay.display()))?;
    let mut players = [None; 4];
    for p in &overview.summary.start.players {
        if let Some(slot) = players.get_mut(p.port as usize) {
            *slot = Some(p.r#type);
        }
    }
    let last = overview.last_frame.ok_or("the replay has no frames")?;
    let stage = overview.summary.start.stage;
    Ok(Game { players, last, stage })
}

/// The take-over in Dolphin's terms, and the first frame to show; or why it can't be done.
fn plan(setup: &TakeOver, game: &Game) -> Result<(Plan, Frame), String> {
    let mut roles = setup.roles;
    for (role, player) in roles.iter_mut().zip(game.players) {
        let reads_nothing = player != Some(PlayerType::Human) && *role == TakeOverRole::Reacts;
        if player.is_none() || reads_nothing {
            *role = TakeOverRole::Replay;
        }
    }
    let mut yours = (0..4).filter(|i| roles[*i] == TakeOverRole::You);
    let port = yours
        .next()
        .ok_or("nobody plays on the port to take over in this replay")?;
    if yours.next().is_some() {
        return Err("only one player can be taken over by the first controller".into());
    }
    if game.players[port] != Some(PlayerType::Human) {
        return Err(format!(
            "P{} is a CPU player, which reads no controller",
            port + 1
        ));
    }
    let frame = setup.frame.clamp(FIRST_FRAME + 1, game.last.max(FIRST_FRAME + 1));
    let lead_in = Frame::try_from(setup.lead_in).unwrap_or(Frame::MAX);
    let start = frame.saturating_sub(lead_in).max(FIRST_FRAME);
    let plan = Plan {
        frame,
        last: game.last,
        roles,
        controller: setup.controller,
        reaction: setup.reaction,
        edge: edge(game.stage),
    };
    Ok((plan, start))
}

/// Slippi's playback codes, from the `Sys` folder next to Dolphin (or of the Launcher's Dolphin).
fn slippi_codes(dolphin: &Path, config_dir: Option<&Path>) -> Result<String, String> {
    let next_to_it = dolphin.parent().map(Path::to_path_buf);
    let launchers = config_dir.map(locate::launcher_playback_dir);
    let file = [next_to_it, launchers]
        .into_iter()
        .flatten()
        .map(|d| d.join("Sys").join("GameSettings").join(SLIPPI_CODES))
        .find(|p| p.is_file())
        .ok_or_else(|| {
            format!(
                "there is no Sys/GameSettings/{SLIPPI_CODES} next to {}. A take-over needs Slippi Launcher's \
                 playback Dolphin.",
                dolphin.display()
            )
        })?;
    std::fs::read(&file)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .map_err(|e| format!("couldn't read {}: {e}", file.display()))
}

/// Read Dolphin's output to its end (it stops when nobody reads it), reporting what matters.
fn watch(out: impl Read, start: Frame, tx: &Sender<Output>) {
    let mut shown = false;
    for line in BufReader::new(out).split(b'\n') {
        let Ok(line) = line else { break };
        if !shown && matches!(cout::parse(&line), CoutLine::CurrentFrame(f) if f >= start) {
            shown = true;
            let _ = tx.send(Output::Shown);
        }
    }
    let _ = tx.send(Output::Closed);
}

struct Service<'a> {
    config: TakeOverConfig,
    emit: &'a dyn Fn(TakeOverEvent),
    running: Option<Running>,
}

impl Service<'_> {
    fn dir(&self) -> PathBuf {
        self.config.dolphin.data_dir.join("takeover")
    }

    fn start(&mut self, setup: TakeOver, dolphin: Option<&Path>, iso: Option<&Path>, spot: Option<ViewSpot>) {
        self.stop();
        if let Err(problem) = self.try_start(setup, dolphin, iso, spot) {
            (self.emit)(TakeOverEvent::Failed(problem));
        }
    }

    fn try_start(
        &mut self,
        setup: TakeOver,
        dolphin: Option<&Path>,
        iso: Option<&Path>,
        spot: Option<ViewSpot>,
    ) -> Result<(), OpenProblem> {
        let failed = OpenProblem::Failed;
        let config_dir = self.config.dolphin.config_dir.as_deref();
        let found = resolve_dolphin(dolphin, config_dir);
        let DolphinFound::Found { path: dolphin, .. } = found else {
            return Err(OpenProblem::NoDolphin(found));
        };
        let status = check_iso(iso, self.config.dolphin.launcher_settings.as_deref());
        let Some(iso) = status.usable_path().cloned() else {
            return Err(OpenProblem::NoIso(status));
        };
        let game = read_game(&setup.replay).map_err(failed)?;
        let (plan, start) = plan(&setup, &game).map_err(failed)?;
        let codes = slippi_codes(&dolphin, config_dir).map_err(failed)?;
        let settings = code::game_settings(&codes, &plan).ok_or_else(|| {
            failed(
                "this playback Dolphin has other Slippi codes than the ones known here, so a take-over isn't \
                 possible with it. Updating Slippi Launcher or this app may help."
                    .into(),
            )
        })?;

        let user = UserDir::new(self.dir().join("user"));
        let from = Sources {
            playback: config_dir.map(locate::launcher_playback_user_dir),
            netplay: config_dir.map(locate::launcher_netplay_user_dir),
        };
        let record_to = self.config.record_to.as_deref();
        let mut controls = setup::prepare(&user, &from, &settings, remote::DEVICE, record_to, spot.as_ref())
            .map_err(|e| failed(format!("couldn't set up {}: {e}", user.root.display())))?;
        // Without the pipe the take-over still works, only going back needs F2 first.
        let remote = Remote::new(&user.root).ok();
        let comm = self.dir().join("comm.json");
        CommFile::normal(&setup.replay, Some(start), None)
            .write(&comm)
            .map_err(|e| failed(format!("couldn't write {}: {e}", comm.display())))?;
        let spec = LaunchSpec {
            dolphin,
            user_dir: user.root,
            iso,
            comm,
            dump: None,
            cout: true,
            env: Vec::new(),
        };
        let mut child = spec
            .spawn()
            .map_err(|e| failed(format!("couldn't start {}: {e}", spec.dolphin.display())))?;
        let (tx, output) = unbounded();
        let reading = child.stdout.take().map(|out| {
            std::thread::Builder::new()
                .name("svc-takeover-cout".into())
                .spawn(move || watch(out, start, &tx))
        });
        if !matches!(reading, Some(Ok(_))) {
            launch::stop(&mut child, STOP_LIMIT);
            return Err(failed("couldn't read Dolphin's output".into()));
        }
        #[cfg(target_os = "linux")]
        let window = spot.and_then(|s| crate::window::Placer::new(child.id(), s));
        #[cfg(not(target_os = "linux"))]
        let window: Option<()> = None;
        controls.borderless = window.is_some();
        self.running = Some(Running {
            #[cfg(target_os = "linux")]
            window,
            child,
            remote,
            output,
            shown: false,
        });
        let setup = TakeOver {
            frame: plan.frame,
            ..setup
        };
        (self.emit)(TakeOverEvent::Starting {
            setup,
            notes: controls.notes(),
        });
        Ok(())
    }

    fn output(&mut self, output: Output) {
        let Some(running) = &mut self.running else {
            return;
        };
        match output {
            Output::Shown => {
                running.shown = true;
                let press = |r: &mut Remote| r.press(Button::Save).is_ok();
                let again = running.remote.as_mut().is_some_and(press);
                (self.emit)(TakeOverEvent::Running { again });
            }
            Output::Closed => {
                let shown = running.shown;
                self.close();
                (self.emit)(if shown {
                    TakeOverEvent::Ended
                } else {
                    TakeOverEvent::Failed(OpenProblem::Failed(
                        "Dolphin closed before it reached the take-over".into(),
                    ))
                });
            }
        }
    }

    /// Keep Dolphin's window on the view.
    #[cfg(target_os = "linux")]
    fn place(&mut self, spot: Option<ViewSpot>) {
        let Some(window) = self.running.as_mut().and_then(|r| r.window.as_mut()) else {
            return;
        };
        if let Some(spot) = spot {
            window.set_spot(spot);
        }
        if window.step() {
            self.stop();
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn place(&mut self, _spot: Option<ViewSpot>) {}

    fn again(&mut self) {
        if let Some(running) = &mut self.running
            && running.shown
            && let Some(remote) = &mut running.remote
        {
            let _ = remote.press(Button::Load);
        }
    }

    fn close(&mut self) -> bool {
        match self.running.take() {
            Some(mut running) => {
                launch::stop(&mut running.child, STOP_LIMIT);
                true
            }
            None => false,
        }
    }

    fn stop(&mut self) {
        if self.close() {
            (self.emit)(TakeOverEvent::Ended);
        }
    }
}

/// Run the service until the command channel closes, which also closes its Dolphin.
pub fn run(config: TakeOverConfig, commands: Receiver<TakeOverCommand>, emit: &dyn Fn(TakeOverEvent)) {
    let mut service = Service {
        config,
        emit,
        running: None,
    };
    loop {
        let output = service.running.as_ref().map_or_else(never, |r| r.output.clone());
        let tick = if service.running.is_some() {
            after(FOLLOW_EVERY)
        } else {
            never()
        };
        select! {
            recv(commands) -> cmd => match cmd {
                Ok(TakeOverCommand::Start { setup, dolphin, iso, spot }) => {
                    service.start(setup, dolphin.as_deref(), iso.as_deref(), spot);
                }
                Ok(TakeOverCommand::Place(spot)) => service.place(Some(spot)),
                Ok(TakeOverCommand::Again) => service.again(),
                Ok(TakeOverCommand::Stop) => service.stop(),
                Err(_) => break,
            },
            recv(output) -> out => service.output(out.unwrap_or(Output::Closed)),
            recv(tick) -> _ => service.place(None),
        }
    }
    service.close();
}

#[cfg(test)]
mod tests {
    use super::*;
    use TakeOverRole::{Free, Replay, You};

    fn setup(frame: Frame, lead_in: u32, roles: [TakeOverRole; 4]) -> TakeOver {
        TakeOver {
            replay: "game.slp".into(),
            frame,
            lead_in,
            roles,
            controller: None,
            reaction: Default::default(),
        }
    }

    const HUMAN: Option<PlayerType> = Some(PlayerType::Human);

    #[test]
    fn frames_are_kept_inside_the_replay() {
        let game = Game {
            players: [HUMAN, HUMAN, None, None],
            last: 1000,
            stage: 32,
        };
        let frames = |frame, lead_in| {
            let (p, start) = plan(&setup(frame, lead_in, [You, Replay, Replay, Replay]), &game).unwrap();
            (start, p.frame, p.last)
        };
        assert_eq!(frames(600, 60), (540, 600, 1000));
        assert_eq!(frames(600, 0), (600, 600, 1000));
        assert_eq!(frames(-100, 60), (-123, -100, 1000));
        assert_eq!(frames(-500, 60), (-123, -122, 1000));
        assert_eq!(frames(2000, 60), (940, 1000, 1000));
        assert_eq!(frames(600, u32::MAX), (-123, 600, 1000));
    }

    #[test]
    fn who_can_be_taken_over() {
        let game = Game {
            players: [HUMAN, None, Some(PlayerType::Cpu), None],
            last: 1000,
            stage: 32,
        };
        let roles = |roles| plan(&setup(0, 0, roles), &game).map(|(p, _)| p.roles);
        assert_eq!(roles([You, Free, Free, Replay]), Ok([You, Replay, Free, Replay]));
        assert!(roles([Replay, You, Free, Replay]).is_err(), "nobody there");
        assert!(roles([Replay, Replay, You, Replay]).is_err(), "a CPU");
        assert!(roles([Replay; 4]).is_err());
        let two = Game {
            players: [HUMAN; 4],
            last: 1000,
            stage: 32,
        };
        assert!(plan(&setup(0, 0, [You, You, Replay, Replay]), &two).is_err());
    }

    #[cfg(target_os = "linux")]
    mod with_a_fake_dolphin {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        const CODES: &str = "C216D298 00000002\n806DAFC0 38000001\n881F0008 00000000\n\
            C206B0DC 00000002\n832DAFC0 8879072F\n881F2219 00000000\n";

        fn replay() -> PathBuf {
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures/lras-fod-fox-puff-v3.19.0.slp")
        }

        /// Dolphin, its codes and an ISO. The Dolphin shows the frames around 1240 and notes what
        /// comes in on its pipe, until it is interrupted (or at once, with `quits`).
        fn install(dir: &Path, quits: bool) -> PathBuf {
            let playback = dir.join("config/Slippi Launcher/playback");
            std::fs::create_dir_all(playback.join("Sys/GameSettings")).unwrap();
            std::fs::write(playback.join("Sys/GameSettings").join(SLIPPI_CODES), CODES).unwrap();
            let exe = playback.join("Slippi_Playback-x86_64.AppImage");
            let rest = if quits {
                "exit 0"
            } else {
                "trap 'kill $cat; exit 0' INT TERM\ncat \"$2/Pipes/svr\" > \"$2/pressed\" & cat=$!\n\
                 echo '[CURRENT_FRAME] 1239'\necho '[CURRENT_FRAME] 1240'\n\
                 while true; do sleep 0.05; done"
            };
            let script = format!("#!/bin/sh\n{rest}\n");
            std::fs::write(&exe, script).unwrap();
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
            let mut iso = b"GALE01\0\x02".to_vec();
            iso.resize(0x440, 0);
            let path = dir.join("melee.iso");
            std::fs::write(&path, iso).unwrap();
            path
        }

        fn started(dir: &Path) -> (Sender<TakeOverCommand>, Receiver<TakeOverEvent>) {
            let config = TakeOverConfig {
                dolphin: DolphinConfig {
                    data_dir: dir.join("data"),
                    config_dir: Some(dir.join("config")),
                    launcher_settings: None,
                    render_cache: dir.join("renders"),
                },
                record_to: None,
            };
            let (cmd_tx, cmd_rx) = unbounded();
            let (tx, rx) = unbounded();
            std::thread::spawn(move || run(config, cmd_rx, &|e| drop(tx.send(e))));
            (cmd_tx, rx)
        }

        fn start(iso: Option<PathBuf>) -> TakeOverCommand {
            TakeOverCommand::Start {
                setup: TakeOver {
                    replay: replay(),
                    ..setup(1300, 60, [Replay, You, Replay, Replay])
                },
                dolphin: None,
                iso,
                spot: None,
            }
        }

        fn next(rx: &Receiver<TakeOverEvent>) -> TakeOverEvent {
            rx.recv_timeout(Duration::from_secs(20)).expect("an event")
        }

        #[test]
        fn a_take_over_from_start_to_end() {
            let dir = tempfile::tempdir().unwrap();
            let iso = install(dir.path(), false);
            let (tx, rx) = started(dir.path());
            tx.send(start(Some(iso))).unwrap();
            assert!(matches!(next(&rx), TakeOverEvent::Starting { setup, .. } if setup.frame == 1300));
            assert_eq!(next(&rx), TakeOverEvent::Running { again: true });
            let user = dir.path().join("data/takeover/user");
            let settings = std::fs::read_to_string(user.join("GameSettings/GALE01.ini")).unwrap();
            assert!(settings.contains("C206B0DC"));
            tx.send(TakeOverCommand::Again).unwrap();
            tx.send(TakeOverCommand::Stop).unwrap();
            assert_eq!(next(&rx), TakeOverEvent::Ended);
            let pressed = std::fs::read_to_string(user.join("pressed")).unwrap();
            assert_eq!(pressed, "PRESS A\nRELEASE A\nPRESS B\nRELEASE B\n");
        }

        #[test]
        fn what_can_go_wrong() {
            let dir = tempfile::tempdir().unwrap();
            let (tx, rx) = started(dir.path());
            tx.send(start(None)).unwrap();
            let no_dolphin = next(&rx);
            assert!(matches!(
                no_dolphin,
                TakeOverEvent::Failed(OpenProblem::NoDolphin(_))
            ));
            let iso = install(dir.path(), true);
            tx.send(start(None)).unwrap();
            assert!(matches!(next(&rx), TakeOverEvent::Failed(OpenProblem::NoIso(_))));
            // Dolphin closes at once.
            tx.send(start(Some(iso.clone()))).unwrap();
            assert!(matches!(next(&rx), TakeOverEvent::Starting { .. }));
            assert!(matches!(next(&rx), TakeOverEvent::Failed(OpenProblem::Failed(_))));
            // A Dolphin with other codes.
            let codes = dir
                .path()
                .join("config/Slippi Launcher/playback/Sys/GameSettings");
            std::fs::write(codes.join(SLIPPI_CODES), "[Gecko]\n").unwrap();
            tx.send(start(Some(iso.clone()))).unwrap();
            assert!(
                matches!(next(&rx), TakeOverEvent::Failed(OpenProblem::Failed(e)) if e.contains("codes"))
            );
            std::fs::remove_file(codes.join(SLIPPI_CODES)).unwrap();
            tx.send(start(Some(iso))).unwrap();
            assert!(matches!(next(&rx), TakeOverEvent::Failed(OpenProblem::Failed(e)) if e.contains("Sys")));
        }
    }
}
