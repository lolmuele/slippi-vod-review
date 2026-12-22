//! What each part of a stage does at a frame: which are shown, which animation sets they play
//! and since when, and the colour laid over them. This is the stages' own code, ported in
//! meaning from the Melee decompilation (`gr/grlast.c`, `grbattle.c`, `groldpupupu.c`,
//! `grstory.c`, `grizumi.c`), as functions of the frame:
//!
//! - Final Destination's backgrounds run through 17 steps, over and over (`grLast_8021B920`).
//! - Battlefield's change from one to another of three behind a grid tunnel at random moments
//!   ([`Changes`]).
//! - Whispy looks about, turns and blows (from the replay's events); the parts around him follow.
//!   What flies past far behind him does so at random moments ([`Flier`]).
//! - Everything else plays its first set from the start.

use std::ops::Range;

use crate::hsd::aobj::AObj;
use crate::particles::Rng;
use crate::stage::{Part, StageFile};
use glam::Vec3;

/// The joints an animation set is played on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// The whole part.
    All,
    /// This joint alone.
    Only(usize),
    /// This joint and everything under it.
    Under(usize),
}

/// What an animation does past its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Past {
    /// Holds its last frame.
    Hold,
    /// Starts over.
    Loop,
}

/// An animation set playing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    pub reach: Reach,
    pub set: usize,
    /// Frames since it started.
    pub t: f32,
    /// What it does at its end, if not what the file says.
    pub past: Option<Past>,
}

impl Run {
    fn all(set: usize, t: f32) -> Run {
        Run {
            reach: Reach::All,
            set,
            t,
            past: None,
        }
    }

    /// The time on `a`'s clock; `looped`: the part's own list says the set loops.
    pub fn clock(&self, a: &AObj, looped: bool) -> f32 {
        match self.past {
            Some(Past::Hold) => self.t.clamp(0.0, a.end.max(0.0)),
            Some(Past::Loop) => a.clock(self.t, true),
            None => a.clock(self.t, looped),
        }
    }
}

/// What a part does at a frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Playing {
    pub shown: bool,
    /// Later ones win on the joints they reach.
    pub runs: Vec<Run>,
    /// What played earlier, in order, each at the time it had reached: a track that hasn't started
    /// in the current set (a negative start) leaves the value an earlier set gave.
    pub before: Vec<Run>,
    /// A colour over its materials (`[r, g, b, amount]`).
    pub tint: [f32; 4],
    /// Its root's turn about x and y, on top of its own.
    pub tilt: [f32; 2],
    /// A joint its code turns about its own depth axis, and how far (Stadium's windmill).
    pub spin: Option<(usize, f32)>,
    /// Its code put its root here (in its own space) and shows only this joint and those under it.
    pub alone: Option<(Vec3, usize)>,
}

impl Playing {
    fn hidden() -> Playing {
        Playing {
            shown: false,
            runs: Vec::new(),
            before: Vec::new(),
            tint: [0.0; 4],
            tilt: [0.0; 2],
            spin: None,
            alone: None,
        }
    }

    fn runs(runs: Vec<Run>) -> Playing {
        Playing {
            shown: true,
            runs,
            before: Vec::new(),
            tint: [0.0; 4],
            tilt: [0.0; 2],
            spin: None,
            alone: None,
        }
    }
}

/// Battlefield's changes of background: the frame each starts on (the tunnel appears) and the
/// background (`map_head` part 1, 2 or 4) it leads to, in order.
pub type Changes = [(i32, u8)];

/// How long an animation set runs: its longest AObj.
pub fn set_end(set: &[Option<AObj>]) -> f32 {
    set.iter()
        .flatten()
        .map(|a| a.end)
        .filter(|e| e.is_finite())
        .fold(0.0, f32::max)
}

fn end_of(p: Option<&Part>, set: usize) -> i32 {
    p.and_then(|p| p.anims.get(set)).map_or(0.0, |s| set_end(s)) as i32
}

