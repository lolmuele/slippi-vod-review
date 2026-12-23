//! A fighter's action scripts ("subactions"): per action-table entry, the timed commands the game
//! runs while the action plays. The 3D view uses the ones that show something: graphic effects at
//! a bone, sword trails on and off, colour animations.
//!
//! The script pointer is the action-table entry's `+0x0C` (HSDLib's `SBM_FighterAction`
//! `SubAction`); the command codes and sizes are HSDLib's (`HSDRawViewer/Scripts/command_controls.yml`,
//! `command_fighter.yml`; MIT): a command's top 6 bits are its code, its size is fixed per code.
//! Timers and flow (synchronous and asynchronous timers, loops, subroutines, go-tos) run as
//! HSDLib's `SubactionProcessor` runs them. Everything is read from the user's disc.

use crate::hsd::archive::Archive;
use glam::Vec3;
use std::borrow::Cow;

/// Each command's size in bytes, by code (from HSDLib's command lists: 6 code bits plus its
/// parameters' bits, in whole bytes; 4 for a command without parameters).
const SIZES: [u32; 59] = [
    4, 4, 4, 4, 4, 8, 4, 8, 4, 4, // 0-9: end, timers, loop, subroutine, return, goto, ...
    20, 20, 4, 4, 4, 4, 4, 12, 4, 4, // 10-19: graphic effect, hitbox, ..., sound
    4, 4, 4, 4, 4, 4, 4, 4, 4, 4, // 20-29
    4, 4, 4, 4, 12, 4, 4, 4, 28, 16, // 30-39: ..., throw, ..., random sound
    4, 4, 4, 4, 4, 4, 4, 4, 4, 4, // 40-49: ..., colour animation, ..., sword trail
    4, 4, 4, 4, 12, 12, 8, 4, 16, // 50-58: ..., footstep, sound + graphic, smash charge, ...
];

/// The items' commands' sizes (the game's `itanimlist.c`): the flow commands and the graphic
/// effect are the fighters', a hitbox takes six words and a sound three.
const ITEM_SIZES: [u32; 26] = [
    4, 4, 4, 4, 4, 8, 4, 8, 4, 4, // 0-9: end, timers, loop, subroutine, return, goto, ...
    20, 24, 4, 4, 4, 4, 12, 4, 4, 4, // 10-19: graphic effect, hitbox, ..., sound, values
    4, 4, 4, 4, 4, 4, // 20-25
];

/// Commands one script may run before it is cut off (a damaged one can't run forever).
const MAX_COMMANDS: usize = 2048;
/// How deep subroutines may nest.
const MAX_DEPTH: usize = 8;
/// Where a script's clock starts: the game counts it on by a frame as the action starts, so
/// waits from there end a frame early (a wait until a set time doesn't).
const START: f32 = -1.0;
/// Script time past which nothing more is read (longer than any action).
const MAX_TIME: f32 = 4096.0;

/// One command that shows something.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    /// A graphic effect at a joint (code 10): effect id, the joint (0: the fighter's root
    /// translation joint), whether the joint is a common bone id, whether the effect ends when
    /// the action does (HSDLib: "destroy on state change"), an offset in the joint's space and a
    /// random range around it (world units).
    Gfx {
        id: u16,
        bone: u8,
        common_bone: bool,
        ends_with_action: bool,
        offset: Vec3,
        range: Vec3,
    },
    /// A sound with a graphic effect (code 55): the effect id.
    SoundGfx { id: u32 },
    /// A footstep sound and effect (code 54): its flag bits.
    Footstep { flags: u32 },
    /// Sword trail (code 49): shown or not, and the beam sword's kind.
    SwordTrail { on: bool, beam: bool },
    /// A colour animation (code 46) and how long (frames, 0: its own length).
    Color { id: u8, frames: u32 },
    /// The end of a colour animation (code 47).
    ColorEnd { id: u8 },
    /// The fighter's body state (code 26, `ftColl_8007B62C`): 0 normal, 1 invincible, 2
    /// intangible. It also starts the state's colour animation (1, 3 or 2).
    BodyState { state: u8 },
    /// A hitbox made or changed (code 11).
    Hitbox(Hitbox),
    /// Another damage for a hitbox that is on (code 12).
    HitboxDamage { id: u8, damage: u16 },
    /// Another size for a hitbox that is on (code 13).
    HitboxSize { id: u8, size: f32 },
    /// One hitbox taken away (code 15), by its id.
    HitboxOff { id: u8 },
    /// What a throw does to the one thrown as it lets go (code 34, index 0; index 1 is for those
    /// it hits on the way): the hit's element.
    ThrowHit { idx: u8, element: u8 },
    /// Every hitbox taken away (code 16).
    HitboxesOff,
    /// From here on any other action can cut this one short (code 23, "allow interrupt").
    Interrupt,
    /// One of the flags a fighter's own code watches for (the game's `throw_flags` bits, set by
    /// codes 20 to 24 and cleared every frame): the bit number.
    Flag { bit: u8 },
    /// One of the four values a fighter's own code reads (the game's `cmd_vars`, code 19): its
    /// index and the value set.
    Var { idx: u8, value: u32 },
    /// A group of the model's meshes shows this option of them (code 31, -1: none; see
    /// [`crate::wardrobe`] for this and the next ones).
    Group { group: u8, option: i8 },
    /// Every mesh group back to what it started with (code 32).
    GroupsBack,
    /// No mesh group shows any (code 33).
    GroupsOff,
    /// What the fighter holds is drawn or not (code 35).
    HandShown { on: bool },
    /// The fighter itself isn't drawn, or is again (code 37).
    BodyHidden { hidden: bool },
    /// What Kirby wears on his head is drawn or not (code 53).
    HatShown { on: bool },
    /// Which feet stand on the floor (the lowest two bits), or whether the body lies along it
    /// (the third; code 52).
    Feet { on: u8 },
    /// A picture on the model (a face), and maybe another, set to a frame of their animation
    /// (code 40).
    Face { which: u8, also: Option<u8>, frame: u16 },
    /// Some joints (eyelids, a hand) go to a pose of their own in some frames (code 41).
    PartPose { slot: u8, pose: u8, blend: u16 },
    /// A smash attack can be held from here (code 56): the most frames, and the colour animation
    /// meanwhile.
    Charge { frames: u16, color: u8 },
    /// A joint of the hair, a cape or a skirt (its part number) goes over to the animation, or
    /// back (code 50, see [`crate::sway`]).
    Sway { part: u16 },
    /// A gust from a part (code 58) at an offset in its space: strength, what it loses a frame,
    /// how fast it pulses, and how long it lasts.
    Gust {
        part: u8,
        offset: [f32; 2],
        strength: f32,
        decay: f32,
        pulse: f32,
        frames: i16,
    },
    /// A sound (codes 17 and 39, a footstep's 54 and a landing's 55; an item's 16).
    Sound(ScriptSound),
    /// One of some sounds, by chance (code 38): the first `of` of these.
    AnySound { ids: [u32; 6], of: u8, how: ScriptSound },
    /// What sounds on this of the fighter's tracks stops (code 17).
    SoundOff { track: u8 },
    /// One of the fighter's shouts for a smash attack (code 18).
    SmashVoice,
}

