//! What is heard around the fight: how star and screen KOs end, somebody out of the picture or
//! falling low, and the crowd.

use super::super::super::twod::frames::GameFrames;
use super::super::effects::{EffectLibrary, knockback, struck_by_whom, unmoved};
use super::super::fighters::Fighter;
use super::super::follow::{self, CameraSetup};
use super::super::screen::camera_bone;
use super::{DAMAGE, FROZEN, List, When};
use glam::Vec3;
use std::collections::HashMap;
use svr_core::Frame;
use svr_render3d::camera::{Bounds, Camera};
use svr_render3d::gamecam::{SCREEN_ASPECT, StageCamera, projection_for};
use svr_render3d::ground::Ground;
use svr_render3d::hsd::archive::Archive;
use svr_render3d::iso::GameFiles;
use svr_render3d::sound::crowd::{Arena, Crowd, Fan, Heard, Numbers};
use svr_render3d::sound::cues::{id, track};
use svr_render3d::sound::library::Library;
use svr_render3d::sound::mixer::Start;
use svr_render3d::sound::{NONE, SoundId, lasts};
use svr_render3d::stage::StageFile;

/// Star KOs, frozen and not, and screen KOs.
const STAR: [u16; 2] = [4, 5];
const SCREEN: std::ops::RangeInclusive<u16> = 6..=10;

/// How the star and screen KOs end.
pub fn ends(effects: &EffectLibrary, fighters: &[Fighter], game: &GameFrames, out: &mut List) {
    for t in &game.players {
        for i in 1..t.len() {
            let (Some(b), Some(s)) = (t.at(i - 1), t.at(i)) else {
                continue;
            };
            if b.state == s.state {
                continue;
            }
            let n = game.first + i as i32;
            let voices = fighters
                .iter()
                .find(|f| game.players.get(f.track).is_some_and(|o| std::ptr::eq(o, t)))
                .map(|f| &f.assets.voices);
            let voice = track::of(track::VOICE, t.port, t.follower);
            let mut end = |at: Frame, id: SoundId| {
                if at <= game.last {
                    out.stop(at, When::Rest, voice);
                    out.plain(at, When::Rest, id);
                }
            };
            if STAR.contains(&s.state)
                && let Some(ko) = &effects.star
            {
                end(n + ko.gone(), id::TWINKLE);
            }
            if SCREEN.contains(&s.state)
                && let Some(ko) = &effects.screen
            {
                let hits = n + ko.wait + ko.coming;
                end(hits + ko.stuck + ko.sliding, id::DEAD);
                if let Some(v) = voices {
                    let shout = super::cues::any(&v.hurt_badly, super::cues::dice([n as u64, 7, 0]));
                    out.start(hits, When::Rest, Start::of(shout, 127, 64, voice));
                }
            }
        }
    }
}

/// How often the beep comes while somebody is out of the picture.
const BEEPS: i32 = 51;
/// Half of where the lens can be, in the game's screen units: past its sides one is out to the
/// left or right, not above or below.
const LENS_ROOM: [f32; 2] = [252.7, 162.7];
/// Not in the game, dead or coming back.
const NOT_THERE: std::ops::RangeInclusive<u16> = 0..=13;
/// How far up a fighter's middle is about.
const MIDDLE: f32 = 8.0;
/// When the match is on: nobody has a lens before.
const ON: Frame = 0;

/// The beeping while somebody is out of the picture to a side.
pub fn away(setup: &CameraSetup, game: &GameFrames, out: &mut List) {
    let bounds = Bounds {
        min: Vec3::splat(-300.0),
        max: Vec3::splat(300.0),
    };
    let mut beeps = Beeps::default();
    follow::run(setup, game, 0, game.index(game.last), |i, cam| {
        let n = game.first + i as i32;
        if n < ON {
            return;
        }
        let (fov, aspect) = projection_for(cam.fov, SCREEN_ASPECT);
        let camera = Camera::looking(cam.shown_eye(), cam.shown_interest(), fov, &bounds);
        let view = camera.view_projection(aspect);
        let side = |t: &super::super::super::twod::frames::PlayerTrack| {
            let s = t.at(i).filter(|s| !NOT_THERE.contains(&s.state))?;
            let seen = |at: Vec3| {
                let at = view * at.extend(1.0);
                [at.x / at.w * 320.0, at.y / at.w * 240.0]
            };
            let [x, y] = seen(Vec3::new(s.x, s.y + MIDDLE, 0.0));
            if x.abs() < 240.0 && y.abs() < 180.0 {
                return None;
            }
            let track = game.players.iter().position(|o| std::ptr::eq(o, t))?;
            let at = camera_bone(setup.fighters, game, track, i)?;
            let [x, y] = seen(at);
            let outside = x.abs() >= 320.0 || y.abs() >= 240.0;
            let [w, h] = LENS_ROOM;
            (outside && x.abs() * h >= y.abs() * w).then_some(x > 0.0)
        };
        let sides = game.players.iter().filter(|t| !t.follower && !t.cpu);
        if beeps.step(&sides.map(side).collect::<Vec<_>>()) {
            out.start(n, When::Rest, Start::of(id::AWAY, 127, 64, track::CROWD));
        }
    });
}

