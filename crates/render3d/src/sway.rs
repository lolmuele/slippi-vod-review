//! Hair, capes, skirts and tails: chains of joints that hang and swing instead of being animated.
//!
//! The logic is the game's (`ftdynamics.c` and `lb_00F9.c`, read in the decompilation; the code is
//! ours). Each fighter's data file lists its chains with a few numbers per joint (`ftData` +0x2C).
//! On every frame each joint of a chain turns from where it pointed toward where its weight, its
//! speed, the wind, the fighter's body and the floor push it, no further from its natural
//! direction than it may bend. An animation can take over the first joints of a chain, or all
//! of them; which it does is listed by animation, and a script can change it as it runs.
//!
//! It depends on the frames before, so a [`Sway`] goes on frame by frame: whoever jumps to a frame
//! starts some frames earlier and lets it settle.

use crate::anim::{Srt, rest_pose};
use crate::ground::Ground;
use crate::hsd::archive::Archive;
use crate::hsd::scene::JointTree;
use crate::pose::{pose, srt_matrix};
use glam::{EulerRot, Mat3, Mat4, Quat, Vec3};
use std::f32::consts::FRAC_PI_2;

/// More than any fighter has.
const MAX_CHAINS: u32 = 16;
const MAX_LINKS: u32 = 32;
/// The game's limit (`ftColl_8007B320`).
const MAX_SPHERES: u32 = 11;
const CHAIN_SIZE: u32 = 0x18;
const LINK_SIZE: u32 = 0x3c;
const SPHERE_SIZE: u32 = 0x14;
/// Bits of an action's flags: its animation has some of the chains' joints (which, its set says),
/// or all of them.
const HAS_SOME: u32 = 0x0800_0000;
const HAS_ALL: u32 = 0x1000_0000;
/// The turn left of a joint about its own length after each frame.
const UNTWIST: f32 = 0.9;
/// How far the body's spheres are kept off.
const SPHERE_MARGIN: f32 = 0.1;

/// One joint of a chain.
#[derive(Clone, Debug, PartialEq)]
struct Link {
    joint: usize,
    /// Its turn when nothing pulls it.
    natural: Vec3,
    /// How much it follows the way it pointed (1: all of it, 0: its parent).
    keeps: f32,
    /// How far it goes back to its natural direction in a frame (0: it doesn't).
    returns: f32,
    /// The furthest it bends from its natural direction.
    bends: f32,
    /// What its speed loses in a frame.
    drag: f32,
    /// The furthest it turns in a frame.
    fastest: f32,
    /// To the next joint.
    length: f32,
    /// The pull of its weight.
    weight: f32,
    /// The axis along it (x, y or z).
    along: usize,
}

#[derive(Clone, Debug, PartialEq)]
struct Chain {
    links: Vec<Link>,
    keeps: f32,
    pull: f32,
    /// The first joint the wind moves.
    wind_from: usize,
}

/// A part of the body chains don't go through.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Sphere {
    joint: usize,
    offset: Vec3,
    radius: f32,
}

/// A fighter's chains.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chains {
    chains: Vec<Chain>,
    spheres: Vec<Sphere>,
    /// By animation set: how many joints of each chain the animation has (`None`: all).
    sets: Vec<Option<Vec<usize>>>,
    /// By action-table entry: its set.
    set_of: Vec<u8>,
    /// Never lies on the floor (Bowser).
    no_floor: bool,
}

/// Air pushing the chains.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wind {
    pub from: Blows,
    pub strength: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Blows {
    /// Away from a point, weaker further off.
    Away(Vec3),
    /// One way, between two corners (left and bottom, right and top).
    Along {
        way: Vec3,
        low: [f32; 2],
        high: [f32; 2],
    },
}

impl Wind {
    /// A blast `age` frames after it went off: it pulses as it dies down (`lb_800115F4`);
    /// `None` when it is over.
    pub fn blast(at: Vec3, strength: f32, decay: f32, pulse: f32, frames: i32, age: i32) -> Option<Wind> {
        let left = strength - decay * age as f32;
        (age >= 0 && age < frames && left > 0.0).then(|| Wind {
            from: Blows::Away(at),
            strength: 0.5 * left * (1.0 + (age as f32 * pulse).cos()),
        })
    }
}

