//! When effects start, from what a replay records (plan step 6.6, effects).
//!
//! Only facts the replay states are used here: action states (their numbers and names as the
//! public Slippi spec and libmelee's `Action` list give them), positions, hitlag and the state
//! flags. Which effect model a moment shows was found by watching the game in Dolphin next to
//! the effect file's models (see plan.md's decision log, 6.6 effects).

use crate::hsd::archive::{Archive, Result};
use crate::script::{Event, Script};
use glam::{Mat4, Vec3};

/// `EfCoData.dat`'s model of the blast-zone explosion: its shape (the column with the green
/// flames) and its first frames match the game's at the first frame of a `DeadDown`,
/// `DeadLeft`, `DeadRight` or `DeadUp` state (watched in Dolphin on the FD fixture's three
/// blast-zone deaths, frames 2055, 3296 and 5260).
pub const DEATH_BLAST_MODEL: usize = 25;

/// The death states (`DeadDown` 0 … `DeadUpFallHitCameraIce` 10).
pub const DEAD_STATES: std::ops::RangeInclusive<u16> = 0..=10;

/// How a fighter left the stage, by its death state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeathKind {
    /// `DeadDown`.
    Bottom,
    /// `DeadLeft`.
    Left,
    /// `DeadRight`.
    Right,
    /// `DeadUp`.
    Top,
    /// `DeadUpStar`, `DeadUpStarIce`: the star KO.
    Star,
    /// `DeadUpFall*`: the screen KO.
    Screen,
}

impl DeathKind {
    /// The kind for a death state; `None` for any other state.
    pub fn of_state(state: u16) -> Option<DeathKind> {
        Some(match state {
            0 => DeathKind::Bottom,
            1 => DeathKind::Left,
            2 => DeathKind::Right,
            3 => DeathKind::Top,
            4 | 5 => DeathKind::Star,
            6..=10 => DeathKind::Screen,
            _ => return None,
        })
    }

    /// A blast-zone death (the explosion at the edge), as opposed to a star or screen KO.
    pub fn blast(self) -> bool {
        matches!(
            self,
            DeathKind::Bottom | DeathKind::Left | DeathKind::Right | DeathKind::Top
        )
    }
}

impl DeathKind {
    /// Where the blast-zone explosion is drawn: at the fighter's position on the death's first
    /// frame, its column (the model's +y) pointing back into the stage. `None` for star and
    /// screen KOs, which have no explosion.
    pub fn blast_place(self, x: f32, y: f32) -> Option<Mat4> {
        use std::f32::consts::{FRAC_PI_2, PI};
        let turn = match self {
            DeathKind::Bottom => 0.0,
            DeathKind::Right => FRAC_PI_2,
            DeathKind::Top => PI,
            DeathKind::Left => -FRAC_PI_2,
            DeathKind::Star | DeathKind::Screen => return None,
        };
        Some(Mat4::from_translation(Vec3::new(x, y, 0.0)) * Mat4::from_rotation_z(turn))
    }
}

/// How a star KO flies into the background (`ftCo_DeadUpStar_Anim`, numbers from `PlCo.dat`'s
/// common fighter data).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StarKo {
    /// Frames before it goes.
    pub wait: i32,
    /// Frames it flies.
    pub flight: i32,
    /// How deep it ends up (world z).
    pub depth: f32,
}

/// Where the star KO's numbers are in the common fighter data.
const STAR_KO_AT: u32 = 0x504;
/// The twinkle a star KO ends with (`efAsync_Spawn` 0x42D).
pub const STAR_KO_TWINKLE: u32 = 0x121;

impl StarKo {
    /// Read from `PlCo.dat`'s `ftLoadCommonData` (its first pointer is the common data).
    pub fn parse(a: &Archive) -> Result<Option<StarKo>> {
        let Some(root) = a.public("ftLoadCommonData") else {
            return Ok(None);
        };
        let Some(data) = a.ptr(root)? else {
            return Ok(None);
        };
        let at = data.saturating_add(STAR_KO_AT);
        let s = StarKo {
            wait: a.i32(at)?,
            flight: a.i32(at + 4)?,
            depth: a.f32(at + 12)?,
        };
        let sane = (0..600).contains(&s.wait) && (1..600).contains(&s.flight) && s.depth.is_finite();
        Ok(sane.then_some(s))
    }

    /// How deep the fighter is `age` frames after its death state began, `None` once it is gone.
    pub fn depth_on(&self, age: i32) -> Option<f32> {
        let flown = age - self.wait + 1;
        (flown <= self.flight).then(|| self.depth * flown.max(0) as f32 / self.flight as f32)
    }

    /// The frame (since the death state began) it is gone on, leaving a twinkle.
    pub fn gone(&self) -> i32 {
        self.wait + self.flight
    }
}

/// How a screen KO comes at the camera, sticks to the screen and slides off it
/// (`ftCo_DeadUpFall_Anim` and `_Phys`, numbers from `PlCo.dat`'s common fighter data). The
/// places are the camera's: x right, y up, z toward the viewer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScreenKo {
    /// Frames before it comes, coming, stuck, and sliding off.
    pub wait: i32,
    pub coming: i32,
    pub stuck: i32,
    pub sliding: i32,
    pub from: Vec3,
    pub to: Vec3,
    /// How fast it slides off at first (up and toward the viewer), what pulls it down each
    /// frame, and how fast it falls at most.
    pub speed: [f32; 2],
    pub gravity: f32,
    pub fastest: f32,
}

