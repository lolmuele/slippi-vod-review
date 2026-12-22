//! What items and projectiles show besides their models: the effects their own code starts (see
//! `svr_render3d::effects::items`) and where their hitboxes land on a fighter.

use super::super::twod::frames::{GameFrames, ItemState, PlayerTrack};
use super::effects::{Clock, EffectLibrary, Length, Run, Shown, Target, particles, show_model};
use super::items::Places;
use glam::{Mat3, Mat4, Vec3};
use std::collections::BTreeMap;
use std::f32::consts::FRAC_PI_2;
use svr_core::Frame;
use svr_render3d::effects::dispatch::Thing;
use svr_render3d::effects::hits;
use svr_render3d::effects::items::{self, Hold, ITEMS, ItemEffect, Now, SHELL_LIFE, What, When};
use svr_render3d::particles::place::{scale_of, started_by_model};
use svr_render3d::particles::{Put, Rng, Space};
use svr_render3d::script::Hitbox;

/// How far back an item's effect is followed (longer than any projectile flies).
const ITEM_LOOKBACK: i32 = 400;

/// An effect that isn't on an item any more shows for less than this.
const LEFT_OVER: i32 = 120;

/// The items there on `frame` (none outside the replay).
fn items_on(game: &GameFrames, frame: Frame) -> &[ItemState] {
    if (game.first..=game.last).contains(&frame) {
        game.items(frame)
    } else {
        &[]
    }
}

/// One item's frames, oldest first.
struct Track {
    frames: Vec<(Frame, ItemState)>,
}

impl Track {
    fn at(&self, f: Frame) -> Option<&ItemState> {
        let i = self.frames.binary_search_by_key(&f, |(n, _)| *n).ok()?;
        self.frames.get(i).map(|(_, it)| it)
    }

    /// The item on `f`, or on the last frame before that it was there.
    fn latest(&self, f: Frame) -> Option<&(Frame, ItemState)> {
        let i = self.frames.partition_point(|(n, _)| *n <= f);
        self.frames.get(i.checked_sub(1)?)
    }

    fn now(&self, game: &GameFrames, f: Frame) -> Option<Now> {
        self.at(f).map(|it| Now {
            state: it.state,
            age: it.state_age,
            vel: it.vel,
            owner: it.owner,
            owner_in: owner(game, it.owner)
                .and_then(|t| t.at(usize::try_from(f - game.first).ok()?))
                .filter(|s| s.present)
                .map(|s| (s.state, s.state_age.max(0.0) as u32)),
        })
    }
}

/// Joint `joint` of `it` in the world: its model's, or its place when it has no model or no such
/// joint.
fn joint_of(places: &Places, frame: Frame, it: &ItemState, joint: usize) -> Mat4 {
    if joint == items::END
        && let Some(c) = places.chain(it, frame)
    {
        return Mat4::from_translation(c.end);
    }
    let m = places.joints(it, frame).get(joint).copied();
    m.filter(|m| m.is_finite())
        .unwrap_or_else(|| places.of(it, frame))
}

/// Add the effects the items' code started that still show on `frame`.
pub fn show(lib: &EffectLibrary, places: &Places, game: &GameFrames, frame: Frame, out: &mut Shown) {
    let mut tracks: BTreeMap<(u16, u32), Track> = BTreeMap::new();
    let from = (frame - ITEM_LOOKBACK).max(game.first);
    for f in from..=frame {
        for it in items_on(game, f)
            .iter()
            .filter(|it| items::has(it.kind) || starts_particles(places, it))
        {
            let t = tracks
                .entry((it.kind, it.spawn_id))
                .or_insert(Track { frames: Vec::new() });
            t.frames.push((f, *it));
        }
        for mut it in places.unseen(f) {
            (it.x, it.y) = (it.x + it.vel[0], it.y + it.vel[1]);
            let frames = vec![(f, it)];
            tracks.insert((it.kind, it.spawn_id), Track { frames });
        }
    }
    for ((kind, spawn), track) in &tracks {
        let (Some(&(first, _)), Some(&(last, _))) = (track.frames.first(), track.frames.last()) else {
            continue;
        };
        if last < frame - LEFT_OVER {
            continue;
        }
        animated(lib, places, track, frame, u64::from(*spawn) << 40, out);
        // made with others, not as the first of them (they are made one after the other)
        let follows = spawn
            .checked_sub(1)
            .and_then(|s| tracks.get(&(*kind, s)))
            .and_then(|t| t.frames.first())
            .is_some_and(|(n, _)| *n == first);
        let effects = ITEMS.iter().enumerate();
        for (ei, e) in effects.filter(|(_, e)| e.kinds.contains(kind) && !(e.first && follows)) {
            for f0 in first..=(last + 1).min(frame) {
                // an item already there when the search starts wasn't made then
                if f0 == from && from > game.first {
                    continue;
                }
                let (before, now) = (track.now(game, f0 - 1), track.now(game, f0));
                if !items::starts(e.when, before.as_ref(), now.as_ref()) {
                    continue;
                }
                let seed = u64::from(*spawn) << 40 ^ (f0 as u64) << 16 ^ (ei as u64) << 8 ^ 0x4954;
                one(lib, places, game, track, e, f0, frame, seed, out);
            }
        }
    }
}