/// A colour animation of a stage's own (`yakumono_param`'s pointer number `n`; `lb_80014258`) at
/// `age` frames: the colour it lays over a part, and whether it is still running.
fn overlay(file: &StageFile, n: u32, age: i32) -> ([f32; 4], bool) {
    let a = &file.archive;
    let script = a.public("yakumono_param").and_then(|y| a.ptr(y + 4 * n).ok()?);
    let Some(mut at) = script else {
        return ([0.0; 4], false);
    };
    let rgba = |at: u32| -> Option<[f32; 4]> {
        let mut c = [0.0; 4];
        for (k, v) in c.iter_mut().enumerate() {
            *v = f32::from(a.u8(at + k as u32).ok()?) / 255.0;
        }
        Some(c)
    };
    let (mut from, mut to, mut since, mut frames) = ([0.0; 4], [0.0; 4], 0, 0);
    let now = |from: [f32; 4], to: [f32; 4], since: i32, frames: i32| {
        let k = if frames > 0 {
            ((age - since) as f32 / frames as f32).clamp(0.0, 1.0)
        } else {
            1.0
        };
        std::array::from_fn(|i| from[i] + (to[i] - from[i]) * k)
    };
    let mut clock = 0;
    // (the real ones have five commands)
    for _ in 0..32 {
        let Ok(w) = a.u32(at) else { break };
        let n = (w & 0xffff) as i32;
        match w >> 26 {
            // a colour at once
            0x12 => {
                let Some(c) = rgba(at + 4) else { break };
                (from, to, since, frames) = (c, c, clock, 0);
                at += 8;
            }
            // a colour in `n` frames
            0x13 => {
                let Some(c) = rgba(at + 4) else { break };
                (from, to, since, frames) = (now(from, to, since, frames), c, clock, n);
                at += 8;
            }
            // wait
            0x0b => {
                if age < clock + n {
                    return (now(from, to, since, frames), true);
                }
                clock += n;
                at += 4;
            }
            // no colour any more
            0x0c => {
                (from, to, since, frames) = ([0.0; 4], [0.0; 4], clock, 0);
                at += 4;
            }
            _ => break,
        }
    }
    (now(from, to, since, frames), false)
}

/// How long [`overlay`] runs.
fn overlay_frames(file: &StageFile, n: u32) -> i32 {
    (0..2000).find(|&k| !overlay(file, n, k).1).unwrap_or(0)
}

/// A step of Final Destination's backgrounds, in frames after the match's start.
struct LastStep {
    /// 1 to 17.
    step: u8,
    at: i32,
    frames: i32,
    /// When the backgrounds it shows were started.
    start: i32,
}

/// The match's start to "GO!": Final Destination's steps are only counted from there on
/// (`grLast_8021A9AC`), while the backgrounds move all along.
const LAST_WAITS: i32 = 84;

/// Final Destination's steps, one after the other (without end, unless the file is broken).
fn last_steps(file: &StageFile) -> impl Iterator<Item = LastStep> {
    /// How long a step that waits takes.
    const WAIT: i32 = 1802;
    let part = |i: usize| file.parts.iter().find(|p| p.index == i);
    let longest: [i32; 11] =
        std::array::from_fn(|set| (4..=8).map(|i| end_of(part(i), set)).max().unwrap_or(0) + 1);
    let fades: [i32; 4] = std::array::from_fn(|n| overlay_frames(file, n as u32));
    let (mut start, mut at) = (0i32, 0i32);
    (0..).map_while(move |n: usize| {
        let step = (n % 17 + 1) as u8;
        let frames = match step {
            1 if n == 0 => LAST_WAITS + WAIT,
            2 => longest[1],
            3 => 1,
            4 => longest[3],
            6 => longest[5],
            8 => longest[7],
            // until the black hole's spin is at its 100th frame of 160
            9 => WAIT + (100 - (at + WAIT - start)).rem_euclid(160),
            10 => 60,
            11 => longest[9],
            13 => fades[0].max(120),
            14 => fades[1],
            16 => fades[2].max(60),
            17 => fades[3],
            _ => WAIT,
        };
        let s = LastStep {
            step,
            at,
            frames,
            start,
        };
        at = at.checked_add(frames)?;
        if step == 16 {
            start = at;
        }
        Some(s)
    })
}

