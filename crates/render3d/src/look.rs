//! How an item's own code changes the way it looks.
//!
//! An item's state plays an animation ([`crate::item`]), but much of what is seen is set by the
//! item's code: a thrown turnip spins, a bomb's fuse burns down and it blinks, a charge shot
//! grows, a laser gets longer, a blaster kicks. [`look`] works that out for one frame from what a
//! replay records of the item since it appeared ([`Seen`]) and what goes on around it
//! ([`Around`]); [`crate::item::ItemModel::pose`] draws the item so.
//!
//! The rules are those of the items' code as the decompilation of the game has it (`it/kinds`);
//! the numbers come from the user's own files (an article's own attributes, [`Tables`] from the
//! executable).

use crate::anim::track::TRA_Y;
use crate::hsd::scene::JointTree;
use crate::item::ItemModel;
use crate::motion;
use crate::particles::Rng;
use glam::{Mat4, Vec3};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

/// An item on one frame, as a replay has it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Seen {
    pub state: u8,
    /// Frames it has been in that state.
    pub age: u32,
    pub vel: [f32; 2],
    pub facing: f32,
    /// The frames it has left (its life timer).
    pub timer: f32,
    /// The replay's four bytes of its own (missile kind, turnip face, launched, charge).
    pub misc: Option<[u8; 4]>,
}

/// What the look of some items takes from around them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Around {
    /// The code variables of its holder's action script.
    pub vars: Option<[u32; 4]>,
    /// Frames since its holder's gun fired.
    pub fired: Option<u32>,
    /// A gun's grip: folded out (or in), and how many frames ago.
    pub grip: Option<(bool, u32)>,
    /// How many needles its holder has.
    pub needles: Option<u32>,
    /// How long what it came from had been there (a PK Flash that goes off).
    pub before: Option<u32>,
    /// The way from the next piece of a trail to this one.
    pub toward: Option<[f32; 2]>,
    /// How its holder's hand was turned as it let go (rotations about x, y and z).
    pub hand: Option<[f32; 3]>,
    /// Spin its thrower gave it, in degrees a frame.
    pub thrown_spin: Option<f32>,
    /// The action its owner is in.
    pub owner_state: Option<u16>,
    /// How big its owner's model is.
    pub owner_size: Option<f32>,
    /// Frames since a Thunder Jolt last touched down.
    pub landed: Option<u32>,
    /// Where it was from there on the frame after.
    pub hop: Option<[f32; 2]>,
    /// How many of the frames since its state began it stood still for, with its holder (hit, or
    /// holding a smash).
    pub stood: u32,
    /// Something of the item's own to pick at random by, where the replay doesn't say.
    pub dice: u32,
}

/// Which of an article's animations play.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Play {
    /// Its state's.
    State,
    /// An entry of the article's own list.
    Entry(usize),
}

/// A change of a joint after the animation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    /// Turned further about an axis (radians).
    Turn(usize, f32),
    /// Turned so about an axis, whatever it was.
    TurnTo(usize, f32),
    /// Moved further along an axis.
    Move(usize, f32),
    /// At this place along an axis.
    MoveTo(usize, f32),
    /// Its place times this.
    Mirror(f32),
    /// This big along an axis.
    Size(usize, f32),
    /// This big all around.
    SizeAll(f32),
}

/// How an item looks on one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    pub play: Play,
    /// Where in the animation it is (frames).
    pub clock: f32,
    /// Its model's size where the code sets it (else the article's own).
    pub size: Option<Vec3>,
    /// Changes of joints, in order.
    pub changes: Vec<(usize, Change)>,
    /// Joints not drawn, with all below them.
    pub hidden: Vec<usize>,
    /// Its colour and its outline's, where its owner gives them.
    pub paint: Option<([f32; 4], [f32; 4])>,
}

impl Look {
    /// The state's animation, nothing changed.
    pub fn plain(age: f32) -> Look {
        Look {
            play: Play::State,
            clock: age,
            size: None,
            changes: Vec::new(),
            hidden: Vec::new(),
            paint: None,
        }
    }
}

/// How the part of a chain in the hand looks with `share` of its links out, `age` frames after it
/// was made: the hookshot's coil turns and shrinks (`itLinkhookshot_UnkMotion8_Anim`), the Grapple
/// Beam's glow goes on through every state.
pub fn unwind(look: &mut Look, kind: u16, share: f32, age: f32) {
    match original(kind) {
        0x3e | 0x3f => {
            let size = 0.65 * (1.0 - share) + 0.35;
            look.changes
                .push((2, Change::TurnTo(2, std::f32::consts::TAU * share)));
            look.changes.extend([0, 1].map(|a| (2, Change::Size(a, size))));
        }
        0x60 => look.clock = age,
        _ => {}
    }
}

/// Numbers of the items' code in the user's executable.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tables {
    /// A blaster's slide, muzzle and hammer on each frame after a shot, and its grip as it folds.
    pub slide: Vec<f32>,
    pub muzzle: Vec<f32>,
    pub hammer: Vec<f32>,
    pub grip: Vec<f32>,
    /// How far an arrow swings after it hit something (degrees): the least, then the rest.
    pub swing: Vec<f32>,
}

impl Tables {
    /// Read them from Melee NTSC 1.02's executable; empty from anything else.
    pub fn from_dol(dol: &[u8]) -> Tables {
        let Ok(secs) = motion::sections(dol) else {
            return Tables::default();
        };
        let list = |va: u32, n: u32| -> Vec<f32> {
            let word = |i: u32| {
                let b = motion::read(dol, &secs, va + i * 4, 4)?;
                let v = f32::from_bits(motion::be32(b, 0)?);
                (v.is_finite() && v.abs() < 1e4).then_some(v)
            };
            (0..n).map(word).collect::<Option<_>>().unwrap_or_default()
        };
        Tables {
            slide: list(0x803F_6D58, 14),
            muzzle: list(0x803F_6D90, 14),
            hammer: list(0x803F_6DC8, 14),
            grip: list(0x803F_6E28, 5),
            swing: list(0x803F_6A84, 16),
        }
    }
}

/// The spin the game's falling items ask for, in degrees a frame (`itPublicData`'s first
/// structure +0x68).
pub const SPIN_AT: u32 = 0x68;
/// The one every item is made with (+0x6C; `Item_80268B18`).
pub const FIRST_SPIN_AT: u32 = 0x6c;

