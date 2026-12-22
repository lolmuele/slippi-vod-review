//! The 3D view's camera: the game's own match camera ([`svr_render3d::gamecam`]) run over the
//! frames before the one shown, so it is where the game's was and stays a pure function of the
//! frame.

use super::fighters::Fighter;
use super::items;
use crate::viewer::sources::twod::frames::{GameFrames, ItemState, PlayerTrack};
use glam::Vec2;
use svr_core::Frame;
use svr_render3d::gamecam::{
    GameCamera, ItemSubject, Quake, QuakeModel, StageCamera, Subject, SubjectBox, subject_for,
};
use svr_render3d::item::{Framed, ItemLibrary};

/// How many frames before the one shown the camera starts from: by then it has settled (its
/// slowest part, the look-at point, moves at least 5 % of the way a frame).
const RUN: usize = 600;
/// How far ahead the respawn platform's stop is looked for, and how far back the place where a
/// fighter was KO'd.
const LOOK: usize = 400;

/// Action states (the public action-state list's numbers).
mod state {
    /// DeadDown, DeadLeft, DeadRight, DeadUp: a blast-zone KO.
    pub const BLAST_KO: std::ops::RangeInclusive<u16> = 0..=3;
    /// DeadUpFallHitCamera, ...Flat, ...Ice: a screen KO's hit on the screen.
    pub const SCREEN_HIT: [u16; 3] = [7, 8, 10];
    /// The respawn platform's descent.
    pub const REBIRTH: u16 = 12;
    pub const THROW_HI: u16 = 221;
    pub const THROWN_HI: u16 = 241;
    /// A tumbling fighter bouncing off a wall or ceiling.
    pub const DOWN_REFLECT: u16 = 335;
    /// DamageFlyHi .. DamageFlyRoll: a hit strong enough to send the fighter flying.
    pub const DAMAGE_FLY: std::ops::RangeInclusive<u16> = 87..=91;
    /// DownDamageU, DownDamageD: hit while lying (the game counts it as a flying hit).
    pub const DOWN_DAMAGE: [u16; 2] = [185, 193];
    /// DownBoundU, DownBoundD, ShieldBreakDownU, ShieldBreakDownD: hitting the ground lying.
    pub const GROUND_BOUNCE: [u16; 4] = [183, 191, 207, 208];
}

/// A flying hit's quake by its hitstun (knockback × 0.4, `ftCo_8008DCE0` with `PlCo.dat`'s
/// thresholds +0x170 and +0x174: 50 and 70 in NTSC 1.02).
const MEDIUM_HIT: f32 = 50.0;
const LARGE_HIT: f32 = 70.0;

/// Pokémon Stadium's stage id.
const STADIUM: u16 = 3;

/// Pokémon Stadium's big screen frames itself while it shows a transformation's picture
/// (`fn_801D11E4` sets the subject up, display modes 2 to 6 turn it on).
const SCREEN_SUBJECT: Subject = Subject::Area {
    point: Vec2::new(0.0, 30.0),
    left: -25.0,
    right: 25.0,
    up: 10.0,
    down: -10.0,
};

/// Kirby's external character id (his up throw leaves both fighters' camera points behind).
const KIRBY: u8 = 4;

/// What the camera needs from the stage and the cast.
pub struct CameraSetup<'a> {
    pub stage: &'a StageCamera,
    pub quakes: &'a QuakeModel,
    /// When the stage itself shakes the camera, in frames after the match's start.
    pub shakes: &'a [std::ops::Range<i32>],
    /// Frames from a screen KO's hit to its second shake ([`svr_render3d::gamecam::screen_ko_quake_delay`]).
    pub screen_ko_delay: Option<usize>,
    pub fighters: &'a [Fighter],
    pub items: &'a ItemLibrary,
}

/// The game camera after frame index `i` of `game`.
pub fn camera_at(setup: &CameraSetup, game: &GameFrames, i: usize) -> GameCamera {
    run(setup, game, i.saturating_sub(RUN), i, |_, _| {})
}

