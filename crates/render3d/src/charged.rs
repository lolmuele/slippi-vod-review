//! Fighters that hold a full charge: Donkey Kong's punch, Samus's shot, Mewtwo's Shadow Ball,
//! Sheik's needles, Mr. Game & Watch's bucket and Kirby's copies of the first four. They glow
//! with a colour animation of their own whenever nothing else colours them
//! ([`crate::colanim::Fighter::full`]). A replay doesn't say how far a charge is, so it is counted
//! here as the moves' code does.
//!
//! Own code after the public decompilation's description (`ftDk_Init_UnkMotionStates4` and its
//! likes, `ftdonkeyspecialn.c`, `ftsamusspecialn.c`, `ftmewtwospecialn.c`).

use crate::fighter::FighterAssets;

/// How many needles are all.
pub const NEEDLES: u32 = 6;
/// How many flames fill the bucket.
pub const BUCKET: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    /// Swings of the arm, one more each round of the loop.
    Punch,
    /// One more each so many frames.
    Shot,
    /// The replay's own state tells when it is full.
    Ball,
}

/// Where a move's states and numbers are.
#[derive(Clone, Copy, Debug)]
struct Place {
    /// Who has it (for a Kirby: whose ability it is).
    of: &'static str,
    what: What,
    /// Its first state on the ground, and in the air.
    first: [u16; 2],
    /// The states of each.
    count: u16,
    /// The number of a full charge, and of the frames for one more.
    most: u16,
    each: u16,
}

const PLACES: [(&str, Place); 6] = [
    ("Dk", punch([369, 374], 0x2C)),
    ("Kb", punch([455, 460], 0x190)),
    ("Ss", shot([343, 347], 0x18, 0x20)),
    ("Kb", shot([407, 411], 0x168, 0x170)),
    ("Mt", ball([341, 346])),
    ("Kb", ball([500, 505])),
];

const fn punch(first: [u16; 2], most: u16) -> Place {
    Place {
        of: "Dk",
        what: What::Punch,
        first,
        count: 5,
        most,
        each: 0,
    }
}

const fn shot(first: [u16; 2], most: u16, each: u16) -> Place {
    Place {
        of: "Ss",
        what: What::Shot,
        first,
        count: 4,
        most,
        each,
    }
}

const fn ball(first: [u16; 2]) -> Place {
    Place {
        of: "Mt",
        what: What::Ball,
        first,
        count: 5,
        most: 0,
        each: 0,
    }
}

impl Place {
    /// Which state of the move `state` is (0 the start, 1 the charging, ...), and in the air.
    fn part(&self, state: u16) -> Option<(u16, bool)> {
        let [ground, air] = self.first;
        let within = |first: u16, n: u16| state.checked_sub(first).filter(|k| *k < n);
        if let Some(k) = within(air, if self.what == What::Shot { 2 } else { self.count }) {
            // (Samus's in the air: the start, the shot)
            return Some((if self.what == What::Shot { k * 3 } else { k }, true));
        }
        within(ground, self.count).map(|k| (k, false))
    }
}

/// One frame of a fighter.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moment {
    pub state: u16,
    pub age: f32,
    /// It was hit on this frame.
    pub hurt: bool,
    /// In hitlag.
    pub frozen: bool,
    /// Its script told the code to let go of the shot.
    pub lets_go: bool,
}

/// Counts a fighter's charges, frame by frame.
#[derive(Clone, Debug, Default)]
pub struct Charge {
    moves: Vec<Counting>,
    last: Option<Moment>,
}

#[derive(Clone, Debug)]
struct Counting {
    place: Place,
    most: u32,
    each: u32,
    n: u32,
    /// Frames toward the next; a swing's last frame.
    held: u32,
}

impl Charge {
    pub fn of(f: &FighterAssets) -> Charge {
        Charge::with(
            &f.code,
            |k| f.special_attribute(k),
            |k| f.special_attribute_int(k),
        )
    }

