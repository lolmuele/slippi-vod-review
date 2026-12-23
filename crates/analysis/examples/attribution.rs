//! Why each punish of a replay happened (plan step 9.2):
//!
//! ```sh
//! cargo run -p svr-analysis --example attribution -- test/fixtures/ko-fd-puff-falcon-v3.20.slp
//! ```
//!
//! With `SVR_MELEE_ISO` set the disc's frame data is used too. With `--count` only how often each verdict
//! comes up over all the replays is printed.

use std::collections::BTreeMap;
use svr_analysis::attribution::analyze_replay;
use svr_analysis::framedata::FrameData;
use svr_core::settings::EventThresholds;

fn main() {
    let mut data = None;
    if let Some(mut files) = svr_render3d::iso::GameFiles::from_env() {
        match FrameData::load(&mut files) {
            Ok(d) => data = Some(d),
            Err(e) => eprintln!("no frame data: {e}"),
        }
    }
    let settings = EventThresholds::default();
    let mut counts: BTreeMap<(String, String, String), u32> = BTreeMap::new();
    let mut count = false;
    for path in std::env::args().skip(1) {
        if path == "--count" {
            count = true;
            continue;
        }
        let replay = match svr_replay::read_frames(std::path::Path::new(&path)) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("{path}: can't read: {e}");
                continue;
            }
        };
        if !count {
            println!("{path}");
        }
        for a in analyze_replay(&replay, &settings, data.as_ref()) {
            let sub = a.subcategory.as_deref().unwrap_or("-").to_string();
            if count {
                *counts
                    .entry((a.class, sub, format!("{:?}", a.confidence)))
                    .or_default() += 1;
                continue;
            }
            println!(
                "{:>6} P{} {}/{sub} ({:?}) from {}: {}",
                a.frame,
                a.port + 1,
                a.class,
                a.confidence,
                a.mistake_frame.map_or("-".into(), |f| f.to_string()),
                a.text,
            );
        }
    }
    let all: u32 = counts.values().sum();
    for ((class, sub, confidence), n) in counts {
        println!(
            "{n:>6} {:>5.1}%  {class}/{sub} ({confidence})",
            f64::from(n) * 100.0 / f64::from(all)
        );
    }
}