/// A frame's length of flight that makes a laser one longer (`itFoxlaser_UnkMotion1_Anim`).
const LASER_LENGTH: f32 = 11.25;
/// The joint of a Thunder Jolt's model its ball is at.
const JOLT: usize = 6;
/// Longer than this an item's frames aren't followed back.
const LONGEST: u32 = 1200;

/// The first child of joint `j`.
fn child(tree: &JointTree, j: usize) -> Option<usize> {
    tree.joints.iter().position(|x| x.parent == Some(j))
}

/// The first child's first child… `n` times down from the root.
fn down(tree: &JointTree, n: usize) -> Option<usize> {
    (0..n).try_fold(0, |j, _| child(tree, j))
}

/// The children of joint `j`, in order.
fn children(tree: &JointTree, j: usize) -> impl Iterator<Item = usize> + '_ {
    (0..tree.joints.len()).filter(move |&k| tree.joints.get(k).is_some_and(|x| x.parent == Some(j)))
}

/// Whether items of type `kind` spin in state `state`: `Some(true)` with the speed their fall
/// asks for, `Some(false)` with the one they had.
fn spins(kind: u16, state: u8) -> Option<bool> {
    match (kind, state) {
        // Mario's and Luigi's fireballs, Dr. Mario's pill
        (0x30 | 0x69 | 0x31, 0) => Some(true),
        // Link's and Young Link's bombs, thrown and dropped
        (0x3a | 0x3b, 2 | 3) => Some(true),
        // Peach's turnips: thrown, dropped, and off what they hit
        (0x63, 2 | 3) => Some(true),
        (0x63, 1) => Some(false),
        // Yoshi's egg, and the stars of his bomb
        (0x56, 1) | (0x58, 0) => Some(false),
        _ => None,
    }
}

/// The spin of an item (radians a frame) flying as `s`, asked for `degrees` a frame
/// (`it_80274658`).
fn spin_speed(m: &ItemModel, s: &Seen, degrees: f32) -> f32 {
    let speed = 0.01 * m.article.spin.speed * degrees.to_radians();
    let left = |x: f32| x < 0.0;
    let speed = if left(s.vel[0]) == left(s.facing) {
        speed
    } else {
        -speed
    };
    if m.article.turns { speed } else { speed * -s.facing }
}

/// How far an item has turned by itself in the air.
fn spin(m: &ItemModel, kind: u16, back: &dyn Fn(u32) -> Option<Seen>, around: &Around) -> f32 {
    let mut flown: Vec<Seen> = Vec::new();
    for n in 0..LONGEST {
        match back(n) {
            Some(s) if spins(kind, s.state).is_some() => flown.push(s),
            _ => break,
        }
    }
    let mut speed = match (flown.last(), around.thrown_spin) {
        (Some(s), Some(d)) => spin_speed(m, s, d),
        // (items are made standing still, then sent off)
        (Some(s), None) if kind == 0x58 => spin_speed(m, &Seen { vel: [0.0; 2], ..*s }, m.first_spin),
        _ => 0.0,
    };
    // (it turns, then falls: on the frame it was thrown it doesn't turn yet)
    let mut turned = 0.0f32;
    // (his bomb's stars are made after that frame's flights)
    for s in flown.iter().rev().skip(usize::from(kind == 0x58)) {
        turned = (turned + speed) % TAU;
        if spins(kind, s.state) == Some(true) {
            speed = spin_speed(m, s, m.falling_spin);
        }
    }
    turned
}

/// How many steps of its animation an item of type `kind` had on the frame its state began
/// (`first`: its first state). Those a fighter's animation step makes or lets go have theirs
/// after it on that frame; those made later on the frame, or going over to a state in their own
/// steps, begin with the next one.
fn steps_at_once(kind: u16, first: bool) -> u32 {
    match kind {
        // charge shots and Shadow Balls: made, and let go
        0x5e | 0x70 => 1,
        // bows: their code makes one more with every change
        0x4c | 0x4d => 1 + u32::from(first),
        // PK Flash's explosion (its code makes one more)
        0x4e if first => 2,
        // Fox's and Falco's afterimages, PK Flash and PK Thunder, held needles, capes, Sheik's chain,
        // Ness's yo-yo, Din's Fire, Young Link's milk
        0x38 | 0x39 | 0x44..=0x49 | 0x50 | 0x53 | 0x54 | 0x61 | 0x66 | 0x6c | 0x7b if first => 1,
        // Mr. Game & Watch's props
        0x72..=0x7a | 0x7c if first => 1,
        _ => 0,
    }
}

/// Where a value going from `from` to `to` is after `n` of `over` steps, as items grow.
fn grown(n: f32, from: f32, to: f32, over: f32) -> f32 {
    if over > 0.0 {
        n * (to - from) / over + from
    } else {
        to
    }
}

/// Whether an item's code hides its whole model: Thunder waiting its turn, what has burst (its
/// blast is particles), an arrow whose time is up, and items that only hit.
fn unseen(m: &ItemModel, kind: u16, now: &Seen) -> bool {
    match (kind, now.state) {
        (0x51 | 0x52, 0) | (0x3a | 0x3b, 5) | (0x56, 2) | (0x5d, 3) | (0x5f, 2 | 3) => true,
        (0x57 | 0x9d, 2) | (0x70, 10..) | (0x55 | 0x62, _) => true,
        (0x40 | 0x41, 4) => now.timer <= 0.0,
        // sausages on the ground blink, Toad comes and goes
        (0x7a, 1) => now.timer as i32 & 2 == 0,
        // the manhole's own script says when
        (0x73, 0) => {
            let script = m.article.states.first().map(|s| &s.script);
            script.is_some_and(|s| s.var(0, now.age as f32).unwrap_or(0) == 0)
        }
        (0x68, 0) => !(7..53).contains(&now.age),
        (0x68, 1) => now.age >= 60,
        _ => false,
    }
}

/// Whether items of type `kind` are Mr. Game & Watch's props, coloured and outlined as he is.
pub fn is_prop(kind: u16) -> bool {
    matches!(original(kind), 0x72..=0x7a | 0x7c)
}

