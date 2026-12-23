//! The Dolphin service thread: answers [`DolphinCommand`]s with [`DolphinEvent`]s. Finding
//! Dolphin and reading the ISO header are quick and done in line; hashing the ISO runs on its own
//! thread so an "Open in Dolphin" never waits for it.

use crate::comm::CommFile;
use crate::iso::{self, IsoKind};
use crate::launch::LaunchSpec;
use crate::locate;
use crate::render::Renderer;
use crate::render::cache::RenderCache;
use crate::render::job::{Job, Places};
use crate::userdir::{Profile, UserDir};
use crossbeam_channel::{Receiver, Sender, select, unbounded};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::time::{Duration, Instant, SystemTime};
use svr_core::Frame;
use svr_core::msg::{
    DolphinCommand, DolphinEvent, DolphinFound, DolphinStatus, IsoStatus, OpenProblem, RenderCacheUsage,
    RenderState,
};

/// Playback Dolphin ignores a comm file rewritten within a second of the last write (it compares
/// modification times in whole seconds).
const COMM_REWRITE_GAP: Duration = Duration::from_millis(1100);

#[derive(Clone, Debug)]
pub struct DolphinConfig {
    /// Our files: the Dolphin user folder (`user/`) and comm files (`comm/`).
    pub data_dir: PathBuf,
    /// The platform config folder, where Slippi Launcher keeps its playback Dolphin.
    pub config_dir: Option<PathBuf>,
    /// Slippi Launcher's `Settings` file (its `isoPath`).
    pub launcher_settings: Option<PathBuf>,
    /// Rendered videos (6.2).
    pub render_cache: PathBuf,
}

impl DolphinConfig {
    fn user_dir(&self) -> UserDir {
        UserDir::new(self.data_dir.join("user"))
    }

    fn comm_dir(&self) -> PathBuf {
        self.data_dir.join("comm")
    }

    fn render_places(&self) -> Places {
        Places {
            cache: RenderCache::new(self.render_cache.clone()),
            // Renders write their own keys (frame dump on); a Watch Dolphin may be open meanwhile.
            user: UserDir::new(self.data_dir.join("render-user")),
            launcher_user: self.config_dir.as_deref().map(locate::launcher_playback_user_dir),
            comm_dir: self.comm_dir(),
        }
    }
}

/// The Dolphin to use: the user's choice if set (and usable), otherwise the Launcher's.
pub fn resolve_dolphin(chosen: Option<&Path>, config_dir: Option<&Path>) -> DolphinFound {
    if let Some(path) = chosen {
        return match locate::check_executable(path) {
            Ok(()) => DolphinFound::Found {
                path: path.to_path_buf(),
                auto: false,
            },
            Err(reason) => DolphinFound::Invalid {
                path: path.to_path_buf(),
                reason,
            },
        };
    }
    let Some(config_dir) = config_dir else {
        return DolphinFound::NotFound { searched: Vec::new() };
    };
    let dir = locate::launcher_playback_dir(config_dir);
    match locate::find_in(&dir) {
        Some(path) if locate::check_executable(&path).is_ok() => DolphinFound::Found { path, auto: true },
        _ => DolphinFound::NotFound { searched: vec![dir] },
    }
}

/// The ISO to use: the user's choice, otherwise the one Slippi Launcher's settings name
/// (read again each time: the user may set it in the Launcher while the app runs).
pub fn resolve_iso(chosen: Option<&Path>, launcher_settings: Option<&Path>) -> Option<(PathBuf, bool)> {
    if let Some(p) = chosen {
        return Some((p.to_path_buf(), false));
    }
    let text = std::fs::read_to_string(launcher_settings?).ok()?;
    let l = svr_core::settings::parse_launcher_settings(&text)?;
    l.iso_path.map(|p| (p, true))
}

/// Identifies one version of a file for the hash cache.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct FileKey {
    path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
}

impl FileKey {
    fn of(path: &Path) -> Option<Self> {
        let m = std::fs::metadata(path).ok()?;
        Some(Self {
            path: path.to_path_buf(),
            len: m.len(),
            modified: m.modified().ok(),
        })
    }
}

