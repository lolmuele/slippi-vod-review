//! Jigglypuff's Rollout and Kirby's copy of it: how far round the ball has rolled and how flat
//! a landing presses it, neither of which the replay records. Worked out from the move's frames
//! as the game does it (from the Melee decompilation, `ftpurinspecialn.c`; our own code): the
//! charge builds up a spin that the roll then uses up. Yoshi's Egg Roll goes the same way, as far
//! as he moves (`ftyoshispecials.c`).

use crate::fighter::FighterAssets;
use std::f32::consts::TAU;

/// The first of the move's action states, and where its numbers start among the fighter's
/// special attributes.
fn place(code: &str) -> Option<(u16, u16)> {
    match code {
        "Pr" => Some((346, 0)),
        "Kb" => Some((475, 0x280)),
        _ => None,
    }
}

/// What an action state of the move is (each on the ground, then in the air).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Start,
    Charge,
    Roll,
    Turn,
    End,
    Hit,
}

fn step(code: &str, state: u16) -> Option<(Step, bool)> {
    let (first, _) = place(code)?;
    let n = state.checked_sub(first)?;
    let air = (8..16).contains(&n);
    let step = match n {
        0 | 1 | 8 | 9 => Step::Start,
        2 | 3 | 10 | 11 => Step::Charge,
        4 | 12 => Step::Roll,
        5 | 13 => Step::Turn,
        6 | 7 | 14 | 15 => Step::End,
        16 => Step::Hit,
        _ => return None,
    };
    Some((step, air))
}

/// Whether the fighter is part of the move in `state`.
pub fn in_move(code: &str, state: u16) -> bool {
    step(code, state).is_some()
}

/// Whether the ball is always drawn from the same side in `state`, whichever way it goes (the
/// rolling itself shows the way).
pub fn one_sided(code: &str, state: u16) -> bool {
    step(code, state).is_some_and(|(s, _)| !matches!(s, Step::Start | Step::End))
}

/// Whether `state`, after `before`, is one the move's input, physics or hits start, after the
/// frame's animations: its age is 0 all along (its animation stands still), so it doesn't tell.
pub fn begins_late(code: &str, before: u16, state: u16) -> bool {
    if code == "Ys" {
        return matches!(state, EGG_ROLLS | EGG_TURNS | EGG_BOUNCES) && before != *EGG.start();
    }
    let is = step(code, state);
    is.is_some_and(|(s, _)| matches!(s, Step::Roll | Step::Turn | Step::Hit))
}

/// Whether the one turning round in `before` only faces the other way after the first commands of
/// the script of `state` have run.
pub fn faces_after(code: &str, before: u16, state: u16) -> bool {
    match code {
        "Pr" => matches!((before, state), (351, 350) | (359, 358)),
        "Kb" => matches!((before, state), (480, 479) | (488, 487)),
        "Ys" => before == EGG_TURNS && matches!(state, EGG_ROLLS | EGG_BOUNCES),
        _ => false,
    }
}

/// Whether the ball, rolling in `state` and `moved` that far on a frame, is too slow to hit: its
/// flashing ends with the hits, until it rolls anew.
pub fn too_slow(f: &FighterAssets, state: u16, moved: f32) -> bool {
    let rolls = step(&f.code, state).is_some_and(|(s, _)| s == Step::Roll);
    let least = place(&f.code).and_then(|(_, at)| f.special_attribute(at + 0xcc));
    rolls && least.is_some_and(|l| moved.abs() < l)
}

/// The move's numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Numbers {
    /// The spin to begin with, at most, what a frame of charging adds, and how far a frame of
    /// charging turns for each of it (degrees).
    pub spin: f32,
    pub most: f32,
    pub charge: f32,
    pub charging: f32,
    /// What a frame of rolling uses up, and how far it turns for each of it (a fifth of
    /// degrees); in the air that much of it.
    pub used: f32,
    pub rolling: f32,
    pub in_air: f32,
    /// How far a frame of turning round turns it (a fifth of radians).
    pub turning: f32,
    /// What a wall leaves of the spin.
    pub wall: f32,
}

impl Numbers {
    pub fn of(f: &FighterAssets) -> Option<Numbers> {
        let (_, at) = place(&f.code)?;
        let get = |k: u16| f.special_attribute(at + k).filter(|v| v.is_finite());
        Some(Numbers {
            spin: get(0xa0)?,
            most: get(0xa4)?,
            charge: get(0xa8)?,
            charging: get(0xac)?,
            used: get(0xb4)?,
            rolling: get(0x98)?,
            in_air: get(0xbc)?,
            turning: get(0x6c)?,
            wall: get(0xd4)?,
        })
    }
}

