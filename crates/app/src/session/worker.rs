//! The session worker (4.1): a background thread that reads and writes session files, so the
//! UI never waits on the disk. Before a session is written it fills in each replay's size and
//! SHA-256 (`svr_indexer::hash::Hasher`, cached in the library cache). It also keeps the
//! recovery file (autosave) and the recent-sessions list, both in the app's data folder.
//!
//! Paths (4.2): replays in the session file's folder (or under it) are written relative to it,
//! and resolved again when it's read. Every session opened (or recovered) has its replays
//! checked and the moved ones relinked ([`super::relink`]).

use super::relink::{self, Check, Located, Unfound};
use crossbeam_channel::{Receiver, Sender, unbounded};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use svr_core::session::{self, SessionFile};
use svr_core::types::ReplayRef;
use svr_indexer::hash::Hasher;
use uuid::Uuid;

/// Sessions listed under "Recent sessions".
pub const RECENT_LIMIT: usize = 10;
/// Sessions remembered: a student's page looks through them (10.2).
pub const KNOWN_LIMIT: usize = 300;

/// Where the worker keeps its files. Tests use a temporary folder.
#[derive(Clone, Debug)]
pub struct SessionPaths {
    /// The autosave of the open tabs, offered back after a crash.
    pub recovery: PathBuf,
    /// The recent-sessions list.
    pub recent: PathBuf,
    /// The library cache, which also stores replay hashes; `None` keeps them in memory.
    pub hash_cache: Option<PathBuf>,
    /// Where session packs are unpacked, a folder each (10.1).
    pub packs: PathBuf,
    /// The HQ renders, to put in a pack and take out of one; `None`: packs are without.
    pub renders: Option<PathBuf>,
}

impl SessionPaths {
    /// `~/.local/share/slippi-vod-review/` on Linux, `%APPDATA%\slippi-vod-review\data\` on
    /// Windows; the hashes go into the library cache next to the indexer's rows.
    pub fn platform_default() -> Option<Self> {
        let dirs = directories::ProjectDirs::from("", "", crate::APP_NAME)?;
        Some(Self {
            recovery: dirs.data_dir().join("recovery.json"),
            recent: dirs.data_dir().join("recent-sessions.json"),
            hash_cache: Some(dirs.cache_dir().join("library.sqlite3")),
            packs: dirs.data_dir().join("packs"),
            // (as `services` gives it to the Dolphin service)
            renders: Some(dirs.cache_dir().join("renders")),
        })
    }
}

/// UI → worker.
#[derive(Debug)]
pub enum Request {
    /// Fill in the replays' hashes and write `file` to `path`. `remember` adds it to the
    /// recent list. Answered with `Saved` or `SaveFailed` carrying the same `id`.
    Save {
        id: u64,
        path: PathBuf,
        file: SessionFile,
        remember: bool,
        /// Tabs whose replay wasn't found: they keep the hash they came with, whatever file is at its place now.
        unfound: Vec<Uuid>,
    },
    /// Read a session file and check its replays; answered with `Loaded` or `LoadFailed`.
    Load(PathBuf),
    /// The user picked `picked` for the first of `missing` (tab and replay); also looks for
    /// the others next to it. Answered with `Located`.
    Locate {
        picked: PathBuf,
        missing: Vec<(Uuid, ReplayRef)>,
    },
    /// Look for replays that weren't found again; `near` is the session file's folder, `more`
    /// replays the library just found. Answered with `Searched`.
    Search {
        unfound: Vec<Unfound>,
        near: Option<PathBuf>,
        more: Vec<PathBuf>,
        /// The user asked (else the library found replays that may be them).
        by_user: bool,
    },
    /// Write the recovery file (the open tabs, autosaved).
    WriteRecovery {
        recovery: Recovery,
        /// (as for `Save`)
        unfound: Vec<Uuid>,
    },
    /// Delete the recovery file (everything was saved or deliberately thrown away).
    ClearRecovery,
    /// Take a session off the recent list.
    ForgetRecent(PathBuf),
}

