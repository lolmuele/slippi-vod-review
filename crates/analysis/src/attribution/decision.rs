//! Mistakes in the decision, and no mistake at all.

use super::case::{Case, Commitment, Touch, Verdict, commitment, doing};
use super::{Confidence, DECISION, OUTPLAYED};
use crate::events::{Ctx, states};
use crate::execution::{self as checks, frames};
use crate::framedata::shield::{Ending, advantage};
use crate::habits;
use crate::neutral::index;
use crate::stats::state::{GUARD_END, GUARD_START, is_down, is_teching};
use crate::stats::{OpeningType, Post};
use svr_core::types::GameEvent;

/// Frames in shield from which holding it is clearly what went wrong.
const LONG_SHIELD: usize = 20;
const JUMPSQUAT: u16 = 0x18;
/// Frames after leaving the shield in which that still explains the hit.
const LEAVING: usize = 5;
/// Frames looked back for who moved into whom, and the least units that is (9.5's).
const LOOK_BACK: usize = crate::neutral::opening::LOOK_BACK;
const MOVED: f32 = crate::neutral::opening::APPROACH_MIN;

pub fn judge(c: &Case) -> Option<Verdict> {
    if c.state(c.h - 1).is_some_and(states::shield_broken) {
        let broke = (0..c.h)
            .rev()
            .find(|i| !c.state(*i).is_some_and(states::shield_broken));
        let i = broke.map_or(0, |i| i + 1);
        let text = format!(
            "{}'s shield broke, and {} took the free hit",
            c.name(),
            c.opponent()
        );
        return Some(Verdict::new(DECISION, "held-shield", Confidence::High, text).at(i));
    }
    if c.already_punished() {
        return None;
    }
    projectile(c)
        .or_else(|| moves(c))
        .or_else(|| held_shield(c))
        .or_else(|| option(c))
        .or_else(|| ran_into(c))
}

/// A broken shield that cost the stock without another hit.
pub fn broken(cx: &Ctx, e: &GameEvent, port: u8) -> Verdict {
    let text = format!("{}'s shield broke, and that took the stock", cx.name(port));
    let mut v = Verdict::new(DECISION, "held-shield", Confidence::High, text);
    v.at = index(cx, e.frame_start);
    v.see(v.at, &e.label);
    v
}

/// When the attack, special or grab they are in at `i` started, if they are in one (its landing and the
/// fall after it included; an air dodge's belong to the dodge).
fn own_move(c: &Case, i: usize) -> Option<usize> {
    commitment(c.post(i, c.d)?)?;
    let start = c.commitment_start(i);
    let first = commitment(c.post(start, c.d)?)?;
    (!matches!(first, Commitment::Dodge | Commitment::After)).then_some(start)
}

/// Hit by a projectile while free to act, or in a move that couldn't have hit yet.
fn projectile(c: &Case) -> Option<Verdict> {
    if c.opening_class() != Some("projectile") {
        return None;
    }
    let (name, opponent) = (c.name(), c.opponent());
    if c.post(c.h - 1, c.d).is_some_and(free) {
        let text = format!("{name} was hit by {opponent}'s projectile while free to act");
        return Some(Verdict::new(OUTPLAYED, "projectile", Confidence::Medium, text));
    }
    let start = own_move(c, c.h - 1)?;
    if c.out_at(start)? < c.h {
        return None;
    }
    let what = doing(c.post(start, c.d)?);
    let text = format!("{opponent}'s projectile hit {name} before the {what} came out");
    Some(Verdict::new(OUTPLAYED, "projectile", Confidence::Medium, text).seen(start, what))
}

