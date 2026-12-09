//! Print the events detected in replays: `cargo run -p svr-analysis --example events -- <file.slp>…`

fn main() {
    let t = svr_core::settings::EventThresholds::default();
    for path in std::env::args().skip(1) {
        println!("== {path}");
        match svr_replay::read_frames(std::path::Path::new(&path)) {
            Ok(replay) => {
                for e in svr_analysis::events::detect_replay(&replay, &t) {
                    let end = e.frame_end.map(|f| format!("…{f}")).unwrap_or_default();
                    println!(
                        "{:>6}{end:<7} {:<16} {}  {}",
                        e.frame_start,
                        e.kind,
                        e.label,
                        serde_json::Value::Object(e.data)
                    );
                }
            }
            Err(e) => println!("   can't read: {e}"),
        }
    }
}
