//! Background services. The UI sends [`Command`]s and drains [`Event`]s every frame; it never
//! blocks on I/O. Each service runs on its own thread with its own command channel; a router
//! thread dispatches commands. Services wake the UI through a [`Waker`] (egui's `request_repaint`).

pub mod settings;

use crossbeam_channel::{Receiver, Sender, unbounded};
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;
use svr_core::msg::{Command, Event};

/// Called after a service sent an event, so the UI repaints and drains it.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Where services keep their files. Tests point this at a temp dir.
#[derive(Clone, Debug)]
pub struct ServiceConfig {
    /// Our settings file.
    pub settings_path: PathBuf,
    /// Slippi Launcher's `Settings` file, read once to prefill replay folders and the ISO.
    pub launcher_settings_path: Option<PathBuf>,
    /// The replay library cache; `None` keeps it in memory.
    pub index_cache_path: Option<PathBuf>,
    /// The Dolphin service's files (its Dolphin user folder, comm files) and where it looks for
    /// Slippi Launcher's Dolphin.
    pub dolphin: svr_dolphin::DolphinConfig,
}

impl ServiceConfig {
    /// The platform locations: `~/.config/slippi-vod-review/settings.json` on Linux,
    /// `%APPDATA%\slippi-vod-review\config\settings.json` on Windows.
    pub fn platform_default() -> Option<Self> {
        let dirs = directories::ProjectDirs::from("", "", crate::APP_NAME)?;
        let launcher =
            directories::BaseDirs::new().map(|b| b.config_dir().join("Slippi Launcher").join("Settings"));
        let config_dir = directories::BaseDirs::new().map(|b| b.config_dir().to_path_buf());
        Some(Self {
            settings_path: dirs.config_dir().join("settings.json"),
            launcher_settings_path: launcher.clone(),
            index_cache_path: Some(dirs.cache_dir().join("library.sqlite3")),
            dolphin: svr_dolphin::DolphinConfig {
                data_dir: dirs.data_dir().join("dolphin"),
                config_dir,
                launcher_settings: launcher,
                render_cache: dirs.cache_dir().join("renders"),
            },
        })
    }
}

/// Sends events to the UI and wakes it.
#[derive(Clone)]
pub struct EventSink {
    tx: Sender<Event>,
    waker: Waker,
}

impl EventSink {
    pub fn send(&self, event: Event) {
        // The UI only goes away at shutdown; nothing to do if it already has.
        let _ = self.tx.send(event);
        (self.waker)();
    }
}

pub struct Services {
    commands: Sender<Command>,
    events: Receiver<Event>,
    threads: Vec<JoinHandle<()>>,
}

impl Services {
    pub fn start(config: ServiceConfig, waker: Waker) -> std::io::Result<Self> {
        let (cmd_tx, cmd_rx) = unbounded::<Command>();
        let (evt_tx, evt_rx) = unbounded::<Event>();
        let sink = EventSink { tx: evt_tx, waker };

        let (index_tx, index_rx) = unbounded();
        let index_sink = sink.clone();
        let dolphin_sink = sink.clone();
        let takeover_sink = sink.clone();
        let index_config = svr_indexer::IndexerConfig {
            cache_path: config.index_cache_path,
            ..Default::default()
        };
        let index_thread = std::thread::Builder::new()
            .name("svc-index".into())
            .spawn(move || {
                svr_indexer::run(index_config, index_rx, &|e| index_sink.send(Event::Index(e)));
            })?;

        let (settings_tx, settings_rx) = unbounded();
        let settings_store =
            settings::SettingsStore::new(config.settings_path, config.launcher_settings_path);
        // The settings service tells the indexer about folder changes itself.
        let settings_index_tx = index_tx.clone();
        let settings_thread = std::thread::Builder::new()
            .name("svc-settings".into())
            .spawn(move || settings::run(settings_store, settings_rx, sink, settings_index_tx))?;

        let (takeover_tx, takeover_rx) = unbounded();
        let takeover_config = svr_takeover::TakeOverConfig {
            dolphin: config.dolphin.clone(),
            record_to: None,
        };
        let takeover_thread = std::thread::Builder::new()
            .name("svc-takeover".into())
            .spawn(move || {
                svr_takeover::run(takeover_config, takeover_rx, &|e| {
                    takeover_sink.send(Event::TakeOver(e))
                });
            })?;

        let (dolphin_tx, dolphin_rx) = unbounded();
        let dolphin_config = config.dolphin;
        let dolphin_thread = std::thread::Builder::new()
            .name("svc-dolphin".into())
            .spawn(move || {
                svr_dolphin::run(dolphin_config, dolphin_rx, &|e| {
                    dolphin_sink.send(Event::Dolphin(e))
                });
            })?;

        let router = std::thread::Builder::new()
            .name("svc-router".into())
            .spawn(move || {
                for cmd in cmd_rx {
                    match cmd {
                        Command::Settings(c) => {
                            let _ = settings_tx.send(c);
                        }
                        Command::Index(c) => {
                            let _ = index_tx.send(c);
                        }
                        Command::Dolphin(c) => {
                            let _ = dolphin_tx.send(c);
                        }
                        Command::TakeOver(c) => {
                            let _ = takeover_tx.send(c);
                        }
                        Command::Shutdown => break,
                    }
                }
                // Dropping the per-service senders ends their loops.
            })?;

        Ok(Self {
            commands: cmd_tx,
            events: evt_rx,
            threads: vec![
                router,
                settings_thread,
                index_thread,
                takeover_thread,
                dolphin_thread,
            ],
        })
    }

    pub fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    /// All events that arrived since the last call. Never blocks.
    pub fn poll(&self) -> impl Iterator<Item = Event> + '_ {
        self.events.try_iter()
    }

    /// Blocking receive with a timeout, for tests.
    #[cfg(test)]
    pub fn recv_timeout(&self, timeout: std::time::Duration) -> Option<Event> {
        self.events.recv_timeout(timeout).ok()
    }

    /// Stop every service and wait for it to finish its current command (e.g. a settings save).
    pub fn shutdown(self) {
        let _ = self.commands.send(Command::Shutdown);
        for t in self.threads {
            let _ = t.join();
        }
    }
}