/// Whether items of type `kind` stand still while their holder does (hit something, or hit): the
/// moves' code sees to it (`pre_hitlag_cb`). Mr. Game & Watch's props, the capes, Sheik's chain,
/// Ness's yo-yo, Peach's parasol and Toad.
pub fn stops_with_holder(kind: u16) -> bool {
    is_prop(kind) || matches!(original(kind), 0x53 | 0x54 | 0x61 | 0x66..=0x68)
}

/// Yoshi's Story's Shy Guys (`itheiho.c`).
pub const SHY_GUY: u16 = 0xd2;

/// How a Shy Guy looks: he faces left or right, turning over 20 frames, and his propeller goes
/// round; sent flying he tumbles, and hurt he stops as he was; after that he hurries.
fn shy_guy(m: &ItemModel, now: &Seen, back: &dyn Fn(u32) -> Option<Seen>, l: &mut Look) {
    const TURN: u32 = 20;
    let side = |f: f32| if f < 0.0 { PI } else { 0.0 };
    let turned = (1..=TURN).find(|&n| back(n).is_some_and(|b| b.facing * now.facing < 0.0));
    let turn = match turned {
        Some(n) => side(-now.facing) + (n - 1) as f32 * PI / TURN as f32,
        None => side(now.facing),
    };
    // his animation only bobs, and the code makes that his way: the joint itself stays
    // (and he flies a little in front of the fighters)
    l.changes = vec![
        (0, Change::TurnTo(1, turn)),
        (0, Change::MoveTo(2, 2.0)),
        (1, Change::MoveTo(1, 0.0)),
    ];
    if now.state == 2 {
        // (the hit holds him first: once he flies, his speed isn't the one it gave him)
        let at = |n: u32| if n == 0 { Some(*now) } else { back(n) };
        let given = at(now.age).map(|b| b.vel);
        let flying = (0..now.age)
            .take_while(|&n| at(n).map(|b| b.vel) != given)
            .count() as u32;
        l.changes.push((0, Change::Move(2, 1.5 * flying as f32)));
        // (1, 9 or 17 degrees a frame, at random)
        let roll = |n: u32| (n.wrapping_mul(0x9E37_79B9) >> 16) % 3;
        let by: u32 = (1..=flying).map(|n| 8 * roll(n) + 1).sum();
        let way = -now.facing.signum();
        let s = m.article.spin;
        l.changes
            .push((s.joint, Change::Turn(s.axis, way * (by as f32).to_radians())));
    }
    // (hit, his pictures stay as they were)
    let flew = |s: &Seen| matches!(s.state, 1 | 4);
    let last = (0..LONGEST)
        .map_while(|n| {
            if n == 0 {
                Some((0, *now))
            } else {
                Some((n, back(n)?))
            }
        })
        .find(|(_, b)| flew(b));
    let Some((ago, last)) = last else { return };
    let entry = if last.state == 4 { 2 } else { 0 };
    l.play = Play::Entry(entry);
    let bob = m.article.entries.get(entry).and_then(|e| e.joints.as_ref());
    let speeds = (0..=last.age).rev().map(|n| match n + ago {
        0 => Some(now.vel[1]),
        n => back(n).map(|b| b.vel[1]),
    });
    l.clock = bob.map_or(last.age as f32, |j| {
        let track = j
            .tree
            .nodes
            .get(1)
            .and_then(|n| n.iter().find(|t| t.kind == TRA_Y));
        let height = |f: f32| track.map_or(0.0, |t| t.sample(f));
        bobbing(
            speeds,
            j.tree.frame_count,
            if last.state == 4 { 2.0 } else { 1.0 },
            &height,
        )
    });
}

/// Where a Shy Guy's animation is: `len` frames long, at `pace` after its first step. It starts
/// over at its end, and when he bumps into the ground, which shows in his `speeds` (up, since the
/// state began): each is the step the animation's `height` made.
fn bobbing(
    speeds: impl Iterator<Item = Option<f32>>,
    len: f32,
    pace: f32,
    height: &dyn Fn(f32) -> f32,
) -> f32 {
    let mut at = 0.0;
    for v in speeds.skip(1) {
        let next = at + if at == 0.0 { 1.0 } else { pace };
        let as_told = v.is_none_or(|v| (height(next) - height(at) - v).abs() < 0.1);
        at = if next < len && as_told { next } else { 0.0 };
    }
    at
}

/// The type whose code an item of type `kind` runs: what Kirby copies runs its model's.
pub fn original(kind: u16) -> u16 {
    const COPIES: [u16; 28] = [
        0x30, 0x31, 0x69, 0x6a, 0x68, 0x6f, 0x36, 0x37, 0x4a, 0x4b, 0x40, 0x41, 0x4c, 0x4d, 0x70, 0x44, 0x4e,
        0x59, 0x5a, 0x5b, 0x5c, 0x5e, 0x4f, 0x50, 0x64, 0x7a, 0x9c, 0x57,
    ];
    let copy = kind.checked_sub(0x82).and_then(|i| COPIES.get(usize::from(i)));
    copy.copied().unwrap_or(kind)
}

/// How far off its way a Shadow Ball with this part of a full charge is, `age` frames after it was
/// let go (up and to the side): it goes back and forth, in `every` frames, along a line that
/// turns a little each time (`it_802C4D10`; the replay doesn't have its random numbers).
fn jitter(age: u32, every: f32, charge: f32, dice: u32) -> [f32; 2] {
    let every = every.max(1.0);
    let mut rng = Rng::new(u64::from(dice));
    let mut angle = rng.unit() * TAU;
    let mut speed = 2.0 + rng.unit();
    let mut change = -speed / (0.5 * every);
    let mut count = every;
    let much = 0.5 * charge + 0.5;
    let mut at = [0.0; 2];
    for _ in 0..age.min(LONGEST) {
        count += 1.0;
        if count >= every {
            count = 0.0;
            angle += FRAC_PI_4 * (2.0 * rng.unit() - 1.0);
            change = -speed / (0.5 * every);
        }
        speed += change;
        at[0] += speed * much * angle.sin();
        at[1] += speed * much * angle.cos();
    }
    at
}