/// When it beeps: once somebody is out to a side, and again and again.
#[derive(Default)]
struct Beeps {
    /// Who is out, in the order they got their places, and to which side.
    out: [Option<(usize, bool)>; 4],
    first: Option<usize>,
    count: i32,
}

impl Beeps {
    /// The next frame, with who is out on which side (right: true). Whether it beeps.
    fn step(&mut self, sides: &[Option<bool>]) -> bool {
        let mut beeps = false;
        if self.out.iter().all(Option::is_none) {
            self.first = None;
            self.count = 0;
        }
        for place in 0..self.out.len() {
            let Some((_, side)) = self.out[place] else {
                continue;
            };
            match self.first {
                None => self.first = Some(place),
                Some(f) if self.out[f].is_some_and(|(_, s)| s == side) => {
                    beeps |= self.count == 0;
                    self.count = (self.count + 1) % BEEPS;
                }
                _ => {}
            }
        }
        for (k, side) in sides.iter().enumerate() {
            let place = self.out.iter().position(|p| p.is_some_and(|(j, _)| j == k));
            match (place, side) {
                (Some(p), None) => self.out[p] = None,
                (None, Some(s)) => {
                    if let Some(free) = self.out.iter_mut().find(|p| p.is_none()) {
                        *free = Some((k, *s));
                    }
                }
                _ => {}
            }
        }
        beeps
    }
}

/// Falling below the stage.
pub fn low(camera: &StageCamera, stage: &StageFile, fighters: &[Fighter], game: &GameFrames, out: &mut List) {
    let Some(blast) = stage.blast_zones() else { return };
    let line = 0.5 * (camera.limits.bottom + blast.bottom);
    let back = 0.5 * (camera.limits.bottom + line);
    for t in &game.players {
        if !fighters
            .iter()
            .any(|f| game.players.get(f.track).is_some_and(|o| std::ptr::eq(o, t)))
        {
            continue;
        }
        let mut below = false;
        for i in 1..t.len() {
            let (Some(b), Some(s)) = (t.at(i - 1), t.at(i)) else {
                continue;
            };
            if below {
                below = !(b.y <= back && s.y > back) && s.state != 12;
            } else if s.state > 10 && b.y >= line && s.y < line {
                below = true;
                out.plain(game.first + i as i32, When::Moving, id::BELOW);
            }
        }
    }
}

/// The speed a hit sends one flying at per knockback.
const SPEED: f32 = 0.03;

/// The tracks of the crowd's two voices: ours, the game has them by their handles.
const GASPS: u32 = 0x100;
const CHANTS: u32 = 0x101;
/// Getting back: the landings' first state, the ledge, and falling helplessly.
const LEDGE: u16 = 252;
const FALL_SPECIAL: u16 = 35;

