//! `stock-taken` and `self-destruct`.
//!
//! A stock is lost on the first frame of a death state. The killer is the opponent who last
//! damaged the player, unless the player stood on the stage or held the ledge (not being hit)
//! after that hit: then it's a self-destruct, except when an opponent held the ledge while they
//! fell (a ledgehog, credited to that opponent). The move is the killer's last attack that landed.
//! A shield break counts as a hit by the opponent who broke it (Jigglypuff dies of it).

use super::{Ctx, NewEvent, percent, round1, states};
use crate::stats::state::is_dead;
use svr_core::melee;
use svr_core::types::GameEvent;

/// Frames before a death in which an opponent hanging from the ledge counts as a ledgehog.
pub(super) const LEDGEHOG_WINDOW: usize = 60;

pub(super) fn detect(cx: &Ctx, out: &mut Vec<GameEvent>) {
    for p in cx.ports() {
        // Frame index, hitter and move (`None`: a shield break) of the last damage an opponent did.
        let mut last_hit: Option<Hit> = None;
        let mut last_safe = 0;
        for i in 1..cx.len() {
            let (Some(prev), Some(cur)) = (cx.post(i - 1, p), cx.post(i, p)) else {
                continue;
            };
            if is_dead(cur.state) {
                if !is_dead(prev.state) {
                    out.extend(death(cx, p, i, last_hit, last_safe));
                    last_hit = None;
                    last_safe = i;
                }
                continue;
            }
            if let Some((hitter, _)) = cx.hit_by(i, p) {
                let mv = cx.post(i, hitter).map_or(0, |h| h.last_attack_landed);
                last_hit = Some((i, hitter, Some(mv)));
            } else if cur.state == states::SHIELD_BREAK_FLY && prev.state != cur.state {
                last_hit = cx.opponent_of(i, p).map(|o| (i, o, None));
            }
            if cx.safe(cur) {
                last_safe = i;
            }
        }
    }
}

type Hit = (usize, u8, Option<u8>);

fn death(cx: &Ctx, p: u8, i: usize, last_hit: Option<Hit>, last_safe: usize) -> Vec<GameEvent> {
    let Some(before) = cx.post(i - 1, p) else {
        return Vec::new();
    };
    let frame = cx.frame(i);
    let stocks_left = before.stocks.saturating_sub(1);
    let pct = before.percent;
    // A hit on a frame the player was still safe (no hitstun, e.g. crouch-cancelled) doesn't count.
    let hit = last_hit.filter(|&(h, _, _)| h > last_safe);
    let hog = if hit.is_none() {
        cx.ledge_holder(i, p, LEDGEHOG_WINDOW)
    } else {
        None
    };
    let target = cx.name(p);
    match (hit, hog) {
        (Some((_, killer, mv)), _) => {
            let mv_name = mv.map_or("Shield Break", melee::move_name);
            vec![
                NewEvent {
                    kind: "stock-taken",
                    start: frame,
                    end: None,
                    actor: Some(killer),
                    target: Some(p),
                    label: format!(
                        "{} takes a stock from {target} ({mv_name}, {})",
                        cx.name(killer),
                        percent(pct)
                    ),
                    data: serde_json::json!({
                        "move": mv_name, "move_id": mv, "percent": round1(pct), "stocks_left": stocks_left,
                    }),
                }
                .into(),
            ]
        }
        (None, Some(hogger)) => vec![
            NewEvent {
                kind: "stock-taken",
                start: frame,
                end: None,
                actor: Some(hogger),
                target: Some(p),
                label: format!(
                    "{} takes a stock from {target} (ledgehog, {})",
                    cx.name(hogger),
                    percent(pct)
                ),
                data: serde_json::json!({
                    "ledgehog": true, "percent": round1(pct), "stocks_left": stocks_left,
                }),
            }
            .into(),
        ],
        (None, None) => vec![
            NewEvent {
                kind: "stock-taken",
                start: frame,
                end: None,
                actor: None,
                target: Some(p),
                label: format!("{target} loses a stock (self-destruct, {})", percent(pct)),
                data: serde_json::json!({
                    "self_destruct": true, "percent": round1(pct), "stocks_left": stocks_left,
                }),
            }
            .into(),
            NewEvent {
                kind: "self-destruct",
                start: cx.frame((last_safe + 1).min(i)),
                end: Some(frame),
                actor: Some(p),
                target: None,
                label: format!("{target} self-destructs ({})", percent(pct)),
                data: serde_json::json!({ "percent": round1(pct), "stocks_left": stocks_left }),
            }
            .into(),
        ],
    }
}