/// Hit out of a move of their own: it had hit a shield, or nothing.
fn moves(c: &Case) -> Option<Verdict> {
    let is_move = |i: usize| own_move(c, i);
    // in it as the hit came, or as the opponent's move started: they went for its lag
    let start = is_move(c.h - 1)
        .filter(|s| *s <= c.s)
        .or_else(|| is_move(c.s.checked_sub(1)?))
        .or_else(|| is_move(c.h - 1))?;
    if start < c.from.saturating_sub(c.h - c.from) {
        return None;
    }
    let what = doing(c.post(start, c.d)?);
    let late = c.h - start;
    let still = is_move(c.h - 1) == Some(start);
    match c.touched(start) {
        Touch::Shield(on) if still && c.s >= on => Some(unsafe_on_shield(c, start, on, what)),
        // (not punished out of the shield, or they got out of it: not the move's fault)
        Touch::Shield(_) | Touch::Body => None,
        // hitting back while being punished is the coach's to judge
        Touch::Nothing if c.opening == OpeningType::CounterAttack => None,
        Touch::Nothing => {
            let own = still.then(|| c.move_at(c.d, c.h - 1)).flatten();
            if let Some((m, age)) = own
                && c.commitment_start(c.h - 1) == crate::neutral::state_start(c.cx, c.d, c.h - 1)
                && let Some(first) = m.hits.first().map(|h| h.first)
                && age < first
            {
                // it never got to hit: they were beaten to it
                let text = format!(
                    "{} hit {} out of the {what} {} before it came out",
                    c.opponent(),
                    c.name(),
                    frames(first - age),
                );
                return Some(
                    Verdict::new(OUTPLAYED, "beaten-in-neutral", Confidence::Low, text).seen(start, what),
                );
            }
            if let Some(out) = c.out_at(start)
                && c.s < out
            {
                // nobody saw it miss: both went for it at about the same time
                let text = format!(
                    "{} went for the {what}, but {}'s attack was on its way before it could hit",
                    c.name(),
                    c.opponent(),
                );
                let v = Verdict::new(OUTPLAYED, "beaten-in-neutral", Confidence::Low, text);
                return Some(
                    v.seen(start, format!("{what} starts"))
                        .seen(c.s, "the opponent's attack starts"),
                );
            }
            // (without the disc nobody knows whether it had come out yet)
            let confidence = if still && c.s >= start && own.is_some() {
                Confidence::High
            } else {
                Confidence::Medium
            };
            let text = format!(
                "{}'s {what} hit nothing; {} punished it {} after it started",
                c.name(),
                c.opponent(),
                frames(late as u32),
            );
            let v = Verdict::new(DECISION, "whiffed-move", confidence, text).at(start);
            Some(
                v.seen(start, format!("{what} starts"))
                    .seen(c.s, "the punish starts"),
            )
        }
    }
}

fn unsafe_on_shield(c: &Case, start: usize, on: usize, what: &str) -> Verdict {
    let late = too_late(c, start, on);
    let first = late.map_or("could act first".to_string(), |n| {
        format!("could act {} earlier", frames(n))
    });
    let text = format!(
        "{}'s {what} hit the shield and wasn't safe: {} {first}",
        c.name(),
        c.opponent(),
    );
    Verdict::new(DECISION, "unsafe-on-shield", Confidence::High, text)
        .at(start)
        .seen(on, format!("{what} hits the shield"))
        .seen(c.s, "the punish starts")
}

/// How many frames the opponent could act earlier after the hit on their shield at `on`, from the frame data.
fn too_late(c: &Case, start: usize, on: usize) -> Option<u32> {
    let (m, age) = c.move_at(c.d, on)?;
    let k = c.character(c.d, on)?;
    let landed = (on..c.h).find(|i| c.state(*i).is_some_and(|s| (0x46..=0x4a).contains(&s)));
    let ending = match landed {
        Some(i) if i > start => Ending::Lands {
            on: c.move_at(c.d, i - 1)?.1 + 1,
            l_cancelled: c.post(i, c.d)?.l_cancel == Some(1),
        },
        _ => Ending::Out,
    };
    u32::try_from(-advantage(k, m, age, ending)?)
        .ok()
        .filter(|n| *n > 0)
}