/// Whether the animation of `it`'s state starts particles.
fn starts_particles(places: &Places, it: &ItemState) -> bool {
    let m = places.model(it.kind);
    let state = m.and_then(|m| m.article.states.get(usize::from(it.state)));
    state.is_some_and(|s| !s.emits(0).is_empty())
}

/// The particles the animations of the item `track` started on its joints, as they show on
/// `frame`.
fn animated(lib: &EffectLibrary, places: &Places, track: &Track, frame: Frame, seed: u64, out: &mut Shown) {
    let Some(&(_, any)) = track.frames.first() else {
        return;
    };
    let Some(m) = places.model(any.kind) else {
        return;
    };
    let gone = track.frames.last().map_or(frame, |(l, _)| l + 1);
    for &(f0, it) in &track.frames {
        let Some(state) = m.article.states.get(usize::from(it.state)) else {
            continue;
        };
        for e in state
            .emits(it.state_age)
            .into_iter()
            .filter(|e| e.at == it.state_age)
        {
            let on = |j: usize| {
                move |t: i32| {
                    let (f, it) = track.latest(f0 + t)?;
                    Some(joint_of(places, *f, it, j))
                }
            };
            let joint = on(e.joint);
            let (Some(at), Some(root)) = (joint(0), on(0)(0)) else {
                continue;
            };
            let run = Run {
                joint: Some(&joint),
                stop: (gone <= frame).then_some(gone - f0),
                ..Run::of(e.id, started_by_model(e.id, at, root, false))
            };
            let seed = seed ^ (f0 as u64) << 16 ^ (e.joint as u64) << 8 ^ 0x414e;
            particles(lib, &run, seed, frame - f0, &mut out.particles);
        }
    }
}

/// The fighter at `port` (of the Ice Climbers, Popo).
fn owner(game: &GameFrames, port: Option<u8>) -> Option<&PlayerTrack> {
    game.players.iter().find(|t| Some(t.port) == port && !t.follower)
}

/// How far the fighter at `port` moved from the frame before `f` to `f`.
fn moved(game: &GameFrames, port: Option<u8>, f: Frame) -> Option<Vec3> {
    let track = owner(game, port)?;
    let on = |f: Frame| {
        track
            .at(usize::try_from(f - game.first).ok()?)
            .filter(|s| s.present)
    };
    let (a, b) = (on(f - 1)?, on(f)?);
    Some(Vec3::new(b.x - a.x, b.y - a.y, 0.0))
}

