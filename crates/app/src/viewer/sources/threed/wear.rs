//! What every fighter wears on each frame of the replay ([`svr_render3d::wardrobe`]): worked out
//! once from the action scripts, when the models are loaded, and kept as the frames it changes on.

use super::super::twod::frames::{GameFrames, PlayerState, PlayerTrack};
use super::fighters::Fighter;
use svr_render3d::charged::{self, BUCKET, Charge, Moment, NEEDLES};
use svr_render3d::copies::KIRBY;
use svr_render3d::effects::events::{Begins, ScriptClock, begins, pace_of};
use svr_render3d::fighter::FighterAssets;
use svr_render3d::gamecam::Quake;
use svr_render3d::held;
use svr_render3d::item::ItemLibrary;
use svr_render3d::script::{Event, Script};
use svr_render3d::wardrobe::{InHand, Step, Wearing, Worn};

/// `DamageHi1` to `DamageFlyRoll`: the state's own value is the hitstun left.
const DAMAGE: std::ops::RangeInclusive<u16> = 75..=91;
/// Mr. Game & Watch's bucket catching (ground, air) and emptied.
const BUCKET_CATCH: [u16; 2] = [376, 379];
const BUCKET_EMPTIED: [u16; 2] = [377, 380];
/// `Rebirth`.
const REBIRTH: u16 = 12;

/// What a fighter's scripts and moves say about the things it holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cues {
    /// The variables its scripts set for its code: frame index, which, value.
    vars: Vec<(usize, u8, u32)>,
    /// How its script says it stands on the floor, from which frame index on.
    standing: Vec<(usize, Standing)>,
    /// How many needles Sheik has, from which frame index on.
    needles: Vec<(usize, u32)>,
    /// Whose charge is full ([`svr_render3d::charged`]), from which frame index on.
    full: Vec<(usize, Option<&'static str>)>,
    /// How far its move is charged ([`Charge::share`]), from which frame index on.
    shares: Vec<(usize, f32)>,
    /// The frame indices Fox or Falco fire their blaster on.
    shots: Vec<usize>,
    /// The camera shakes its scripts ask for, by frame index.
    shakes: Vec<(usize, Quake)>,
    /// What hits on the ground did to it, by frame index.
    pub(super) struck: Vec<(usize, Blow)>,
}

/// A hit on a fighter standing on the ground, as far as the replay doesn't tell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blow {
    pub knockback: f32,
    /// The hurt action it started; a buried fighter keeps its pose.
    pub action: u16,
    /// It drove the fighter into the floor.
    pub driven_in: bool,
}

/// How a fighter stands on a floor that leans (see [`svr_render3d::stand`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Standing {
    /// Command 52's value.
    pub feet: u8,
    /// Variable 3: its move follows the floor.
    pub follows: bool,
}

impl Cues {
    /// How it stands on the floor on frame index `i`.
    pub fn standing(&self, i: usize) -> Standing {
        let k = self.standing.partition_point(|(n, _)| *n <= i);
        let last = k.checked_sub(1).and_then(|k| self.standing.get(k));
        last.map_or(Standing::default(), |(_, s)| *s)
    }

    /// The last value variable `idx` was set to on the frame indices `over`, and when.
    pub fn var(&self, idx: u8, over: std::ops::RangeInclusive<usize>) -> Option<(usize, u32)> {
        let end = self.vars.partition_point(|(i, ..)| i <= over.end());
        let set = self.vars.get(..end)?.iter().rev();
        set.take_while(|(i, ..)| over.contains(i))
            .find(|(_, k, _)| *k == idx)
            .map(|&(i, _, v)| (i, v))
    }

    /// Whether the blaster is fired on frame index `i`.
    pub fn fires(&self, i: usize) -> bool {
        self.shots.binary_search(&i).is_ok()
    }

    /// The last hit on the ground up to frame index `i`, and when.
    pub fn struck(&self, i: usize) -> Option<(usize, Blow)> {
        let k = self.struck.partition_point(|(n, _)| *n <= i);
        self.struck.get(k.checked_sub(1)?).copied()
    }