/// As [`camera_at`], with the camera a frame earlier before it (at the start: the same).
pub fn cameras_at(setup: &CameraSetup, game: &GameFrames, i: usize) -> [GameCamera; 2] {
    let mut last = None;
    let now = run(setup, game, i.saturating_sub(RUN), i, |k, cam| {
        if k + 1 == i {
            last = Some(cam.clone());
        }
    });
    [last.unwrap_or_else(|| now.clone()), now]
}

/// Run the game camera over the frame indices `start` to `i`; `each` sees it after every one.
pub fn run(
    setup: &CameraSetup,
    game: &GameFrames,
    start: usize,
    i: usize,
    mut each: impl FnMut(usize, &GameCamera),
) -> GameCamera {
    let n = game.players.len();
    // the fighters' subjects, then the stage's
    let mut cam = GameCamera::new(*setup.stage, n + 1).with_quakes(setup.quakes.clone());
    let mut subjects = vec![Subject::Off; n + 1];
    let mut boxes = vec![SubjectBox::default(); n + 1];
    let mut quakes = Vec::new();
    let stadium: Vec<_> = match game.stage {
        STADIUM => game
            .stage_events
            .stadium
            .iter()
            .map(|s| (s.frame, s.event, s.kind))
            .collect(),
        _ => Vec::new(),
    };
    if start == 0 {
        // before the first frame the game has it look at everyone's place, and jumps there
        // (`Camera_8002F3AC`)
        let spawn: Vec<Subject> = (0..n)
            .map(|t| subject(game, t, 0, true))
            .chain([Subject::Off])
            .collect();
        for (t, track) in game.players.iter().enumerate() {
            if let Some(s) = track.at(0) {
                boxes[t] = camera_box(setup.fighters, t, s.character);
            }
        }
        // (twice: how much is shown below the fighters depends on the camera's distance, which
        // the first jump changes; measured, the game's stands still from its first frame)
        for _ in 0..2 {
            cam.step(&spawn, &boxes, &[]);
            cam.settle();
        }
    }
    for k in start..=i {
        quakes.clear();
        let frame = game.first.saturating_add(i32::try_from(k).unwrap_or(i32::MAX));
        let age = frame.saturating_sub(svr_render3d::stage_scene::FIRST_FRAME);
        let shakes = setup.shakes.iter().any(|r| r.contains(&age));
        // (Dream Land: Whispy's wind)
        let blows = game
            .stage_events
            .whispy_at(frame)
            .is_some_and(|w| w.direction != 0);
        if shakes || blows || svr_render3d::stadium::shaking(&stadium, frame) {
            quakes.push(Quake::Loop);
        }
        subjects[n] = match svr_render3d::stadium::screen_at(&stadium, frame) {
            Some(_) => SCREEN_SUBJECT,
            None => Subject::Off,
        };
        for (t, track) in game.players.iter().enumerate() {
            subjects[t] = subject(game, t, k, k == start);
            if let Some(s) = track.at(k) {
                boxes[t] = camera_box(setup.fighters, t, s.character);
            }
            let mut now = by_move(track, setup.fighters, t, k, &mut quakes);
            now.extend(screen_quake(track, k, setup.screen_ko_delay));
            now.into_iter().for_each(|q| cam.shake_now(q));
            quakes.extend(quake(track, k));
        }
        for it in game.items(frame) {
            by_item(setup.items, game, frame, it, &mut quakes)
                .into_iter()
                .for_each(|q| cam.shake_now(q));
        }
        let items = framed_items(setup.items, game.items(frame));
        cam.frame_items(&items, &setup.items.frame_box);
        cam.step(&subjects, &boxes, &quakes);
        if k == start && start > 0 {
            cam.settle();
        }
        each(k, &cam);
    }
    cam
}

/// The items among `items` that the camera frames.
fn framed_items(lib: &ItemLibrary, items: &[ItemState]) -> Vec<ItemSubject> {
    let framed = |i: &ItemState| Some(lib.models.get(&i.kind)?.article.framed);
    let subject = |i: &ItemState| {
        Some(ItemSubject {
            id: i.spawn_id,
            pos: Vec2::new(i.x, i.y),
            inside: match framed(i)? {
                Framed::Never => return None,
                Framed::Always => false,
                Framed::Inside => true,
            },
        })
    };
    items.iter().filter_map(subject).collect()
}

