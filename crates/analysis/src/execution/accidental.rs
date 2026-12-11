//! `accidental`: actions that most likely weren't meant. Every one is a miss (`success: false`);
//! none is confident, because the intent is read from the situation.
//!
//! - **`roll` / `spot-dodge`**: a roll or spot dodge that starts at most [`SHIELD_FRAMES`] frames
//!   after a new L/R press, where the player had been walking, dashing, turning or running for at
//!   least [`MOVING_FRAMES`] frames up to the press (a flick from standing straight into a roll is
//!   a deliberate roll input) and the stick was still tilted the way of the roll
//!   (sideways at least [`TILTED`]; down for a spot dodge) on the press frame: shielding out of
//!   movement with the stick still held gives a roll instead of a shield. A stick flicked after
//!   the press (a deliberate roll out of shield) doesn't count. `frame` is the roll's first frame,
//!   `input_frame` the press.
//! - **`self-destruct`**: a self-destruct (5.1's `self-destruct` event: dying without being hit
//!   since last standing on the stage or holding the ledge) whose last committing action was an
//!   air dodge or a character's special move started offstage, with no jump, fall or aerial after
//!   it: the move took them to their death. `frame` is the move's first frame, `frame_end` the death.
//!   `data.move`: `air dodge` or `special` (with `data.state`, the special's action state id).
//! - **`ledge-snap`**: in the same self-destructs, the player was helpless (special fall) within
//!   the ledge-catch area ([`SNAP_X`] units either side of the ledge, from [`SNAP_BELOW`] below to
//!   [`SNAP_ABOVE`] above the stage's surface) and never caught the ledge. `data.facingAway`: they
//!   faced away from the stage there (Melee's ledge snap needs them to face it). `frame` is the
//!   first such frame.
//!
//! The self-destruct parts need a legal stage (for "offstage" and the ledges).

use super::input::{self, View};
use super::{ACCIDENTAL, Attempt, Draft, name};
use crate::events::{self, Edges, edges, states};
use crate::stats::state::{ROLL_BACKWARD, ROLL_FORWARD, SPOT_DODGE};
use crate::stats::{self, Game};
use svr_core::settings::EventThresholds;

/// Frames from the shield press to the roll, and of movement before the press.
pub const SHIELD_FRAMES: usize = 3;
/// Frames of movement before the shield press that make a roll accidental.
pub const MOVING_FRAMES: usize = 6;
/// Stick tilt that counts as still held on the shield press.
pub const TILTED: f32 = 0.3;
/// Ledge-catch area: units either side of the ledge.
pub const SNAP_X: f32 = 12.0;
/// Ledge-catch area: units below the stage's surface.
pub const SNAP_BELOW: f32 = 25.0;
/// Ledge-catch area: units above the stage's surface.
pub const SNAP_ABOVE: f32 = 5.0;

/// Walking, turning, dashing or running.
fn moving(s: u16) -> bool {
    (0x0f..=0x17).contains(&s)
}

fn special_fall(s: u16) -> bool {
    (states::SPECIAL_FALL_FIRST..=states::SPECIAL_FALL_LAST).contains(&s)
}

/// Actionable in the air (jumping, falling, an aerial): the player could still have done something.
fn free_in_air(s: u16) -> bool {
    (0x19..=0x22).contains(&s) || (0x41..=0x45).contains(&s)
}

pub(super) fn check(game: &Game, out: &mut Vec<Attempt>) {
    for p in &game.players {
        rolls(&View::new(game, p.index), out);
    }
    let Some(stage) = edges(game.stage) else {
        return;
    };
    let sds: Vec<_> = events::detect(game, &stats::compute(game), &EventThresholds::default())
        .into_iter()
        .filter(|e| e.kind == "self-destruct")
        .collect();
    let Some(first) = game.frames.first().map(|f| f.frame) else {
        return;
    };
    let index = |f: svr_core::Frame| usize::try_from(i64::from(f) - i64::from(first)).ok();
    for e in sds {
        let (Some(port), Some(s), Some(d)) =
            (e.actor_port, index(e.frame_start), e.frame_end.and_then(index))
        else {
            continue;
        };
        let v = View::new(game, port);
        out.extend(self_destruct(&v, &stage, s, d).map(Into::into));
        out.extend(ledge_snap(&v, &stage, s, d).map(Into::into));
    }
}