    /// The camera shakes asked for on frame index `i`.
    pub fn shakes(&self, i: usize) -> impl Iterator<Item = Quake> + '_ {
        let from = self.shakes.partition_point(|(n, _)| *n < i);
        let on = self.shakes.iter().skip(from);
        on.take_while(move |(n, _)| *n == i).map(|(_, q)| *q)
    }

    /// How far its move is charged on frame index `i` (0 to 1).
    pub fn share(&self, i: usize) -> f32 {
        let k = self.shares.partition_point(|(n, _)| *n <= i);
        k.checked_sub(1)
            .and_then(|k| self.shares.get(k))
            .map_or(0.0, |s| s.1)
    }

    /// Whose charge is full on frame index `i`.
    pub fn full(&self, i: usize) -> Option<&'static str> {
        let k = self.full.partition_point(|(n, _)| *n <= i);
        self.full.get(k.checked_sub(1)?)?.1
    }

    /// The needles held on frame index `i`.
    pub fn needles(&self, i: usize) -> u32 {
        let k = self.needles.partition_point(|(n, _)| *n <= i);
        k.checked_sub(1)
            .and_then(|k| self.needles.get(k))
            .map_or(0, |(_, n)| *n)
    }
}

/// Sheik's needle storm: start, loop, cancel, end; on the ground and (from here on) in the air.
const NEEDLE_STORM: [std::ops::RangeInclusive<u16>; 2] = [341..=344, 345..=348];
/// The frames of the throw a needle leaves on.
const NEEDLE_LEAVES: [f32; 6] = [2.0, 5.0, 8.0, 11.0, 14.0, 17.0];

/// How many needles Sheik has in state `state`, `age` frames into it, after `n` the frame before
/// in `before` (`ftSk_SpecialN`): one to begin with, one more each round of the charge, up to
/// six, and one less with each that is thrown.
fn needles_after(n: u32, state: u16, age: f32, before: Option<(u16, f32)>) -> u32 {
    // (dead)
    if state <= 11 {
        return 0;
    }
    let Some(part) = NEEDLE_STORM
        .iter()
        .find(|r| r.contains(&state))
        .map(|r| state - r.start())
    else {
        // (what is left of a storm that ends is lost)
        let threw = before.is_some_and(|(s, _)| NEEDLE_STORM.iter().any(|r| *r.end() == s));
        return if threw { 0 } else { n };
    };
    match part {
        0 => n.max(1),
        1 if before.is_some_and(|(s, a)| s == state && age < a) => (n + 1).min(NEEDLES),
        3 if NEEDLE_LEAVES.contains(&age) && before.is_none_or(|(_, a)| a != age) => n.saturating_sub(1),
        _ => n,
    }
}

/// What the loader thread needs of the replay for this: the fighters' frames, and what they hold.
pub struct Frames {
    pub players: Vec<PlayerTrack>,
    /// Frame index, owner's port and kind of the items in a hand, by frame.
    in_hand: Vec<(usize, u8, u16)>,
}

impl Frames {
    pub fn of(game: &GameFrames) -> Frames {
        let mut in_hand = Vec::new();
        for (i, n) in (game.first..=game.last).enumerate() {
            for it in game.items(n) {
                if held::is_item(it.kind)
                    && held::held(it.kind, it.state).is_some()
                    && let Some(port) = it.owner
                {
                    in_hand.push((i, port, it.kind));
                }
            }
        }
        Frames {
            players: game.players.clone(),
            in_hand,
        }
    }
}

/// Work out what each of `fighters` wears over the replay.
pub fn fit(fighters: &mut [Fighter], items: &ItemLibrary, frames: &Frames) {
    for f in fighters {
        if let Some(track) = frames.players.get(f.track) {
            (f.worn, f.cues) = over(f, track, items, &frames.in_hand);
        }
    }
}

/// Whether an action starts with `s`, `before` being the frame before.
pub(super) fn starts(a: &FighterAssets, before: Option<&PlayerState>, s: &PlayerState) -> bool {
    before.is_none_or(|b| b.state != s.state || s.state_age < b.state_age && !a.looped(s.state, b.state_age))
}

/// The action-table entry a fighter plays.
pub(super) fn entry(a: &FighterAssets, s: &PlayerState) -> Option<usize> {
    match s.animation {
        Some(e) => e.map(usize::from),
        None => a.state_entries.get(usize::from(s.state)).copied().flatten(),
    }
}

/// The script an action runs.
fn script<'a>(a: &'a FighterAssets, s: &PlayerState) -> Option<&'a Script> {
    entry(a, s).and_then(|e| a.scripts.get(e))
}

/// How the action that starts with `s` does, `before` being the frame before.
fn begins_with(a: &FighterAssets, before: Option<&PlayerState>, s: &PlayerState) -> Begins {
    begins(
        &a.code,
        before.map(|b| (b.state, b.state_age)),
        (s.state, s.state_age),
    )
}

