//! Dev check: `read_overview` on every .slp under a folder, in parallel; prints counts and timing.
//!
//!   cargo run --release -p svr-replay --example overview_dir -- <folder>

#![allow(clippy::unwrap_used, clippy::expect_used)] // dev tool

use rayon::prelude::*;
use std::path::{Path, PathBuf};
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
    let dir = std::env::args().nth(1).expect("usage: overview_dir <folder>");
    let mut files = Vec::new();
    walk(Path::new(&dir), &mut files);
    let t = Instant::now();
    let results: Vec<_> = files.par_iter().map(|p| svr_replay::read_overview(p)).collect();
    let (mut fast, mut full, mut err, mut no_state) = (0, 0, 0, 0);
    for r in &results {
        match r {
            Ok(o) => {
                if o.summary.report.frames_checked {
                    full += 1
                } else {
                    fast += 1
                }
                if o.final_state.iter().all(Option::is_none) {
                    no_state += 1
                }
            }
            Err(_) => err += 1,
        }
    }
    println!(
        "{} replays in {:.2} s: {fast} fast, {full} full read, {err} errors, {no_state} without end state",
        files.len(),
        t.elapsed().as_secs_f64()
    );
}
