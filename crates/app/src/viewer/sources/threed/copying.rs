//! Which ability Kirby has on each frame of the replay. The replay doesn't say: it is worked out
//! from what the game does with it (from the Melee decompilation, `ftKirby`; our own code).
//!
//! He gets the ability of the fighter in his mouth on the frame his script says so, and loses it
//! with a stock, on a taunt, when another Kirby swallows him, and now and then when he is hit; the
//! star it leaves as is an item in the replay. His copied moves have states of their own, which
//! put right whatever was missed.

use super::super::twod::frames::{GameFrames, PlayerState, PlayerTrack};
use super::fighters::Fighter;
use super::wear::Cues;
use svr_render3d::copies::{KIRBY, move_of};
use svr_render3d::fighter::character_code;
use svr_render3d::wardrobe::Worn;

/// Swallowing with a fighter in the mouth: on the ground, in the air (`SpecialNDrink`).
const DRINKS: [std::ops::RangeInclusive<u16>; 2] = [367..=368, 378..=379];
/// `CaptureKirby`, `CaptureWaitKirby`: in his mouth.
const IN_MOUTH: std::ops::RangeInclusive<u16> = 288..=289;
/// `ThrownKirby`: swallowed.
const SWALLOWED: u16 = 292;
/// The taunts.
const TAUNTS: std::ops::RangeInclusive<u16> = 264..=265;
/// The last of the KO states.
const LAST_DEAD: u16 = 10;
/// The star an ability leaves as.
const STAR: u16 = 0x34;

/// Which ability from which frame index on.
type Abilities = Vec<(usize, Option<&'static str>)>;

/// Where abilities left as stars: frame index, x, y.
pub fn stars(game: &GameFrames) -> Vec<(usize, f32, f32)> {
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for (i, n) in (game.first..=game.last).enumerate() {
        for it in game.items(n) {
            if it.kind == STAR && !seen.contains(&it.spawn_id) {
                seen.push(it.spawn_id);
                out.push((i, it.x, it.y));
            }
        }
    }
    out
}

fn is_kirby(s: &PlayerState) -> bool {
    character_code(s.character) == Some(KIRBY)
}

/// The index of the state in `of` nearest to `(x, y)`.
fn nearest<'a>(of: impl Iterator<Item = (usize, &'a PlayerState)>, x: f32, y: f32) -> Option<usize> {
    let far = |s: &PlayerState| (s.x - x).hypot(s.y - y);
    of.min_by(|a, b| far(a.1).total_cmp(&far(b.1))).map(|(k, _)| k)
}

/// The abilities each of `players` has over the replay. `swallows(k, i)`: whether player `k`'s
/// script says on frame index `i` that the ability is his.
fn abilities(
    players: &[PlayerTrack],
    swallows: &dyn Fn(usize, usize) -> bool,
    stars: &[(usize, f32, f32)],
) -> Vec<Abilities> {
    let mut out: Vec<Abilities> = vec![Vec::new(); players.len()];
    let mut has: Vec<Option<&'static str>> = vec![None; players.len()];
    let frames = players.iter().map(PlayerTrack::len).max().unwrap_or(0);
    for i in 0..frames {
        let old = has.clone();
        for (k, t) in players.iter().enumerate() {
            let Some(s) = t.at(i) else {
                has[k] = None;
                continue;
            };
            if !is_kirby(s) {
                continue;
            }
            if let Some(code) = move_of(s.state) {
                has[k] = Some(code);
            } else if s.state <= LAST_DEAD || s.state == SWALLOWED || TAUNTS.contains(&s.state) {
                has[k] = None;
            } else if DRINKS.iter().any(|d| d.contains(&s.state)) && swallows(k, i) {
                // (he may have let go of it on this very frame)
                let held = |j: usize| {
                    let others = players.iter().enumerate().filter(|(o, _)| *o != k);
                    let held = others.filter_map(|(o, t)| Some((o, t.at(j)?)));
                    nearest(held.filter(|(_, p)| IN_MOUTH.contains(&p.state)), s.x, s.y)
                };
                let victim = i.checked_sub(1).and_then(held).or_else(|| held(i));
                if let Some((v, p)) = victim.and_then(|v| Some((v, players.get(v)?.first_state()?))) {
                    let p = players[v].at(i).unwrap_or(p);
                    has[k] = if is_kirby(p) {
                        old[v]
                    } else {
                        character_code(p.character)
                    };
                }
            }
        }
        for (_, x, y) in stars.iter().filter(|(n, ..)| *n == i) {
            let whose = players.iter().enumerate().filter(|(k, _)| old[*k].is_some());
            if let Some(k) = nearest(whose.filter_map(|(k, t)| Some((k, t.at(i)?))), *x, *y) {
                has[k] = None;
            }
        }
        for (out, has) in out.iter_mut().zip(&has) {
            if out.last().map_or(None, |(_, h)| *h) != *has {
                out.push((i, *has));
            }
        }
    }
    out
}

