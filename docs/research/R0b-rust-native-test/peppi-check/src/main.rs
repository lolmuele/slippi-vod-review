//! R0b: parse every .slp under a directory with peppi; report failures and speed.
//! Usage: peppi-check <dir>   (prints counts only; no replay contents are written anywhere)
use rayon::prelude::*;
use std::{collections::BTreeMap, fs::File, io::BufReader, path::PathBuf, sync::Mutex, time::Instant};

fn walk(d: &std::path::Path, out: &mut Vec<PathBuf>) {
    if let Ok(rd) = std::fs::read_dir(d) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() { walk(&p, out) } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("slp")) { out.push(p) }
        }
    }
}

fn run(files: &[PathBuf], skip_frames: bool) {
    let opts = peppi::io::slippi::de::Opts { skip_frames, ..Default::default() };
    let errs: Mutex<BTreeMap<String, u32>> = Default::default();
    let versions: Mutex<BTreeMap<String, u32>> = Default::default();
    let t = Instant::now();
    let (ok, frames): (usize, u64) = files.par_iter().map(|p| {
        let parse = |o: &peppi::io::slippi::de::Opts| std::panic::catch_unwind(|| File::open(p).map_err(|e| e.to_string()).and_then(|f|
            peppi::io::slippi::read(BufReader::new(f), Some(o)).map_err(|e| e.to_string())))
            .unwrap_or_else(|_| Err("PANIC in peppi".into()));
        let mut r = parse(&opts);
        if skip_frames && r.is_err() {
            // fallback the indexer would use: full parse
            let full = peppi::io::slippi::de::Opts::default();
            r = parse(&full).map_err(|e| format!("after full-parse fallback: {e}"));
        }
        match r {
            Ok(g) => {
                *versions.lock().unwrap().entry(format!("{:?}", g.start.slippi.version)).or_default() += 1;
                (1, g.frames.len() as u64)
            }
            Err(e) => { if !skip_frames { if let Ok(path) = std::env::var("FAIL_LIST") { use std::io::Write; let mut f = std::fs::OpenOptions::new().append(true).create(true).open(path).unwrap(); writeln!(f, "{}\t{}", p.display(), e.chars().take(60).collect::<String>()).ok(); } } *errs.lock().unwrap().entry(e.chars().take(80).collect()).or_default() += 1; (0, 0) }
        }
    }).reduce(|| (0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    let el = t.elapsed().as_secs_f64();
    println!("skip_frames={skip_frames}: {ok}/{} parsed in {el:.1}s ({:.0} files/s), {frames} frames total",
        files.len(), files.len() as f64 / el);
    if !skip_frames { println!("versions: {:?}", versions.lock().unwrap()); }
    println!("errors: {:?}", errs.lock().unwrap());
}

fn main() {
    std::panic::set_hook(Box::new(|_| {}));
    let dir = std::env::args().nth(1).expect("dir");
    let mut files = vec![];
    walk(std::path::Path::new(&dir), &mut files);
    println!("{} files, {:.1} GB", files.len(),
        files.iter().filter_map(|p| p.metadata().ok()).map(|m| m.len()).sum::<u64>() as f64 / 1e9);
    run(&files, true);
    run(&files, false);
}
