//! Why was this punished? (plan step 9.2): for every opening and every stock lost, whether the punished
//! player made an **execution** mistake (meant the right thing, it didn't come out), a **decision** mistake
//! (it came out, it was the wrong thing), whether it was a **trade**, or whether they were **outplayed**.
//!
//! The classes and rules are those of `docs/research/R4-mistakes.md`; [`SUBCATEGORIES`] lists them. The first
//! rule that fits decides:
//!
//! 1. **trade**: 5.0 says both hit on the same frame.
//! 2. **execution**: a missed technique (9.1) in the frames before the hit that *caused* it: they were hit in the
//!    lag, the state or the action the miss left them in, and the clean version would have been out of it. A
//!    miss that didn't cost anything is left to the next rules.
//! 3. **outplayed** by a projectile while free to act, or in a move that couldn't have hit yet.
//! 4. **decision**: `unsafe-on-shield`, `whiffed-move`, `held-shield`, `committal-option-read`, `ran-into-hitbox`,
//!    in this order. A move only whiffed if the opponent went for it after it could have hit; before that, both
//!    swung and one won (**outplayed**).
//! 5. **outplayed**: they were free to act and committed to nothing for the whole window. A wavedash that worked
//!    is movement, not a commitment.
//! 6. **unclear**: anything else. Better no verdict than a wrong one: the coach decides (9.7).
//!
//! The rules were tuned on games the owner reviewed (step 9.10; numbers in R4 §7).
//!
//! Every [`Attribution`] says how sure it is ([`Confidence`]) and which frames show it. With the disc's
//! frame data (9.3) it can also tell a move that whiffed from one that was hit before it came out, find
//! who ran into a hitbox that was already there, and say by how much a blocked move was unsafe; without it
//! those come out `unclear` or without the number.
//!
//! ```no_run
//! let replay = svr_replay::read_frames(std::path::Path::new("game.slp"))?;
//! let settings = svr_core::settings::EventThresholds::default();
//! for a in svr_analysis::attribution::analyze_replay(&replay, &settings, None) {
//!     println!("{} P{}: {}", a.frame, a.port + 1, a.text);
//! }
//! # Ok::<(), svr_replay::ReadError>(())
//! ```

pub mod agreement;
mod case;
mod decision;
mod execution;
#[cfg(test)]
mod tests;

use crate::events::{Ctx, round1};
use crate::execution::{ACCIDENTAL, Attempt};
use crate::framedata::FrameData;
use crate::habits::Choice;
use crate::neutral::{Opening, index};
use crate::stats::{Conversion, Game, OpeningType};
use case::{Case, Verdict};
use serde::{Deserialize, Serialize};
use svr_core::Frame;
use svr_core::settings::EventThresholds;
use svr_core::types::GameEvent;

pub const EXECUTION: &str = "execution";
pub const DECISION: &str = "decision";
pub const OUTPLAYED: &str = "outplayed";
pub const TRADE: &str = "trade";
pub const UNCLEAR: &str = "unclear";

/// The classes, in the order the UI lists them, with their names.
pub const CLASSES: [(&str, &str); 5] = [
    (EXECUTION, "Execution"),
    (DECISION, "Decision"),
    (OUTPLAYED, "Outplayed"),
    (TRADE, "Trade"),
    (UNCLEAR, "Unclear"),
];

/// A subcategory: what the UI shows for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Subcategory {
    pub class: &'static str,
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    /// The rules can find it; `false`: only a coach can say so.
    pub automatic: bool,
}

const fn sub(
    class: &'static str,
    id: &'static str,
    name: &'static str,
    description: &'static str,
    automatic: bool,
) -> Subcategory {
    Subcategory {
        class,
        id,
        name,
        description,
        automatic,
    }
}

