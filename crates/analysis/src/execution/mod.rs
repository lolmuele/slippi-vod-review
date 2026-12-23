//! Execution checks (plan step 9.1): every attempt at a technique, per player, with whether it
//! worked and, when it didn't, how far it was from working, in frames.
//!
//! Each check is its own module, and its doc comment says exactly what counts as an attempt, a
//! success and a miss. [`CHECKS`] lists them for the UI. Frames are Slippi frame indexes; ports are
//! port indexes (0 = P1). The checks read the same [`Game`] as the stats and the events, so a 9.2
//! verdict can point at the same frames.
//!
//! ```no_run
//! let replay = svr_replay::read_frames(std::path::Path::new("game.slp"))?;
//! let attempts = svr_analysis::execution::analyze_replay(&replay);
//! for rate in svr_analysis::execution::rates(&attempts) {
//!     println!("P{} {}: {}/{}", rate.port + 1, rate.check, rate.successes, rate.attempts);
//! }
//! # Ok::<(), svr_replay::ReadError>(())
//! ```
//!
//! **Timing.** "Frames" between an input and its effect are the frames on which the player's own
//! game logic ran: frames frozen in hitlag (the action state's frame counter doesn't move) don't
//! count, because the game's input timers don't run then either. Checked on the fixtures: an
//! L-cancel pressed 6 frames before landing with 6 more frozen in hitlag in between still works.
//! See [`input`] for what counts as a press.
//!
//! **Intent.** Most checks see the attempt in the action states (a jumpsquat, a dash, a drop from
//! the ledge). Where the attempt is only a likely reading of the inputs (a full hop by one frame, a
//! roll right after a shield press), [`Attempt::confident`] is `false`: a coach should look.

mod accidental;
mod dash_back;
mod edge_cancel;
mod hop;
pub mod input;
mod jc_grab;
mod l_cancel;
mod ledgedash;
mod shield_drop;
mod tech;
#[cfg(test)]
mod tests;
mod wavedash;

pub(crate) use edge_cancel::aerial as landing_aerial;

use crate::stats::{Game, Post, Pre};
use input::View;
use serde::{Deserialize, Serialize};
use svr_core::{Frame, melee};

/// One attempt at a technique (or, for [`ACCIDENTAL`], one accident).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attempt {
    /// The check's id in [`CHECKS`].
    pub check: String,
    pub port: u8,
    /// The moment the technique worked or failed (the landing, the ground hit, the release …);
    /// each check's doc says which.
    pub frame: Frame,
    /// The last frame of the technique, when it spans several (a wavedash's slide).
    pub frame_end: Option<Frame>,
    pub success: bool,
    /// Why it failed: one of the check's miss ids (`early`, `late`, `no-input`, …).
    pub miss: Option<String>,
    /// How many frames from working: 0 on success, `None` when it can't be told in frames.
    pub off_by: Option<u32>,
    /// The frame of the input the verdict is about (the trigger press, the jump release …).
    pub input_frame: Option<Frame>,
    /// `false` when the attempt is a likely reading of the inputs, not certain.
    pub confident: bool,
    /// One sentence for the coach: "Falcon missed the L-cancel on fair: pressed 9 frames before landing (window 7)".
    pub text: String,
    /// The check's own measurements (angle, distance, GALINT …), named in its doc.
    pub data: serde_json::Map<String, serde_json::Value>,
}

/// A check: what the UI shows for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Check {
    pub id: &'static str,
    pub name: &'static str,
    /// What counts as an attempt and a miss, in a sentence or two.
    pub description: &'static str,
}

pub const L_CANCEL: &str = "l-cancel";
pub const TECH: &str = "tech";
pub const WAVEDASH: &str = "wavedash";
pub const WAVELAND: &str = "waveland";
pub const LEDGEDASH: &str = "ledgedash";
pub const SHIELD_DROP: &str = "shield-drop";
pub const JC_GRAB: &str = "jc-grab";
pub const DASH_BACK: &str = "dash-back";
pub const EDGE_CANCEL: &str = "edge-cancel";
pub const HOP: &str = "hop";
pub const ACCIDENTAL: &str = "accidental";

