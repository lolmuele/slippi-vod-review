//! DI on every hit with knockback.
//!
//! - **The hit**: the defender's percent goes up and the last hitter is an opponent. Its launch is
//!   the knockback velocity on the first frame without hitlag (within 40 frames); hits slower than
//!   [`MIN_SPEED`] (a flinch, a crouch cancel) aren't counted.
//! - **The stick** is read on the last frame of hitlag (on the hit frame for a throw, which has
//!   none). Melee turns the launch by up to [`DI_DEGREES`] times the stick's part perpendicular to
//!   the launch without DI (a stick within [`DEADZONE`] does nothing). So the launch without DI is
//!   estimated by solving launch = base + turn(base) for the base angle.
//! - **DI**: `none` when the stick is neutral or its perpendicular part is under [`PARALLEL`];
//!   `survival` when the launch is upwards, at least [`STRONG`] units per frame, and the DI turned
//!   it towards the far top corner of the blast zones on its side (the 45° diagonal on other
//!   stages); otherwise `in` when it turned the launch towards the middle of the stage, `out` when
//!   away. `away` says whether it turned the launch away from the
//!   attacker (combo DI).
//! - **Outcome**: `died` if the defender lost the stock before being hit again or safe again
//!   (standing, on the ledge), `combo` if the same attacker hit them again in the same
//!   conversion, else `escaped`.
//! - **Could have helped**: `stock` when they died and, with the knockback alone carrying them
//!   (decaying by [`KNOCKBACK_DECAY`] per frame, no gravity), the launch as held goes past a blast
//!   zone but the best of the DI angles wouldn't; `combo` when they were comboed and hadn't DI'd
//!   away from the attacker. Then `mistake` is `mechanical` with a neutral stick, else `knowledge`.
//!   These are plausibility checks, not a simulation of Melee's physics.

use super::HitDi;
use crate::events::Ctx;
use crate::stats::Stats;
use crate::stats::state::is_dead;
use svr_core::melee;

/// Launch speeds (units per frame) below this aren't counted as knockback.
pub const MIN_SPEED: f32 = 0.5;
/// Stick distance from the centre below which DI does nothing.
pub const DEADZONE: f32 = 0.2875;
/// The most DI turns a launch, in degrees, at a full perpendicular hold.
pub const DI_DEGREES: f32 = 18.0;
/// Perpendicular stick below this is no DI.
pub const PARALLEL: f32 = 0.25;
/// A launch at least this fast (units per frame) can kill: survival DI matters.
pub const STRONG: f32 = 3.0;
/// How much the knockback speed drops each frame.
pub const KNOCKBACK_DECAY: f32 = 0.051;

/// Hitlag frames looked through for the launch.
const MAX_HITLAG: usize = 40;
/// Frames after a hit looked at for the death.
const DEATH_WITHIN: usize = 400;

/// A stage's blast zones.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlastZones {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
}

/// The blast zones of a legal stage (Slippi stage ids), `None` for any other.
pub fn blast_zones(stage: u16) -> Option<BlastZones> {
    let (left, right, top, bottom) = match stage {
        2 => (-198.75, 198.75, 202.5, -146.25), // Fountain of Dreams
        3 => (-230.0, 230.0, 180.0, -111.0),    // Pokémon Stadium
        8 => (-175.7, 173.6, 168.0, -91.0),     // Yoshi's Story
        28 => (-255.0, 255.0, 250.0, -123.0),   // Dream Land
        31 => (-224.0, 224.0, 200.0, -108.8),   // Battlefield
        32 => (-246.0, 246.0, 188.0, -140.0),   // Final Destination
        _ => return None,
    };
    Some(BlastZones {
        left,
        right,
        top,
        bottom,
    })
}

impl BlastZones {
    /// How far past the nearest blast zone a launch from `(x, y)` at `speed` and `angle` (degrees)
    /// ends with the knockback alone; negative: inside by that much.
    pub fn overshoot(&self, x: f32, y: f32, speed: f32, angle: f32) -> f32 {
        let d = speed * speed / (2.0 * KNOCKBACK_DECAY);
        let (s, c) = angle.to_radians().sin_cos();
        let (ex, ey) = (x + c * d, y + s * d);
        (ex - self.right)
            .max(self.left - ex)
            .max(ey - self.top)
            .max(self.bottom - ey)
    }
}

fn angle_of(v: [f32; 2]) -> f32 {
    v[1].atan2(v[0]).to_degrees()
}

fn unit(angle: f32) -> [f32; 2] {
    let (s, c) = angle.to_radians().sin_cos();
    [c, s]
}