/// The number Mr. Game & Watch drew for the Judge that action `state` is, on the ground or in
/// the air (the game has an action for each).
pub fn judge_number(state: u16) -> Option<u8> {
    match state {
        355..=363 => u8::try_from(state - 354).ok(),
        364..=372 => u8::try_from(state - 363).ok(),
        _ => None,
    }
}

/// How the item `m` of type `kind` looks: `back(n)` is what it was `n` frames ago (`None`: not
/// there yet).
pub fn look(m: &ItemModel, kind: u16, back: &dyn Fn(u32) -> Option<Seen>, around: &Around) -> Look {
    let kind = original(kind);
    let Some(now) = back(0) else {
        return Look::plain(0.0);
    };
    let tree = &m.article.tree;
    let own = |i: usize| m.article.own.get(i).map_or(0.0, |w| f32::from_bits(*w));
    let count = |i: usize| m.article.own.get(i).map_or(0.0, |w| *w as f32);
    // the frames it has been there for before this one
    let life = || (1..LONGEST).take_while(|n| back(*n).is_some()).count() as f32;
    let first = life() == now.age as f32;
    let ran = now.age.saturating_sub(around.stood);
    let now = match is_prop(kind) {
        true => now,
        false => Seen { age: ran, ..now },
    };
    let mut l = Look::plain((ran + steps_at_once(kind, first)) as f32);
    let all = |s: f32| Some(Vec3::splat(s));

    // its root faces the way it goes and is tipped along its way
    if m.article.turns && now.facing != 0.0 {
        l.changes
            .push((0, Change::Turn(1, now.facing.signum() * FRAC_PI_2)));
    }
    let tipped = tilt(kind, back);
    if tipped != 0.0 {
        l.changes.push((0, Change::Turn(2, tipped)));
    }
    if spins(kind, now.state).is_some() && m.article.spin.speed != 0.0 {
        let s = m.article.spin;
        l.changes
            .push((s.joint, Change::Turn(s.axis, spin(m, kind, back, around))));
    }
    if unseen(m, kind, &now) {
        l.hidden.push(0);
    }
    match kind {
        // Dr. Mario's pill: one of its colours
        0x31 if now.state == 0 => {
            (l.play, l.clock) = (Play::Entry(0), (around.dice % 9) as f32);
        }
        // the sign of a Judge shows the number he drew, readable from the front
        0x78 => {
            l.clock = f32::from(around.owner_state.and_then(judge_number).unwrap_or(1));
            if let Some(j) = down(tree, 2) {
                let way = if now.facing > 0.0 { PI } else { 0.0 };
                l.changes.push((j, Change::TurnTo(1, way)));
            }
        }
        // Kirby's cutter wave goes a little before its end
        0x32 if now.timer <= 5.0 => l.hidden.extend(down(tree, 1)),
        // lasers grow to their length, again after they turned back
        0x36 | 0x37 => {
            let since = (0..LONGEST)
                .take_while(|&n| {
                    let turned = |a: Seen| a.vel[0] * now.vel[0] < 0.0;
                    back(n).is_some_and(|a| !turned(a))
                })
                .count() as f32;
            let speed = now.vel[0].hypot(now.vel[1]);
            let long = (since * speed / LASER_LENGTH).clamp(1e-3, own(1).max(1e-3));
            l.size = Some(Vec3::new(m.article.scale, m.article.scale, long));
        }
        // Link's bombs: the fuse burns, then they blink
        0x3a | 0x3b if now.state <= 4 => {
            let (lifetime, blinks) = (count(0), count(3));
            let burnt = (lifetime - now.timer.max(blinks - 1.0)).max(0.0);
            if lifetime > blinks {
                let share = burnt / (lifetime - blinks) * m.article.scale;
                l.changes.push((3, Change::Move(1, -2.8 * share)));
                l.changes.push((3, Change::Turn(0, -PI / 20.0 * share)));
            }
            if now.timer < blinks {
                (l.play, l.clock) = (Play::Entry(3), blinks - 1.0 - now.timer);
            } else {
                // (its code starts it again when it is over)
                let states = &m.article.states;
                let anim = states.get(usize::from(now.state)).and_then(|s| s.joints.as_ref());
                if let Some(end) = anim.map(|a| a.tree.frame_count).filter(|e| *e >= 1.0) {
                    l.clock %= end;
                }
            }
        }
        // boomerangs: turned as the hand let go of them, their spin slower on the way out
        0x3c | 0x3d if now.state > 0 => {
            let in_state = |s: u8| {
                (0..LONGEST)
                    .filter_map(back)
                    .take_while(|a| a.state >= s)
                    .filter(|a| a.state == s)
                    .count()
            };
            let slow = own(12);
            l.clock = match now.state {
                3 => now.age as f32 + slow * in_state(2) as f32,
                _ => slow * now.age as f32,
            };
            if let (Some(j), Some(hand)) = (down(tree, 1), around.hand) {
                let n = count(2);
                let over = if n > 0.0 {
                    (now.age as f32 + 1.0).min(n) / n
                } else {
                    1.0
                };
                let z = if now.state == 3 {
                    hand[2] * (1.0 - 2.0 * over)
                } else {
                    hand[2]
                };
                for (axis, v) in [hand[0], hand[1], z].into_iter().enumerate() {
                    l.changes.push((j, Change::TurnTo(axis, v)));
                }
            }
        }
        // bows and arrows are as big as their archer; arrows swing where they hit
        0x40 | 0x41 | 0x4c | 0x4d => {
            l.size = around.owner_size.map(Vec3::splat);
            let left = i64::from(around.dice % 4 + 3) - i64::from(now.age);
            if matches!((kind, now.state), (0x40 | 0x41, 2..=4))
                && let Ok(k) = usize::try_from(left)
                && let (Some(least), Some(more)) = (m.tables.swing.get(k), m.tables.swing.get(k + 8))
            {
                let roll =
                    (around.dice.wrapping_add(now.age).wrapping_mul(0x9E37_79B9) >> 16) as f32 / 65536.0;
                let by = (least + more * roll).to_radians();
                l.changes
                    .push((0, Change::Turn(2, if k % 2 == 0 { by } else { -by })));
            }
        }
        // PK Fire's pillar dies down
        0x43 if own(0) > 0.0 => {
            let end = own(1);
            l.size = all((end + now.timer.max(0.0) * (1.0 - end) / own(0)) * m.article.scale);
        }
        // PK Flash and Din's Fire grow while they are held, and what comes of them is as big
        0x44 | 0x6c => {
            let held = (0..LONGEST).filter_map(back).filter(|a| a.state == 0).count() as f32;
            let held = held + f32::from(u8::from(now.state > 0));
            l.size = all(grown(held.min(own(1)), own(2), own(3), own(1)));
        }
        0x4e | 0x6d => {
            if let Some(n) = around.before {
                l.size = all(grown((n as f32).min(own(0)), own(1), own(2), own(0)));
            }
        }
        // PK Thunder's trail: every other frame, along the way it went
        0x46..=0x49 => {
            if life() as u32 % 2 == 1 {
                l.hidden.extend(down(tree, 1));
            }
            if let Some([x, y]) = around.toward {
                let f = if now.facing < 0.0 { -1.0 } else { 1.0 };
                l.changes
                    .push((0, Change::TurnTo(0, -f * crate::trig::atan2(y * f, x * f))));
            }
        }
        // blasters: away, kicking after a shot, their grip folding out and in
        0x4a | 0x4b => {
            // (only as he puts it away does his script say)
            if matches!(now.state, 3 | 6) && around.vars.is_some_and(|v| v[1] != 1) {
                l.hidden.extend(down(tree, 1));
            }
            let parts: Vec<usize> = down(tree, 3)
                .map(|j| children(tree, j).collect())
                .unwrap_or_default();
            let part = |i: usize| parts.get(i).copied();
            let kick = around.fired.filter(|&n| (1..14).contains(&n)).unwrap_or(0) as usize;
            let t = &m.tables;
            let folded = match around.grip {
                Some((true, n)) => (n as usize + 1).min(4),
                Some((false, n)) => 3usize.saturating_sub(n as usize),
                None => 0,
            };
            let mut set = |i: usize, axis: usize, v: Option<&f32>, how: fn(usize, f32) -> Change| {
                if let (Some(j), Some(v)) = (part(i), v) {
                    l.changes.push((j, how(axis, *v)));
                }
            };
            set(0, 1, t.grip.get(folded), Change::MoveTo);
            set(1, 2, t.slide.get(kick), Change::MoveTo);
            set(2, 1, t.muzzle.get(kick), Change::Size);
            set(2, 2, t.muzzle.get(kick), Change::Size);
            set(3, 0, t.hammer.get(kick), Change::TurnTo);
        }
        // Sheik holds as many needles as she has
        0x50 => {
            if let (Some(n), Some(j)) = (around.needles, down(tree, 1)) {
                l.hidden.extend(children(tree, j).skip(n as usize));
                l.changes
                    .extend(around.owner_size.map(|s| (j, Change::SizeAll(s))));
            }
        }
        // Thunder runs into the ground
        0x51 | 0x52 if now.state == 2 && own(1) > 0.0 => {
            let fell = (0..LONGEST)
                .filter_map(back)
                .find(|a| a.vel[1] != 0.0)
                .map_or(0.0, |a| a.vel[1].abs());
            let left = 1.0 - fell * (now.age as f32 + 1.0) / own(1);
            l.changes.push((0, Change::Size(1, left.max(0.01))));
        }
        // Thunder Jolts hop from where they last touched something, away from it
        0x5a | 0x5c => {
            if let Some(n) = around.landed {
                l.clock = (n + 1) as f32;
            }
            if let Some([x, y]) = around.hop.filter(|h| *h != [0.0; 2]) {
                let start = Look {
                    clock: 1.0,
                    ..l.clone()
                };
                if let Some(ball) = m.joints(now.state, &start, Mat4::IDENTITY).get(JOLT) {
                    let plain = ball.w_axis.y.atan2(ball.w_axis.x);
                    l.changes
                        .push((0, Change::Turn(2, crate::trig::atan2(y, x) - plain)));
                }
            }
        }
        // Samus's bomb blinks faster near its end
        0x5d if now.state <= 2 && own(0) > 0.0 => {
            let faster = (own(1) - 1.0 - now.timer).max(0.0);
            l.clock = (own(0) - now.timer).max(0.0) + faster * (own(2) - 1.0);
        }
        // (as big as it is, thrown by Mewtwo's own throw)
        0x70 if now.state == 9 => {}
        // the charge shot and the Shadow Ball by their charge
        0x5e | 0x70 => {
            let charge = match (now.state, now.misc) {
                (s @ 1..=8, _) => f32::from(s - 1),
                (_, Some(b)) => f32::from(b[3].min(7)),
                _ => 0.0,
            };
            if let Some(j) = down(tree, 2) {
                l.changes
                    .push((j, Change::SizeAll(grown(charge, own(6), own(7), 7.0))));
                if kind == 0x70 && now.state == 0 {
                    l.changes
                        .push((j, Change::Mirror(-around.owner_size.unwrap_or(1.0))));
                } else if kind == 0x70 {
                    let [y, z] = jitter(now.age, count(8), charge / 7.0, around.dice);
                    l.changes.extend([
                        (j, Change::MoveTo(0, 0.0)),
                        (j, Change::MoveTo(1, y)),
                        (j, Change::MoveTo(2, z)),
                    ]);
                }
            }
        }
        SHY_GUY => shy_guy(m, &now, back, &mut l),
        // a turnip's face
        0x63 => {
            let face = now.misc.map_or(0, |b| b[1]);
            (l.play, l.clock) = (Play::Entry(0), f32::from(face));
        }
        // Ness's bat, until its own script puts it away
        0x65 => {
            let script = m.article.states.get(usize::from(now.state)).map(|s| &s.script);
            let away = script.is_some_and(|s| s.var(0, now.age as f32).unwrap_or(0) != 0);
            if away {
                l.hidden.extend(down(tree, 1));
            }
        }
        // Peach's parasol is open at once, Toad starts a little way in
        0x67 if now.state == 2 => l.clock += 16.0,
        0x68 if now.state == 1 => {
            l.clock += 10.0;
            if l.clock >= 60.0 {
                l.hidden.push(0);
            }
        }
        // Young Link's milk, when his script shows it
        0x7b => {
            if let Some(j) = down(tree, 1) {
                l.changes
                    .extend(around.owner_size.map(|s| (j, Change::SizeAll(s))));
                if around.vars.is_some_and(|v| v[1] != 1) {
                    l.hidden.push(j);
                }
            }
        }
        _ => {}
    }
    l
}

