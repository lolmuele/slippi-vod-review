//! How a fighter's body gets from one animation to the next, as the game does it.
//!
//! A new action takes the fighter's joints over from the pose they had: the data file's `ftData`
//! +0x10 gives every action-table entry a number of frames (two bytes each, the first one)
//! over which the joints go from the old pose to the animation's (`ftAnim_8006EBE8`,
//! `ftAnim_8006E9B4`); most entries have 0 and take over at once, standing, walking and running
//! have 6. The joints move on every animated frame, so a pose depends on the frames before it:
//! [`FighterAssets::puppet`] is given every frame's action and goes back as far as it matters.
//!
//! Some actions are posed by code instead: shielding goes from the old pose to the shield pose
//! (`ftData` +0x20), tilted toward the stick by the frames of the Guard animation, one per degree
//! (`ftCo_80091E78`), as is Sheik's arm holding her chain out; falling leans toward `FallF`/`FallB` by the drift (`ftCo_Fall_Anim_Inner`).
//!
//! Own code after the public decompilation's description of these functions.

use crate::actions::ROOT_MOTION;
use crate::anim::{Srt, rest_pose};
use crate::fighter::FighterAssets;
use crate::hsd::archive::Archive;
use crate::pose::pose;
use crate::thrown::TRANS_N;
use glam::{EulerRot, Mat4, Quat, Vec3};

/// `GuardOn`, `Guard`, `GuardSetOff`, `GuardReflect`.
const GUARD_ON: u16 = 178;
const GUARD: u16 = 179;
const GUARD_SET_OFF: u16 = 181;
const GUARD_REFLECT: u16 = 182;
/// The action-table entries of the `GuardOn` and `Guard` animations.
const GUARD_ON_ENTRY: usize = 37;
const GUARD_ENTRY: usize = 38;
/// `Fall`, `FallAerial`, `FallSpecial`: the leaning animations are the two entries after theirs.
const LEANING: [u16; 3] = [29, 32, 35];
/// Action-table flag: the animation loops.
const LOOPS: u32 = 0x4000_0000;
/// The common attribute the drift is measured by (`ftCo_DatAttrs` +0x6C, `air_drift_max`).
const DRIFT_MAX: u16 = 0x6c;
/// The other named part whose joint is taken over without blending (`TransN2`'s neighbour).
const THROW_PART: usize = 0x35;
/// How far back smoothed values are followed (they halve every frame).
const SMOOTHED: usize = 60;
/// The most frames and actions a pose is followed back.
const FRAMES_BACK: usize = 240;
const RUNS_BACK: usize = 24;

/// What the common data says about posing (`ftLoadCommonData`'s first pointer).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Posing {
    /// The part of the full drift below which a fall doesn't lean (+0x444).
    pub lean_from: f32,
    /// How fast the lean follows the drift (+0x448).
    pub lean_rate: f32,
    /// How fast the shield's tilt follows the stick (+0x44C).
    pub tilt_rate: f32,
    /// How far a body lying on a floor leans with it at most (+0x804, degrees there).
    pub lean_most: f32,
    /// The slowest and fastest a block of ice in the air turns (+0x788, +0x78C; radians a frame).
    pub ice_turns: [f32; 2],
}

impl Posing {
    /// How far the ice around a frozen fighter has turned after `frames` in the air, `dice`
    /// standing in for the game's own.
    pub fn ice_turn(&self, frames: usize, dice: u32) -> f32 {
        let [slow, fast] = self.ice_turns;
        let part = (dice.wrapping_mul(0x9E37_79B9) >> 16) as f32 / 65536.0;
        (frames as f32 * (slow + (fast - slow) * part)) % std::f32::consts::TAU
    }
}

impl Default for Posing {
    /// No leaning or tilting (a disc without the common data).
    fn default() -> Posing {
        Posing {
            lean_from: 1.0,
            lean_rate: 0.0,
            tilt_rate: 0.0,
            lean_most: 0.0,
            ice_turns: [0.0; 2],
        }
    }
}

