//! Settings service: loads, migrates and atomically saves the settings file. The schema,
//! validation and migration are in `svr_core::settings`.

use super::EventSink;
use crossbeam_channel::{Receiver, Sender};
use std::io::Write;
use std::path::{Path, PathBuf};
use svr_core::msg::{Event, IndexCommand, SettingsCommand, SettingsEvent};
use svr_core::settings::{
    LauncherSettings, MigrateError, ReplayDir, Settings, migrate, parse_launcher_settings,
};

pub struct SettingsStore {
    path: PathBuf,
    launcher_path: Option<PathBuf>,
    /// Set when the file must not be overwritten (written by a newer app version).
    read_only: Option<String>,
}

impl SettingsStore {
    pub fn new(path: PathBuf, launcher_path: Option<PathBuf>) -> Self {
        Self {
            path,
            launcher_path,
            read_only: None,
        }
    }

    /// Load the settings. Never fails: problems become warnings and defaults are used.
    pub fn load(&mut self) -> (Settings, Vec<String>) {
        let mut warnings = Vec::new();
        let text = match std::fs::read_to_string(&self.path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return self.first_run(),
            Err(e) => {
                let msg = format!(
                    "Couldn't read {}: {e}. Using defaults; changes won't be saved.",
                    self.path.display()
                );
                self.read_only = Some(msg.clone());
                return (Settings::default(), vec![msg]);
            }
        };
        let parsed = serde_json::from_str::<serde_json::Value>(&text)
            .map_err(|e| MigrateError::Invalid(e.to_string()))
            .and_then(migrate);
        match parsed {
            Ok(s) => (s, warnings),
            Err(MigrateError::TooNew(v)) => {
                let msg = format!(
                    "{} was written by a newer version of the app (schema {v}). Using defaults; it won't be overwritten.",
                    self.path.display()
                );
                self.read_only = Some(msg.clone());
                warnings.push(msg);
                (Settings::default(), warnings)
            }
            Err(e) => {
                let backup = backup_path(&self.path);
                match std::fs::rename(&self.path, &backup) {
                    Ok(()) => warnings.push(format!(
                        "Settings were unreadable ({e}) and have been reset. The old file is at {}.",
                        backup.display()
                    )),
                    Err(be) => {
                        let msg = format!(
                            "Settings are unreadable ({e}) and couldn't be backed up ({be}). Using defaults; changes won't be saved."
                        );
                        self.read_only = Some(msg.clone());
                        warnings.push(msg);
                    }
                }
                (Settings::default(), warnings)
            }
        }
    }

    /// Slippi Launcher's settings, if it's installed.
    fn launcher(&self) -> Option<LauncherSettings> {
        let text = std::fs::read_to_string(self.launcher_path.as_deref()?).ok()?;
        parse_launcher_settings(&text)
    }

    /// No settings file yet: defaults, prefilled from Slippi Launcher, saved right away.
    fn first_run(&mut self) -> (Settings, Vec<String>) {
        let mut settings = Settings::default();
        if let Some(l) = self.launcher() {
            settings.prefill_from_launcher(&l);
        }
        let warnings = match self.save(&settings) {
            Ok(()) => Vec::new(),
            Err(e) => vec![format!("Couldn't save settings to {}: {e}", self.path.display())],
        };
        (settings, warnings)
    }

