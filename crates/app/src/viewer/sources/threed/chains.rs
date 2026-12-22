//! The links of the chains fighters hold ([`svr_render3d::chain`]) on each frame of the replay.
//! They depend on the frames before, back to the one the chain came out on; those worked out are
//! kept.

use super::super::twod::frames::{GameFrames, ItemState};
use super::effects::Joints;
use super::items::{MAX_LIFE, then};
use glam::{Mat4, Vec3};
use std::sync::Mutex;
use svr_core::Frame;
use svr_render3d::chain::{self, Chain, Ground, Kind, Now};
use svr_render3d::held;
use svr_render3d::item::ItemModel;
use svr_render3d::look::Look;

/// Ness's joint the yo-yo is on.
const YOYO_JOINT: u8 = 61;
/// His up smash with it, charged and let go; the same of his down smash.
const UP_SMASH: std::ops::RangeInclusive<u16> = 342..=344;
const CHARGES: [u16; 2] = [343, 346];
const RELEASES: [u16; 2] = [344, 347];
/// Sheik holding her chain out.
const HELD_OUT: [u16; 2] = [350, 353];
/// Nana on the rope.
const ON_THE_ROPE: std::ops::RangeInclusive<u16> = 361..=366;
/// The Links' and Samus's grabs in the air, which reach farther.
const REACHING: [(&str, u16); 3] = [("Ss", 357), ("Lk", 360), ("Cl", 360)];

/// The chain a fighter had last: which item, and how it was on each frame from its first on.
#[derive(Default)]
pub struct Last(Mutex<(u32, Vec<Option<Run>>)>);

/// A chain and what goes with it.
#[derive(Clone)]
struct Run {
    chain: Chain,
    /// The state whose rules moved it last.
    ran: u8,
    /// How far the yo-yo has turned, and how fast it does.
    turned: f32,
    spin: f32,
    /// Frames its fighter has been in the action it is in.
    acting: u32,
    /// Where the yo-yo was when it was let go, on its way back onto the joint.
    end: Option<Vec3>,
    now: Now,
}

/// A chain on one frame.
pub struct Shown {
    /// Its links: which of the item's models, how they look, where they are.
    pub links: Vec<(u8, Look, Mat4)>,
    /// How much of it is out.
    pub share: f32,
    /// Where its far end is.
    pub end: Vec3,
}

/// The chain `it` on `frame`, held by the fighter of `holder`; `other` is the one at the end of
/// the Ice Climbers' rope. `None` when it isn't a chain or can't be worked out.
pub(super) fn of(
    model: &ItemModel,
    ground: &Ground,
    game: &GameFrames,
    it: &ItemState,
    frame: Frame,
    holder: &Joints,
    other: Option<&Joints>,
) -> Option<Shown> {
    let kind = chain::of(it.kind)?;
    let there = |n: &i32| then(game, it, frame - n).is_some();
    let born = frame - (1..MAX_LIFE).take_while(there).last().unwrap_or(0);
    let mut last = holder.fighter.chain.0.lock().unwrap_or_else(|e| e.into_inner());
    let i = usize::try_from(frame - born).ok()?;
    let (id, runs) = &mut *last;
    if *id != it.spawn_id {
        (*id, *runs) = (it.spawn_id, Vec::new());
    }
    while runs.len() <= i {
        let n = born + runs.len() as Frame;
        let before = runs.last().cloned().flatten();
        runs.push(step(kind, model, ground, game, it, n, holder, other, before));
    }
    let run = runs.get(i)?.as_ref()?;
    let clock = (frame - born) as f32;
    let looks = |k: u8| match (kind, k) {
        (Kind::Yoyo, 1) => {
            // (a blurred picture while it spins)
            chain::look(if run.spin > 0.0 { 1.0 } else { 0.0 }, Some(run.turned))
        }
        _ => chain::look(clock, None),
    };
    Some(Shown {
        links: run
            .chain
            .drawn(it.state, &run.now)
            .into_iter()
            .map(|(k, at)| (k, looks(k), at))
            .collect(),
        share: run.chain.share_out(),
        end: run.chain.end(),
    })
}