impl Posing {
    /// Read from `PlCo.dat`; `None` when it has no common data or its numbers are absurd.
    pub fn parse(a: &Archive) -> Option<Posing> {
        let data = a.ptr(a.public("ftLoadCommonData")?).ok()??;
        let f = |o: u32| {
            let v = a.f32(data.checked_add(o)?).ok()?;
            (0.0..=1.0).contains(&v).then_some(v)
        };
        Some(Posing {
            lean_from: f(0x444)?,
            lean_rate: f(0x448)?,
            tilt_rate: f(0x44c)?,
            lean_most: a
                .f32(data.checked_add(0x804)?)
                .ok()
                .filter(|v| v.is_finite())
                .map_or(0.0, |v| v.clamp(0.0, 90.0).to_radians()),
            ice_turns: [0x788, 0x78c].map(|o| {
                let v = data.checked_add(o).and_then(|p| a.f32(p).ok());
                v.filter(|v| v.abs() < 7.0).unwrap_or(0.0)
            }),
        })
    }
}

/// The data file's (root at `root`) per-entry pairs at `ftData` +0x10, for as many entries as the
/// action table has (`entries`): the frames the entry's animation takes to take over (`which` 0),
/// and which of the fighter's hanging joints it has (1, see [`crate::sway`]).
pub fn entry_bytes(a: &Archive, root: u32, entries: usize, which: u32) -> Vec<u8> {
    let Some(at) = root.checked_add(0x10).and_then(|p| a.ptr(p).ok().flatten()) else {
        return Vec::new();
    };
    (0..entries as u32)
        .map_while(|i| a.u8(at.checked_add(2 * i + which)?).ok())
        .collect()
}

/// What a fighter does on one frame.
#[derive(Clone, Copy)]
pub struct Moment<'a> {
    pub state: u16,
    pub age: f32,
    pub airborne: bool,
    /// The animation's action-table entry when the replay says: `Some(None)` plays none.
    pub animation: Option<Option<u16>>,
    /// Hitlag holds its animation still on this frame.
    pub frozen: bool,
    /// The stick, its x along the way the fighter faces.
    pub stick: [f32; 2],
    /// Its own speed along the way it faces.
    pub drift: f32,
    /// A joint whose x rotation the action's code sets.
    pub turn: Option<(usize, f32)>,
    /// Who holds or throws it.
    pub thrower: Option<&'a FighterAssets>,
}

/// A fighter's joints on one frame, before it is placed in the world.
#[derive(Clone, Debug)]
pub struct Puppet {
    pub joints: Vec<Srt>,
    /// The animation played and the frame of it.
    pub animation: Option<(String, f32)>,
    /// Whether the action has an animation of its own.
    pub matched: bool,
    /// Posed by a thrower's animation: it hangs on its `XRotN` part.
    pub hangs: bool,
}

/// `now` moved toward `to` by the part `t` of the way (`lb_8000C490`): sizes and places
/// straight, rotations the short way round.
pub fn toward(now: &Srt, to: &Srt, t: f32) -> Srt {
    let mix = |a: [f32; 3], b: [f32; 3]| (Vec3::from(a) * (1.0 - t) + Vec3::from(b) * t).to_array();
    let close = now.rot.iter().zip(&to.rot).all(|(a, b)| (a - b).abs() <= 1e-4);
    let rot = if close || t >= 1.0 {
        to.rot
    } else {
        let q = |r: [f32; 3]| Quat::from_euler(EulerRot::ZYX, r[2], r[1], r[0]);
        let (z, y, x) = q(now.rot).slerp(q(to.rot), t).to_euler(EulerRot::ZYX);
        let r = [x, y, z];
        if r.iter().all(|v| v.is_finite()) {
            r
        } else {
            to.rot
        }
    };
    Srt {
        scale: mix(now.scale, to.scale),
        rot,
        trans: mix(now.trans, to.trans),
    }
}

/// The part of the way to go in a step of `rate` frames when `done` of `whole` frames were done
/// before it (1: it arrives).
fn share(rate: f32, done: f32, whole: f32) -> f32 {
    let left = whole - (done + rate);
    if left <= 0.0 { 1.0 } else { rate / (rate + left) }
}

