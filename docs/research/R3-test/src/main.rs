//! R3: export a Training Mode savestate (tm_replay) every 37 frames of a replay and measure how
//! far back from the requested frame the export lands (tm_replay moves to a "safe" frame).
//! usage: cargo run -- <replay.slp>   (frame indexes count from the first frame, -123)

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = std::path::Path::new(&args[0]);
    let game = slp_parser::read_game(path).expect("read");
    let (lo, hi) = game.info.low_high_ports().unwrap();
    let n = game.frames[lo].as_ref().unwrap().len();
    let mut moved = Vec::new();
    let mut errors = 0;
    for idx in (200..n.saturating_sub(10)).step_by(37) {
        match tm_replay::construct_tm_replay_from_slp(&game, tm_replay::HumanPort::HumanLowPort, idx, 300, "svrtest", 0) {
            Ok(mut bytes) => {
                let back = tm_replay::read_tm_replay(&mut bytes).expect("read back");
                let p = back.pseudo_game.frames[lo].as_ref().or(back.pseudo_game.frames[0].as_ref()).unwrap()[0].position;
                let orig = game.frames[lo].as_ref().unwrap();
                let orig_hi = game.frames[hi].as_ref().unwrap();
                let _ = orig_hi;
                let found = (0..=idx).rev().find(|&i| orig[i].position.x == p.x && orig[i].position.y == p.y);
                match found { Some(i) => moved.push(idx - i), None => { println!("idx {idx}: position not found ({:?})", p); } }
            }
            Err(e) => { errors += 1; println!("idx {idx}: {e:?}"); }
        }
    }
    moved.sort();
    let same = moved.iter().filter(|&&m| m == 0).count();
    println!("{}: {} exports, {} at the requested frame, median back {}, max back {}, errors {}",
        path.file_name().unwrap().to_string_lossy(), moved.len(), same,
        moved.get(moved.len()/2).copied().unwrap_or(0), moved.last().copied().unwrap_or(0), errors);
}