/// Runs through a fighter's scripts, frame by frame.
#[derive(Default)]
pub(super) struct Scripts {
    clock: ScriptClock,
    /// The script time on the last frame, and how far it goes a frame.
    last: Option<(f32, f32)>,
    /// See [`svr_render3d::script::Script::paced`].
    pace: f32,
}

impl Scripts {
    /// As it is on frame index `i`, before that frame.
    pub fn up_to(a: &FighterAssets, track: &PlayerTrack, i: usize) -> Scripts {
        let mut out = Scripts::default();
        let begins = |n: usize| {
            let before = n.checked_sub(1).and_then(|b| track.at(b));
            track.at(n).is_none_or(|s| starts(a, before, s))
        };
        let from = (0..i).rev().take(LONGEST_ACTION).find(|&n| begins(n));
        for n in from.unwrap_or(i)..i {
            if let Some(s) = track.at(n) {
                let before = n.checked_sub(1).and_then(|b| track.at(b));
                out.step(a, before, s, ahead(track, n));
            }
        }
        out
    }

    /// The next frame: what the script does on it. `ahead` are the ages from it on ([`ahead`]).
    pub fn step(
        &mut self,
        a: &FighterAssets,
        before: Option<&PlayerState>,
        s: &PlayerState,
        ahead: impl Iterator<Item = f32>,
    ) -> Vec<Event> {
        let on = before.filter(|b| !starts(a, Some(b), s)).map(|b| b.state_age);
        let sc = script(a, s);
        let (was, is) = self.clock.step(
            on.map(|b| (b, 1.0)),
            s.state_age,
            on.is_some_and(|b| s.state_age < b),
            sc.is_some_and(|s| s.restarts),
        );
        let last = self.last.replace((is, was.map_or(1.0, |w| is - w)));
        let old_pace = self.pace;
        if on.is_none() {
            self.pace = pace_of(ahead);
        } else if was.is_none() {
            self.pace = 0.0;
        }
        let done = match on.map_or_else(|| begins_with(a, before, s), |_| Begins::Anew) {
            // (the last action's script went a step further before it was carried on)
            Begins::Carried => {
                let old = before.and_then(|b| script(a, b));
                old.zip(last)
                    .map(|(sc, (is, step))| sc.paced(old_pace).between(Some(is), is + step))
            }
            Begins::Partway => sc.map(|sc| sc.skipped(is)),
            Begins::Anew => sc.map(|sc| sc.paced(self.pace).between(was, is)),
        };
        done.unwrap_or_default()
    }

    /// What the script of the action on the last frame, `before`, does as the fighter leaves it
    /// on this one, `s` (see [`svr_render3d::effects::events::parting_events`]); ask before
    /// [`Scripts::step`].
    pub fn parting(&self, a: &FighterAssets, before: Option<&PlayerState>, s: &PlayerState) -> Vec<Event> {
        let left = before.filter(|b| b.state != s.state && begins_with(a, before, s) != Begins::Carried);
        let (Some(sc), Some((is, step))) = (left.and_then(|b| script(a, b)), self.last) else {
            return Vec::new();
        };
        sc.paced(self.pace).between(Some(is), is + step)
    }
}

/// The ages of the action `track` is in on frame index `i`, from then on.
pub fn ahead(track: &PlayerTrack, i: usize) -> impl Iterator<Item = f32> {
    let state = track.at(i).map(|s| s.state);
    (i..)
        .map_while(|n| track.at(n))
        .take_while(move |s| Some(s.state) == state)
        .map(|s| s.state_age)
}

/// Whether Fox's or Falco's code fires the blaster on `e` in action `state`: throwing backward,
/// up or down (`ftFx_Throw_Anim`), or with the blaster itself (`ftFx_SpecialN_CreateBlasterShot`).
fn fires(state: u16, e: &Event) -> bool {
    match e {
        Event::Flag { bit } => *bit == 0 && (220..=222).contains(&state),
        Event::Var { idx, value } => *idx == 2 && *value != 0 && (341..=346).contains(&state),
        _ => false,
    }
}

/// How many frames back an action's start is looked for.
const LONGEST_ACTION: usize = 600;

