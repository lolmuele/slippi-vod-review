//! The gusts fighters' actions make, which move everyone's hair, capes and skirts ([`crate::sway`]).
//!
//! The game's own code starts them (`lb_800119DC`'s callers, read in the decompilation; the table
//! is ours), or an action's script does ([`Event::Gust`]).

use crate::script::Event;
use crate::sway::Wind;
use glam::Vec3;

/// `AppealSR`, `AppealSL`.
const TAUNTS: [u16; 2] = [264, 265];
/// Common part numbers: the root and the hip.
const TOP: u8 = 0;
const HIP: u8 = 4;
/// How fast most pulse (radians a frame).
const PULSE: f32 = std::f32::consts::FRAC_PI_3;

/// A gust as an action starts it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gust {
    /// The part it comes from: a common bone number, or the model's own with `own_part`.
    pub part: u8,
    pub own_part: bool,
    /// An offset in the part's space, and one ahead of the fighter.
    pub offset: [f32; 2],
    pub ahead: f32,
    pub strength: f32,
    /// What it loses a frame.
    pub decay: f32,
    pub pulse: f32,
    pub frames: i32,
}

/// The gust of a bomb going off, and of most other explosions.
pub const EXPLOSION: Gust = common(TOP, 1.0, 0.02, 120);

const fn common(part: u8, strength: f32, decay: f32, frames: i32) -> Gust {
    Gust {
        part,
        own_part: false,
        offset: [0.0; 2],
        ahead: 0.0,
        strength,
        decay,
        pulse: PULSE,
        frames,
    }
}

impl Gust {
    /// The wind `age` frames after it began at `at`; `None` when it is over.
    pub fn wind(&self, at: Vec3, age: i32) -> Option<Wind> {
        Wind::blast(at, self.strength, self.decay, self.pulse, self.frames, age)
    }
}

/// What a fighter does on a frame.
#[derive(Clone, Copy, Debug)]
pub struct Doing<'a> {
    /// Its character's code (as in its file names).
    pub code: &'a str,
    pub state: u16,
    /// Whether the action starts here.
    pub starts: bool,
    /// The action's frame, and the one on the frame before (`None`: it starts).
    pub age: f32,
    pub from: Option<f32>,
    /// Frames since the action (with its loops) began.
    pub since: i32,
    pub events: &'a [Event],
}

/// The gusts that start.
pub fn started(d: &Doing) -> Vec<Gust> {
    let mut out = Vec::new();
    let passes = |f: f32| d.age >= f && d.from.is_none_or(|b| b < f);
    let own = match (d.code, d.state) {
        // Zelda's teleport, and the transformations
        ("Zd", 349 | 352) if d.starts => Some(common(HIP, 1.5, 0.02, 120)),
        ("Zd", 355 | 357) | ("Sk", 361 | 363) if d.starts => Some(common(TOP, 0.4, 0.003, 120)),
        // the shine sending something back
        ("Fx" | "Fc", 362 | 367) if d.starts => Some(common(HIP, 3.0, 0.1, 120)),
        // a counter
        ("Ms" | "Fe", 370 | 372) if d.starts => Some(common(HIP, 0.9, 0.02, 120)),
        // Shield Breaker / Flare Blade: held, and let go
        ("Ms" | "Fe", 342 | 346) if d.since % 30 == 0 => Some(common(HIP, 0.5, 0.05, 10)),
        ("Ms" | "Fe", 343 | 344 | 347 | 348) if passes(9.0) => Some(common(HIP, 0.9, 0.02, 120)),
        ("Gn", s) if TAUNTS.contains(&s) && d.starts => Some(common(TOP, 1.0, 0.003, 80)),
        // the Warlock Punch, on every other frame
        ("Gn", 347 | 348) if d.age as i32 & 1 == 1 => match d.age as i32 {
            16..=50 => Some(Gust {
                pulse: 0.0,
                ..common(TOP, 2.0, 2.0, 2)
            }),
            51..=68 => Some(Gust {
                pulse: 0.0,
                ..common(TOP, 4.0, 4.0, 2)
            }),
            _ => None,
        },
        _ => None,
    };
    out.extend(own);
    for e in d.events {
        match *e {
            // Mario's (the Doctor's) cape swung
            Event::Var { idx: 0, value: 1 } if d.code == "Mr" || d.code == "Dr" => {
                let (strength, decay) = match d.state {
                    345 => (0.9, 0.02),
                    346 => (3.0, 0.1),
                    _ => continue,
                };
                out.push(Gust {
                    ahead: 3.0,
                    ..common(HIP, strength, decay, 120)
                });
            }
            Event::Gust {
                part,
                offset,
                strength,
                decay,
                pulse,
                frames,
            } => out.push(Gust {
                part,
                own_part: true,
                offset,
                ahead: 0.0,
                strength,
                decay,
                pulse,
                frames: if frames < 0 { 120 } else { i32::from(frames) },
            }),
            _ => {}
        }
    }
    out
}

