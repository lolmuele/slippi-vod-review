//! What a match sounds like: every sound it starts, worked out once from the replay when the view
//! is loaded (see `svr_render3d::sound`). The scripts of the actions, the items and the colour
//! animations name most of them; hits, voices, shields, techs, deaths and the announcer come from
//! what the replay shows happening.

mod around;
mod own;

use super::super::twod::frames::{GameFrames, PlayerState, PlayerTrack};
use super::colors;
use super::effects::EffectLibrary;
use super::effects::{field, into_the_floor, knockback, shield_hit, state_at, struck_by, unmoved};
use super::fighters::{Fighter, shown};
use super::follow::CameraSetup;
use super::items::Places;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use svr_core::Frame;
use svr_render3d::colanim::Table;
use svr_render3d::effects::events::{
    Begins, begins, damage_frames, parting_events, script_events, swallowed,
};
use svr_render3d::effects::knock;
use svr_render3d::hsd::archive::Archive;
use svr_render3d::iso::GameFiles;
use svr_render3d::item::ItemLibrary;
use svr_render3d::script::{Event, ScriptSound};
use svr_render3d::sound::cues::{self, HitSounds, Limits, Said, id, track};
use svr_render3d::sound::floors::Floors;
use svr_render3d::sound::is_sound;
use svr_render3d::sound::library::Library;
use svr_render3d::sound::mixer::Start;
use svr_render3d::stage::StageFile;

/// Something that happens to the sounds on a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cue {
    pub frame: Frame,
    pub act: Act,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Start(Start),
    /// What sounds on this track stops.
    Stop(u32),
}

/// A match's sounds, ready to play.
#[derive(Clone, Debug, Default)]
pub struct Sounds {
    /// In order.
    pub cues: Vec<Cue>,
    pub library: Arc<Library>,
}

impl Sounds {
    /// What happens after frame `from` up to `to`.
    pub fn between(&self, from: Frame, to: Frame) -> &[Cue] {
        let at = |f: Frame| self.cues.partition_point(|c| c.frame <= f);
        self.cues.get(at(from)..at(to)).unwrap_or_default()
    }
}

/// The tables the sounds are found by.
struct Tables {
    hits: HitSounds,
    limits: Limits,
    floors: Floors,
}

impl Tables {
    fn load(files: &mut GameFiles, stage: u16) -> Option<Tables> {
        let common = Archive::parse(&files.read(svr_render3d::thrown::COMMON_FILE).ok()?).ok()?;
        let dol = files.read_dol().ok()?;
        Some(Tables {
            hits: HitSounds::from_dol(&dol)?,
            limits: Limits::parse(&common)?,
            floors: Floors::from_dol(&dol, stage).unwrap_or_default(),
        })
    }

    /// The material of the floor under `f`, who is as `s` on frame `n` (0: an ordinary one).
    fn under(&self, f: &Fighter, game: &GameFrames, n: Frame, s: &PlayerState) -> u8 {
        if s.airborne {
            return 0;
        }
        f.ground.material(s.x, s.y, field(game, n))
    }
}

/// Work out the sounds of `game` and read them from the disc at `iso` (on the loader thread).
/// `None` when the disc has none we can play.
pub fn load(
    iso: &Path,
    camera: &CameraSetup,
    stage: &StageFile,
    effects: &EffectLibrary,
    game: &GameFrames,
) -> Option<Sounds> {
    let (fighters, items) = (camera.fighters, camera.items);
    let mut files = GameFiles::open_iso(iso).ok()?;
    let tables = Tables::load(&mut files, game.stage)?;
    let mut out = List::default();
    plan(&tables, fighters, items, effects, game, &mut out);
    around::ends(effects, fighters, game, &mut out);
    around::away(camera, game, &mut out);
    around::low(camera.stage, stage, fighters, game, &mut out);
    around::crowd(&mut files, fighters, game, &mut out);
    let cues = out.done();
    let ids = cues.iter().filter_map(|c| match c.act {
        Act::Start(s) => Some(s.id),
        Act::Stop(_) => None,
    });
    match Library::load(&mut files, ids) {
        Ok(library) => Some(Sounds {
            cues,
            library: Arc::new(library),
        }),
        Err(e) => {
            eprintln!("3D view: no sound: {e}");
            None
        }
    }
}

