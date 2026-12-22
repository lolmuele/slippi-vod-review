//! What the fighters' bodies do on each frame of the replay, for [`svr_render3d::puppet`]: the
//! drawing, the effects, the held items and the trails all take a fighter's joints from here.

use super::super::twod::frames::{PlayerState, PlayerTrack};
use super::effects::BURIED;
use super::fighters::Fighter;
use super::wear;
use glam::{Mat4, Vec2, Vec3};
use std::f32::consts::{FRAC_PI_2, PI};
use svr_core::Frame;
use svr_render3d::actions::stand_in;
use svr_render3d::anim::Srt;
use svr_render3d::effects::moves;
use svr_render3d::facing;
use svr_render3d::fighter::FighterAssets;
use svr_render3d::puppet::{Moment, Puppet};
use svr_render3d::rollout;
use svr_render3d::stand;
use svr_render3d::still;
use svr_render3d::trig::atan2;

/// Who holds a fighter on a frame index.
pub(super) type Thrower<'a> = &'a dyn Fn(usize) -> Option<&'a FighterAssets>;

/// Whether `f` has something to play in `s`'s action.
fn animated(f: &FighterAssets, s: &PlayerState) -> bool {
    let recorded = s
        .animation
        .flatten()
        .is_some_and(|e| f.actions.of_entry(&f.anims, usize::from(e)).is_some());
    recorded || f.actions.animation(&f.anims, s.state).is_some() || stand_in(s.state).is_some()
}

/// The hurt action whose pose (a step in) a frozen or buried fighter has on frame index `i`.
fn hurt_action(f: &Fighter, s: &PlayerState, i: usize) -> Option<u16> {
    match s.state {
        FROZEN => Some(THROWN_UP),
        BURIED | BURIED_WAIT => f.cues.struck(i).map(|(_, b)| b.action),
        _ => None,
    }
}

/// The frame index whose action poses `f` on frame index `i`: `i`, or the last one with an
/// animation when its action has none and keeps the pose; `None` when it isn't drawn.
pub(super) fn posed_by(f: &Fighter, track: &PlayerTrack, i: usize, held: bool) -> Option<usize> {
    let s = track.at(i)?;
    if held || hurt_action(f, s, i).is_some() || animated(&f.assets, s) {
        return Some(i);
    }
    if still::hidden(s.state) {
        return None;
    }
    let kept = still::keeps_pose(s.state)
        .then(|| still::held_from(i, |j| track.at(j).is_some_and(|p| animated(&f.assets, p))))
        .flatten();
    Some(kept.unwrap_or(i))
}

/// Fighter `f`'s joints on frame index `i`, before it is placed; `None` when it isn't drawn.
pub(super) fn puppet<'a>(
    f: &'a Fighter,
    track: &'a PlayerTrack,
    first: Frame,
    i: usize,
    thrower: Thrower<'a>,
) -> Option<Puppet> {
    let at = |j: usize| {
        let by = thrower(j);
        let j = posed_by(f, track, j, by.is_some())?;
        let s = track.at(j).filter(|s| s.character == f.character)?;
        let ahead = if s.facing < 0.0 { -1.0 } else { 1.0 };
        let before = j.checked_sub(1).and_then(|p| track.at(p));
        // (the hit started a hurt action, and stepped it, before the ice closed or the floor
        // did)
        if let Some(state) = hurt_action(f, s, j) {
            return Some(Moment {
                state,
                age: 1.0,
                airborne: s.state == FROZEN,
                animation: None,
                frozen: true,
                stick: [0.0; 2],
                drift: 0.0,
                turn: None,
                thrower: None,
            });
        }
        Some(Moment {
            state: s.state,
            age: s.state_age,
            airborne: s.airborne,
            animation: s.animation,
            // (counted down before the frame's animations run)
            frozen: before.is_some_and(|p| p.hitlag > 1.0),
            stick: [s.stick[0] * ahead, s.stick[1]],
            drift: s.velocity[0] * ahead,
            turn: body_turn(f, track, first, j),
            thrower: by,
        })
    };
    let mut p = f.assets.puppet(i, &at)?;
    if let Some(ball) = rolling(f, track, i) {
        if let (Some([tall, long]), Some(top)) = (ball.size, p.joints.first_mut()) {
            top.scale[1] *= tall;
            top.scale[2] *= long;
        }
        let leaning = f.assets.script_bone(moves::BODY_PART, true);
        if let (Some(t), Some(body)) = (ball.turn, p.joints.get_mut(leaning)) {
            body.rot[2] = t.lean;
        }
    }
    if let Some((_, round)) = turning(f, track, i).filter(|t| t.1 != 0.0)
        && let Some(body) = p.joints.get_mut(f.assets.script_bone(TURNING_PART, true))
    {
        body.rot[1] = round;
    }
    if let Some(worn) = wear::on(f, i) {
        f.assets.wardrobe.dress(&mut p.joints, worn);
    }
    if let Some(z) = zip(f, track, i)
        && let Some(body) = p.joints.get_mut(f.assets.script_bone(moves::BODY_PART, true))
    {
        (body.rot[0], body.scale) = z;
    }
    freeze(f, track, i, &mut p);
    plant(f, track, i, &mut p);
    Some(p)
}