/// Worker → UI.
#[derive(Debug)]
pub enum Reply {
    /// `file` as written: with the replays' hashes and sizes (and full paths, also where the
    /// file has relative ones).
    Saved {
        id: u64,
        path: PathBuf,
        file: SessionFile,
    },
    SaveFailed {
        id: u64,
        path: PathBuf,
        error: String,
    },
    /// `file` with full paths, the moved replays relinked (`check` says which, and which
    /// weren't found).
    Loaded {
        path: PathBuf,
        file: SessionFile,
        check: Check,
    },
    LoadFailed {
        path: PathBuf,
        error: String,
    },
    /// Found at start: the tabs that were open when the app last stopped without saving
    /// (their replays checked like an opened session's).
    Recovery {
        recovery: Recovery,
        check: Check,
    },
    Located(Located),
    Searched {
        check: Check,
        by_user: bool,
    },
    /// The sessions known, newest first (sent at start and whenever the list changes).
    Recent(Vec<RecentSession>),
    /// Something went wrong that the user should know about (the recovery file can't be written).
    Warning(String),
}

/// The autosave of the open tabs.
#[derive(Clone, Debug, PartialEq)]
pub struct Recovery {
    /// RFC 3339.
    pub saved_at: String,
    /// The session file the tabs belong to, if they were opened from or saved to one.
    pub session_path: Option<PathBuf>,
    pub session: SessionFile,
}

/// The recovery file on disk. The session inside goes through the session migrations.
#[derive(Serialize, Deserialize)]
struct RecoveryFile {
    recovery_version: u32,
    saved_at: String,
    #[serde(default)]
    session_path: Option<PathBuf>,
    session: serde_json::Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecentSession {
    pub path: PathBuf,
    pub name: String,
    /// The file is there (it may have been moved or deleted since).
    pub exists: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct RecentFile {
    #[serde(default)]
    sessions: Vec<PathBuf>,
}

pub struct SessionWorker {
    tx: Option<Sender<Request>>,
    rx: Receiver<Reply>,
    thread: Option<JoinHandle<()>>,
}

impl SessionWorker {
    /// Start the thread. It first reports the recovery file (if there is one) and the recent
    /// list; `wake` is called after every reply.
    pub fn start(paths: SessionPaths, wake: impl Fn() + Send + 'static) -> Self {
        let (tx, requests) = unbounded();
        let (replies, rx) = unbounded();
        let thread = std::thread::Builder::new()
            .name("sessions".into())
            .spawn(move || run(paths, requests, replies, wake))
            .ok();
        Self {
            tx: Some(tx),
            rx,
            thread,
        }
    }

    pub fn send(&self, request: Request) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(request);
        }
    }

    /// Replies that arrived since the last call.
    pub fn poll(&self) -> Vec<Reply> {
        self.rx.try_iter().collect()
    }

    /// Wait for the next reply (tests).
    #[cfg(test)]
    pub fn recv(&self, timeout: std::time::Duration) -> Option<Reply> {
        self.rx.recv_timeout(timeout).ok()
    }