/// The camera box of the character `character` of track `track`.
fn camera_box(fighters: &[Fighter], track: usize, character: u8) -> SubjectBox {
    let mine = || fighters.iter().filter(|f| f.track == track);
    mine()
        .find(|f| f.character == character)
        .or_else(|| mine().next())
        .map_or_else(SubjectBox::default, |f| f.assets.camera_box)
}

/// What track `t`'s fighter does to its camera subject on frame index `k`. `fresh`: the
/// camera's first frame (a fighter already in a KO then is placed where it was KO'd).
fn subject(game: &GameFrames, t: usize, k: usize, fresh: bool) -> Subject {
    let Some(track) = game.players.get(t) else {
        return Subject::Off;
    };
    let Some(s) = track.at(k).filter(|s| s.present) else {
        return Subject::Off;
    };
    let pos = Vec2::new(s.x, s.y);
    let prev = k.checked_sub(1).and_then(|p| track.at(p)).filter(|p| p.present);
    let Some(prev) = prev else {
        // the fighter's first frame in the game
        return Subject::Spawn {
            pos,
            facing: s.facing,
        };
    };
    // Kirby's up throw only moves the camera's bone, not its point: his and his victim's stay
    let kirby_throw = |p: &PlayerTrack| {
        p.at(k)
            .is_some_and(|o| o.state == state::THROW_HI && o.character == KIRBY)
    };
    if (s.state == state::THROW_HI && s.character == KIRBY)
        || (s.state == state::THROWN_HI
            && game
                .players
                .iter()
                .enumerate()
                .any(|(o, p)| o != t && kirby_throw(p)))
    {
        return if fresh {
            Subject::Track {
                pos,
                facing: s.facing,
            }
        } else {
            Subject::Frozen
        };
    }
    // the respawn platform stops where the fighter is on its first frame after it
    let stop = if s.state == state::REBIRTH {
        (k..k + LOOK)
            .map_while(|j| track.at(j))
            .find(|p| p.state != state::REBIRTH)
            .map_or(pos, |p| Vec2::new(p.x, p.y))
    } else {
        pos
    };
    let out = subject_for(s.state, prev.state != s.state, pos, s.facing, stop);
    if fresh && out == Subject::Frozen {
        // where the fighter was before the KO
        if let Some(p) = (k.saturating_sub(LOOK)..k)
            .rev()
            .filter_map(|j| track.at(j))
            .find(|p| p.present && !state::BLAST_KO.contains(&p.state))
        {
            return Subject::Track {
                pos: Vec2::new(p.x, p.y),
                facing: p.facing,
            };
        }
    }
    out
}

/// The screen shake a screen KO asks for on frame index `k`: as it hits the screen, and as it is
/// gone `delay` frames later. The game asks in its animation phase
/// ([`GameCamera::shake_now`]).
fn screen_quake(track: &PlayerTrack, k: usize, delay: Option<usize>) -> Option<Quake> {
    let hit = |j: usize| {
        let s = track.at(j).filter(|p| p.present);
        s.is_some_and(|s| state::SCREEN_HIT.contains(&s.state))
    };
    let entered = |j: usize| hit(j) && !j.checked_sub(1).is_some_and(hit);
    let gone = |d: usize| {
        k.checked_sub(d)
            .is_some_and(|began| entered(began) && (began..=k).all(hit))
    };
    (entered(k) || delay.is_some_and(gone)).then_some(Quake::Large)
}