/// The chain on frame `n`, from how it was the frame before.
#[allow(clippy::too_many_arguments)]
fn step(
    kind: Kind,
    model: &ItemModel,
    ground: &Ground,
    game: &GameFrames,
    it: &ItemState,
    n: Frame,
    holder: &Joints,
    other: Option<&Joints>,
    before: Option<Run>,
) -> Option<Run> {
    let here = then(game, it, n)?;
    let s = holder.state(n)?;
    let a = &holder.fighter.assets;
    let grip = held::held(it.kind, here.state)?.grip;
    // (not drawn: it waits)
    let Some(hand) = holder.joint(n, a.grip_joint(grip)) else {
        return before;
    };
    let was = holder.state(n - 1);
    let same = was.is_some_and(|b| b.state == s.state);
    let stopped = same && was.is_some_and(|b| b.hitlag > 1.0);
    let started = before.is_none();
    let mut run = match before {
        Some(r) => r,
        None => Run {
            chain: Chain::new(
                kind,
                &model.article.own,
                REACHING.contains(&(a.code.as_str(), s.state)),
                1.0,
            )?,
            ran: 0,
            turned: 0.0,
            spin: 0.0,
            acting: 0,
            end: None,
            now: Now::default(),
        },
    };
    run.acting = match (same, stopped) {
        (true, true) => run.acting,
        (true, false) => run.acting + 1,
        _ => 0,
    };
    let from = if started {
        0
    } else {
        then(game, it, n - 1).map_or(0, |b| b.state)
    };
    let ran = kind.ran(from, here.state);
    let end = match kind {
        Kind::Yoyo => {
            let on = holder.joint(n, a.script_bone(YOYO_JOINT, false));
            let on = on.map(|m| m.w_axis.truncate());
            if CHARGES.contains(&s.state) {
                run.end = None;
                None
            } else if RELEASES.contains(&s.state) && run.acting < 10 {
                // it gets back onto the joint bit by bit
                let by = if UP_SMASH.contains(&s.state) { 0.1 } else { 0.2 };
                let from = run.end.unwrap_or(run.chain.end());
                let at = on.map(|on| from.lerp(on, (by * run.acting as f32).min(1.0)));
                run.end = at;
                at
            } else {
                on
            }
        }
        Kind::Rope => other.and_then(|o| {
            o.state(n).filter(|t| ON_THE_ROPE.contains(&t.state))?;
            let joint = o.fighter.assets.script_bone(held::ROPE, false);
            Some(o.joint(n, joint)?.w_axis.truncate())
        }),
        _ => None,
    };
    let own = |at: usize| model.article.own.get(at / 4).copied().unwrap_or(0);
    let most = match kind {
        Kind::Yoyo => own(if UP_SMASH.contains(&s.state) { 0x04 } else { 0x08 }),
        Kind::Rope => own(0x04),
        _ => 0,
    };
    let moved = was
        .zip(holder.state(n - 2))
        .map_or(0.0, |(b, bb)| (b.x - bb.x).clamp(-20.0, 20.0));
    run.now = Now {
        state: ran,
        starts: ran != run.ran,
        stopped,
        hand,
        facing: s.facing,
        moved,
        airborne: s.airborne,
        stick: s.stick,
        felt: HELD_OUT.contains(&s.state),
        end,
        most: most.min(64) as usize,
        dice: it.spawn_id.wrapping_mul(0x9E37_79B9) ^ n.unsigned_abs(),
    };
    run.ran = ran;
    run.chain.step(&run.now, ground);
    if kind == Kind::Yoyo && !stopped {
        spin(&mut run, holder, game.first, n, s.state, &|at| {
            f32::from_bits(own(at))
        });
    }
    Some(run)
}

/// Turn the yo-yo: its speed is set by the smashes' scripts, falls while they are charged, and is
/// set again when they are let go.
fn spin(run: &mut Run, holder: &Joints, first: Frame, n: Frame, state: u16, own: &dyn Fn(usize) -> f32) {
    let (steady, slowest, fastest) = (own(0x18), own(0x1c), own(0x20));
    if CHARGES.contains(&state) {
        run.spin = fastest - (fastest - slowest) * (run.acting as f32 / 60.0).min(1.0);
    } else if RELEASES.contains(&state) && run.acting == 0 {
        run.spin = steady;
    } else if let Ok(i) = usize::try_from(n - first)
        && let Some((_, v)) = holder.fighter.cues.var(1, i..=i)
    {
        match v {
            1 => run.spin = steady,
            2 => run.spin = 0.0,
            _ => {}
        }
    }
    if run.spin.is_finite() {
        run.turned += run.spin;
    }
}