    /// Finish the requests sent so far, then stop the thread (the app is closing).
    pub fn shutdown(&mut self) {
        self.tx = None;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for SessionWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn run(paths: SessionPaths, requests: Receiver<Request>, replies: Sender<Reply>, wake: impl Fn()) {
    let send = |r: Reply| {
        let _ = replies.send(r);
        wake();
    };
    let mut hasher = Hasher::new(paths.hash_cache.as_deref());
    if let Some(mut recovery) = read_recovery(&paths.recovery) {
        let near = recovery.session_path.as_deref().map(session::base_dir);
        let check = relink::check(&mut hasher, &mut recovery.session, near.as_deref());
        send(Reply::Recovery { recovery, check });
    }
    let mut recent = read_recent(&paths.recent);
    send(Reply::Recent(list(&recent)));

    for request in requests {
        match request {
            Request::Save {
                id,
                path,
                mut file,
                remember,
                unfound,
            } => {
                fill_hashes(&mut hasher, &mut file, &unfound);
                match session::write(&path, &session::portable(&file, &path)) {
                    Ok(()) => {
                        send(Reply::Saved {
                            id,
                            path: path.clone(),
                            file,
                        });
                        if remember {
                            remember_path(&paths.recent, &mut recent, path);
                            send(Reply::Recent(list(&recent)));
                        }
                    }
                    Err(e) => send(Reply::SaveFailed {
                        id,
                        path,
                        error: e.to_string(),
                    }),
                }
            }
            Request::Load(path) => match session::read(&path) {
                Ok(mut file) => {
                    // Relative replay paths need the session's full path.
                    let path = std::path::absolute(&path).unwrap_or(path);
                    session::resolve(&mut file, &path);
                    let check = relink::check(&mut hasher, &mut file, Some(&session::base_dir(&path)));
                    send(Reply::Loaded {
                        path: path.clone(),
                        file,
                        check,
                    });
                    remember_path(&paths.recent, &mut recent, path);
                    send(Reply::Recent(list(&recent)));
                }
                Err(e) => send(Reply::LoadFailed {
                    path,
                    error: e.to_string(),
                }),
            },
            Request::Locate { picked, missing } => {
                send(Reply::Located(relink::locate(&mut hasher, &picked, &missing)));
            }
            Request::Search {
                unfound,
                near,
                more,
                by_user,
            } => {
                let check = relink::search(&mut hasher, unfound, near.as_deref(), &more);
                send(Reply::Searched { check, by_user });
            }
            Request::WriteRecovery {
                recovery: mut r,
                unfound,
            } => {
                fill_hashes(&mut hasher, &mut r.session, &unfound);
                if let Err(e) = write_recovery(&paths.recovery, &r) {
                    send(Reply::Warning(format!("Couldn't write the autosave: {e}")));
                }
            }
            Request::ClearRecovery => {
                let _ = std::fs::remove_file(&paths.recovery);
            }
            Request::ForgetRecent(path) => {
                recent.retain(|p| *p != path);
                let _ = write_recent(&paths.recent, &recent);
                send(Reply::Recent(list(&recent)));
            }
        }
    }
}

/// Give every replay its current size and hash. A replay that can't be read keeps what the
/// tab knew about it (from the session it was opened from), so saving never loses the hash
/// that relinking (4.2) needs. Nor does a tab of `unfound`, which has another replay at its place.
fn fill_hashes(hasher: &mut Hasher, file: &mut SessionFile, unfound: &[Uuid]) {
    for tab in file.tabs.iter_mut().filter(|t| !unfound.contains(&t.id)) {
        if let Ok(r) = hasher.replay_ref(&tab.replay.path) {
            tab.replay = r;
        }
    }
}

fn read_recovery(path: &Path) -> Option<Recovery> {
    let bytes = std::fs::read(path).ok()?;
    let f: RecoveryFile = serde_json::from_slice(&bytes).ok()?;
    let session = session::migrate(f.session).ok()?;
    Some(Recovery {
        saved_at: f.saved_at,
        session_path: f.session_path,
        session,
    })
}

fn write_recovery(path: &Path, r: &Recovery) -> std::io::Result<()> {
    let f = RecoveryFile {
        recovery_version: 1,
        saved_at: r.saved_at.clone(),
        session_path: r.session_path.clone(),
        session: serde_json::to_value(&r.session).map_err(std::io::Error::other)?,
    };
    let json = serde_json::to_vec(&f).map_err(std::io::Error::other)?;
    session::write_atomic(path, &json)
}

fn read_recent(path: &Path) -> Vec<PathBuf> {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<RecentFile>(&b).ok())
        .map(|f| f.sessions)
        .unwrap_or_default()
}

fn write_recent(path: &Path, recent: &[PathBuf]) -> std::io::Result<()> {
    let f = RecentFile {
        sessions: recent.to_vec(),
    };
    let json = serde_json::to_vec_pretty(&f).map_err(std::io::Error::other)?;
    session::write_atomic(path, &json)
}

fn remember_path(file: &Path, recent: &mut Vec<PathBuf>, path: PathBuf) {
    push_recent(recent, path);
    // Only a convenience: the list is simply not updated on disk if this fails.
    let _ = write_recent(file, recent);
}

/// Put `path` first, without duplicates, keeping at most [`KNOWN_LIMIT`].
fn push_recent(recent: &mut Vec<PathBuf>, path: PathBuf) {
    recent.retain(|p| *p != path);
    recent.insert(0, path);
    recent.truncate(KNOWN_LIMIT);
}

fn list(recent: &[PathBuf]) -> Vec<RecentSession> {
    recent
        .iter()
        .map(|p| RecentSession {
            path: p.clone(),
            name: session::name_from_path(p),
            exists: p.is_file(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use svr_core::types::{ReplayRef, ViewState, ViewerTabState};
    use uuid::Uuid;

    const WAIT: Duration = Duration::from_secs(10);

    fn fixture(name: &str) -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../test/fixtures")
            .join(name)
    }

    fn paths(dir: &Path) -> SessionPaths {
        SessionPaths {
            recovery: dir.join("data/recovery.json"),
            recent: dir.join("data/recent-sessions.json"),
            hash_cache: Some(dir.join("cache/library.sqlite3")),
            packs: dir.join("data/packs"),
            renders: None,
        }
    }

    fn tab(replay: PathBuf) -> ViewerTabState {
        ViewerTabState {
            id: Uuid::new_v4(),
            title: "t".into(),
            custom_title: false,
            replay: ReplayRef {
                path: replay,
                sha256: String::new(),
                size: 0,
            },
            markers: Vec::new(),
            layers: Vec::new(),
            reviews: Vec::new(),
            view: ViewState::default(),
        }
    }

    fn file(tabs: Vec<ViewerTabState>) -> SessionFile {
        SessionFile {
            schema_version: session::SCHEMA_VERSION,
            name: "lesson".into(),
            tabs,
            active_tab: None,
            created_at: "2026-12-08T10:00:00Z".into(),
            updated_at: "2026-12-08T10:00:00Z".into(),
        }
    }

    /// The replies that come at start, without a recovery file: the (empty) recent list.
    fn started(w: &SessionWorker) {
        assert!(matches!(w.recv(WAIT), Some(Reply::Recent(r)) if r.is_empty()));
    }

    #[test]
    fn save_fills_in_hashes_and_load_reads_it_back() {
        let t = tempfile::tempdir().unwrap();
        let w = SessionWorker::start(paths(t.path()), || {});
        started(&w);
        let replay = fixture("ko-fd-puff-falcon-v3.20.slp");
        let mut missing = tab(t.path().join("gone.slp"));
        missing.replay.sha256 = "ab".repeat(32);
        missing.replay.size = 9;
        let session = t.path().join("lesson.svrsession");
        w.send(Request::Save {
            id: 7,
            path: session.clone(),
            file: file(vec![tab(replay.clone()), missing.clone()]),
            remember: true,
            unfound: Vec::new(),
        });
        let saved = match w.recv(WAIT) {
            Some(Reply::Saved { id: 7, path, file }) if path == session => file,
            other => panic!("{other:?}"),
        };
        let r = &saved.tabs[0].replay;
        assert_eq!(r.size, std::fs::metadata(&replay).unwrap().len());
        assert_eq!(r.sha256, svr_indexer::hash::sha256_hex(&replay).unwrap());
        assert_eq!(
            saved.tabs[1].replay, missing.replay,
            "kept for a replay that's gone"
        );
        match w.recv(WAIT) {
            Some(Reply::Recent(r)) => {
                assert_eq!(r.len(), 1);
                assert_eq!(
                    (r[0].path.clone(), r[0].name.as_str(), r[0].exists),
                    (session.clone(), "lesson", true)
                );
            }
            other => panic!("{other:?}"),
        }

        w.send(Request::Load(session.clone()));
        match w.recv(WAIT) {
            Some(Reply::Loaded { path, file, check }) => {
                assert_eq!(path, session);
                assert_eq!(file, saved);
                assert!(check.relinked.is_empty());
                assert_eq!(check.unfound.len(), 1, "gone.slp");
                assert_eq!(check.unfound[0].tab, missing.id);
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(w.recv(WAIT), Some(Reply::Recent(r)) if r.len() == 1));

        w.send(Request::Load(t.path().join("nope.svrsession")));
        assert!(matches!(w.recv(WAIT), Some(Reply::LoadFailed { .. })));
        w.send(Request::Save {
            id: 8,
            path: t.path().join("lesson.svrsession/inside"),
            file: file(Vec::new()),
            remember: true,
            unfound: Vec::new(),
        });
        assert!(matches!(w.recv(WAIT), Some(Reply::SaveFailed { id: 8, .. })));
    }

    #[test]
    fn recovery_is_offered_on_the_next_start_until_cleared() {
        let t = tempfile::tempdir().unwrap();
        let mut w = SessionWorker::start(paths(t.path()), || {});
        started(&w);
        let r = Recovery {
            saved_at: "2026-12-08T12:00:00Z".into(),
            session_path: Some(t.path().join("lesson.svrsession")),
            session: file(vec![tab(fixture("ko-fd-puff-falcon-v3.20.slp"))]),
        };
        w.send(Request::WriteRecovery {
            recovery: r.clone(),
            unfound: Vec::new(),
        });
        w.shutdown(); // finishes the write first

        let mut w = SessionWorker::start(paths(t.path()), || {});
        let found = match w.recv(WAIT) {
            Some(Reply::Recovery { recovery, check }) => {
                assert_eq!(check, Check::default());
                recovery
            }
            other => panic!("{other:?}"),
        };
        assert_eq!(found.session_path, r.session_path);
        assert_eq!(found.saved_at, r.saved_at);
        assert_eq!(found.session.tabs.len(), 1);
        assert_eq!(
            found.session.tabs[0].replay.sha256.len(),
            64,
            "hashed like a save"
        );
        started(&w);
        w.send(Request::ClearRecovery);
        w.shutdown();

        let w = SessionWorker::start(paths(t.path()), || {});
        started(&w);
        assert!(!t.path().join("data/recovery.json").exists());
    }

    #[test]
    fn the_recent_list_is_newest_first_without_duplicates() {
        let mut r: Vec<PathBuf> = Vec::new();
        for i in 0..KNOWN_LIMIT + 2 {
            push_recent(&mut r, format!("{i}.svrsession").into());
        }
        assert_eq!(r.len(), KNOWN_LIMIT);
        assert_eq!(r[0], PathBuf::from("301.svrsession"));
        push_recent(&mut r, "5.svrsession".into());
        assert_eq!(r[0], PathBuf::from("5.svrsession"));
        assert_eq!(r.len(), KNOWN_LIMIT);
        assert_eq!(
            r.iter()
                .filter(|p| p.as_path() == Path::new("5.svrsession"))
                .count(),
            1
        );

        let t = tempfile::tempdir().unwrap();
        let p = paths(t.path());
        write_recent(&p.recent, &r).unwrap();
        let w = SessionWorker::start(p, || {});
        match w.recv(WAIT) {
            Some(Reply::Recent(list)) => {
                assert_eq!(list.len(), KNOWN_LIMIT);
                assert_eq!(list[0].name, "5");
                assert!(!list[0].exists);
            }
            other => panic!("{other:?}"),
        }
        w.send(Request::ForgetRecent("5.svrsession".into()));
        assert!(
            matches!(w.recv(WAIT), Some(Reply::Recent(l)) if l.len() == KNOWN_LIMIT - 1 && l[0].name == "301")
        );
    }
}