/// `DamageIce`: frozen in a block of ice, and `DamageFlyTop`, whose pose a frame in it keeps.
const FROZEN: u16 = 325;
const THROWN_UP: u16 = 90;
/// `BuryWait`.
const BURIED_WAIT: u16 = 295;
/// Where a frozen fighter's body sits in the ice, off its `XRotN` part: attributes +0x150
/// (forward) and +0x154 (up).
const IN_ICE: [usize; 2] = [0x150 / 4, 0x154 / 4];

/// Put a frozen fighter's body in the middle of the ice, and turn it with the ice in the air
/// (`ftCo_DamageIce_Init`, `ftCo_DamageIce_Anim`). How fast is a random choice the replay
/// doesn't have.
fn freeze(f: &Fighter, track: &PlayerTrack, i: usize, p: &mut Puppet) {
    let frozen = |j: usize| track.at(j).filter(|s| s.state == FROZEN);
    if frozen(i).is_none() {
        return;
    }
    let start = (0..i)
        .rev()
        .take_while(|j| frozen(*j).is_some())
        .last()
        .unwrap_or(i);
    let turning = |j: &usize| frozen(*j).is_some_and(|s| s.airborne && s.hitlag <= 1.0);
    let turns = (start..i).filter(turning).count();
    let [forward, up] = IN_ICE.map(|n| f.assets.attributes.get(n).copied().unwrap_or(0.0));
    if let Some(body) = p.joints.get_mut(f.assets.script_bone(moves::BODY_PART, true)) {
        body.rot[0] += f.assets.posing.ice_turn(turns, start as u32);
    }
    if let Some(inner) = p.joints.get_mut(f.assets.script_bone(ROLLING_PART, true)) {
        inner.trans[1] += up;
        inner.trans[2] += forward;
    }
}

/// Put the fighter's feet on a floor that leans (see [`stand::plant`]).
fn plant(f: &Fighter, track: &PlayerTrack, i: usize, p: &mut Puppet) {
    let (Some(s), Some(legs)) = (track.at(i), f.assets.legs) else {
        return;
    };
    let feet = f.cues.standing(i).feet & 3;
    if s.airborne || feet == 0 || p.hangs {
        return;
    }
    // (nothing to do on a level floor)
    let at = Vec2::new(s.x, s.y);
    let reach = [-6.0, 0.0, 6.0].map(|x| f.ground.along(at, at.x + x));
    if reach
        .iter()
        .all(|h| h.is_none_or(|(y, up)| y == at.y && up.is_none_or(|u| u == Vec2::Y)))
    {
        return;
    }
    let Some(place) = place(f, track, i) else { return };
    let legs_of = legs.legs.map(|l| l.map(|j| f.assets.script_bone(j, false)));
    let mut joints = std::mem::take(&mut p.joints);
    let pose = |j: &[Srt]| {
        let of = Puppet {
            joints: j.to_vec(),
            animation: None,
            matched: true,
            hangs: false,
        };
        f.assets.placed(&of, place)
    };
    stand::plant(&mut joints, &legs_of, legs.shin, feet, &f.ground, at, pose);
    p.joints = joints;
}

/// Pikachu's and Pichu's zips of Quick Attack, along the floor and through the air.
const ZIPS: [u16; 2] = [354, 357];

/// How a zip turns Pikachu's or Pichu's body, and stretches it (`ftPk_SpecialHi_8012642C`,
/// `ftPk_SpecialHiStart1_Coll`).
fn zip(f: &Fighter, track: &PlayerTrack, i: usize) -> Option<(f32, [f32; 3])> {
    let s = track
        .at(i)
        .filter(|_| matches!(f.assets.code.as_str(), "Pk" | "Pc"))?;
    let a = |o: u16| f.assets.special_attribute(o);
    let size = |o: u16| Some([a(o)?, a(o + 4)?, a(o + 8)?]);
    match ZIPS.iter().position(|z| *z == s.state)? {
        0 => {
            let up = f.ground.normal(s.x, s.y);
            Some((s.facing * atan2(up.x, up.y) + a(0x68)?, size(0x6c)?))
        }
        _ => {
            let way = s.facing * atan2(s.velocity[0], s.velocity[1]);
            Some((way + a(0x78)? - FRAC_PI_2, size(0x7c)?))
        }
    }
}

/// The most frames a body lifted off the floor keeps its lean.
const LYING: usize = 60;

