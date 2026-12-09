//! `edgeguard` and `recovery`, from each player's offstage spans.
//!
//! A span starts on the first frame a player is in the air beyond a ledge or below the stage
//! ([`Edges::offstage`](super::Edges::offstage)) and ends when they stand on the stage, hold the
//! ledge (back) or die. Spans still open when the replay ends are dropped. Needs a legal stage
//! and Slippi ≥ 2.0 (the airborne flag).
//!
//! - **edgeguard**: during the span the target has used their double jump or is in a recovery
//!   move (special fall or a character-specific move), and an opponent hits them, or holds the
//!   ledge in the last second before they die. `success` if they die, `fail` if they get back.
//!   Hits before the span (the one that sent them off) don't count.
//! - **recovery**: a span the player was knocked into (in hitstun when leaving or hit during it)
//!   that ends back on the stage or the ledge, and in which they used their jump or a recovery
//!   move or spent at least [`RECOVERY_MIN_FRAMES`] (not just knocked a little past the ledge).

use super::stocks::LEDGEHOG_WINDOW;
use super::{Ctx, NewEvent, count, percent, round1, states};
use crate::stats::state::{is_damaged, is_dead, is_grabbed};
use svr_core::types::GameEvent;

/// Frames offstage that make a recovery without a jump or a recovery move.
pub const RECOVERY_MIN_FRAMES: usize = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    Died,
    Ledge,
    Stage,
}

struct Span {
    start: usize,
    end: usize,
    how: End,
    /// Knocked offstage or hit there.
    launched: bool,
    /// Used the double jump or a recovery move.
    committed: bool,
    hits: usize,
    damage: f32,
    last_hitter: Option<u8>,
}

fn spans(cx: &Ctx, p: u8) -> Vec<Span> {
    let Some(edges) = cx.edges else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut open: Option<Span> = None;
    for i in 0..cx.len() {
        let Some(cur) = cx.post(i, p) else {
            continue;
        };
        let back =
            states::on_ledge(cur.state) || cur.airborne == Some(false) || states::respawning(cur.state);
        if let Some(mut s) = open.take() {
            let how = if is_dead(cur.state) {
                Some(End::Died)
            } else if back {
                Some(if states::on_ledge(cur.state) {
                    End::Ledge
                } else {
                    End::Stage
                })
            } else {
                None
            };
            if let Some(how) = how {
                s.end = i;
                s.how = how;
                out.push(s);
                continue;
            }
            if let Some((hitter, damage)) = cx.hit_by(i, p) {
                s.hits += 1;
                s.damage += damage;
                s.last_hitter = Some(hitter);
            }
            s.launched |= is_damaged(cur.state) || is_grabbed(cur.state);
            s.committed |= committed(cur.state, cur.jumps_left);
            open = Some(s);
        } else if cur.airborne == Some(true) && !back && !is_dead(cur.state) && edges.offstage(cur.x, cur.y) {
            let knocked = |j: usize| {
                cx.post(j, p)
                    .is_some_and(|q| is_damaged(q.state) || is_grabbed(q.state))
            };
            let hit = cx.hit_by(i, p);
            open = Some(Span {
                start: i,
                end: i,
                how: End::Died,
                launched: knocked(i) || i.checked_sub(1).is_some_and(knocked),
                committed: committed(cur.state, cur.jumps_left),
                hits: usize::from(hit.is_some()),
                damage: hit.map_or(0.0, |h| h.1),
                last_hitter: hit.map(|h| h.0),
            });
        }
    }
    out
}

/// Out of double jumps or in a recovery move.
fn committed(state: u16, jumps_left: Option<u8>) -> bool {
    jumps_left == Some(0) || states::recovery_move(state) || states::double_jumping(state)
}

pub(super) fn detect(cx: &Ctx, out: &mut Vec<GameEvent>) {
    for p in cx.ports() {
        for s in spans(cx, p) {
            let (start, end) = (cx.frame(s.start), cx.frame(s.end));
            let back = match s.how {
                End::Ledge => Some("ledge"),
                End::Stage => Some("stage"),
                End::Died => None,
            };
            let hog = if s.how == End::Died && s.hits == 0 {
                cx.ledge_holder(s.end, p, LEDGEHOG_WINDOW)
            } else {
                None
            };
            if let (true, Some(actor)) = (s.committed, s.last_hitter.or(hog)) {
                let result = if back.is_some() { "fail" } else { "success" };
                let how = if s.hits > 0 {
                    format!("{}, {}", count(s.hits, "hit"), percent(s.damage))
                } else {
                    "ledgehog".to_string()
                };
                out.push(
                    NewEvent {
                        kind: "edgeguard",
                        start,
                        end: Some(end),
                        actor: Some(actor),
                        target: Some(p),
                        label: format!("{} edgeguards {} — {result}, {how}", cx.name(actor), cx.name(p)),
                        data: serde_json::json!({
                            "result": result, "hits": s.hits, "damage": round1(s.damage),
                            "ledgehog": hog.is_some(), "back_to": back,
                        }),
                    }
                    .into(),
                );
            }
            let recovered = s.committed || s.end - s.start >= RECOVERY_MIN_FRAMES;
            if let (true, true, Some(to)) = (s.launched, recovered, back) {
                let through = if s.hits > 0 { ", through an edgeguard" } else { "" };
                out.push(
                    NewEvent {
                        kind: "recovery",
                        start,
                        end: Some(end),
                        actor: Some(p),
                        target: None,
                        label: format!("{} recovers to the {to}{through}", cx.name(p)),
                        data: serde_json::json!({
                            "to": to, "hits_taken": s.hits, "damage_taken": round1(s.damage),
                            "frames": s.end - s.start,
                        }),
                    }
                    .into(),
                );
            }
        }
    }
}