/// Smallest difference between two angles in degrees.
fn diff(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

pub(super) fn hits(cx: &Ctx, stats: &Stats) -> Vec<HitDi> {
    let mut out = Vec::new();
    for d in cx.ports() {
        for i in 1..cx.len() {
            let Some((a, _)) = cx.hit_by(i, d) else { continue };
            if let Some(h) = hit(cx, stats, a, d, i) {
                out.push(h);
            }
        }
    }
    out.sort_by_key(|h| (h.frame, h.defender));
    out
}

fn hit(cx: &Ctx, stats: &Stats, a: u8, d: u8, i: usize) -> Option<HitDi> {
    let post = cx.post(i, d)?;
    // Replays before 3.8 don't have it: the launch, and so the stick that counts, can't be told.
    post.hitlag?;
    // The first frame without hitlag: the launch.
    let k = (i..(i + MAX_HITLAG).min(cx.len()))
        .find(|&j| cx.post(j, d).is_some_and(|q| q.hitlag.unwrap_or(0.0) <= 0.0))?;
    let launch = cx.post(k, d)?;
    let kb = launch.knockback?;
    let speed = kb[0].hypot(kb[1]);
    if speed < MIN_SPEED {
        return None;
    }
    let read = if k > i { k - 1 } else { i };
    let stick = cx.game.frames.get(read)?.player(d)?.pre.joystick;
    let angle = angle_of(kb);
    let l = unit(angle);
    // The turn is measured against the launch without DI: solve for it (a few rounds converge).
    // Positive perpendicular part: the stick turns the launch counter-clockwise.
    let held = stick[0].hypot(stick[1]) >= DEADZONE;
    let mut base_angle = angle;
    let mut perp = 0.0;
    if held {
        for _ in 0..4 {
            let b = unit(base_angle);
            perp = b[0] * stick[1] - b[1] * stick[0];
            base_angle = angle - DI_DEGREES * perp;
        }
    }
    let b = unit(base_angle);
    let strong = speed >= STRONG;
    let zones = blast_zones(cx.game.stage);
    let di = if perp.abs() < PARALLEL {
        "none"
    } else {
        // Survival DI aims at the far top corner of the blast zones on the launch's side.
        let corner = match zones {
            Some(z) => angle_of([
                if l[0] >= 0.0 { z.right } else { z.left } - launch.x,
                z.top - launch.y,
            ]),
            None if l[0] >= 0.0 => 45.0,
            None => 135.0,
        };
        if strong && l[1] > 0.0 && diff(angle, corner) < diff(base_angle, corner) {
            "survival"
        } else {
            let middle = if launch.x.abs() > 5.0 {
                -launch.x.signum()
            } else {
                -l[0].signum()
            };
            if (l[0] - b[0]) * middle > 0.0 { "in" } else { "out" }
        }
    };
    let attacker = cx.post(i, a);
    let away = attacker.is_some_and(|q| {
        let (ax, ay) = (post.x - q.x, post.y - q.y);
        l[0] * ax + l[1] * ay > b[0] * ax + b[1] * ay
    }) && di != "none";

    let outcome = outcome(cx, stats, a, d, i, k);
    let could = match outcome {
        "died" if di != "survival" => zones
            .filter(|z| {
                let held = z.overshoot(launch.x, launch.y, speed, angle);
                let best = (-4..=4)
                    .map(|t| {
                        z.overshoot(
                            launch.x,
                            launch.y,
                            speed,
                            base_angle + DI_DEGREES * t as f32 / 4.0,
                        )
                    })
                    .fold(f32::INFINITY, f32::min);
                held > 0.0 && best < 0.0
            })
            .map(|_| "stock"),
        "combo" if !away => Some("combo"),
        _ => None,
    };
    // Holding the stick the wrong way (or along the launch) is a knowledge mistake; not holding it
    // at all is a mechanical one.
    let mistake = could.map(|_| if held { "knowledge" } else { "mechanical" });
    let attacker_move = stats
        .conversions
        .iter()
        .flat_map(|c| &c.combo.moves)
        .find(|m| m.frame == cx.frame(i) && m.player_index == a)
        .map(|m| m.move_id)
        .or_else(|| cx.post(i, a).map(|q| q.last_attack_landed))
        .unwrap_or(0);
    Some(HitDi {
        frame: cx.frame(i),
        attacker: a,
        defender: d,
        move_name: melee::move_name(attacker_move).to_string(),
        percent: post.percent,
        di_frame: cx.frame(read),
        stick,
        knockback: kb,
        speed,
        angle,
        base_angle,
        di: di.to_string(),
        away,
        strong,
        outcome: outcome.to_string(),
        could_have_helped: could.map(str::to_string),
        mistake: mistake.map(str::to_string),
    })
}

/// What happened after the hit at `i` (launch at `k`).
fn outcome(cx: &Ctx, stats: &Stats, a: u8, d: u8, i: usize, k: usize) -> &'static str {
    let f = cx.frame(i);
    let next_in_combo = stats.conversions.iter().any(|c| {
        c.combo.player_index == d
            && c.combo.last_hit_by == a
            && c.combo.moves.iter().any(|m| m.frame == f)
            && c.combo.moves.iter().any(|m| m.frame > f)
    });
    for j in k + 1..(k + DEATH_WITHIN).min(cx.len()) {
        let Some(q) = cx.post(j, d) else { break };
        if is_dead(q.state) {
            return "died";
        }
        if cx.hit_by(j, d).is_some() || cx.safe(q) {
            break;
        }
    }
    if next_in_combo { "combo" } else { "escaped" }
}
