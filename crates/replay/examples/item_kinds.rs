//! Lists the item types in replays: for each, how many item-frames, the first frame and the
//! states seen. `cargo run -p svr-replay --example item_kinds -- <file.slp>...`; with
//! `ITEM_FRAME=<n>` set, also every item on frame `n`.

use std::collections::BTreeMap;
use std::path::Path;

fn main() {
    for arg in std::env::args().skip(1) {
        let r = match svr_replay::read_frames(Path::new(&arg)) {
            Ok(r) => r,
            Err(e) => {
                println!("{arg}: {e}");
                continue;
            }
        };
        let (Some(first), Some(last)) = (r.first_frame(), r.last_frame()) else {
            continue;
        };
        // kind -> (item-frames, first frame, states)
        let mut kinds: BTreeMap<u16, (usize, i32, BTreeMap<u8, usize>)> = BTreeMap::new();
        for f in first..=last {
            for it in r.items(f) {
                let e = kinds.entry(it.kind).or_insert((0, f, BTreeMap::new()));
                e.0 += 1;
                *e.2.entry(it.state).or_default() += 1;
            }
        }
        println!("{arg}:");
        if let Some(f) = std::env::var("ITEM_FRAME").ok().and_then(|f| f.parse().ok()) {
            for it in r.items(f) {
                println!("  frame {f}: {it:?}");
            }
        }
        for (k, (n, f, states)) in kinds {
            println!("  {k:#04x}: {n} item-frames from frame {f}, states {states:?}");
        }
    }
}