    fn with(code: &str, number: impl Fn(u16) -> Option<f32>, whole: impl Fn(u16) -> Option<i32>) -> Charge {
        let places = PLACES.iter().filter(|(c, _)| *c == code);
        let moves = places.filter_map(|(_, place)| {
            let whole = |k| u32::try_from(whole(k)?).ok().filter(|n| (1..1000).contains(n));
            let (most, each) = match place.what {
                What::Punch => (whole(place.most)?, 0),
                What::Shot => {
                    let most = number(place.most).filter(|n| (1.0..1000.0).contains(n))?;
                    (most as u32, whole(place.each).unwrap_or(0))
                }
                What::Ball => (1, 0),
            };
            Some(Counting {
                place: *place,
                most,
                each,
                n: 0,
                held: 0,
            })
        });
        Charge {
            moves: moves.collect(),
            last: None,
        }
    }

    /// Whether there is anything to count.
    pub fn is_empty(&self) -> bool {
        self.moves.is_empty()
    }

    /// The next frame: whose charge is full on it (a fighter's code).
    pub fn step(&mut self, now: Moment) -> Option<&'static str> {
        let last = self.last.replace(now);
        for m in &mut self.moves {
            m.step(last, now);
        }
        self.moves.iter().find(|m| m.n >= m.most).map(|m| m.place.of)
    }

    /// How far the first of its moves with a charge is charged (0 to 1).
    pub fn share(&self) -> f32 {
        let begun = self.moves.iter().find(|m| m.n > 0);
        begun.map_or(0.0, |m| (m.n as f32 / m.most as f32).min(1.0))
    }

    /// The fighter is gone (dead).
    pub fn lose(&mut self) {
        self.last = None;
        for m in &mut self.moves {
            (m.n, m.held) = (0, 0);
        }
    }
}

impl Counting {
    fn step(&mut self, last: Option<Moment>, now: Moment) {
        let was = last.and_then(|l| Some((self.place.part(l.state)?.0, l)));
        let is = self.place.part(now.state);
        // whoever is hit out of the move loses the charge
        if now.hurt && was.is_some() && is.is_none() {
            self.n = 0;
            return;
        }
        match self.place.what {
            What::Punch => match (was, is) {
                (Some((1, l)), Some((1, _))) if now.age < l.age => {
                    self.n += 1;
                    self.held = l.age as u32;
                }
                // calling it off waits for the swing, which still counts
                (Some((1, _)), Some((2, _))) => self.n += 1,
                // it ends by itself with the last swing; a dodge may come on a swing's frame
                (Some((1, l)), None) => {
                    let swung = self.held > 0 && l.age as u32 >= self.held;
                    if swung || !matches!(now.state, 233..=236) && self.n + 1 >= self.most {
                        self.n = (self.n + 1).min(self.most);
                    }
                }
                // thrown
                (_, Some((3 | 4, _))) => self.n = 0,
                _ => {}
            },
            What::Shot => {
                if let Some((part, _)) = is {
                    if was.is_none() || part == 0 {
                        self.held = 0;
                    }
                    // (the frame it begins on isn't one of them, the last one is)
                    if was.is_some_and(|(p, _)| p == 1) && !now.frozen && part != 3 && self.n < self.most {
                        self.held += 1;
                        if self.held > self.each {
                            self.held = 0;
                            self.n += 1;
                        }
                    }
                    if part == 3 && now.lets_go {
                        self.n = 0;
                    }
                }
            }
            What::Ball => match is {
                Some((2, _)) => self.n = 1,
                Some((4, _)) if now.lets_go => self.n = 0,
                _ => {}
            },
        }
    }
}

/// `state` as Sheik's, for a Kirby with her needles; 14 (standing) for his others.
pub fn needle_state(code: &str, state: u16) -> u16 {
    match state {
        467..=474 if code == crate::copies::KIRBY => state - 126,
        341.. if code == crate::copies::KIRBY => 14,
        _ => state,
    }
}

/// Whether `state` is the one that takes up needles, round by round.
pub fn needles_go_round(code: &str, state: u16) -> bool {
    matches!(code, "Sk" | crate::copies::KIRBY) && matches!(needle_state(code, state), 342 | 346)
}