/// The stick's smoothed tilt of the shield pose (`ftCo_80091BC4`).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tilt {
    /// Degrees round from the way the fighter faces.
    angle: f32,
    /// How far (0 to 1).
    much: f32,
}

impl Tilt {
    fn follow(&mut self, stick: [f32; 2], rate: f32) {
        let to = crate::trig::atan2(stick[1], stick[0])
            .to_degrees()
            .rem_euclid(360.0)
            .min(359.0);
        let mut by = to - self.angle;
        if by > 180.0 {
            by -= 360.0;
        } else if by < -180.0 {
            by += 360.0;
        }
        self.angle += by * rate;
        if self.angle > 360.0 {
            self.angle -= 360.0;
        } else if self.angle < 0.0 {
            self.angle += 360.0;
        }
        self.much += rate * (stick[0].hypot(stick[1]).min(1.0) - self.much);
    }
}

/// Sheik holding her chain out, on the ground and in the air, and the action-table entries of the
/// animations that point her arm all the way round (`ftSk_SpecialS_80110610`).
const CHAIN_OUT: [(u16, u16); 2] = [(350, 305), (353, 308)];
/// Their frame for each degree, and where they begin.
const CHAIN_FRAMES: (f32, f32) = (0.0556, 4.0);

fn guards(state: u16) -> bool {
    matches!(state, GUARD_ON | GUARD | GUARD_REFLECT)
}

/// The frames `state` of fighter `code` takes to take over when its code says so rather than the
/// data file: Peach's parasol opening in a fall (`ftCo_ItemParasolOpen_Enter`...).
fn own_frames(code: &str, state: u16) -> Option<f32> {
    match (code, state) {
        ("Pe", 369) | (_, 144) => Some(10.0),
        ("Sk", 350 | 353) => Some(0.0),
        _ => None,
    }
}

/// The joint an action's flags name as the one it turns the fighter with (0: none).
fn turning_joint(flags: u32) -> Option<usize> {
    Some((flags >> 6 & 7) as usize).filter(|j| *j != 0)
}

/// What moves a stretch of frames' joints on from the pose before them.
enum Run {
    /// An animation taking over in this many frames.
    Blend(f32),
    /// The shield going up.
    Shield,
}