    /// Write atomically: a temp file in the same folder, flushed to disk, then renamed over the old one.
    pub fn save(&self, settings: &Settings) -> std::io::Result<()> {
        if let Some(reason) = &self.read_only {
            return Err(std::io::Error::other(reason.clone()));
        }
        let dir = self.path.parent().unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)?;
        let json = serde_json::to_vec_pretty(settings).map_err(std::io::Error::other)?;
        let tmp = self
            .path
            .with_extension(format!("json.tmp-{}", std::process::id()));
        let result = (|| {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(&json)?;
            f.write_all(b"\n")?;
            f.sync_all()?;
            drop(f);
            std::fs::rename(&tmp, &self.path)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        result
    }
}

fn backup_path(path: &Path) -> PathBuf {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    path.with_extension(format!("json.corrupt-{secs}"))
}

/// The service loop. Loads lazily on the first command so startup stays instant.
pub fn run(
    mut store: SettingsStore,
    commands: Receiver<SettingsCommand>,
    sink: EventSink,
    index: Sender<IndexCommand>,
) {
    let mut current: Option<Settings> = None;
    // The folders the indexer was last told about.
    let mut indexed: Option<Vec<ReplayDir>> = None;
    let mut pending_warnings = Vec::new();
    for cmd in commands {
        if current.is_none() {
            let (s, w) = store.load();
            current = Some(s);
            pending_warnings = w;
        }
        match cmd {
            SettingsCommand::Get => {}
            SettingsCommand::Update(new) => {
                let new = new.sanitize();
                if let Err(e) = store.save(&new) {
                    sink.send(Event::Settings(SettingsEvent::SaveFailed(e.to_string())));
                    continue;
                }
                current = Some(new);
            }
            SettingsCommand::CheckReplayDirs => {
                if let Some(settings) = &current {
                    check_replay_dirs(settings.replay_dirs.clone(), &sink);
                }
                continue;
            }
        }
        if let Some(settings) = &current {
            let warnings = std::mem::take(&mut pending_warnings);
            // Read each time: the disc may have been set in the Launcher since.
            crate::app::disc::remember_launchers(store.launcher().and_then(|l| l.iso_path));
            sink.send(Event::Settings(SettingsEvent::Loaded {
                settings: settings.clone(),
                warnings,
            }));
            check_replay_dirs(settings.replay_dirs.clone(), &sink);
            if indexed.as_ref() != Some(&settings.replay_dirs) {
                indexed = Some(settings.replay_dirs.clone());
                let _ = index.send(IndexCommand::SetDirs(settings.replay_dirs.clone()));
            }
        }
    }
}

/// Count the replays in each folder on a short-lived thread, so a slow or sleeping drive never
/// holds up loading or saving. Results arrive one folder at a time.
fn check_replay_dirs(dirs: Vec<ReplayDir>, sink: &EventSink) {
    if dirs.is_empty() {
        return;
    }
    let thread_sink = sink.clone();
    let spawned = std::thread::Builder::new()
        .name("svc-dircheck".into())
        .spawn(move || {
            for dir in dirs {
                let status = svr_indexer::check_replay_dir(&dir);
                thread_sink.send(Event::Settings(SettingsEvent::ReplayDirChecked { dir, status }));
            }
        });
    if let Err(e) = spawned {
        sink.send(Event::Settings(SettingsEvent::SaveFailed(format!(
            "couldn't start the folder check: {e}"
        ))));
    }
}

#[cfg(test)]
mod tests {
    use super::super::{ServiceConfig, Services};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;
    use svr_core::msg::{Command, Event, SettingsCommand, SettingsEvent};
    use svr_core::settings::{ReplayDir, ReplayDirStatus, Settings};

    fn start(dir: &std::path::Path) -> Services {
        let config = ServiceConfig {
            settings_path: dir.join("cfg").join("settings.json"),
            launcher_settings_path: Some(dir.join("launcher-settings")),
            index_cache_path: None,
            dolphin: svr_dolphin::DolphinConfig {
                data_dir: dir.join("dolphin"),
                config_dir: None,
                launcher_settings: None,
                render_cache: dir.join("renders"),
            },
        };
        Services::start(config, Arc::new(|| {})).unwrap()
    }

    /// The next event that isn't a folder check (those arrive in the background, see the
    /// folder-check test).
    fn next(services: &Services) -> Event {
        loop {
            match services.recv_timeout(Duration::from_secs(5)) {
                Some(Event::Settings(SettingsEvent::ReplayDirChecked { .. }) | Event::Index(_)) => {}
                Some(e) => return e,
                None => panic!("no settings event"),
            }
        }
    }

    fn get(services: &Services) -> Event {
        services.send(Command::Settings(SettingsCommand::Get));
        next(services)
    }

    fn loaded(e: Event) -> (Settings, Vec<String>) {
        match e {
            Event::Settings(SettingsEvent::Loaded { settings, warnings }) => (settings, warnings),
            other => panic!("unexpected event {other:?}"),
        }
    }

    #[test]
    fn get_settings_round_trip_with_launcher_prefill_and_persistence() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("launcher-settings"),
            r#"{"settings": {"rootSlpPath": "/replays", "isoPath": "/melee.iso"}}"#,
        )
        .unwrap();

        let services = start(dir.path());
        let (s, warnings) = loaded(get(&services));
        assert!(warnings.is_empty(), "{warnings:?}");
        assert_eq!(
            s.replay_dirs,
            vec![ReplayDir {
                path: "/replays".into(),
                recursive: true
            }]
        );
        assert_eq!(s.iso_path, Some(PathBuf::from("/melee.iso")));

