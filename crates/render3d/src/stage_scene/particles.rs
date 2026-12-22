//! The particles a stage makes: Battlefield's lights in the sky, Final Destination's stars and
//! what falls into its black hole, Fountain of Dreams' spray and glitter, Randall's puffs,
//! Whispy's leaves, Pokémon Stadium's torches and fireworks.
//!
//! Most are started by the stages' joint animations, on their joints; the others by the stages'
//! own code (`grizumi.c`, `grstory.c`, `grpstadium.c`, `grlast.c`, read in the decompilation). As
//! everywhere, their random numbers are ours, so they aren't at the same places as the game's.

use super::{FIRST_FRAME, PartScene, StageEvents, StageScene, runs_by_joint};
use crate::effects::PTCL_TRACK;
use crate::particles::place::turn_of;
use crate::particles::sim::Particle;
use crate::particles::{ParticleBank, Put, Rng, Space, System};
use crate::stage_play::{Past, last_hole};
use glam::{Mat4, Vec3};

/// A generator that runs long is replayed in pieces of this many frames, each of them a run of
/// its own that stops there and whose particles live on.
const PIECE: i32 = 200;
/// How long a generator's particles are followed after it stopped, beyond their own life.
const TAIL: i32 = 200;
/// The turn-by-turn chances of Stadium's fireworks and the dust round its changing field.
const FIREWORK: f32 = 1.0 / 200.0;
const DUST_PER_FRAME: u64 = 5;

/// The live particles of one generator, by its id (which says whose bank they are of).
#[derive(Clone, Debug)]
pub struct Grown {
    pub id: u32,
    pub particles: Vec<Particle>,
}

/// Where a generator is.
#[derive(Clone, Copy, Debug, PartialEq)]
enum On {
    /// On a joint of the drawn part `part`, following it.
    Joint { part: usize, joint: usize },
    /// In a space of its own at a joint, turned like it.
    Turned { part: usize, joint: usize },
    /// Where a joint was when it started.
    Once { part: usize, joint: usize },
    /// At a point.
    At(Vec3),
}

/// A generator a stage started.
#[derive(Clone, Copy, Debug)]
struct Source {
    id: u32,
    seed: u64,
    /// The replay frames it started and was stopped on.
    from: i32,
    until: Option<i32>,
    on: On,
    /// It goes on by itself without end (one that starts others, whose own description
    /// doesn't say so).
    endless: bool,
}

/// `(first frame, frame its generators are stopped)` of the pieces of `s` that may have live
/// particles on `frame`.
fn pieces(s: &Source, desc_frames: i32, desc_life: i32, frame: i32) -> Vec<(i32, i32)> {
    let runs = if s.endless || desc_frames <= 0 {
        i32::MAX
    } else {
        desc_frames
    };
    let end = s.until.unwrap_or(i32::MAX).min(s.from.saturating_add(runs));
    let tail = desc_life.saturating_add(TAIL);
    if frame < s.from || frame >= end.saturating_add(tail) {
        return Vec::new();
    }
    if runs <= 2 * PIECE {
        // (its own frames end it; what it started goes on)
        return vec![(s.from, s.until.unwrap_or(i32::MAX))];
    }
    let first = ((frame - s.from - PIECE - tail).max(0) + PIECE - 1) / PIECE;
    (first..=(frame - s.from) / PIECE)
        .map(|k| (s.from + k * PIECE, (s.from + (k + 1) * PIECE).min(end)))
        .filter(|(a, b)| a < b)
        .collect()
}

