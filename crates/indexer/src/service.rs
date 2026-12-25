//! The indexer loop: scans the configured folders, reads new and changed replays on a thread pool,
//! keeps the SQLite cache, and watches the folders for changes. It talks only through
//! [`IndexCommand`]s in and [`IndexEvent`]s out, so the app runs it on a background thread.

use crate::cache::Cache;
use crate::summary::summarize;
use crate::walk::{FoundReplay, is_replay_file, list_replays, mtime_ms};
use crossbeam_channel::{Receiver, Sender, TryRecvError, select, unbounded};
use notify::event::{CreateKind, ModifyKind};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use svr_core::msg::{IndexCommand, IndexEvent};
use svr_core::settings::ReplayDir;
use svr_core::types::LibraryEntry;

pub struct IndexerConfig {
    /// The cache file; `None` keeps the cache in memory (tests, or no cache folder).
    pub cache_path: Option<PathBuf>,
    /// Threads for reading replays. Leave a core for the UI.
    pub threads: usize,
    /// A changed file is read once it has been quiet this long (Slippi writes a replay for the
    /// whole game, so it is read when the game ends).
    pub debounce: Duration,
}

impl Default for IndexerConfig {
    fn default() -> Self {
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        Self {
            cache_path: None,
            threads: cores.saturating_sub(1).max(1),
            debounce: Duration::from_millis(1500),
        }
    }
}

/// Files read per batch: the UI gets results and progress after each one, and a new command
/// (other folders) interrupts the scan between batches.
const BATCH: usize = 256;

/// Read one replay file into a library entry. Never panics: unreadable files become `Err`.
pub fn read_entry(f: &FoundReplay) -> LibraryEntry {
    LibraryEntry {
        path: f.path.clone(),
        size: f.size,
        mtime_ms: f.mtime_ms,
        replay: svr_replay::read_overview(&f.path)
            .map(|o| summarize(&o))
            .map_err(|e| e.to_string()),
    }
}

/// [`read_entry`] from the whole file ([`IndexCommand::ReadWhole`]).
fn read_whole_entry(f: &FoundReplay) -> LibraryEntry {
    LibraryEntry {
        path: f.path.clone(),
        size: f.size,
        mtime_ms: f.mtime_ms,
        replay: svr_replay::read_whole_overview(&f.path)
            .map(|o| summarize(&o))
            .map_err(|e| e.to_string()),
    }
}

/// Whether `file` belongs to one of the folders (directly, or below a recursive one).
fn covered(dirs: &[ReplayDir], file: &Path) -> bool {
    file.parent()
        .is_some_and(|parent| dirs.iter().any(|d| d.covers(parent)))
}

enum Flow {
    Done,
    /// A command arrived mid-scan; handle it next.
    Interrupted(IndexCommand),
    Shutdown,
}

struct Indexer<'a> {
    cache: Cache,
    /// Everything in the cache (also files of folders that are no longer configured, so adding
    /// a folder back is instant).
    known: HashMap<PathBuf, LibraryEntry>,
    dirs: Vec<ReplayDir>,
    scanned: bool,
    pool: rayon::ThreadPool,
    debounce: Duration,
    watcher: Option<RecommendedWatcher>,
    fs_tx: Sender<notify::Result<notify::Event>>,
    fs_rx: Receiver<notify::Result<notify::Event>>,
    /// Changed files and when they may be read.
    pending: HashMap<PathBuf, Instant>,
    /// A folder was created, moved or deleted: look at everything again at this time.
    rescan_at: Option<Instant>,
    cache_warned: bool,
    emit: &'a dyn Fn(IndexEvent),
}

