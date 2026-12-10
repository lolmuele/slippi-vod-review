//! Dev check for 6.2: render a whole replay through the service and print the progress.
//!
//! `cargo run -p svr-dolphin --example render -- <replay.slp> <iso> [--hidden] [<cache dir>]`
//!
//! Uses Slippi Launcher's Dolphin and a data folder under the system temp dir. `--hidden` runs
//! Dolphin on a virtual X server (Linux, needs Xvfb). Prints the video's path and sidecar.

use std::path::PathBuf;
use std::time::Instant;
use svr_core::msg::{DolphinCommand, DolphinEvent, RenderState};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let hidden = args.iter().any(|a| a == "--hidden");
    let rest: Vec<&String> = args.iter().filter(|a| *a != "--hidden").collect();
    let (Some(replay), Some(iso)) = (rest.first(), rest.get(1)) else {
        eprintln!("usage: render <replay.slp> <iso> [--hidden] [<cache dir>]");
        std::process::exit(2);
    };
    let replay = std::fs::canonicalize(replay).unwrap_or_else(|_| PathBuf::from(replay));
    let data = std::env::temp_dir().join("svr-dolphin-example");
    let cache = rest.get(2).map_or_else(|| data.join("renders"), PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let config_dir = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let config = svr_dolphin::DolphinConfig {
        data_dir: data,
        launcher_settings: None,
        config_dir: Some(config_dir),
        render_cache: cache,
    };
    let (tx, rx) = crossbeam_channel::unbounded();
    let (etx, erx) = crossbeam_channel::unbounded();
    let service = std::thread::spawn(move || svr_dolphin::run(config, rx, &|e| etx.send(e).unwrap_or(())));
    let _ = tx.send(DolphinCommand::Render {
        replay: replay.clone(),
        dolphin: None,
        iso: Some(PathBuf::from(iso)),
        hidden,
    });
    let start = Instant::now();
    for event in &erx {
        let DolphinEvent::Render { state, .. } = event else {
            continue;
        };
        let t = start.elapsed().as_secs_f32();
        match state {
            RenderState::Dumping { frame, last } if frame % 600 != 0 => {
                let _ = (frame, last);
            }
            RenderState::Encoding { done, total } if done % 3000 > 60 => {
                let _ = total;
            }
            RenderState::Done { video, info } => {
                println!("{t:7.1}s done: {}\n{info:?}", video.display());
                break;
            }
            RenderState::Failed(e) => {
                println!("{t:7.1}s failed: {e}");
                break;
            }
            other => println!("{t:7.1}s {other:?}"),
        }
    }
    drop(tx);
    let _ = service.join();
}