/// Whispy's wind on Dream Land `since` frames after the replay recorded that he blows (from the
/// 46th frame of his blowing on): a new breath every ten frames, each of them for fifteen.
pub fn whispy_breaths(since: i32) -> usize {
    (0..27)
        .map(|k| since - (4 + 10 * k))
        .filter(|age| (0..15).contains(age))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doing(code: &str, state: u16) -> Doing<'_> {
        Doing {
            code,
            state,
            starts: true,
            age: 0.0,
            from: None,
            since: 0,
            events: &[],
        }
    }

    #[test]
    fn actions_start_gusts_once() {
        let d = doing("Zd", 349);
        assert_eq!(started(&d), [common(HIP, 1.5, 0.02, 120)]);
        assert!(started(&Doing { starts: false, ..d }).is_empty());
        assert!(started(&doing("Mr", 349)).is_empty());
    }

    #[test]
    fn some_wait_for_a_frame() {
        let d = Doing {
            starts: false,
            age: 9.0,
            from: Some(8.0),
            since: 9,
            ..doing("Ms", 343)
        };
        assert_eq!(started(&d).len(), 1);
        let on = Doing {
            age: 10.0,
            from: Some(9.0),
            ..d
        };
        assert!(started(&on).is_empty());
        let punch = |age: f32| Doing {
            starts: false,
            age,
            from: Some(age - 1.0),
            ..doing("Gn", 347)
        };
        assert!(started(&punch(18.0)).is_empty());
        assert_eq!(started(&punch(17.0))[0].strength, 2.0);
        assert_eq!(started(&punch(51.0))[0].strength, 4.0);
    }

    #[test]
    fn scripts_start_gusts() {
        let events = [
            Event::Var { idx: 0, value: 1 },
            Event::Gust {
                part: 0x45,
                offset: [1.0, 2.0],
                strength: 3.0,
                decay: 0.5,
                pulse: 0.1,
                frames: -1,
            },
        ];
        let d = Doing {
            events: &events,
            ..doing("Mr", 346)
        };
        let g = started(&d);
        assert_eq!((g[0].strength, g[0].ahead, g[0].own_part), (3.0, 3.0, false));
        assert_eq!((g[1].part, g[1].frames, g[1].own_part), (0x45, 120, true));
        assert_eq!(started(&Doing { code: "Lg", ..d }).len(), 1);
    }

    #[test]
    fn a_gust_dies_down() {
        let g = common(TOP, 1.0, 0.1, 5);
        assert_eq!(g.wind(Vec3::ZERO, 0).map(|w| w.strength), Some(1.0));
        assert!(g.wind(Vec3::ZERO, 3).is_some_and(|w| w.strength < 0.5));
        assert_eq!(g.wind(Vec3::ZERO, 5), None);
        assert_eq!(g.wind(Vec3::ZERO, -1), None);
    }

    #[test]
    fn whispy_breathes_every_ten_frames() {
        let n: Vec<_> = [3, 4, 13, 14, 18, 19, 264, 278, 279].map(whispy_breaths).into();
        assert_eq!(n, [0, 1, 1, 2, 2, 1, 2, 1, 0]);
    }
}
