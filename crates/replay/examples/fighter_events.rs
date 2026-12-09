//! Lists the moments the 3D view's effects start from: per port, every frame the action state
//! changes into a death, a damage or a guard state, the percent goes up, hitlag starts, or a
//! stock is lost. `cargo run -p svr-replay --example fighter_events -- <file.slp> [from] [to]`.

use std::path::Path;

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: fighter_events <file.slp> [from] [to]");
        return;
    };
    let r = match svr_replay::read_frames(Path::new(&path)) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("{path}: {e}");
            return;
        }
    };
    let (Some(first), Some(last)) = (r.first_frame(), r.last_frame()) else {
        return;
    };
    let from: i32 = args.next().and_then(|a| a.parse().ok()).unwrap_or(first);
    let to: i32 = args.next().and_then(|a| a.parse().ok()).unwrap_or(last);
    for (pi, port) in r.frames.ports.iter().enumerate() {
        let post = &port.leader.post;
        let mut prev: Option<(u16, f32, f32, u8)> = None;
        for f in from.max(first)..=to.min(last) {
            let Some(row) = r.row(f) else { continue };
            macro_rules! g {
                ($c:expr) => {
                    $c.as_ref().and_then(|c| c.values().get(row).copied())
                };
            }
            let state = post.state.values().get(row).copied().unwrap_or(0);
            let pct = post.percent.values().get(row).copied().unwrap_or(0.0);
            let hitlag = g!(post.hitlag).unwrap_or(0.0);
            let stocks = post.stocks.values().get(row).copied().unwrap_or(0);
            let x = post.position.x.values().get(row).copied().unwrap_or(0.0);
            let y = post.position.y.values().get(row).copied().unwrap_or(0.0);
            let lal = post.last_attack_landed.values().get(row).copied().unwrap_or(0);
            let lhb = post.last_hit_by.values().get(row).copied().unwrap_or(0);
            let age = g!(post.state_age).unwrap_or(0.0);
            let shield = post.shield.values().get(row).copied().unwrap_or(0.0);
            if let Some((ps, pp, ph, pk)) = prev {
                let mut why = Vec::new();
                if state != ps
                    && (state <= 10
                        || (75..=91).contains(&state)
                        || (178..=182).contains(&state)
                        || (205..=211).contains(&state))
                {
                    why.push(format!("state {ps}->{state}"));
                }
                if pct > pp {
                    why.push(format!("pct {pp}->{pct}"));
                }
                if hitlag > 0.0 && ph <= 0.0 {
                    why.push(format!("hitlag {hitlag}"));
                }
                if stocks != pk {
                    why.push(format!("stocks {pk}->{stocks}"));
                }
                if !why.is_empty() {
                    println!(
                        "P{} f{f}: {} | state {state} age {age} pos ({x:.1},{y:.1}) lal {lal} lhb {lhb} shield {shield:.1}",
                        pi + 1,
                        why.join(", ")
                    );
                }
            }
            prev = Some((state, pct, hitlag, stocks));
        }
    }
}