/// How fast one hits the floor who falls on it from `before` to `now`: with its own speed and
/// what is left of the last hit's (which the floor has taken from `now` already).
fn landed_at(before: &PlayerState, now: &PlayerState) -> f32 {
    let [x, y] = before.knockback;
    let speed = x.hypot(y);
    if speed == 0.0 && now.knockback[0] != 0.0 {
        // (hit into it on this very frame)
        return f32::MAX;
    }
    let left = if speed > 0.0 {
        (speed - DECAY).max(0.0) / speed
    } else {
        0.0
    };
    (now.velocity[0] + x * left).hypot(now.velocity[1] + y * left)
}

/// What a hit's speed loses each frame in the air.
const DECAY: f32 = 0.051;

/// When in a frame something happens, first to last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum When {
    Parting,
    Entering,
    Script,
    Moving,
    Hits,
    Rest,
}

#[derive(Default)]
struct List(Vec<(Frame, When, Act)>);

impl List {
    fn start(&mut self, frame: Frame, when: When, mut start: Start) {
        if !is_sound(start.id) {
            return;
        }
        if cues::varies(start.id) {
            let dice = cues::dice([frame as u64, u64::from(start.id), u64::from(start.track)]);
            start.pitch = (dice % 200) as i16 - 100;
        }
        self.0.push((frame, when, Act::Start(start)));
    }

    fn plain(&mut self, frame: Frame, when: When, id: u32) {
        self.start(frame, when, Start::of(id, 127, 64, 0));
    }

    fn stop(&mut self, frame: Frame, when: When, track: u32) {
        self.0.push((frame, when, Act::Stop(track)));
    }

    fn done(mut self) -> Vec<Cue> {
        self.0.sort_by_key(|(f, when, _)| (*f, *when));
        let cue = |(frame, _, act)| Cue { frame, act };
        self.0.into_iter().map(cue).collect()
    }
}

fn plan(
    tables: &Tables,
    fighters: &[Fighter],
    items: &ItemLibrary,
    effects: &EffectLibrary,
    game: &GameFrames,
    out: &mut List,
) {
    let colors = effects.colors.as_ref();
    let places = Places::new(items, fighters, game);
    for k in 0..fighters.len() {
        one(tables, fighters, &places, game, k, out);
    }
    for (k, frame, e) in colour_sounds(colors, fighters, items, game) {
        if let Some(who) = Who::of(fighters, game, k) {
            who.event(out, frame, When::Rest, &e);
        }
    }
    of_items(&places, game, out);
    announcer(game, out);
}

/// Whose sounds.
struct Who<'a> {
    fighter: &'a Fighter,
    port: u8,
    follower: bool,
}

