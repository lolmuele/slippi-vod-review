//! Print the neutral (plan step 9.5) of replays: every opening, the corners, stage control and the
//! win rates: `cargo run -p svr-analysis --example neutral -- <file.slp>…`

fn main() {
    for path in std::env::args().skip(1) {
        println!("== {path}");
        let replay = match svr_replay::read_frames(std::path::Path::new(&path)) {
            Ok(r) => r,
            Err(e) => {
                println!("   can't read: {e}");
                continue;
            }
        };
        let n = svr_analysis::neutral::analyze_replay(&replay);
        for o in &n.openings {
            let side = |s: &svr_analysis::neutral::Side| {
                format!("{}{}", s.position, if s.airborne { " (air)" } else { "" })
            };
            println!(
                "{:>6} P{} on P{}  {:<13} {:<15} {:<14} {} hits {:.0}%{}  [{} vs {}] after {}",
                o.frame,
                o.attacker + 1,
                o.defender + 1,
                o.class,
                o.detail.as_deref().unwrap_or("-"),
                o.first_move,
                o.hits,
                o.damage,
                if o.kill { " kill" } else { "" },
                side(&o.attacker_side),
                side(&o.defender_side),
                o.reset
            );
        }
        for c in &n.corners {
            println!(
                "{:>6}…{:<6} P{} cornered → {} {}",
                c.frame,
                c.frame_end,
                c.port + 1,
                c.exit,
                c.how.as_deref().unwrap_or("")
            );
        }
        for c in &n.control {
            let pct = |x: u32| {
                if c.neutral_frames == 0 {
                    0.0
                } else {
                    100.0 * f64::from(x) / f64::from(c.neutral_frames)
                }
            };
            println!(
                "P{} neutral {} frames: centre {:.0}%, cornered {:.0}%, {} corners, {} escaped",
                c.port + 1,
                c.neutral_frames,
                pct(c.centre_frames),
                pct(c.cornered_frames),
                c.corners,
                c.escapes
            );
        }
        for r in svr_analysis::neutral::win_rates(&n.openings) {
            println!(
                "P{} {:<18} {:<20} {}-{}{}  {:.0}%",
                r.player + 1,
                r.dimension,
                r.value,
                r.wins,
                r.losses,
                if r.trades > 0 {
                    format!(" ({} trades)", r.trades)
                } else {
                    String::new()
                },
                r.rate * 100.0
            );
        }
    }
}
