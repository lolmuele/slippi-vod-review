fn main() {
    let a: Vec<String> = std::env::args().collect();
    let r = svr_replay::read_frames(std::path::Path::new(&a[1])).unwrap();
    let g = svr_analysis::stats::Game::from_replay(&r);
    let from: i32 = a[2].parse().unwrap();
    let to: i32 = a[3].parse().unwrap();
    for f in &g.frames {
        if f.frame < from || f.frame > to { continue; }
        let mut s = format!("{:6}", f.frame);
        for p in 0..4u8 {
            if let Some(pf) = f.player(p) {
                let q = &pf.post;
                s += &format!(" | P{} {:#05x} x{:7.1} y{:6.1} d{:+} %{:5.1} {}", p + 1, q.state, q.x, q.y, q.direction, q.percent, if q.airborne==Some(true) {"A"} else {"G"});
            }
        }
        println!("{s}");
    }
}