impl StageScene {
    /// The stage's particles on replay frame `frame`; `bank` finds the bank holding a generator.
    pub fn particles<'b>(
        &self,
        frame: i32,
        events: &StageEvents,
        bank: &dyn Fn(u32) -> Option<&'b ParticleBank>,
    ) -> Vec<Grown> {
        let mut out = Vec::new();
        for s in self.sources(frame, events) {
            let Some(bank) = bank(s.id) else { continue };
            let Some(d) = bank.generator(s.id) else { continue };
            for (from, stop) in pieces(&s, i32::from(d.gen_life), i32::from(d.life), frame) {
                let seed = mixed(s.seed ^ mixed(from as u64));
                let particles = self.grow(bank, &s, seed, (from, stop), frame, events);
                if !particles.is_empty() {
                    out.push(Grown { id: s.id, particles });
                }
            }
        }
        out
    }

    /// A piece of `s` run up to `frame`.
    fn grow(
        &self,
        bank: &ParticleBank,
        s: &Source,
        seed: u64,
        (from, stop): (i32, i32),
        frame: i32,
        events: &StageEvents,
    ) -> Vec<Particle> {
        let joint = |part: usize, joint: usize, n: i32| self.joint_at(part, joint, n, events);
        let mut still = None;
        let put = match s.on {
            On::At(p) => Put::Space(Space::at(p).scaled(Vec3::splat(self.file.scale))),
            On::Once { part, joint: j } => match joint(part, j, from) {
                Some((m, _)) => Put::Once(m),
                None => return Vec::new(),
            },
            On::Turned { part, joint: j } => match joint(part, j, frame.min(stop)) {
                // (its space is turned with the joint on every frame, its particles in it)
                Some((m, _)) => Put::Space(
                    Space::at(m.w_axis.truncate())
                        .turned(turn_of(m))
                        .scaled(Vec3::splat(self.file.scale)),
                ),
                None => return Vec::new(),
            },
            On::Joint { part, joint: j } => match joint(part, j, from) {
                Some((m, moves)) => {
                    still = (!moves).then_some(m);
                    Put::Joint(m)
                }
                None => return Vec::new(),
            },
        };
        let mut sys = System::new(bank, seed);
        if sys.spawn(s.id, put).is_none() {
            return Vec::new();
        }
        for n in from..=frame {
            if n >= stop {
                sys.generators.iter_mut().for_each(|g| g.dead = true);
            }
            let at = match s.on {
                On::Joint { part, joint: j } if n < stop => {
                    still.or_else(|| joint(part, j, n).map(|(m, _)| m))
                }
                _ => None,
            };
            sys.step(at);
            if sys.is_empty() {
                return Vec::new();
            }
        }
        sys.shown()
    }

    /// Where a joint of drawn part `part` is on replay frame `n`, and whether anything moves it.
    fn joint_at(&self, part: usize, joint: usize, n: i32, events: &StageEvents) -> Option<(Mat4, bool)> {
        let ps = self.parts.get(part)?;
        let file = self.file_of(ps)?;
        let p = file.parts.get(ps.part)?;
        let play = ps.playing(file, p.index, n, events);
        let (place, stretch) = match ps.jet {
            Some(k) => {
                let (at, k, _) = self.jet(k, &p.tree, events);
                (at, Some(k))
            }
            None => (file.placement(), None),
        };
        let covers = runs_by_joint(&p.tree, &play.runs);
        let (_, _, world) = ps.joints(p, &play, &covers, events, place, stretch);
        let mut moves = play.tilt != [0.0; 2];
        let mut at = Some(joint);
        while let Some(j) = at {
            let run = covers.get(j).copied().flatten().and_then(|r| play.runs.get(r));
            let a = run.and_then(|r| p.anims.get(r.set)?.get(j)?.as_ref());
            moves |= a.is_some_and(|a| {
                let moving = |t: &crate::anim::Track| (1..=10).contains(&t.kind) && t.keys.len() > 1;
                a.tracks.iter().any(moving)
            });
            at = p.tree.joints.get(j)?.parent.filter(|&q| q < j);
        }
        let mut at = *world.get(joint)?;
        if let Some(f) = ps.field(events) {
            moves |= f.scale != 1.0;
            at = Mat4::from_translation(Vec3::Y * f.lift)
                * Mat4::from_scale(Vec3::new(1.0, f.scale, 1.0))
                * at;
        }
        Some((at, moves))
    }

    /// The generators that may have live particles on `frame`.
    fn sources(&self, frame: i32, events: &StageEvents) -> Vec<Source> {
        let mut out = Vec::new();
        for (i, ps) in self.parts.iter().enumerate() {
            self.started_by_animations(i, ps, frame, events, &mut out);
        }
        self.started_by_code(frame, events, &mut out);
        out
    }

    /// Those the animations of drawn part `i` start: the keys of their particle tracks
    /// (`HSD_A_J_PTCL`, see [`crate::effects::Emit`]).
    fn started_by_animations(
        &self,
        i: usize,
        ps: &PartScene,
        frame: i32,
        events: &StageEvents,
        out: &mut Vec<Source>,
    ) {
        let Some(file) = self.file_of(ps) else { return };
        let Some(p) = file.parts.get(ps.part) else { return };
        let has_any = |s: &Vec<Option<crate::hsd::aobj::AObj>>| {
            let mut tracks = s.iter().flatten().flat_map(|a| &a.tracks);
            tracks.any(|t| t.kind == PTCL_TRACK)
        };
        if !p.anims.iter().any(has_any) {
            return;
        }
        if ps.jet.is_some_and(|k| !self.jet(k, &p.tree, events).2) {
            return;
        }
        // what plays now, and what played until a little earlier
        let (mut n, mut until) = (frame, None);
        for _ in 0..3 {
            let play = ps.playing(file, p.index, n, events);
            if !play.shown {
                return;
            }
            let covers = runs_by_joint(&p.tree, &play.runs);
            let born = ps.born(events);
            let mut began = born;
            for (j, run) in covers.iter().enumerate() {
                let Some(run) = run.and_then(|r| play.runs.get(r)) else {
                    continue;
                };
                let start = n - run.t.clamp(0.0, 1e6) as i32;
                let Some(a) = p.anims.get(run.set).and_then(|s| s.get(j)?.as_ref()) else {
                    continue;
                };
                let by_file = a.looping() || p.loops.get(run.set).copied().unwrap_or(false);
                let looped = run.past.map_or(by_file, |p| p == Past::Loop);
                let period = (looped && a.end.is_finite() && a.end >= 1.0).then_some(a.end as i32);
                for (k, key) in a
                    .tracks
                    .iter()
                    .filter(|t| t.kind == PTCL_TRACK)
                    .flat_map(|t| t.keys.iter().map(move |k| (t.start, k)))
                    .enumerate()
                {
                    began = began.max(start);
                    let (delay, key) = key;
                    let first = start + (key.frame - delay).clamp(0.0, 1e6) as i32;
                    let id = key.value.to_bits() >> 6;
                    // (the longest any generator runs, with its particles)
                    let from = |c: i32| first.saturating_add(c.saturating_mul(period.unwrap_or(0)));
                    let c0 = period.map_or(0, |p| ((n - first - LONGEST) / p).max(0));
                    let mut c = c0;
                    while from(c) <= n {
                        out.push(Source {
                            id,
                            seed: (i as u64) << 40 | (j as u64) << 24 | k as u64,
                            from: from(c),
                            until,
                            on: On::Joint { part: i, joint: j },
                            endless: false,
                        });
                        c += 1;
                        if period.is_none() {
                            break;
                        }
                    }
                }
            }
            if began <= born || frame - began > TAIL {
                return;
            }
            (n, until) = (began - 1, Some(began));
        }
    }

    /// The drawn part for part number `index` of its file, and of the field `kind` if given.
    fn drawn(&self, index: usize, kind: Option<u16>) -> Option<usize> {
        self.parts.iter().position(|ps| {
            let own = ps
                .src
                .checked_sub(1)
                .and_then(|k| self.extras.get(k))
                .map(|e| e.0);
            let part = self.file_of(ps).and_then(|f| f.parts.get(ps.part));
            own == kind && part.is_some_and(|p| p.index == index)
        })
    }

    /// Those the stage's own code starts.
    fn started_by_code(&self, frame: i32, events: &StageEvents, out: &mut Vec<Source>) {
        let scale = self.file.scale;
        let steady = |id: u32, on: On| Source {
            id,
            seed: u64::from(id),
            from: FIRST_FRAME,
            until: None,
            on,
            endless: true,
        };
        let mut push = |s: Source| out.push(s);
        match self.file.name.as_str() {
            "GrIz.dat" => {
                push(steady(0x7534, On::At(Vec3::ZERO)));
                push(steady(0x7536, On::At(Vec3::new(0.0, 1.0, -27.0) * scale)));
            }
            "GrNLa.dat" => {
                let hole = last_hole(&self.file, frame - FIRST_FRAME);
                if let (Some((from, until)), Some(part)) = (hole, self.drawn(7, None)) {
                    push(Source {
                        from: from + FIRST_FRAME,
                        until: Some(until + FIRST_FRAME),
                        ..steady(0x7531, On::Turned { part, joint: 5 })
                    });
                }
            }
            "GrSt.dat" => {
                let Some(part) = self.drawn(2, None) else { return };
                let mut rng = Rng::new(0x2c);
                let mut at = FIRST_FRAME + 1;
                while at <= frame {
                    if frame - at < TAIL {
                        push(Source {
                            seed: at as u64,
                            from: at,
                            endless: false,
                            ..steady(0x2c, On::Once { part, joint: 1 })
                        });
                    }
                    at += 11 + (rng.unit() * 20.0) as i32;
                }
            }
            "GrPs.dat" => self.stadium_sources(frame, events, &mut push),
            _ => {}
        }
    }

    /// Pokémon Stadium's: fireworks behind it all match long, and its fields' own.
    fn stadium_sources(&self, frame: i32, events: &StageEvents, push: &mut dyn FnMut(Source)) {
        let scale = self.file.scale;
        let mut once = |id: u32, from: i32, seed: u64, p: Vec3| {
            push(Source {
                id,
                seed,
                from,
                until: None,
                on: On::At(p * scale),
                endless: false,
            });
        };
        for n in (frame - 200).max(FIRST_FRAME)..=frame {
            let mut rng = Rng::new(mixed(n as u64));
            if rng.unit() < FIREWORK {
                let side = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
                let x = side * (100.0 + (rng.unit() * 200.0).floor());
                once(0x7530, n, n as u64, Vec3::new(x, -100.0, -660.0));
            }
        }
        // dust round a field on its way
        for n in (frame - 40).max(FIRST_FRAME)..=frame {
            if events.stadium_moves.iter().any(|m| m.contains(&n)) {
                let mut rng = Rng::new(mixed(n as u64 | 1 << 40));
                for k in 0..DUST_PER_FRAME {
                    once(0x7548, n, (n as u64) << 8 | k, on_the_rim(rng.unit()));
                }
            }
        }
        let fields = events.stadium.unwrap_or_default();
        let mut steady = |kind: u16, id: u32, on: On| {
            if let Some(field) = fields.get(kind) {
                push(Source {
                    id,
                    seed: u64::from(id) << 8 | u64::from(kind),
                    from: field.born,
                    until: None,
                    on,
                    endless: true,
                });
            }
        };
        const TORCHES: [(usize, u32); 7] = [
            (0x13, 0x753F),
            (0x14, 0x7549),
            (0x15, 0x7549),
            (0x16, 0x753F),
            (0x17, 0x753F),
            (0x18, 0x7549),
            (0x19, 0x753F),
        ];
        if let Some(part) = self.drawn(3, Some(3)) {
            for (joint, id) in TORCHES {
                steady(3, id, On::Joint { part, joint });
            }
        }
        steady(6, 0x7546, On::At(Vec3::ZERO));
        steady(9, 0x7544, On::At(Vec3::ZERO));
    }
}