/// Grabbed, poked or hit in shield, or on the way out of it once the opponent's move had started.
fn held_shield(c: &Case) -> Option<Verdict> {
    let guard = |s: u16| (GUARD_START..=GUARD_END).contains(&s);
    let guards = |i: usize| c.state(i).is_some_and(guard);
    // (a shield that came up after the opponent's move had started came too late, it wasn't held too long)
    let seen = c.s.checked_sub(1).filter(|i| guards(*i))?;
    let end = (seen..c.h).find(|i| !guards(*i)).unwrap_or(c.h);
    // out of it for longer than a jumpsquat or the start of a roll: what they did then counts
    if c.h - end > LEAVING {
        return None;
    }
    let up = (0..end).rev().take_while(|i| guards(*i)).last()?;
    let long = end - up;
    let how = if end < c.h {
        "was caught leaving the shield"
    } else if c.grabbed() {
        "was grabbed"
    } else {
        "was hit through it"
    };
    let confidence = if long >= LONG_SHIELD {
        Confidence::High
    } else {
        Confidence::Medium
    };
    let text = format!(
        "{} {how} after holding shield for {}",
        c.name(),
        frames(long as u32)
    );
    Some(
        Verdict::new(DECISION, "held-shield", confidence, text)
            .at(up)
            .seen(up, "the shield comes up"),
    )
}

/// An option that commits, and an opponent who was there.
fn option(c: &Case) -> Option<Verdict> {
    // 9.4's choices say which way a tech or a ledge option went; a dodge is seen in the states
    let choice = c.x.choices.iter().rev().find(|k| {
        k.port == c.d
            && k.punished_at == Some(c.cx.frame(c.h))
            && matches!(k.situation.as_str(), habits::LEDGE | habits::TECH | habits::GETUP)
    });
    let dodge = |i: usize| {
        let start = c.commitment_start(i);
        let q = c.post(start, c.d)?;
        // (one that started after the opponent's move isn't what they were ready for)
        (commitment(q) == Some(Commitment::Dodge) && start < c.s).then(|| (start, doing(q).to_string()))
    };
    // a wavedash that worked is movement, once it's over
    let over = |i: usize| !dashing(c, i);
    let (start, what) = choice
        .and_then(|k| Some((index(c.cx, k.frame)?, k.option.clone())))
        .filter(|(i, _)| *i < c.h)
        .or_else(|| dodge(c.h - 1))
        .or_else(|| dodge(c.s.checked_sub(1).filter(|i| over(*i))?))
        .or_else(|| {
            // (a tech nobody chose a way for, or 9.4 counts as over)
            let i = c.h - 1;
            let on_floor = c.state(i).is_some_and(|s| is_teching(s) || is_down(s));
            on_floor.then(|| (crate::neutral::state_start(c.cx, c.d, i), "tech or get-up".into()))
        })?;
    let habit = c.x.events.iter().any(|e| {
        e.kind == "punished-habit" && e.target_port == Some(c.d) && e.frame_end == Some(c.cx.frame(c.h))
    });
    let (confidence, often) = if habit {
        (Confidence::Medium, ", which they keep choosing")
    } else {
        (Confidence::Low, "")
    };
    let text = format!(
        "{} went for \"{what}\"{often}; {} was ready and hit {} later",
        c.name(),
        c.opponent(),
        frames((c.h - start) as u32),
    );
    Some(
        Verdict::new(DECISION, "committal-option-read", confidence, text)
            .at(start)
            .seen(start, what),
    )
}

/// Whether the punished player is in a wavedash or waveland that worked at `i`.
fn dashing(c: &Case, i: usize) -> bool {
    let i = c.cx.frame(i);
    c.x.attempts.iter().any(|t| {
        t.port == c.d
            && t.success
            && matches!(t.check.as_str(), checks::WAVEDASH | checks::WAVELAND)
            && (t.input_frame.unwrap_or(t.frame)..=t.frame_end.unwrap_or(t.frame)).contains(&i)
    })
}