/// Run until the command channel closes.
pub fn run(config: IndexerConfig, commands: Receiver<IndexCommand>, emit: &dyn Fn(IndexEvent)) {
    let opened = match &config.cache_path {
        Some(p) => Cache::open(p).map_err(|e| {
            format!(
                "The library cache at {} can't be used ({e}); replays are re-read on every start.",
                p.display()
            )
        }),
        None => Cache::in_memory(),
    };
    let cache = match opened {
        Ok(c) => c,
        Err(warning) => {
            emit(IndexEvent::Warning(warning));
            match Cache::in_memory() {
                Ok(c) => c,
                Err(e) => {
                    emit(IndexEvent::Warning(format!(
                        "The replay library can't be indexed: {e}"
                    )));
                    return;
                }
            }
        }
    };
    let known = cache.load_all().unwrap_or_default();
    let pool = match rayon::ThreadPoolBuilder::new()
        .num_threads(config.threads)
        .thread_name(|i| format!("svc-index-{i}"))
        .build()
    {
        Ok(p) => p,
        Err(e) => {
            emit(IndexEvent::Warning(format!(
                "The replay library can't be indexed: {e}"
            )));
            return;
        }
    };
    let (fs_tx, fs_rx) = unbounded();
    let mut ix = Indexer {
        cache,
        known,
        dirs: Vec::new(),
        scanned: false,
        pool,
        debounce: config.debounce,
        watcher: None,
        fs_tx,
        fs_rx,
        pending: HashMap::new(),
        rescan_at: None,
        cache_warned: false,
        emit,
    };
    let mut next: Option<IndexCommand> = None;
    loop {
        let command = match next.take() {
            Some(c) => Some(c),
            None => {
                let timeout = ix.next_deadline().map_or(Duration::from_secs(3600), |d| {
                    d.saturating_duration_since(Instant::now())
                });
                let fs_rx = ix.fs_rx.clone();
                select! {
                    recv(commands) -> c => match c {
                        Ok(c) => Some(c),
                        Err(_) => return,
                    },
                    recv(fs_rx) -> ev => {
                        if let Ok(Ok(ev)) = ev {
                            ix.on_fs_event(ev);
                        }
                        None
                    },
                    default(timeout) => None,
                }
            }
        };
        let flow = match command {
            Some(IndexCommand::SetDirs(dirs)) => {
                if dirs == ix.dirs && ix.scanned {
                    Flow::Done
                } else {
                    ix.dirs = dirs;
                    ix.rewatch();
                    ix.scan(true, &commands)
                }
            }
            Some(IndexCommand::Rescan) => ix.scan(false, &commands),
            Some(IndexCommand::ReadWhole(path)) => {
                ix.read_whole(path);
                Flow::Done
            }
            None => ix.handle_due(&commands),
        };
        match flow {
            Flow::Done => {}
            Flow::Interrupted(c) => {
                next = Some(c);
                // What the scan hadn't read yet is read after the command (unless that scans itself).
                ix.rescan_at = Some(Instant::now());
            }
            Flow::Shutdown => return,
        }
    }
}

