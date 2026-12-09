//! `missed-tech` and `tech-chase`.
//!
//! A tech is entering tech in place / forward / backward (ground techs only, not wall or ceiling
//! techs); a missed tech is entering the missed-tech bounce. `missed-tech` says what the player did
//! next from the ground. `tech-chase`: within `tech_chase_frames` after a tech or missed tech, an
//! opponent damages or grabs the player.

use super::{Ctx, NewEvent, states};
use crate::stats::state::{is_dead, is_grabbed, is_punished};
use svr_core::types::GameEvent;

/// What a down state (offset from the missed-tech state of that facing) means as a choice.
fn down_option(offset: u16) -> Option<&'static str> {
    match offset {
        2 | 7 => Some("jab reset"),
        3 => Some("get up"),
        4 => Some("get-up attack"),
        5 => Some("roll forward"),
        6 => Some("roll backward"),
        _ => None,
    }
}

fn tech_kind(state: u16) -> Option<&'static str> {
    match state {
        states::TECH_IN_PLACE => Some("in place"),
        states::TECH_FORWARD => Some("forward"),
        states::TECH_BACKWARD => Some("backward"),
        states::DOWN_UP | states::DOWN_DOWN => Some("missed"),
        _ => None,
    }
}

pub(super) fn detect(cx: &Ctx, out: &mut Vec<GameEvent>) {
    for p in cx.ports() {
        for i in 1..cx.len() {
            let (Some(prev), Some(cur)) = (cx.post(i - 1, p), cx.post(i, p)) else {
                continue;
            };
            if prev.state == cur.state {
                continue;
            }
            let Some(tech) = tech_kind(cur.state) else {
                continue;
            };
            if tech == "missed" {
                out.push(missed(cx, p, i, cur.state));
            }
            out.extend(chase(cx, p, i, tech));
        }
    }
}

fn missed(cx: &Ctx, p: u8, i: usize, state: u16) -> GameEvent {
    let mut option = None;
    let mut j = i;
    // The facing can change on the way (a face-up missed tech can roll with the face-down roll).
    while let Some(q) = cx.post(j + 1, p) {
        if !(states::DOWN_UP..=states::DOWN_LAST).contains(&q.state) {
            if option.is_none() {
                option = Some(if is_punished(q.state) {
                    "hit"
                } else if q.airborne == Some(true) {
                    "fell off"
                } else {
                    "other"
                });
            }
            break;
        }
        j += 1;
        if option.is_none() {
            option = down_option((q.state - states::DOWN_UP) % 8);
        }
    }
    let option = option.unwrap_or("other");
    let face = if state == states::DOWN_UP { "up" } else { "down" };
    NewEvent {
        kind: "missed-tech",
        start: cx.frame(i),
        end: Some(cx.frame(j)),
        actor: None,
        target: Some(p),
        label: format!("{} misses a tech — {option}", cx.name(p)),
        data: serde_json::json!({ "option": option, "face": face }),
    }
    .into()
}

fn chase(cx: &Ctx, p: u8, i: usize, tech: &str) -> Option<GameEvent> {
    let window = usize::try_from(cx.t.tech_chase_frames).unwrap_or(0);
    for j in i + 1..=(i + window).min(cx.len().saturating_sub(1)) {
        let (prev, cur) = (cx.post(j - 1, p)?, cx.post(j, p)?);
        if is_dead(cur.state) {
            return None;
        }
        let caught = if let Some((hitter, _)) = cx.hit_by(j, p) {
            Some((hitter, "hit"))
        } else if is_grabbed(cur.state) && !is_grabbed(prev.state) {
            cx.opponent_of(j, p).map(|o| (o, "grab"))
        } else {
            None
        };
        if let Some((actor, how)) = caught {
            let frames = j - i;
            let tech_text = if tech == "missed" {
                "missed tech".to_string()
            } else {
                format!("tech {tech}")
            };
            return Some(
                NewEvent {
                    kind: "tech-chase",
                    start: cx.frame(i),
                    end: Some(cx.frame(j)),
                    actor: Some(actor),
                    target: Some(p),
                    label: format!(
                        "{} tech-chases {} ({tech_text} → {how} after {frames} frames)",
                        cx.name(actor),
                        cx.name(p)
                    ),
                    data: serde_json::json!({ "tech": tech, "by": how, "frames": frames }),
                }
                .into(),
            );
        }
    }
    None
}