/// One frame of the move, as the replay has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    pub state: u16,
    pub facing: f32,
    pub x: f32,
    /// The sideways speed in the air, and the upward speed.
    pub speed: f32,
    pub up: f32,
    /// The stick held to the side.
    pub stick: f32,
    /// In hitlag, as the frame's animations ran.
    pub frozen: bool,
}

/// How much taller and longer the ball is on the frames after it touched the ground.
const PRESSED: [[f32; 2]; 4] = [[0.65, 1.1], [0.7, 1.35], [0.8, 1.3], [1.0, 1.2]];

/// The ball on one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Ball {
    /// How far it has rolled (0 to 2π): the x rotation of its `YRotN` part.
    pub angle: f32,
    /// How tall and long it is.
    pub size: Option<[f32; 2]>,
    /// Turning round, Yoshi's egg leans to a side (the z rotation of its `XRotN` part) and
    /// swings round about the vertical (π/2: to the right).
    pub turn: Option<Turning>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Turning {
    pub lean: f32,
    pub way: f32,
}

/// The size `t` frames after it touched the ground.
fn pressed(t: Option<usize>) -> Option<[f32; 2]> {
    PRESSED.get(t?.checked_sub(1)?).copied()
}

/// The ball after `frames` of the move of fighter `code`, the first the one it starts on.
/// `None` when the last one doesn't show it.
pub fn ball(code: &str, n: &Numbers, frames: impl IntoIterator<Item = Moment>) -> Option<Ball> {
    let mut frames = frames.into_iter();
    let mut before = frames.next()?;
    let mut last = step(code, before.state)?;
    let mut spin = n.spin;
    let mut angle = 0.0f32;
    let mut way = before.facing.signum();
    // frames since it touched the ground, and whether it did on the last frame
    let mut touched: Option<usize> = None;
    let mut bounced = false;
    // it hit someone and stands still: the game shows its animation's own turn until it moves
    let mut stopped = false;
    for now in frames {
        let this = step(code, now.state)?;
        stopped = this.0 == Step::Hit && (last.0 != Step::Hit || stopped && now.frozen);
        if !now.frozen {
            let air = if last.1 { n.in_air } else { 1.0 };
            let moved = now.x - before.x;
            // the way it goes: it moves so on this frame, but was turned on the last one
            let goes = if moved.abs() > 0.01 { moved.signum() } else { way };
            match last.0 {
                Step::Charge => {
                    spin = (spin + n.charge).min(n.most);
                    angle += way * spin * n.charging.to_radians();
                }
                Step::Roll => {
                    if goes != way && this.0 != Step::Turn && !bounced {
                        spin = (spin * n.wall).max(0.0);
                    }
                    if this.0 != Step::Turn {
                        way = goes;
                    }
                    angle += way * 0.2 * n.rolling * spin.to_radians() * air;
                }
                // (from the way it went to the other)
                Step::Turn => {
                    angle -= way * 0.2 * n.turning * air;
                    if this.0 == Step::Roll {
                        way = -way;
                    }
                }
                // (bouncing back off whom it hit)
                Step::Hit => angle -= way * 0.2 * n.turning * n.in_air,
                Step::Start | Step::End => {}
            }
            angle = angle.rem_euclid(TAU);
            if this.0 == Step::Roll {
                spin -= n.used;
            }
            touched = touched.map(|t| t + 1);
            bounced = last == (Step::Roll, true)
                && match this {
                    (Step::Roll, false) => true,
                    (Step::Roll, true) => now.up > before.up + 0.01,
                    _ => false,
                };
            if bounced {
                touched = Some(0);
            }
        }
        (before, last) = (now, this);
    }
    let rolls = matches!(last.0, Step::Charge | Step::Roll | Step::Turn | Step::Hit);
    rolls.then_some(Ball {
        angle: if stopped { 0.0 } else { angle },
        size: pressed(touched),
        turn: None,
    })
}

/// The action states of Yoshi's Egg Roll: he gets in (on the ground), rolls, turns round, gets
/// out; gets in (in the air), falls, bounces, gets out.
pub const EGG: std::ops::RangeInclusive<u16> = 356..=363;
const EGG_ROLLS: u16 = 357;
const EGG_TURNS: u16 = 358;
const EGG_FALLS: u16 = 361;
const EGG_BOUNCES: u16 = 362;