/// When they last chose to do something else: the start of the state they are in, or of the jumpsquat before a jump.
fn last_choice(c: &Case, i: usize) -> usize {
    let start = crate::neutral::state_start(c.cx, c.d, i);
    match start.checked_sub(1) {
        Some(b) if c.state(b) == Some(JUMPSQUAT) => crate::neutral::state_start(c.cx, c.d, b),
        _ => start,
    }
}

/// Moved into a hitbox that was already out: needs the frame data.
fn ran_into(c: &Case) -> Option<Verdict> {
    let free = |i: usize| c.post(i, c.d).is_some_and(free);
    if !free(c.h - 1) {
        return None;
    }
    let (m, age) = c.move_at(c.a, c.h)?;
    let out = m
        .active()
        .into_iter()
        .find(|s| (s.first..=s.last).contains(&age))?;
    // (a frame or two is the opponent's timing)
    let since = age - out.first;
    if since < 2 {
        return None;
    }
    // on their way before it was out: they couldn't know
    if last_choice(c, c.h - 1) + (since as usize) < c.h {
        return None;
    }
    let from = c.h.saturating_sub(LOOK_BACK);
    let towards = |me: u8, them: u8| {
        let (p, q, o) = (c.post(from, me)?, c.post(c.h - 1, me)?, c.post(from, them)?);
        Some((q.x - p.x) * (o.x - p.x).signum())
    };
    let (theirs, own) = (towards(c.a, c.d)?, towards(c.d, c.a)?);
    if own < MOVED || own <= theirs {
        return None;
    }
    let text = format!(
        "{} moved into {}'s {}, which was already out for {}",
        c.name(),
        c.opponent(),
        doing(c.post(c.h, c.a)?),
        frames(since),
    );
    let first = (from..c.h).find(|i| free(*i)).unwrap_or(from);
    Some(
        Verdict::new(DECISION, "ran-into-hitbox", Confidence::Medium, text)
            .at(first)
            .seen(c.h.saturating_sub(since as usize), "the hitbox is out"),
    )
}

/// Standing, walking, dashing, crouching, jumping, falling or dropping through a platform, with
/// nothing committed to.
fn free(q: &Post) -> bool {
    matches!(q.state, 0x0e..=0x22 | 0x27..=0x2a | 0xf4)
        || states::multi_jump(q.character, q.state)
        || states::floating(q.character, q.state)
}

/// No mistake found: what the opponent did, or that it can't be said.
pub fn outplayed(c: &Case) -> Verdict {
    let (name, opponent) = (c.name(), c.opponent());
    if c.opening == OpeningType::CounterAttack {
        let missed = own_move(c, c.h - 1).filter(|s| c.touched(*s) == Touch::Nothing);
        let what = missed.and_then(|s| Some((s, doing(c.post(s, c.d)?))));
        let text = format!("{name} was hit back while punishing {opponent}");
        return match what {
            Some((s, what)) => Verdict::unclear(format!("{text}, out of a {what} that missed")).seen(s, what),
            None => Verdict::unclear(text),
        };
    }
    if c.already_punished() || c.opening == OpeningType::Unknown {
        return Verdict::unclear(format!("{name} was still being punished"));
    }
    let free = |i: usize| c.post(i, c.d).is_some_and(free);
    if (c.from..c.h).all(|i| free(i) || dashing(c, i)) {
        let how = match c.opening_class() {
            Some("approach") => "approach",
            Some("out-of-shield") => "option out of shield",
            _ => "attack",
        };
        let text = format!("{opponent}'s {how} simply won: {name} was free to act and committed to nothing");
        return Verdict::new(OUTPLAYED, "beaten-in-neutral", Confidence::Low, text);
    }
    Verdict::unclear(format!("No single mistake of {name}'s stands out"))
}