/// How the code of `f`'s action turns it as a whole on frame index `i` (see
/// [`stand::root_turn`]).
fn root_turn(f: &Fighter, track: &PlayerTrack, i: usize) -> [f32; 2] {
    let Some(s) = track.at(i) else { return [0.0; 2] };
    let standing = f.cues.standing(i);
    let most = f.assets.posing.lean_most;
    // (a script lifts a body lying there off the floor for a while, as one bouncing: it keeps the
    // lean it had)
    let state = s.state;
    let lying = |s: &&PlayerState| s.state == state;
    let grounded = (0..=i).rev().map_while(|j| track.at(j).filter(lying));
    let on = grounded.take(LYING).find(|s| !s.airborne);
    let doing = stand::Doing {
        state: s.state,
        facing: s.facing,
        velocity: s.velocity,
        airborne: s.airborne,
        up: f.ground.normal(s.x, s.y),
        follows: standing.follows,
        feet: standing.feet,
        lean: on.map_or(0.0, |s| {
            stand::lean(&f.ground, Vec2::new(s.x, s.y), s.facing, most)
        }),
    };
    stand::root_turn(&f.assets.code, &doing)
}

/// Which way `f`'s model is turned on frame index `i`, and how far its body is on its way round
/// (see [`facing::turned`]).
fn turning(f: &Fighter, track: &PlayerTrack, i: usize) -> Option<(f32, f32)> {
    let s = track.at(i)?;
    if jumps_in_air(&f.assets.code, s.state) {
        return Some((s.facing * FRAC_PI_2, 0.0));
    }
    facing::turned(&f.assets.code, track.follower, i, |j| {
        let s = track.at(j).filter(|s| s.character == f.character)?;
        Some(facing::Moment {
            state: s.state,
            age: s.state_age,
            facing: s.facing,
            percent: s.percent,
        })
    })
}

/// Kirby's, Jigglypuff's and Yoshi's jumps in the air (Kirby's with a hat after his own).
fn jumps_in_air(code: &str, state: u16) -> bool {
    match code {
        "Ys" => state == 27,
        "Kb" => (341..=350).contains(&state),
        "Pr" => (341..=345).contains(&state),
        _ => false,
    }
}

/// Fox's and Falco's turns in the shine.
fn shine_turn(code: &str, state: u16) -> bool {
    matches!(code, "Fx" | "Fc") && matches!(state, 364 | 369)
}
/// Their attribute with the frames a shine's turn takes.
const SHINE_TURN: u16 = 0x9c;

/// How far fighter `f` is turned about the vertical on frame index `i`: the way it faces, or on
/// its way round when its action's code turns it (`ft_800CB6EC`, `ftFx_SpecialLw_Turn`).
pub(super) fn turned(f: &Fighter, track: &PlayerTrack, i: usize) -> f32 {
    let Some(s) = track.at(i) else { return FRAC_PI_2 };
    if rollout::one_sided(&f.assets.code, s.state) {
        return FRAC_PI_2;
    }
    if let Some(t) = rolling(f, track, i).and_then(|b| b.turn) {
        return t.way;
    }
    let faces = turning(f, track, i).map_or(s.facing * FRAC_PI_2, |t| t.0);
    let code = f.assets.code.as_str();
    let (jump, shine) = (jumps_in_air(code, s.state), shine_turn(code, s.state));
    if !jump && !shine {
        return faces;
    }
    // back to the action's first frame, counting the frames it moved on
    let mut start = i;
    let mut frames = 0;
    while let Some(p) = start.checked_sub(1).and_then(|p| track.at(p)) {
        let now = track.at(start).unwrap_or(s);
        if p.state != s.state || now.state_age < p.state_age || i - start > 120 {
            break;
        }
        frames += i32::from(p.hitlag <= 0.0);
        start -= 1;
    }
    // (the way it faced as the action started: a turn's first frame may already show the other)
    let was = start
        .checked_sub(1)
        .and_then(|p| track.at(p))
        .map_or(s.facing, |p| p.facing);
    let first = track.at(start).unwrap_or(s);
    let whole = if jump {
        // only with the stick held back
        let from = f.assets.special_attribute(4).unwrap_or(f32::MAX);
        if first.stick[0] * first.facing >= -from {
            return faces;
        }
        // (its first step is taken as it starts)
        frames += 1;
        f.assets.special_attribute_int(0).map(|n| n as f32)
    } else {
        f.assets.special_attribute(SHINE_TURN)
    };
    let was = if jump { first.facing } else { was };
    match whole.filter(|n| *n > 0.0) {
        Some(n) => was * FRAC_PI_2 - PI * (frames as f32 / n).min(1.0),
        None => faces,
    }
}

