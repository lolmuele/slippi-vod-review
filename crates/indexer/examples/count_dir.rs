//! Dev check: `cargo run -p svr-indexer --example count_dir -- <folder>` counts replays and times it.

fn main() {
    for arg in std::env::args_os().skip(1) {
        let dir = svr_core::settings::ReplayDir {
            path: arg.into(),
            recursive: true,
        };
        let t = std::time::Instant::now();
        let status = svr_indexer::check_replay_dir(&dir);
        println!(
            "{}: {status:?} in {:.0} ms",
            dir.path.display(),
            t.elapsed().as_secs_f64() * 1000.0
        );
    }
}