impl FighterAssets {
    /// The fighter on frame index `i`, `at(j)` saying what it does on each (`None`: it isn't in
    /// the game).
    pub fn puppet<'a>(&'a self, i: usize, at: &dyn Fn(usize) -> Option<Moment<'a>>) -> Option<Puppet> {
        let mut runs: Vec<(Run, usize, usize)> = Vec::new();
        let mut end = i;
        // An action starts after the animations of its first frame ran: the one before it goes
        // on for one more step.
        let more = |end: usize| end < i && at(end + 1).is_some_and(|n| !n.frozen);
        let mut body = loop {
            let m = at(end)?;
            let deep = runs.len() >= RUNS_BACK || i - end > FRAMES_BACK;
            let shields = self.shield_pose.is_some() && guards(m.state);
            let whole = self.takes_over_in(&m);
            let (run, start) = if shields {
                if m.state == GUARD || deep {
                    break self.shielding(end, more(end), at)?;
                }
                (Run::Shield, self.shield_start(end, at))
            } else if whole <= 0.0 || deep {
                break self.leaning(end, &m, more(end), at);
            } else {
                let mut s = end;
                let mut done = self.steps(s, at).iter().map(|s| s.0).sum::<f32>();
                while done < whole && end - s < FRAMES_BACK && !self.starts(s, at) {
                    s -= 1;
                    done += self.steps(s, at).iter().map(|s| s.0).sum::<f32>();
                }
                if done >= whole {
                    break self.leaning(end, &m, more(end), at);
                }
                (Run::Blend(whole), s)
            };
            let Some(before) = start.checked_sub(1).filter(|b| at(*b).is_some()) else {
                // nothing before it to come from
                break if shields {
                    self.shielding(end, more(end), at)?
                } else {
                    self.leaning(end, &m, more(end), at)
                };
            };
            runs.push((run, start, end));
            end = before;
        };
        for (run, start, end) in runs.into_iter().rev() {
            match run {
                Run::Blend(whole) => {
                    // the joint the action before turned the fighter with
                    let mut turned = start.checked_sub(1).and_then(at).and_then(|b| self.turns_by(&b));
                    let mut done = 0.0;
                    for j in start..=end {
                        let m = at(j)?;
                        let mut steps = self.steps(j, at);
                        if j == end && more(end) {
                            let rate = self.rate(j, at);
                            steps.push((rate, m.age + rate));
                        }
                        for (rate, age) in steps {
                            let to = self.target(&m, age);
                            let t = share(rate, done, whole);
                            done += rate;
                            let there = turned.take().and_then(|j| Some((j, *to.joints.get(j)?)));
                            body = self.moved(body, to, t);
                            if let Some((j, there)) = there
                                && let Some(now) = body.joints.get_mut(j)
                            {
                                *now = there;
                            }
                        }
                    }
                }
                Run::Shield => {
                    let up = self.shield_raise.max(1.0);
                    // the shield starts where the joint it hangs on is
                    if let Some(j) = self.shield_joint.and_then(|j| body.joints.get_mut(j)) {
                        j.trans = [0.0; 3];
                    }
                    let mut frames = 0.0;
                    for j in start..=end {
                        if at(j)?.frozen {
                            continue;
                        }
                        if frames > 0.0 {
                            let to = self.shielding(j, false, at)?;
                            body = self.moved(body, to, (frames / up).min(1.0));
                        }
                        frames += 1.0;
                    }
                    if more(end) {
                        let to = self.shielding(end, true, at)?;
                        body = self.moved(body, to, (frames / up).min(1.0));
                    }
                    body.hangs = false;
                }
            }
        }
        Some(body)
    }

    /// `now` a step of `t` toward `to`: the joints under `TransN`, which itself (as the root) is
    /// `to`'s at once.
    fn moved(&self, now: Puppet, mut to: Puppet, t: f32) -> Puppet {
        let named = |p: usize| self.throws.parts.as_ref().and_then(|m| m.joint(p));
        let trans = named(TRANS_N).unwrap_or(self.trans_n());
        let other = named(THROW_PART);
        for (j, (to, now)) in to.joints.iter_mut().zip(&now.joints).enumerate() {
            if j > 0 && j != trans && Some(j) != other {
                *to = toward(now, to, t);
            }
        }
        to
    }

    /// The joint `m`'s animation turns the whole fighter with (one turning round, say): the next
    /// action has it where it belongs at once, however long the others take.
    fn turns_by(&self, m: &Moment) -> Option<usize> {
        let of = m.thrower.unwrap_or(self);
        let (_, flags) = of.actions.of_entry(&of.anims, self.entry(m)?)?;
        turning_joint(flags)
    }

    /// The action-table entry whose animation `m` plays.
    fn entry(&self, m: &Moment) -> Option<usize> {
        match m.animation {
            Some(e) => e.map(usize::from),
            None => *self.state_entries.get(usize::from(m.state))?,
        }
    }

    /// The frames `m`'s animation takes to take over (0: at once).
    fn takes_over_in(&self, m: &Moment) -> f32 {
        if let Some(n) = own_frames(&self.code, m.state) {
            return n;
        }
        // a victim's animation is its thrower's
        let of = m.thrower.unwrap_or(self);
        let n = self.entry(m).and_then(|e| of.blends.get(e)).copied();
        f32::from(n.unwrap_or(0))
    }

    /// Whether frame `j` is the first of its action (or of a new animation).
    fn starts<'a>(&'a self, j: usize, at: &dyn Fn(usize) -> Option<Moment<'a>>) -> bool {
        let (Some(m), Some(p)) = (at(j), j.checked_sub(1).and_then(at)) else {
            return true;
        };
        if m.state != p.state || m.animation != p.animation || m.thrower.is_some() != p.thrower.is_some() {
            return true;
        }
        if m.age >= p.age {
            return false;
        }
        // younger than it was: its animation looped, or the action started again
        !self.looped(m.state, p.age)
    }

    /// Whether action `state`'s animation, `age` frames in, was about to start over by itself.
    pub fn looped(&self, state: u16, age: f32) -> bool {
        let own = self.actions.animation(&self.anims, state);
        own.is_some_and(|(a, flags)| flags & LOOPS != 0 && age + 3.0 >= a.tree.frame_count)
    }

    /// Whether action `state`'s animation, `age` frames in, starts over with its next step.
    pub fn wraps(&self, state: u16, age: f32) -> bool {
        let own = self.actions.animation(&self.anims, state);
        own.is_some_and(|(a, flags)| flags & LOOPS != 0 && age + 1.0 >= a.tree.frame_count)
    }

    /// Whether action `state`'s animation, `age` frames in and going `rate` frames a frame, ran
    /// out by the next frame.
    pub fn ran_out(&self, state: u16, age: f32, rate: f32) -> bool {
        let own = self.actions.animation(&self.anims, state);
        own.is_some_and(|(a, flags)| flags & LOOPS == 0 && age + rate >= a.tree.frame_count)
    }

    /// How fast the animation goes on frame `j` (frames a frame).
    fn rate<'a>(&'a self, j: usize, at: &dyn Fn(usize) -> Option<Moment<'a>>) -> f32 {
        let Some(m) = at(j) else { return 1.0 };
        let near = |k: usize| at(k).filter(|n| n.state == m.state).map(|n| n.age);
        let after = near(j + 1).map(|a| a - m.age);
        let before = j.checked_sub(1).and_then(near).map(|a| m.age - a);
        let goes = |r: &f32| *r > 0.0 && *r <= 4.0;
        after.filter(goes).or(before.filter(goes)).unwrap_or(1.0)
    }

    /// The steps the animation takes on frame `j`: how far each goes and the frame of the
    /// animation it reaches. An action entered after the fighter's animations ran (its first
    /// frame shows age 1) takes two at once.
    fn steps<'a>(&'a self, j: usize, at: &dyn Fn(usize) -> Option<Moment<'a>>) -> Vec<(f32, f32)> {
        let Some(m) = at(j) else { return Vec::new() };
        let rate = self.rate(j, at);
        if self.starts(j, at) {
            return if m.age > 0.0 {
                vec![(rate, (m.age - rate).max(0.0)), (rate, m.age)]
            } else {
                vec![(rate, m.age)]
            };
        }
        let went = j.checked_sub(1).and_then(at).map_or(0.0, |p| m.age - p.age);
        if went == 0.0 {
            Vec::new()
        } else if went < 0.0 {
            vec![(rate, m.age)]
        } else {
            vec![(went.min(4.0), m.age)]
        }
    }

    /// The pose `m`'s animation has on its frame `age`.
    fn target(&self, m: &Moment, age: f32) -> Puppet {
        let mut p = m
            .thrower
            .and_then(|t| self.held_by(m.state, age, t))
            .unwrap_or_else(|| self.animated(m.state, age, m.airborne, m.animation));
        if let Some((j, x)) = m.turn
            && let Some(j) = p.joints.get_mut(j)
        {
            j.rot[0] = x;
        }
        p
    }

    /// The pose of action state `state`'s animation (`entry`: the one the replay says it plays)
    /// at `frame`; past its end the last frame is held. An action without one takes a stand-in
    /// (see [`FighterAssets::pose`]).
    pub fn animated(&self, state: u16, frame: f32, airborne: bool, entry: Option<Option<u16>>) -> Puppet {
        let own = entry
            .flatten()
            .and_then(|e| self.actions.of_entry(&self.anims, usize::from(e)))
            .or_else(|| self.actions.animation(&self.anims, state));
        let anim = own.or_else(|| {
            let held = crate::actions::stand_in(state).and_then(|s| self.actions.animation(&self.anims, s));
            if held.is_some() {
                return held;
            }
            let air = airborne
                .then(|| self.actions.animation(&self.anims, 29))
                .flatten();
            air.or_else(|| self.actions.animation(&self.anims, 14))
        });
        let Some((a, flags)) = anim else {
            return Puppet {
                joints: rest_pose(&self.model.tree),
                animation: None,
                matched: false,
                hangs: false,
            };
        };
        let len = a.tree.frame_count;
        let f = if frame.is_finite() { frame.max(0.0) } else { 0.0 };
        let f = if len > 0.0 && f > len {
            // a stand-in keeps looping; the state's own animation holds its last frame, but for
            // one that loops
            if own.is_some() && flags & LOOPS == 0 {
                len
            } else {
                f % len
            }
        } else {
            f
        };
        let mut joints = a.tree.pose(&self.model.tree, f);
        if flags & ROOT_MOTION != 0
            && let Some(j) = joints.get_mut(self.trans_n())
        {
            j.trans = [0.0; 3];
        }
        Puppet {
            joints,
            animation: Some((a.name.clone(), f)),
            matched: own.is_some(),
            hangs: false,
        }
    }

    /// `m`'s pose on frame `i` (`more`: one step later) once its animation has taken over: falls
    /// lean by the drift.
    fn leaning<'a>(
        &'a self,
        i: usize,
        m: &Moment<'a>,
        more: bool,
        at: &dyn Fn(usize) -> Option<Moment<'a>>,
    ) -> Puppet {
        let age = m.age + if more { self.rate(i, at) } else { 0.0 };
        if let Some(p) = self.pointing(i, m, more, at) {
            return p;
        }
        let body = self.target(m, age);
        if !LEANING.contains(&m.state) {
            return body;
        }
        let (Some(most), Some(e)) = (
            self.attribute(DRIFT_MAX).filter(|v| *v > 0.0),
            self.state_entries.get(usize::from(m.state)).copied().flatten(),
        ) else {
            return body;
        };
        let mut start = i;
        while i - start < SMOOTHED && !self.starts(start, at) {
            start -= 1;
        }
        let from = self.posing.lean_from;
        let (mut much, mut way) = (0.0f32, 0);
        for j in start + 1..=i {
            // the lean is worked out before the frame's movement
            let (Some(p), Some(now)) = (at(j - 1), at(j)) else {
                continue;
            };
            if now.frozen {
                continue;
            }
            let drift = (p.drift / most).clamp(-1.0, 1.0);
            let to = if drift.abs() > from {
                way = if drift > 0.0 { 1 } else { 2 };
                (drift.abs() - from) / (1.0 - from)
            } else {
                way = 0;
                0.0
            };
            much += self.posing.lean_rate * (to - much);
        }
        if way == 0 || much <= 0.0 {
            return body;
        }
        let entry = u16::try_from(e + way).ok();
        let lean = self.animated(m.state, age, m.airborne, Some(entry));
        let t = if self.takes_over_in(m) > 0.0 { 1.0 } else { much };
        let animation = body.animation.clone();
        Puppet {
            animation,
            ..self.moved(body, lean, t)
        }
    }

    /// Sheik's pose on frame `i` (`more`: one step later) as she holds her chain out, her arm
    /// following the stick.
    fn pointing<'a>(
        &'a self,
        i: usize,
        m: &Moment<'a>,
        more: bool,
        at: &dyn Fn(usize) -> Option<Moment<'a>>,
    ) -> Option<Puppet> {
        let which = CHAIN_OUT.iter().position(|(s, _)| *s == m.state)?;
        let straight = self.chain_poses.as_ref()?.get(which)?;
        let mut start = i;
        while i - start < SMOOTHED && !self.starts(start, at) {
            start -= 1;
        }
        if start == i
            && !more
            && let Some(before) = i.checked_sub(1).and_then(at)
        {
            // the pose she threw it with holds for the first frame
            return Some(self.target(&before, before.age));
        }
        let mut tilt = Tilt {
            angle: 4.0,
            much: 0.0,
        };
        for j in start..=i {
            // (worked out before the frame's input is read)
            let read = j.checked_sub(1).and_then(at).unwrap_or(*m);
            if !at(j).is_some_and(|m| m.frozen) {
                tilt.follow(read.stick, self.posing.tilt_rate);
            }
        }
        if more {
            tilt.follow(m.stick, self.posing.tilt_rate);
        }
        let straight = Puppet {
            joints: straight.clone(),
            animation: None,
            matched: true,
            hangs: false,
        };
        let frame = CHAIN_FRAMES.0 * tilt.angle + CHAIN_FRAMES.1;
        let round = self.animated(m.state, frame, m.airborne, Some(Some(CHAIN_OUT[which].1)));
        Some(Puppet {
            animation: round.animation.clone(),
            ..self.moved(straight, round, tilt.much.clamp(0.0, 1.0))
        })
    }

    /// The first frame of the shield up on frame `i`.
    fn shield_start<'a>(&'a self, i: usize, at: &dyn Fn(usize) -> Option<Moment<'a>>) -> usize {
        let mut s = i;
        while i - s < FRAMES_BACK
            && s.checked_sub(1)
                .and_then(at)
                .is_some_and(|p| guards(p.state) || p.state == GUARD_SET_OFF)
        {
            s -= 1;
        }
        s
    }

    /// The shield pose on frame `i` (`more`: one step later), tilted by the stick.
    fn shielding<'a>(
        &'a self,
        i: usize,
        more: bool,
        at: &dyn Fn(usize) -> Option<Moment<'a>>,
    ) -> Option<Puppet> {
        let start = self.shield_start(i, at);
        let mut tilt = Tilt {
            angle: 0.0,
            much: 0.0,
        };
        for j in start.max(i.saturating_sub(SMOOTHED))..=i {
            let m = at(j)?;
            if m.frozen || !guards(m.state) {
                continue;
            }
            // the pose is worked out before the frame's input is read, but for the first
            let read = if j == start { Some(m) } else { at(j - 1) };
            tilt.follow(read.unwrap_or(m).stick, self.posing.tilt_rate);
        }
        if more {
            tilt.follow(at(i)?.stick, self.posing.tilt_rate);
        }
        let straight = Puppet {
            joints: self.shield_pose.clone()?,
            animation: Some(("Guard".to_owned(), 0.0)),
            matched: true,
            hangs: false,
        };
        if tilt.much <= 0.0 {
            return Some(straight);
        }
        let entry = u16::try_from(GUARD_ENTRY).ok();
        let tilted = self.animated(GUARD, tilt.angle + 10.0, false, Some(entry));
        Some(Puppet {
            animation: tilted.animation.clone(),
            ..self.moved(straight, tilted, tilt.much.min(1.0))
        })
    }

    /// The puppet's joints in the world, the fighter at `place` (its position and the way it
    /// faces).
    pub fn placed(&self, puppet: &Puppet, place: Mat4) -> Vec<Mat4> {
        let place = place * Mat4::from_scale(Vec3::splat(self.scale));
        let mut joints = pose(&self.model.tree, &puppet.joints, place);
        if puppet.hangs {
            self.hang(&mut joints, place);
        }
        joints
    }

    /// The frames the shield takes to go up: the `GuardOn` animation's.
    pub(crate) fn raise_frames(&self) -> f32 {
        let a = self.actions.of_entry(&self.anims, GUARD_ON_ENTRY);
        a.map_or(0.0, |(a, _)| a.tree.frame_count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::archive::tests::Builder;

    fn srt(x: f32, turn: f32) -> Srt {
        Srt {
            scale: [1.0; 3],
            rot: [0.0, 0.0, turn],
            trans: [x, 0.0, 0.0],
        }
    }

    #[test]
    fn ice_turns_steadily_at_a_speed_of_its_own() {
        let p = Posing {
            ice_turns: [-0.1, -0.2],
            ..Posing::default()
        };
        assert_eq!(p.ice_turn(0, 7), 0.0);
        for dice in 0..50 {
            let one = p.ice_turn(1, dice);
            assert!((-0.2..=-0.1).contains(&one), "{one}");
            assert!((p.ice_turn(5, dice) - 5.0 * one).abs() < 1e-5);
        }
        assert_eq!(Posing::default().ice_turn(30, 3), 0.0);
    }

    #[test]
    fn steps_add_up_to_a_steady_move() {
        // six frames: each step's share leaves equal pieces
        let (mut now, to) = (srt(0.0, 0.0), srt(6.0, 0.6));
        for k in 0..6 {
            now = toward(&now, &to, share(1.0, k as f32, 6.0));
            assert!((now.trans[0] - (k + 1) as f32).abs() < 1e-4, "{k}: {now:?}");
            assert!((now.rot[2] - 0.1 * (k + 1) as f32).abs() < 1e-3, "{k}: {now:?}");
        }
        assert_eq!(share(1.0, 6.0, 6.0), 1.0);
        // held still: nothing
        assert_eq!(share(0.0, 2.0, 6.0), 0.0);
    }

    #[test]
    fn turns_go_the_short_way_round() {
        let now = toward(&srt(0.0, 3.0), &srt(0.0, -3.0), 0.5);
        assert!((now.rot[2].abs() - std::f32::consts::PI).abs() < 1e-3, "{now:?}");
        // the same turn written another way isn't a turn
        assert_eq!(toward(&srt(0.0, 1.0), &srt(0.0, 1.00005), 0.5).rot[2], 1.00005);
    }

    #[test]
    fn the_shield_tilts_after_the_stick() {
        let mut t = Tilt {
            angle: 0.0,
            much: 0.0,
        };
        t.follow([0.0, 1.0], 0.5);
        assert!(
            (t.angle - 45.0).abs() < 1e-3 && (t.much - 0.5).abs() < 1e-6,
            "{t:?}"
        );
        t.follow([0.0, 1.0], 0.5);
        assert!(
            (t.angle - 67.5).abs() < 1e-3 && (t.much - 0.75).abs() < 1e-6,
            "{t:?}"
        );
        // down is 270 degrees, the short way back past level
        let mut t = Tilt {
            angle: 0.0,
            much: 0.0,
        };
        t.follow([0.0, -1.0], 0.5);
        assert!((t.angle - 315.0).abs() < 1e-3, "{t:?}");
        // letting go keeps falling back
        t.follow([0.0, 0.0], 0.5);
        assert!((t.much - 0.25).abs() < 1e-6, "{t:?}");
    }

    #[test]
    fn an_actions_flags_name_the_joint_it_turns_by() {
        assert_eq!(turning_joint(0x4000_003f), None);
        assert_eq!(turning_joint(0x0000_00ff), Some(3));
        assert_eq!(turning_joint(0x0000_0800 | 4 << 6), Some(4));
    }

    #[test]
    fn reads_the_common_numbers_and_the_blend_bytes() {
        let mut b = Builder::default();
        let root = b.alloc(0x60);
        b.public("ftLoadCommonData", root);
        let data = b.alloc(0x500);
        b.put_ptr(root, data);
        for (o, v) in [(0x444, 0.1), (0x448, 0.5), (0x44c, 0.25)] {
            b.put_f32(data + o, v);
        }
        let pairs = b.alloc(6);
        b.put_bytes(pairs, &[0, 1, 6, 0, 30, 2]);
        b.put_ptr(root + 0x10, pairs);
        let a = Archive::parse(&b.build()).unwrap();
        assert_eq!(
            Posing::parse(&a),
            Some(Posing {
                lean_from: 0.1,
                lean_rate: 0.5,
                tilt_rate: 0.25,
                lean_most: 0.0,
                ice_turns: [0.0; 2],
            })
        );
        assert_eq!(entry_bytes(&a, root, 3, 0), [0, 6, 30]);
        let mut b = Builder::default();
        let other = b.alloc(4);
        b.public("somethingElse", other);
        assert_eq!(Posing::parse(&Archive::parse(&b.build()).unwrap()), None);
    }

    #[test]
    fn a_broken_lean_limit_is_none() {
        for (v, most) in [(f32::NAN, 0.0), (f32::INFINITY, 0.0), (90.0, 90f32.to_radians())] {
            let mut b = Builder::default();
            let root = b.alloc(0x60);
            b.public("ftLoadCommonData", root);
            let data = b.alloc(0x900);
            b.put_ptr(root, data);
            b.put_f32(data + 0x804, v);
            let a = Archive::parse(&b.build()).unwrap();
            assert_eq!(Posing::parse(&a).unwrap().lean_most, most);
        }
    }
}