/// A sound a script starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScriptSound {
    pub id: u32,
    /// 127: as loud as the game makes any.
    pub volume: u8,
    /// 0 left, 64 middle, 127 right.
    pub pan: u8,
    /// Which of the tracks the fighter has for itself, by its first player's number (0: none; see
    /// [`crate::sound::cues`]). For an item's, 1 or 2.
    pub track: u8,
}

/// The fighter's tracks a sound command's ways name (`ftAction_80071B50`: 0 to 6), and those it
/// stops (10 to 15).
const TRACKS: [u8; 7] = [0, 0x36, 0x1E, 0x42, 0x4E, 0x5A, 0x2A];
const STOPPED: [u8; 6] = [0x36, 0x1E, 0x42, 0x4E, 0x5A, 0x2A];
/// The sound every landing makes.
const LANDING: u32 = 0x46;

/// A hitbox as the script makes it (code 11, the game's `ftAction_8007121C`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hitbox {
    /// Which of the fighter's four hitboxes (a lower one wins when two hit at once).
    pub id: u8,
    pub bone: u8,
    pub common_bone: bool,
    pub damage: u16,
    /// Radius (world units, times the fighter's size unless `ignore_scale`).
    pub size: f32,
    /// Offset in the joint's space.
    pub offset: Vec3,
    pub angle: u16,
    pub growth: u16,
    pub set_knockback: u16,
    pub base_knockback: u16,
    /// The game's `HitElement` (0 normal, 1 fire, 2 electric, 3 slash, 4 coin, 5 ice, ...).
    pub element: u8,
    /// The hit sound's strength (0 to 7).
    pub severity: u8,
    /// What kind of sound a hit makes (see [`crate::sound::cues`]).
    pub sound: u8,
    pub ignore_scale: bool,
    /// It can meet another attack's hitbox, and stop it or be stopped.
    pub clanks: bool,
    /// What a shield loses on top of the damage.
    pub shield_damage: i8,
    /// Whether it hits someone on the ground, and someone in the air.
    pub hits_ground: bool,
    pub hits_air: bool,
}

/// A script run out as a timeline.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Script {
    /// Each event and the script time it runs at, in order.
    pub events: Vec<(f32, Event)>,
    /// A loop back (a go-to into what already ran): from script time `.0` the timeline repeats
    /// from time `.1`.
    pub repeat: Option<(f32, f32)>,
    /// It waits for the animation to start over, and starts over with it. One that doesn't goes
    /// on by itself, however often the animation loops.
    pub restarts: bool,
    /// How many of the events come before the first wait for a set time: their times count from
    /// a step before the action's start (see [`Script::paced`]).
    pub led: usize,
}

