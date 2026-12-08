//! Input counts: button presses, stick and trigger movements.
//!
//! Ported from slippi-js v9.1.3 (`src/common/stats/inputs.ts`), <https://github.com/project-slippi/slippi-js>,
//! © Project Slippi contributors, LGPL-3.0-or-later; this port is distributed under GPL-3.0-or-later.

use super::{Game, singles_permutations};
use svr_core::consts::FIRST_PLAYABLE_FRAME;

/// One player's inputs (slippi-js `PlayerInput`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlayerInputs {
    pub player_index: u8,
    pub opponent_index: u8,
    pub input_count: u32,
    pub joystick_input_count: u32,
    pub cstick_input_count: u32,
    pub button_input_count: u32,
    pub trigger_input_count: u32,
}

/// Stick regions: the dead zone, four diagonals, four directions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Region {
    DeadZone,
    NE,
    SE,
    SW,
    NW,
    N,
    E,
    S,
    W,
}

/// Compared in f64 like JavaScript does (the stick values are f32 in the replay).
const STICK_THRESHOLD: f64 = 0.2875;
const TRIGGER_THRESHOLD: f64 = 0.3;

fn region([x, y]: [f32; 2]) -> Region {
    let (x, y) = (f64::from(x), f64::from(y));
    let t = STICK_THRESHOLD;
    if x >= t && y >= t {
        Region::NE
    } else if x >= t && y <= -t {
        Region::SE
    } else if x <= -t && y <= -t {
        Region::SW
    } else if x <= -t && y >= t {
        Region::NW
    } else if y >= t {
        Region::N
    } else if x >= t {
        Region::E
    } else if y <= -t {
        Region::S
    } else if x <= -t {
        Region::W
    } else {
        Region::DeadZone
    }
}

pub fn compute(game: &Game) -> Vec<PlayerInputs> {
    let perms = singles_permutations(game);
    let mut out: Vec<PlayerInputs> = perms
        .iter()
        .map(|&(player_index, opponent_index)| PlayerInputs {
            player_index,
            opponent_index,
            ..PlayerInputs::default()
        })
        .collect();

    for (i, frame) in game.frames.iter().enumerate() {
        // Inputs before the game starts ("GO!") don't count.
        if frame.frame < FIRST_PLAYABLE_FRAME {
            continue;
        }
        let Some(prev) = i.checked_sub(1).and_then(|p| game.frames.get(p)) else {
            continue;
        };
        for s in &mut out {
            let (Some(now), Some(before)) = (frame.player(s.player_index), prev.player(s.player_index))
            else {
                continue;
            };
            let (now, before) = (now.pre, before.pre);

            // Buttons that went from released to pressed.
            let pressed = (!before.buttons & now.buttons & 0xfff).count_ones();
            s.input_count += pressed;
            s.button_input_count += pressed;

            // A stick moving into another region (but not back to the dead zone).
            let r = region(now.joystick);
            if r != region(before.joystick) && r != Region::DeadZone {
                s.input_count += 1;
                s.joystick_input_count += 1;
            }
            let r = region(now.cstick);
            if r != region(before.cstick) && r != Region::DeadZone {
                s.input_count += 1;
                s.cstick_input_count += 1;
            }

            // A trigger pressed past 0.3.
            for k in 0..2 {
                if f64::from(before.triggers[k]) < TRIGGER_THRESHOLD
                    && f64::from(now.triggers[k]) >= TRIGGER_THRESHOLD
                {
                    s.input_count += 1;
                    s.trigger_input_count += 1;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stick_regions() {
        assert_eq!(region([0.0, 0.0]), Region::DeadZone);
        assert_eq!(region([0.3, 0.3]), Region::NE);
        // 0.2875 as f32 is just below 0.2875 as f64; slippi-js compares in f64 too.
        assert_eq!(region([0.2875, 0.2875]), Region::DeadZone);
        assert_eq!(region([0.0, -1.0]), Region::S);
        assert_eq!(region([-0.5, 0.1]), Region::W);
        assert_eq!(region([0.28, 0.0]), Region::DeadZone);
    }
}