/// The ISO's status, for a caller that doesn't need its hash.
pub fn check_iso(chosen: Option<&Path>, launcher_settings: Option<&Path>) -> IsoStatus {
    iso_status(resolve_iso(chosen, launcher_settings), &HashMap::new()).0
}

/// The ISO's status from its header, and whether its hash still has to be computed.
fn iso_status(
    found: Option<(PathBuf, bool)>,
    hashes: &HashMap<FileKey, bool>,
) -> (IsoStatus, Option<FileKey>) {
    let Some((path, auto)) = found else {
        return (IsoStatus::NotSet, None);
    };
    let kind = match iso::check_header(&path) {
        Ok(k) => k,
        Err(e) => {
            let reason = match e.kind() {
                std::io::ErrorKind::NotFound => "the file doesn't exist".to_string(),
                std::io::ErrorKind::UnexpectedEof => "the file is too short to be a disc image".to_string(),
                _ => e.to_string(),
            };
            return (IsoStatus::Unreadable { path, reason }, None);
        }
    };
    match kind {
        IsoKind::Melee102 { plain } => {
            let key = plain.then(|| FileKey::of(&path)).flatten();
            let vanilla = key.as_ref().and_then(|k| hashes.get(k).copied());
            let pending = key.filter(|_| vanilla.is_none());
            (IsoStatus::Ok { path, auto, vanilla }, pending)
        }
        IsoKind::Unchecked(_) => (
            IsoStatus::Ok {
                path,
                auto,
                vanilla: None,
            },
            None,
        ),
        IsoKind::OtherDisc(found) | IsoKind::NotAnImage(found) => (IsoStatus::Wrong { path, found }, None),
    }
}

/// The Dolphin this service started, while it runs.
struct Running {
    child: Child,
    comm: PathBuf,
    last_write: Instant,
}

impl Running {
    fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

struct Service<'a> {
    config: DolphinConfig,
    emit: &'a dyn Fn(DolphinEvent),
    hashes: HashMap<FileKey, bool>,
    hashing: Option<FileKey>,
    hash_tx: Sender<(FileKey, Option<bool>)>,
    /// The last `Check`, re-answered when a hash arrives.
    last_check: Option<(Option<PathBuf>, Option<PathBuf>)>,
    running: Option<Running>,
    renderer: Option<Renderer>,
}