/// Final Destination's step: `(step, frames since it started, frames since the backgrounds
/// started)` at `t` frames after the match's start.
fn last_step(file: &StageFile, t: i32) -> (u8, i32, i32) {
    last_steps(file)
        .find(|s| t < s.at + s.frames)
        .map_or((1, 0, 0), |s| (s.step, t - s.at, t - s.start))
}

/// How long the first step of the round of steps going on at `t` took.
fn last_first(file: &StageFile, t: i32) -> i32 {
    last_steps(file)
        .take_while(|s| s.at <= t)
        .filter(|s| s.step == 1)
        .last()
        .map_or(0, |s| s.frames)
}

/// The frames (after the match's start) Final Destination's black hole was last open from and
/// until: its ninth step.
pub(crate) fn last_hole(file: &StageFile, t: i32) -> Option<(i32, i32)> {
    let hole = last_steps(file)
        .take_while(|s| s.at <= t)
        .filter(|s| s.step == 9)
        .last()?;
    Some((hole.at, hole.at + hole.frames))
}

/// How the part with the black hole leans about x and y (`grLast_8021ADD0`), `since` frames after
/// the backgrounds started: slowly to and fro, each way with a random pull (ours aren't the
/// game's), more and more in the ninth step and back in the tenth.
fn hole_tilt(since: i32, step: u8, age: i32) -> [f32; 2] {
    let much = match step {
        9 => ((age + 1) as f32 / 180.0).min(1.0),
        10 => (1.0 - (age + 1) as f32 / 58.0).max(0.0),
        _ => return [0.0; 2],
    };
    let deg = f32::to_radians(1.0);
    let mut rng = Rng::new(9);
    let mut pull = |way: f32| way * (rng.unit() * deg / 250.0 + deg / 1000.0);
    let furthest = [15.0 * deg, 10.0 * deg];
    let (mut at, mut speed, mut pulls) = ([0.0f32; 2], [0.0f32; 2], [pull(1.0), pull(-1.0)]);
    for _ in 0..since.clamp(0, 100_000) {
        for i in 0..2 {
            speed[i] = ((speed[i] + pulls[i]) * 0.99).clamp(-deg / 20.0, deg / 20.0);
            at[i] += speed[i];
            if at[i].abs() > furthest[i] {
                let back = -at[i].signum();
                at[i] = furthest[i].copysign(at[i]);
                speed[i] = back * speed[i].abs();
                pulls[i] = pull(back);
            }
        }
    }
    at.map(|a| a * much)
}

/// Final Destination's background colour (its fog's too) in the steps that change it, and whether
/// there is fog at all (not while the tunnel is the background).
pub fn last_background(file: &StageFile, t: i32) -> (Option<[f32; 3]>, bool) {
    let (step, age, _) = last_step(file, t);
    let mix = |a: [f32; 3], b: [f32; 3], n: f32| {
        let k = ((age + 1) as f32 / n).min(1.0);
        std::array::from_fn(|i| (a[i] + (b[i] - a[i]) * k) / 255.0)
    };
    const BLUE: [f32; 3] = [170.0, 202.0, 255.0];
    const GREY: [f32; 3] = [200.0; 3];
    let color = match step {
        10 => Some(mix([0.0; 3], BLUE, 120.0)),
        // (it goes on into the next step)
        11 => {
            let k = ((age + 61) as f32 / 120.0).min(1.0);
            Some(BLUE.map(|c| c * k / 255.0))
        }
        12 => Some(BLUE.map(|c| c / 255.0)),
        13 => Some(mix(BLUE, GREY, 120.0)),
        14 => Some(mix(GREY, [0.0; 3], 60.0)),
        // dark random colours, each reached in one to two seconds
        15 => {
            let k = age / 90;
            let pick = |k: i32| -> [f32; 3] {
                let bits = (k * 5 + 1).rem_euclid(7);
                std::array::from_fn(|i| if k > 0 && bits >> i & 1 != 0 { 30.0 } else { 0.0 })
            };
            let (a, b) = (pick(k), pick(k + 1));
            let into = (age % 90) as f32 / 90.0;
            Some(std::array::from_fn(|i| (a[i] + (b[i] - a[i]) * into) / 255.0))
        }
        _ => None,
    };
    (color, !(14..=16).contains(&step))
}

