//! The sounds the fighters' own code starts, not their scripts: blasters, needles, the Rollout's
//! rolling.

use super::super::super::twod::frames::{GameFrames, ItemState, PlayerState};
use super::super::puppets;
use super::{List, When, Who};
use std::f32::consts::PI;
use svr_core::Frame;
use svr_render3d::rollout;
use svr_render3d::sound::SoundId;
use svr_render3d::sound::cues::{id, track};

/// Item kinds: the blasters' shots and the blasters, Sheik's needles flying.
const SHOTS: [u16; 2] = [0x36, 0x37];
const NEEDLE: u16 = 0x4F;

/// An egg of Yoshi's breaks.
pub const EGG_BREAKS: SoundId = 280_088;

/// A blaster's sounds.
struct Blaster {
    /// Shooting to the right and to the left.
    shots: [SoundId; 2],
    /// Shooting in a throw, cocked, put away.
    thrown: SoundId,
    cocked: SoundId,
    away: SoundId,
}

const FOX: Blaster = Blaster {
    shots: [110_103, 110_106],
    thrown: 110_109,
    cocked: 110_085,
    away: 110_100,
};
const FALCO: Blaster = Blaster {
    shots: [100_099, 100_102],
    thrown: 100_105,
    cocked: 100_081,
    away: 100_096,
};

/// The throws with a blaster: backward, up and down.
const THROWS: std::ops::RangeInclusive<u16> = 220..=222;
const THROW_BACK: u16 = 220;

/// Items there on `n` that weren't a frame before.
fn new_items(game: &GameFrames, n: Frame) -> impl Iterator<Item = &ItemState> {
    let before = if n > game.first { game.items(n - 1) } else { &[] };
    let known = |it: &ItemState| {
        before
            .iter()
            .any(|b| (b.kind, b.spawn_id) == (it.kind, it.spawn_id))
    };
    game.items(n).iter().filter(move |it| !known(it))
}

/// What the code of fighter `code` starts in `state` once its script sets variable `idx` to
/// `value`: a voice or not, on which track (0: none).
pub fn on_var(code: &str, state: u16, right: bool, idx: u8, value: u32) -> &'static [(u8, SoundId)] {
    let special = state > 340;
    let shoots = SHOOTING.contains(&state);
    match (code, idx, value) {
        ("Fx", 2, 1..) if shoots && right => &[(0, FOX.shots[0])],
        ("Fx", 2, 1..) if shoots => &[(0, FOX.shots[1])],
        ("Fc", 2, 1..) if shoots && right => &[(0, FALCO.shots[0])],
        ("Fc", 2, 1..) if shoots => &[(0, FALCO.shots[1])],
        ("Fx", 3, 1) if special || THROWS.contains(&state) => &[(0, FOX.cocked)],
        ("Fc", 3, 1) if special || THROWS.contains(&state) => &[(0, FALCO.cocked)],
        ("Fx", 1, 2) if THROWS.contains(&state) => &[(0, FOX.away)],
        ("Fc", 1, 2) if THROWS.contains(&state) => &[(0, FALCO.away)],
        ("Pk", 0, 1) if matches!(state, 341 | 342) => &[(0, 240_076)],
        ("Pc", 0, 1) if matches!(state, 341 | 342) => &[(0, 230_067)],
        // the ice shot, and the blizzard
        ("Pp" | "Nn", 0, 1) if matches!(state, 341 | 342) => &[(0, 130_021)],
        ("Pp", 0, 2) if matches!(state, 341 | 342) => &[(track::VOICE, 130_141), (0, 130_024)],
        ("Nn", 0, 2) if matches!(state, 341 | 342) => &[(track::VOICE, 130_090), (0, 130_024)],
        ("Pp", 0, 1) if special => &[(track::VOICE, 130_114), (track::ACTION, 130_027)],
        ("Nn", 0, 1) if special => &[(track::VOICE, 130_063), (track::ACTION, 130_030)],
        _ => &[],
    }
}

