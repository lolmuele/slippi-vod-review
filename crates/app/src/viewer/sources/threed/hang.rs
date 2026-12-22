//! The fighters' hair, capes, skirts and tails ([`svr_render3d::sway`]) on each frame of the replay.
//! They depend on the frames before: playing goes on from the last frame shown, a jump starts some
//! frames earlier.

use super::super::twod::frames::{GameFrames, PlayerState, PlayerTrack};
use super::fighters::Fighter;
use super::puppets::{self, Thrower};
use super::wear;
use glam::Vec3;
use std::sync::Mutex;
use svr_core::Frame;
use svr_render3d::gusts::{Doing, EXPLOSION, Gust, started, whispy_breaths};
use svr_render3d::puppet::Puppet;
use svr_render3d::script::Event;
use svr_render3d::stage::StageFile;
use svr_render3d::sway::{Around, Blows, Floor, Sway, Wind};

/// The frames gone through before one jumped to.
const RUN_IN: usize = 90;

/// A fighter's chains as last shown, and on which frame index.
#[derive(Default)]
pub struct Last(Mutex<Option<(usize, Now)>>);

/// The chains on one frame.
struct Now {
    body: Sway,
    /// Those of what it wears, and which copy of Kirby's that is.
    worn: Option<(Option<u8>, Sway)>,
}

/// Mewtwo's tail lies on the floor when he is held, although he is in the air
/// (`CapturePulledHi` to `CaptureFoot`).
const HELD: std::ops::RangeInclusive<u16> = 223..=232;
/// Thrown (`ThrownF` to `ThrownLwWomen`).
const THROWN: std::ops::RangeInclusive<u16> = 239..=243;

/// The floors under what hangs on `f` when it is as `s`.
fn floor<'a>(f: &'a Fighter, s: &PlayerState) -> Option<Floor<'a>> {
    let held = f.assets.code == "Mt" && HELD.contains(&s.state);
    let ground = f.ground.as_ref();
    // (one that is held or thrown has no feet on it)
    let feet = !(HELD.contains(&s.state) || THROWN.contains(&s.state));
    let own = (feet && !ground.holds(s.x, s.y)).then_some(s.y);
    (!s.airborne || held).then_some(Floor { ground, own })
}

/// Link's and Young Link's bombs, and their state once they have gone off.
const BOMBS: [u16; 2] = [0x3a, 0x3b];
const GONE_OFF: u8 = 5;
/// How long Whispy's last breath goes on after the replay recorded that he blows.
const WHISPY: usize = 279;

/// What the loader thread needs of the replay for the winds, besides the fighters' frames.
pub struct Air {
    first: Frame,
    /// Where bombs went off, by frame index.
    explosions: Vec<(usize, Vec3)>,
    /// Whispy starting to blow (frame index), and whether to the left.
    whispy: Vec<(usize, bool)>,
}

impl Air {
    pub fn of(game: &GameFrames) -> Air {
        let index = |n: Frame| usize::try_from(n - game.first).unwrap_or(0);
        let mut explosions = Vec::new();
        for n in game.first..=game.last {
            for it in game.items(n) {
                if BOMBS.contains(&it.kind) && it.state == GONE_OFF && it.state_age == 0 {
                    explosions.push((index(n), Vec3::new(it.x, it.y, 0.0)));
                }
            }
        }
        let blows = game.stage_events.whispy.iter().filter(|w| w.direction != 0);
        Air {
            first: game.first,
            explosions,
            whispy: blows.map(|w| (index(w.frame), w.direction == 1)).collect(),
        }
    }
}

/// Every wind of the match.
#[derive(Default)]
pub struct Winds {
    /// By the frame index they start on: from where, and what.
    gusts: Vec<(usize, Vec3, Gust)>,
    whispy: Vec<(usize, bool)>,
    /// Whispy's wind to the left and to the right.
    breath: Option<[Wind; 2]>,
}