fn over(
    f: &Fighter,
    track: &PlayerTrack,
    items: &ItemLibrary,
    in_hand: &[(usize, u8, u16)],
) -> (Vec<(usize, Worn)>, Cues) {
    let mut cues = Cues::default();
    let mut needles = 0;
    let mut charge = Charge::of(&f.assets);
    let a = &f.assets;
    let mut run = Wearing::new(&a.wardrobe, &a.code);
    let mut out: Vec<(usize, Worn)> = Vec::new();
    let mut hands = in_hand
        .iter()
        .filter(|(_, port, _)| *port == track.port && !track.follower)
        .peekable();
    let mut before: Option<&PlayerState> = None;
    let mut bucket = 0u8;
    let mut scripts = Scripts::default();
    for i in 0..track.len() {
        let mut hand = None;
        while let Some(&(_, _, kind)) = hands.next_if(|(n, _, _)| *n <= i) {
            hand = items
                .models
                .get(&kind)
                .map(|m| m.article.in_hand)
                .or(Some(InHand::default()));
        }
        let Some(s) = track.at(i).filter(|s| s.character == f.character) else {
            before = None;
            if track.at(i).is_none_or(|s| !s.present) {
                charge.lose();
            }
            continue;
        };
        let starts = starts(a, before, s);
        if starts {
            let was = before.map_or(0, |b| b.state);
            if BUCKET_CATCH.contains(&s.state) && !BUCKET_CATCH.contains(&was) {
                bucket = (bucket + 1).min(3);
            } else if s.state == REBIRTH
                || BUCKET_EMPTIED.contains(&was) && !BUCKET_EMPTIED.contains(&s.state)
            {
                bucket = 0;
            }
        }
        let parting = scripts.parting(a, before, s);
        let events = scripts.step(a, before, s, ahead(track, i));
        let all = parting.iter().chain(&events);
        cues.shakes
            .extend(all.filter_map(|e| Some((i, Quake::asked(e)?))));
        if matches!(a.code.as_str(), "Fx" | "Fc") && events.iter().any(|e| fires(s.state, e)) {
            cues.shots.push(i);
        }
        let was = cues.standing(i);
        let mut now = was;
        if starts {
            now.feet = 0;
            now.follows &= begins_with(a, before, s) == Begins::Carried;
        }
        for e in &events {
            match *e {
                Event::Feet { on } => now.feet = on,
                Event::Var { idx: 3, value } => now.follows = value != 0,
                _ => {}
            }
        }
        if now != was {
            cues.standing.push((i, now));
        }
        cues.vars.extend(events.iter().filter_map(|e| match *e {
            Event::Var { idx, value } => Some((i, idx, value)),
            _ => None,
        }));
        if matches!(a.code.as_str(), "Sk" | KIRBY) {
            let storm = |state: u16| charged::needle_state(&a.code, state);
            let now = needles_after(
                needles,
                storm(s.state),
                s.state_age,
                before.map(|b| (storm(b.state), b.state_age)),
            );
            if now != needles {
                cues.needles.push((i, now));
                needles = now;
            }
        }
        let mut full = (needles == NEEDLES).then_some("Sk");
        if a.code == "Gw" && bucket == BUCKET {
            full = Some("Gw");
        }
        if !charge.is_empty() {
            if s.state <= 11 {
                charge.lose();
            }
            let lets_go = |e: &Event| matches!(e, Event::Var { idx: 1, value } if *value != 0);
            let other = charge.step(Moment {
                state: s.state,
                age: s.state_age,
                hurt: before.is_some_and(|b| s.percent > b.percent + 0.01),
                frozen: s.hitlag > 0.0,
                lets_go: events.iter().any(lets_go),
            });
            full = other.or(full);
        }
        let share = charge.share();
        if cues.shares.last().map_or(0.0, |(_, s)| *s) != share {
            cues.shares.push((i, share));
        }
        if cues.full.last().map_or(full.is_some(), |(_, f)| *f != full) {
            cues.full.push((i, full));
        }
        run.step(&Step {
            state: s.state,
            starts,
            carried: starts && begins_with(a, before, s) == Begins::Carried,
            parting,
            events,
            stunned: DAMAGE.contains(&s.state) && s.misc > 0.0,
            hand,
            bucket,
        });
        if out.last().is_none_or(|(_, w)| *w != run.worn) {
            out.push((i, run.worn.clone()));
        }
        before = Some(s);
    }
    (out, cues)
}