        let mut changed = s.clone();
        changed.replay_dirs.push(ReplayDir {
            path: "/more".into(),
            recursive: false,
        });
        changed.replay_dirs.push(ReplayDir {
            path: "/more".into(),
            recursive: false,
        }); // sanitized away
        services.send(Command::Settings(SettingsCommand::Update(changed)));
        let (s2, _) = loaded(next(&services));
        assert_eq!(s2.replay_dirs.len(), 2);
        services.shutdown();

        // A new start (= app restart) reads the saved file, not the launcher's.
        std::fs::remove_file(dir.path().join("launcher-settings")).unwrap();
        let services = start(dir.path());
        assert_eq!(loaded(get(&services)).0, s2);
        services.shutdown();
        assert!(
            !dir.path()
                .join("cfg")
                .read_dir()
                .unwrap()
                .any(|e| { e.unwrap().file_name().to_string_lossy().contains("tmp") })
        );
    }

    #[test]
    fn corrupt_file_is_backed_up_and_reset() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("cfg")).unwrap();
        std::fs::write(dir.path().join("cfg/settings.json"), "{ not json").unwrap();
        let services = start(dir.path());
        let (s, warnings) = loaded(get(&services));
        assert_eq!(s, Settings::default());
        assert_eq!(warnings.len(), 1);
        let backups: Vec<_> = dir
            .path()
            .join("cfg")
            .read_dir()
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .contains("corrupt")
            })
            .collect();
        assert_eq!(backups.len(), 1);
        // Warnings are reported once.
        assert!(loaded(get(&services)).1.is_empty());
        services.shutdown();
    }

    #[test]
    fn newer_file_is_never_overwritten() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("cfg")).unwrap();
        let newer = r#"{"schema_version": 999, "replay_dirs": []}"#;
        std::fs::write(dir.path().join("cfg/settings.json"), newer).unwrap();
        let services = start(dir.path());
        let (_, warnings) = loaded(get(&services));
        assert_eq!(warnings.len(), 1);
        services.send(Command::Settings(SettingsCommand::Update(Settings::default())));
        assert!(matches!(
            next(&services),
            Event::Settings(SettingsEvent::SaveFailed(_))
        ));
        services.shutdown();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("cfg/settings.json")).unwrap(),
            newer
        );
    }

    #[test]
    fn replay_folders_are_checked_after_load_and_on_request() {
        let dir = tempfile::tempdir().unwrap();
        let replays = dir.path().join("replays");
        std::fs::create_dir_all(replays.join("2026-12")).unwrap();
        std::fs::write(replays.join("2026-12/Game_1.slp"), b"").unwrap();
        std::fs::write(replays.join("Game_2.slp"), b"").unwrap();
        let services = start(dir.path());
        let (mut s, _) = loaded(get(&services));
        s.replay_dirs = vec![
            ReplayDir {
                path: replays.clone(),
                recursive: true,
            },
            ReplayDir {
                path: dir.path().join("unplugged"),
                recursive: true,
            },
        ];
        services.send(Command::Settings(SettingsCommand::Update(s)));

        // Collect folder checks until both folders were reported (Loaded comes first).
        let mut checked = std::collections::HashMap::new();
        let mut saw_loaded = false;
        while checked.len() < 2 {
            match services
                .recv_timeout(Duration::from_secs(5))
                .expect("folder check")
            {
                Event::Settings(SettingsEvent::Loaded { .. }) => saw_loaded = true,
                Event::Settings(SettingsEvent::ReplayDirChecked { dir, status }) => {
                    assert!(saw_loaded, "check before Loaded");
                    checked.insert(dir.path, status);
                }
                Event::Index(_) => {}
                other => panic!("unexpected {other:?}"),
            }
        }
        assert_eq!(
            checked[&replays],
            ReplayDirStatus::Ok {
                replays: 2,
                unreadable_subdirs: 0
            }
        );
        assert_eq!(checked[&dir.path().join("unplugged")], ReplayDirStatus::Missing);

        // An explicit check answers with checks only, no Loaded.
        std::fs::write(replays.join("Game_3.slp"), b"").unwrap();
        services.send(Command::Settings(SettingsCommand::CheckReplayDirs));
        let mut again = std::collections::HashMap::new();
        while again.len() < 2 {
            match services
                .recv_timeout(Duration::from_secs(5))
                .expect("folder check")
            {
                Event::Settings(SettingsEvent::ReplayDirChecked { dir, status }) => {
                    again.insert(dir.path, status);
                }
                Event::Index(_) => {}
                other => panic!("unexpected {other:?}"),
            }
        }
        assert_eq!(
            again[&replays],
            ReplayDirStatus::Ok {
                replays: 3,
                unreadable_subdirs: 0
            }
        );
        services.shutdown();
    }
}