/// Every subcategory (R4 §2), in the order the UI lists them.
#[rustfmt::skip]
pub const SUBCATEGORIES: [Subcategory; 21] = [
    sub(EXECUTION, "missed-l-cancel", "Missed L-cancel", "Hit in the landing lag an L-cancel would have removed.", true),
    sub(EXECUTION, "missed-tech", "Missed tech", "Hit the ground in tumble without a tech and got hit there.", true),
    sub(EXECUTION, "tech-lockout", "Tech too early", "Pressed too early or twice, so no tech came out, and got hit on the ground.", true),
    sub(EXECUTION, "failed-wavedash", "Failed wavedash", "The air dodge came too early or didn't reach the ground; hit in the jump or the air dodge.", true),
    sub(EXECUTION, "failed-ledgedash", "Failed ledgedash", "A ledgedash that regrabbed the ledge, fell or got up instead, and was hit.", true),
    sub(EXECUTION, "accidental-roll", "Accidental roll", "Shielded out of movement with the stick still held: a roll or spot dodge came out and was hit.", true),
    sub(EXECUTION, "sd-input-error", "Self-destruct by input", "Died to their own air dodge or special move, or missed the ledge.", true),
    sub(EXECUTION, "failed-technique", "Other failed technique", "Another technique came out as something else and was hit: an up smash for a grab, a slow turn for a dash back, a full hop for a short hop.", true),
    sub(EXECUTION, "wrong-input", "Wrong input", "Another action came out than the one meant.", false),
    sub(DECISION, "whiffed-move", "Whiffed move", "A move that hit nothing, punished before they could act again.", true),
    sub(DECISION, "unsafe-on-shield", "Unsafe on shield", "Hit a shield with a move that left them open, and was punished out of it.", true),
    sub(DECISION, "committal-option-read", "Read option", "A roll, spot dodge, air dodge, tech, get-up or ledge option the opponent was ready for.", true),
    sub(DECISION, "ran-into-hitbox", "Ran into a hitbox", "Moved into an attack that was already out.", true),
    sub(DECISION, "held-shield", "Held shield too long", "Stayed in shield until grabbed, poked or broken.", true),
    sub(DECISION, "predictable-recovery", "Predictable recovery", "Burned the double jump early or came back the way that was covered.", false),
    sub(DECISION, "other-decision", "Other decision", "A decision mistake that isn't in this list.", false),
    sub(OUTPLAYED, "beaten-in-neutral", "Beaten in neutral", "Did nothing wrong in particular: the opponent's approach or poke won.", true),
    sub(OUTPLAYED, "covered-mixup", "Covered mix-up", "The opponent covered every option, or guessed right.", false),
    sub(OUTPLAYED, "projectile", "Projectile", "Hit by a projectile while free to act, or before their own move could hit.", true),
    sub(OUTPLAYED, "counter-hit", "Counter hit", "Hit back in the middle of their own punish.", false),
    sub(UNCLEAR, "intentional", "Intentional", "Not a real attempt: quitting, a handwarmer.", true),
];

/// The registry entry of a subcategory.
pub fn subcategory(id: &str) -> Option<&'static Subcategory> {
    SUBCATEGORIES.iter().find(|s| s.id == id)
}

/// How sure a verdict is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Confidence {
    /// A likely reading; the replay can't show what was meant.
    Low,
    Medium,
    /// The game's own data says so.
    High,
}

/// A frame that shows why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub frame: Frame,
    /// What there is to see ("pressed 9 frames before landing").
    pub note: String,
}

/// One verdict.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attribution {
    /// The 5.1 event it is about: `neutral-win`, `counter-hit`, `trade`, `self-destruct`, `stock-taken` or
    /// `shield-break`; `None` for a punish 5.0 can't say the start of.
    pub event: Option<String>,
    /// The first hit's frame; for a lost stock without one, the death's (or the shield break's).
    pub frame: Frame,
    /// Who was punished.
    pub port: u8,
    /// Who punished them, if anybody did.
    pub by: Option<u8>,
    /// What it cost: percent, and whether the stock.
    pub damage: f64,
    pub stock: bool,
    /// An id in [`CLASSES`].
    pub class: String,
    /// An id in [`SUBCATEGORIES`]; `None` when the class is all that can be said.
    pub subcategory: Option<String>,
    /// The first frame of the mistake (the start of the move or option, the landing, the shield coming up).
    pub mistake_frame: Option<Frame>,
    pub evidence: Vec<Evidence>,
    pub confidence: Confidence,
    /// One sentence for the coach.
    pub text: String,
}

/// What the verdicts are worked out from: 5.0's conversions, 5.1's events, 9.1's attempts, 9.4's choices and 9.5's openings.
pub struct Inputs<'a> {
    pub game: &'a Game,
    pub conversions: &'a [Conversion],
    pub events: &'a [GameEvent],
    pub attempts: &'a [Attempt],
    pub choices: &'a [Choice],
    pub openings: &'a [Opening],
    /// The port that quit the game (LRAS), if somebody did.
    pub quit: Option<u8>,
    /// The disc's frame data (9.3), if there is a disc.
    pub frame_data: Option<&'a FrameData>,
}

/// Every verdict of a 1v1, by frame (none in other games: they have no conversions).
pub fn analyze(x: &Inputs, settings: &EventThresholds) -> Vec<Attribution> {
    let cx = Ctx::new(x.game, settings);
    let mut out: Vec<Attribution> = x
        .conversions
        .iter()
        .filter_map(|c| conversion(&cx, x, c))
        .collect();
    out.extend(x.events.iter().filter_map(|e| match e.kind.as_str() {
        "self-destruct" => self_destruct(&cx, x, e),
        "stock-taken" => lost_stock(&cx, x, e),
        _ => None,
    }));
    out.sort_by_key(|a| (a.frame, a.port));
    out
}