/// Every check, in the order the UI lists them.
pub const CHECKS: [Check; 11] = [
    Check {
        id: L_CANCEL,
        name: "L-cancel",
        description: "Every aerial landing: the first L/R/Z press of a hold must come at most 6 frames before landing (7-frame window). Misses: early, late, no input.",
    },
    Check {
        id: TECH,
        name: "Tech",
        description: "Every time a tumbling player hits the ground: an L/R press within 20 frames before it techs; another press within 40 frames of an earlier one is locked out. Misses: early, locked out, late, no input.",
    },
    Check {
        id: WAVEDASH,
        name: "Wavedash",
        description: "A jump followed by an air dodge within 6 frames of leaving the ground, or an air-dodge press during the jumpsquat: frames in the air before the air dodge (0 is perfect), angle and slide distance. Misses: the air dodge didn't reach the ground, or it was pressed during the jumpsquat and only a jump came out.",
    },
    Check {
        id: WAVELAND,
        name: "Waveland",
        description: "An air dodge that lands within 10 frames, not out of a jumpsquat or a ledge drop: angle and slide distance. Successes only: an air dodge that doesn't land may not have been meant as one.",
    },
    Check {
        id: LEDGEDASH,
        name: "Ledgedash",
        description: "Letting go of the ledge, then a double jump and an air dodge onto the stage: frames to the jump and to the air dodge, and invincible frames left once actionable (GALINT). Misses: regrabbed the ledge, fell, got up instead.",
    },
    Check {
        id: SHIELD_DROP,
        name: "Shield drop",
        description: "Shielding on a platform and pressing down: a drop through the platform works; a spot dodge with the stick rolled down (not flicked from the centre) is a miss.",
    },
    Check {
        id: JC_GRAB,
        name: "JC grab",
        description: "A grab out of a jumpsquat. Misses: an up-smash came out with the grab press right after the A press, or the grab was pressed after leaving the ground.",
    },
    Check {
        id: DASH_BACK,
        name: "Dash back",
        description: "Turning around during a dash: a new dash the other way works; a slow turn (2+ frames) with the stick held the other way is a miss.",
    },
    Check {
        id: EDGE_CANCEL,
        name: "Edge cancel",
        description: "An aerial landing within 10 units of a main-stage ledge, moving towards it: sliding off before the landing lag ends works; finishing the landing lag on the stage is a miss.",
    },
    Check {
        id: HOP,
        name: "Short hop / full hop",
        description: "Every jump from the jump button: a short hop if released before the jumpsquat's last frame, a full hop if held. A full hop released 1 frame after the jumpsquat is counted as a missed short hop (likely).",
    },
    Check {
        id: ACCIDENTAL,
        name: "Accidental action",
        description: "A roll or spot dodge right after a shield press out of a dash or run, a self-destruct after an air dodge or special move offstage, a helpless player who passes the ledge without catching it and dies. Accidents only, never successes.",
    },
];

/// The registry entry for an id.
pub fn check(id: &str) -> Option<&'static Check> {
    CHECKS.iter().find(|c| c.id == id)
}

/// Every attempt in a game, sorted by frame (then port and check order).
pub fn analyze(game: &Game) -> Vec<Attempt> {
    let mut out = Vec::new();
    for p in &game.players {
        let v = View::new(game, p.index);
        l_cancel::check(&v, &mut out);
        tech::check(&v, &mut out);
        wavedash::check(&v, &mut out);
        ledgedash::check(&v, &mut out);
        shield_drop::check(&v, &mut out);
        jc_grab::check(&v, &mut out);
        dash_back::check(&v, &mut out);
        edge_cancel::check(&v, &mut out);
        hop::check(&v, &mut out);
    }
    accidental::check(game, &mut out);
    let rank = |c: &str| CHECKS.iter().position(|k| k.id == c).unwrap_or(usize::MAX);
    out.sort_by_key(|a| (a.frame, a.port, rank(&a.check)));
    out
}

