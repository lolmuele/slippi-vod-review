//! Take over a player of a replay, with the same service the app uses:
//!
//! `cargo run -p svr-takeover --example takeover -- <replay.slp> <frame> <port 1-4>
//!  [--lead N] [--free PORT]... [--controller PORT] [--iso FILE] [--config DIR] [--record DIR]
//!  [--reacts PORT]... [--di random|away|toward|none] [--tech random|always|never]
//!  [--after nothing|escapes|fights] [--no-recovery]`
//!
//! Then `again` or `stop` on standard input.

use std::path::PathBuf;
use svr_core::msg::{Reaction, TakeOver, TakeOverCommand, TakeOverEvent, TakeOverRole};
use svr_core::types::{After, Di, Tech};
use svr_dolphin::DolphinConfig;
use svr_takeover::{TakeOverConfig, run};

fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let mut plain = Vec::new();
    let mut lead_in = 60;
    let mut free = Vec::new();
    let mut reacts = Vec::new();
    let mut reaction = Reaction::default();
    let mut controller = None;
    let mut iso = std::env::var_os("SVR_MELEE_ISO").map(PathBuf::from);
    let home = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config"));
    let mut config_dir = std::env::var_os("APPDATA").map(PathBuf::from).or(home);
    let mut record_to = None;
    let port = |s: String| match s.parse::<usize>() {
        Ok(p @ 1..=4) => Ok(p - 1),
        _ => Err(format!("{s} is not a port (1-4)")),
    };
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--lead" => lead_in = value()?.parse().map_err(|_| "--lead takes a number")?,
            "--free" => free.push(port(value()?)?),
            "--reacts" => reacts.push(port(value()?)?),
            "--no-recovery" => reaction.recover = false,
            "--di" => {
                reaction.di = match value()?.as_str() {
                    "random" => Di::Random,
                    "away" => Di::Away,
                    "toward" => Di::Toward,
                    "none" => Di::None,
                    other => return Err(format!("--di {other}?")),
                }
            }
            "--tech" => {
                reaction.tech = match value()?.as_str() {
                    "random" => Tech::Random,
                    "always" => Tech::Always,
                    "never" => Tech::Never,
                    other => return Err(format!("--tech {other}?")),
                }
            }
            "--after" => {
                reaction.after = match value()?.as_str() {
                    "nothing" => After::Nothing,
                    "escapes" => After::Escapes,
                    "fights" => After::Fights,
                    other => return Err(format!("--after {other}?")),
                }
            }
            "--controller" => controller = Some(port(value()?)? as u8),
            "--iso" => iso = Some(value()?.into()),
            "--config" => config_dir = Some(value()?.into()),
            "--record" => record_to = Some(value()?.into()),
            _ => plain.push(a),
        }
    }
    let [replay, frame, taken] = <[String; 3]>::try_from(plain).map_err(|_| "want: replay frame port")?;
    let mut roles = [TakeOverRole::Replay; 4];
    for p in free {
        roles[p] = TakeOverRole::Free;
    }
    for p in reacts {
        roles[p] = TakeOverRole::Reacts;
    }
    roles[port(taken)?] = TakeOverRole::You;
    let launcher = config_dir
        .as_ref()
        .map(|c| c.join("Slippi Launcher").join("Settings"));
    let config = TakeOverConfig {
        dolphin: DolphinConfig {
            data_dir: std::env::temp_dir().join("svr-takeover-example"),
            config_dir,
            launcher_settings: launcher,
            render_cache: PathBuf::new(),
        },
        record_to,
    };
    let (tx, rx) = crossbeam_channel::unbounded();
    let start = TakeOverCommand::Start {
        setup: TakeOver {
            replay: replay.into(),
            frame: frame.parse().map_err(|_| "the frame is a number")?,
            lead_in,
            roles,
            controller,
            reaction,
        },
        dolphin: None,
        iso,
        spot: None,
    };
    tx.send(start).map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            let _ = tx.send(match line.trim() {
                "again" => TakeOverCommand::Again,
                "stop" => TakeOverCommand::Stop,
                _ => continue,
            });
        }
        // Keep the service going until Dolphin is closed.
        std::thread::park();
        drop(tx);
    });
    let started = std::time::Instant::now();
    run(config, rx, &|event| {
        println!("{:.1} s: {event:?}", started.elapsed().as_secs_f32());
        if matches!(event, TakeOverEvent::Ended | TakeOverEvent::Failed(_)) {
            std::process::exit(0);
        }
    });
    Ok(())
}
