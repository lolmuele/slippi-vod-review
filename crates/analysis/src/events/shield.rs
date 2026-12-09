//! `shield-pressure` and `shield-break`.
//!
//! A hit on a shield is entering shieldstun, or shieldstun starting over (its frame counter going
//! back). Hits on one player's shield by the same opponent, each within [`GAP`] frames of the last,
//! are shield pressure when there are at least `shield_pressure_min_hits`. The attacker is the
//! opponent in 1v1, else the closest one. `shield-break`: entering the shield-break states; it is
//! `punished` if the opponent damages the player before the dizziness ends.

use super::{Ctx, NewEvent, count, percent, round1, states};
use crate::stats::state::is_dead;
use svr_core::types::GameEvent;

/// Most frames between two hits of the same pressure.
pub const GAP: usize = 30;

/// Frame indexes where `p`'s shield is hit.
fn shield_hits(cx: &Ctx, p: u8) -> Vec<usize> {
    (1..cx.len())
        .filter(|&i| {
            let (Some(prev), Some(cur)) = (cx.post(i - 1, p), cx.post(i, p)) else {
                return false;
            };
            cur.state == states::SHIELDSTUN
                && (prev.state != states::SHIELDSTUN
                    || matches!((prev.state_age, cur.state_age), (Some(a), Some(b)) if b < a))
        })
        .collect()
}

pub(super) fn detect(cx: &Ctx, out: &mut Vec<GameEvent>) {
    for p in cx.ports() {
        let mut run: Vec<(usize, u8)> = Vec::new();
        let flush = |run: &mut Vec<(usize, u8)>, out: &mut Vec<GameEvent>| {
            if !run.is_empty() && run.len() >= cx.t.shield_pressure_min_hits as usize {
                out.push(pressure(cx, p, run));
            }
            run.clear();
        };
        for i in shield_hits(cx, p) {
            let Some(attacker) = cx.opponent_of(i, p) else {
                continue;
            };
            if run
                .last()
                .is_some_and(|&(last, who)| who != attacker || i - last > GAP)
            {
                flush(&mut run, out);
            }
            run.push((i, attacker));
        }
        flush(&mut run, out);
        breaks(cx, p, out);
    }
}

fn pressure(cx: &Ctx, p: u8, run: &[(usize, u8)]) -> GameEvent {
    let (first, attacker) = run[0];
    let last = run[run.len() - 1].0;
    let shield = |i: usize| cx.post(i, p).map_or(0.0, |q| q.shield);
    let before = shield(first - 1);
    let lowest = (first..=last).map(shield).fold(before, f32::min);
    let broke = (first..=(last + GAP).min(cx.len().saturating_sub(1)))
        .any(|i| cx.post(i, p).is_some_and(|q| q.state == states::SHIELD_BREAK_FLY));
    let broke_text = if broke { ", shield broken" } else { "" };
    NewEvent {
        kind: "shield-pressure",
        start: cx.frame(first),
        end: Some(cx.frame(last)),
        actor: Some(attacker),
        target: Some(p),
        label: format!(
            "{} pressures {}'s shield — {}{broke_text}",
            cx.name(attacker),
            cx.name(p),
            count(run.len(), "hit")
        ),
        data: serde_json::json!({
            "hits": run.len(), "shield_before": round1(before), "shield_lowest": round1(lowest), "broke": broke,
        }),
    }
    .into()
}

fn breaks(cx: &Ctx, p: u8, out: &mut Vec<GameEvent>) {
    for i in 1..cx.len() {
        let (Some(prev), Some(cur)) = (cx.post(i - 1, p), cx.post(i, p)) else {
            continue;
        };
        if cur.state != states::SHIELD_BREAK_FLY || prev.state == states::SHIELD_BREAK_FLY {
            continue;
        }
        let attacker = cx.opponent_of(i, p);
        let mut end = i;
        let (mut damage, mut died) = (0.0, false);
        while let Some(q) = cx.post(end + 1, p) {
            if is_dead(q.state) {
                died = true;
                break;
            }
            if let Some((_, d)) = cx.hit_by(end + 1, p) {
                damage += d;
            }
            if !states::shield_broken(q.state) {
                break;
            }
            end += 1;
        }
        let punished = damage > 0.0 || died;
        let result = match (died, damage > 0.0) {
            (true, _) => " — died".to_string(),
            (false, true) => format!(" — punished for {}", percent(damage)),
            (false, false) => " — not punished".to_string(),
        };
        let who = attacker.map_or("Someone", |a| cx.name(a));
        out.push(
            NewEvent {
                kind: "shield-break",
                start: cx.frame(i),
                end: Some(cx.frame(end)),
                actor: attacker,
                target: Some(p),
                label: format!("{who} breaks {}'s shield{result}", cx.name(p)),
                data: serde_json::json!({ "punished": punished, "damage": round1(damage), "died": died }),
            }
            .into(),
        );
    }
}