/// Where the screen KO's numbers are in the common fighter data.
const SCREEN_KO_AT: u32 = 0x524;

impl ScreenKo {
    /// Read from `PlCo.dat`'s `ftLoadCommonData`.
    pub fn parse(a: &Archive) -> Result<Option<ScreenKo>> {
        let Some(root) = a.public("ftLoadCommonData") else {
            return Ok(None);
        };
        let Some(data) = a.ptr(root)? else {
            return Ok(None);
        };
        let at = data.saturating_add(SCREEN_KO_AT);
        let float = |k: u32| a.f32(at.saturating_add(k));
        let place = |k: u32| -> Result<Vec3> { Ok(Vec3::new(float(k)?, float(k + 4)?, float(k + 8)?)) };
        let s = ScreenKo {
            wait: a.i32(at)?,
            coming: a.i32(at + 4)?,
            stuck: a.i32(at + 8)?,
            sliding: a.i32(at + 12)?,
            from: place(0x14)?,
            to: place(0x20)?,
            speed: [float(0x2c)?, float(0x38)?],
            gravity: float(0x30)?,
            fastest: float(0x34)?,
        };
        let times = [s.wait, s.coming, s.stuck, s.sliding];
        let sane = times.iter().all(|t| (0..600).contains(t))
            && s.coming > 0
            && s.from.is_finite()
            && s.to.is_finite()
            && [s.speed[0], s.speed[1], s.gravity, s.fastest]
                .iter()
                .all(|v| v.is_finite());
        Ok(sane.then_some(s))
    }

    /// Where the fighter is before the camera `age` frames after its death state began, `None`
    /// once it is gone.
    pub fn place_on(&self, age: i32) -> Option<Vec3> {
        let come = age - self.wait + 1;
        if come <= self.coming {
            let share = come.max(0) as f32 / self.coming as f32;
            return Some(self.from.lerp(self.to, share));
        }
        let slid = age - (self.wait + self.coming + self.stuck) + 1;
        if slid > self.sliding {
            return None;
        }
        let [mut up, near] = self.speed;
        let mut at = self.to;
        for _ in 0..slid {
            up = (up - self.gravity).max(-self.fastest);
            at += Vec3::new(0.0, up, near);
        }
        Some(at)
    }
}

/// What one fighter's frames need for the effects: its state and position.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FighterFrame {
    pub present: bool,
    pub state: u16,
    pub x: f32,
    pub y: f32,
}

/// A death: the frame its death state starts, how, and where the fighter was then.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Death {
    pub frame: i32,
    pub kind: DeathKind,
    pub x: f32,
    pub y: f32,
}

/// The most recent death that started at or before `frame` and no more than `within` frames
/// before it. `at(f)` gives the fighter on frame `f` (`None` before the replay's first frame or
/// past its end).
pub fn last_death(at: impl Fn(i32) -> Option<FighterFrame>, frame: i32, within: i32) -> Option<Death> {
    for f in (frame - within.max(0)..=frame).rev() {
        let Some(now) = at(f) else { continue };
        if !now.present {
            continue;
        }
        let Some(kind) = DeathKind::of_state(now.state) else {
            continue;
        };
        let before = at(f - 1);
        let entered = before.is_none_or(|b| !b.present || b.state != now.state);
        if entered {
            return Some(Death {
                frame: f,
                kind,
                x: now.x,
                y: now.y,
            });
        }
    }
    None
}

/// One fighter frame as the action scripts see it: the action state and its age (the replay's
/// action state frame counter, which is the script's clock).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StateFrame {
    pub state: u16,
    pub age: f32,
    /// Whether the action's animation started over since the frame before (its age with it).
    pub looped: bool,
    /// Whether it starts over with its next step.
    pub wraps: bool,
}

/// How an action starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Begins {
    /// From its first frame: its script from its first command.
    Anew,
    /// Partway in (a walk after a turn, a move's landing): of what its script would have done by
    /// then, only what lasts is done, such as the values it sets and the model's parts; no
    /// effects, hits or colours (`ftAction_80073354`).
    Partway,
    /// It carries the last one on, as a special move started in the air does on the ground: its
    /// script goes on from there with nothing done again (`Ft_MF_UpdateCmd`), and faces and
    /// colours stay.
    Carried,
}

/// The fighters' own actions, their special moves.
const OWN_ACTIONS: u16 = 341;
/// Actions that start on a later frame than this one don't start anew. (Some are shown first
/// after a few steps at their own speed.)
const FIRST_AGE: f32 = 4.5;

/// How the action `now` (its state and age) of fighter `code` starts when `before` was the last
/// frame's.
pub fn begins(code: &str, before: Option<(u16, f32)>, now: (u16, f32)) -> Begins {
    let (state, age) = now;
    if before.is_some_and(|(b, _)| carries_standing(code, b, state)) {
        return Begins::Carried;
    }
    let hurt = (75..=91).contains(&state);
    let on = before.is_some_and(|(b, a)| b != state && age > 1.01 && (age - a).abs() <= 1.6);
    let own = |s: u16| s >= OWN_ACTIONS;
    match before {
        Some((b, _)) if on && own(b) && own(state) => Begins::Carried,
        _ if on && !hurt || age > FIRST_AGE => Begins::Partway,
        _ => Begins::Anew,
    }
}