/// [`analyze`] on a replay (works out everything it needs).
pub fn analyze_replay(
    replay: &svr_replay::Replay,
    settings: &EventThresholds,
    frame_data: Option<&FrameData>,
) -> Vec<Attribution> {
    let game = Game::from_replay(replay);
    let stats = crate::stats::compute(&game);
    let events = crate::events::detect(&game, &stats, settings);
    let attempts = crate::execution::analyze(&game);
    let choices = crate::habits::analyze(&game, &events);
    let neutral = crate::neutral::analyze(&game, &stats, &events);
    let quit = replay.summary.end.as_ref().and_then(|e| e.lras_initiator);
    let inputs = Inputs {
        game: &game,
        conversions: &stats.conversions,
        events: &events,
        attempts: &attempts,
        choices: &choices,
        openings: &neutral.openings,
        quit,
        frame_data,
    };
    analyze(&inputs, settings)
}

fn conversion(cx: &Ctx, x: &Inputs, c: &Conversion) -> Option<Attribution> {
    let combo = &c.combo;
    let (a, d) = (combo.last_hit_by, combo.player_index);
    let case = Case::new(cx, x, c)?;
    let v = if c.opening_type == OpeningType::Trade {
        Verdict::new(TRADE, "", Confidence::High, "Both hit on the same frame".into())
    } else {
        execution::judge(&case)
            .or_else(|| decision::judge(&case))
            .unwrap_or_else(|| decision::outplayed(&case))
    };
    let event = match c.opening_type {
        OpeningType::NeutralWin => Some("neutral-win"),
        OpeningType::CounterAttack => Some("counter-hit"),
        OpeningType::Trade => Some("trade"),
        OpeningType::Unknown => None,
    };
    Some(Attribution {
        event: event.map(str::to_string),
        by: Some(a),
        damage: round1((combo.current_percent - combo.start_percent).max(0.0) as f32),
        stock: combo.did_kill,
        ..v.about(cx, combo.start_frame, d)
    })
}

/// 5.1's self-destructs: the inputs 9.1 found, or a player who was quitting.
fn self_destruct(cx: &Ctx, x: &Inputs, e: &GameEvent) -> Option<Attribution> {
    let (port, death) = (e.actor_port?, e.frame_end?);
    let name = cx.name(port);
    let fresh = e.data.get("percent").and_then(serde_json::Value::as_f64) == Some(0.0);
    let accident = x
        .attempts
        .iter()
        .find(|t| t.port == port && t.check == ACCIDENTAL && t.frame_end == Some(death));
    let v = if x.quit.is_some() && fresh {
        Verdict::new(
            UNCLEAR,
            "intentional",
            Confidence::Low,
            format!("{name} died at 0% in a game that was quit: most likely on purpose"),
        )
    } else if let Some(t) = accident {
        let mut v = Verdict::new(EXECUTION, "sd-input-error", Confidence::Low, t.text.clone());
        v.at = index(cx, t.frame);
        v.see(index(cx, t.frame), &t.text);
        v
    } else {
        Verdict::unclear(format!("{name} died without being hit"))
    };
    Some(Attribution {
        event: Some(e.kind.clone()),
        stock: true,
        ..v.about(cx, death, port)
    })
}

/// A stock lost without a conversion that took it and not by themselves: a broken shield, a stage's hazard.
fn lost_stock(cx: &Ctx, x: &Inputs, e: &GameEvent) -> Option<Attribution> {
    let port = e.target_port?;
    let death = e.frame_start;
    let taken = x.conversions.iter().any(|c| {
        let c = &c.combo;
        c.player_index == port
            && c.did_kill
            && c.start_frame <= death
            && c.end_frame.is_none_or(|f| f + 1 >= death)
    });
    if taken || e.data.get("self_destruct").and_then(serde_json::Value::as_bool) == Some(true) {
        return None;
    }
    let broken = x.events.iter().find(|b| {
        b.kind == "shield-break"
            && b.target_port == Some(port)
            && b.frame_start <= death
            && b.frame_end.is_some_and(|f| f + 60 >= death)
    });
    let (event, frame, v) = match broken {
        Some(b) => ("shield-break", b.frame_start, decision::broken(cx, b, port)),
        None => (
            "stock-taken",
            death,
            Verdict::unclear(format!(
                "{} lost a stock without a punish before it",
                cx.name(port)
            )),
        ),
    };
    Some(Attribution {
        event: Some(event.to_string()),
        by: e.actor_port,
        stock: true,
        ..v.about(cx, frame, port)
    })
}