impl<'a> Who<'a> {
    fn of(fighters: &'a [Fighter], game: &GameFrames, k: usize) -> Option<Who<'a>> {
        let fighter = fighters.get(k)?;
        let t = game.players.get(fighter.track)?;
        Some(Who {
            fighter,
            port: t.port,
            follower: t.follower,
        })
    }

    fn track(&self, base: u8) -> u32 {
        track::of(base, self.port, self.follower)
    }

    /// Dice of its own for frame `n`.
    fn dice(&self, n: Frame) -> u64 {
        cues::dice([n as u64, u64::from(self.port), u64::from(self.follower)])
    }

    /// Start `id` on its track `base`, as the game does: a voice takes the other one's place.
    fn say(&self, out: &mut List, n: Frame, when: When, base: u8, id: u32) {
        if !is_sound(id) {
            return;
        }
        match base {
            track::VOICE => out.stop(n, when, self.track(track::VOICE_2)),
            track::VOICE_2 => out.stop(n, when, self.track(track::VOICE)),
            _ => {}
        }
        let track = if base == 0 { 0 } else { self.track(base) };
        out.start(n, when, Start::of(id, 127, 64, track));
    }

    /// The first sounds of an action another took the place of before its first frame was over.
    fn begun(&self, out: &mut List, n: Frame, before: u16, state: u16) {
        let a = &self.fighter.assets;
        for said in cues::entering(&a.code, before, state, &a.voices) {
            if let Said::On(base, id) = said {
                self.say(out, n, When::Entering, base, id);
            }
        }
        for e in a.script(state).into_iter().flat_map(|s| s.between(None, 0.0)) {
            self.event(out, n, When::Entering, &e);
        }
    }

    /// A script's sound.
    fn script(&self, out: &mut List, n: Frame, when: When, s: &ScriptSound) {
        if !is_sound(s.id) {
            if s.id != svr_render3d::sound::NONE && s.track != 0 {
                out.stop(n, when, self.track(s.track));
            }
            return;
        }
        match s.track {
            track::VOICE => out.stop(n, when, self.track(track::VOICE_2)),
            track::VOICE_2 => out.stop(n, when, self.track(track::VOICE)),
            _ => {}
        }
        out.start(n, when, Start::of_script(s, self.port, self.follower));
    }

    fn event(&self, out: &mut List, n: Frame, when: When, e: &Event) {
        match e {
            Event::Sound(s) => self.script(out, n, when, s),
            Event::AnySound { ids, of, how } => {
                let ids = ids.get(..usize::from(*of)).unwrap_or(ids);
                let id = cues::any(ids, self.dice(n));
                self.script(out, n, when, &ScriptSound { id, ..*how });
            }
            Event::SoundOff { track } => out.stop(n, when, self.track(*track)),
            Event::SmashVoice => {
                let id = cues::any(&self.fighter.assets.voices.smash, self.dice(n));
                self.say(out, n, when, track::VOICE, id);
            }
            _ => {}
        }
    }
}

/// The fast fall's bit in the second of the replay's state flag bytes.
const FAST_FALLING: u8 = 0x08;
/// Caught: by a grab (high and low), Captain Falcon's dive, Yoshi, Bowser (on the ground and in
/// the air), Kirby and Mewtwo.
const GRABBED: [u16; 9] = [223, 226, 275, 276, 278, 283, 288, 301, 302];
/// The states of being held by a grab.
const HELD: std::ops::RangeInclusive<u16> = 223..=228;
const GUARD_SET_OFF: u16 = 181;
/// Having the shield up: raising it, holding it, pushed back, reflecting.
const GUARDING: [u16; 4] = [178, 179, 181, 182];
const KNEE_BEND: u16 = 24;
const JUMPS: [u16; 2] = [25, 26];
/// An air dodge, and landing out of it.
const AIR_DODGED: [u16; 2] = [236, 43];
/// Landing, and out of an attack in the air.
const LANDED: [u16; 6] = [42, 70, 71, 72, 73, 74];
/// Where among a fighter's attributes these are.
const JUMP_STARTUP: u16 = 0x38;
const SHIELD_BREAK_FLY: u16 = 205;
/// Hitting the floor on one's back or front.
const DOWN_BOUND: [u16; 2] = [183, 191];
/// `DamageHi1` to `DamageFlyRoll`.
const DAMAGE: std::ops::RangeInclusive<u16> = 75..=91;
/// Jumping, falling and attacking in the air: from where one can fall fast.
const FALLING: [std::ops::RangeInclusive<u16>; 2] = [25..=34, 65..=69];
/// `DamageIce`.
const FROZEN: u16 = 325;
/// Frames of hitstun per knockback.
const HITSTUN: f32 = 0.4;

/// The sounds of fighter `k`.
fn one(tables: &Tables, fighters: &[Fighter], places: &Places, game: &GameFrames, k: usize, out: &mut List) {
    let Some(who) = Who::of(fighters, game, k) else {
        return;
    };
    let f = who.fighter;
    let voices = &f.assets.voices;
    let code = &f.assets.code;
    let Some(track) = game.players.get(f.track) else {
        return;
    };
    let models: Vec<(usize, u8)> = fighters.iter().map(|f| (f.track, f.character)).collect();
    let state = |n: Frame| -> Option<PlayerState> {
        let s = track.at(usize::try_from(n - game.first).ok()?)?;
        shown(&models, k, s.character).then_some(*s)
    };
    let at = |n: Frame| state_at(fighters, &models, track, game.first, k, n);
    let script = |st: u16| f.assets.script(st);
    for (n, e) in parting_events(code, at, script, game.first, game.last) {
        who.event(out, n, When::Parting, &e);
    }
    let events = script_events(code, at, script, game.first, game.last);
    let mut cocked: Option<Frame> = None;
    for same in events.chunk_by(|a, b| a.0 == b.0) {
        let Some(&(n, _)) = same.first() else { continue };
        let made_of = state(n).map_or(0, |s| tables.under(f, game, n, &s));
        // sounds of an ordinary floor not heard on this one
        let mut unheard = 0;
        for (i, (_, e)) in same.iter().enumerate() {
            match e {
                Event::SoundGfx { .. } => {
                    let floor = tables.floors.land(made_of);
                    let own = same.get(i + 2).filter(|(_, e)| matches!(e, Event::Sound(_)));
                    if let (Some(id), Some(_)) = (floor.own[0], own) {
                        out.plain(n, When::Script, id);
                    }
                    if !floor.usual {
                        unheard = 1 + usize::from(own.is_some());
                    }
                }
                Event::Footstep { .. } => {
                    let floor = tables.floors.step(made_of);
                    if let (Some(id), Some((_, Event::Sound(s)))) = (floor.own[0], same.get(i + 1)) {
                        who.script(out, n, When::Script, &ScriptSound { id, ..*s });
                    }
                    unheard = usize::from(!floor.usual);
                }
                Event::Var { idx, value } => {
                    let Some(now) = state(n) else { continue };
                    let share = usize::try_from(n - 1 - game.first).map_or(0.0, |i| f.cues.share(i));
                    if let Some(id) = own::gathering(code, now.state, *idx, *value, share) {
                        who.say(out, n, When::Script, track::ACTION, id);
                    }
                    for (base, id) in own::on_var(code, now.state, now.facing > 0.0, *idx, *value) {
                        if own::cocks(code, *id) && own::BLASTER.contains(&now.state) {
                            let out_since = |s: Frame| {
                                (s..n).all(|k| state(k).is_some_and(|s| own::BLASTER.contains(&s.state)))
                            };
                            if cocked.is_some_and(out_since) {
                                continue;
                            }
                            cocked = Some(n);
                        }
                        who.say(out, n, When::Script, *base, *id);
                    }
                }
                Event::Charge { frames, .. } => {
                    let held = |k: Frame| {
                        let (Some(b), Some(s)) = (state(k - 1), state(k)) else {
                            return false;
                        };
                        s.state == b.state && s.state_age == b.state_age && s.hitlag <= 0.0
                    };
                    let long = (1..=i32::from(*frames)).take_while(|i| held(n + i)).count();
                    if long as f32 >= tables.limits.charged {
                        let at = n + tables.limits.charged.ceil() as i32;
                        out.plain(at, When::Rest, id::CHARGED);
                    }
                }
                Event::Sound(_) if unheard > 0 => {
                    unheard -= 1;
                    continue;
                }
                _ => {}
            }
            who.event(out, n, When::Script, e);
        }
    }
    own::sounds(&who, game, &state, out);
    // sent flying: when that is heard, for how long it stuns
    let mut flying: Option<(Frame, f32)> = None;
    let hits = damage_frames(|n| state(n).map(|s| s.percent), game.first, game.last);
    let mut hits = hits.into_iter().peekable();
    for n in game.first..=game.last {
        let hurt = hits.next_if(|h| *h == n).is_some();
        let Some(now) = state(n) else {
            flying = None;
            continue;
        };
        let Some(b) = state(n - 1) else { continue };
        let new = b.state != now.state || now.state_age < b.state_age && !at(n).is_some_and(|s| s.looped);
        if new {
            let begun = begins(code, Some((b.state, b.state_age)), (now.state, now.state_age));
            if begun != Begins::Carried {
                // (partway in, it still does what its last step brings)
                if begun == Begins::Partway && b.airborne && !now.airborne {
                    let step = f.assets.script(now.state);
                    let step = step.map(|s| s.between(Some(now.state_age - 1.0), now.state_age));
                    for e in step.into_iter().flatten() {
                        who.event(out, n, When::Script, &e);
                    }
                }
                for t in [track::ACTION, track::ACTION_2, track::VOICE_2] {
                    out.stop(n, When::Entering, who.track(t));
                }
            }
            if now.state <= 10 {
                for t in track::ALL {
                    out.stop(n, When::Entering, who.track(t));
                }
            }
            for said in cues::entering(code, b.state, now.state, voices) {
                match said {
                    Said::Plain(id) => out.plain(n, When::Entering, id),
                    Said::On(base, id) => who.say(out, n, When::Entering, base, id),
                    Said::Hush => out.stop(n, When::Entering, who.track(track::VOICE)),
                }
            }
            for (base, id) in own::on_entry(code, b.state, now.state) {
                who.say(out, n, When::Entering, *base, *id);
            }
            // off the ground and more within a frame
            if b.state == KNEE_BEND && !JUMPS.contains(&now.state) {
                let ready = f.assets.attribute(JUMP_STARTUP).unwrap_or(f32::MAX);
                let dodged = AIR_DODGED.contains(&now.state);
                if dodged || now.airborne && b.state_age + 1.0 >= ready {
                    who.begun(out, n, KNEE_BEND, JUMPS[0]);
                }
                if now.state == AIR_DODGED[1] {
                    who.begun(out, n, JUMPS[0], AIR_DODGED[0]);
                }
            }
            if b.state == IN_AN_EGG && now.state != IN_AN_EGG {
                out.plain(n, When::Entering, own::EGG_BREAKS);
            }
            // (as one hits the floor; the others off it have been heard with the hit)
            if OFF_SOMETHING.contains(&now.state) && DAMAGE.contains(&b.state) {
                let weight = f.assets.attribute(knock::WEIGHT).unwrap_or(100.0);
                let force = b.velocity[0]
                    .hypot(b.velocity[1])
                    .max(b.knockback[0].hypot(b.knockback[1]));
                let how = tables.limits.hardness(force * weight);
                out.plain(n, When::Entering, id::KNOCKED_DOWN[how]);
            }
            if now.state == GUARD_SET_OFF && !GUARDING.contains(&b.state) {
                out.plain(n, When::Entering, id::SHIELD_UP);
            }
            if now.state == SHIELD_BREAK_FLY {
                let struck = b.shield - now.shield > 1.0;
                let id = if struck {
                    id::SHIELD_BROKEN
                } else {
                    id::SHIELD_GONE
                };
                out.plain(n, When::Entering, id);
            }
            if DOWN_BOUND.contains(&now.state) {
                let weight = f.assets.attribute(knock::WEIGHT).unwrap_or(100.0);
                let how = tables.limits.hardness(landed_at(&b, &now) * weight);
                let floor = tables.floors.fall(tables.under(f, game, n, &now));
                if let Some(id) = floor.own[how] {
                    out.plain(n, When::Entering, id);
                }
                if floor.usual {
                    out.plain(n, When::Entering, id::KNOCKED_DOWN[how]);
                }
            }
            if GRABBED.contains(&now.state) && !HELD.contains(&b.state) {
                // (the nearest one, who has begun something else with it)
                let near = |o: &&Fighter| {
                    let t = game.players.get(o.track)?;
                    let i = usize::try_from(n - game.first).ok()?;
                    let s = t.at(i).filter(|s| s.character == o.character)?;
                    let far = (s.x - now.x).hypot(s.y - now.y);
                    (o.track != f.track).then_some((far * 100.0) as i32)
                };
                let by = fighters.iter().filter(|o| near(o).is_some()).min_by_key(near);
                if let Some(o) = by {
                    out.plain(n, When::Hits, o.assets.voices.grab);
                }
            }
        }
        let falls = |s: &PlayerState| s.flags.is_some_and(|f| f[1] & FAST_FALLING != 0);
        // (on the frame of a landing only the stick tells)
        let (down, within) = tables.limits.fast_fall;
        let pressed = || {
            let up = |i: i32| state(n - i).is_some_and(|s| s.stick[1] > -down);
            now.stick[1] <= -down && (1..within).any(up)
        };
        let lands = b.airborne && LANDED.contains(&now.state) && FALLING.iter().any(|r| r.contains(&b.state));
        if !falls(&b) && (falls(&now) || lands && b.velocity[1] < 0.0 && pressed()) {
            out.plain(n, When::Moving, id::FAST_FALL);
        }
        if shield_hit(&b, &now) == Some(true) {
            out.plain(n, When::Hits, id::SHIELD_STOPS_IT);
        }
        if hurt && into_the_floor(&b, &now) {
            out.plain(n, When::Hits, id::LAUNCHED);
        } else if hurt && !swallowed(b.state, now.state) {
            let by = struck_by(fighters, places, game, k, n);
            if let Some(h) = by
                && let Some(start) = tables.hits.start(h.sound, h.severity, who.port, who.follower)
            {
                out.start(n, When::Hits, start);
            }
            // (one bounced off the floor isn't sent flying)
            let down = !b.airborne && by.is_some_and(|h| (181..360).contains(&h.angle));
            if (DAMAGE.contains(&now.state) || now.state == FROZEN) && !down && !unmoved(&b, &now) {
                let force = knockback(f, &now, usize::try_from(n - game.first).ok());
                // (heard the frame after)
                let later = i32::from(now.hitlag > 0.0);
                // (let go of by a throw, a frame of it is over)
                flying = Some((n + later, force * HITSTUN + (1 - later) as f32));
            }
        }
        if let Some((_, far)) = flying.take_if(|(at, _)| *at <= n) {
            if far >= tables.limits.launched {
                let (id, shouts) = if far >= tables.limits.launched_far {
                    (id::LAUNCHED_FAR, &voices.hurt_badly)
                } else {
                    (id::LAUNCHED, &voices.hurt)
                };
                out.plain(n, When::Moving, id);
                who.say(out, n, When::Moving, track::VOICE, cues::any(shouts, who.dice(n)));
            }
        }
    }
}

/// How many frames of colour animations are worked out at once.
const STRETCH: i32 = 240;

/// The sounds the fighters' colour animations start: whose, when and what.
fn colour_sounds(
    table: Option<&Table>,
    fighters: &[Fighter],
    items: &ItemLibrary,
    game: &GameFrames,
) -> Vec<(usize, Frame, Event)> {
    let mut out = Vec::new();
    let mut from = game.first;
    while from <= game.last {
        let to = (from + STRETCH - 1).min(game.last);
        let all = colors::run_long(table, fighters, items, game, to, from, STRETCH * 2);
        for (k, c) in all.into_iter().enumerate() {
            let sounds = c.effects.into_iter().filter(|(n, e)| {
                *n >= from
                    && matches!(
                        e,
                        Event::Sound(_) | Event::SoundOff { .. } | Event::AnySound { .. }
                    )
            });
            out.extend(sounds.map(|(n, e)| (k, n, e)));
        }
        from = to + 1;
    }
    out
}

/// Captured in Yoshi's egg.
const IN_AN_EGG: u16 = 277;
/// Bouncing off a wall or a ceiling.
const OFF_SOMETHING: std::ops::RangeInclusive<u16> = 247..=249;
/// Two attacks met.
const REBOUND: u16 = 237;

/// Link's and Young Link's boomerangs: what they sound like in the air (their states then), and
/// how often when the disc doesn't tell.
const BOOMERANGS: [(u16, u32); 2] = [(0x3C, 160_091), (0x3D, 70_091)];
const IN_THE_AIR: std::ops::RangeInclusive<u8> = 1..=3;
const BOOMERANG_EVERY: i32 = 20;

/// Ness's PK Fire once it burns.
const PK_FIRE: u16 = 0x43;
const PK_FIRE_BURNS: u32 = 222;

/// The explosions' sound.
const EXPLODES: u32 = 116;
/// What items sound like as they enter a state, from whichever: Link's bombs, Samus's missiles
/// and bombs, and Yoshi's eggs burst, needles stick in the ground.
const BECOMES: [((u16, u8), u32); 8] = [
    ((0x3A, 5), EXPLODES),
    ((0x3B, 5), EXPLODES),
    ((0x5F, 2), EXPLODES),
    ((0x5F, 3), EXPLODES),
    ((0x5D, 3), EXPLODES),
    ((0x56, 2), own::EGG_BREAKS),
    ((0x4F, 2), 270_137),
    ((0x41, 4), 70_082),
];

/// What items sound like that go from one state to another (kind, before, now): a turnip or a
/// bomb thrown and let fall, the parasol let go.
const THROWN: [((u16, u8, u8), u32); 7] = [
    ((0x63, 0, 2), 220_073),
    ((0x63, 0, 3), 220),
    ((0x67, 2, 1), 247),
    ((0x3A, 0, 2), 264),
    ((0x3B, 0, 2), 264),
    ((0x3A, 0, 3), 220),
    ((0x3B, 0, 3), 220),
];

/// The sounds the scripts of the items' states start.
fn of_items(places: &Places, game: &GameFrames, out: &mut List) {
    let mut there: HashMap<(u16, u32), (u8, u32)> = HashMap::new();
    // the boomerangs in the air, and since when
    let mut flying: HashMap<(u16, u32), Frame> = HashMap::new();
    for n in game.first..=game.last {
        let mut now = HashMap::new();
        for it in game.items(n) {
            let key = (it.kind, it.spawn_id);
            now.insert(key, (it.state, it.state_age));
            let before = there.get(&key).filter(|b| b.0 == it.state).map(|b| b.1 as f32);
            let was = there.get(&key).map(|b| b.0);
            if was != Some(it.state) {
                let burst = BECOMES.iter().filter(|(t, _)| *t == (it.kind, it.state));
                burst.for_each(|(_, id)| out.plain(n, When::Rest, *id));
                if it.kind == PK_FIRE && was.is_none() {
                    out.plain(n, When::Rest, PK_FIRE_BURNS);
                }
            }
            if let Some((_, id)) = BOOMERANGS.iter().find(|(k, _)| *k == it.kind) {
                if !IN_THE_AIR.contains(&it.state) {
                    flying.remove(&key);
                } else if let Some(since) = flying.get(&key) {
                    if (n - since - 1) % BOOMERANG_EVERY == 0 {
                        out.start(
                            n,
                            When::Rest,
                            Start::of(*id, 127, 64, track::of_item(1, it.spawn_id)),
                        );
                    }
                } else {
                    flying.insert(key, n);
                }
            }
            if let Some((_, id)) = THROWN.iter().find(|(t, _)| {
                let was = there.get(&key).map(|b| b.0);
                *t == (it.kind, was.unwrap_or(it.state), it.state) && was.is_some()
            }) {
                out.plain(n, When::Rest, *id);
            }
            let state = places
                .model(it.kind)
                .and_then(|m| m.article.states.get(usize::from(it.state)));
            let Some(state) = state else { continue };
            for e in state.script.between(before, it.state_age as f32) {
                if let Event::Sound(s) = e {
                    let track = match s.track {
                        0 => 0,
                        which => track::of_item(which, it.spawn_id),
                    };
                    out.start(n, When::Rest, Start::of(s.id, s.volume, s.pan, track));
                }
            }
        }
        for (_, spawned) in there.keys().filter(|k| !now.contains_key(k)) {
            for which in 1..=2 {
                out.stop(n, When::Rest, track::of_item(which, *spawned));
            }
        }
        there = now;
    }
}

/// When the announcer says "GO!" (its model shows ten frames before).
const GO: Frame = -29;
/// When each of the first two players' entrance is heard.
const ENTRANCES: [Frame; 2] = [-118, -113];

/// The wind on Dream Land, by the way it blows.
const WHISPY: [u32; 2] = [470_000, 470_001];

fn announcer(game: &GameFrames, out: &mut List) {
    out.plain(game.first, When::Rest, id::READY);
    for n in ENTRANCES {
        let start = Start::of(id::ENTRANCE, 127, 64, track::ENTRANCE);
        out.start(n, When::Rest, start);
    }
    out.plain(GO, When::Rest, id::GO);
    // the last one's end (not when somebody quit)
    let left = |t: &&PlayerTrack| {
        let last = t.len().checked_sub(1).and_then(|i| t.at(i));
        last.is_some_and(|s| s.stocks > 0)
    };
    let sides: HashSet<u8> = game.players.iter().filter(left).map(|t| t.port).collect();
    if sides.len() <= 1 && game.players.len() > 1 {
        out.plain(game.last, When::Rest, id::GAME);
    }
    // Whispy's wind, heard as it begins
    for w in &game.stage_events.whispy {
        match w.direction {
            1 => out.plain(w.frame - 1, When::Rest, WHISPY[0]),
            2 => out.plain(w.frame - 1, When::Rest, WHISPY[1]),
            _ => {}
        }
    }
    let states = |n: Frame| {
        let i = usize::try_from(n - game.first).ok();
        let all = game.players.iter().filter_map(move |t| t.at(i?));
        all.map(|s| s.state == REBOUND)
    };
    for n in game.first + 1..=game.last {
        if states(n).zip(states(n - 1)).any(|(now, before)| now && !before) {
            out.plain(n, When::Rest, id::CLANK);
        }
    }
    if let Some(limit) = game.time_limit {
        for (i, id) in id::COUNTDOWN.into_iter().enumerate() {
            let left = 5 - i as i32;
            let n = (limit as i32 - left) * 60;
            if n > 0 && n <= game.last {
                out.plain(n, When::Rest, id);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cues_come_in_order_and_by_frames() {
        let mut l = List::default();
        l.plain(20, When::Rest, 3);
        l.plain(10, When::Script, 2);
        l.plain(10, When::Parting, 1);
        l.plain(10, When::Parting, svr_render3d::sound::NONE);
        l.plain(20, When::Rest, 371);
        let s = Sounds {
            cues: l.done(),
            library: Default::default(),
        };
        let ids = |a, b| -> Vec<u32> {
            let id = |c: &Cue| match c.act {
                Act::Start(s) => s.id,
                Act::Stop(_) => 0,
            };
            s.between(a, b).iter().map(id).collect()
        };
        assert_eq!(ids(0, 30), [1, 2, 3, 371]);
        assert!(ids(10, 19).is_empty());
        assert_eq!(ids(9, 10), [1, 2]);
        assert!(ids(30, 5).is_empty());
    }

    /// Dev aid: the sounds of the replay `SVR_SOUND_REPLAY` one a line (frame, id, volume, side,
    /// track), to compare with those the game starts.
    #[test]
    fn list_of_a_replay_when_asked() {
        let (Some(iso), Some(replay)) = (
            svr_render3d::iso::env_iso(),
            std::env::var_os("SVR_SOUND_REPLAY").map(std::path::PathBuf::from),
        ) else {
            return;
        };
        let game = super::super::super::twod::load(&replay).unwrap().game;
        let scene = super::super::load_all(&iso, &game).unwrap();
        let began = std::time::Instant::now();
        let sounds = load(&iso, &scene.camera(), &scene.stage.file, &scene.effects, &game).unwrap();
        eprintln!(
            "{} cues, {} recordings, {:?}",
            sounds.cues.len(),
            sounds.library.len(),
            began.elapsed()
        );
        for c in &sounds.cues {
            match c.act {
                Act::Start(s) => println!("{} {} {} {} {}", c.frame, s.id, s.volume, s.pan, s.track),
                Act::Stop(t) => println!("{} stop {t}", c.frame),
            }
        }
    }
}
