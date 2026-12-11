//! Print the habit choices (plan step 9.4) of replays, then each player's tables and the
//! punished habits: `cargo run -p svr-analysis --example habits -- <file.slp>…`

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
        let choices = svr_analysis::habits::analyze_replay(&replay);
        for c in &choices {
            let hit = c
                .punished_at
                .map(|f| format!("  punished at {f}"))
                .unwrap_or_default();
            println!(
                "{:>6} P{} {:<16} {}{hit}",
                c.frame,
                c.port + 1,
                c.situation,
                c.option
            );
        }
        for t in svr_analysis::habits::tables(&choices) {
            let opts: Vec<String> = t
                .options
                .iter()
                .map(|o| {
                    format!(
                        "{} {}{}",
                        o.option,
                        o.count,
                        if o.punished > 0 {
                            format!(" ({} punished)", o.punished)
                        } else {
                            String::new()
                        }
                    )
                })
                .collect();
            println!(
                "P{} {:<16} n={:<3} top {:>3.0}%  entropy {:.2}  {}",
                t.player + 1,
                t.situation,
                t.total,
                t.top_share * 100.0,
                t.entropy,
                opts.join(", ")
            );
        }
        let t = svr_core::settings::EventThresholds::default();
        for e in svr_analysis::events::detect_replay(&replay, &t) {
            if e.kind == "punished-habit" {
                println!("{:>6} {}", e.frame_start, e.label);
            }
        }
    }
}