/// What the code of fighter `code` starts as it goes from action `before` to `state`.
pub fn on_entry(code: &str, before: u16, state: u16) -> &'static [(u8, SoundId)] {
    match (code, state) {
        // out of the Vanish
        // (their shields are no common ones)
        ("Ys", 341 | 345) => &[(0, id::SHIELD_UP)],
        // the hookshot goes out
        ("Lk", 213) if before == 212 => &[(0, 160_073)],
        ("Cl", 213) if before == 212 => &[(0, 70_073)],
        ("Sk", 357 | 359) if before + 1 == state => &[(0, 115)],
        ("Gw", 373 | 374) if before != 373 && before != 374 => &[(track::ACTION, 290_066)],
        _ => &[],
    }
}

/// Whether fighter `code` cocks the blaster it has out only once: until it is put away.
pub fn cocks(code: &str, id: SoundId) -> bool {
    matches!((code, id), ("Fx", 110_085) | ("Fc", 100_081))
}

/// The states with the blaster out, but for the throws.
pub const BLASTER: std::ops::RangeInclusive<u16> = 341..=346;

/// The sounds of `who`, by its states (`state`, none when it isn't there).
pub fn sounds(who: &Who, game: &GameFrames, state: &impl Fn(Frame) -> Option<PlayerState>, out: &mut List) {
    match who.fighter.assets.code.as_str() {
        "Fx" => blaster(&FOX, who, game, state, out),
        "Fc" => blaster(&FALCO, who, game, state, out),
        "Sk" => needles(who, game, state, out),
        "Pr" => rolling(who, game, state, out),
        "Ns" => yo_yo(who, game, state, out),
        "Kp" => flames(game, state, out),
        _ => {}
    }
}

/// Ness's down smash: the yo-yo goes out and comes back, at these ages of it.
const YO_YO: u16 = 345;
const YO_YO_GOES: [(f32, SoundId); 2] = [(5.0, 210_093), (44.0, 210_096)];

fn yo_yo(who: &Who, game: &GameFrames, state: &impl Fn(Frame) -> Option<PlayerState>, out: &mut List) {
    for n in game.first..=game.last {
        let (Some(now), Some(b)) = (state(n), state(n - 1)) else {
            continue;
        };
        if now.state != YO_YO || b.state != YO_YO {
            continue;
        }
        for (age, id) in YO_YO_GOES {
            if b.state_age < age && now.state_age >= age {
                who.say(out, n, When::Rest, track::ACTION, id);
            }
        }
    }
}

/// Bowser breathing fire, on the ground and in the air; so many frames from one sound to the next.
const BREATHING: [u16; 2] = [342, 345];
const FLAMES: SoundId = 150_053;
const FLAMES_EVERY: Frame = 9;

fn flames(game: &GameFrames, state: &impl Fn(Frame) -> Option<PlayerState>, out: &mut List) {
    let mut since: Option<Frame> = None;
    for n in game.first..=game.last {
        if !state(n).is_some_and(|s| BREATHING.contains(&s.state)) {
            since = None;
            continue;
        }
        let begun = *since.get_or_insert(n);
        if (n - begun) % FLAMES_EVERY == 0 {
            out.plain(n, When::Rest, FLAMES);
        }
    }
}

/// Samus gathering her shot, by how far it is charged.
const GATHERS: u16 = 344;

/// What Samus's charge sounds like once its script asks for it, charged to `share` of the whole.
pub fn gathering(code: &str, state: u16, idx: u8, value: u32, share: f32) -> Option<SoundId> {
    let asks = code == "Ss" && state == GATHERS && idx == 2 && value != 0;
    asks.then(|| 260_006 + 3 * ((5.0 * share) as u32).min(4))
}

/// Shooting the blaster, on the ground and in the air.
const SHOOTING: [u16; 2] = [342, 345];