/// The longest one of the animations' generators runs, with its particles (Final Destination's
/// stars, once around).
const LONGEST: i32 = 4200;

/// A seed that has nothing to do with its neighbours' (SplitMix64).
fn mixed(n: u64) -> u64 {
    let n = n.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    let n = (n ^ n >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let n = (n ^ n >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
    n ^ n >> 31
}

/// The rim of Stadium's changing field, corner by corner.
const RIM: [[f32; 2]; 8] = [
    [-50.0, 50.0],
    [50.0, 50.0],
    [70.0, 30.0],
    [70.0, -30.0],
    [50.0, -50.0],
    [-50.0, -50.0],
    [-70.0, -30.0],
    [-70.0, 30.0],
];

/// The point a share of the way along the rim.
fn on_the_rim(share: f32) -> Vec3 {
    let corner = |i: usize| Vec3::new(RIM[i % 8][0], 5.0, RIM[i % 8][1]);
    let whole: f32 = (0..8).map(|i| corner(i).distance(corner(i + 1))).sum();
    let mut left = share.clamp(0.0, 1.0) * whole;
    for i in 0..8 {
        let side = corner(i).distance(corner(i + 1));
        if left <= side {
            return corner(i).lerp(corner(i + 1), left / side);
        }
        left -= side;
    }
    corner(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(from: i32, until: Option<i32>, endless: bool) -> Source {
        Source {
            id: 1,
            seed: 0,
            from,
            until,
            on: On::At(Vec3::ZERO),
            endless,
        }
    }

    #[test]
    fn short_generators_run_in_one_piece() {
        let s = source(10, None, false);
        assert!(pieces(&s, 60, 30, 9).is_empty());
        // (generators it starts go on after it)
        assert_eq!(pieces(&s, 60, 30, 10), [(10, i32::MAX)]);
        assert_eq!(pieces(&s, 60, 30, 299), [(10, i32::MAX)]);
        assert!(pieces(&s, 60, 30, 300).is_empty());
        // stopped early
        let s = source(10, Some(20), false);
        assert_eq!(pieces(&s, 60, 30, 100), [(10, 20)]);
    }

    #[test]
    fn long_ones_overlap_and_dont_pile_up() {
        let s = source(0, None, true);
        assert_eq!(pieces(&s, 1, 10, 0), [(0, 200)]);
        for frame in [500, 5000, 50_000] {
            let p = pieces(&s, 0, 30, frame);
            assert!(p.len() <= 4, "{p:?}");
            // one after the other, up to this frame
            assert!(p.windows(2).all(|w| w[0].1 == w[1].0));
            let last = p.last().unwrap();
            assert!(last.0 <= frame && frame < last.1);
            // and every particle that could still live
            assert!(p[0].0 <= frame - 30 - TAIL);
        }
        // it stops with its time
        let s = source(0, Some(450), true);
        assert_eq!(pieces(&s, 0, 30, 460).last(), Some(&(400, 450)));
        assert!(pieces(&s, 0, 30, 680).is_empty());
    }

    #[test]
    fn fireworks_start_now_and_then() {
        let starts = |n: u64| Rng::new(mixed(n)).unit() < FIREWORK;
        let n = (0..20_000).filter(|n| starts(*n)).count();
        assert!((60..140).contains(&n), "{n}");
        // not in a row
        assert!((0..20_000).filter(|n| starts(*n) && starts(n + 1)).count() < 5);
    }

    #[test]
    fn the_rim_goes_all_the_way_round() {
        assert_eq!(on_the_rim(0.0), Vec3::new(-50.0, 5.0, 50.0));
        assert!(on_the_rim(1.0).distance(on_the_rim(0.0)) < 0.1);
        for k in 0..100 {
            let p = on_the_rim(k as f32 / 100.0);
            let edge = p.x.abs() > 69.9 || p.z.abs() > 49.9 || (p.x.abs() + p.z.abs() - 100.0).abs() < 0.1;
            assert!(edge, "{p}");
        }
    }
}
