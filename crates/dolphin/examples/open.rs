//! Dev check for 6.1: open a replay in playback Dolphin through the service, then jump.
//!
//! `cargo run -p svr-dolphin --example open -- <replay.slp> <frame> [<later frame> [<iso>]]`
//!
//! Uses Slippi Launcher's Dolphin, our own user folder under the system temp dir, and the ISO
//! given (or the Launcher's). With a later frame, it asks the running Dolphin to jump there
//! after 12 s. Dolphin is left running.

use std::path::PathBuf;
use std::time::Duration;
use svr_core::msg::{DolphinCommand, DolphinEvent};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(replay), Some(frame)) = (args.first(), args.get(1).and_then(|f| f.parse().ok())) else {
        eprintln!("usage: open <replay.slp> <frame> [<later frame> [<iso>]]");
        std::process::exit(2);
    };
    let later: Option<i32> = args.get(2).and_then(|f| f.parse().ok());
    let iso = args.get(3).map(PathBuf::from);
    let replay = std::fs::canonicalize(replay).unwrap_or_else(|_| PathBuf::from(replay));
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let config_dir = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let config = svr_dolphin::DolphinConfig {
        data_dir: std::env::temp_dir().join("svr-dolphin-example"),
        launcher_settings: Some(config_dir.join("Slippi Launcher").join("Settings")),
        render_cache: std::env::temp_dir().join("svr-dolphin-example").join("renders"),
        config_dir: Some(config_dir),
    };
    let (tx, rx) = crossbeam_channel::unbounded();
    let service = std::thread::spawn(move || {
        svr_dolphin::run(config, rx, &|e: DolphinEvent| println!("{e:?}"));
    });
    let open = |frame| DolphinCommand::Open {
        replay: replay.clone(),
        frame,
        dolphin: None,
        iso: iso.clone(),
    };
    let _ = tx.send(open(frame));
    if let Some(f) = later {
        std::thread::sleep(Duration::from_secs(12));
        let _ = tx.send(open(f));
    }
    drop(tx);
    let _ = service.join();
}