impl Script {
    /// The same script of an action whose animation goes `pace` a frame. Its waits count from a
    /// frame's step before its start, so what they lead to comes earlier in a fast animation,
    /// until it waits for a set time. Where the script starts over with the animation there is
    /// no such step: a pace of 0.
    pub fn paced(&self, pace: f32) -> Cow<'_, Script> {
        let by = 1.0 - pace;
        if self.led == 0 || by.abs() < 1e-3 {
            return Cow::Borrowed(self);
        }
        let mut out = self.clone();
        // (what runs at once still does)
        let at = |t: f32| if t <= START { t } else { t + by };
        for (t, _) in out.events.iter_mut().take(self.led) {
            *t = at(*t);
        }
        if self.led >= self.events.len() {
            out.repeat = out.repeat.map(|(end, start)| (at(end), at(start)));
        }
        Cow::Owned(out)
    }

    /// The events that run while the script time goes from after `from` up to `to` (`from`
    /// `None`: the action just started, every event up to `to` runs). Follows the loop back.
    pub fn between(&self, from: Option<f32>, to: f32) -> Vec<Event> {
        let map = |t: f32| match self.repeat {
            Some((end, start)) if end > start && t >= end => start + (t - start) % (end - start),
            _ => t,
        };
        let b = map(to);
        let runs = |t: f32| match from.map(map) {
            None => t <= b,
            Some(a) if a <= b => t > a && t <= b,
            // wrapped round the loop since `from`
            Some(a) => t > a || t <= b,
        };
        let mut out = Vec::new();
        for &(t, e) in &self.events {
            if runs(t) {
                out.push(e);
            }
        }
        out
    }

    /// What it does when the action starts at time `t` instead of its beginning: of all up to
    /// then only what lasts (`ftAction_80073354`).
    pub fn skipped(&self, t: f32) -> Vec<Event> {
        let lasts = |e: &Event| {
            matches!(
                e,
                Event::Var { .. }
                    | Event::BodyState { .. }
                    | Event::Group { .. }
                    | Event::GroupsBack
                    | Event::GroupsOff
                    | Event::HandShown { .. }
                    | Event::BodyHidden { .. }
                    | Event::HatShown { .. }
                    | Event::Face { .. }
                    | Event::Feet { .. }
            )
        };
        self.between(None, t).into_iter().filter(lasts).collect()
    }

    /// The last value its code variable `idx` was set to by script time `t`, if it was.
    pub fn var(&self, idx: u8, t: f32) -> Option<u32> {
        self.between(None, t).into_iter().rev().find_map(|e| match e {
            Event::Var { idx: i, value } if i == idx => Some(value),
            _ => None,
        })
    }
}

/// Every action-table entry's script of the fighter data file whose `ftData` root is at `root`
/// (the table at `+0x0C`, 0x18 bytes an entry, the script pointer at the entry's `+0x0C`); an entry
/// without one has an empty script.
pub fn action_scripts(a: &Archive, root: u32) -> Vec<Script> {
    let Ok(Some(table)) = a.ptr(root.saturating_add(0x0c)) else {
        return Vec::new();
    };
    let n = (a.extent(table) / 0x18).min(4096) as u32;
    (0..n)
        .map(|i| match a.ptr(table + i * 0x18 + 0x0c) {
            Ok(Some(at)) => parse(a, at),
            _ => Script::default(),
        })
        .collect()
}

/// Command `code`'s size in bytes (4 for an unknown one).
pub fn size(code: usize) -> u32 {
    SIZES.get(code).copied().unwrap_or(4)
}

/// A graphic effect command (code 10's layout, five words) at `at` whose first word is `w`;
/// colour animations use the same layout for theirs.
pub fn gfx(a: &Archive, w: u32, at: u32) -> Option<Event> {
    let f = |o: u32| a.i16(at + o).map(|v| f32::from(v) / 256.0);
    Some(Event::Gfx {
        bone: ((w >> 18) & 0xff) as u8,
        common_bone: w & (1 << 17) != 0,
        ends_with_action: w & (1 << 16) != 0,
        id: a.u16(at + 4).ok()?,
        offset: Vec3::new(f(8).ok()?, f(10).ok()?, f(12).ok()?),
        range: Vec3::new(f(14).ok()?, f(16).ok()?, f(18).ok()?),
    })
}

/// A sound command (code 17's layout, three words: how, the sound, volume and side) at `at`
/// whose first word is `w`; colour animations use the same layout for theirs.
pub fn sound(a: &Archive, w: u32, at: u32) -> Option<Event> {
    let how = ((w >> 18) & 0xff) as usize;
    if let Some(track) = how.checked_sub(10).and_then(|i| STOPPED.get(i)) {
        return Some(Event::SoundOff { track: *track });
    }
    let last = a.u32(at + 8).ok()?;
    Some(Event::Sound(ScriptSound {
        id: a.u32(at + 4).ok()?,
        volume: (last >> 8) as u8,
        pan: last as u8,
        track: *TRACKS.get(how)?,
    }))
}

/// Read the script at `at`.
pub fn parse(a: &Archive, at: u32) -> Script {
    read(a, at, false)
}

/// Read the item script at `at` (an item state's, see [`crate::item`]).
pub fn parse_item(a: &Archive, at: u32) -> Script {
    read(a, at, true)
}

fn read(a: &Archive, at: u32, item: bool) -> Script {
    let mut s = Script::default();
    let mut run = Run {
        a,
        item,
        script: &mut s,
        commands: 0,
        entered: Vec::new(),
        stack: Vec::new(),
        now: START,
        led: None,
    };
    let mut time = START;
    run.go(at, &mut time, 0);
    let led = run.led;
    s.led = led.unwrap_or(s.events.len());
    s
}

struct Run<'a, 's> {
    a: &'a Archive,
    /// An item's script, not a fighter's.
    item: bool,
    script: &'s mut Script,
    commands: usize,
    /// Each script start entered and the time it was entered at.
    entered: Vec<(u32, f32)>,
    /// The subroutines being run (one can't call itself).
    stack: Vec<u32>,
    /// The latest time reached: a wait until a time already past sets the clock back, but what
    /// follows can't have run before what came first.
    now: f32,
    /// The events there were at the first wait for a set time.
    led: Option<usize>,
}