/// When Final Destination shakes the camera (as the black hole swallows the scene), in frames
/// after the match's start, up to `until`. Empty on other stages.
pub fn last_shakes(file: &StageFile, until: i32) -> Vec<Range<i32>> {
    if file.name != "GrNLa.dat" {
        return Vec::new();
    }
    last_steps(file)
        .take_while(|s| s.at < until)
        .filter(|s| matches!(s.step, 10 | 11))
        .map(|s| s.at..s.at + s.frames)
        .collect()
}

/// The set each step from 1 plays on the backgrounds' first joint.
const LAST_SETS: [usize; 17] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 8, 9, 10, 10, 0, 0, 0, 0];
/// The set the rest of each background (parts 4 to 8) plays all along.
const LAST_REST: [usize; 5] = [0, 4, 6, 8, 10];

fn last(file: &StageFile, part: usize, t: i32) -> Playing {
    let (step, age, since) = last_step(file, t);
    let fade = |n: u32| overlay(file, n, age).0;
    match part {
        4..=8 => {
            if (14..=16).contains(&step) {
                return Playing::hidden();
            }
            let set = LAST_SETS[usize::from(step) - 1];
            // (two steps keep the set of the one before)
            let t = match step {
                10 => age + 1900,
                13 => age + 1802,
                1 if since > age => age + overlay_frames(file, 3),
                _ => age,
            };
            let mut p = Playing::runs(vec![
                Run {
                    reach: Reach::Under(2),
                    ..Run::all(LAST_REST[part - 4], since as f32)
                },
                Run {
                    reach: Reach::Only(1),
                    past: Some(Past::Hold),
                    ..Run::all(set, t as f32)
                },
            ]);
            p.before = LAST_SETS
                .iter()
                .take(usize::from(step) - 1)
                .filter(|&&s| s < set)
                .map(|&s| Run {
                    reach: Reach::Only(1),
                    past: Some(Past::Hold),
                    // (every step lasts until its sets have ended)
                    ..Run::all(s, f32::MAX)
                })
                .collect();
            if part == 4 {
                // its last joint moves only in the first step
                let first = if step == 1 { age } else { last_first(file, t) };
                p.runs.push(Run {
                    reach: Reach::Only(16),
                    ..Run::all(0, first as f32)
                });
            }
            if part == 7 {
                p.tilt = hole_tilt(since, step, age);
            }
            p.tint = match step {
                13 => fade(0),
                17 => fade(3),
                _ => [0.0; 4],
            };
            p
        }
        9 => {
            if !(14..=16).contains(&step) {
                return Playing::hidden();
            }
            let before = match step {
                14 => 0,
                15 => overlay_frames(file, 1),
                _ => overlay_frames(file, 1) + 1802,
            };
            let mut p = Playing::runs(vec![Run::all(0, (before + age) as f32)]);
            p.tint = match step {
                14 => fade(1),
                16 => fade(2),
                _ => [0.0; 4],
            };
            p
        }
        _ => Playing::runs(vec![Run::all(0, t as f32)]),
    }
}