/// [`analyze`] on a replay.
pub fn analyze_replay(replay: &svr_replay::Replay) -> Vec<Attempt> {
    analyze(&Game::from_replay(replay))
}

/// One player's tally for one check.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rate {
    pub port: u8,
    pub check: String,
    pub attempts: u32,
    pub successes: u32,
    /// Misses by miss id, in the order they first occur.
    pub misses: Vec<(String, u32)>,
}

impl Rate {
    /// Successes / attempts, `None` without attempts.
    pub fn ratio(&self) -> Option<f64> {
        (self.attempts > 0).then(|| f64::from(self.successes) / f64::from(self.attempts))
    }
}

/// Per player and check (ports, then [`CHECKS`] order), the attempts and successes. Checks a
/// player never attempted are left out.
pub fn rates(attempts: &[Attempt]) -> Vec<Rate> {
    let mut out: Vec<Rate> = Vec::new();
    for a in attempts {
        let i = match out.iter().position(|r| r.port == a.port && r.check == a.check) {
            Some(i) => i,
            None => {
                out.push(Rate {
                    port: a.port,
                    check: a.check.clone(),
                    attempts: 0,
                    successes: 0,
                    misses: Vec::new(),
                });
                out.len() - 1
            }
        };
        let Some(r) = out.get_mut(i) else { continue };
        r.attempts += 1;
        if a.success {
            r.successes += 1;
        } else {
            let miss = a.miss.clone().unwrap_or_default();
            match r.misses.iter_mut().find(|(m, _)| *m == miss) {
                Some((_, n)) => *n += 1,
                None => r.misses.push((miss, 1)),
            }
        }
    }
    let rank = |c: &str| CHECKS.iter().position(|k| k.id == c).unwrap_or(usize::MAX);
    out.sort_by_key(|r| (r.port, rank(&r.check)));
    out
}

// ---- What the checks share ----

/// An attempt being built by a check.
pub(crate) struct Draft {
    pub check: &'static str,
    pub port: u8,
    pub frame: Frame,
    pub frame_end: Option<Frame>,
    pub miss: Option<&'static str>,
    pub off_by: Option<u32>,
    pub input_frame: Option<Frame>,
    pub confident: bool,
    pub text: String,
    pub data: serde_json::Value,
}

impl Draft {
    /// A success (or a miss once [`Draft::miss`] is set), confident, without input or data.
    pub fn new(check: &'static str, v: &View, i: usize, text: String) -> Self {
        Self {
            check,
            port: v.port,
            frame: v.frame(i),
            frame_end: None,
            miss: None,
            off_by: Some(0),
            input_frame: None,
            confident: true,
            text,
            data: serde_json::Value::Null,
        }
    }
}

impl From<Draft> for Attempt {
    fn from(n: Draft) -> Self {
        Attempt {
            check: n.check.to_string(),
            port: n.port,
            frame: n.frame,
            frame_end: n.frame_end,
            success: n.miss.is_none(),
            miss: n.miss.map(str::to_string),
            off_by: n.off_by,
            input_frame: n.input_frame,
            confident: n.confident,
            text: n.text,
            data: crate::events::object(n.data),
        }
    }
}

/// The player's short character name on the game's first frame ("Falcon").
pub(crate) fn name(game: &Game, port: u8) -> &'static str {
    game.frames
        .first()
        .and_then(|f| f.player(port))
        .and_then(|p| melee::external_character(p.post.character))
        .map_or("?", melee::character_short_name)
}

/// `n frame(s)`.
pub(crate) fn frames(n: u32) -> String {
    if n == 1 {
        "1 frame".to_string()
    } else {
        format!("{n} frames")
    }
}

/// Both inputs and state of one frame, for the checks' helpers.
pub(crate) type Both<'a> = (&'a Pre, &'a Post);