/// Where fighter `f` stands on frame index `i` and which way it is turned.
pub(super) fn place(f: &Fighter, track: &PlayerTrack, i: usize) -> Option<Mat4> {
    let s = track.at(i)?;
    Some(Mat4::from_translation(Vec3::new(s.x, s.y, 0.0)) * attitude(f, track, i))
}

/// How fighter `f`'s whole body is turned on frame index `i`.
pub(super) fn attitude(f: &Fighter, track: &PlayerTrack, i: usize) -> Mat4 {
    let turned = Mat4::from_rotation_y(turned(f, track, i));
    match root_turn(f, track, i) {
        [0.0, 0.0] => turned,
        [side, sight] => Mat4::from_rotation_z(sight) * turned * Mat4::from_rotation_x(side),
    }
}

/// Fighter `f`'s joints in the world on frame `n`, `None` when it isn't drawn.
pub(super) fn joints(f: &Fighter, track: &PlayerTrack, first: Frame, n: Frame) -> Option<Vec<Mat4>> {
    joints_by(f, track, first, n, &|_| None)
}

/// [`joints`] of one that may be thrown, `by` whom on which frame index.
pub(super) fn joints_by<'a>(
    f: &'a Fighter,
    track: &'a PlayerTrack,
    first: Frame,
    n: Frame,
    by: Thrower<'a>,
) -> Option<Vec<Mat4>> {
    let i = usize::try_from(n - first).ok()?;
    let p = puppet(f, track, first, i, by)?;
    Some(f.assets.placed(&p, place(f, track, i)?))
}

/// The longest an action's turn is followed back (longer than any lasts).
const LOOK_BACK: i32 = 600;
/// `DamageFlyRoll`.
const TUMBLING: u16 = 91;
/// The common part a hit from behind turns (`FtPart_TransN`).
const TURNING_PART: u8 = 1;
/// The common part a Rollout turns (`FtPart_YRotN`).
const ROLLING_PART: u8 = 3;

/// The longest a Rollout is followed back (it can be held).
const LONGEST_ROLL: usize = 3600;

/// Jigglypuff's ball (or Kirby's) in her Rollout on frame index `i`, or Yoshi's egg.
pub(super) fn rolling(f: &Fighter, track: &PlayerTrack, i: usize) -> Option<rollout::Ball> {
    let code = f.assets.code.as_str();
    let yoshi = code == "Ys";
    let part = |j: usize| {
        let s = track.at(j).filter(|s| s.character == f.character);
        s.is_some_and(|s| {
            if yoshi {
                rollout::EGG.contains(&s.state)
            } else {
                rollout::in_move(code, s.state)
            }
        })
    };
    if !part(i) {
        return None;
    }
    let before = (0..i).rev().take(LONGEST_ROLL).take_while(|j| part(*j)).count();
    let frames = (i - before..=i).filter_map(|j| {
        let s = track.at(j)?;
        let last = j.checked_sub(1).and_then(|p| track.at(p));
        Some(rollout::Moment {
            state: s.state,
            facing: s.facing,
            x: s.x,
            speed: s.velocity[0],
            up: s.velocity[1],
            stick: s.stick[0],
            frozen: last.is_some_and(|p| p.hitlag > 1.0),
        })
    });
    if yoshi {
        return rollout::egg(&rollout::EggNumbers::of(&f.assets)?, frames);
    }
    rollout::ball(code, &rollout::Numbers::of(&f.assets)?, frames)
}

/// How an action's code turns fighter `f`'s body on frame index `i` (joint, x rotation): in
/// Firefox (see `svr_render3d::effects::moves::body_turn`), and tumbling head first along its way
/// (`ftCo_DamageFlyRoll_Phys`), in Jigglypuff's Rollout and Yoshi's Egg Roll.
fn body_turn(f: &Fighter, track: &PlayerTrack, first: Frame, i: usize) -> Option<(usize, f32)> {
    let s = track.at(i)?;
    let joint = || f.assets.script_bone(moves::BODY_PART, true);
    if s.state == TUMBLING {
        let (x, y) = (s.velocity[0] + s.knockback[0], s.velocity[1] + s.knockback[1]);
        return Some((joint(), s.facing * atan2(x, y)));
    }
    if let Some(ball) = rolling(f, track, i) {
        return Some((f.assets.script_bone(ROLLING_PART, true), ball.angle));
    }
    moves::body_turn(&f.assets.code, s.state, 0.0)?;
    let n = first + i32::try_from(i).ok()?;
    let at = |g: Frame| track.at(usize::try_from(g - first).ok()?);
    // back to where the state started
    let mut from = n;
    while from > n - LOOK_BACK && at(from - 1).is_some_and(|p| p.state == s.state) {
        from -= 1;
    }
    let angle = super::effects::travel_angle(track, first, from, n);
    Some((joint(), moves::body_turn(&f.assets.code, s.state, angle)?))
}
