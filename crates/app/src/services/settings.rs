//! Settings service: loads, migrates and atomically saves the settings file. The schema,
//! validation and migration are in `svr_core::settings`.

use super::EventSink;
use crossbeam_channel::Receiver;
use std::io::Write;
use std::path::{Path, PathBuf};
use svr_core::msg::{Event, SettingsCommand, SettingsEvent};
use svr_core::settings::{MigrateError, Settings, migrate, parse_launcher_settings};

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

    /// No settings file yet: defaults, prefilled from Slippi Launcher, saved right away.
    fn first_run(&mut self) -> (Settings, Vec<String>) {
        let mut settings = Settings::default();
        let launcher = self
            .launcher_path
            .as_deref()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| parse_launcher_settings(&t));
        if let Some(l) = launcher {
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
pub fn run(mut store: SettingsStore, commands: Receiver<SettingsCommand>, sink: EventSink) {
    let mut current: Option<Settings> = None;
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
        }
        if let Some(settings) = &current {
            let warnings = std::mem::take(&mut pending_warnings);
            sink.send(Event::Settings(SettingsEvent::Loaded {
                settings: settings.clone(),
                warnings,
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{ServiceConfig, Services};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;
    use svr_core::msg::{Command, Event, SettingsCommand, SettingsEvent};
    use svr_core::settings::{ReplayDir, Settings};

    fn start(dir: &std::path::Path) -> Services {
        let config = ServiceConfig {
            settings_path: dir.join("cfg").join("settings.json"),
            launcher_settings_path: Some(dir.join("launcher-settings")),
        };
        Services::start(config, Arc::new(|| {})).unwrap()
    }

    fn get(services: &Services) -> Event {
        services.send(Command::Settings(SettingsCommand::Get));
        services
            .recv_timeout(Duration::from_secs(5))
            .expect("no settings event")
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
        let (s2, _) = loaded(services.recv_timeout(Duration::from_secs(5)).unwrap());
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
            services.recv_timeout(Duration::from_secs(5)),
            Some(Event::Settings(SettingsEvent::SaveFailed(_)))
        ));
        services.shutdown();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("cfg/settings.json")).unwrap(),
            newer
        );
    }
}