/// Effect `e` of the item `track`, started on `f0`, as it shows on `frame`.
#[allow(clippy::too_many_arguments)]
fn one(
    lib: &EffectLibrary,
    places: &Places,
    game: &GameFrames,
    track: &Track,
    e: &ItemEffect,
    f0: Frame,
    frame: Frame,
    seed: u64,
    out: &mut Shown,
) {
    let Some(&(_, it)) = track.latest(f0) else {
        return;
    };
    let age = frame - f0;
    if std::env::var_os("SVR_FX_DEBUG").is_some() {
        eprintln!(
            "item: frame {frame} kind {:#x} state {} {:x?} from {f0}",
            it.kind, it.state, e.what
        );
    }
    let offset = Vec3::from(e.offset);
    let joint = |t: i32| {
        let (f, it) = track.latest(f0 + t)?;
        Some(Mat4::from_translation(offset) * joint_of(places, *f, it, e.joint))
    };
    let Some(m) = joint(0) else { return };
    let mut start = m.w_axis.truncate();
    if e.spread > 0.0 {
        let mut dice = Rng::new(seed ^ 0x5350);
        start += Vec3::from([(); 3].map(|()| (2.0 * dice.unit() - 1.0) * e.spread));
    }
    if e.hold == Hold::FixedAlong {
        start -= Vec3::new(it.vel[0], it.vel[1], 0.0);
        // (the laser leaves the gun where the frame began, the flash where its holder is by now)
        start += moved(game, it.owner, f0).unwrap_or_default();
    }
    // the item takes what is on it along when it goes, or its state's end does
    let gone = (f0..=frame).find(|&f| match (e.when, track.at(f)) {
        (_, None) => true,
        (When::While(state), Some(i)) => i.state != state,
        _ => false,
    });
    let fixed = matches!(
        e.hold,
        Hold::Fixed | Hold::FixedFacing | Hold::FixedAway | Hold::FixedAlong
    );
    let stop = gone.map(|g| g - f0).filter(|_| !fixed);
    let turn = match e.hold {
        Hold::SpaceFacing | Hold::FixedFacing => Mat3::from_rotation_y(it.facing.signum() * FRAC_PI_2),
        Hold::FixedAway => Mat3::from_rotation_y(-it.facing.signum() * FRAC_PI_2),
        Hold::FixedAlong => {
            Mat3::from_rotation_z(svr_render3d::trig::atan2(it.vel[1], it.vel[0]))
                * Mat3::from_rotation_y(FRAC_PI_2)
        }
        _ => Mat3::IDENTITY,
    };
    let thing = match e.what {
        What::Thing(t) => t,
        What::Flame(id) => Thing::Generator(id + items::flame(it.spawn_id)),
        What::Shell => {
            shell(lib, start, 1.0, age, seed, out);
            return;
        }
    };
    match thing {
        Thing::Model { file, index } => {
            let Some(key) = lib.key(file, index) else { return };
            let placed = |_: i32| Some(Mat4::from_translation(start) * Mat4::from_mat3(turn));
            show_model(
                lib,
                key,
                &placed,
                Clock::running(age),
                0,
                Length::Animation(None),
                seed,
                out,
            );
        }
        Thing::Generator(id) => {
            let own = Space::at(start).turned(turn);
            let put = match e.hold {
                Hold::Joint => Put::Joint(m),
                Hold::Fixed => Put::At(start),
                Hold::FixedFacing | Hold::FixedAway | Hold::FixedAlong => Put::Space(own),
                Hold::Space | Hold::SpaceFacing => Put::JointSpace {
                    joint: m,
                    space: own,
                    scale: false,
                },
                Hold::SpaceSized => Put::JointSpace {
                    joint: m,
                    space: own.scaled(scale_of(m)),
                    scale: false,
                },
            };
            let run = Run {
                joint: (!fixed).then_some(&joint as &dyn Fn(i32) -> Option<Mat4>),
                stop,
                flip: e.hold == Hold::FixedAway && it.facing > 0.0,
                ..Run::of(id, put)
            };
            particles(lib, &run, seed, age, &mut out.particles);
        }
    }
}

/// The pieces, `size` times their model's size, of an egg's shell that broke `age` frames ago at
/// `at`.
pub fn shell(lib: &EffectLibrary, at: Vec3, size: f32, age: i32, seed: u64, out: &mut Shown) {
    for (i, p) in items::shell(seed).into_iter().enumerate() {
        let Some(key) = lib.key(0, p.model) else { continue };
        let placed = |t: i32| {
            let turned = Mat4::from_mat3(p.turn) * Mat4::from_scale(Vec3::splat(size));
            Some(Mat4::from_translation(at + p.flown(t)) * turned)
        };
        let length = Length::Animation(Some(SHELL_LIFE));
        show_model(
            lib,
            key,
            &placed,
            Clock::running(age),
            0,
            length,
            seed ^ i as u64,
            out,
        );
    }
}

/// Items that hurt their own thrower too: the common items, Link's and Young Link's bombs.
fn hurts_owner(kind: u16) -> bool {
    kind <= 0x2a || matches!(kind, 0x3a | 0x3b)
}

/// The hitboxes the items have on `hit`: each item as it was the frame before (or was made), the
/// hitbox, and where its middle went from and to.
fn hitboxes(places: &Places, game: &GameFrames, hit: Frame) -> Vec<(ItemState, Hitbox, Vec3, Vec3)> {
    let mut out = Vec::new();
    let (then, now) = (items_on(game, hit - 1), items_on(game, hit));
    // each as it was the frame before, moved on (a projectile is gone or in another state once
    // it hit), and the ones made on this frame or changed
    let moved = then.iter().map(|b| {
        let same = |i: &&ItemState| i.spawn_id == b.spawn_id && i.kind == b.kind;
        let to = match now.iter().find(same) {
            Some(n) => [n.x, n.y],
            None => [b.x + b.vel[0], b.y + b.vel[1]],
        };
        let after = ItemState {
            x: to[0],
            y: to[1],
            state_age: b.state_age + 1,
            ..*b
        };
        (*b, after)
    });
    let changed = now.iter().filter(|n| n.state_age == 0).map(|n| (*n, *n));
    let unseen = places.unseen(hit).into_iter().map(|n| {
        let after = ItemState {
            x: n.x + n.vel[0],
            y: n.y + n.vel[1],
            ..n
        };
        (n, after)
    });
    for (from, to) in moved.chain(changed).chain(unseen) {
        let Some(m) = places.model(from.kind) else {
            continue;
        };
        let Some(state) = m.article.states.get(usize::from(from.state)) else {
            continue;
        };
        let on = hits::active(&state.script, to.state_age as f32);
        if on.iter().all(Option::is_none) {
            continue;
        }
        let (a, b) = (places.joints(&from, hit - 1), places.joints(&to, hit));
        for h in on.into_iter().flatten() {
            let bone = usize::from(h.bone);
            if let (Some(a), Some(b)) = (a.get(bone), b.get(bone)) {
                let (a, b) = (a.transform_point3(h.offset), b.transform_point3(h.offset));
                out.push((from, h, a, b));
            }
        }
    }
    out
}