/// Changes for a match until frame `last`, picked by `seed`. The game picks the moments
/// (each 2400 to 3600 frames after the last change ended) and the backgrounds at random, and
/// where its random numbers stand isn't in a replay (we looked: no number of draws from the
/// recorded seed explains the moments seen in three matches). So these are as long apart as the
/// game's, but not at its moments.
pub fn changes_for(file: &StageFile, seed: u32, last: i32) -> Vec<(i32, u8)> {
    if file.name != "GrNBa.dat" {
        return Vec::new();
    }
    // (the game's own generator)
    let mut state = seed;
    let mut random = |n: u32| {
        state = state.wrapping_mul(214_013).wrapping_add(2_531_011);
        (n * (state >> 16)) >> 16
    };
    let took = change_frames(file).max(1);
    let (mut out, mut now, mut from) = (Vec::new(), 1u8, crate::stage_scene::FIRST_FRAME);
    loop {
        let at = from + 2400 + random(1200) as i32;
        if at > last {
            return out;
        }
        let others = [1, 2, 4].into_iter().filter(|&b| b != now);
        now = others.clone().nth(random(2) as usize).unwrap_or(1);
        out.push((at, now));
        from = at + took;
    }
}

/// How long Battlefield's tunnel plays before the backgrounds swap.
fn tunnel_frames(file: &StageFile) -> i32 {
    end_of(file.parts.iter().find(|p| p.index == 3), 0) + 1
}

/// How long one of Battlefield's changes takes, from the tunnel's first frame to the old
/// background's last.
pub fn change_frames(file: &StageFile) -> i32 {
    tunnel_frames(file) + overlay_frames(file, 0)
}

fn battlefield(file: &StageFile, part: usize, frame: i32, t: i32, changes: &Changes) -> Playing {
    let swap = tunnel_frames(file);
    // the last change that started, and the background before it
    let k = changes.iter().take_while(|c| c.0 <= frame).count();
    let (now, before) = (
        k.checked_sub(1).and_then(|i| changes.get(i)),
        k.checked_sub(2).and_then(|i| changes.get(i)),
    );
    let old = before.map_or((None, 1), |c| (Some(c.0), c.1));
    let into = now.map(|c| frame - c.0);
    match part {
        5 => Playing::hidden(),
        3 => match into {
            Some(age) if age < change_frames(file) => Playing::runs(vec![Run::all(0, age as f32)]),
            _ => Playing::hidden(),
        },
        1 | 2 | 4 => {
            let id = part as u8;
            let play = |since: Option<i32>| {
                let t = since.map_or(t, |s| frame - s - swap);
                Playing::runs(vec![Run::all(0, t as f32)])
            };
            match (now, into) {
                (Some(&(at, new)), Some(age)) if age >= swap => {
                    if id == new {
                        let mut p = play(Some(at));
                        p.tint = overlay(file, 0, age - swap).0;
                        p
                    } else if id == old.1 && age < change_frames(file) {
                        let mut p = play(old.0);
                        p.tint = overlay(file, 1, age - swap).0;
                        p
                    } else {
                        Playing::hidden()
                    }
                }
                _ if id == old.1 || (now.is_none() && id == 1) => play(old.0),
                _ => Playing::hidden(),
            }
        }
        _ => Playing::runs(vec![Run::all(0, t as f32)]),
    }
}

/// Frames from a blow's first frame to the one that pushes fighters (which the replay records).
const BLOW_TO_WIND: i32 = 45;
/// How long Whispy takes to turn before he blows the other way, and how long he rests between
/// two looks about (at random 180 to 360 frames).
const TURN: i32 = 34;
const REST: i32 = 270;

/// What Whispy is doing.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Whispy {
    /// Since when, looking which way (0 left, 1 right).
    Idle(i32, usize),
    Turning(i32, usize),
    Blowing(i32, usize),
}

/// Whispy at `frame`, `t` frames into the match; `blows`: when he began to push fighters, and
/// which way (1 left, 2 right).
fn whispy(frame: i32, t: i32, blows: &[(u8, i32)], ends: [i32; 2]) -> Whispy {
    let (mut since, mut side) = (frame - t, 1);
    for &(dir, at) in blows {
        let to = usize::from(dir.saturating_sub(1).min(1));
        let start = at - BLOW_TO_WIND;
        if frame < start {
            if to != side && frame >= start - TURN {
                return Whispy::Turning(start - TURN, to);
            }
            break;
        }
        side = to;
        if frame < start + ends[to] {
            return Whispy::Blowing(start, side);
        }
        since = start + ends[to];
    }
    Whispy::Idle(since, side)
}