fn blaster(
    own: &Blaster,
    who: &Who,
    game: &GameFrames,
    state: &impl Fn(Frame) -> Option<PlayerState>,
    out: &mut List,
) {
    let mine = |it: &ItemState| it.owner.is_none_or(|o| u32::from(o) == u32::from(who.port));
    for n in game.first..=game.last {
        let Some(now) = state(n) else { continue };
        // (of a throw, or as one lands from shooting; the others' scripts tell)
        let shot = || new_items(game, n).any(|it| SHOTS.contains(&it.kind) && mine(it));
        let right = now.facing > 0.0;
        let landing =
            !SHOOTING.contains(&now.state) && state(n - 1).is_some_and(|b| SHOOTING.contains(&b.state));
        if landing && shot() {
            out.plain(n, When::Rest, own.shots[usize::from(!right)]);
        }
        if THROWS.contains(&now.state) && shot() {
            let back = own.shots[usize::from(right)];
            let id = if now.state == THROW_BACK { back } else { own.thrown };
            out.plain(n, When::Rest, id);
        }
    }
}

/// Sheik gathering needles, on the ground and in the air.
const GATHERING: [u16; 2] = [342, 346];

fn needles(who: &Who, game: &GameFrames, state: &impl Fn(Frame) -> Option<PlayerState>, out: &mut List) {
    let mine = |it: &ItemState| it.owner.is_none_or(|o| u32::from(o) == u32::from(who.port));
    for n in game.first..=game.last {
        let (Some(now), Some(b)) = (state(n), state(n - 1)) else {
            continue;
        };
        let round = GATHERING.contains(&now.state) && GATHERING.contains(&b.state) && b.state_age == 0.0;
        let full = usize::try_from(n - 1 - game.first).is_ok_and(|i| who.fighter.cues.full(i).is_some());
        if round && !full {
            out.plain(n, When::Rest, 270_134);
        }
        let thrown = new_items(game, n).filter(|it| it.kind == NEEDLE && it.state == 0 && mine(it));
        for _ in thrown {
            out.plain(n, When::Rest, 270_140);
        }
    }
}

/// Rolling round once, on the ground and in the air.
const ROLLS: [SoundId; 2] = [250_064, 250_067];
/// Let go, or turning round: from these states to those.
const LET_GO: SoundId = 250_073;
const LETS_GO: [([u16; 2], [u16; 2]); 4] = [
    ([348, 349], [350, 350]),
    ([350, 350], [351, 351]),
    ([356, 357], [358, 358]),
    ([358, 358], [359, 359]),
];

fn rolling(who: &Who, game: &GameFrames, state: &impl Fn(Frame) -> Option<PlayerState>, out: &mut List) {
    let f = who.fighter;
    let code = f.assets.code.as_str();
    let Some(track) = game.players.get(f.track) else {
        return;
    };
    let angle = |n: Frame| {
        let i = usize::try_from(n - game.first).ok()?;
        puppets::rolling(f, track, i).map(|b| b.angle)
    };
    let mut last = [None; 2];
    for n in game.first..=game.last {
        let now = state(n).filter(|s| rollout::in_move(code, s.state));
        if now.is_none() {
            last = [None; 2];
            continue;
        }
        let ball = angle(n);
        if let (Some(s), Some(b)) = (now, state(n - 1)) {
            if s.state != b.state && LETS_GO.iter().any(|(_, to)| to.contains(&s.state)) {
                let starts = LETS_GO
                    .iter()
                    .any(|(from, to)| from.contains(&b.state) && to.contains(&s.state));
                if starts {
                    out.plain(n, When::Rest, LET_GO);
                }
            }
            let round = match last {
                [_, None] => false,
                // (from where it starts)
                [None | Some(0.0), Some(_)] => true,
                [Some(a), Some(b)] => f32::abs(b - a) > PI,
            };
            if round && s.hitlag <= 0.0 {
                let id = ROLLS[usize::from(b.airborne)];
                who.say(out, n, When::Rest, track::ACTION, id);
            }
        }
        last = [last[1], ball];
    }
}