/// The colour animation of `code`'s full charge; `of`: whose it is.
pub fn glow(code: &str, of: &str) -> Option<u8> {
    let copied = code == crate::copies::KIRBY;
    Some(match (of, copied) {
        ("Dk", false) => 57,
        ("Dk", true) => 58,
        ("Ss", false) => 53,
        ("Ss", true) => 54,
        ("Mt", false) => 92,
        ("Mt", true) => 93,
        ("Sk", false) => 86,
        ("Sk", true) => 87,
        ("Gw", false) => 5,
        _ => return None,
    })
}

/// The colour animation a move's code starts as fighter `code` enters `state` from `before`: the
/// Shield Breaker's charging, a Rollout charged up.
pub fn starts(code: &str, before: u16, state: u16) -> Option<u8> {
    let loops = |first: u16| state == first && before == first - 1;
    match code {
        "Ms" => (loops(342) || loops(346)).then_some(99),
        "Fe" => (loops(342) || loops(346)).then_some(100),
        "Pr" => (loops(349) || loops(357)).then_some(5),
        "Kb" if loops(493) || loops(497) => Some(99),
        "Kb" if loops(531) || loops(535) => Some(100),
        "Kb" if loops(478) || loops(486) => Some(5),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(state: u16, age: f32) -> Moment {
        Moment {
            state,
            age,
            ..Moment::default()
        }
    }

    fn charge(code: &str) -> Charge {
        Charge::with(code, |_| Some(3.0), |_| Some(3))
    }

    #[test]
    fn a_punch_is_full_after_its_swings() {
        let mut c = charge("Dk");
        assert_eq!(c.step(at(369, 10.0)), None);
        for swing in 0..3 {
            for age in 0..5 {
                assert_eq!(c.step(at(370, age as f32)), None, "{swing} {age}");
            }
        }
        // the third ends it; it stays until it is thrown
        assert_eq!(c.step(at(14, 0.0)), Some("Dk"));
        assert_eq!(c.step(at(75, 1.0)), Some("Dk"));
        assert_eq!(c.step(at(373, 0.0)), None);
        // rolling out of the loop keeps the swings, being hit doesn't
        for swing in 0..2 {
            for age in 0..5 {
                assert_eq!(c.step(at(370, age as f32)), None, "{swing} {age}");
            }
        }
        assert_eq!(c.step(at(233, 0.0)), None);
        // (the second swing came on the dodge's frame)
        assert_eq!(c.moves[0].n, 2);
        c.lose();
        for age in [0, 1, 2, 3, 4, 0, 1] {
            c.step(at(370, age as f32));
        }
        c.step(at(233, 0.0));
        assert_eq!(c.moves[0].n, 1);
        // called off: the swing it waited for counts
        c.step(at(370, 0.0));
        c.step(at(371, 0.0));
        assert_eq!(c.moves[0].n, 2);
        c.step(at(370, 0.0));
        let hit = Moment {
            hurt: true,
            ..at(75, 0.0)
        };
        assert_eq!(c.step(hit), None);
        assert_eq!(c.moves[0].n, 0);
    }

    #[test]
    fn a_shot_grows_by_the_frame_and_leaves_with_the_script() {
        let mut c = charge("Ss");
        c.step(at(343, 1.0));
        c.step(at(344, 0.0));
        // three times four frames
        for k in 1..12 {
            assert_eq!(c.step(at(344, k as f32)), None, "{k}");
        }
        assert_eq!(c.step(at(345, 0.0)), Some("Ss"));
        assert_eq!(c.step(at(343, 0.0)), Some("Ss"));
        assert_eq!(c.step(at(346, 0.0)), Some("Ss"));
        let gone = Moment {
            lets_go: true,
            ..at(346, 3.0)
        };
        assert_eq!(c.step(gone), None);
    }

    #[test]
    fn others_have_none_and_kirby_the_same() {
        assert!(charge("Fx").is_empty());
        let mut c = charge("Kb");
        c.step(at(501, 0.0));
        assert_eq!(c.step(at(502, 5.0)), Some("Mt"));
        c.lose();
        assert_eq!(c.step(at(14, 0.0)), None);
        assert_eq!(glow("Kb", "Mt"), Some(93));
        assert!(needles_go_round("Kb", 468) && !needles_go_round("Kb", 342));
        assert_eq!(starts("Fe", 341, 342), Some(100));
        assert_eq!(starts("Fe", 14, 342), None);
    }
}