/// Where on `hit` an item's hitbox came nearest one of the `targets` of the fighter at `port`, or
/// of the item with spawn id `me`: how far it was off (0: it touched), the point on the target
/// and the hitbox. The first that touches wins, as in the game.
pub fn touching(
    places: &Places,
    game: &GameFrames,
    port: Option<u8>,
    me: Option<u32>,
    hit: Frame,
    targets: &[Target],
) -> Option<(f32, Vec3, Hitbox)> {
    let mut best: Option<(f32, Vec3, Hitbox)> = None;
    for (it, h, from, to) in hitboxes(places, game, hit) {
        let own = it.owner.is_some() && it.owner == port && !hurts_owner(it.kind);
        if own || Some(it.spawn_id) == me {
            continue;
        }
        for &(ta, tb, hr, tm) in targets {
            let (p, overlap) = hits::touch(from, to, h.size, ta, tb, hr, tm);
            if !p.is_finite() {
                continue;
            }
            if overlap >= 0.0 {
                return Some((0.0, p, h));
            }
            if best.is_none_or(|(g, _, _)| -overlap < g) {
                best = Some((-overlap, p, h));
            }
        }
    }
    best
}

/// The items whose attack met one of `own` on `hit`: hitboxes or hurtboxes of the fighter at
/// `port` (each a [`Target`] and what it deals; `clash`: only the attacks other attacks can meet):
/// where, what both deal (the fighter's first), and whether the item was gone or another thing by
/// the end of the frame.
pub fn meeting(
    places: &Places,
    game: &GameFrames,
    port: u8,
    hit: Frame,
    own: &[(Target, f32)],
    clash: bool,
) -> Vec<(Vec3, [f32; 2], bool)> {
    let mut out = Vec::new();
    let mut met: Vec<(u16, u32)> = Vec::new();
    for (it, h, from, to) in hitboxes(places, game, hit) {
        let id = (it.kind, it.spawn_id);
        if clash && !h.clanks || it.owner == Some(port) && !hurts_owner(it.kind) || met.contains(&id) {
            continue;
        }
        let meets = own.iter().find_map(|&((a, b, r, m), damage)| {
            let (p, overlap) = hits::touch(from, to, h.size, a, b, r, m);
            (p.is_finite() && overlap >= 0.0).then_some((p, damage))
        });
        let Some((p, damage)) = meets else { continue };
        met.push(id);
        let now = items_on(game, hit).iter().find(|n| (n.kind, n.spawn_id) == id);
        // (one turned back has another owner)
        if now.is_some_and(|n| n.owner != it.owner) {
            continue;
        }
        let stopped = now.is_none_or(|n| n.state != it.state);
        out.push((p, [damage, f32::from(h.damage)], stopped));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use svr_render3d::item::ItemLibrary;

    fn item(state: u8, x: f32) -> ItemState {
        ItemState {
            kind: 0x5f,
            x,
            y: 1.0,
            owner: Some(0),
            state,
            state_age: 0,
            facing: 1.0,
            vel: [1.0, 0.0],
            spawn_id: 3,
            timer: 0.0,
            damage: 0,
            misc: None,
        }
    }

    #[test]
    fn an_item_that_is_gone_stays_where_it_was() {
        let t = Track {
            frames: vec![(10, item(0, 1.0)), (11, item(0, 2.0))],
        };
        assert!(t.at(12).is_none() && t.at(9).is_none());
        assert_eq!(t.latest(15).map(|(f, i)| (*f, i.x)), Some((11, 2.0)));
        assert!(t.latest(9).is_none());
    }

    #[test]
    fn an_item_without_a_model_is_followed_by_its_place() {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../test/fixtures/broken-truncated.slp");
        let g = super::super::super::twod::load(&p).unwrap().game;
        let lib = ItemLibrary::default();
        let m = joint_of(&Places::new(&lib, &[], &g), 10, &item(0, 4.0), 2);
        assert_eq!(m.w_axis.truncate(), Vec3::new(4.0, 1.0, 0.0));
    }
}
