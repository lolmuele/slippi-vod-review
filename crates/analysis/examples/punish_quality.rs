//! Print punish quality and DI (plan step 9.6) of replays. The benchmark is built from all the
//! replays given: `cargo run -p svr-analysis --example punish_quality -- <file.slp>…`

use svr_analysis::punish_quality::{Benchmark, analyze};
use svr_analysis::stats::{Game, compute};

fn main() {
    let mut games = Vec::new();
    for path in std::env::args().skip(1) {
        match svr_replay::read_frames(std::path::Path::new(&path)) {
            Ok(r) => {
                let game = Game::from_replay(&r);
                let stats = compute(&game);
                games.push((path, game, stats));
            }
            Err(e) => println!("== {path}\n   can't read: {e}"),
        }
    }
    let mut bench = Benchmark::default();
    for (_, game, stats) in &games {
        bench.add(game, stats);
    }
    for (path, game, stats) in &games {
        println!("== {path}");
        let r = analyze(game, stats, &bench);
        for c in &r.conversions {
            let exp = c
                .expected
                .map(|e| format!("{e:.0}%"))
                .unwrap_or_else(|| "-".into());
            println!(
                "{:>6} P{} on P{}  from {:>3.0}%  {:>3.0}% in {} hits{}  (usual {exp}, n={})",
                c.frame,
                c.attacker + 1,
                c.defender + 1,
                c.start_percent,
                c.damage,
                c.hits,
                if c.kill { ", kill" } else { "" },
                c.samples
            );
        }
        for d in &r.dropped {
            println!(
                "{:>6} DROPPED P{} on P{}: {} at {} (last hit {}, safe at {}, {:.0}%)",
                d.frame,
                d.attacker + 1,
                d.defender + 1,
                d.kind,
                d.at,
                d.last_hit,
                d.until,
                d.percent
            );
        }
        for m in &r.missed_kills {
            println!(
                "{:>6} MISSED KILL P{} on P{}: {} at {:.0}% (usually dies at {:.0}%, {} kills)",
                m.frame,
                m.attacker + 1,
                m.defender + 1,
                m.move_name,
                m.percent,
                m.kill_percent,
                m.kills
            );
        }
        for h in &r.hits {
            println!(
                "{:>6} P{} hit by {:<14} {:>3.0}%  stick ({:+.2},{:+.2}) launch {:>5.1}° (base {:>5.1}°) {:.1}u/f  DI {:<8}{} {:<7} {}{}",
                h.frame,
                h.defender + 1,
                h.move_name,
                h.percent,
                h.stick[0],
                h.stick[1],
                h.angle,
                h.base_angle,
                h.speed,
                h.di,
                if h.away { " away" } else { "     " },
                h.outcome,
                h.could_have_helped
                    .as_deref()
                    .map(|c| format!("could have helped: {c}"))
                    .unwrap_or_default(),
                h.mistake
                    .as_deref()
                    .map(|m| format!(" ({m})"))
                    .unwrap_or_default(),
            );
        }
    }
}