/// The wind at `p`: which way (a unit vector) and how strong.
fn wind_at(p: Vec3, winds: &[Wind]) -> (Vec3, f32) {
    let mut sum = Vec3::ZERO;
    for w in winds {
        match w.from {
            Blows::Along { way, low, high } => {
                if p.x > low[0] && p.x < high[0] && p.y > low[1] && p.y < high[1] {
                    sum += way * w.strength;
                }
            }
            Blows::Away(from) => {
                let d = p - from;
                let far = (0.05 * d.length()).max(1.0);
                sum += d.normalize_or_zero() * w.strength / (far * far);
            }
        }
    }
    (sum.normalize_or_zero(), sum.length())
}

/// How a joint of a chain is now.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Swing {
    rot: Vec3,
    /// Where it is in the world.
    at: Vec3,
    /// How fast it turns, and about what.
    speed: f32,
    axis: Vec3,
}

/// A fighter's chains on one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Sway {
    /// Per chain: how many of its joints the animation has, and each joint.
    chains: Vec<(usize, Vec<Swing>)>,
}

/// What a frame does to the chains, besides where the body is.
#[derive(Clone, Copy, Debug, Default)]
pub struct Around<'a> {
    /// What floors there are, for a fighter on one.
    pub floor: Option<Floor<'a>>,
    pub wind: &'a [Wind],
}

/// The floors under what hangs.
#[derive(Clone, Copy, Debug)]
pub struct Floor<'a> {
    pub ground: &'a Ground,
    /// The height of the fighter's own, if it isn't one of the ground's (it moves).
    pub own: Option<f32>,
}

impl Floor<'_> {
    /// How high the way from `a` to `b` goes down through one.
    fn crossed(&self, a: Vec3, b: Vec3) -> Option<f32> {
        let own = self.own.filter(|y| a.y >= *y && b.y < *y);
        own.or_else(|| self.ground.crossed(a.truncate(), b.truncate()))
    }
}

fn angle(a: Vec3, b: Vec3) -> f32 {
    let l = a.length() * b.length();
    if l > 1e-10 {
        (a.dot(b) / l).clamp(-1.0, 1.0).acos()
    } else {
        0.0
    }
}

/// `v` turned by `by` in the plane of `from` and `to`, the way from the first to the second.
fn turn(v: Vec3, from: Vec3, to: Vec3, by: f32) -> Vec3 {
    match from.cross(to).try_normalize() {
        Some(axis) => Quat::from_axis_angle(axis, by) * v,
        None => v,
    }
}

/// Whether the way from `a` to `b` comes within `reach` of `p`.
fn passes(a: Vec3, b: Vec3, p: Vec3, reach: f32) -> bool {
    let d = b - a;
    let t = if d.length_squared() < 1e-5 {
        0.0
    } else {
        ((p - a).dot(d) / d.length_squared()).clamp(0.0, 1.0)
    };
    (a + d * t - p).length_squared() <= reach * reach
}

impl Chains {
    /// Just the chains `which` of the list at `at` (its count, then where the chains are), for
    /// something a fighter wears: they always hang. `joint` as for [`Chains::read`].
    pub(crate) fn worn(
        a: &Archive,
        at: u32,
        which: std::ops::Range<u32>,
        tree: &JointTree,
        joint: &dyn Fn(usize) -> Option<usize>,
    ) -> Chains {
        let rest = rest_pose(tree);
        let world = pose(tree, &rest, Mat4::IDENTITY);
        let listed = at.checked_add(4).and_then(|p| a.ptr(p).ok().flatten());
        let chains = which.take(MAX_CHAINS as usize).filter_map(|i| {
            read_chain(
                a,
                listed?.checked_add(i * CHAIN_SIZE)?,
                tree,
                joint,
                &rest,
                &world,
            )
        });
        Chains {
            chains: chains.collect(),
            ..Chains::default()
        }
    }