fn dream_land(file: &StageFile, part: usize, frame: i32, t: i32, blows: &[(u8, i32)]) -> Playing {
    /// The sets of his face and body: idle, turning, blowing (left, right).
    const SETS: [[usize; 2]; 3] = [[4, 0], [2, 3], [5, 1]];
    let face = file.parts.iter().find(|p| p.index == 7);
    let ends = SETS[2].map(|s| end_of(face, s));
    let doing = whispy(frame, t, blows, ends);
    match part {
        // what flies past (see [`flier`])
        2 => Playing::hidden(),
        1 | 7 => {
            let (kind, start, side) = match doing {
                Whispy::Idle(s, d) => (0, s, d),
                Whispy::Turning(s, d) => (1, s, d),
                Whispy::Blowing(s, d) => (2, s, d),
            };
            let set = SETS[kind][side];
            let mut age = frame - start;
            if kind == 0 {
                let end = end_of(face, set);
                age %= end + REST;
                // (his body waits at the first frame, his face at the last)
                if part == 1 && age > end {
                    age = 0;
                }
            }
            Playing::runs(vec![Run::all(set, age as f32)])
        }
        // the grass: still until the first blow, then with each
        6 => {
            let last = blows
                .iter()
                .rev()
                .map(|&(dir, at)| (usize::from(dir != 1), at - BLOW_TO_WIND))
                .find(|b| b.1 <= frame);
            Playing::runs(match last {
                Some((side, start)) => vec![Run::all([1, 0][side], (frame - start) as f32)],
                None => Vec::new(),
            })
        }
        _ => Playing::runs(vec![Run::all(0, t as f32)]),
    }
}

/// One of those that fly past far behind Whispy (`grOldPupupu_80210D10`): King Dedede, Kracko, ...
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flier {
    /// The frame it sets off on.
    pub from: i32,
    /// Where (in the stage's own space).
    pub at: [f32; 3],
    /// Which joint of the part it is.
    pub joint: usize,
    /// How far into its way it is at once (frames; those after the first of a group).
    pub ahead: f32,
}

/// How many can be on their way at once: two groups of three (each group is at least three
/// quarters of its way along before the next sets off).
pub const FLIERS: usize = 6;

/// Dream Land's fliers in a match until frame `last`, picked by `seed`: as often, from where and
/// in groups as the game's, but not at its moments, which aren't in a replay (as with
/// [`changes_for`]).
pub fn fliers_for(file: &StageFile, seed: u32, last: i32) -> Vec<Flier> {
    /// Its joint, whether it goes from left to right, and whether it can come in threes.
    const KINDS: [(usize, bool, bool); 10] = [
        (1, true, true),
        (3, false, true),
        (5, false, true),
        (7, true, true),
        (9, true, false),
        (11, false, false),
        (13, true, false),
        (15, false, false),
        (17, true, false),
        (19, false, false),
    ];
    let a = &file.archive;
    let word = |n: u32| {
        let at = a.public("yakumono_param").filter(|_| file.name == "GrOp.dat")?;
        a.u16(at + 2 * n).ok().map(|v| f32::from(v as i16))
    };
    let (Some(least), Some(most), Some(spread)) = (word(0), word(1), word(2)) else {
        return Vec::new();
    };
    let (least, most) = (least.min(most).max(60.0), least.max(most).max(60.0));
    let mut rng = Rng::new(u64::from(seed) ^ 0x4F50);
    let mut out = Vec::new();
    let mut at = crate::stage_scene::FIRST_FRAME;
    loop {
        at += (least + (most - least) * rng.unit()) as i32 + 2;
        if at > last {
            return out;
        }
        let kind = (rng.unit() * KINDS.len() as f32) as usize;
        let (joint, right, threes) = KINDS[kind.min(KINDS.len() - 1)];
        let n = if threes && rng.unit() < 0.2 { 3 } else { 1 };
        // (from outside the picture, or further when the camera is far off, which we leave)
        let way = if right { -1.0 } else { 1.0 };
        let y = spread * (2.0 * rng.unit() - 1.0) + 20.0;
        out.extend((0..n).map(|i| Flier {
            from: at,
            at: [way * (250.0 + 10.0 * (n - i) as f32), y, -150.0],
            joint,
            ahead: 40.0 * i as f32,
        }));
    }
}