/// The screen shake `track`'s fighter asks for on frame index `k`: a blast-zone KO, a bounce off
/// the ground, a wall or ceiling, a hit that sends it flying.
fn quake(track: &PlayerTrack, k: usize) -> Option<Quake> {
    let s = track.at(k).filter(|s| s.present)?;
    let state_at = |j: usize| track.at(j).filter(|p| p.present).map(|p| p.state);
    let prev = k.checked_sub(1).and_then(state_at);
    let entered = |is: &dyn Fn(u16) -> bool| is(s.state) && !prev.is_some_and(is);
    if entered(&|v| state::BLAST_KO.contains(&v)) {
        return Some(Quake::Large);
    }
    if entered(&|v| state::GROUND_BOUNCE.contains(&v)) {
        return Some(Quake::Large);
    }
    // a flying hit (also a new one while flying: the state starts again) that leaves the fighter
    // in the air
    let flying = |v: u16| state::DAMAGE_FLY.contains(&v) || state::DOWN_DAMAGE.contains(&v);
    let again = k
        .checked_sub(1)
        .and_then(|j| track.at(j))
        .is_some_and(|p| p.state == s.state && s.state_age < p.state_age);
    if flying(s.state) && (prev != Some(s.state) || again) && s.airborne {
        return Some(if s.misc >= LARGE_HIT {
            Quake::Large
        } else if s.misc >= MEDIUM_HIT {
            Quake::Medium
        } else {
            Quake::Small
        });
    }
    entered(&|v| v == state::DOWN_REFLECT).then_some(Quake::Small)
}

/// Bowser's external character id, his fire breath (ground, air) and which of his special
/// attributes says how many frames apart it shakes the camera.
const BOWSER: u8 = 5;
const BREATH: [u16; 2] = [342, 345];
const BREATH_SHAKES: usize = 0x20 / 4;
/// Kirby as a stone landing: from its start or its fall in the air to the same on the ground.
const STONE_LANDS: [(u16, u16); 2] = [(396, 393), (397, 394)];

/// The screen shakes track `t`'s fighter's move asks for on frame index `k`: by its script, or
/// by its code. Returned are those asked for in the animation phase ([`GameCamera::shake_now`]),
/// the others go to `later`.
fn by_move(
    track: &PlayerTrack,
    fighters: &[Fighter],
    t: usize,
    k: usize,
    later: &mut Vec<Quake>,
) -> Vec<Quake> {
    let state_at = |j: usize| track.at(j).filter(|p| p.present);
    let Some(s) = state_at(k) else {
        return Vec::new();
    };
    let Some(f) = fighters
        .iter()
        .find(|f| f.track == t && f.character == s.character)
    else {
        return Vec::new();
    };
    later.extend(f.cues.shakes(k));
    let mut now = Vec::new();
    let before = k.checked_sub(1).and_then(state_at);
    if s.character == BOWSER && BREATH.contains(&s.state) {
        let for_ = (0..k)
            .rev()
            .take_while(|&j| state_at(j).is_some_and(|p| BREATH.contains(&p.state)));
        let apart = f.assets.special_attributes.get(BREATH_SHAKES);
        let apart = apart.map_or(0, |v| v.to_bits() as usize);
        let frames = for_.take(3600).count();
        if frames > 0 && (frames - 1).checked_rem(apart) == Some(0) {
            now.push(Quake::Small);
        }
    }
    if s.character == KIRBY && before.is_some_and(|b| STONE_LANDS.contains(&(b.state, s.state))) {
        later.push(Quake::Large);
    }
    now
}

/// PK Flash's explosion and Din's Fire's, and what they come from.
const BLASTS: [(u16, u16); 3] = [(0x4e, 0x44), (0x92, 0x91), (0x6d, 0x6c)];

