//! `punish`, `long-punish`, and the openings `neutral-win`, `counter-hit`, `trade`: from the stats'
//! conversions (5.0), so they match the details panel and Slippi Launcher. Conversions only exist
//! in 1v1 games (as in slippi-js).
//!
//! A conversion is a `long-punish` with at least `long_punish_min_hits` moves or
//! `long_punish_min_percent` damage, else a `punish` with two or more moves or a kill; single hits
//! that don't kill are only openings. Each conversion also gives one opening event at its first hit
//! (a trade gives one event for both players).

use super::{Ctx, NewEvent, count, percent, round1};
use crate::stats::{OpeningType, Stats};
use svr_core::melee;
use svr_core::types::GameEvent;

pub(super) fn detect(cx: &Ctx, stats: &Stats, out: &mut Vec<GameEvent>) {
    for c in &stats.conversions {
        let combo = &c.combo;
        let (actor, target) = (combo.last_hit_by, combo.player_index);
        let hits = combo.moves.len();
        if hits == 0 {
            continue;
        }
        let damage = (combo.current_percent - combo.start_percent).max(0.0) as f32;
        let moves: Vec<&str> = combo.moves.iter().map(|m| melee::move_name(m.move_id)).collect();
        let long = hits >= cx.t.long_punish_min_hits as usize || damage >= cx.t.long_punish_min_percent;
        let kind = if long {
            Some("long-punish")
        } else if hits >= 2 || combo.did_kill {
            Some("punish")
        } else {
            None
        };
        let (a, t) = (cx.name(actor), cx.name(target));
        let summary = format!(
            "{}, {}{}",
            count(hits, "hit"),
            percent(damage),
            if combo.did_kill { ", kill" } else { "" }
        );
        let data = serde_json::json!({
            "hits": hits,
            "damage": round1(damage),
            "kill": combo.did_kill,
            "moves": moves,
            "opening": c.opening_type,
            "start_percent": round1(combo.start_percent as f32),
        });
        if let Some(kind) = kind {
            out.push(
                NewEvent {
                    kind,
                    start: combo.start_frame,
                    end: combo.end_frame,
                    actor: Some(actor),
                    target: Some(target),
                    label: format!("{a} punishes {t} — {summary}"),
                    data: data.clone(),
                }
                .into(),
            );
        }
        let opening = match c.opening_type {
            OpeningType::NeutralWin => {
                Some(("neutral-win", format!("{a} wins neutral against {t} ({summary})")))
            }
            OpeningType::CounterAttack => Some(("counter-hit", format!("{a} counter-hits {t} ({summary})"))),
            // Both sides of a trade have a conversion: one event, from the lower port's side.
            OpeningType::Trade if actor < target => Some(("trade", format!("{a} and {t} trade"))),
            OpeningType::Trade | OpeningType::Unknown => None,
        };
        if let Some((kind, label)) = opening {
            out.push(
                NewEvent {
                    kind,
                    start: combo.start_frame,
                    end: None,
                    actor: Some(actor),
                    target: Some(target),
                    label,
                    data,
                }
                .into(),
            );
        }
    }
}