/// How running a script ended.
enum End {
    /// End of script, or something unreadable: stop everything.
    Stop,
    /// A return from a subroutine.
    Return,
}

impl Run<'_, '_> {
    fn go(&mut self, start: u32, time: &mut f32, depth: usize) -> End {
        self.entered.push((start, self.now));
        let mut at = start;
        let mut loop_start: Option<(u32, u32)> = None;
        loop {
            self.commands += 1;
            if self.commands > MAX_COMMANDS || *time > MAX_TIME {
                return End::Stop;
            }
            let Ok(w) = self.a.u32(at) else {
                return End::Stop;
            };
            let code = (w >> 26) as usize;
            let sizes: &[u32] = if self.item { &ITEM_SIZES } else { &SIZES };
            let Some(&size) = sizes.get(code) else {
                return End::Stop;
            };
            let low = w & 0x03ff_ffff;
            match code {
                0 => return End::Stop,
                1 => *time += low as f32,
                2 => {
                    self.led.get_or_insert(self.script.events.len());
                    *time = low as f32;
                }
                3 => loop_start = Some((at + size, low)),
                4 => {
                    if let Some((to, n)) = loop_start
                        && n > 1
                    {
                        loop_start = Some((to, n - 1));
                        at = to;
                        continue;
                    }
                }
                5 | 7 => {
                    let Ok(Some(target)) = self.a.ptr(at + 4) else {
                        return End::Stop;
                    };
                    if code == 7 {
                        // a go-to into a script already run: the timeline repeats from there
                        if let Some(&(_, t)) = self.entered.iter().find(|(s, _)| *s == target) {
                            self.script.repeat = Some((self.now, t));
                            return End::Stop;
                        }
                        return self.go(target, time, depth);
                    }
                    if depth < MAX_DEPTH && target != start && !self.stack.contains(&target) {
                        self.stack.push(start);
                        let end = self.go(target, time, depth + 1);
                        self.stack.pop();
                        if let End::Stop = end {
                            return End::Stop;
                        }
                    }
                }
                6 => return End::Return,
                // waits for the animation to start over, and the script with it
                8 => {
                    self.script.restarts = true;
                    return End::Stop;
                }
                _ => {
                    let e = if self.item {
                        self.item_event(code, w, at)
                    } else {
                        self.event(code, w, at)
                    };
                    if let Some(e) = e {
                        self.script.events.push((self.now, e));
                    }
                    let sounds = self.sounds(code, w, at);
                    let now = self.now;
                    self.script
                        .events
                        .extend(sounds.into_iter().flatten().map(|e| (now, e)));
                }
            }
            self.now = self.now.max(*time);
            at += size;
        }
    }

    /// The sounds a command starts or stops.
    fn sounds(&self, code: usize, w: u32, at: u32) -> [Option<Event>; 2] {
        let word = |i: u32| self.a.u32(at + i * 4).ok();
        let sound = || sound(self.a, w, at);
        match (self.item, code) {
            // `it_8027978C`: with its own ways
            (true, 16) => {
                let how = ((w >> 18) & 0xff) as u8;
                let own = |e| match e {
                    Event::Sound(s) if how <= 2 => Some(Event::Sound(ScriptSound { track: how, ..s })),
                    _ => None,
                };
                [sound().and_then(own), None]
            }
            (true, _) => [None; 2],
            (_, 17) => [sound(), None],
            (_, 18) => [Some(Event::SmashVoice), None],
            (_, 54) => [sound(), None],
            (_, 55) => {
                let landing = Event::Sound(ScriptSound {
                    id: LANDING,
                    volume: 127,
                    pan: 64,
                    track: 0,
                });
                let quiet = w & (1 << 16) != 0;
                [Some(landing), sound().filter(|_| !quiet)]
            }
            (_, 38) => {
                let any = || {
                    let mut ids = [0; 6];
                    for (i, id) in ids.iter_mut().enumerate() {
                        *id = word(1 + i as u32)?;
                    }
                    Some(Event::AnySound {
                        ids,
                        of: (w & 0x3f).clamp(1, 6) as u8,
                        how: ScriptSound {
                            id: ids[0],
                            volume: (w >> 18) as u8,
                            pan: (w >> 10) as u8,
                            track: *TRACKS.get((w >> 6 & 15) as usize)?,
                        },
                    })
                };
                [any(), None]
            }
            // (it goes from side to side with the fighter; here it stays in the middle)
            (_, 39) => {
                let any = || {
                    Some(Event::Sound(ScriptSound {
                        id: word(1)?,
                        volume: 127,
                        pan: 64,
                        track: *TRACKS.get((w >> 8 & 0xff) as usize)?,
                    }))
                };
                [any(), None]
            }
            _ => [None; 2],
        }
    }

    /// The changes of a hitbox that is on, the same in fighters' and items' scripts: its id in
    /// three bits, then the value (`set_hitbox_damage`, `set_hitbox_scale`).
    fn hitbox_change(code: usize, w: u32) -> Option<Event> {
        let (id, value) = (((w >> 23) & 7) as u8, w & 0x7f_ffff);
        match code {
            12 => Some(Event::HitboxDamage {
                id,
                damage: value.min(0xffff) as u16,
            }),
            13 => Some(Event::HitboxSize {
                id,
                size: value as f32 / 256.0,
            }),
            _ => None,
        }
    }