/// The screen shakes `it` asks for on `frame`: by its script (to `later`), or an explosion when
/// it goes off (returned: asked for in the animation phase).
fn by_item(
    lib: &ItemLibrary,
    game: &GameFrames,
    frame: Frame,
    it: &ItemState,
    later: &mut Vec<Quake>,
) -> Option<Quake> {
    let m = lib.models.get(&it.kind)?;
    if let Some(s) = m.article.states.get(usize::from(it.state)) {
        let age = it.state_age as f32;
        let from = (it.state_age > 0).then_some(age - 1.0);
        later.extend(s.script.between(from, age).iter().filter_map(Quake::asked));
    }
    if it.state_age == 0
        && let Some(&(_, from)) = BLASTS.iter().find(|(k, _)| *k == it.kind)
        && let Some(held) = items::held_for(game, it, frame, from)
        && let Some(full) = m.article.own.first().map(|w| f32::from_bits(*w))
    {
        return Quake::of_blast((held as f32 / full).min(1.0), it.kind == 0x6d);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> GameFrames {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../test/fixtures")
            .join(name);
        let r = svr_replay::read_frames(&p).unwrap();
        GameFrames::from_replay(&r).unwrap()
    }

    fn index(g: &GameFrames, frame: i32) -> usize {
        usize::try_from(frame - g.first).unwrap()
    }

    #[test]
    fn ko_quakes_and_subjects() {
        let g = fixture("ko-fd-puff-falcon-v3.20.slp");
        // Puff's bottom KO: one large quake on the first dead frame, none after
        let puff = &g.players[0];
        let ko = index(&g, 3296);
        assert_eq!(puff.at(ko).map(|s| s.state), Some(0));
        assert_eq!(quake(puff, ko), Some(Quake::Large));
        assert_eq!(quake(puff, ko - 1), None);
        assert_eq!(quake(puff, ko + 1), None);
        // dead: the subject stays; on the camera's first frame it is placed where Puff was
        assert_eq!(subject(&g, 0, ko + 1, false), Subject::Frozen);
        let Subject::Track { pos, .. } = subject(&g, 0, ko + 1, true) else {
            panic!("not placed");
        };
        assert!(pos.y > -140.0 && pos.y < -100.0, "{pos:?}");
        // the match's first frame spawns everyone
        assert!(matches!(subject(&g, 1, 0, false), Subject::Spawn { .. }));
        // the camera is finite and inside the stage's reach on every 100th frame
        let setup = CameraSetup {
            stage: &StageCamera::default(),
            quakes: &QuakeModel::default(),
            shakes: &[],
            screen_ko_delay: Some(43),
            fighters: &[],
            items: &ItemLibrary::default(),
        };
        for i in (0..=index(&g, g.last)).step_by(100) {
            let c = camera_at(&setup, &g, i);
            assert!(c.eye.is_finite() && c.interest.is_finite(), "{i}");
            assert!(c.eye.z > 0.0 && c.interest.x.abs() < 400.0, "{i}: {c:?}");
        }
    }

    #[test]
    fn items_without_a_model_neither_shake_nor_draw_the_camera() {
        let g = fixture("broken-truncated.slp");
        let lib = ItemLibrary::default();
        let mut seen = 0;
        for f in g.first..=g.last {
            seen += g.items(f).len();
            assert!(framed_items(&lib, g.items(f)).is_empty());
            let mut later = Vec::new();
            for i in g.items(f) {
                assert_eq!(by_item(&lib, &g, f, i, &mut later), None);
            }
            assert!(later.is_empty());
        }
        assert!(seen > 0);
    }

    #[test]
    fn hits_and_ground_bounces_shake() {
        let g = fixture("ko-fd-puff-falcon-v3.20.slp");
        let (mut flying, mut bounces) = (0, 0);
        for track in &g.players {
            for k in 1..=index(&g, g.last) {
                let (Some(s), Some(p)) = (track.at(k), track.at(k - 1)) else {
                    continue;
                };
                if s.state == p.state {
                    continue;
                }
                if state::GROUND_BOUNCE.contains(&s.state) {
                    bounces += 1;
                    assert_eq!(quake(track, k), Some(Quake::Large), "{k}");
                }
                if state::DAMAGE_FLY.contains(&s.state) && s.airborne {
                    flying += 1;
                    let want = if s.misc >= LARGE_HIT {
                        Quake::Large
                    } else if s.misc >= MEDIUM_HIT {
                        Quake::Medium
                    } else {
                        Quake::Small
                    };
                    assert_eq!(quake(track, k), Some(want), "{k}");
                }
            }
        }
        assert!(flying > 0 && bounces > 0, "{flying} {bounces}");
    }
}