/// Whether fighter `code`'s `state` carries `before` on although their ages don't tell: Falcon's
/// Raptor Boost finding someone, Yoshi's egg turning round, rolling off an edge and back onto the
/// ground (its animation stands still), Kirby's stone landing.
fn carries_standing(code: &str, before: u16, state: u16) -> bool {
    match code {
        "Ca" | "Gn" => matches!((before, state), (349, 350) | (351, 352)),
        "Ys" => matches!((before, state), (357, 358) | (357 | 358, 362) | (362, 357)),
        "Kb" => (before, state) == (397, 394),
        _ => false,
    }
}

/// Whether the effects that end with an action of fighter `code` go on when it changes from
/// `before` to `state`, which starts so (`Ft_MF_KeepGfx`): not all moves' code asks for that.
pub fn keeps_effects(code: &str, before: u16, state: u16, begins: Begins) -> bool {
    if begins == Begins::Carried {
        carried_keeps_effects(code, state)
    } else {
        renewed_keeps_effects(code, before, state)
    }
}

/// [`keeps_effects`] for an action that starts anew or partway: the steps of moves that go from
/// one animation to the next.
fn renewed_keeps_effects(code: &str, before: u16, state: u16) -> bool {
    let from = |r: std::ops::RangeInclusive<u16>| r.contains(&before);
    let common = match state {
        13 => before == 12,
        182 => from(178..=179),
        295 => before == 294,
        325 => before == 325,
        _ => false,
    };
    let laser = |first: u16| {
        let step = |s: u16| from(s..=s + 2) && (s + 1..=s + 2).contains(&state);
        step(first) || step(first + 3)
    };
    common
        || match code {
            "Ca" | "Gn" => matches!(state, 355 | 356),
            "Fx" | "Fc" => laser(341) || matches!(state, 361 | 364 | 366 | 369),
            "Kb" => match state {
                356 | 357 | 363..=370 | 374 | 375 | 378..=382 => true,
                386..=392 => from(385..=392),
                394 | 395 | 397 | 398 => from(393..=398),
                416 | 417 | 421 | 422 => from(413..=422),
                477..=482 | 485..=491 => from(475..=491),
                _ => laser(423) || laser(520),
            },
            "Ns" => matches!(state, 366 | 368 | 373),
            "Pe" => matches!(state, 342 | 343),
            "Pk" | "Pc" => matches!(state, 350 | 354 | 355 | 357 | 358),
            "Pr" => matches!(state, 348..=353 | 356..=362) && from(346..=362),
            "Ys" => match state {
                347..=350 | 352..=355 => from(346..=355),
                357..=359 | 361..=363 => from(356..=363),
                _ => false,
            },
            _ => false,
        }
}

/// [`keeps_effects`] for an action that is carried on.
pub fn carried_keeps_effects(code: &str, state: u16) -> bool {
    !match code {
        "Dk" => matches!(state, 369..=371 | 374..=376 | 381 | 382),
        "Fx" | "Fc" => matches!(state, 347 | 348 | 350 | 351 | 363 | 368),
        "Gw" => matches!(state, 353..=372),
        "Kb" => matches!(state, 377 | 399..=412 | 431..=442 | 449..=457 | 460..=462 | 467..=472 | 500..=511),
        "Kp" => matches!(state, 341..=356),
        "Lg" => matches!(state, 341..=343 | 349),
        "Lk" | "Cl" => matches!(state, 344..=355 | 358 | 359),
        "Mr" | "Dr" => matches!(state, 343..=346),
        "Ms" | "Fe" => matches!(state, 341..=366 | 369 | 371),
        "Mt" => matches!(state, 341..=350),
        "Ns" => matches!(state, 348..=355 | 358..=360 | 362..=364 | 370 | 375),
        "Pe" => matches!(state, 352..=358 | 365..=368),
        "Pk" | "Pc" => matches!(state, 343 | 348 | 353 | 356),
        "Sk" => matches!(state, 341..=354 | 356 | 359),
        "Ss" => matches!(state, 341..=348 | 355 | 356),
        "Zd" => matches!(state, 344 | 345 | 347 | 348),
        _ => false,
    }
}

/// Whether the sword's trail goes on so: Marth's and Roy's side specials' does.
pub fn keeps_trail(code: &str, state: u16) -> bool {
    matches!(code, "Ms" | "Fe") && (349..=366).contains(&state)
}

/// How far an action's script is beyond the action's age: the age starts over with a looping
/// animation, the script goes on unless it waits for that ([`Script::restarts`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScriptClock {
    beyond: f32,
}

impl ScriptClock {
    /// One more frame: the script's time on the frame before (`None`: the script starts) and on
    /// this one, when the action's age was `before` (`None`: another action), going `step` a
    /// frame, and is `age`.
    pub fn step(
        &mut self,
        before: Option<(f32, f32)>,
        age: f32,
        looped: bool,
        restarts: bool,
    ) -> (Option<f32>, f32) {
        let was = self.beyond;
        let from = match before {
            Some((b, step)) if looped && !restarts => {
                self.beyond += b + step - age;
                Some(b + was)
            }
            Some((b, _)) if !looped && b <= age => Some(b + was),
            _ => {
                self.beyond = 0.0;
                None
            }
        };
        (from, age + self.beyond)
    }
}