    /// An item's command (`it_802790C0` and the ones after it).
    fn item_event(&self, code: usize, w: u32, at: u32) -> Option<Event> {
        let a = self.a;
        let f = |o: u32| a.i16(at + o).map(|v| f32::from(v) / 256.0);
        Some(match code {
            10 => gfx(a, w, at)?,
            11 => {
                let w3 = a.u32(at + 12).ok()?;
                let w4 = a.u32(at + 16).ok()?;
                Event::Hitbox(Hitbox {
                    id: ((w >> 23) & 7) as u8,
                    bone: ((w >> 13) & 0x7f) as u8,
                    common_bone: false,
                    damage: (w & 0x1fff) as u16,
                    size: f32::from(a.u16(at + 4).ok()?) / 256.0,
                    offset: Vec3::new(f(6).ok()?, f(8).ok()?, f(10).ok()?),
                    angle: (w3 >> 23) as u16,
                    growth: ((w3 >> 14) & 0x1ff) as u16,
                    set_knockback: ((w3 >> 5) & 0x1ff) as u16,
                    ignore_scale: false,
                    base_knockback: (w4 >> 23) as u16,
                    element: ((w4 >> 18) & 0x1f) as u8,
                    severity: ((w4 >> 6) & 7) as u8,
                    sound: ((w4 >> 2) & 15) as u8,
                    clanks: w4 & (1 << 17) != 0,
                    shield_damage: (w4 >> 9) as u8 as i8,
                    hits_ground: w4 & 2 != 0,
                    hits_air: w4 & 1 != 0,
                })
            }
            12 | 13 => Self::hitbox_change(code, w)?,
            14 => Event::HitboxOff {
                id: (w & 0x03ff_ffff).min(255) as u8,
            },
            15 => Event::HitboxesOff,
            17..=19 => Event::Var {
                idx: code as u8 - 17,
                value: w & 0x03ff_ffff,
            },
            _ => return None,
        })
    }