/// The Egg Roll's numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EggNumbers {
    /// How far a frame turns it: falling (30ths of half a turn), turning round, and for each
    /// unit of speed (25ths of a turn).
    pub falling: f32,
    pub turning: f32,
    pub rolling: f32,
    /// How far the stick has to be held for a bounce to take its speed from it, and that speed.
    pub stick: f32,
    pub steered: f32,
    /// How far it leans as it turns round.
    pub lean: f32,
}

impl EggNumbers {
    pub fn of(f: &FighterAssets) -> Option<EggNumbers> {
        let get = |k: u16| f.special_attribute(k).filter(|v| v.is_finite());
        Some(EggNumbers {
            falling: get(0x60)?,
            turning: get(0xa0)?,
            rolling: get(0xd8)?,
            stick: get(0x9c)?,
            steered: get(0xbc)?,
            lean: get(0xe4)?,
        })
    }
}

/// How fast it still goes back when it has turned round, of the speed it came with.
const TURNED_AT: f32 = 0.7;

/// Yoshi's egg after `frames` of the move, the first the one it starts on. `None` when the last
/// one doesn't roll.
pub fn egg(n: &EggNumbers, frames: impl IntoIterator<Item = Moment>) -> Option<Ball> {
    let mut frames = frames.into_iter();
    let mut before = frames.next()?;
    let mut angle = 0.0f32;
    // the speed it rolls at (in the air: as when it left the ground), and its way on the last frame
    let mut speed = 0.0f32;
    let mut went = 0.0f32;
    // what it came with as it began to turn
    let mut came = 0.0f32;
    let mut turn = None;
    let mut touched: Option<usize> = None;
    for now in frames {
        let moved = now.x - before.x;
        if !now.frozen {
            let of_speed = TAU / 25.0 * n.rolling * speed.abs();
            turn = None;
            match before.state {
                EGG_ROLLS | EGG_BOUNCES => angle += of_speed,
                EGG_FALLS => angle += std::f32::consts::PI / 30.0 * n.falling,
                EGG_TURNS => {
                    angle += TAU / 25.0 * n.turning;
                    if now.state == EGG_TURNS && came != 0.0 {
                        let back = went * came < 0.0;
                        let full = came.abs() * if back { TURNED_AT } else { 1.0 };
                        let slowed = if back { went.abs() } else { -went.abs() } + came.abs();
                        let start = if came > 0.0 { 0.25 } else { 0.75 } * TAU;
                        turn = Some(Turning {
                            lean: n.lean.abs() * went.abs() / full - n.lean,
                            way: start + slowed / ((1.0 + TURNED_AT) * came.abs()) * std::f32::consts::PI,
                        });
                    }
                }
                _ => {}
            }
            touched = touched.map(|t| t + 1);
            let up = now.state == EGG_BOUNCES && before.state == EGG_BOUNCES && now.up > before.up + 0.01;
            let lands = now.state != before.state && matches!(before.state, EGG_FALLS | EGG_BOUNCES);
            if up || lands && matches!(now.state, EGG_ROLLS | EGG_BOUNCES) {
                touched = Some(0);
            }
            match now.state {
                EGG_TURNS if before.state != EGG_TURNS => came = moved,
                EGG_ROLLS | EGG_TURNS => speed = moved,
                EGG_BOUNCES if before.state == EGG_FALLS => speed = now.speed,
                EGG_BOUNCES if up && now.stick.abs() > n.stick => speed = n.steered * now.stick,
                _ => {}
            }
            if now.state == EGG_ROLLS && before.state == EGG_BOUNCES {
                angle += of_speed;
            }
            went = moved;
            angle = angle.rem_euclid(TAU);
        }
        before = now;
    }
    let rolls = matches!(before.state, EGG_ROLLS | EGG_TURNS | EGG_FALLS | EGG_BOUNCES);
    rolls.then_some(Ball {
        angle,
        size: pressed(touched),
        turn,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const N: Numbers = Numbers {
        spin: 10.0,
        most: 30.0,
        charge: 10.0,
        charging: 1.0,
        used: 1.0,
        rolling: 5.0,
        in_air: 0.5,
        turning: 0.5,
        wall: 0.5,
    };

    fn at(state: u16, x: f32, up: f32) -> Moment {
        Moment {
            state,
            facing: 1.0,
            x,
            speed: 1.0,
            up,
            stick: 0.0,
            frozen: false,
        }
    }

    fn degrees(frames: &[Moment]) -> f32 {
        ball("Pr", &N, frames.iter().copied()).unwrap().angle.to_degrees()
    }

    #[test]
    fn charging_spins_it_faster_and_rolling_uses_it_up() {
        let mut f = vec![at(346, 0.0, 0.0), at(348, 0.0, 0.0)];
        assert_eq!(degrees(&f), 0.0);
        f.push(at(348, 0.0, 0.0));
        assert!((degrees(&f) - 20.0).abs() < 1e-3);
        f.push(at(349, 0.0, 0.0));
        f.push(at(350, 1.0, 0.0));
        // 20 + 30 + 30, then 29 are left
        assert!((degrees(&f) - 80.0).abs() < 1e-3);
        f.push(at(350, 2.0, 0.0));
        assert!((degrees(&f) - 109.0).abs() < 1e-3);
        // off a wall: back, with half the spin (28 left)
        f.push(at(350, 1.0, 0.0));
        assert!((degrees(&f) - 95.0).abs() < 1e-3, "{}", degrees(&f));
    }

    #[test]
    fn a_landing_presses_it() {
        let mut f = vec![at(346, 0.0, 0.0), at(358, 1.0, -1.0), at(358, 2.0, 1.0)];
        let size = |f: &[Moment]| ball("Pr", &N, f.iter().copied()).unwrap().size;
        assert_eq!(size(&f), None);
        for (k, pressed) in PRESSED.into_iter().enumerate() {
            f.push(at(358, 3.0 + k as f32, 0.9 - k as f32 * 0.1));
            assert_eq!(size(&f), Some(pressed));
        }
        f.push(at(358, 8.0, 0.4));
        assert_eq!(size(&f), None);
    }

    #[test]
    fn an_egg_rolls_as_far_as_it_moves() {
        let n = EggNumbers {
            falling: 1.0,
            turning: 1.0,
            rolling: 0.5,
            stick: 0.5,
            steered: 2.0,
            lean: 0.4,
        };
        let turned = |f: &[Moment]| egg(&n, f.iter().copied()).unwrap();
        // two units a frame: a 25th of a turn from the second on
        let mut f = vec![at(356, 0.0, 0.0), at(357, 2.0, 0.0), at(357, 4.0, 0.0)];
        assert!((turned(&f).angle - TAU / 25.0).abs() < 1e-5);
        assert_eq!(turned(&f).turn, None);
        // it turns round: from the right, by way of the back, to the left
        f.extend([at(358, 6.0, 0.0), at(358, 8.0, 0.0)]);
        let t = turned(&f).turn.unwrap();
        assert!(t.lean.abs() < 1e-5 && (t.way - TAU / 4.0).abs() < 1e-5, "{t:?}");
        f.extend([at(358, 8.0, 0.0), at(358, 6.6, 0.0), at(358, 5.0, 0.0)]);
        let t = turned(&f).turn.unwrap();
        assert!(t.lean.abs() < 1e-4 && (t.way - TAU * 0.75).abs() < 1e-4, "{t:?}");
        // out of the air it is pressed
        let f = [
            at(360, 0.0, 0.0),
            at(361, 1.0, -1.0),
            at(357, 2.0, 0.0),
            at(357, 3.0, 0.0),
        ];
        assert_eq!(turned(&f).size, Some(PRESSED[0]));
        assert_eq!(egg(&n, [at(356, 0.0, 0.0), at(359, 0.0, 0.0)]), None);
    }

    #[test]
    fn only_the_move() {
        assert!(in_move("Pr", 362) && !in_move("Pr", 363) && !in_move("Fx", 350));
        assert!(begins_late("Pr", 348, 350) && !begins_late("Pr", 346, 348) && !begins_late("Fx", 348, 350));
        assert!(in_move("Kb", 475) && one_sided("Kb", 491) && !one_sided("Kb", 481));
        assert_eq!(ball("Pr", &N, [at(346, 0.0, 0.0)]), None);
        assert_eq!(ball("Pr", &N, [at(346, 0.0, 0.0), at(14, 0.0, 0.0)]), None);
        assert_eq!(ball("Pr", &N, []), None);
    }
}
