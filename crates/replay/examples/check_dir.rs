//! Dev check: read every .slp under a folder with `svr_replay` and print counts (no replay contents).
//!
//!   cargo run --release -p svr-replay --example check_dir -- <folder>

#![allow(clippy::unwrap_used, clippy::expect_used)] // dev tool

use rayon::prelude::*;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("slp")) {
            out.push(p);
        }
    }
}

fn main() {
    let dir = std::env::args().nth(1).expect("usage: check_dir <folder>");
    let mut files = Vec::new();
    walk(Path::new(&dir), &mut files);
    println!("{} replays", files.len());

    for full in [false, true] {
        let outcomes: Mutex<BTreeMap<String, usize>> = Mutex::default();
        let t = Instant::now();
        let frames: usize = files
            .par_iter()
            .map(|p| {
                let (key, n) = if full {
                    match svr_replay::read_frames(p) {
                        Ok(r) => (
                            format!(
                                "{:?}",
                                r.summary.report.damage.as_ref().map(|d| match d {
                                    svr_replay::Damage::Truncated { .. } => "truncated",
                                    svr_replay::Damage::Corrupt { .. } => "corrupt",
                                })
                            ),
                            r.frame_count(),
                        ),
                        Err(e) => (format!("ERROR {e}").chars().take(70).collect(), 0),
                    }
                } else {
                    match svr_replay::read_summary(p) {
                        Ok(s) => (format!("ok (frames checked: {})", s.report.frames_checked), 0),
                        Err(e) => (format!("ERROR {e}").chars().take(70).collect(), 0),
                    }
                };
                *outcomes.lock().unwrap().entry(key).or_default() += 1;
                n
            })
            .sum();
        let what = if full { "read_frames " } else { "read_summary" };
        println!("{what}: {:.1} s, {frames} frames", t.elapsed().as_secs_f64());
        for (k, v) in outcomes.into_inner().unwrap() {
            println!("    {v:>6}  {k}");
        }
    }
}