/// How far an action's animation goes a frame as it starts, by its ages from its first frame on
/// (standing still in hitlag doesn't count): what its script's first waits count from
/// ([`Script::paced`]).
pub fn pace_of(ages: impl IntoIterator<Item = f32>) -> f32 {
    let mut last = None;
    for age in ages.into_iter().take(LONGEST_HITLAG) {
        if let Some(b) = last.replace(age)
            && age != b
        {
            return if age > b { age - b } else { 1.0 };
        }
    }
    1.0
}

/// About the longest a fighter stands still in hitlag.
const LONGEST_HITLAG: usize = 24;

/// How many frames back an action's start is looked for.
const LONGEST_ACTION: i32 = 600;

/// What a fighter's script went through on a frame.
#[derive(Clone, Copy, Debug)]
struct Ran {
    frame: i32,
    now: StateFrame,
    /// How the action started, on its first frame.
    begins: Option<Begins>,
    /// The script's time on the frame before (`None`: it starts) and on this one.
    was: Option<f32>,
    is: f32,
    /// See [`Script::paced`].
    pace: f32,
}

impl Ran {
    /// The time it goes a frame further (it stands still in hitlag).
    fn next(&self) -> f32 {
        self.is + self.was.map_or(1.0, |w| self.is - w)
    }

    /// What its script `sc` does in one more step, the last before another action takes over.
    /// Where the animation starts over with that step, and the script with it, that is a new
    /// round's beginning.
    fn last_step(&self, sc: &Script) -> Vec<Event> {
        if self.now.wraps && sc.restarts {
            return sc.between(None, 0.0);
        }
        sc.paced(self.pace).between(Some(self.is), self.next())
    }
}

/// The script's times on frames `from..=to` (see [`ScriptClock::step`]).
fn times<'s>(
    code: &str,
    at: &impl Fn(i32) -> Option<StateFrame>,
    script: &impl Fn(u16) -> Option<&'s Script>,
    from: i32,
    to: i32,
) -> Vec<Ran> {
    // from the start of the action it is in then
    let same = |f: i32| matches!((at(f), at(f - 1)), (Some(a), Some(b)) if a.state == b.state);
    let start = (from - LONGEST_ACTION..=from)
        .rev()
        .find(|&f| !same(f))
        .unwrap_or(from - LONGEST_ACTION);
    let mut clock = ScriptClock::default();
    let mut out = Vec::new();
    let mut last = at(start - 1);
    let mut step = 1.0;
    let mut pace = 1.0;
    for frame in start..=to {
        let now = at(frame);
        if let Some(now) = now {
            let same = last.filter(|b| b.state == now.state && frame > start);
            let before = same.map(|b| (b.age, step));
            let restarts = script(now.state).is_some_and(|s| s.restarts);
            let (was, is) = clock.step(before, now.age, now.looped, restarts);
            if same.is_none() {
                let on = (frame..).map_while(|f| at(f).filter(|s| s.state == now.state));
                pace = pace_of(on.map(|s| s.age));
            } else if was.is_none() {
                pace = 0.0;
            }
            step = before
                .map(|b| now.age - b.0)
                .filter(|d| *d >= 0.0)
                .unwrap_or(if before.is_some() { step } else { 1.0 });
            if frame >= from {
                let new = last.is_none_or(|b| b.state != now.state);
                let begins = new.then(|| begins(code, last.map(|b| (b.state, b.age)), (now.state, now.age)));
                out.push(Ran {
                    frame,
                    now,
                    begins,
                    was,
                    is,
                    pace,
                });
            }
        }
        last = now;
    }
    out
}

/// The script events that ran on frames `from..=to`, with the frame each ran on. `at(f)` gives
/// the fighter's state on frame `f` (`None`: not in the game then); `script(state)` its script.
/// The state's age is the script's time, so a move that waits (or hitlag) shifts them right.
pub fn script_events<'s>(
    code: &str,
    at: impl Fn(i32) -> Option<StateFrame>,
    script: impl Fn(u16) -> Option<&'s Script>,
    from: i32,
    to: i32,
) -> Vec<(i32, Event)> {
    let all = times(code, &at, &script, from - 1, to);
    let mut out = Vec::new();
    for (i, r) in all.iter().enumerate().filter(|(_, r)| r.frame >= from) {
        let events = match r.begins {
            // (the last action's script went a step further before it was carried on)
            Some(Begins::Carried) => {
                let last = i.checked_sub(1).and_then(|i| all.get(i));
                last.and_then(|l| Some(l.last_step(script(l.now.state)?)))
            }
            Some(Begins::Partway) => script(r.now.state).map(|s| s.skipped(r.is)),
            _ => script(r.now.state).map(|s| s.paced(r.pace).between(r.was, r.is)),
        };
        out.extend(events.into_iter().flatten().map(|e| (r.frame, e)));
    }
    out
}