impl Winds {
    /// Work out the winds from the fighters' actions (`players`: their tracks) and the stage's.
    pub fn new(fighters: &[Fighter], players: &[PlayerTrack], air: Air, stage: &StageFile) -> Winds {
        let mut gusts: Vec<_> = air
            .explosions
            .into_iter()
            .map(|(i, at)| (i, at, EXPLOSION))
            .collect();
        for f in fighters {
            if let Some(track) = players.get(f.track) {
                gusts_of(f, track, air.first, &mut gusts);
            }
        }
        gusts.sort_by_key(|g| g.0);
        Winds {
            gusts,
            whispy: air.whispy,
            breath: whispys_breath(stage),
        }
    }

    /// The wind on frame index `i`.
    fn on(&self, i: usize) -> Vec<Wind> {
        let to = self.gusts.partition_point(|g| g.0 <= i);
        let mut out: Vec<Wind> = self.gusts[..to]
            .iter()
            .rev()
            .take_while(|g| i - g.0 <= RUN_IN * 2)
            .filter_map(|(from, at, g)| g.wind(*at, (i - from) as i32))
            .collect();
        for (from, left) in &self.whispy {
            if let Some(since) = i.checked_sub(*from).filter(|n| *n <= WHISPY)
                && let Some([l, r]) = self.breath
            {
                let breath = if *left { l } else { r };
                out.extend(std::iter::repeat_n(breath, whispy_breaths(since as i32)));
            }
        }
        out
    }
}

/// Whispy's wind each way: where it blows is in the stage's own numbers.
fn whispys_breath(stage: &StageFile) -> Option<[Wind; 2]> {
    let a = &stage.archive;
    let at = a.public("yakumono_param")?;
    let f = |o: u32| a.f32(at + o).ok().filter(|v| v.is_finite());
    let (top, bottom) = (f(0x24)?, f(0x28)?);
    let blow = |way: Vec3, from: f32, to: f32| Wind {
        from: Blows::Along {
            way,
            low: [from, bottom],
            high: [to, top],
        },
        strength: 0.5,
    };
    Some([
        blow(Vec3::NEG_X, f(0x20)?, f(0x1c)?),
        blow(Vec3::X, f(0x14)?, f(0x18)?),
    ])
}

/// Every gust the actions of `f` start.
fn gusts_of(f: &Fighter, track: &PlayerTrack, first: Frame, out: &mut Vec<(usize, Vec3, Gust)>) {
    let a = &f.assets;
    let mut before: Option<&PlayerState> = None;
    let mut since = 0;
    let mut scripts = wear::Scripts::default();
    for i in 0..track.len() {
        let Some(s) = track.at(i).filter(|s| s.character == f.character) else {
            before = None;
            continue;
        };
        let starts = wear::starts(a, before, s);
        since = if starts { 0 } else { since + 1 };
        let from = before.filter(|_| !starts).map(|b| b.state_age);
        // (nothing goes on in hitlag)
        let held = before.is_some_and(|b| !starts && b.hitlag > 1.0);
        let events = scripts.step(a, before, s, wear::ahead(track, i));
        before = Some(s);
        if held {
            continue;
        }
        let gusts = started(&Doing {
            code: &a.code,
            state: s.state,
            starts,
            age: s.state_age,
            from,
            since,
            events: &events,
        });
        if gusts.is_empty() {
            continue;
        }
        let n = first + i32::try_from(i).unwrap_or(i32::MAX);
        let joints = puppets::joints(f, track, first, n);
        for g in gusts {
            let joint = if g.own_part {
                a.script_joint(usize::from(g.part))
            } else {
                a.script_bone(g.part, true)
            };
            let at = joints
                .as_ref()
                .filter(|_| g.part != 0)
                .and_then(|j| j.get(joint))
                .map_or(Vec3::new(s.x, s.y, 0.0), |m| {
                    m.transform_point3(Vec3::new(g.offset[0], g.offset[1], 0.0))
                });
            out.push((i, at + Vec3::X * g.ahead * s.facing, g));
        }
    }
}

/// Marth's and Roy's capes hang freely while Whispy's wind blows (`ftCo_8009E614`).
fn let_go(code: &str, wind: &[Wind]) -> bool {
    matches!(code, "Ms" | "Fe") && wind.iter().any(|w| matches!(w.from, Blows::Along { .. }))
}

