//! Print the execution checks (plan step 9.1) of replays, then each player's rates:
//! `cargo run -p svr-analysis --example execution -- <file.slp>…`

fn main() {
    for path in std::env::args().skip(1) {
        println!("== {path}");
        match svr_replay::read_frames(std::path::Path::new(&path)) {
            Ok(replay) => {
                let attempts = svr_analysis::execution::analyze_replay(&replay);
                for a in &attempts {
                    let mark = if a.success {
                        "ok  "
                    } else if a.confident {
                        "MISS"
                    } else {
                        "miss?"
                    };
                    println!(
                        "{:>6} P{} {:<12} {mark:<5} {:<10} {}  {}",
                        a.frame,
                        a.port + 1,
                        a.check,
                        a.miss.as_deref().unwrap_or(""),
                        a.text,
                        serde_json::Value::Object(a.data.clone())
                    );
                }
                for r in svr_analysis::execution::rates(&attempts) {
                    let misses: Vec<String> = r.misses.iter().map(|(m, n)| format!("{m} {n}")).collect();
                    println!(
                        "P{} {:<12} {}/{}  {}",
                        r.port + 1,
                        r.check,
                        r.successes,
                        r.attempts,
                        misses.join(", ")
                    );
                }
            }
            Err(e) => println!("   can't read: {e}"),
        }
    }
}
