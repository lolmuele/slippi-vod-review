//! How often the app's verdicts agree with the coach's reviews in saved sessions (plan step 9.9):
//!
//! ```sh
//! SVR_MELEE_ISO=melee.iso cargo run --release -p svr-analysis --example agreement -- "lesson 1.svrsession"
//! ```
//!
//! Use the disc the app uses: with its frame data the rules say more. It prints totals only, no names.

use svr_analysis::attribution::{agreement::Agreement, analyze_replay};
use svr_analysis::framedata::FrameData;
use svr_core::settings::EventThresholds;

fn main() {
    let sessions: Vec<_> = std::env::args_os()
        .skip(1)
        .map(std::path::PathBuf::from)
        .collect();
    if sessions.is_empty() {
        eprintln!("usage: agreement <session.svrsession>...");
        std::process::exit(2);
    }
    let mut data = None;
    match svr_render3d::iso::GameFiles::from_env().map(|mut f| FrameData::load(&mut f)) {
        Some(Ok(d)) => data = Some(d),
        Some(Err(e)) => eprintln!("no frame data: {e}"),
        None => eprintln!("SVR_MELEE_ISO isn't set: without frame data the rules find less than in the app"),
    }
    let settings = EventThresholds::default();
    let mut all = Agreement::default();
    let (mut games, mut failed) = (0, 0);
    // (a game in several sessions counts once, with the reviews of the first session named)
    let mut seen = std::collections::HashSet::new();
    for path in &sessions {
        let mut session = match svr_core::session::read(path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{}: {e}", path.display());
                failed += 1;
                continue;
            }
        };
        svr_core::session::resolve(&mut session, path);
        for tab in session.tabs.iter().filter(|t| !t.reviews.is_empty()) {
            if !seen.insert(tab.replay.sha256.clone()) {
                eprintln!("{}: already counted, left out", tab.replay.path.display());
                continue;
            }
            match svr_replay::read_frames(&tab.replay.path) {
                Ok(replay) => {
                    all.add(&analyze_replay(&replay, &settings, data.as_ref()), &tab.reviews);
                    games += 1;
                }
                Err(e) => {
                    eprintln!("{}: {e}", tab.replay.path.display());
                    failed += 1;
                }
            }
        }
    }
    if games == 0 {
        eprintln!("no reviewed games in there");
        std::process::exit(1);
    }
    println!("{games} reviewed games\n\n{all}");
    println!("You saw the app's answer before giving yours, which leans this towards agreement.");
    if failed > 0 {
        eprintln!("{failed} files couldn't be read and are missing here");
        std::process::exit(1);
    }
}