    /// Read the chains of the data file whose `ftData` root is at `root`; `joint` gives a part
    /// number's joint of `tree`, `set_of` the set of each action-table entry (the second byte of
    /// `ftData` +0x10's pairs). A chain that doesn't fit the model is left out.
    pub fn read(
        a: &Archive,
        root: u32,
        code: &str,
        tree: &JointTree,
        joint: &dyn Fn(usize) -> Option<usize>,
        set_of: Vec<u8>,
    ) -> Chains {
        let mut out = Chains {
            set_of,
            no_floor: code == "Kp",
            ..Chains::default()
        };
        let Some(at) = root.checked_add(0x2c).and_then(|p| a.ptr(p).ok().flatten()) else {
            return out;
        };
        let rest = rest_pose(tree);
        let world = pose(tree, &rest, Mat4::IDENTITY);
        let count = a.u32(at).unwrap_or(0).min(MAX_CHAINS);
        let listed = a.ptr(at + 4).ok().flatten();
        for i in 0..count {
            let chain = listed
                .and_then(|l| read_chain(a, l + i * CHAIN_SIZE, tree, joint, &rest, &world))
                .map(|mut c| {
                    c.wind_from = match code {
                        "Mt" => 8,
                        // her skirt, not her hair
                        "Pe" if i + 1 < count => 3,
                        _ => 0,
                    };
                    c
                });
            // (kept in its place: the sets go by the chains' order)
            out.chains.push(chain.unwrap_or(Chain {
                links: Vec::new(),
                keeps: 1.0,
                pull: 0.0,
                wind_from: 0,
            }));
        }
        let spheres = a.u32(at + 8).unwrap_or(0).min(MAX_SPHERES);
        if let Ok(Some(list)) = a.ptr(at + 12) {
            for i in 0..spheres {
                let s = list + i * SPHERE_SIZE;
                let f = |o: u32| a.f32(s + o).ok().filter(|v| v.is_finite());
                let sphere = || {
                    Some(Sphere {
                        joint: joint(usize::try_from(a.u32(s).ok()?).ok()?)?,
                        offset: Vec3::new(f(4)?, f(8)?, f(12)?),
                        radius: f(16)?,
                    })
                };
                out.spheres.extend(sphere());
            }
        }
        if let Ok(Some(table)) = a.ptr(at + 16) {
            let sets = out.set_of.iter().max().map_or(0, |m| u32::from(*m) + 1);
            let in_table = (a.extent(table) / 4) as u32;
            for i in 0..sets.min(in_table) {
                let set = a.ptr(table + i * 4).ok().flatten().map(|s| {
                    (0..count)
                        .map(|k| a.u32(s + k * 4).map_or(0, |v| v as usize))
                        .collect()
                });
                out.sets.push(set);
            }
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.chains.iter().all(|c| c.links.is_empty())
    }

    /// The chains as they hang when the fighter comes in, its body's joints at `world`.
    pub fn start(&self, joints: &[Srt], world: &[Mat4]) -> Sway {
        let mut s = Sway {
            chains: self
                .chains
                .iter()
                .map(|c| (0, vec![STILL; c.links.len()]))
                .collect(),
        };
        for (c, (_, swings)) in self.chains.iter().zip(&mut s.chains) {
            for (l, s) in c.links.iter().zip(swings) {
                *s = Swing {
                    rot: joints.get(l.joint).map_or(l.natural, |j| Vec3::from(j.rot)),
                    at: place(world, l.joint),
                    ..STILL
                };
            }
        }
        s
    }

    /// The action-table entry `entry`, with these flags, starts to play (`ftCo_8009E7B4`).
    pub fn plays(&self, sway: &mut Sway, entry: usize, flags: u32) {
        let set = self
            .set_of
            .get(entry)
            .and_then(|s| self.sets.get(usize::from(*s)))
            .and_then(Option::as_ref);
        for (i, (first, swings)) in sway.chains.iter_mut().enumerate() {
            *first = if flags & HAS_SOME != 0 {
                set.and_then(|s| s.get(i)).copied().unwrap_or(usize::MAX)
            } else if flags & HAS_ALL != 0 {
                usize::MAX
            } else {
                0
            }
            .min(swings.len());
        }
    }

    /// Every joint hangs, whatever the animation has.
    pub fn let_go(&self, sway: &mut Sway) {
        sway.chains.iter_mut().for_each(|(first, _)| *first = 0);
    }

    /// The action's script hands joint `joint` over to its animation, or back
    /// (`ftCo_8009E318`).
    pub fn toggle(&self, sway: &mut Sway, joint: usize) {
        for (c, (first, _)) in self.chains.iter().zip(&mut sway.chains) {
            if let Some(i) = c.links.iter().position(|l| l.joint == joint) {
                *first = if i >= *first { i + 1 } else { i };
                return;
            }
        }
    }

    /// Go on by a frame: the body's joints are at `world`, with the chains as `joints` (the
    /// animation) has them.
    pub fn step(&self, sway: &mut Sway, tree: &JointTree, joints: &[Srt], world: &[Mat4], around: Around) {
        let spheres: Vec<(Vec3, f32)> = self
            .spheres
            .iter()
            .filter_map(|s| Some((world.get(s.joint)?.transform_point3(s.offset), s.radius)))
            .collect();
        let floor = around.floor.filter(|_| !self.no_floor);
        for (c, (first, swings)) in self.chains.iter().zip(&mut sway.chains) {
            for (l, s) in c.links.iter().zip(swings.iter_mut()).take(*first) {
                *s = Swing {
                    rot: joints.get(l.joint).map_or(l.natural, |j| Vec3::from(j.rot)),
                    at: place(world, l.joint),
                    ..STILL
                };
            }
            if *first < c.links.len() {
                c.swing(*first, swings, tree, world, &spheres, floor, around.wind);
            }
        }
    }

    /// Put the swinging joints into `joints`.
    pub fn dress(&self, sway: &Sway, tree: &JointTree, joints: &mut [Srt]) {
        for (c, (first, swings)) in self.chains.iter().zip(&sway.chains) {
            for (l, s) in c.links.iter().zip(swings).skip(*first) {
                if let (Some(j), Some(rest)) = (joints.get_mut(l.joint), tree.joints.get(l.joint)) {
                    *j = Srt {
                        scale: rest.scale,
                        rot: s.rot.to_array(),
                        trans: rest.trans,
                    };
                }
            }
        }
    }
}

const STILL: Swing = Swing {
    rot: Vec3::ZERO,
    at: Vec3::ZERO,
    speed: 0.0,
    axis: Vec3::X,
};

fn place(world: &[Mat4], joint: usize) -> Vec3 {
    world.get(joint).map_or(Vec3::ZERO, |m| m.w_axis.truncate())
}

fn read_chain(
    a: &Archive,
    at: u32,
    tree: &JointTree,
    joint: &dyn Fn(usize) -> Option<usize>,
    rest: &[Srt],
    world: &[Mat4],
) -> Option<Chain> {
    let count = a.u32(at + 8).ok()?;
    if count == 0 || count > MAX_LINKS {
        return None;
    }
    let params = a.ptr(at + 4).ok()??;
    let f = |o: u32| a.f32(o).ok().filter(|v| v.is_finite());
    let (keeps, pull) = (f(at + 12)?, f(at + 20)?);
    let mut j = joint(usize::try_from(a.u32(at).ok()?).ok()?)?;
    let mut links = Vec::with_capacity(count as usize);
    for i in 0..count {
        let p = params.checked_add(i * LINK_SIZE)?;
        let next = tree.joints.get(j)?.children.first().copied();
        if next.is_none() && i + 1 < count {
            return None;
        }
        let length = next
            .filter(|_| i + 1 < count)
            .map_or(0.0, |n| place(world, n).distance(place(world, j)));
        let to = next
            .and_then(|n| rest.get(n))
            .map_or(Vec3::X, |s| Vec3::from(s.trans).abs());
        links.push(Link {
            joint: j,
            natural: Vec3::new(f(p + 8)?, f(p + 12)?, f(p + 16)?),
            keeps: f(p)?,
            returns: f(p + 4)?,
            bends: f(p + 0x18)?,
            drag: f(p + 0x34)?,
            fastest: f(p + 0x38)?,
            length,
            weight: if length > 0.0 { pull / length } else { 0.0 },
            along: if to.z > to.y && to.z > to.x {
                2
            } else if to.y > to.x && to.y >= to.z {
                1
            } else {
                0
            },
        });
        j = next.unwrap_or(j);
    }
    Some(Chain {
        links,
        keeps,
        pull,
        wind_from: 0,
    })
}

impl Chain {
    /// The joints from `first` on, one after the other down the chain (`lb_8001044C`).
    #[allow(clippy::too_many_arguments)]
    fn swing(
        &self,
        first: usize,
        swings: &mut [Swing],
        tree: &JointTree,
        world: &[Mat4],
        spheres: &[(Vec3, f32)],
        floor: Option<Floor>,
        winds: &[Wind],
    ) {
        let Some(top) = self.links.get(first).and_then(|l| tree.joints.get(l.joint)) else {
            return;
        };
        let mut parent = top
            .parent
            .and_then(|p| world.get(p))
            .copied()
            .unwrap_or(Mat4::IDENTITY);
        let mut lies = false;
        for i in first..self.links.len() {
            let l = &self.links[i];
            let Some(j) = tree.joints.get(l.joint) else { return };
            let local = |rot: Vec3| {
                srt_matrix(&Srt {
                    scale: j.scale,
                    rot: rot.to_array(),
                    trans: j.trans,
                })
            };
            let here = parent * local(swings[i].rot);
            let at = here.w_axis.truncate();
            let next = self
                .links
                .get(i + 1)
                .and_then(|n| tree.joints.get(n.joint))
                .map(|n| Vec3::from(n.trans));
            let (Some(next), Some(next_was)) = (next, swings.get(i + 1).map(|s| s.at)) else {
                swings[i].at = at;
                return;
            };
            let way = |m: Mat4| m.transform_vector3(next).normalize_or_zero();
            let natural = way(parent * local(l.natural));
            // where its own turn points it now, and where it pointed in the world
            let current = way(here);
            let was = (next_was - at).normalize_or_zero();
            let mut to = was;

            let follows = l.keeps * self.keeps;
            if follows < 1.0 {
                to = turn(to, to, current, angle(to, current) * (1.0 - follows));
            }
            let down = angle(to, Vec3::NEG_Y);
            to = turn(to, to, Vec3::NEG_Y, (l.weight * down.sin()).abs());
            let mut push = 0.0;
            if !winds.is_empty() && i >= self.wind_from {
                let (blows, strength) = wind_at(next_was, winds);
                push = strength;
                let a = angle(to, blows);
                if a != 0.0 && l.length > 0.0 {
                    to = turn(to, to, blows, (push * a.sin() / l.length).abs());
                }
            }
            if swings[i].speed != 0.0 {
                to = Quat::from_axis_angle(swings[i].axis, swings[i].speed) * to;
            }
            if push < self.pull && angle(was, to) > l.fastest {
                to = turn(was, was, to, l.fastest);
            }
            if l.returns > 0.0 {
                to = if angle(natural, to) < l.returns {
                    natural
                } else {
                    turn(to, to, natural, l.returns)
                };
            }
            let bent = angle(natural, to);
            if bent > l.bends {
                to = turn(to, to, natural, bent - l.bends);
            }
            for (centre, radius) in spheres {
                let toward = *centre - at;
                let far = toward.length();
                let off = radius + SPHERE_MARGIN;
                if far > *radius && passes(at, at + to.normalize_or_zero() * l.length, *centre, off) {
                    let a = angle(toward, to);
                    let clear = off.atan2((far * far - off * off).max(0.0).sqrt()) - a;
                    if a != 0.0 && clear > 0.0 {
                        to = turn(to, toward, to, clear);
                    }
                }
            }
            if let Some(floor) = floor {
                to = to.normalize_or_zero();
                let end = at + to * l.length;
                let flat = |by: f32| turn(Vec3::NEG_Y, Vec3::NEG_Y, to, by);
                if lies {
                    lies = floor.crossed(end + Vec3::Y, end - Vec3::Y).is_some();
                    to = flat(FRAC_PI_2);
                } else if floor.crossed(at + Vec3::Y, at).is_some() {
                    lies = true;
                    to = flat(FRAC_PI_2);
                } else if let Some(y) = floor.crossed(at, end) {
                    lies = true;
                    let high = (at.y - y).abs();
                    let out = (l.length * l.length - high * high).max(0.0).sqrt();
                    to = flat(out.atan2(high));
                }
            }

            let s = &mut swings[i];
            s.at = at;
            let by = angle(current, to);
            s.speed = if lies { 0.0 } else { angle(was, to) };
            if s.speed > 0.0
                && let Some(axis) = was.cross(to).try_normalize()
            {
                s.axis = axis;
            }
            s.speed = (s.speed - l.drag).max(0.0);
            if by > 1e-5
                && let Some(axis) = current.cross(to).try_normalize()
                && let Some(axis) = (Mat3::from_mat4(parent).transpose() * axis).try_normalize()
            {
                let [x, y, z] = s.rot.to_array();
                let now = Quat::from_euler(EulerRot::ZYX, z, y, x);
                let (z, y, x) = (Quat::from_axis_angle(axis, by) * now).to_euler(EulerRot::ZYX);
                let rot = Vec3::new(x, y, z);
                if rot.is_finite() {
                    s.rot = rot;
                }
            }
            s.rot[l.along] *= UNTWIST;
            parent *= local(s.rot);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::archive::tests::{Builder, fuzz};
    use crate::hsd::scene::JObj;

    const ROOT: usize = 1;

    /// Joint 0 is the body, 1 to 4 a chain of joints 2 apart along x.
    fn tree() -> JointTree {
        let joints = (0..5)
            .map(|i| JObj {
                offset: i as u32,
                index: i,
                parent: i.checked_sub(1),
                flags: 0,
                rot: [0.0; 3],
                scale: [1.0; 3],
                trans: [if i > ROOT { 2.0 } else { 0.0 }, 0.0, 0.0],
                inv_bind: None,
                children: if i < 4 { vec![i + 1] } else { Vec::new() },
                dobjs: Vec::new(),
                spline: None,
                instance: None,
            })
            .collect();
        JointTree {
            joints,
            dobjs: Vec::new(),
        }
    }

    /// The chain above, with one sphere and two sets: none, and the first two joints.
    fn data() -> (Builder, u32) {
        let mut b = Builder::default();
        let root = b.alloc(0x30);
        let head = b.alloc(0x14);
        let chain = b.alloc(CHAIN_SIZE as usize);
        let links = b.alloc((4 * LINK_SIZE) as usize);
        let sphere = b.alloc(SPHERE_SIZE as usize);
        let table = b.alloc(8);
        let set = b.alloc(4);
        b.put_ptr(root + 0x2c, head);
        b.put_u32(head, 1);
        b.put_ptr(head + 4, chain);
        b.put_u32(head + 8, 1);
        b.put_ptr(head + 12, sphere);
        b.put_ptr(head + 16, table);
        b.put_u32(chain, ROOT as u32);
        b.put_ptr(chain + 4, links);
        b.put_u32(chain + 8, 4);
        b.put_f32(chain + 12, 1.0);
        b.put_f32(chain + 20, 0.3);
        for i in 0..4 {
            let l = links + i * LINK_SIZE;
            b.put_f32(l, 0.95);
            b.put_f32(l + 0x18, 3.0);
            b.put_f32(l + 0x34, 0.05);
            b.put_f32(l + 0x38, 0.3);
        }
        b.put_f32(sphere + 4, -50.0);
        b.put_f32(sphere + 16, 1.0);
        b.put_ptr(table + 4, set);
        b.put_u32(set, 2);
        b.public("ftDataTest", root);
        (b, root)
    }

    fn read(b: &Builder, root: u32, code: &str) -> Chains {
        let a = Archive::parse(&b.build()).unwrap();
        Chains::read(&a, root, code, &tree(), &Some, vec![0, 1])
    }

    fn chains() -> Chains {
        let (b, root) = data();
        read(&b, root, "Xx")
    }

    /// `frames` frames with the body still, `free` of the chain's joints: where the joints are.
    fn after(c: &Chains, sway: &mut Sway, frames: usize, around: Around) -> Vec<Vec3> {
        let t = tree();
        let body = rest_pose(&t);
        let world = pose(&t, &body, Mat4::IDENTITY);
        for _ in 0..frames {
            c.step(sway, &t, &body, &world, around);
        }
        let mut dressed = body;
        c.dress(sway, &t, &mut dressed);
        let world = pose(&t, &dressed, Mat4::IDENTITY);
        (0..5).map(|j| place(&world, j)).collect()
    }

    fn start(c: &Chains) -> Sway {
        let t = tree();
        let body = rest_pose(&t);
        c.start(&body, &pose(&t, &body, Mat4::IDENTITY))
    }

    #[test]
    fn a_chain_falls_and_hangs() {
        let c = chains();
        assert!(!c.is_empty());
        let mut s = start(&c);
        let soon = after(&c, &mut s, 5, Around::default());
        assert!(soon[4].y < -0.1 && soon[4].y > -5.5, "{soon:?}");
        let late = after(&c, &mut s, 400, Around::default());
        assert!(late[4].y < -5.5 && late[4].x.abs() < 1.5, "{late:?}");
        // each still as long as it was
        for w in late[1..].windows(2) {
            assert!((w[0].distance(w[1]) - 2.0).abs() < 1e-3);
        }
    }

    #[test]
    fn the_floor_and_the_body_stop_it() {
        let c = chains();
        let ground = Ground {
            floors: vec![[[-50.0, -3.0], [50.0, -3.0]]],
            ..Ground::default()
        };
        let floor = Around {
            floor: Some(Floor {
                ground: &ground,
                own: None,
            }),
            wind: &[],
        };
        let p = after(&c, &mut start(&c), 400, floor);
        assert!(p.iter().all(|p| p.y > -3.2), "{p:?}");
        // Bowser's doesn't lie down
        let (b, root) = data();
        let p = after(&read(&b, root, "Kp"), &mut start(&c), 400, floor);
        assert!(p[4].y < -5.0, "{p:?}");
        // a sphere right below it
        let (mut b, root) = data();
        let sphere = b.publics[0].1 + 0x30 + 0x14 + CHAIN_SIZE + 4 * LINK_SIZE;
        b.put_f32(sphere + 4, 0.0);
        b.put_f32(sphere + 8, -4.0);
        b.put_f32(sphere + 16, 1.5);
        let c = read(&b, root, "Xx");
        let p = after(&c, &mut start(&c), 400, Around::default());
        let centre = Vec3::new(0.0, -4.0, 0.0);
        assert!(p[1..].iter().all(|p| p.distance(centre) > 1.4), "{p:?}");
    }

    #[test]
    fn animations_and_scripts_take_joints() {
        let c = chains();
        let mut s = start(&c);
        let firsts = |s: &Sway| s.chains[0].0;
        for (entry, flags, joints) in [(1, 0, 0), (1, HAS_SOME, 2), (0, HAS_SOME, 4), (0, HAS_ALL, 4)] {
            c.plays(&mut s, entry, flags);
            assert_eq!(firsts(&s), joints, "{entry} {flags:x}");
        }
        // all of it with the animation: it doesn't move
        let p = after(&c, &mut s, 50, Around::default());
        assert_eq!(p[4], Vec3::new(6.0, 0.0, 0.0));
        c.toggle(&mut s, ROOT + 1);
        assert_eq!(firsts(&s), 1);
        c.toggle(&mut s, ROOT + 1);
        assert_eq!(firsts(&s), 2);
        c.let_go(&mut s);
        assert_eq!(firsts(&s), 0);
    }

    #[test]
    fn wind_blows_it_away() {
        let c = chains();
        let wind = [Wind {
            from: Blows::Along {
                way: Vec3::NEG_X,
                low: [-100.0; 2],
                high: [100.0; 2],
            },
            strength: 1.0,
        }];
        let around = Around {
            floor: None,
            wind: &wind,
        };
        let p = after(&c, &mut start(&c), 400, around);
        assert!(p[4].x < -4.0, "{p:?}");
        // weaker further off, and nothing outside a stream
        let blast = |at: Vec3| Wind::blast(at, 1.0, 0.1, 0.0, 9, 0).unwrap();
        let (_, near) = wind_at(Vec3::ZERO, &[blast(Vec3::X * 5.0)]);
        let (way, far) = wind_at(Vec3::ZERO, &[blast(Vec3::X * 60.0)]);
        assert!(near > far && far > 0.0 && way.x < 0.0);
        assert_eq!(wind_at(Vec3::X * 200.0, &wind).1, 0.0);
    }

    #[test]
    fn damaged_chains_never_panic() {
        let (b, root) = data();
        fuzz(&b, |a| {
            let c = Chains::read(a, root, "Xx", &tree(), &Some, vec![0, 1]);
            let p = after(&c, &mut start(&c), 3, Around::default());
            assert!(p.len() == 5);
        });
    }
}
