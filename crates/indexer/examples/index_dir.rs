//! Dev check: index folders with a cache file and time it (run twice to see the cached start).
//!
//!   cargo run --release -p svr-indexer --example index_dir -- <cache.sqlite3> <folder>...

#![allow(clippy::unwrap_used, clippy::expect_used)] // dev tool

use std::time::{Duration, Instant};
use svr_core::msg::{IndexCommand, IndexEvent};
use svr_core::settings::ReplayDir;

fn main() {
    let mut args = std::env::args_os().skip(1);
    let cache = args.next().expect("usage: index_dir <cache> <folder>...");
    let dirs: Vec<ReplayDir> = args
        .map(|p| ReplayDir {
            path: p.into(),
            recursive: true,
        })
        .collect();
    let (tx, rx) = crossbeam_channel::unbounded();
    let (etx, erx) = crossbeam_channel::unbounded();
    let t = Instant::now();
    let config = svr_indexer::IndexerConfig {
        cache_path: Some(cache.into()),
        ..Default::default()
    };
    let th = std::thread::spawn(move || {
        svr_indexer::run(config, rx, &|e| {
            let _ = etx.send(e);
        })
    });
    tx.send(IndexCommand::SetDirs(dirs)).unwrap();
    let (mut entries, mut errors, mut damaged) = (0usize, 0usize, 0usize);
    loop {
        match erx.recv_timeout(Duration::from_secs(600)).unwrap() {
            IndexEvent::Reset(all) => {
                println!(
                    "reset: {} cached entries after {:.2} s",
                    all.len(),
                    t.elapsed().as_secs_f64()
                );
                entries += all.len();
            }
            IndexEvent::Upserted(es) => {
                entries += es.len();
                errors += es.iter().filter(|e| e.replay.is_err()).count();
                damaged += es
                    .iter()
                    .filter(|e| e.replay.as_ref().is_ok_and(|s| s.damaged.is_some()))
                    .count();
            }
            IndexEvent::Progress { done, total } if done == total => {
                println!(
                    "idle after {:.2} s: {entries} entries, {total} read ({errors} unreadable, {damaged} damaged)",
                    t.elapsed().as_secs_f64()
                );
                break;
            }
            IndexEvent::Warning(w) => println!("warning: {w}"),
            _ => {}
        }
    }
    drop(tx);
    th.join().unwrap();
}
