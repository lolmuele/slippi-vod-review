//! The 3D view's camera: the game's own match camera ([`svr_render3d::gamecam`]) run over the
//! frames before the one shown, so it is where the game's was and stays a pure function of the
//! frame.

use super::fighters::Fighter;
use crate::viewer::sources::twod::frames::{GameFrames, PlayerTrack};
use glam::Vec2;
use svr_render3d::gamecam::{GameCamera, Quake, QuakeModel, StageCamera, Subject, SubjectBox, subject_for};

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
}

/// The game camera after frame index `i` of `game`.
pub fn camera_at(setup: &CameraSetup, game: &GameFrames, i: usize) -> GameCamera {
    run(setup, game, i.saturating_sub(RUN), i, |_, _| {})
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
    for k in start..=i {
        quakes.clear();
        let frame = game.first.saturating_add(i32::try_from(k).unwrap_or(i32::MAX));
        let age = frame.saturating_sub(svr_render3d::stage_scene::FIRST_FRAME);
        let shakes = setup.shakes.iter().any(|r| r.contains(&age));
        if shakes || svr_render3d::stadium::shaking(&stadium, frame) {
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
            quakes.extend(quake(track, k, setup.screen_ko_delay));
        }
        cam.step(&subjects, &boxes, &quakes);
        if k == start && start > 0 {
            cam.settle();
        }
        each(k, &cam);
    }
    cam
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

/// The screen shake `track`'s fighter asks for on frame index `k`: a blast-zone KO, a screen
/// KO's hit and its drop `screen_ko_delay` frames later, a bounce off a wall or ceiling.
fn quake(track: &PlayerTrack, k: usize, screen_ko_delay: Option<usize>) -> Option<Quake> {
    let s = track.at(k).filter(|s| s.present)?;
    let state_at = |j: usize| track.at(j).filter(|p| p.present).map(|p| p.state);
    let prev = k.checked_sub(1).and_then(state_at);
    let entered = |is: &dyn Fn(u16) -> bool| is(s.state) && !prev.is_some_and(is);
    if entered(&|v| state::BLAST_KO.contains(&v)) {
        return Some(Quake::Large);
    }
    let hit = |v: u16| state::SCREEN_HIT.contains(&v);
    if entered(&hit) {
        return Some(Quake::Large);
    }
    if hit(s.state)
        && let Some(d) = screen_ko_delay
        && let Some(began) = k.checked_sub(d)
        && state_at(began).is_some_and(hit)
        && !began.checked_sub(1).and_then(state_at).is_some_and(hit)
        && (began..=k).all(|j| state_at(j).is_some_and(hit))
    {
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
        assert_eq!(quake(puff, ko, Some(43)), Some(Quake::Large));
        assert_eq!(quake(puff, ko - 1, Some(43)), None);
        assert_eq!(quake(puff, ko + 1, Some(43)), None);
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
        };
        for i in (0..=index(&g, g.last)).step_by(100) {
            let c = camera_at(&setup, &g, i);
            assert!(c.eye.is_finite() && c.interest.is_finite(), "{i}");
            assert!(c.eye.z > 0.0 && c.interest.x.abs() < 400.0, "{i}: {c:?}");
        }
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
                    assert_eq!(quake(track, k, Some(43)), Some(Quake::Large), "{k}");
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
                    assert_eq!(quake(track, k, Some(43)), Some(want), "{k}");
                }
            }
        }
        assert!(flying > 0 && bounces > 0, "{flying} {bounces}");
    }
}