/// What copy `n` (of [`FLIERS`]) of the part of what flies past does at `frame`.
pub fn flier(file: &StageFile, n: usize, frame: i32, fliers: &[Flier]) -> Playing {
    let way = end_of(file.parts.iter().find(|p| p.index == 2), 0) as f32;
    let mine = fliers.iter().skip(n).step_by(FLIERS);
    let now = mine.take_while(|f| f.from <= frame).last();
    match now.map(|f| (f, (frame - f.from) as f32 + f.ahead)) {
        Some((f, t)) if t < way => Playing {
            alone: Some((f.at.into(), f.joint)),
            ..Playing::runs(vec![Run::all(0, t)])
        },
        _ => Playing::hidden(),
    }
}

/// What part `part` (its `map_head` index) of `file` does at replay frame `frame`, `t` frames
/// into the match. `blows`: Dream Land's recorded winds; `changes`: Battlefield's changes of
/// background.
pub fn playing(
    file: &StageFile,
    part: usize,
    frame: i32,
    t: i32,
    blows: &[(u8, i32)],
    changes: &Changes,
) -> Playing {
    match file.name.as_str() {
        "GrNLa.dat" => last(file, part, t),
        "GrNBa.dat" => battlefield(file, part, frame, t, changes),
        "GrOp.dat" => dream_land(file, part, frame, t, blows),
        "GrSt.dat" if part == 3 => Playing::runs(vec![
            Run::all(0, t as f32),
            Run {
                reach: Reach::Under(5),
                ..Run::all(1, t as f32)
            },
        ]),
        // the big screen (`grAnime_801C77FC`)
        "GrPs.dat" if part == 1 => Playing::runs(vec![Run {
            past: Some(Past::Loop),
            ..Run::all(0, t as f32)
        }]),
        // the windmill's sails (`grStadium_801D1B48`)
        "GrPs3.dat" if part == 9 => Playing {
            spin: Some((7, (-0.5 * t as f32).to_radians())),
            ..Playing::runs(vec![Run::all(0, t as f32)])
        },
        _ => Playing::runs(vec![Run::all(0, t as f32)]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whispy_turns_before_he_blows_the_other_way() {
        let blows = [(1, 1000), (1, 2000), (2, 3000)];
        let at = |frame: i32| whispy(frame, frame + 123, &blows, [321, 319]);
        assert_eq!(at(-123), Whispy::Idle(-123, 1));
        assert_eq!(at(920), Whispy::Idle(-123, 1));
        // the wind blows from 1000: his blow began 45 frames before, his turn 34 before that
        assert_eq!(at(921), Whispy::Turning(921, 0));
        assert_eq!(at(955), Whispy::Blowing(955, 0));
        assert_eq!(at(955 + 320), Whispy::Blowing(955, 0));
        assert_eq!(at(955 + 321), Whispy::Idle(955 + 321, 0));
        // the same way again: no turn
        assert_eq!(at(1954), Whispy::Idle(955 + 321, 0));
        assert_eq!(at(1955), Whispy::Blowing(1955, 0));
        assert_eq!(at(2925), Whispy::Turning(2921, 1));
        assert_eq!(at(9999), Whispy::Idle(2955 + 319, 1));
    }

    #[test]
    fn a_run_holds_or_loops() {
        let a = AObj {
            flags: 0,
            end: 10.0,
            tracks: Vec::new(),
            object: None,
        };
        let r = Run::all(0, 25.0);
        assert_eq!(r.clock(&a, true), 5.0);
        assert_eq!(r.clock(&a, false), 10.0);
        assert_eq!(
            Run {
                past: Some(Past::Hold),
                ..r
            }
            .clock(&a, true),
            10.0
        );
        assert_eq!(
            Run {
                past: Some(Past::Loop),
                ..r
            }
            .clock(&a, false),
            5.0
        );
    }

    /// The real files' steps and changes; skipped (passes) without `SVR_MELEE_ISO`.
    #[test]
    fn backgrounds_change_when_available() {
        let Some(mut files) = crate::iso::GameFiles::from_env() else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        let fd = StageFile::load(&mut files, "GrNLa.dat").unwrap();
        assert_eq!(last_step(&fd, 0), (1, 0, 0));
        assert_eq!(last_step(&fd, 1885).0, 1);
        assert_eq!(last_step(&fd, 1886), (2, 0, 1886));
        assert_eq!(last_step(&fd, 1886 + 201).0, 3);
        assert_eq!(last_step(&fd, 1886 + 202).0, 4);
        // (the next rounds aren't held up)
        assert_eq!((last_first(&fd, 5000), last_first(&fd, 30000)), (1886, 1802));
        // the galaxy at first, the tunnel in its step alone
        let shown = |part, t| playing(&fd, part, t - 123, t, &[], &[]).shown;
        assert!(shown(4, 0) && !shown(9, 0));
        let tunnel = (0..40000).find(|&t| last_step(&fd, t).0 == 15).unwrap();
        assert!(!shown(4, tunnel) && shown(9, tunnel));
        assert!(!last_background(&fd, tunnel).1 && last_background(&fd, 0).1);

        let bf = StageFile::load(&mut files, "GrNBa.dat").unwrap();
        let changes = [(3000, 4), (8000, 2)];
        let shown = |frame| -> Vec<usize> {
            (1..=5)
                .filter(|&p| playing(&bf, p, frame, frame + 123, &[], &changes).shown)
                .collect()
        };
        assert_eq!(change_frames(&bf), 601);
        assert_eq!(shown(2999), [1]);
        assert_eq!(shown(3000), [1, 3]);
        assert_eq!(shown(3401), [1, 3, 4]);
        assert_eq!(shown(3601), [4]);
        assert_eq!(shown(8100), [3, 4]);
        assert_eq!(shown(8500), [2, 3, 4]);
        assert_eq!(shown(9000), [2]);
        let made = changes_for(&bf, 7, 28800);
        assert!(made.len() >= 6, "{made:?}");
        let mut before = 1;
        for w in &made {
            assert!(w.1 != before && [1, 2, 4].contains(&w.1), "{made:?}");
            before = w.1;
        }
        for w in made.windows(2) {
            let wait = w[1].0 - w[0].0 - 601;
            assert!((2400..3600).contains(&wait), "{made:?}");
        }
        assert!(changes_for(&fd, 7, 28800).is_empty());

        let dl = StageFile::load(&mut files, "GrOp.dat").unwrap();
        assert!(fliers_for(&fd, 7, 28800).is_empty());
        let mut groups = [0; 4];
        for seed in 0..40 {
            let all = fliers_for(&dl, seed, 28800);
            let mut starts: Vec<i32> = all.iter().map(|f| f.from).collect();
            starts.dedup();
            assert!((7..=9).contains(&starts.len()), "{all:?}");
            for from in starts {
                groups[all.iter().filter(|f| f.from == from).count()] += 1;
            }
            // none is dropped for want of a copy to draw it with
            for frame in (0..28800).step_by(4800) {
                let on = |f: &&Flier| f.from <= frame && ((frame - f.from) as f32 + f.ahead) < 3999.0;
                let shown = (0..FLIERS).filter(|&n| flier(&dl, n, frame, &all).shown);
                assert_eq!(shown.count(), all.iter().filter(on).count());
            }
        }
        assert!(groups[0] == 0 && groups[2] == 0 && groups[1] > groups[3] && groups[3] > 0);
        // the new one comes up from black
        let tint = |p, frame| playing(&bf, p, frame, 0, &[], &changes).tint;
        assert_eq!(tint(4, 3401), [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(tint(1, 3401)[3], 0.0);
        assert!((tint(1, 3501)[3] - 0.5).abs() < 0.01);
    }
}