/// The script events of the actions the fighter left on frames `from..=to`, with the frame each
/// ran on: on the frame an action changes, the one before ran a step further first. The replay
/// shows only the new one, so an event at an action's very end isn't in [`script_events`].
pub fn parting_events<'s>(
    code: &str,
    at: impl Fn(i32) -> Option<StateFrame>,
    script: impl Fn(u16) -> Option<&'s Script>,
    from: i32,
    to: i32,
) -> Vec<(i32, Event)> {
    let all = times(code, &at, &script, from - 2, to);
    let mut out = Vec::new();
    for w in all.windows(2) {
        let [last, r] = w else { continue };
        if r.frame != last.frame + 1
            || r.frame < from
            || r.now.state == last.now.state
            || r.begins == Some(Begins::Carried)
        {
            continue;
        }
        if let Some(sc) = script(last.now.state) {
            out.extend(last.last_step(sc).into_iter().map(|e| (r.frame, e)));
        }
    }
    out
}

/// The star Kirby makes where he touches something (`ftKb_SpecialN_800F1DAC`,
/// `ftKb_SpecialN_800F1F1C`).
pub const KIRBYS_STAR: u16 = 0x49E;

/// For so many frames after he touched something he makes no other star.
const STAR_WAITS: usize = 5;

/// Where from his place Kirby makes a star on the last frame of `run`, whether he was in the air
/// on each and what he did (oldest first): under him as he lands, at his side as he bounces off a
/// wall (`toward` it: -1 left, 1 right), over him off a ceiling. Him only touching one shows
/// nowhere in a replay.
pub fn star(run: &[(bool, u16)], toward: f32) -> Option<Vec3> {
    let (&(airborne, state), past) = run.split_last()?;
    let begins = past.last().is_some_and(|(_, s)| *s != state);
    match state {
        // techs on a wall, bouncing off or stopping at one
        202 | 203 | 247 | 249 if begins => return Some(Vec3::new(SIDE * toward, MIDDLE, 0.0)),
        // the same with a ceiling
        204 | 248 | 250 if begins => return Some(Vec3::Y * 2.0 * MIDDLE),
        _ => {}
    }
    let flew = past.len() >= STAR_WAITS && past.iter().rev().take(STAR_WAITS).all(|(a, _)| *a);
    (!airborne && flew).then_some(Vec3::ZERO)
}

/// How far Kirby's sides are from his middle and that from the ground, about.
const SIDE: f32 = 4.0;
const MIDDLE: f32 = 5.0;

/// The landing a fighter went through within one frame, when it touched the ground in state
/// `before` and was grabbed or hit there before the frame was over, so that the replay shows it
/// in state `now` instead: its action, whose script had its start.
pub fn landed_between(before: u16, was_airborne: bool, now: u16, airborne: bool) -> Option<u16> {
    // damage on the ground, being grabbed low
    let taken = matches!(now, 75..=83 | 226..=232);
    if !was_airborne || airborne || !taken {
        return None;
    }
    match before {
        // jumping and falling, aerial attacks
        25..=34 | 65..=69 => Some(42),
        // falling helplessly
        35..=37 => Some(43),
        _ => None,
    }
}

/// The frames in `from..=to` on which the game takes away every effect the fighter has: its
/// models, and what is attached to its joints. Once an effect that ends with its action was
/// started (`marked(n)`: on frame `n`, by the action it is in then; `parting(n)`: by the one it
/// left on `n`, in its last step), all of them go with the next change of action
/// (`Fighter_ChangeMotionState`), unless fighter `code` `keeps(before, state, begins)` them.
pub fn wipes(
    code: &str,
    at: impl Fn(i32) -> Option<StateFrame>,
    keeps: impl Fn(u16, u16, Begins) -> bool,
    marked: impl Fn(i32) -> bool,
    parting: impl Fn(i32) -> bool,
    from: i32,
    to: i32,
) -> Vec<i32> {
    let mut out = Vec::new();
    let mut mark = false;
    for n in from..=to {
        if at(n - 1).is_some() && state_left(code, &at, &keeps, n - 1, n).is_some() {
            if mark || parting(n) {
                out.push(n);
            }
            mark = false;
        }
        mark |= marked(n);
    }
    out
}

/// The first frame after `from` (up to `to`) on which the fighter is no longer in the action
/// state it was in on `from` (`None`: still in it on `to`).
///
/// Not when fighter `code` goes on to another that `keeps(before, state, begins)` it.
pub fn state_left(
    code: &str,
    at: impl Fn(i32) -> Option<StateFrame>,
    keeps: impl Fn(u16, u16, Begins) -> bool,
    from: i32,
    to: i32,
) -> Option<i32> {
    let mut last = at(from)?;
    (from + 1..=to).find(|&f| {
        let Some(now) = at(f) else { return true };
        let before = (last.state, last.age);
        let left = now.state != last.state
            && !keeps(
                last.state,
                now.state,
                begins(code, Some(before), (now.state, now.age)),
            );
        last = now;
        left
    })
}

/// The frames in `from..=to` on which the fighter took damage: its percent (`at(f)`; `None`:
/// not in the game) went up from the frame before. A respawn sets it back to 0, which isn't one.
pub fn damage_frames(at: impl Fn(i32) -> Option<f32>, from: i32, to: i32) -> Vec<i32> {
    (from..=to)
        .filter(|&f| match (at(f - 1), at(f)) {
            (Some(a), Some(b)) => b > a + 0.01,
            _ => false,
        })
        .collect()
}

/// Whether damage taken as a fighter goes from state `before` to `now` is a swallow's, which
/// shows no hit: caught by Yoshi's tongue (his own or Kirby's), in Kirby's mouth
/// (`ftCo_800DE2CC` without a damage state after it).
pub fn swallowed(before: u16, now: u16) -> bool {
    matches!((before, now), (276, 277) | (289, 290..=292) | (331, 332))
}

