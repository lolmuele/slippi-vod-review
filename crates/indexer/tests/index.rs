//! The indexer end to end on copies of test/fixtures: first scan, cache on restart, file watching.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers may panic

use crossbeam_channel::{Receiver, Sender, unbounded};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::Duration;
use svr_core::msg::{IndexCommand, IndexEvent};
use svr_core::settings::ReplayDir;
use svr_core::types::{GameEndKind, LibraryEntry, MatchMode};
use svr_indexer::IndexerConfig;

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures")
}

fn expected() -> serde_json::Map<String, serde_json::Value> {
    let text = std::fs::read_to_string(fixtures().join("expected/slippi-js-summary.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    v["fixtures"].as_object().unwrap().clone()
}

/// Copy the fixtures into `dir/<month>/…` like Slippi's folder layout.
fn copy_fixtures(dir: &Path) {
    std::fs::create_dir_all(dir.join("2026-11")).unwrap();
    for name in expected().keys() {
        let sub = if name.starts_with("broken") { "" } else { "2026-11" };
        std::fs::copy(fixtures().join(name), dir.join(sub).join(name)).unwrap();
    }
}

struct Running {
    commands: Sender<IndexCommand>,
    events: Receiver<IndexEvent>,
    thread: JoinHandle<()>,
    /// The UI's view of the library.
    library: HashMap<PathBuf, LibraryEntry>,
}

impl Running {
    fn start(cache: &Path) -> Self {
        let (commands, cmd_rx) = unbounded();
        let (tx, events) = unbounded();
        let config = IndexerConfig {
            cache_path: Some(cache.to_path_buf()),
            threads: 2,
            debounce: Duration::from_millis(150),
        };
        let thread = std::thread::spawn(move || {
            svr_indexer::run(config, cmd_rx, &|e| {
                let _ = tx.send(e);
            })
        });
        Self {
            commands,
            events,
            thread,
            library: HashMap::new(),
        }
    }

    fn apply(&mut self, e: &IndexEvent) {
        match e {
            IndexEvent::Reset(all) => {
                self.library = all.iter().map(|e| (e.path.clone(), e.clone())).collect();
            }
            IndexEvent::Upserted(es) => {
                for e in es {
                    self.library.insert(e.path.clone(), e.clone());
                }
            }
            IndexEvent::Removed(ps) => {
                for p in ps {
                    self.library.remove(p);
                }
            }
            IndexEvent::Progress { .. } => {}
            IndexEvent::Warning(w) => panic!("warning: {w}"),
        }
    }

    /// Apply events until a scan finished; returns (entries from Reset, files read).
    fn until_idle(&mut self) -> (usize, usize) {
        let mut reset = 0;
        loop {
            let e = self
                .events
                .recv_timeout(Duration::from_secs(30))
                .expect("indexer event");
            self.apply(&e);
            match e {
                IndexEvent::Reset(all) => reset = all.len(),
                IndexEvent::Progress { done, total } if done == total => return (reset, total),
                _ => {}
            }
        }
    }

    /// Apply events until `ok(library)` holds.
    fn until(&mut self, what: &str, ok: impl Fn(&HashMap<PathBuf, LibraryEntry>) -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(20);
        while !ok(&self.library) {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            let e = self
                .events
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("timed out waiting for: {what}"));
            self.apply(&e);
        }
    }

    fn stop(self) {
        drop(self.commands);
        self.thread.join().unwrap();
    }
}

#[test]
fn indexes_fixtures_like_slippi_js_then_loads_from_cache() {
    let t = tempfile::tempdir().unwrap();
    let replays = t.path().join("Slippi");
    copy_fixtures(&replays);
    std::fs::write(replays.join("junk.slp"), b"not a replay").unwrap();
    std::fs::write(replays.join("notes.txt"), b"ignored").unwrap();
    let cache = t.path().join("cache/library.sqlite3");
    let dirs = vec![ReplayDir {
        path: replays.clone(),
        recursive: true,
    }];

    let mut ix = Running::start(&cache);
    ix.commands.send(IndexCommand::SetDirs(dirs.clone())).unwrap();
    let (from_cache, read) = ix.until_idle();
    assert_eq!((from_cache, read), (0, 10));
    assert_eq!(ix.library.len(), 10);

    let junk = &ix.library[&replays.join("junk.slp")];
    assert!(junk.replay.is_err());

    for (name, exp) in &expected() {
        let sub = if name.starts_with("broken") { "" } else { "2026-11" };
        let entry = &ix.library[&replays.join(sub).join(name)];
        let s = entry.replay.as_ref().unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(
            u64::from(s.stage),
            exp["stage"].as_u64().unwrap(),
            "{name}: stage"
        );
        assert_eq!(s.version, exp["version"].as_str().unwrap(), "{name}: version");
        assert_eq!(s.is_teams, exp["teams"].as_bool().unwrap(), "{name}: teams");
        let ports: Vec<u64> = s.players.iter().map(|p| u64::from(p.port) + 1).collect();
        let exp_ports: Vec<u64> = exp["players"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["port"].as_u64().unwrap())
            .collect();
        assert_eq!(ports, exp_ports, "{name}: ports");
        let has_end = exp.get("gameEnd").is_some_and(|g| !g.is_null());
        if has_end {
            // Same winners as slippi-js whenever the replay has a Game End.
            let exp_winners: Vec<u8> = exp["winners"]
                .as_array()
                .unwrap()
                .iter()
                .map(|w| w.as_u64().unwrap() as u8)
                .collect();
            assert_eq!(s.winners, exp_winners, "{name}: winners");
        }
        let exp_start = exp["startAt"]
            .as_str()
            .and_then(svr_indexer::summary::parse_timestamp_ms);
        assert_eq!(s.played_at_ms, exp_start, "{name}: played at");
        let exp_mode = svr_indexer::summary::match_mode(exp["matchId"].as_str());
        assert_eq!(s.mode, exp_mode, "{name}: mode");
    }

    let get = |name: &str| {
        let sub = if name.starts_with("broken") { "" } else { "2026-11" };
        ix.library[&replays.join(sub).join(name)].replay.clone().unwrap()
    };
    let ko = get("ko-fd-puff-falcon-v3.20.slp");
    assert_eq!(ko.end, GameEndKind::Ko);
    assert_eq!((ko.winners.as_slice(), ko.stock_diff), (&[1u8][..], Some(3)));
    assert_eq!(ko.mode, MatchMode::Direct);
    assert_eq!(ko.damaged, None);
    let lras = get("lras-fod-fox-puff-v3.19.0.slp");
    assert_eq!(lras.end, GameEndKind::Quit { quitter: Some(0) });
    assert_eq!((lras.winners.as_slice(), lras.stock_diff), (&[1u8][..], Some(-1)));
    let timeout = get("timeout-dl-puff-ditto-v3.19.1.slp");
    assert_eq!((timeout.end, timeout.stock_diff), (GameEndKind::Time, Some(0)));
    let doubles = get("doubles-lras-v3.19.1.slp");
    assert_eq!(
        (doubles.winners.len(), doubles.stock_diff, doubles.mode.clone()),
        (0, None, MatchMode::Teams)
    );
    // An unfinished recording: flagged, and the leader on its last frame is shown as winning.
    let cut = get("broken-truncated.slp");
    assert_eq!(cut.end, GameEndKind::Unfinished);
    assert_eq!(cut.damaged, Some(svr_core::types::DamageKind::Truncated));
    assert_eq!((cut.winners.as_slice(), cut.stock_diff), (&[1u8][..], Some(1)));
    assert_eq!(
        get("broken-end-method-9.slp").end,
        GameEndKind::Other { method: 9 }
    );
    ix.stop();

    // Restart: everything comes from the cache, nothing is read.
    let mut ix = Running::start(&cache);
    ix.commands.send(IndexCommand::SetDirs(dirs)).unwrap();
    assert_eq!(ix.until_idle(), (10, 0));
    ix.stop();
}

#[test]
fn watches_folders_for_new_changed_and_removed_replays() {
    let t = tempfile::tempdir().unwrap();
    let replays = t.path().join("Slippi");
    std::fs::create_dir_all(&replays).unwrap();
    let ko = "ko-fd-puff-falcon-v3.20.slp";
    std::fs::copy(fixtures().join(ko), replays.join(ko)).unwrap();
    let mut ix = Running::start(&t.path().join("library.sqlite3"));
    ix.commands
        .send(IndexCommand::SetDirs(vec![ReplayDir {
            path: replays.clone(),
            recursive: true,
        }]))
        .unwrap();
    assert_eq!(ix.until_idle(), (0, 1));

    // A new game in a new month folder.
    std::fs::create_dir_all(replays.join("2026-12")).unwrap();
    let new = replays.join("2026-12/Game_new.slp");
    std::fs::copy(fixtures().join("ko-ps-roy-puff-v3.19.1.slp"), &new).unwrap();
    ix.until("new replay", |lib| {
        lib.get(&new).is_some_and(|e| e.replay.is_ok())
    });

    // A replay overwritten with garbage is re-read.
    std::fs::write(replays.join(ko), b"garbage now").unwrap();
    let old = replays.join(ko);
    ix.until("changed replay", |lib| {
        lib.get(&old).is_some_and(|e| e.replay.is_err())
    });

    // Deleted files disappear; so do the files of a deleted folder.
    std::fs::remove_file(&old).unwrap();
    ix.until("removed replay", |lib| !lib.contains_key(&old));
    std::fs::remove_dir_all(replays.join("2026-12")).unwrap();
    ix.until("removed folder", |lib| lib.is_empty());
    ix.stop();
}

#[test]
fn changing_folders_resets_the_library() {
    let t = tempfile::tempdir().unwrap();
    let a = t.path().join("a");
    let b = t.path().join("b");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    std::fs::copy(fixtures().join("ko-fd-puff-falcon-v3.20.slp"), a.join("1.slp")).unwrap();
    std::fs::copy(fixtures().join("ko-ps-roy-puff-v3.19.1.slp"), b.join("2.slp")).unwrap();
    let dir = |p: &Path| ReplayDir {
        path: p.to_path_buf(),
        recursive: false,
    };
    let mut ix = Running::start(&t.path().join("library.sqlite3"));
    ix.commands.send(IndexCommand::SetDirs(vec![dir(&a)])).unwrap();
    assert_eq!(ix.until_idle(), (0, 1));
    ix.commands.send(IndexCommand::SetDirs(vec![dir(&b)])).unwrap();
    assert_eq!(ix.until_idle(), (0, 1));
    assert_eq!(ix.library.keys().collect::<Vec<_>>(), [&b.join("2.slp")]);
    // Back to a: its cache entry was kept, nothing is read again.
    ix.commands
        .send(IndexCommand::SetDirs(vec![dir(&a), dir(&b)]))
        .unwrap();
    assert_eq!(ix.until_idle(), (2, 0));
    // The same folders again change nothing (no new scan).
    ix.commands
        .send(IndexCommand::SetDirs(vec![dir(&a), dir(&b)]))
        .unwrap();
    ix.commands.send(IndexCommand::Rescan).unwrap();
    assert_eq!(ix.until_idle(), (0, 0));
    ix.stop();
}

#[test]
fn a_replay_damaged_mid_file_is_corrected_when_read_whole() {
    let t = tempfile::tempdir().unwrap();
    let replays = t.path().join("Slippi");
    std::fs::create_dir_all(&replays).unwrap();
    let name = "broken-peppi-panic.slp";
    let path = replays.join(name);
    std::fs::copy(fixtures().join(name), &path).unwrap();
    let cache = t.path().join("library.sqlite3");
    let dirs = vec![ReplayDir {
        path: replays.clone(),
        recursive: true,
    }];
    let mut ix = Running::start(&cache);
    ix.commands.send(IndexCommand::SetDirs(dirs.clone())).unwrap();
    assert_eq!(ix.until_idle(), (0, 1));
    // The scan reads only the start and end, which look sound.
    let scanned = ix.library[&path].replay.clone().unwrap();
    assert_eq!(scanned.damaged, None);

    ix.commands.send(IndexCommand::ReadWhole(path.clone())).unwrap();
    ix.until("the corrected entry", |lib| {
        lib[&path].replay.as_ref().is_ok_and(|r| r.damaged.is_some())
    });
    let whole = ix.library[&path].replay.clone().unwrap();
    assert_eq!(whole.damaged, Some(svr_core::types::DamageKind::Corrupt));
    assert!(whole.last_frame < scanned.last_frame, "{whole:?}");
    // Files outside the library are left alone.
    ix.commands
        .send(IndexCommand::ReadWhole(fixtures().join(name)))
        .unwrap();
    ix.stop();

    // The correction is kept in the cache.
    let mut ix = Running::start(&cache);
    ix.commands.send(IndexCommand::SetDirs(dirs)).unwrap();
    assert_eq!(ix.until_idle(), (1, 0));
    assert_eq!(ix.library[&path].replay.as_ref().unwrap().damaged, whole.damaged);
    assert_eq!(ix.library.len(), 1);
    ix.stop();
}

/// Commands that arrive while the folders are being read: the rest of the replays still gets read.
#[test]
fn a_command_during_a_scan_doesnt_leave_replays_out() {
    const N: usize = 600; // more than two batches
    let t = tempfile::tempdir().unwrap();
    let replays = t.path().join("Slippi");
    std::fs::create_dir_all(&replays).unwrap();
    for i in 0..N {
        std::fs::write(replays.join(format!("{i}.slp")), b"not a replay").unwrap();
    }
    let dirs = vec![ReplayDir {
        path: replays.clone(),
        recursive: true,
    }];
    for second in [
        IndexCommand::ReadWhole(replays.join("0.slp")),
        IndexCommand::SetDirs(dirs.clone()), // (the settings were saved, with the same folders)
        IndexCommand::Rescan,
    ] {
        let what = format!("{second:?}");
        let mut ix = Running::start(&t.path().join(format!("{}.sqlite3", what.len())));
        ix.commands.send(IndexCommand::SetDirs(dirs.clone())).unwrap();
        ix.commands.send(second).unwrap();
        ix.until(&what, |l| l.len() == N);
        ix.stop();
    }
}