fn rolls(v: &View, out: &mut Vec<Attempt>) {
    for i in 1..v.len() {
        let Some(state) = v.state(i) else { continue };
        let what = match state {
            ROLL_FORWARD | ROLL_BACKWARD => "roll",
            SPOT_DODGE => "spot-dodge",
            _ => continue,
        };
        if !v.starts(i, state) {
            continue;
        }
        let Some(press) = v.last_press(i.saturating_sub(SHIELD_FRAMES).max(1), i, input::trigger) else {
            continue;
        };
        // The last moving frame before the press, then how long the movement lasted.
        let Some(last) = (press.saturating_sub(SHIELD_FRAMES)..press)
            .rev()
            .find(|&k| v.state(k).is_some_and(moving))
        else {
            continue;
        };
        let first = (0..=last)
            .rev()
            .take_while(|&k| v.state(k).is_some_and(moving))
            .last()
            .unwrap_or(last);
        if last + 1 - first < MOVING_FRAMES {
            continue;
        }
        let tilted = v.pre(press).is_some_and(|p| {
            if what == "roll" {
                p.joystick[0].abs() >= TILTED
            } else {
                p.joystick[1] <= -TILTED
            }
        });
        if !tilted {
            continue;
        }
        let who = name(v.game, v.port);
        let verb = if what == "roll" { "rolled" } else { "spot-dodged" };
        let mut n = Draft::new(
            ACCIDENTAL,
            v,
            i,
            format!("{who} {verb} right after pressing shield out of a dash or run: likely meant to shield"),
        );
        n.miss = Some(what);
        n.off_by = None;
        n.confident = false;
        n.input_frame = Some(v.frame(press));
        n.data = serde_json::json!({});
        out.push(n.into());
    }
}

fn self_destruct(v: &View, stage: &Edges, s: usize, d: usize) -> Option<Draft> {
    // The last air dodge or special move started in the span.
    let k = (s..d).rev().find(|&k| {
        v.state(k)
            .is_some_and(|st| st == states::AIR_DODGE || st >= states::FIRST_CHARACTER_STATE)
            && (k == 0 || v.state(k - 1) != v.state(k))
    })?;
    let post = v.post(k)?;
    if !stage.offstage(post.x, post.y) || (k..d).any(|j| v.state(j).is_some_and(free_in_air)) {
        return None;
    }
    let who = name(v.game, v.port);
    let (what, data) = if post.state == states::AIR_DODGE {
        ("air dodge", serde_json::json!({ "move": "air dodge" }))
    } else {
        (
            "special move",
            serde_json::json!({ "move": "special", "state": post.state }),
        )
    };
    let mut n = Draft::new(
        ACCIDENTAL,
        v,
        k,
        format!("{who} self-destructed after an {what} offstage"),
    );
    if what == "special move" {
        n.text = format!("{who} self-destructed after a special move offstage");
    }
    n.miss = Some("self-destruct");
    n.off_by = None;
    n.confident = false;
    n.frame_end = Some(v.frame(d));
    n.data = data;
    Some(n)
}

fn ledge_snap(v: &View, stage: &Edges, s: usize, d: usize) -> Option<Draft> {
    if (s..=d).any(|k| v.state(k).is_some_and(states::on_ledge)) {
        return None;
    }
    let k = (s..d).find(|&k| {
        v.post(k).is_some_and(|p| {
            special_fall(p.state)
                && (p.x.abs() - stage.half).abs() <= SNAP_X
                && p.y <= stage.y + SNAP_ABOVE
                && p.y >= stage.y - SNAP_BELOW
        })
    })?;
    let post = v.post(k)?;
    let facing_away = post.direction * post.x > 0.0;
    let who = name(v.game, v.port);
    let mut n = Draft::new(
        ACCIDENTAL,
        v,
        k,
        if facing_away {
            format!("{who} passed the ledge while helpless, facing away from it, and fell")
        } else {
            format!("{who} passed the ledge while helpless without catching it, and fell")
        },
    );
    n.miss = Some("ledge-snap");
    n.off_by = None;
    n.confident = false;
    n.frame_end = Some(v.frame(d));
    n.data = serde_json::json!({ "facingAway": facing_away });
    Some(n)
}