/// Where a hit's spark shows: between the hit fighter's middle and the nearest other fighter's,
/// at most `reach` from the hit one.
pub fn hit_point(victim: Vec3, attackers: impl IntoIterator<Item = Vec3>, reach: f32) -> Vec3 {
    let nearest = attackers
        .into_iter()
        .filter(|a| a.is_finite())
        .min_by(|a, b| a.distance_squared(victim).total_cmp(&b.distance_squared(victim)));
    match nearest {
        Some(a) => {
            let d = (a - victim) * 0.5;
            victim + d.clamp_length_max(reach)
        }
        None => victim,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kirby_makes_a_star_where_he_touches() {
        let land = |flew: usize| {
            let mut run = vec![(false, 14); 6 - flew];
            run.extend(vec![(true, 29); flew]);
            run.push((false, 42));
            star(&run, 1.0)
        };
        assert_eq!(land(6), Some(Vec3::ZERO));
        assert_eq!(land(5), Some(Vec3::ZERO));
        // not again at once
        assert_eq!((land(4), land(0)), (None, None));
        let bounce = |state| star(&[(true, 88), (true, state)], -1.0);
        assert!(bounce(247).is_some_and(|v| v.x < 0.0 && v.y > 0.0));
        assert!(bounce(248).is_some_and(|v| v.x == 0.0 && v.y > 0.0));
        assert_eq!(bounce(88), None);
        assert_eq!(star(&[(true, 247), (true, 247)], 1.0), None);
    }

    #[test]
    fn a_star_ko_flies_away_and_is_gone() {
        let k = StarKo {
            wait: 1,
            flight: 100,
            depth: -300.0,
        };
        assert_eq!(k.depth_on(0), Some(0.0));
        assert_eq!(k.depth_on(1), Some(-3.0));
        assert_eq!(k.depth_on(100), Some(-300.0));
        assert_eq!(k.depth_on(101), None);
        assert_eq!(k.gone(), 101);
    }

    #[test]
    fn a_screen_ko_comes_sticks_and_slides_off() {
        let k = ScreenKo {
            wait: 1,
            coming: 50,
            stuck: 3,
            sliding: 40,
            from: Vec3::new(0.0, 60.0, -100.0),
            to: Vec3::new(0.0, -15.0, -50.0),
            speed: [1.0, -1.0],
            gravity: 0.25,
            fastest: 1.5,
        };
        let near = |age: i32, x: Vec3| k.place_on(age).is_some_and(|p| (p - x).length() < 1e-4);
        assert!(near(0, k.from));
        assert!(near(1, Vec3::new(0.0, 58.5, -99.0)));
        for age in 50..=53 {
            assert!(near(age, k.to), "{age}");
        }
        assert!(near(54, Vec3::new(0.0, -14.25, -51.0)));
        assert!(k.place_on(93).is_some_and(|p| p.y < -50.0));
        assert_eq!(k.place_on(94), None);
    }

    #[test]
    fn a_swallow_is_no_hit() {
        assert!(swallowed(276, 277) && swallowed(289, 292) && swallowed(289, 290));
        assert!(!swallowed(288, 84) && !swallowed(276, 88) && !swallowed(277, 277));
    }

    #[test]
    fn damage_is_a_rise_in_percent() {
        let pc = [0.0, 0.0, 7.0, 7.0, 7.0, 23.0, 0.0, 0.0, 12.0];
        let at = |f: i32| usize::try_from(f).ok().and_then(|i| pc.get(i).copied());
        assert_eq!(damage_frames(at, 0, 20), vec![2, 5, 8]);
        assert_eq!(damage_frames(at, 3, 7), vec![5]);
        assert!(damage_frames(|_| None, 0, 10).is_empty());
    }

    #[test]
    fn the_spark_is_between_the_fighters() {
        let v = Vec3::new(0.0, 5.0, 0.0);
        let p = hit_point(v, [Vec3::new(10.0, 5.0, 0.0), Vec3::new(100.0, 0.0, 0.0)], 8.0);
        assert!((p - Vec3::new(5.0, 5.0, 0.0)).length() < 1e-5);
        let far = hit_point(v, [Vec3::new(-40.0, 5.0, 0.0)], 8.0);
        assert!((far - Vec3::new(-8.0, 5.0, 0.0)).length() < 1e-5);
        assert_eq!(hit_point(v, [], 8.0), v);
        assert_eq!(hit_point(v, [Vec3::NAN], 8.0), v);
    }

    fn f(state: u16, x: f32) -> Option<FighterFrame> {
        Some(FighterFrame {
            present: true,
            state,
            x,
            y: 0.0,
        })
    }

    #[test]
    fn death_states_map_to_kinds() {
        assert_eq!(DeathKind::of_state(0), Some(DeathKind::Bottom));
        assert_eq!(DeathKind::of_state(2), Some(DeathKind::Right));
        assert_eq!(DeathKind::of_state(4), Some(DeathKind::Star));
        assert_eq!(DeathKind::of_state(7), Some(DeathKind::Screen));
        assert_eq!(DeathKind::of_state(11), None);
        assert!(DeathKind::Left.blast());
        assert!(!DeathKind::Star.blast());
    }

    #[test]
    fn blasts_point_back_into_the_stage() {
        let up = |k: DeathKind| {
            let m = k.blast_place(10.0, 20.0).expect("a blast");
            let d = m.transform_vector3(Vec3::Y);
            assert_eq!(m.transform_point3(Vec3::ZERO), Vec3::new(10.0, 20.0, 0.0));
            [d.x.round(), d.y.round()]
        };
        assert_eq!(up(DeathKind::Bottom), [0.0, 1.0]);
        assert_eq!(up(DeathKind::Top), [0.0, -1.0]);
        assert_eq!(up(DeathKind::Right), [-1.0, 0.0]);
        assert_eq!(up(DeathKind::Left), [1.0, 0.0]);
        assert!(DeathKind::Star.blast_place(0.0, 0.0).is_none());
    }

    #[test]
    fn a_death_is_found_from_its_first_frame() {
        // frames 0..10 standing (14 = Wait), dead right from 5
        let at = |i: i32| match i {
            0..=4 => f(14, i as f32),
            5..=9 => f(2, 250.0),
            _ => None,
        };
        assert_eq!(last_death(at, 4, 60), None);
        let d = last_death(at, 7, 60).expect("a death");
        assert_eq!((d.frame, d.kind, d.x), (5, DeathKind::Right, 250.0));
        assert_eq!(last_death(at, 7, 1), None);
        assert_eq!(last_death(at, 5, 0).map(|d| d.frame), Some(5));
    }

    #[test]
    fn script_events_run_once_by_the_state_age() {
        let gfx = |id| Event::SoundGfx { id };
        let sc = Script {
            events: vec![(0.0, gfx(1)), (4.0, gfx(2))],
            ..Script::default()
        };
        // state 20 from frame 10 (age 1, 2, ... with a hitlag stop at 12-13), state 14 from 20
        let at = |f: i32| match f {
            10..=11 => Some(StateFrame {
                state: 20,
                age: (f - 9) as f32,
                looped: false,
                wraps: false,
            }),
            12..=13 => Some(StateFrame {
                state: 20,
                age: 2.0,
                looped: false,
                wraps: false,
            }),
            14..=19 => Some(StateFrame {
                state: 20,
                age: (f - 11) as f32,
                looped: false,
                wraps: false,
            }),
            20..=30 => Some(StateFrame {
                state: 14,
                age: (f - 20) as f32,
                looped: false,
                wraps: false,
            }),
            _ => None,
        };
        let s = |st: u16| (st == 20).then_some(&sc);
        let ev = script_events("Fx", at, s, 0, 30);
        assert_eq!(ev, vec![(10, gfx(1)), (15, gfx(2))]);
        assert_eq!(parting_events("Fx", at, s, 0, 30), vec![]);
        // one at its very end runs on the frame the next state shows
        let end = Script {
            events: vec![(8.0, gfx(3)), (9.0, gfx(4)), (10.0, gfx(5))],
            ..Script::default()
        };
        let s = |st: u16| (st == 20).then_some(&end);
        assert_eq!(script_events("Fx", at, s, 0, 30), vec![(19, gfx(3))]);
        assert_eq!(parting_events("Fx", at, s, 0, 30), vec![(20, gfx(4))]);
        assert_eq!(
            state_left("Fx", at, |_, _, b| b == Begins::Carried, 10, 30),
            Some(20)
        );
        assert_eq!(state_left("Fx", at, |_, _, _| true, 20, 30), None);
    }

    #[test]
    fn a_landing_cut_short_is_known_by_what_came_before_and_after() {
        assert_eq!(landed_between(26, true, 226, false), Some(42));
        assert_eq!(landed_between(35, true, 76, false), Some(43));
        assert_eq!(landed_between(26, true, 42, false), None);
        assert_eq!(landed_between(26, true, 223, true), None);
        assert_eq!(landed_between(14, false, 226, false), None);
        assert_eq!(landed_between(88, true, 76, false), None);
    }

    #[test]
    fn a_move_carried_on_doesnt_run_its_script_again() {
        // a special move in the air (344) lands on frame 6 and goes on as 343
        let gfx = |id| Event::SoundGfx { id };
        let at = |f: i32| {
            (f >= 0).then_some(StateFrame {
                state: if f < 6 { 344 } else { 343 },
                age: f as f32,
                looped: false,
                wraps: false,
            })
        };
        let sc = Script {
            events: vec![(2.0, gfx(1)), (6.0, gfx(2)), (8.0, gfx(3))],
            ..Script::default()
        };
        let all = vec![(2, gfx(1)), (6, gfx(2)), (8, gfx(3))];
        assert_eq!(script_events("Fx", at, |_| Some(&sc), 0, 20), all);
        assert_eq!(script_events("Fx", at, |_| Some(&sc), 6, 20), all[1..]);
        assert_eq!(parting_events("Fx", at, |_| Some(&sc), 0, 20), vec![]);
        // what it started goes on if its code lets it
        assert_eq!(state_left("Fx", at, |_, _, _| true, 2, 20), None);
        assert_eq!(state_left("Fx", at, |_, _, _| false, 2, 20), Some(6));
        use Begins::{Anew, Carried};
        assert!(!keeps_effects("Mr", 344, 343, Carried) && keeps_effects("Ca", 348, 347, Carried));
        // a move's next step starts anew and keeps them, the shine's end doesn't
        assert!(keeps_effects("Fx", 360, 361, Anew) && !keeps_effects("Fx", 361, 363, Anew));
        assert!(keeps_effects("Fc", 341, 342, Anew) && !keeps_effects("Fc", 14, 341, Anew));
        assert!(!keeps_effects("Ys", 14, 356, Anew) && keeps_effects("Ys", 361, 357, Anew));
        // their ages don't tell that these carry on
        assert_eq!(begins("Ys", Some((362, 0.0)), (357, 0.0)), Carried);
        assert_eq!(begins("Ca", Some((349, 20.0)), (350, 0.0)), Carried);
        assert_eq!(begins("Ys", Some((361, 0.0)), (357, 0.0)), Anew);
        assert!(keeps_trail("Fe", 350) && !keeps_trail("Lk", 350));
    }

    #[test]
    fn an_action_that_starts_partway_only_sets_what_lasts() {
        let set = Event::Var { idx: 0, value: 1 };
        let gfx = |id| Event::SoundGfx { id };
        let sc = Script {
            events: vec![(2.0, gfx(1)), (3.0, set), (22.0, gfx(2))],
            ..Script::default()
        };
        // a landing from its 20th frame
        let at = |f: i32| {
            Some(StateFrame {
                state: if f < 5 { 354 } else { 357 },
                age: if f < 5 { f as f32 } else { (f + 15) as f32 },
                looped: false,
                wraps: false,
            })
        };
        let s = |st: u16| (st == 357).then_some(&sc);
        assert_eq!(script_events("Fx", at, s, 0, 20), vec![(5, set), (7, gfx(2))]);
        // one shown after a step or two starts anew
        assert_eq!(begins("Fx", Some((342, 12.0)), (90, 2.0)), Begins::Anew);
        assert_eq!(begins("Fx", Some((89, 1.0)), (90, 2.0)), Begins::Anew);
        assert_eq!(begins("Fx", Some((15, 7.0)), (16, 8.0)), Begins::Partway);
        assert_eq!(begins("Fx", None, (14, 0.0)), Begins::Anew);
    }

    #[test]
    fn scripts_go_on_while_their_animation_loops() {
        let gfx = |id| Event::SoundGfx { id };
        // a 10-frame animation, looping in state 20 from frame 0
        let at = |f: i32| {
            (f >= 0).then_some(StateFrame {
                state: 20,
                age: (f % 10) as f32,
                looped: f > 0 && f % 10 == 0,
                wraps: f % 10 == 9,
            })
        };
        let mut sc = Script {
            events: vec![(0.0, gfx(1)), (15.0, gfx(2))],
            ..Script::default()
        };
        let of = |sc: &Script, from| script_events("Fx", at, |_| Some(sc), from, 45);
        assert_eq!(of(&sc, 0), vec![(0, gfx(1)), (15, gfx(2))]);
        assert_eq!(of(&sc, 16), vec![]);
        // going back to its start by itself after 16 frames
        sc.repeat = Some((16.0, 0.0));
        assert_eq!(of(&sc, 20), vec![(31, gfx(2)), (32, gfx(1))]);
        // waiting for the animation
        (sc.repeat, sc.restarts) = (None, true);
        assert_eq!(
            of(&sc, 5),
            vec![(10, gfx(1)), (20, gfx(1)), (30, gfx(1)), (40, gfx(1))]
        );
        // left as a new round begins (30), or a frame later
        let left = |on: i32| {
            let then = move |f: i32| {
                let gone = StateFrame {
                    state: 14,
                    age: (f - on) as f32,
                    looped: false,
                    wraps: false,
                };
                if f < on { at(f) } else { Some(gone) }
            };
            parting_events("Fx", then, |st| (st == 20).then_some(&sc), 0, 45)
        };
        assert_eq!(left(30), vec![(30, gfx(1))]);
        assert_eq!(left(31), vec![]);
    }

    #[test]
    fn an_action_goes_as_fast_as_its_first_ages_tell() {
        assert_eq!(pace_of([1.5, 3.0, 4.5]), 1.5);
        assert_eq!(pace_of([2.0, 2.0, 2.0, 4.0]), 2.0);
        assert_eq!(pace_of([1.0]), 1.0);
        assert_eq!(pace_of([5.0, 0.0]), 1.0);
        assert_eq!(pace_of([]), 1.0);
    }

    #[test]
    fn effects_go_with_an_action_that_marked_them() {
        // a grab holding (10), a throw (20), standing (30)
        let at = |n: i32| {
            let (state, age) = match n {
                0..=9 => (10, n),
                10..=19 => (20, n - 9),
                _ => (30, n - 20),
            };
            Some(StateFrame {
                state,
                age: age as f32,
                looped: false,
                wraps: false,
            })
        };
        let no = |_: u16, _: u16, _: Begins| false;
        assert_eq!(wipes("Fx", at, no, |n| n == 0, |_| false, 0, 30), [10]);
        // the mark goes with the first change
        assert_eq!(wipes("Fx", at, no, |n| n == 12, |_| false, 0, 30), [20]);
        assert_eq!(wipes("Fx", at, no, |_| false, |n| n == 20, 0, 30), [20]);
        assert!(wipes("Fx", at, no, |_| false, |_| false, 0, 30).is_empty());
    }
}