impl Service<'_> {
    fn render_update(&self, replay: PathBuf, state: RenderState) {
        let done = matches!(state, RenderState::Done { .. });
        (self.emit)(DolphinEvent::Render { replay, state });
        if done {
            self.cache_usage();
        }
    }

    fn render(&mut self, replay: PathBuf, dolphin: Option<PathBuf>, iso: Option<PathBuf>, hidden: bool) {
        let status = self.status(dolphin.as_deref(), iso.as_deref());
        let job = match (status.dolphin, status.iso.usable_path()) {
            (DolphinFound::Found { path, .. }, Some(iso)) => Job {
                replay: replay.clone(),
                dolphin: path,
                iso: iso.clone(),
                hidden,
            },
            (DolphinFound::Found { .. }, None) => {
                let why = "no usable Melee disc (see Settings > Melee disc and Dolphin)".to_string();
                return self.render_update(replay, RenderState::Failed(why));
            }
            _ => {
                let why = "playback Dolphin wasn't found (see Settings > Melee disc and Dolphin)".to_string();
                return self.render_update(replay, RenderState::Failed(why));
            }
        };
        if hidden && !crate::render::display::available() {
            let why = "rendering hidden needs Xvfb (Linux only)".to_string();
            return self.render_update(replay, RenderState::Failed(why));
        }
        let Some(renderer) = &self.renderer else {
            return self.render_update(
                replay,
                RenderState::Failed("the render thread isn't running".into()),
            );
        };
        if renderer.add(job) {
            self.render_update(replay, RenderState::Queued);
        }
    }

    fn cancel_render(&self, replay: PathBuf) {
        if self.renderer.as_ref().is_some_and(|r| r.cancel(&replay)) {
            self.render_update(replay, RenderState::Cancelled);
        }
    }

    fn cache_usage(&self) {
        let cache = RenderCache::new(self.config.render_cache.clone());
        (self.emit)(DolphinEvent::RenderCache(cache.usage()));
    }

    /// Look `replay` up in the render cache (hashing it: a few ms for a replay file).
    fn find_render(&self, replay: PathBuf) {
        let cache = RenderCache::new(self.config.render_cache.clone());
        let video = crate::render::cache::sha256_hex(&replay)
            .ok()
            .and_then(|hash| cache.lookup(&hash));
        (self.emit)(DolphinEvent::RenderLookup { replay, video });
    }

    fn clear_cache(&self) {
        let cache = RenderCache::new(self.config.render_cache.clone());
        let busy = self.renderer.as_ref().is_some_and(Renderer::busy);
        let error = cache.clear(busy).err().map(|e| e.to_string());
        (self.emit)(DolphinEvent::RenderCache(RenderCacheUsage {
            error,
            ..cache.usage()
        }));
    }

    fn status(&mut self, dolphin: Option<&Path>, iso: Option<&Path>) -> DolphinStatus {
        let found = resolve_dolphin(dolphin, self.config.config_dir.as_deref());
        let (iso, pending) = iso_status(
            resolve_iso(iso, self.config.launcher_settings.as_deref()),
            &self.hashes,
        );
        if let Some(key) = pending
            && self.hashing.is_none()
        {
            self.hashing = Some(key.clone());
            let tx = self.hash_tx.clone();
            let spawned = std::thread::Builder::new()
                .name("svc-dolphin-hash".into())
                .spawn(move || {
                    let vanilla = iso::md5_hex(&key.path)
                        .ok()
                        .map(|h| h == iso::VANILLA_NTSC_102_MD5);
                    let _ = tx.send((key, vanilla));
                });
            if spawned.is_err() {
                self.hashing = None;
            }
        }
        DolphinStatus { dolphin: found, iso }
    }

    fn check(&mut self, dolphin: Option<PathBuf>, iso: Option<PathBuf>) {
        let status = self.status(dolphin.as_deref(), iso.as_deref());
        self.last_check = Some((dolphin, iso));
        (self.emit)(DolphinEvent::Status(status));
    }

    fn hashed(&mut self, key: FileKey, vanilla: Option<bool>) {
        self.hashing = None;
        if let Some(v) = vanilla {
            self.hashes.insert(key, v);
        }
        if let Some((d, i)) = self.last_check.clone() {
            self.check(d, i);
        }
    }

    fn open(&mut self, replay: PathBuf, frame: Frame, dolphin: Option<PathBuf>, iso: Option<PathBuf>) {
        let event = match self.try_open(&replay, frame, dolphin.as_deref(), iso.as_deref()) {
            Ok(reused) => DolphinEvent::Opened {
                replay,
                frame,
                reused,
            },
            Err(problem) => DolphinEvent::OpenFailed(problem),
        };
        (self.emit)(event);
    }

    fn try_open(
        &mut self,
        replay: &Path,
        frame: Frame,
        dolphin: Option<&Path>,
        iso: Option<&Path>,
    ) -> Result<bool, OpenProblem> {
        let comm = CommFile::normal(replay, Some(frame.max(svr_core::consts::FIRST_FRAME)), None);
        if let Some(r) = &mut self.running
            && r.alive()
        {
            let wait = COMM_REWRITE_GAP.saturating_sub(r.last_write.elapsed());
            std::thread::sleep(wait);
            comm.write(&r.comm)
                .map_err(|e| OpenProblem::Failed(format!("couldn't write {}: {e}", r.comm.display())))?;
            r.last_write = Instant::now();
            return Ok(true);
        }
        self.running = None;
        let status = self.status(dolphin, iso);
        let DolphinFound::Found { path: dolphin, .. } = status.dolphin else {
            return Err(OpenProblem::NoDolphin(status.dolphin));
        };
        let Some(iso) = status.iso.usable_path().cloned() else {
            return Err(OpenProblem::NoIso(status.iso));
        };
        let user = self.config.user_dir();
        let launcher_user = self
            .config
            .config_dir
            .as_deref()
            .map(locate::launcher_playback_user_dir);
        user.prepare(Profile::Watch, launcher_user.as_deref())
            .map_err(|e| OpenProblem::Failed(format!("couldn't set up {}: {e}", user.root.display())))?;
        let comm_path = self
            .config
            .comm_dir()
            .join(format!("comm-{}.json", comm.command_id));
        comm.write(&comm_path)
            .map_err(|e| OpenProblem::Failed(format!("couldn't write {}: {e}", comm_path.display())))?;
        let spec = LaunchSpec {
            dolphin: dolphin.clone(),
            user_dir: user.root,
            iso,
            comm: comm_path.clone(),
            dump: None,
            cout: false,
            env: Vec::new(),
        };
        let child = spec
            .spawn()
            .map_err(|e| OpenProblem::Failed(format!("couldn't start {}: {e}", dolphin.display())))?;
        self.running = Some(Running {
            child,
            comm: comm_path,
            last_write: Instant::now(),
        });
        Ok(false)
    }
}