/// What `f` wears on frame index `i` (`None`: nothing worked out, as before its first frame).
pub fn on(f: &Fighter, i: usize) -> Option<&Worn> {
    let k = f.worn.partition_point(|(n, _)| *n <= i);
    f.worn.get(k.checked_sub(1)?).map(|(_, w)| w)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn how_a_fighter_stands_holds_until_the_next_word() {
        let on = |feet| Standing { feet, follows: false };
        let c = Cues {
            standing: vec![(3, on(3)), (9, on(0))],
            ..Cues::default()
        };
        assert_eq!([0, 3, 8, 9].map(|i| c.standing(i).feet), [0, 3, 3, 0]);
    }

    #[test]
    fn what_scripts_set_is_found_by_frame() {
        let c = Cues {
            standing: Vec::new(),
            vars: vec![(5, 1, 1), (8, 3, 1), (20, 1, 0)],
            needles: vec![(4, 1), (9, 2)],
            full: vec![(7, Some("Sk")), (12, None)],
            shares: vec![(5, 0.25), (9, 0.0)],
            shots: vec![6, 11],
            shakes: vec![
                (3, Quake::Small),
                (7, Quake::Large),
                (7, Quake::Small),
                (9, Quake::Loop),
            ],
            struck: [(4, 88), (9, 80)]
                .map(|(i, action)| {
                    (
                        i,
                        Blow {
                            action,
                            driven_in: false,
                            knockback: 0.0,
                        },
                    )
                })
                .to_vec(),
        };
        assert_eq!(c.var(1, 0..=10), Some((5, 1)));
        assert_eq!(c.var(1, 0..=20), Some((20, 0)));
        // set before the frames asked about, or not at all
        assert_eq!(c.var(1, 6..=10), None);
        assert_eq!(c.var(2, 0..=30), None);
        assert_eq!([3, 4, 8, 9, 100].map(|i| c.needles(i)), [0, 1, 1, 2, 2]);
        assert_eq!(
            [6, 7, 11, 12].map(|i| c.full(i)),
            [None, Some("Sk"), Some("Sk"), None]
        );
        assert_eq!([4, 5, 8, 9].map(|i| c.share(i)), [0.0, 0.25, 0.25, 0.0]);
        assert!(c.fires(11) && !c.fires(7));
        let struck = |i| c.struck(i).map(|(n, b)| (n, b.action));
        assert_eq!(
            [3, 4, 8, 9].map(struck),
            [None, Some((4, 88)), Some((4, 88)), Some((9, 80))]
        );
        assert_eq!(c.shakes(7).collect::<Vec<_>>(), [Quake::Large, Quake::Small]);
        assert_eq!(c.shakes(8).count(), 0);
    }

    #[test]
    fn a_throw_and_the_blaster_fire_by_other_commands() {
        let flag = |bit| Event::Flag { bit };
        let var = |idx, value| Event::Var { idx, value };
        assert!(fires(220, &flag(0)) && !fires(219, &flag(0)) && !fires(221, &flag(3)));
        assert!(fires(342, &var(2, 1)) && !fires(342, &var(2, 0)) && !fires(342, &var(0, 1)));
        assert!(!fires(220, &var(2, 1)));
    }

    #[test]
    fn sheik_gathers_needles_and_throws_them() {
        let mut n = 0;
        let mut before = None;
        let mut frame = |n: &mut u32, state, age| {
            *n = needles_after(*n, state, age, before);
            before = Some((state, age));
            *n
        };
        assert_eq!(frame(&mut n, 341, 0.0), 1);
        // two rounds of the charge
        for (age, want) in [(0.0, 1), (9.0, 1), (0.0, 2), (9.0, 2), (0.0, 3)] {
            assert_eq!(frame(&mut n, 342, age), want);
        }
        // put away, and held through other moves
        assert_eq!(frame(&mut n, 343, 0.0), 3);
        assert_eq!(frame(&mut n, 14, 0.0), 3);
        // thrown: one leaves on each of its frames, once in hitlag
        let thrown = [
            (0.0, 3),
            (2.0, 2),
            (2.0, 2),
            (3.0, 2),
            (5.0, 1),
            (8.0, 0),
            (11.0, 0),
        ];
        for (age, want) in thrown {
            assert_eq!(frame(&mut n, 344, age), want);
        }
        // never more than six; gone with a KO, and what a storm cut short had left
        assert_eq!(needles_after(6, 346, 0.0, Some((346, 9.0))), 6);
        assert_eq!(needles_after(4, 0, 0.0, None), 0);
        assert_eq!(needles_after(4, 80, 0.0, Some((348, 3.0))), 0);
    }
}
