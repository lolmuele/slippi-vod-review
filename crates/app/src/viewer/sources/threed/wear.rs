//! What every fighter wears on each frame of the replay ([`svr_render3d::wardrobe`]): worked out
//! once from the action scripts, when the models are loaded, and kept as the frames it changes on.

use super::super::twod::frames::{GameFrames, PlayerState, PlayerTrack};
use super::fighters::Fighter;
use svr_render3d::fighter::FighterAssets;
use svr_render3d::held;
use svr_render3d::item::ItemLibrary;
use svr_render3d::script::Event;
use svr_render3d::wardrobe::{InHand, Step, Wearing, Worn};

/// `DamageHi1` to `DamageFlyRoll`: the state's own value is the hitstun left.
const DAMAGE: std::ops::RangeInclusive<u16> = 75..=91;
/// Mr. Game & Watch's bucket catching (ground, air) and emptied.
const BUCKET_CATCH: [u16; 2] = [376, 379];
const BUCKET_EMPTIED: [u16; 2] = [377, 380];
/// `Rebirth`.
const REBIRTH: u16 = 12;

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
            f.worn = over(f, track, items, &frames.in_hand);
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

/// What its script did since the action's age `from` (`None`: since it started).
pub(super) fn events(a: &FighterAssets, s: &PlayerState, from: Option<f32>) -> Vec<Event> {
    entry(a, s)
        .and_then(|e| a.scripts.get(e))
        .map(|sc| sc.between(from, s.state_age))
        .unwrap_or_default()
}

fn over(
    f: &Fighter,
    track: &PlayerTrack,
    items: &ItemLibrary,
    in_hand: &[(usize, u8, u16)],
) -> Vec<(usize, Worn)> {
    let a = &f.assets;
    let mut run = Wearing::new(&a.wardrobe, &a.code);
    let mut out: Vec<(usize, Worn)> = Vec::new();
    let mut hands = in_hand
        .iter()
        .filter(|(_, port, _)| *port == track.port && !track.follower)
        .peekable();
    let mut before: Option<&PlayerState> = None;
    let mut bucket = 0u8;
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
        let from = before.filter(|_| !starts).map(|b| b.state_age);
        let events = events(a, s, from);
        run.step(&Step {
            state: s.state,
            starts,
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
    out
}

/// What `f` wears on frame index `i` (`None`: nothing worked out, as before its first frame).
pub fn on(f: &Fighter, i: usize) -> Option<&Worn> {
    let k = f.worn.partition_point(|(n, _)| *n <= i);
    f.worn.get(k.checked_sub(1)?).map(|(_, w)| w)
}