/// Run the service until the command channel closes. Comm files left by an earlier run are
/// removed first.
pub fn run(config: DolphinConfig, commands: Receiver<DolphinCommand>, emit: &dyn Fn(DolphinEvent)) {
    if let Ok(entries) = std::fs::read_dir(config.comm_dir()) {
        for e in entries.flatten() {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let (hash_tx, hash_rx) = unbounded();
    let (render_tx, render_rx) = unbounded();
    let renderer = Renderer::start(config.render_places(), render_tx).ok();
    let mut service = Service {
        config,
        emit,
        hashes: HashMap::new(),
        hashing: None,
        hash_tx,
        last_check: None,
        running: None,
        renderer,
    };
    loop {
        select! {
            recv(commands) -> cmd => {
                let Ok(cmd) = cmd else { break };
                // Several quick "Open" clicks: only the last one counts (each rewrite costs a second).
                let mut cmds = vec![cmd];
                cmds.extend(commands.try_iter());
                let last_open = cmds.iter().rposition(|c| matches!(c, DolphinCommand::Open { .. }));
                for (i, cmd) in cmds.into_iter().enumerate() {
                    match cmd {
                        DolphinCommand::Check { dolphin, iso } => service.check(dolphin, iso),
                        DolphinCommand::Open { replay, frame, dolphin, iso } if Some(i) == last_open => {
                            service.open(replay, frame, dolphin, iso)
                        }
                        DolphinCommand::Open { .. } => {}
                        DolphinCommand::Render { replay, dolphin, iso, hidden } => {
                            service.render(replay, dolphin, iso, hidden)
                        }
                        DolphinCommand::CancelRender { replay } => service.cancel_render(replay),
                        DolphinCommand::RenderCacheUsage => service.cache_usage(),
                        DolphinCommand::ClearRenderCache => service.clear_cache(),
                        DolphinCommand::FindRender { replay } => service.find_render(replay),
                    }
                }
            }
            recv(hash_rx) -> h => {
                if let Ok((key, vanilla)) = h {
                    service.hashed(key, vanilla);
                }
            }
            recv(render_rx) -> u => {
                if let Ok((replay, state)) = u {
                    service.render_update(replay, state);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::sync::atomic::AtomicBool;

    #[cfg(unix)]
    fn fake_iso(path: &Path) {
        use std::io::Write;
        let mut v = b"GALE01\0\x02".to_vec();
        v.resize(0x440, 0);
        std::fs::File::create(path).unwrap().write_all(&v).unwrap();
    }

    #[cfg(unix)]
    fn recv(rx: &Receiver<DolphinEvent>) -> DolphinEvent {
        rx.recv_timeout(Duration::from_secs(10)).expect("an event")
    }

    #[test]
    fn nothing_found_without_a_launcher() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            resolve_dolphin(None, Some(dir.path())),
            DolphinFound::NotFound {
                searched: vec![locate::launcher_playback_dir(dir.path())]
            }
        );
        assert!(matches!(
            resolve_dolphin(Some(&dir.path().join("x")), None),
            DolphinFound::Invalid { .. }
        ));
        assert_eq!(resolve_iso(None, Some(&dir.path().join("Settings"))), None);
        // The Launcher file without an ISO (as on the owner's machine).
        std::fs::write(dir.path().join("Settings"), r#"{"accounts": []}"#).unwrap();
        assert_eq!(resolve_iso(None, Some(&dir.path().join("Settings"))), None);
        std::fs::write(
            dir.path().join("Settings"),
            r#"{"settings": {"isoPath": "/m.iso"}}"#,
        )
        .unwrap();
        assert_eq!(
            resolve_iso(None, Some(&dir.path().join("Settings"))),
            Some(("/m.iso".into(), true))
        );
        assert_eq!(
            resolve_iso(Some(Path::new("/mine.iso")), Some(&dir.path().join("Settings"))),
            Some(("/mine.iso".into(), false))
        );
        let (s, pending) = iso_status(Some(("/no/such.iso".into(), false)), &HashMap::new());
        assert!(
            matches!(s, IsoStatus::Unreadable { .. }) && pending.is_none(),
            "{s:?}"
        );
    }

    /// The whole flow with a stand-in Dolphin (a shell script that logs its arguments).
    #[cfg(unix)]
    #[test]
    fn check_open_and_jump() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let config_dir = dir.path().join("config");
        let playback = locate::launcher_playback_dir(&config_dir);
        std::fs::create_dir_all(&playback).unwrap();
        let exe = playback.join("Slippi_Playback-x86_64.AppImage");
        std::fs::write(
            &exe,
            "#!/bin/sh\necho \"$@\" >> \"$(dirname \"$0\")/args.txt\"\nexec sleep 6\n",
        )
        .unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        let iso_path = dir.path().join("melee.iso");
        fake_iso(&iso_path);
        let launcher_settings = dir.path().join("Settings");
        std::fs::write(
            &launcher_settings,
            serde_json::json!({"settings": {"isoPath": iso_path}}).to_string(),
        )
        .unwrap();
        let data = dir.path().join("data");
        // A comm file from an earlier run is cleaned up.
        std::fs::create_dir_all(data.join("comm")).unwrap();
        std::fs::write(data.join("comm/comm-old.json"), "{}").unwrap();

        let config = DolphinConfig {
            data_dir: data.clone(),
            config_dir: Some(config_dir),
            launcher_settings: Some(launcher_settings),
            render_cache: dir.path().join("renders"),
        };
        let (cmd_tx, cmd_rx) = unbounded();
        let (evt_tx, evt_rx) = unbounded();
        let thread = std::thread::spawn(move || run(config, cmd_rx, &|e| evt_tx.send(e).unwrap()));

        // Check: found in the Launcher's folder; the ISO's header first, then its hash.
        cmd_tx
            .send(DolphinCommand::Check {
                dolphin: None,
                iso: None,
            })
            .unwrap();
        let DolphinEvent::Status(s) = recv(&evt_rx) else {
            panic!()
        };
        assert_eq!(
            s.dolphin,
            DolphinFound::Found {
                path: exe.clone(),
                auto: true
            }
        );
        assert_eq!(
            s.iso,
            IsoStatus::Ok {
                path: iso_path.clone(),
                auto: true,
                vanilla: None
            }
        );
        let DolphinEvent::Status(s) = recv(&evt_rx) else {
            panic!()
        };
        assert_eq!(
            s.iso,
            IsoStatus::Ok {
                path: iso_path.clone(),
                auto: true,
                vanilla: Some(false)
            },
            "a header alone isn't the vanilla dump"
        );
        assert!(!data.join("comm/comm-old.json").exists());

        // A wrong ISO chosen by the user can't open.
        let wrong = dir.path().join("wrong.iso");
        std::fs::write(&wrong, b"GALE01\0\x00padding").unwrap();
        let replay = dir.path().join("game.slp");
        cmd_tx
            .send(DolphinCommand::Open {
                replay: replay.clone(),
                frame: 1000,
                dolphin: None,
                iso: Some(wrong),
            })
            .unwrap();
        let DolphinEvent::OpenFailed(OpenProblem::NoIso(IsoStatus::Wrong { found, .. })) = recv(&evt_rx)
        else {
            panic!()
        };
        assert_eq!(found, "GALE01 revision 0");

        // Open starts Dolphin with our user folder, the ISO and a comm file.
        cmd_tx
            .send(DolphinCommand::Open {
                replay: replay.clone(),
                frame: 1000,
                dolphin: None,
                iso: None,
            })
            .unwrap();
        assert_eq!(
            recv(&evt_rx),
            DolphinEvent::Opened {
                replay: replay.clone(),
                frame: 1000,
                reused: false
            }
        );
        let args_file = playback.join("args.txt");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !args_file.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        let args = std::fs::read_to_string(&args_file).unwrap();
        let args: Vec<&str> = args.split_whitespace().collect();
        assert_eq!(args[0], "-u");
        assert_eq!(args[1], data.join("user").to_str().unwrap());
        assert_eq!(&args[2..5], &["-b", "-e", iso_path.to_str().unwrap()]);
        assert_eq!(args[5], "-i");
        let comm: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(args[6]).unwrap()).unwrap();
        assert_eq!(comm["startFrame"], 1000);
        assert_eq!(comm["replay"], replay.to_str().unwrap());
        let ini = std::fs::read_to_string(data.join("user/Config/Dolphin.ini")).unwrap();
        assert_eq!(crate::ini::get(&ini, "Movie", "DumpFrames"), Some("False"));

        // A second Open while it runs rewrites the comm file, a second after the last write.
        let t = Instant::now();
        cmd_tx
            .send(DolphinCommand::Open {
                replay: replay.clone(),
                frame: -500,
                dolphin: None,
                iso: None,
            })
            .unwrap();
        assert_eq!(
            recv(&evt_rx),
            DolphinEvent::Opened {
                replay: replay.clone(),
                frame: -500,
                reused: true
            }
        );
        assert!(t.elapsed() >= Duration::from_millis(900), "{:?}", t.elapsed());
        let comm2: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(args[6]).unwrap()).unwrap();
        assert_eq!(
            comm2["startFrame"],
            svr_core::consts::FIRST_FRAME,
            "clamped to the first frame"
        );
        assert_ne!(comm2["commandId"], comm["commandId"]);
        assert_eq!(
            std::fs::read_to_string(&args_file).unwrap().lines().count(),
            1,
            "not started again"
        );

        drop(cmd_tx);
        thread.join().unwrap();
    }

    /// A stand-in playback Dolphin for renders: prints what the real one prints with `--cout`
    /// for a game ending on frame 60 when asked to start at -110, writes its "dump" with ffmpeg
    /// (frames -109 to 57, like the real one), and waits for SIGINT. With `SLOW`, it shows a frame every 50 ms and never ends.
    #[cfg(unix)]
    fn fake_render_dolphin(dir: &Path, slow: bool) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let exe = dir.join(if slow { "slow-dolphin" } else { "dolphin" });
        let script = format!(
            r#"#!/bin/sh
out=""; name=""
while [ $# -gt 0 ]; do
  case "$1" in
    --output-directory) out="$2"; shift ;;
    -o) name="$2"; shift ;;
  esac
  shift
done
trap 'exit 0' INT TERM
echo "[PLAYBACK_START_FRAME] -110"
echo "[GAME_END_FRAME] 60"
if [ {slow} = 1 ]; then
  f=-110
  while true; do echo "[CURRENT_FRAME] $f"; f=$((f+1)); sleep 0.05; done
fi
ffmpeg -nostdin -loglevel error -y -f lavfi -i testsrc=size=64x48:rate=60 -frames:v 167 -c:v mpeg4 "$out/$name.avi"
f=-110
while [ $f -le 60 ]; do echo "[CURRENT_FRAME] $f"; f=$((f+1)); done
while true; do sleep 0.05; done
"#,
            slow = u8::from(slow)
        );
        std::fs::write(&exe, script).unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        exe
    }

    /// Render updates for `replay` until one that ends the render.
    #[cfg(unix)]
    fn render_updates(rx: &Receiver<DolphinEvent>, replay: &Path) -> Vec<RenderState> {
        let mut states = Vec::new();
        loop {
            let event = rx.recv_timeout(Duration::from_secs(60)).expect("a render update");
            let DolphinEvent::Render { replay: r, state } = event else {
                continue;
            };
            assert_eq!(r, replay);
            let end = matches!(
                state,
                RenderState::Done { .. } | RenderState::Failed(_) | RenderState::Cancelled
            );
            states.push(state);
            if end {
                return states;
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn render_queue_with_a_stand_in_dolphin() {
        if crate::render::ffmpeg::find().is_none() {
            eprintln!("no ffmpeg; skipped");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let dolphin = fake_render_dolphin(dir.path(), false);
        let slow = fake_render_dolphin(dir.path(), true);
        let iso = dir.path().join("melee.iso");
        fake_iso(&iso);
        let fixture = |name: &str| {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../test/fixtures")
                .join(name)
        };
        let replay = dir.path().join("game.slp");
        std::fs::copy(fixture("lras-fod-fox-puff-v3.19.0.slp"), &replay).unwrap();
        let other = dir.path().join("other.slp");
        std::fs::copy(fixture("ko-ps-roy-puff-v3.19.1.slp"), &other).unwrap();
        let cache = dir.path().join("renders");
        let config = DolphinConfig {
            data_dir: dir.path().join("data"),
            config_dir: None,
            launcher_settings: None,
            render_cache: cache.clone(),
        };
        let (cmd_tx, cmd_rx) = unbounded();
        let (evt_tx, evt_rx) = unbounded();
        let thread = std::thread::spawn(move || run(config, cmd_rx, &|e| evt_tx.send(e).unwrap()));
        let render = |replay: &Path, dolphin: &Path| DolphinCommand::Render {
            replay: replay.to_path_buf(),
            dolphin: Some(dolphin.to_path_buf()),
            iso: Some(iso.clone()),
            hidden: false,
        };

        // Without a Dolphin it fails at once.
        cmd_tx
            .send(DolphinCommand::Render {
                replay: replay.clone(),
                dolphin: Some(dir.path().join("nope")),
                iso: Some(iso.clone()),
                hidden: false,
            })
            .unwrap();
        assert!(matches!(
            render_updates(&evt_rx, &replay)[..],
            [RenderState::Failed(_)]
        ));

        // A whole render: queued, started, dumping, encoding, done.
        cmd_tx.send(render(&replay, &dolphin)).unwrap();
        let states = render_updates(&evt_rx, &replay);
        assert_eq!(states[0], RenderState::Queued);
        assert_eq!(states[1], RenderState::Starting);
        assert!(
            states.iter().any(|s| matches!(s, RenderState::Encoding { .. })),
            "{states:?}"
        );
        let Some(RenderState::Done { video, info }) = states.last() else {
            panic!("{states:?}")
        };
        assert_eq!(
            (
                info.start_frame,
                info.frame_count,
                info.padded_head,
                info.padded_tail,
                info.verified
            ),
            (-123, 184, 14, 3, true)
        );
        assert!(video.starts_with(&cache));
        let cancel = AtomicBool::new(false);
        let ffmpeg = crate::render::ffmpeg::find().unwrap();
        let counted = crate::render::ffmpeg::run(
            &ffmpeg,
            &crate::render::ffmpeg::count_args(video),
            &cancel,
            |_| {},
        );
        assert_eq!(
            counted.unwrap(),
            184,
            "video frame k is replay frame -123 + k, to the last"
        );
        let sidecar = video.with_extension("json");
        assert!(sidecar.is_file());
        assert!(
            !cache.join("work").read_dir().unwrap().any(|_| true),
            "the dump is deleted"
        );
        let DolphinEvent::RenderCache(usage) = recv(&evt_rx) else {
            panic!()
        };
        assert_eq!(usage.videos, 1);

        // Asked again: answered from the cache, Dolphin isn't started.
        cmd_tx.send(render(&replay, &dir.path().join("nope2"))).unwrap();
        let states = render_updates(&evt_rx, &replay);
        assert!(
            matches!(states[..], [RenderState::Failed(_)]),
            "Dolphin is still checked first"
        );
        cmd_tx.send(render(&replay, &dolphin)).unwrap();
        let states = render_updates(&evt_rx, &replay);
        assert!(
            matches!(&states[..], [RenderState::Queued, RenderState::Done { video: v, .. }] if v == video)
        );
        let _ = recv(&evt_rx);

        // Found again by a later run (6.4); a replay never rendered isn't.
        let lookup = |replay: &Path| {
            cmd_tx
                .send(DolphinCommand::FindRender {
                    replay: replay.to_path_buf(),
                })
                .unwrap();
            loop {
                if let DolphinEvent::RenderLookup { replay: r, video } = recv(&evt_rx)
                    && r == replay
                {
                    return video;
                }
            }
        };
        let found = lookup(&replay);
        assert!(
            matches!(&found, Some((v, i)) if v == video && i.frame_count == 184),
            "{found:?}"
        );
        assert_eq!(lookup(&other), None);
        assert_eq!(lookup(&dir.path().join("missing.slp")), None);

        // Cancelling: one that is running, and one waiting behind it.
        cmd_tx.send(render(&other, &slow)).unwrap();
        let missing = dir.path().join("missing.slp");
        cmd_tx.send(render(&missing, &dolphin)).unwrap();
        let mut queued = 0;
        let mut dumping = false;
        while !dumping {
            match recv(&evt_rx) {
                DolphinEvent::Render {
                    state: RenderState::Queued,
                    ..
                } => queued += 1,
                DolphinEvent::Render {
                    state: RenderState::Dumping { .. },
                    ..
                } => dumping = true,
                _ => {}
            }
        }
        assert_eq!(queued, 2);
        cmd_tx
            .send(DolphinCommand::CancelRender {
                replay: other.clone(),
            })
            .unwrap();
        let states = render_updates(&evt_rx, &other);
        assert_eq!(states.last(), Some(&RenderState::Cancelled));
        // The next one starts; its replay doesn't exist.
        let states = render_updates(&evt_rx, &missing);
        assert!(
            matches!(&states[..], [RenderState::Failed(e)] if e.contains("couldn't read")),
            "{states:?}"
        );
        // Cancelling a queued render answers at once.
        cmd_tx.send(render(&other, &slow)).unwrap();
        cmd_tx.send(render(&missing, &dolphin)).unwrap();
        cmd_tx
            .send(DolphinCommand::CancelRender {
                replay: missing.clone(),
            })
            .unwrap();
        cmd_tx
            .send(DolphinCommand::CancelRender {
                replay: other.clone(),
            })
            .unwrap();
        let mut ends = Vec::new();
        while ends.len() < 2 {
            if let DolphinEvent::Render {
                replay,
                state: RenderState::Cancelled,
            } = recv(&evt_rx)
            {
                ends.push(replay);
            }
        }
        assert!(ends.contains(&missing) && ends.contains(&other), "{ends:?}");

        // Clearing the cache.
        cmd_tx.send(DolphinCommand::ClearRenderCache).unwrap();
        loop {
            if let DolphinEvent::RenderCache(u) = recv(&evt_rx) {
                assert_eq!((u.videos, u.error), (0, None));
                break;
            }
        }
        assert!(!video.exists());
        assert_eq!(lookup(&replay), None, "gone with the cache");
        drop(cmd_tx);
        thread.join().unwrap();
    }
}