/// The crowd through the match.
pub fn crowd(files: &mut GameFiles, fighters: &[Fighter], game: &GameFrames, out: &mut List) {
    let mut numbers = || {
        let common = files.read(svr_render3d::thrown::COMMON_FILE).ok()?;
        Numbers::parse(&Archive::parse(&common).ok()?)
    };
    let Some(numbers) = numbers() else { return };
    let Some(ground) = fighters.first().map(|f| f.ground.clone()) else {
        return;
    };
    let Some(arena) = arena(&ground) else { return };
    let chant = |k: usize| {
        let f = fighters.iter().find(|f| f.track == k);
        f.map_or(NONE, |f| f.assets.voices.chant)
    };
    let ids = (0..game.players.len()).map(chant).chain(id::OOH);
    let ids: Vec<SoundId> = ids.filter(|i| *i != NONE).collect();
    let Ok(library) = Library::load(files, ids.iter().copied()) else {
        return;
    };
    let library = std::sync::Arc::new(library);
    let times: HashMap<SoundId, i32> = ids
        .into_iter()
        .map(|i| (i, (lasts(&library, i) * 60.0).ceil() as i32))
        .collect();
    let mut crowd = Crowd::new(numbers, arena, times);
    let mut flying = vec![0.0f32; game.players.len()];
    for i in 1..=game.index(game.last) {
        let n = game.first + i as i32;
        let there = game.players.iter().enumerate().filter_map(|(k, t)| {
            let s = t.at(i)?;
            (s.state > 11).then_some((k, s.y))
        });
        crowd.step(&there.collect::<Vec<_>>());
        let mut hit = Vec::new();
        for (k, t) in game.players.iter().enumerate() {
            let (Some(b), Some(s)) = (t.at(i - 1), t.at(i)) else {
                flying[k] = 0.0;
                continue;
            };
            if flying[k] > 0.0 {
                let lands = b.airborne && !s.airborne;
                let holds = s.state == LEDGE && b.state != LEDGE;
                if s.state <= 10 {
                    flying[k] = 0.0;
                } else if (lands || holds) && crowd.back(k, s.x, flying[k])
                    || !DAMAGE.contains(&s.state) && !crowd.in_danger(s.x)
                {
                    flying[k] = 0.0;
                }
            }
            if s.state == FALL_SPECIAL && b.state != FALL_SPECIAL && s.airborne {
                crowd.falls(k, b.y);
            }
            let hurt = s.percent > b.percent + 0.01 && !unmoved(b, s);
            if hurt && (DAMAGE.contains(&s.state) || s.state == FROZEN) {
                hit.push(k);
            }
        }
        for k in hit {
            let Some(f) = fighters.iter().find(|f| {
                let s = game.players.get(k).and_then(|t| t.at(i));
                f.track == k && s.is_some_and(|s| s.character == f.character)
            }) else {
                continue;
            };
            let Some(s) = game.players.get(k).and_then(|t| t.at(i)) else {
                continue;
            };
            let way = [s.knockback[0].abs(), s.knockback[1]];
            // (the hitstun is in whole frames; the speed tells more exactly, if nothing slows it)
            let (stun, speed) = (knockback(f, s, Some(i)), way[0].hypot(way[1]) / SPEED);
            let force = if (stun..stun + 2.6).contains(&speed) {
                speed
            } else {
                stun
            };
            flying[k] = crowd.numbers().counts(force, way[1].atan2(way[0]));
            let by = struck_by_whom(game, k, n);
            let fans: Vec<Fan> = game
                .players
                .iter()
                .enumerate()
                .map(|(j, t)| Fan {
                    chant: chant(j),
                    percent: t.at(i).map_or(0.0, |s| s.percent),
                    cpu: t.cpu,
                    flying: flying[j],
                })
                .collect();
            crowd.hit(by, k, &fans);
        }
        for h in crowd.heard() {
            match h {
                Heard::Gasp(id) => out.start(n, When::Rest, Start::of(id, 127, 64, GASPS)),
                Heard::GaspEnds => out.stop(n, When::Rest, GASPS),
                Heard::Chant(id) => out.start(n, When::Rest, Start::of(id, 127, 64, CHANTS)),
                Heard::ChantEnds => out.stop(n, When::Rest, CHANTS),
            }
        }
    }
}

/// Where the ground ends and its lowest floor.
fn arena(ground: &Ground) -> Option<Arena> {
    let points = || ground.floors.iter().flatten();
    let least = |a: usize| points().map(|p| p[a]).reduce(f32::min);
    Some(Arena {
        left: least(0)?,
        right: points().map(|p| p[0]).reduce(f32::max)?,
        bottom: least(1)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_beeps_while_somebody_is_out() {
        let mut b = Beeps::default();
        let mut heard = Vec::new();
        for n in 0..140 {
            let out = (10..130).contains(&n).then_some(true);
            if b.step(&[None, out]) {
                heard.push(n);
            }
        }
        assert_eq!(heard, [12, 63, 114]);
        // out again: from the start
        assert!(!b.step(&[None, Some(false)]));
        assert!(!b.step(&[None, Some(false)]));
        assert!(b.step(&[None, Some(false)]));
    }
}