/// Put the hanging joints of fighter `f` on frame index `i` into its `puppet`; those of what it
/// wears are returned. `winds` are the match's.
pub(super) fn dress<'a>(
    f: &'a Fighter,
    track: &'a PlayerTrack,
    first: Frame,
    i: usize,
    thrower: Thrower<'a>,
    winds: &Winds,
    puppet: &mut Puppet,
) -> Option<Sway> {
    let a = &f.assets;
    if a.chains.is_empty() && a.accessory.is_none() && a.copies.is_empty() {
        return None;
    }
    let mut last = f.hangs.0.lock().unwrap_or_else(|e| e.into_inner());
    let (mut at, mut now) = match last.take() {
        Some((n, s)) if n <= i && i - n <= RUN_IN => (n + 1, Some(s)),
        _ => (i.saturating_sub(RUN_IN), None),
    };
    while at <= i {
        now = step(f, track, first, at, thrower, winds, now);
        at += 1;
    }
    let now = now?;
    a.chains.dress(&now.body, &a.model.tree, &mut puppet.joints);
    let worn = now.worn.as_ref().map(|(_, s)| s.clone());
    *last = Some((i, now));
    worn
}

/// The chains on frame index `i`, from how they were on the frame before.
fn step<'a>(
    f: &'a Fighter,
    track: &'a PlayerTrack,
    first: Frame,
    i: usize,
    thrower: Thrower<'a>,
    winds: &Winds,
    before: Option<Now>,
) -> Option<Now> {
    let a = &f.assets;
    let s = track.at(i).filter(|s| s.character == f.character)?;
    let Some(body) = puppets::puppet(f, track, first, i, thrower) else {
        // not drawn: they wait
        return before;
    };
    let world = a.placed(&body, puppets::place(f, track, i)?);
    let was = i
        .checked_sub(1)
        .and_then(|p| track.at(p))
        .filter(|_| before.is_some());
    let (mut sway, worn_before) = match before {
        Some(b) => (b.body, b.worn),
        None => (a.chains.start(&body.joints, &world), None),
    };
    let starts = wear::starts(a, was, s);
    let wind = winds.on(i);
    let free = let_go(&a.code, &wind);
    let was_free = was.is_some() && i > 0 && let_go(&a.code, &winds.on(i - 1));
    if free {
        a.chains.let_go(&mut sway);
    } else if (starts || was_free)
        && let Some(e) = wear::entry(a, s)
        && let Some((_, flags)) = a.actions.of_entry(&a.anims, e)
    {
        a.chains.plays(&mut sway, e, flags);
    }
    for e in wear::Scripts::up_to(a, track, i).step(a, was, s, wear::ahead(track, i)) {
        if let Event::Sway { part } = e
            && !free
        {
            a.chains.toggle(&mut sway, a.script_joint(usize::from(part)));
        }
    }
    // (they stand still in hitlag, from the frame of the hit on)
    let around = Around {
        floor: floor(f, s),
        wind: &wind,
    };
    let held = s.hitlag > 0.0;
    if !held {
        a.chains
            .step(&mut sway, &a.model.tree, &body.joints, &world, around);
    }
    // what it wears swings all the time, on the body as it has just come to hang
    let copy = wear::on(f, i).and_then(|w| w.copy);
    let mut hung = body.joints;
    a.chains.dress(&sway, &a.model.tree, &mut hung);
    let hung = Puppet { joints: hung, ..body };
    let world = a.placed(&hung, puppets::place(f, track, i)?);
    let worn = a.swinging(copy, &world, hung.animation.as_ref()).map(|w| {
        let mut sway = match worn_before {
            Some((c, s)) if c == copy => s,
            _ => w.chains.start(&w.joints, &w.world),
        };
        if !held {
            w.chains.step(&mut sway, w.tree, &w.joints, &w.world, around);
        }
        (copy, sway)
    });
    Some(Now { body: sway, worn })
}
