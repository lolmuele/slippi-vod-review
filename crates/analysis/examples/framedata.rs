//! Print a character's frame data as read from a Melee 1.02 disc image:
//!
//! ```sh
//! cargo run --release -p svr-analysis --example framedata -- melee.iso 1
//! ```
//!
//! The number is the *internal* character id (Fox 1, Falcon 2, Sheik 7, Marth 18, …).

use std::path::Path;
use svr_analysis::framedata::{FrameData, Move, shield};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [iso, character] = &args[..] else {
        eprintln!("usage: framedata <iso> <internal character id>");
        return Ok(());
    };
    let id: u8 = character.parse()?;
    let mut files = svr_render3d::iso::GameFiles::open_iso(Path::new(iso))?;
    let data = FrameData::load_one(&mut files, id)?;
    let Some(c) = data.get(id) else { return Ok(()) };
    println!(
        "jumpsquat {}, weight {}, landing {}, aerials' landing lag {:?}",
        c.jumpsquat, c.weight, c.landing, c.landing_lag
    );
    println!("\nout of shield:");
    for o in shield::from_shield(c) {
        println!("  frame {:<3} {:?} (state {})", o.frames, o.how, o.state);
    }
    println!("\nstate  move                  hits on / free on / best on shield");
    for m in c.moves().filter(|m| !m.hits.is_empty()) {
        println!(
            "{:<6} {:<21} {} / {} / {}",
            m.state,
            m.name,
            active(m),
            m.nth(m.free()),
            shield::best(c, m).map_or("-".into(), |a| format!("{a:+}")),
        );
    }
    Ok(())
}

fn active(m: &Move) -> String {
    let spans: Vec<String> = m
        .active()
        .iter()
        .map(|s| format!("{}-{}", m.nth(s.first), m.nth(s.last)))
        .collect();
    spans.join(", ")
}