    fn event(&self, code: usize, w: u32, at: u32) -> Option<Event> {
        let a = self.a;
        let f = |o: u32| a.i16(at + o).map(|v| f32::from(v) / 256.0);
        Some(match code {
            10 => gfx(a, w, at)?,
            // the id is the word's low 16 bits (the game's `unk_fx_0.gfx_id`)
            55 => Event::SoundGfx { id: w & 0xffff },
            54 => Event::Footstep {
                flags: w & 0x03ff_ffff,
            },
            // "render status" in the low byte: 0xff hides the trail
            49 => Event::SwordTrail {
                on: w & 0xff != 0xff,
                beam: w & (1 << 25) != 0,
            },
            46 => Event::Color {
                id: ((w >> 18) & 0xff) as u8,
                frames: w & 0x3ffff,
            },
            26 => Event::BodyState {
                state: (w & 0x03ff_ffff).min(255) as u8,
            },
            47 => Event::ColorEnd {
                id: ((w >> 18) & 0xff) as u8,
            },
            // the bit fields as the game's `spawn_hitbox_0` to `_4` lay them out
            11 => {
                let w3 = a.u32(at + 12).ok()?;
                let w4 = a.u32(at + 16).ok()?;
                Event::Hitbox(Hitbox {
                    id: ((w >> 23) & 7) as u8,
                    bone: ((w >> 11) & 0xff) as u8,
                    common_bone: w & (1 << 10) != 0,
                    damage: (w & 0x3ff) as u16,
                    size: f32::from(a.u16(at + 4).ok()?) / 256.0,
                    offset: Vec3::new(f(6).ok()?, f(8).ok()?, f(10).ok()?),
                    angle: (w3 >> 23) as u16,
                    growth: ((w3 >> 14) & 0x1ff) as u16,
                    set_knockback: ((w3 >> 5) & 0x1ff) as u16,
                    ignore_scale: w3 & (1 << 2) != 0,
                    base_knockback: (w4 >> 23) as u16,
                    element: ((w4 >> 18) & 0x1f) as u8,
                    severity: ((w4 >> 7) & 7) as u8,
                    sound: ((w4 >> 2) & 31) as u8,
                    clanks: w3 & (1 << 1) != 0,
                    shield_damage: (w4 >> 10) as u8 as i8,
                    hits_ground: w4 & 2 != 0,
                    hits_air: w4 & 1 != 0,
                })
            }
            12 | 13 => Self::hitbox_change(code, w)?,
            15 => Event::HitboxOff {
                id: (w & 0x03ff_ffff).min(255) as u8,
            },
            16 => Event::HitboxesOff,
            // `ftAction_80071820`: two bits of index, 24 of value
            19 => Event::Var {
                idx: ((w >> 24) & 3) as u8,
                value: w & 0x00ff_ffff,
            },
            // `ftAction_800718A4` (index 0: bit 3, 1: bit 4), `_80071908` (bit 1),
            // `_8007192C` (bit 2), `_80071974` (bit 0)
            20 => match w & 0x03ff_ffff {
                0 => Event::Flag { bit: 3 },
                1 => Event::Flag { bit: 4 },
                _ => return None,
            },
            21 => Event::Flag { bit: 1 },
            22 => Event::Flag { bit: 2 },
            23 => Event::Interrupt,
            24 => Event::Flag { bit: 0 },
            // the bit fields as the game's `set_dobj_flags`, `set_tex_anim`, `part_anim` and
            // `smash_charge_0`, `_1`
            31 => Event::Group {
                group: ((w >> 19) & 0x7f) as u8,
                // (19 bits with a sign)
                option: i8::try_from((w << 13) as i32 >> 13).ok()?,
            },
            32 => Event::GroupsBack,
            33 => Event::GroupsOff,
            // (`ftAction_80071E04`)
            34 => Event::ThrowHit {
                idx: ((w >> 23) & 7) as u8,
                element: ((a.u32(at + 8).ok()? >> 19) & 15) as u8,
            },
            35 => Event::HandShown {
                on: w & 0x03ff_ffff != 0,
            },
            37 => Event::BodyHidden {
                hidden: w & 0x03ff_ffff != 0,
            },
            // `ftAction_80072C6C`
            52 => Event::Feet { on: (w & 0xff) as u8 },
            53 => Event::HatShown {
                on: w & 0x03ff_ffff != 0,
            },
            50 => Event::Sway {
                part: (w & 0xffff) as u16,
            },
            58 => Event::Gust {
                part: (w & 0xff) as u8,
                offset: [f(4).ok()?, f(6).ok()?],
                strength: f(8).ok()?,
                decay: f(10).ok()?,
                frames: a.i16(at + 12).ok()?,
                pulse: f(14).ok()?,
            },
            40 => Event::Face {
                which: ((w >> 18) & 0x7f) as u8,
                also: (w & (1 << 25) != 0).then_some(((w >> 11) & 0x7f) as u8),
                frame: (w & 0x7ff) as u16,
            },
            41 => Event::PartPose {
                slot: ((w >> 19) & 0x7f) as u8,
                pose: ((w >> 12) & 0x7f) as u8,
                blend: (w & 0xfff) as u16,
            },
            56 => Event::Charge {
                frames: ((w >> 16) & 0x3ff) as u16,
                color: a.u8(at + 4).ok()?,
            },
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::archive::tests::Builder;

    fn cmd(code: u32, low: u32) -> u32 {
        code << 26 | (low & 0x03ff_ffff)
    }

    /// A script of words at a new allocation; returns its offset.
    fn script(b: &mut Builder, words: &[u32]) -> u32 {
        let at = b.alloc(words.len() * 4);
        for (i, w) in words.iter().enumerate() {
            b.put_u32(at + i as u32 * 4, *w);
        }
        at
    }

    #[test]
    fn items_have_their_own_commands() {
        let mut b = Builder::default();
        // a hitbox (six words), a sound (three), value 1 set at 8, the hitboxes off at 12
        let at = script(
            &mut b,
            &[
                cmd(11, 1 << 23 | 5 << 13 | 12),
                512 << 16 | 256,
                0,
                361 << 23,
                30 << 23 | 2 << 18,
                0,
                cmd(16, 0),
                0,
                0,
                cmd(2, 8),
                cmd(18, 1),
                cmd(2, 12),
                cmd(15, 0),
                0,
            ],
        );
        b.public("x", at);
        let a = Archive::parse(&b.build()).unwrap();
        let s = parse_item(&a, at);
        assert_eq!(s.events.len(), 4, "{s:?}");
        assert!(matches!(
            s.events[1],
            (START, Event::Sound(ScriptSound { track: 0, .. }))
        ));
        let (START, Event::Hitbox(h)) = s.events[0] else {
            panic!("{:?}", s.events[0]);
        };
        assert_eq!((h.id, h.bone, h.damage, h.element), (1, 5, 12, 2));
        assert_eq!(
            (h.size, h.offset.x, h.angle, h.base_knockback),
            (2.0, 1.0, 361, 30)
        );
        assert_eq!(s.events[2], (8.0, Event::Var { idx: 1, value: 1 }));
        assert_eq!(s.events[3], (12.0, Event::HitboxesOff));
    }

    #[test]
    fn timers_and_effects() {
        let mut b = Builder::default();
        // gfx 1023 at bone 0 after waiting 4 (at 3: the clock starts a frame early); trail on at
        // 6, off at 10; end
        let at = script(
            &mut b,
            &[
                cmd(1, 4),
                cmd(10, 0),
                1023 << 16,
                (256 << 16) as u32 | 512, // x 1, y 2
                (768 << 16) as u32,       // z 3
                0,
                cmd(2, 6),
                cmd(49, 0),
                cmd(1, 4),
                cmd(49, 0x1ffffff),
                0,
            ],
        );
        b.public("x", at);
        let a = Archive::parse(&b.build()).unwrap();
        let s = parse(&a, at);
        assert_eq!(s.events.len(), 3);
        let (t, e) = s.events[0];
        assert_eq!(t, 3.0);
        match e {
            Event::Gfx { id, bone, offset, .. } => {
                assert_eq!((id, bone), (1023, 0));
                assert_eq!(offset, Vec3::new(1.0, 2.0, 3.0));
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            s.events[1],
            (
                6.0,
                Event::SwordTrail {
                    on: true,
                    beam: false
                }
            )
        );
        assert_eq!(
            s.events[2],
            (
                10.0,
                Event::SwordTrail {
                    on: false,
                    beam: false
                }
            )
        );
        assert_eq!(s.repeat, None);
        // what runs between script times
        assert_eq!(s.between(None, 2.0), vec![]);
        assert_eq!(s.between(None, 3.0).len(), 1);
        assert_eq!(s.between(Some(3.0), 6.0).len(), 1);
        assert_eq!(s.between(Some(6.0), 20.0).len(), 1);
    }

    #[test]
    fn hitboxes_and_flags() {
        let mut b = Builder::default();
        // hitbox 1 on common bone 4, 18 damage, size 3, offset (1, -2, 0.5), angle 361,
        // growth 70, base 30, electric, severity 3; flag bit 1; hitbox 1 off; all off
        let at = script(
            &mut b,
            &[
                cmd(11, 1 << 23 | 4 << 11 | 1 << 10 | 18),
                (768 << 16) as u32 | 256,
                ((-512i32 as u32 & 0xffff) << 16) | 128,
                361 << 23 | 70 << 14 | 1 << 1,
                30 << 23 | 2 << 18 | 3 << 7,
                cmd(21, 0),
                cmd(19, 1 << 24 | 5),
                cmd(12, 2 << 23 | 17),
                cmd(13, 1 << 23 | 0x384),
                cmd(15, 1),
                cmd(16, 0),
                0,
            ],
        );
        b.public("x", at);
        let a = Archive::parse(&b.build()).unwrap();
        let s = parse(&a, at);
        let events: Vec<Event> = s.events.iter().map(|e| e.1).collect();
        let Event::Hitbox(h) = events[0] else {
            panic!("{:?}", events[0]);
        };
        assert_eq!((h.id, h.bone, h.common_bone, h.damage), (1, 4, true, 18));
        assert_eq!(h.size, 3.0);
        assert_eq!(h.offset, Vec3::new(1.0, -2.0, 0.5));
        assert_eq!(
            (h.angle, h.growth, h.set_knockback, h.base_knockback),
            (361, 70, 0, 30)
        );
        assert_eq!(
            (h.element, h.severity, h.ignore_scale, h.clanks),
            (2, 3, false, true)
        );
        assert_eq!(
            &events[1..],
            &[
                Event::Flag { bit: 1 },
                Event::Var { idx: 1, value: 5 },
                Event::HitboxDamage { id: 2, damage: 17 },
                Event::HitboxSize {
                    id: 1,
                    size: 3.515625
                },
                Event::HitboxOff { id: 1 },
                Event::HitboxesOff
            ]
        );
    }

    #[test]
    fn loops_subroutines_and_goto_back() {
        let mut b = Builder::default();
        // sub: footstep, return
        let sub = script(&mut b, &[cmd(54, 7), 0, 0, cmd(6, 0)]);
        // main: loop 2 { wait 5; call sub } ; wait 3; goto main
        let main = b.alloc(4 * 12);
        let words = [
            cmd(3, 2),
            cmd(1, 5),
            cmd(5, 0),
            0,
            cmd(4, 0),
            cmd(1, 3),
            cmd(7, 0),
            0,
        ];
        for (i, w) in words.iter().enumerate() {
            b.put_u32(main + i as u32 * 4, *w);
        }
        b.put_ptr(main + 12, sub);
        b.put_ptr(main + 28, main);
        b.public("x", main);
        let a = Archive::parse(&b.build()).unwrap();
        let s = parse(&a, main);
        let feet = s.events.iter().filter(|e| matches!(e.1, Event::Footstep { .. }));
        assert_eq!(feet.map(|e| e.0).collect::<Vec<_>>(), [4.0, 9.0]);
        assert_eq!(s.repeat, Some((12.0, -1.0)));
        // the second time round: 13 + 4 = 17 maps to 4
        assert_eq!(s.between(Some(16.0), 17.0).len(), 2);
        assert_eq!(s.between(Some(10.0), 16.0).len(), 0);
        // across the loop's end: 11 .. 18 holds 4 (as 17)
        assert_eq!(s.between(Some(11.0), 18.0).len(), 2);
    }

    #[test]
    fn a_script_that_waits_for_its_animation_repeats_by_itself() {
        let mut b = Builder::default();
        // footstep after 5; wait for the animation; from the start
        let main = b.alloc(4 * 8);
        for (i, w) in [cmd(2, 5), cmd(54, 7), 0, 0, cmd(8, 0), cmd(7, 0), 0]
            .iter()
            .enumerate()
        {
            b.put_u32(main + i as u32 * 4, *w);
        }
        b.put_ptr(main + 24, main);
        b.public("x", main);
        let a = Archive::parse(&b.build()).unwrap();
        let s = parse(&a, main);
        // (its effect and its sound)
        assert_eq!((s.events.len(), s.repeat), (2, None));
        // (the age starts over with the animation)
        assert_eq!(s.between(Some(30.0), 6.0).len(), 2);
        assert_eq!(s.between(Some(6.0), 30.0).len(), 0);
    }

    #[test]
    fn parts_faces_and_hands() {
        let mut b = Builder::default();
        let at = script(
            &mut b,
            &[
                cmd(31, 3 << 19 | 2),
                cmd(31, 1 << 19 | 0x7ffff), // none of them
                cmd(32, 0),
                cmd(33, 0),
                cmd(35, 1),
                cmd(37, 1),
                cmd(40, 1 << 25 | 4 << 18 | 5 << 11 | 7),
                cmd(41, 1 << 19 | 3 << 12 | 8),
                cmd(56, 60 << 16 | 100),
                0x7b << 24,
                0,
            ],
        );
        b.public("x", at);
        let a = Archive::parse(&b.build()).unwrap();
        let events: Vec<Event> = parse(&a, at).events.iter().map(|e| e.1).collect();
        assert_eq!(
            events,
            [
                Event::Group { group: 3, option: 2 },
                Event::Group { group: 1, option: -1 },
                Event::GroupsBack,
                Event::GroupsOff,
                Event::HandShown { on: true },
                Event::BodyHidden { hidden: true },
                Event::Face {
                    which: 4,
                    also: Some(5),
                    frame: 7
                },
                Event::PartPose {
                    slot: 1,
                    pose: 3,
                    blend: 8
                },
                Event::Charge {
                    frames: 60,
                    color: 0x7b
                },
            ]
        );
    }

    #[test]
    fn a_variable_has_the_value_last_set() {
        let set = |t, idx, value| (t, Event::Var { idx, value });
        let s = Script {
            events: vec![set(2.0, 0, 1), set(3.0, 1, 7), set(9.0, 0, 4)],
            ..Script::default()
        };
        assert_eq!(
            [1.0, 2.0, 8.0, 9.0].map(|t| s.var(0, t)),
            [None, Some(1), Some(1), Some(4)]
        );
        assert_eq!(s.var(2, 20.0), None);
    }

    #[test]
    fn garbage_never_panics_or_runs_forever() {
        let mut seed = 0x51_u64;
        for _ in 0..200 {
            let mut b = Builder::default();
            let at = b.alloc(0x80);
            let bytes: Vec<u8> = (0..0x80)
                .map(|_| {
                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                    (seed >> 33) as u8
                })
                .collect();
            b.put_bytes(at, &bytes);
            b.public("x", at);
            if let Ok(a) = Archive::parse(&b.build()) {
                let s = parse(&a, at);
                let _ = s.between(Some(1.0), 50.0);
            }
        }
    }

    #[test]
    fn hanging_joints_and_gusts() {
        let mut b = Builder::default();
        let at = script(
            &mut b,
            &[
                cmd(50, 0x2c),
                cmd(58, 0x45),
                256 << 16 | 512, // 1, 2
                768 << 16 | 64,  // strength 3, decay 0.25
                30 << 16 | 128,  // frames 30, pulse 0.5
                0,
            ],
        );
        b.public("x", at);
        let a = Archive::parse(&b.build()).unwrap();
        let events: Vec<Event> = parse(&a, at).events.iter().map(|e| e.1).collect();
        assert_eq!(
            events,
            [
                Event::Sway { part: 0x2c },
                Event::Gust {
                    part: 0x45,
                    offset: [1.0, 2.0],
                    strength: 3.0,
                    decay: 0.25,
                    pulse: 0.5,
                    frames: 30,
                }
            ]
        );
    }

    #[test]
    fn a_fast_animation_brings_the_first_waits_forward() {
        let sound = |t| (t, Event::HitboxesOff);
        let s = Script {
            events: vec![sound(-1.0), sound(3.0), sound(7.0), sound(29.0)],
            led: 3,
            ..Default::default()
        };
        let times = |s: &Script| s.events.iter().map(|e| e.0).collect::<Vec<_>>();
        assert_eq!(times(&s.paced(1.0)), [-1.0, 3.0, 7.0, 29.0]);
        assert_eq!(times(&s.paced(1.5)), [-1.0, 2.5, 6.5, 29.0]);
        assert_eq!(times(&s.paced(0.0)), [-1.0, 4.0, 8.0, 29.0]);
        // (one that only waits, over and over)
        let round = Script {
            events: vec![sound(3.0)],
            led: 1,
            repeat: Some((9.0, 1.0)),
            ..Default::default()
        };
        assert_eq!(round.paced(2.0).repeat, Some((8.0, 0.0)));
    }

    #[test]
    fn sounds_and_voices() {
        let mut b = Builder::default();
        let at = script(
            &mut b,
            &[
                // on the voice's track; it stops; a shout
                cmd(17, 2 << 18),
                60_019,
                127 << 8 | 64,
                cmd(17, 11 << 18),
                0,
                0,
                cmd(18, 0),
                // one of the first two at half volume, on no track
                cmd(38, 60 << 18 | 64 << 10 | 2),
                1,
                2,
                3,
                4,
                5,
                6,
                // a landing with its own sound, and one without
                cmd(55, 1031),
                371,
                127 << 8 | 64,
                cmd(55, 1 << 16 | 1031),
                371,
                127 << 8 | 64,
                0,
            ],
        );
        b.public("x", at);
        let a = Archive::parse(&b.build()).unwrap();
        let s = parse(&a, at);
        let plain = |id, track| {
            Event::Sound(ScriptSound {
                id,
                volume: 127,
                pan: 64,
                track,
            })
        };
        let all: Vec<Event> = s.events.iter().map(|e| e.1).collect();
        let half = ScriptSound {
            id: 1,
            volume: 60,
            pan: 64,
            track: 0,
        };
        let any = Event::AnySound {
            ids: [1, 2, 3, 4, 5, 6],
            of: 2,
            how: half,
        };
        let effect = Event::SoundGfx { id: 1031 };
        assert_eq!(
            all,
            [
                plain(60_019, 0x1E),
                Event::SoundOff { track: 0x1E },
                Event::SmashVoice,
                any,
                effect,
                plain(LANDING, 0),
                plain(371, 0),
                effect,
                plain(LANDING, 0),
            ]
        );
    }
}