impl Indexer<'_> {
    fn emit(&self, e: IndexEvent) {
        (self.emit)(e);
    }

    fn next_deadline(&self) -> Option<Instant> {
        self.pending.values().copied().chain(self.rescan_at).min()
    }

    /// Watch the configured folders (replaces the previous watcher).
    fn rewatch(&mut self) {
        self.watcher = None;
        let tx = self.fs_tx.clone();
        let mut watcher = match notify::recommended_watcher(move |res| {
            let _ = tx.send(res);
        }) {
            Ok(w) => w,
            Err(e) => {
                self.emit(IndexEvent::Warning(format!(
                    "New replays won't appear by themselves (file watching failed: {e})."
                )));
                return;
            }
        };
        for d in &self.dirs {
            if !d.path.is_dir() {
                continue; // the settings window shows missing folders
            }
            let mode = if d.recursive {
                RecursiveMode::Recursive
            } else {
                RecursiveMode::NonRecursive
            };
            if let Err(e) = watcher.watch(&d.path, mode) {
                self.emit(IndexEvent::Warning(format!(
                    "New replays in {} won't appear by themselves ({e}).",
                    d.path.display()
                )));
            }
        }
        self.watcher = Some(watcher);
    }

    fn on_fs_event(&mut self, ev: notify::Event) {
        let at = Instant::now() + self.debounce;
        if ev.need_rescan() {
            self.rescan_at = Some(at); // the system dropped events: which files changed isn't known
        }
        let folder_change = matches!(
            ev.kind,
            EventKind::Remove(_)
                | EventKind::Modify(ModifyKind::Name(_))
                | EventKind::Create(CreateKind::Folder)
        );
        for path in ev.paths {
            if is_replay_file(&path) {
                self.pending.insert(path, at);
            } else if folder_change {
                self.rescan_at = Some(at);
            }
        }
    }

    fn drain_fs_events(&mut self) {
        while let Ok(ev) = self.fs_rx.try_recv() {
            if let Ok(ev) = ev {
                self.on_fs_event(ev);
            }
        }
    }

    fn save(&mut self, entries: &[LibraryEntry]) {
        for e in entries {
            self.known.insert(e.path.clone(), e.clone());
        }
        if let Err(e) = self.cache.upsert(entries)
            && !self.cache_warned
        {
            self.cache_warned = true;
            self.emit(IndexEvent::Warning(format!(
                "The library cache can't be written ({e})."
            )));
        }
    }

    fn forget(&mut self, paths: &[PathBuf]) {
        for p in paths {
            self.known.remove(p);
        }
        let _ = self.cache.remove(paths);
    }

    /// Look at every configured folder. `reset`: send the whole library first (the folders
    /// changed); otherwise only what changed.
    fn scan(&mut self, reset: bool, commands: &Receiver<IndexCommand>) -> Flow {
        self.rescan_at = None;
        let found = list_replays(&self.dirs);
        let found_paths: HashSet<&Path> = found.iter().map(|f| f.path.as_path()).collect();

        // Files that are gone, in folders that are there (an unplugged drive keeps its cache).
        let live: Vec<ReplayDir> = self.dirs.iter().filter(|d| d.path.is_dir()).cloned().collect();
        let gone: Vec<PathBuf> = self
            .known
            .keys()
            .filter(|p| covered(&live, p) && !found_paths.contains(p.as_path()))
            .cloned()
            .collect();
        self.forget(&gone);

        let mut present = Vec::new();
        let mut to_read = Vec::new();
        for f in found {
            match self.known.get(&f.path) {
                Some(e) if e.size == f.size && e.mtime_ms == f.mtime_ms => {
                    if reset {
                        present.push(e.clone());
                    }
                }
                _ => to_read.push(f),
            }
        }
        if reset {
            self.emit(IndexEvent::Reset(present));
        } else if !gone.is_empty() {
            self.emit(IndexEvent::Removed(gone));
        }
        self.scanned = true;

        let total = to_read.len();
        self.emit(IndexEvent::Progress { done: 0, total });
        let mut done = 0;
        for batch in to_read.chunks(BATCH) {
            match commands.try_recv() {
                Ok(c) => {
                    self.emit(IndexEvent::Progress { done: total, total });
                    return Flow::Interrupted(c);
                }
                Err(TryRecvError::Disconnected) => return Flow::Shutdown,
                Err(TryRecvError::Empty) => {}
            }
            let entries: Vec<LibraryEntry> = self.pool.install(|| batch.par_iter().map(read_entry).collect());
            self.save(&entries);
            done += entries.len();
            self.emit(IndexEvent::Upserted(entries));
            self.emit(IndexEvent::Progress { done, total });
            self.drain_fs_events();
        }
        Flow::Done
    }

    /// Read the files that have been quiet long enough, and rescan when a folder changed.
    /// Correct a library entry from the whole file. Only for a replay in the library whose file
    /// hasn't changed since it was read (a changed one is read again by the watcher anyway).
    fn read_whole(&mut self, path: PathBuf) {
        let Some(known) = self.known.get(&path) else {
            return;
        };
        if !covered(&self.dirs, &path) {
            return;
        }
        let Ok(m) = std::fs::metadata(&path) else { return };
        let f = FoundReplay {
            size: m.len(),
            mtime_ms: mtime_ms(&m),
            path,
        };
        if (known.size, known.mtime_ms) != (f.size, f.mtime_ms) {
            return;
        }
        let entry = read_whole_entry(&f);
        if self.known.get(&f.path) == Some(&entry) {
            return;
        }
        let entries = vec![entry];
        self.save(&entries);
        self.emit(IndexEvent::Upserted(entries));
    }

    fn handle_due(&mut self, commands: &Receiver<IndexCommand>) -> Flow {
        let now = Instant::now();
        if self.rescan_at.is_some_and(|t| t <= now) {
            self.pending.clear();
            return self.scan(false, commands);
        }
        let due: Vec<PathBuf> = self
            .pending
            .iter()
            .filter(|(_, t)| **t <= now)
            .map(|(p, _)| p.clone())
            .collect();
        if due.is_empty() {
            return Flow::Done;
        }
        let mut changed = Vec::new();
        let mut removed = Vec::new();
        for path in due {
            self.pending.remove(&path);
            if !covered(&self.dirs, &path) {
                continue;
            }
            match std::fs::metadata(&path) {
                Ok(m) if m.is_file() => {
                    let f = FoundReplay {
                        size: m.len(),
                        mtime_ms: mtime_ms(&m),
                        path,
                    };
                    let unchanged = self
                        .known
                        .get(&f.path)
                        .is_some_and(|e| e.size == f.size && e.mtime_ms == f.mtime_ms);
                    if !unchanged {
                        changed.push(f);
                    }
                }
                _ => {
                    if self.known.contains_key(&path) {
                        removed.push(path);
                    }
                }
            }
        }
        if !changed.is_empty() {
            let entries: Vec<LibraryEntry> =
                self.pool.install(|| changed.par_iter().map(read_entry).collect());
            self.save(&entries);
            self.emit(IndexEvent::Upserted(entries));
        }
        if !removed.is_empty() {
            self.forget(&removed);
            self.emit(IndexEvent::Removed(removed));
        }
        Flow::Done
    }
}