/// `worn` with the abilities `has` put on, `which` being the number of a fighter's.
fn put_on(worn: &[(usize, Worn)], has: &Abilities, which: &dyn Fn(&str) -> Option<u8>) -> Vec<(usize, Worn)> {
    let mut at: Vec<usize> = worn
        .iter()
        .map(|(i, _)| *i)
        .chain(has.iter().map(|(i, _)| *i))
        .collect();
    at.sort_unstable();
    at.dedup();
    at.into_iter()
        .filter_map(|i| {
            let k = worn.partition_point(|(n, _)| *n <= i);
            let mut w = worn.get(k.checked_sub(1)?)?.1.clone();
            let k = has.partition_point(|(n, _)| *n <= i);
            let code = k.checked_sub(1).and_then(|k| has.get(k)).and_then(|(_, c)| *c);
            w.copy = code.and_then(which);
            Some((i, w))
        })
        .collect()
}

/// Give the Kirbys among `fighters` the hats they have over the replay.
pub fn fit(fighters: &mut [Fighter], players: &[PlayerTrack], stars: &[(usize, f32, f32)]) {
    if fighters.iter().all(|f| f.assets.copies.is_empty()) {
        return;
    }
    let cues: Vec<(usize, Cues)> = fighters
        .iter()
        .filter(|f| f.assets.code == KIRBY)
        .map(|f| (f.track, f.cues.clone()))
        .collect();
    let swallows = |k: usize, i: usize| {
        let cues = cues.iter().find(|(t, _)| *t == k);
        cues.and_then(|(_, c)| c.var(0, i..=i))
            .is_some_and(|(_, v)| v != 0)
    };
    let has = abilities(players, &swallows, stars);
    for f in fighters.iter_mut().filter(|f| f.assets.code == KIRBY) {
        if let Some(has) = has.get(f.track).filter(|h| !h.is_empty()) {
            let copies = &f.assets.copies;
            let which = |code: &str| {
                let k = copies.iter().position(|c| c.code == code)?;
                u8::try_from(k).ok()
            };
            f.worn = put_on(&f.worn, has, &which);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOX: u8 = 2;
    const KB: u8 = 4;

    fn track(character: u8, states: &[u16]) -> PlayerTrack {
        PlayerTrack::for_tests(
            states
                .iter()
                .map(|&state| PlayerState {
                    present: true,
                    character,
                    state,
                    ..PlayerState::default()
                })
                .collect(),
        )
    }

    #[test]
    fn he_has_what_he_swallowed_until_he_taunts() {
        let players = [
            track(KB, &[14, 368, 368, 368, 14, 264, 14]),
            track(FOX, &[14, 289, 289, 292, 14, 14, 14]),
        ];
        let has = abilities(&players, &|k, i| (k, i) == (0, 3), &[]);
        assert_eq!(has[0], [(3, Some("Fx")), (5, None)]);
        assert!(has[1].is_empty());
        // a swallow that wasn't seen: his move tells
        let players = [track(KB, &[14, 423, 14, 0, 14]), track(FOX, &[14; 5])];
        let has = abilities(&players, &|_, _| false, &[]);
        assert_eq!(has[0], [(1, Some("Fx")), (3, None)]);
    }

    #[test]
    fn a_star_takes_it_away_and_another_kirby_takes_it_over() {
        let players = [track(KB, &[423, 14, 80, 80]), track(FOX, &[14; 4])];
        let has = abilities(&players, &|_, _| false, &[(2, 0.0, 0.0)]);
        assert_eq!(has[0], [(0, Some("Fx")), (2, None)]);
        let players = [track(KB, &[423, 289, 292]), track(KB, &[14, 368, 368])];
        let has = abilities(&players, &|k, i| (k, i) == (1, 2), &[]);
        assert_eq!(has[0], [(0, Some("Fx")), (2, None)]);
        assert_eq!(has[1], [(2, Some("Fx"))]);
    }

    #[test]
    fn hats_go_on_between_other_changes() {
        let w = |hidden| Worn {
            hidden,
            ..Worn::default()
        };
        let worn = [(0, w(false)), (10, w(true))];
        let on = put_on(&worn, &vec![(5, Some("Fx")), (12, None)], &|c| {
            (c == "Fx").then_some(3)
        });
        let got: Vec<_> = on.iter().map(|(i, w)| (*i, w.hidden, w.copy)).collect();
        assert_eq!(
            got,
            [
                (0, false, None),
                (5, false, Some(3)),
                (10, true, Some(3)),
                (12, true, None)
            ]
        );
    }
}
