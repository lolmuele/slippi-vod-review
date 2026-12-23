//! A player's report over a set of replays (plan step 9.8), as text:
//!
//! ```sh
//! cargo run --release -p svr-analysis --example report -- <code> <replays…>
//! ```
//!
//! `<code>` is the player's connect code or name tag, or a port (`P1`). All the replays are also what
//! "usual" damage is from. `SVR_MELEE_ISO` adds the disc's frame data.

use std::path::PathBuf;
use svr_analysis::framedata::FrameData;
use svr_analysis::punish_quality::Benchmark;
use svr_analysis::report::{GameInfo, build, facts};
use svr_core::settings::EventThresholds;

fn main() {
    let mut args = std::env::args().skip(1);
    let who = args.next().unwrap_or_default();
    let mut data = None;
    if let Some(mut files) = svr_render3d::iso::GameFiles::from_env() {
        data = FrameData::load(&mut files).ok();
    }
    let mut bench = Benchmark::default();
    let mut games = Vec::new();
    for path in args.map(PathBuf::from) {
        let Ok(replay) = svr_replay::read_frames(&path) else {
            continue;
        };
        let game = svr_analysis::stats::Game::from_replay(&replay);
        if game.players.len() == 2 {
            bench.add(&game, &svr_analysis::stats::compute(&game));
        }
        let named = replay.summary.start.players.iter().find(|p| {
            let code = p.netplay.as_ref().map(|n| n.code.0.clone());
            let tag = p.name_tag.as_ref().map(|t| t.0.clone());
            [code, tag].contains(&Some(who.clone())) || who == format!("P{}", p.port as u8 + 1)
        });
        if let Some(port) = named.map(|p| p.port as u8) {
            games.push((path, port, replay));
        }
    }
    let settings = EventThresholds::default();
    let games = games
        .into_iter()
        .enumerate()
        .filter_map(|(i, (path, port, replay))| {
            let info = GameInfo {
                label: format!("game {}", i + 1),
                path,
                port,
                ..GameInfo::default()
            };
            facts(info, &replay, &settings, data.as_ref(), &bench, &[]).ok()
        });
    let report = build(games.collect(), bench.games);
    for s in &report.sections {
        println!("\n{} | {}", s.title, s.columns.join(" | "));
        for r in &s.rows {
            let example = r.moments.last().map_or("", |m| m.text.as_str());
            let indent = if r.part { "    " } else { "  " };
            println!("{indent}{} | {} | e.g. {example}", r.name, r.cells.join(" | "));
        }
    }
    for t in &report.trends {
        println!("{} {:?}", t.name, t.points);
    }
}