/// Items that point the way they fly: Kirby's cutter wave, lasers, boomerangs, arrows, PK Fire,
/// needles, missiles.
const TILTS: [u16; 10] = [0x32, 0x36, 0x37, 0x3c, 0x3d, 0x40, 0x41, 0x42, 0x4f, 0x5f];

/// How far an item is tipped from the way it faces to the way it flies (or last
/// flew, when it is stuck in something).
fn tilt(kind: u16, back: &dyn Fn(u32) -> Option<Seen>) -> f32 {
    if !TILTS.contains(&kind) {
        return 0.0;
    }
    let moving = |s: &Seen| s.vel[0].hypot(s.vel[1]) > 1e-3;
    let Some(s) = (0..LONGEST).map_while(back).find(moving) else {
        return 0.0;
    };
    if s.facing == 0.0 {
        return 0.0;
    }
    let f = s.facing.signum();
    let a = crate::trig::atan2(s.vel[1] * f, s.vel[0] * f);
    // (an arrow is let go tipped the same way whichever way it faces, `itLinkArrow_802A850C`;
    // its flight puts that right the frame after)
    let state = |n: u32| back(n).map(|s| s.state);
    let let_go = matches!(kind, 0x40 | 0x41) && state(0) == Some(1) && state(1) != Some(1);
    if let_go { a * f } else { a }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::scene::JObj;
    use crate::item::tests::one_joint_model;

    /// A model of joints with these parents and code attributes.
    fn model(parents: &[Option<usize>], own: &[f32]) -> ItemModel {
        let mut m = one_joint_model();
        m.article.scale = 1.0;
        m.article.turns = false;
        m.article.tree.joints = parents
            .iter()
            .enumerate()
            .map(|(index, &parent)| JObj {
                index,
                parent,
                ..JObj::default()
            })
            .collect();
        m.article.own = own.iter().map(|v| v.to_bits()).collect();
        m
    }

    /// An item that has been as `s` for `age + 1` frames, its timer running down to `s.timer`.
    fn since(s: Seen) -> impl Fn(u32) -> Option<Seen> {
        move |n| {
            Some(Seen {
                age: s.age.checked_sub(n)?,
                timer: s.timer + n as f32,
                ..s
            })
        }
    }

    fn flying(vel: [f32; 2], facing: f32, age: u32) -> Seen {
        Seen {
            vel,
            facing,
            age,
            timer: 100.0,
            ..Seen::default()
        }
    }

    const CHAIN: [Option<usize>; 4] = [None, Some(0), Some(1), Some(2)];

    #[test]
    fn the_judge_has_an_action_for_each_number() {
        assert_eq!((judge_number(355), judge_number(363)), (Some(1), Some(9)));
        assert_eq!((judge_number(364), judge_number(372)), (Some(1), Some(9)));
        assert_eq!((judge_number(354), judge_number(373)), (None, None));
    }

    #[test]
    fn copies_run_the_code_of_what_they_copy() {
        assert_eq!(original(0x36), 0x36);
        assert_eq!(original(0x88), 0x36);
        assert_eq!(original(0x90), 0x70);
        assert_eq!(original(0x81), 0x81);
        assert_eq!(original(0xD2), 0xD2);
    }

    #[test]
    fn what_has_burst_or_waits_is_hidden() {
        let m = model(&CHAIN, &[]);
        let hidden = |kind, state, age, timer| {
            let s = Seen {
                state,
                age,
                timer,
                ..Seen::default()
            };
            look(&m, kind, &since(s), &Around::default()).hidden == [0]
        };
        // Link's bomb in the hand and burst; Thunder waiting and falling
        assert!(!hidden(0x3a, 0, 5, 9.0) && hidden(0x3a, 5, 0, 9.0));
        assert!(hidden(0x51, 0, 3, 9.0) && !hidden(0x51, 1, 3, 9.0));
        // an arrow in the ground until its time is up; sausages blinking
        assert!(!hidden(0x40, 4, 5, 1.0) && hidden(0x40, 4, 5, 0.0));
        assert!(!hidden(0x7a, 1, 5, 2.0) && hidden(0x7a, 1, 5, 1.0));
        // Toad comes and goes
        assert!(stops_with_holder(0x54) && stops_with_holder(0x73) && !stops_with_holder(0x5f));
        assert!(hidden(0x68, 0, 6, 9.0) && !hidden(0x68, 0, 7, 9.0) && hidden(0x68, 0, 53, 9.0));
    }

    #[test]
    fn a_prop_stands_still_with_its_holder() {
        let m = model(&CHAIN, &[]);
        let s = Seen {
            age: 30,
            ..Seen::default()
        };
        let around = Around {
            stood: 12,
            ..Around::default()
        };
        assert_eq!(look(&m, 0x74, &since(s), &around).clock, 19.0);
        assert!(is_prop(0x74) && is_prop(0x7c) && !is_prop(0x7b) && !is_prop(0x36));
    }

    #[test]
    fn some_items_have_their_first_step_as_they_appear() {
        assert_eq!(steps_at_once(0x5e, false), 1);
        assert_eq!((steps_at_once(0x4c, true), steps_at_once(0x4c, false)), (2, 1));
        assert_eq!((steps_at_once(0x4e, true), steps_at_once(0x4e, false)), (2, 0));
        assert_eq!((steps_at_once(0x45, true), steps_at_once(0x36, true)), (1, 0));
    }

    #[test]
    fn a_shadow_ball_wavers_back_and_forth() {
        assert_eq!(jitter(0, 6.0, 1.0, 3), [0.0; 2]);
        // it stays near its way, moves on every frame, less when hardly charged
        let far = |c: f32| {
            let of = |a| jitter(a, 6.0, c, 3);
            (1..200).map(|a| of(a)[0].hypot(of(a)[1])).fold(0.0, f32::max)
        };
        assert!(far(1.0) > 2.0 && far(1.0) < 40.0, "{}", far(1.0));
        assert!((far(0.0) - far(1.0) / 2.0).abs() < 1e-3);
        assert_eq!(jitter(9, 6.0, 1.0, 3), jitter(9, 6.0, 1.0, 3));
        assert_ne!(jitter(9, 6.0, 1.0, 3), jitter(9, 6.0, 1.0, 4));
    }

    #[test]
    fn a_laser_grows_with_its_flight_and_again_when_it_turns_back() {
        let m = model(&CHAIN, &[0.0, 5.0]);
        let long =
            |back: &dyn Fn(u32) -> Option<Seen>| look(&m, 0x36, back, &Around::default()).size.unwrap().z;
        assert_eq!(long(&since(flying([4.5, 0.0], 1.0, 0))), 0.4);
        assert_eq!(long(&since(flying([4.5, 0.0], 1.0, 4))), 2.0);
        assert_eq!(long(&since(flying([4.5, 0.0], 1.0, 40))), 5.0);
        // reflected two frames ago
        let back = |n: u32| {
            let v = if n < 3 { -4.5 } else { 4.5 };
            (n <= 20).then(|| flying([v, 0.0], 1.0, 20 - n))
        };
        assert!((long(&back) - 1.2).abs() < 1e-5);
    }

    #[test]
    fn items_point_the_way_they_fly() {
        let up = |facing: f32| since(flying([facing, 1.0], facing, 3));
        assert!((tilt(0x36, &up(1.0)) - PI / 4.0).abs() < 1e-5);
        assert!((tilt(0x36, &up(-1.0)) + PI / 4.0).abs() < 1e-5);
        assert_eq!(tilt(0x63, &up(1.0)), 0.0);
        // stuck: as it last flew
        let stuck = |n: u32| {
            let v = if n < 5 { [0.0; 2] } else { [1.0, 1.0] };
            (n < 10).then(|| flying(v, 1.0, 9 - n))
        };
        assert!((tilt(0x40, &stuck) - PI / 4.0).abs() < 1e-5);
    }

    #[test]
    fn a_jolt_arcs_from_where_it_touched_down() {
        let mut m = model(&[None, Some(0), Some(1), Some(2), Some(3), Some(4), Some(5)], &[]);
        // the ball stands up from where the lightning starts
        for j in &mut m.article.tree.joints {
            j.scale = [1.0; 3];
        }
        m.article.tree.joints[JOLT].trans = [0.0, 3.0, 0.0];
        let look_at = |landed, hop| {
            let around = Around {
                landed,
                hop,
                ..Around::default()
            };
            // (a state without an animation)
            let s = Seen {
                state: 1,
                ..flying([1.0, 0.0], 1.0, 30)
            };
            look(&m, 0x5a, &since(s), &around)
        };
        let l = look_at(Some(4), Some([2.0, 0.0]));
        assert_eq!(l.clock, 5.0);
        let [(0, Change::Turn(2, by))] = l.changes[..] else {
            panic!("{:?}", l.changes)
        };
        assert!((by + PI / 2.0).abs() < 1e-5);
        // it hasn't gone anywhere yet
        assert!(look_at(Some(0), Some([0.0; 2])).changes.is_empty());
    }

    #[test]
    fn an_arrow_let_go_to_the_left_is_tipped_wrongly_for_a_frame() {
        let shot = |at: u32| {
            move |n: u32| {
                let state = u8::from(n <= at);
                (n < 10).then(|| Seen {
                    state,
                    ..flying([-1.0, 1.0], -1.0, 0)
                })
            }
        };
        let (first, next) = (tilt(0x40, &shot(0)), tilt(0x40, &shot(1)));
        assert!((next + PI / 4.0).abs() < 1e-5);
        assert_eq!(first, -next);
    }

    #[test]
    fn thrown_items_spin_and_falling_ones_take_the_games_speed() {
        let mut m = model(&CHAIN, &[]);
        m.article.spin.speed = 100.0;
        m.article.turns = true;
        m.falling_spin = 10.0;
        m.first_spin = 4.0;
        let turned = |kind, age, around: &Around| {
            spin(&m, kind, &since(flying([1.0, 0.0], 1.0, age)), around).to_degrees()
        };
        let none = Around::default();
        // it doesn't turn on the frame it is made
        assert!(turned(0x30, 0, &none).abs() < 1e-3);
        assert!((turned(0x30, 3, &none) - 30.0).abs() < 1e-2);
        let thrown = Around {
            thrown_spin: Some(7.0),
            ..none
        };
        assert!((turned(0x30, 0, &thrown) - 7.0).abs() < 1e-3);
        // Yoshi's egg keeps the spin it was thrown with
        let egg = since(Seen {
            state: 1,
            ..flying([1.0, 0.0], 1.0, 3)
        });
        assert!((spin(&m, 0x56, &egg, &thrown).to_degrees() - 28.0).abs() < 1e-2);
        // his bomb's stars: the one every item is made with, from their second frame
        assert!(turned(0x58, 0, &none).abs() < 1e-3);
        assert!((turned(0x58, 3, &none) - 12.0).abs() < 1e-2);
        // the other way when it flies against its facing
        let back = since(flying([-1.0, 0.0], 1.0, 3));
        assert!((spin(&m, 0x30, &back, &none).to_degrees() + 30.0).abs() < 1e-2);
    }

    #[test]
    fn a_bombs_fuse_burns_and_then_it_blinks() {
        let mut m = model(&CHAIN, &[]);
        m.article.own = vec![300, 0, 0, 100];
        let at = |timer: f32| {
            let s = Seen {
                timer,
                ..flying([0.0; 2], 1.0, 0)
            };
            look(&m, 0x3a, &since(s), &Around::default())
        };
        assert!(at(300.0).changes.contains(&(3, Change::Move(1, -0.0))));
        assert!(at(200.0).changes.contains(&(3, Change::Move(1, -1.4))));
        assert_eq!(at(200.0).play, Play::State);
        assert_eq!((at(99.0).play, at(99.0).clock), (Play::Entry(3), 0.0));
        assert_eq!(at(60.0).clock, 39.0);
    }

    #[test]
    fn charges_turnips_and_pills_look_as_recorded() {
        let m = model(&CHAIN, &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 8.0]);
        let seen = |state, misc| Seen {
            state,
            misc: Some(misc),
            ..flying([0.0; 2], 1.0, 0)
        };
        let of = |kind, s| look(&m, kind, &since(s), &Around::default());
        // held at charge 3, and let go with charge 7
        assert!(
            of(0x5e, seen(4, [0; 4]))
                .changes
                .contains(&(2, Change::SizeAll(4.0)))
        );
        assert!(
            of(0x5e, seen(9, [0, 0, 0, 7]))
                .changes
                .contains(&(2, Change::SizeAll(8.0)))
        );
        let face = of(0x63, seen(0, [0, 6, 0, 0]));
        assert_eq!((face.play, face.clock), (Play::Entry(0), 6.0));
        let pill = look(
            &m,
            0x31,
            &since(seen(0, [0; 4])),
            &Around {
                dice: 11,
                ..Around::default()
            },
        );
        assert_eq!((pill.play, pill.clock), (Play::Entry(0), 2.0));
    }

    #[test]
    fn a_trail_shows_every_other_frame() {
        let m = model(&CHAIN, &[]);
        let hidden = |age| {
            !look(&m, 0x46, &since(flying([0.0; 2], 1.0, age)), &Around::default())
                .hidden
                .is_empty()
        };
        assert_eq!([0, 1, 2, 3].map(hidden), [false, true, false, true]);
    }

    #[test]
    fn a_blasters_parts_move_as_its_holder_shoots() {
        let mut m = model(
            &[
                None,
                Some(0),
                Some(1),
                Some(2),
                Some(3),
                Some(3),
                Some(3),
                Some(3),
            ],
            &[],
        );
        m.tables = Tables {
            slide: (0..14).map(|k| k as f32).collect(),
            muzzle: vec![1.0; 14],
            hammer: vec![0.5; 14],
            grip: vec![0.0, 1.0, 2.0, 3.0, 4.0],
            swing: Vec::new(),
        };
        let shot = |fired, grip| {
            let around = Around {
                fired,
                grip,
                ..Around::default()
            };
            look(&m, 0x4a, &since(flying([0.0; 2], 1.0, 0)), &around).changes
        };
        assert!(shot(Some(5), None).contains(&(5, Change::MoveTo(2, 5.0))));
        assert!(shot(Some(40), None).contains(&(5, Change::MoveTo(2, 0.0))));
        assert!(shot(None, Some((true, 1))).contains(&(4, Change::MoveTo(1, 2.0))));
        assert!(shot(None, Some((true, 90))).contains(&(4, Change::MoveTo(1, 4.0))));
        assert!(shot(None, Some((false, 1))).contains(&(4, Change::MoveTo(1, 2.0))));
        assert!(shot(None, Some((false, 9))).contains(&(4, Change::MoveTo(1, 0.0))));
    }

    #[test]
    fn what_a_fighter_holds_is_as_big_as_they_are() {
        // three needles under the first joint
        let m = model(&[None, Some(0), Some(1), Some(1), Some(1)], &[]);
        let around = Around {
            needles: Some(2),
            owner_size: Some(1.2),
            ..Around::default()
        };
        let of = |kind| look(&m, kind, &since(flying([0.0; 2], 1.0, 0)), &around);
        assert_eq!(of(0x4c).size, Some(Vec3::splat(1.2)));
        assert_eq!(of(0x50).hidden, [4]);
        assert!(of(0x50).changes.contains(&(1, Change::SizeAll(1.2))));
        assert!(of(0x7b).changes.contains(&(1, Change::SizeAll(1.2))));
        assert!(of(0x7b).hidden.is_empty());
    }

    #[test]
    fn short_files_dont_panic() {
        let m = model(&[None], &[]);
        for kind in 0..=0xffu16 {
            for state in 0..12 {
                let s = Seen {
                    state,
                    ..flying([1.0, 1.0], 1.0, 30)
                };
                look(&m, kind, &since(s), &Around::default());
            }
        }
        assert_eq!(Tables::from_dol(&[]), Tables::default());
    }

    #[test]
    fn a_shy_guys_animation_starts_over_at_its_end_and_at_the_ground() {
        // up one a frame, four frames long
        let at = |speeds: &[f32], pace| bobbing(speeds.iter().map(|&v| Some(v)), 4.0, pace, &|f| f);
        assert_eq!(at(&[9.0], 1.0), 0.0);
        assert_eq!(at(&[9.0, 1.0, 1.0, 1.0], 1.0), 3.0);
        assert_eq!(at(&[9.0, 1.0, 1.0, 1.0, 1.0, 1.0], 1.0), 1.0);
        // a frame's speed isn't the animation's: he bumped into something
        assert_eq!(at(&[9.0, 1.0, 1.0, -7.0, 1.0], 1.0), 1.0);
        // hurrying, from the second step
        assert_eq!(at(&[9.0, 1.0, 2.0], 2.0), 3.0);
    }

    #[test]
    fn a_shy_guy_turns_over_and_tumbles_once_the_hit_lets_go() {
        let m = model(&[None, Some(0)], &[]);
        let turn = |l: &Look| {
            l.changes.iter().find_map(|c| match c {
                (0, Change::TurnTo(1, v)) => Some(*v),
                _ => None,
            })
        };
        let near = |l: &Look| -> f32 {
            let z = l.changes.iter().map(|c| match c {
                (0, Change::Move(2, v) | Change::MoveTo(2, v)) => *v,
                _ => 0.0,
            });
            z.sum()
        };
        // facing left since 10 frames, right before
        let flying = |n: u32| {
            (n <= 50).then(|| Seen {
                state: 1,
                age: 50 - n,
                facing: if n < 10 { -1.0 } else { 1.0 },
                ..Seen::default()
            })
        };
        let l = look(&m, SHY_GUY, &flying, &Around::default());
        assert!((turn(&l).unwrap() - 9.0 * PI / 20.0).abs() < 1e-5);
        assert_eq!(near(&l), 2.0);
        // hit 10 frames ago, held for 7 of them
        let hit = |n: u32| {
            (n <= 10).then(|| Seen {
                state: 2,
                age: 10 - n.min(10),
                facing: 1.0,
                vel: [1.0, if n >= 3 { 2.0 } else { 1.0 - n as f32 * 0.1 }],
                ..Seen::default()
            })
        };
        let l = look(&m, SHY_GUY, &hit, &Around::default());
        assert_eq!(near(&l), 2.0 + 3.0 * 1.5);
    }
}
