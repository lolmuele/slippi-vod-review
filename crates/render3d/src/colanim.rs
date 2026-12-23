//! Fighters' colour animations (plan step 6.7): the flashes and glows the game lays over a
//! fighter, as its own code runs them (decompilation: `lb_013B.c`, `ftcolanimlist.c`,
//! `ftmaterial.c`, `ftCo_09F4.c`; owner's decision of 2026-12-13).
//!
//! `PlCo.dat`'s `ftLoadCommonData` +0x18 is a table of 123 colour animations, 8 bytes each: a
//! script, a priority and which of a fighter's two slots it plays in. A script is a list of
//! commands (6-bit code, 26 bits of argument) that set a colour the fighter is mixed toward by
//! its alpha, fade it, and light the fighter from one side; some start effects too. Fire and
//! electric hits, Firefox's yellow, the reflector's flicker, the invincibility pulse after a
//! respawn or a ledge grab, dodges' white and helpless fall's darkening are all such scripts.
//! The table and the scripts are read from the user's disc at run time; this module only runs
//! them.

use crate::hsd::archive::{Archive, Result};
use crate::script::{self, Event};

/// Colour animations in the table (`FtColAnim_SpycloakStart`).
pub const COUNT: usize = 0x7B;
/// `ftLoadCommonData` +0x18: the table.
const TABLE_AT: u32 = 0x18;
const ENTRY_SIZE: u32 = 8;
/// `ftCommonData` +0x154: a hit's knockback is scaled by this, then sorted by the three steps
/// after it (`ftCo_8008D8E8`).
const LEVELS_AT: u32 = 0x154;
/// `ftCommonData` +0x178: the knockback over which a hit flashes the background, for a normal
/// hit, fire, electricity, ice and darkness (`ftCo_8008DB10`).
const FLASH_LIMITS_AT: u32 = 0x178;
const FLASH_LIMITS: usize = 5;
/// The background's own colour animations in `LbBf.dat` (`lbBgFlashColAnimData`): how many.
const BACKGROUND_COUNT: u32 = 16;
/// `ftCommonData` +0x6DC: the team shades' colours (`sub_colors`, five RGBA).
const SHADES_AT: u32 = 0x6DC;
const SHADES: usize = 5;
/// Commands one step may run (a damaged script can't run forever).
const MAX_COMMANDS: usize = 256;
/// Loops and subroutines nested at most (the game's own stack is smaller).
const MAX_STACK: usize = 16;

/// Colour animations the game's code starts by number.
pub mod id {
    /// None playing.
    pub const NONE: u8 = 0;
    /// The body states' (`ftColl_8007B62C`): normal, intangible, invincible.
    pub const BODY_NORMAL: u8 = 1;
    pub const BODY_INTANGIBLE: u8 = 2;
    pub const BODY_INVINCIBLE: u8 = 3;
    /// A hit without an element of its own.
    pub const HIT: u8 = 4;
    /// The pulse while a timer makes a fighter invincible or intangible (after a respawn, a
    /// ledge grab, a wall tech, ...).
    pub const INVINCIBLE: u8 = 9;
    /// Coming back on the platform.
    pub const REBIRTH: u8 = 10;
    /// Coming at the screen.
    pub const SCREEN_KO: u8 = 43;
    /// Appearing at the start of a game.
    pub const ENTRY: u8 = 117;
    /// A tech's flash.
    pub const TECH: u8 = 120;
    /// The first of each element's four (by the hit's strength, [`super::HitLevels`]).
    pub const FIRE: u8 = 11;
    pub const ELECTRIC: u8 = 15;
    pub const ICE: u8 = 31;
    pub const DARK: u8 = 35;
    /// A powershield's flash (`ftColl_80076CBC`).
    pub const POWERSHIELD: u8 = 118;
    /// A held smash's when it has none.
    pub const NO_CHARGE: u8 = 0x7b;
}

/// The body state the fighters' code sets when it enters action state `state`, after the
/// state's first script commands (`ftColl_8007B62C`): a broken shield's flight is intangible
/// (`ftCo_ShieldBreakFly`). Only the common actions.
pub fn body_on_entry(state: u16) -> Option<u8> {
    const SHIELD_BREAK_FLY: u16 = 205;
    (state == SHIELD_BREAK_FLY).then_some(2)
}

/// Action states that set the intangibility timer when entered, also while one runs: hanging on
/// the ledge, bouncing off a wall or ceiling, a tech on a wall.
pub const TIMED: [u16; 7] = [202, 203, 247, 248, 249, 250, 253];

/// Whether a fighter whose action `before` ran out and that shows action `now` on the next
/// frame stood for a moment in between: the game goes over to standing in its animation phase,
/// and the player's input starts the next action on that same frame. Two actions started.
pub fn stood_between(before: u16, now: u16) -> bool {
    let ends_standing = matches!(before, 42..=74 | 94..=177 | 186..=204 | 341..);
    let by_input = match now {
        // walking, turning, dashing, jumping, crouching, attacks, shielding, grabbing, dodging
        15 | 18 | 20 | 24 | 39 | 44..=64 | 178 | 182 | 212 | 233..=236 => true,
        341.. => before < 341,
        _ => false,
    };
    ends_standing && by_input
}

/// The same in the air: whether a fighter whose action `before` ran out and that shows `now` on
/// the next frame fell for a moment in between.
pub fn fell_between(before: u16, now: u16) -> bool {
    matches!(before, 25..=28 | 65..=69 | 341..) && by_input_in_the_air(before, now)
}

/// Whether a fighter crouching for a jump (`before`) that shows `now` on the next frame left the
/// ground and began another action on that same frame.
pub fn jumped_between(before: u16, now: u16) -> bool {
    before == 24 && by_input_in_the_air(before, now)
}

/// An aerial jump or attack, an air dodge, a special move.
fn by_input_in_the_air(before: u16, now: u16) -> bool {
    match now {
        27 | 28 | 65..=69 | 236 => true,
        341.. => before < 341,
        _ => false,
    }
}

/// The actions that start another animation when one ends without starting over themselves
/// (`ftCo_8008A7A8`): on the respawn platform, standing, crouching.
pub const IDLE: [u16; 4] = [12, 13, 14, 40];

/// Whether the common actions' code keeps the colours of the first slot *and* the second when it
/// goes from `before` to `now` (`Ft_MF_SkipColAnim`): waiting on the respawn platform, falling,
/// lying and getting up after a shield break, falling onto the screen, stuck in the ground,
/// asleep, appearing. Some moves' code does so too: the Shield Breaker's charge, Yoshi's tongue
/// and Kirby's cutter and stone between the ground and the air, Bowser's claw.
pub fn kept_from(code: &str, before: u16, now: u16) -> bool {
    let from = |r: std::ops::RangeInclusive<u16>| r.contains(&before);
    let own = match code {
        "Ms" | "Fe" => matches!((before, now), (341, 342) | (345, 346)),
        "Kp" => (before, now) == (348, 350),
        "Ys" => matches!((before, now), (347, 352) | (348, 353) | (352, 347) | (353, 348)),
        "Kb" => match now {
            385 | 389 => matches!(before, 385 | 389),
            388 | 392 => from(386..=392),
            397 => before == 394,
            493 | 497 | 531 | 535 => before == now - 1,
            477 | 478 => before == now + 8,
            485 | 486 => before == now - 8,
            _ => false,
        },
        _ => false,
    };
    own || match now {
        13 => before == 12,
        7 | 8 | 10 => matches!(before, 6..=10),
        206..=210 => (205..=210).contains(&before),
        294 | 295 | 298 => true,
        324 => before == 323,
        _ => false,
    }
}

/// Whether an action of fighter `code` that carries the last one on starts the colours over all
/// the same: Yoshi's egg turning round, Mewtwo's charge being full.
pub fn reset_carried(code: &str, now: u16) -> bool {
    match code {
        "Ys" => now == 358,
        "Mt" => matches!(now, 343 | 348),
        "Kb" => matches!(now, 502 | 507),
        _ => false,
    }
}

/// Whether fighter `code` goes from `before` to `now` as Mewtwo's charge gets full: in the
/// animation phase, though the action carries on.
pub fn full_charge(code: &str, before: u16, now: u16) -> bool {
    let first = match code {
        "Mt" => [342, 347],
        "Kb" => [501, 506],
        _ => return false,
    };
    first.contains(&before) && now == before + 1
}

/// Whether what the body's state set (invincible, intangible) is kept as well
/// (`Ft_MF_KeepColAnimHitStatus`): through a shield break.
pub fn body_kept_from(before: u16, now: u16) -> bool {
    (206..=210).contains(&now) && kept_from("Fx", before, now)
}

/// Action states the collision phase starts at age 0 (others it starts show age 1): the techs,
/// bouncing off a wall or ceiling. Their first colour step comes with the next frame.
pub const FROM_COLLISION: [u16; 10] = [199, 200, 201, 202, 203, 204, 247, 248, 249, 250];

/// Whether the animation phase makes `state` out of `before` though it shows age 1: getting up
/// from a bounce on the floor, which its end does (`ftCo_DownBound_Anim`). It has the frame's
/// colour step after its first commands.
pub fn early(before: u16, state: u16) -> bool {
    matches!(before, 183 | 191) && matches!(state, 186..=190 | 194..=198)
}

/// The colour animation the common actions' code starts when it enters `state` from `before`:
/// coming back, appearing, the techs in place, on a wall and on a ceiling (not the rolling
/// ones, nor the wall jump out of a wall tech).
pub fn on_entry(state: u16, before: Option<u16>) -> Option<u8> {
    match state {
        6 | 9 => Some(id::SCREEN_KO),
        12 => Some(id::REBIRTH),
        323 => Some(id::ENTRY),
        203 if before == Some(202) => None,
        199 | 202 | 203 | 204 => Some(id::TECH),
        _ => None,
    }
}

/// One table entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// The script (an offset into the archive).
    pub script: Option<u32>,
    /// A new one replaces the playing one only if it is at least as high.
    pub priority: u8,
    /// 0: the first slot (`x408`), else the second (`x488`).
    pub slot: u8,
}

/// How a hit's knockback picks among an element's four colour animations.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HitLevels {
    pub scale: f32,
    pub steps: [f32; 3],
}

impl HitLevels {
    /// The level (0..=3) of a hit of `knockback`.
    pub fn level(&self, knockback: f32) -> u8 {
        self.of_scaled(knockback * self.scale)
    }

    /// The level of a hit whose knockback times the scale is `scaled` (the hitstun: the game's
    /// scale is the hitstun's 0.4).
    pub fn of_scaled(&self, scaled: f32) -> u8 {
        self.steps.iter().take_while(|&&s| scaled >= s).count() as u8
    }
}

/// The table, read from `PlCo.dat`.
#[derive(Clone, Debug)]
pub struct Table {
    archive: Archive,
    entries: Vec<Entry>,
    pub levels: Option<HitLevels>,
    /// How hits and held smashes shake the fighters (the same file's).
    pub shakes: Option<crate::shake::Shakes>,
    /// The team shades' colours (RGBA, 0–255), by shade number less one.
    pub shades: Vec<[u8; 4]>,
    flash_limits: Option<[f32; FLASH_LIMITS]>,
}

impl Table {
    /// Read the table from `PlCo.dat` (`None`: no `ftLoadCommonData`).
    pub fn parse(a: Archive) -> Result<Option<Table>> {
        let Some(root) = a.public("ftLoadCommonData") else {
            return Ok(None);
        };
        let Some(table) = a.ptr(root + TABLE_AT)? else {
            return Ok(None);
        };
        let entries = read_entries(&a, table, COUNT as u32)?;
        let data = a.ptr(root)?;
        let levels = data.and_then(|d| {
            let f = |o: u32| a.f32(d + o).ok().filter(|v| v.is_finite());
            Some(HitLevels {
                scale: f(LEVELS_AT)?,
                steps: [f(LEVELS_AT + 4)?, f(LEVELS_AT + 8)?, f(LEVELS_AT + 12)?],
            })
        });
        let shades = data
            .and_then(|d| a.bytes(d + SHADES_AT, SHADES * 4).ok())
            .map(|b| b.as_chunks::<4>().0.to_vec())
            .unwrap_or_default();
        let flash_limits = data.and_then(|d| {
            let mut limits = [0.0; FLASH_LIMITS];
            for (i, l) in limits.iter_mut().enumerate() {
                *l = a
                    .f32(d + FLASH_LIMITS_AT + 4 * i as u32)
                    .ok()
                    .filter(|v| v.is_finite())?;
            }
            Some(limits)
        });
        let shakes = crate::shake::Shakes::parse(&a, root);
        Ok(Some(Table {
            archive: a,
            entries,
            levels,
            shakes,
            shades,
            flash_limits,
        }))
    }

    /// Read the background's colour animations from `LbBf.dat` (`None`: it has none).
    pub fn parse_background(a: Archive) -> Result<Option<Table>> {
        let Some(table) = a.public("lbBgFlashColAnimData") else {
            return Ok(None);
        };
        Ok(Some(Table {
            entries: read_entries(&a, table, BACKGROUND_COUNT)?,
            archive: a,
            levels: None,
            shakes: None,
            shades: Vec::new(),
            flash_limits: None,
        }))
    }

    /// The background's colour animation a hit of element `element` and `knockback` starts
    /// (`ftCo_8008DB10`): only the strongest hits do.
    pub fn background_for_hit(&self, element: u8, knockback: f32) -> Option<u8> {
        let (limit, id) = match element {
            1 => (1, 3),
            2 => (2, 4),
            5 => (3, 5),
            13 => (4, 6),
            _ => (0, 2),
        };
        (knockback > self.flash_limits?[limit]).then_some(id)
    }

    /// Entry `id` (an empty one past the table).
    pub fn entry(&self, id: u8) -> Entry {
        self.entries.get(usize::from(id)).copied().unwrap_or_default()
    }
}

fn read_entries(a: &Archive, table: u32, count: u32) -> Result<Vec<Entry>> {
    (0..count)
        .map(|i| {
            let at = table + i * ENTRY_SIZE;
            let b = a.bytes(at + 4, 2)?;
            Ok(Entry {
                script: a.ptr(at)?,
                priority: b[0],
                slot: b[1],
            })
        })
        .collect()
}

/// The background's colour (RGBA, 0..1) on `frame`, drawn over the whole picture (`lb_0219.c`):
/// `started` are the animations started and when, in order. One started on a frame first shows on
/// the next.
pub fn background(t: &Table, started: &[(i32, u8)], frame: i32) -> Option<[f32; 4]> {
    let mut overlay = Overlay::default();
    let mut started = started.iter().filter(|(f, _)| *f < frame).peekable();
    let mut effects = Vec::new();
    for f in started.peek()?.0..=frame {
        for _ in 0..4 {
            if !overlay.step(t, false, &mut effects) {
                break;
            }
            overlay.reset();
        }
        while let Some((_, id)) = started.next_if(|(s, _)| *s <= f) {
            overlay.start(t, *id, 0);
        }
    }
    overlay.look().color
}

/// A colour that fades: the game keeps it as floats and shows their whole parts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Ramp {
    value: [f32; 4],
    shown: [u8; 4],
    step: [f32; 4],
}

impl Ramp {
    fn set(&mut self, rgba: [u8; 4]) {
        self.shown = rgba;
        self.value = rgba.map(f32::from);
        self.step = [0.0; 4];
    }

    /// Fade to `rgba` over `frames` frames.
    fn fade(&mut self, rgba: [u8; 4], frames: u32) {
        let n = frames.max(1) as f32;
        for ((step, to), shown) in self.step.iter_mut().zip(rgba).zip(self.shown) {
            *step = ((0.5 + f32::from(to)) - f32::from(shown)) / n;
        }
    }

    fn advance(&mut self) {
        for c in 0..4 {
            self.value[c] += self.step[c];
            // the game converts to a whole number and keeps its low byte
            self.shown[c] = (self.value[c] as i32) as u8;
        }
    }
}

/// What a colour animation's light does: lit by `rgba` from the side `rot` (degrees: around
/// the vertical, turned with the fighter's facing, and up or down), added on top of the
/// fighter's colours by `rgba`'s alpha when `on_top`, else one more light on its materials.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    pub rgba: [f32; 4],
    pub rot: [f32; 2],
    pub on_top: bool,
}

/// What a fighter's colour animation shows on one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    /// The colour the fighter is mixed toward, and how far (alpha), 0..1.
    pub color: Option<[f32; 4]>,
    pub light: Option<Light>,
}

/// One slot's colour animation as it plays (the game's `ColorOverlay`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overlay {
    /// The colour animation playing ([`id::NONE`]: none).
    pub id: u8,
    /// Frames until it ends (0: when its script ends).
    left: u32,
    at: Option<u32>,
    timer: u32,
    stack: Vec<u32>,
    color_on: bool,
    color: Ramp,
    light_on: bool,
    light_on_top: bool,
    rot: [f32; 2],
    light: Ramp,
}

/// The sign-extended `bits`-bit number at the bottom of `v`.
fn signed(v: u32, bits: u32) -> f32 {
    let shift = 32 - bits;
    (((v << shift) as i32) >> shift) as f32
}

impl Overlay {
    /// Start colour animation `id` for `frames` frames (0: its own length) if it is as important
    /// as the one playing (`lb_800144C8`).
    fn start(&mut self, t: &Table, id: u8, frames: u32) -> bool {
        if t.entry(self.id).priority > t.entry(id).priority {
            return false;
        }
        self.id = id;
        self.left = frames;
        self.at = t.entry(id).script;
        self.timer = 0;
        self.stack.clear();
        self.color_on = false;
        self.light_on = false;
        true
    }

    /// Stop (`lb_80014498`).
    fn reset(&mut self) {
        self.at = None;
        self.left = 0;
        self.id = id::NONE;
        self.color_on = false;
        self.light_on = false;
    }

    /// Run one frame (`lb_80014258`); effects its script starts go to `out` when `spawn`.
    /// `true`: it ended (the caller resets it).
    fn step(&mut self, t: &Table, spawn: bool, out: &mut Vec<Event>) -> bool {
        let a = &t.archive;
        if self.at.is_some() && self.timer != 0 {
            self.timer -= 1;
        }
        let mut commands = 0;
        while let Some(p) = self.at
            && self.timer == 0
        {
            commands += 1;
            if commands > MAX_COMMANDS {
                self.at = None;
                break;
            }
            let Ok(w) = a.u32(p) else {
                self.at = None;
                break;
            };
            let low = w & 0x03ff_ffff;
            let word = |k: u32| a.u32(p + 4 * k).ok();
            let rgba = |k: u32| word(k).map(u32::to_be_bytes);
            let ptr = |k: u32| a.ptr(p + 4 * k).ok().flatten();
            let mut next = p + 4;
            match w >> 26 {
                // end without resetting
                0 => {
                    self.at = None;
                    continue;
                }
                // wait (the generic timer; colour scripts wait with code 0xB)
                1 | 0xB => self.timer = self.timer.saturating_add(low),
                // set a loop: its start and count
                3 => {
                    if self.stack.len() + 2 > MAX_STACK {
                        self.at = None;
                        continue;
                    }
                    self.stack.extend([next, low]);
                }
                // loop back while the count lasts
                4 => {
                    let n = self.stack.len();
                    if n < 2 {
                        self.at = None;
                        continue;
                    }
                    self.stack[n - 1] = self.stack[n - 1].wrapping_sub(1);
                    if self.stack[n - 1] != 0 {
                        next = self.stack[n - 2];
                    } else {
                        self.stack.truncate(n - 2);
                    }
                }
                // subroutine, return, go to
                5 | 7 => {
                    let Some(to) = ptr(1) else {
                        self.at = None;
                        continue;
                    };
                    if w >> 26 == 5 {
                        if self.stack.len() + 1 > MAX_STACK {
                            self.at = None;
                            continue;
                        }
                        self.stack.push(p + 8);
                    }
                    next = to;
                }
                6 => match self.stack.pop() {
                    Some(back) => next = back,
                    None => {
                        self.at = None;
                        continue;
                    }
                },
                // wait for ever
                8 => self.timer = u32::MAX,
                // the end: the caller resets it
                0xA => return true,
                0xC => {
                    self.color_on = false;
                    self.light_on = false;
                }
                0xD => {
                    let Some(c) = rgba(1) else {
                        self.at = None;
                        continue;
                    };
                    self.light_on_top = w & (1 << 25) != 0;
                    self.rot = [signed(low >> 12, 12), signed(low, 12)];
                    self.light.set(c);
                    self.light_on = true;
                    next = p + 8;
                }
                0xE => {
                    let Some(c) = rgba(1) else {
                        self.at = None;
                        continue;
                    };
                    self.light.set(c);
                    next = p + 8;
                }
                0xF => {
                    let Some(c) = rgba(1) else {
                        self.at = None;
                        continue;
                    };
                    self.light.fade(c, low);
                    next = p + 8;
                }
                0x10 => self.rot = [signed(low >> 13, 13), signed(low, 13)],
                0x11 => self.light_on = false,
                0x12 => {
                    let Some(c) = rgba(1) else {
                        self.at = None;
                        continue;
                    };
                    self.color_on = true;
                    self.color.set(c);
                    next = p + 8;
                }
                0x13 => {
                    let Some(c) = rgba(1) else {
                        self.at = None;
                        continue;
                    };
                    self.color.fade(c, low);
                    next = p + 8;
                }
                0x14 => self.color_on = false,
                // the fighter commands: a graphic effect, a sound, and one more (skipped, as the
                // game skips them, while the first slot plays)
                0x15 => {
                    if spawn && let Some(e) = script::gfx(a, w, p) {
                        out.push(e);
                    }
                    next = p + script::size(10);
                }
                0x16 => {
                    if spawn && let Some(e) = script::sound(a, w, p) {
                        out.push(e);
                    }
                    next = p + script::size(17);
                }
                0x17 => next = p + script::size(57),
                // the generic background flash, and anything unknown: nothing we show
                2 | 9 => {}
                _ => {
                    self.at = None;
                    continue;
                }
            }
            self.at = Some(next);
        }
        if self.color_on {
            self.color.advance();
        }
        if self.light_on {
            self.light.advance();
        }
        if self.left != 0 {
            self.left -= 1;
            if self.left == 0 {
                return true;
            }
        }
        false
    }

    /// What it shows now.
    pub fn look(&self) -> Look {
        let unit = |c: [u8; 4]| c.map(|v| f32::from(v) / 255.0);
        Look {
            color: self.color_on.then(|| unit(self.color.shown)),
            light: self.light_on.then(|| Light {
                rgba: unit(self.light.shown),
                rot: self.rot,
                on_top: self.light_on_top,
            }),
        }
    }
}

/// A fighter's two colour animation slots.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fighter {
    /// The first slot (hits, body states, invincibility) and the second (the rest: moves,
    /// helpless fall, ...).
    pub slots: [Overlay; 2],
    /// The one that plays in the second slot whenever another doesn't: a full charge's
    /// ([`crate::charged`]).
    pub full: Option<u8>,
}

/// What the game restarts when the first slot's animation ends (`ftcolanimlist.c`'s reset).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Lasting {
    /// Invincible for a while still (respawn, ledge, ...): the pulse comes back.
    pub invincible: bool,
}

impl Fighter {
    /// Start colour animation `id` for `frames` frames (0: its own length) in its slot
    /// (`ftCo_800BFFD0`); `false` if one more important plays there.
    pub fn start(&mut self, t: &Table, id: u8, frames: u32) -> bool {
        if usize::from(id) >= COUNT {
            return false;
        }
        let slot = usize::from(t.entry(id).slot != 0);
        self.slots[slot].start(t, id, frames)
    }

    /// End colour animation `id`'s slot (`ftCo_800C0200`).
    pub fn end(&mut self, t: &Table, id: u8, lasting: Lasting) {
        if t.entry(id).slot != 0 {
            self.reset_second(t);
        } else {
            self.reset_first(t, lasting);
        }
    }

    /// The fighter changed action state (`Fighter_ChangeMotionState` without the flag that keeps
    /// it): the second slot stops.
    pub fn state_changed(&mut self, t: &Table) {
        self.reset_second(t);
    }

    fn reset_second(&mut self, t: &Table) {
        self.slots[1].reset();
        if let Some(id) = self.full {
            self.start(t, id, 0);
        }
    }

    fn reset_first(&mut self, t: &Table, lasting: Lasting) {
        self.slots[0].reset();
        if lasting.invincible {
            self.start(t, id::INVINCIBLE, 0);
        }
    }

    /// One frame (`ftCo_800C0408`): the first slot, then the second (whose effects don't start
    /// while the first plays). Effects the scripts start go to `out`.
    pub fn step(&mut self, t: &Table, lasting: Lasting, out: &mut Vec<Event>) {
        for _ in 0..4 {
            if !self.slots[0].step(t, true, out) {
                break;
            }
            self.reset_first(t, lasting);
        }
        let spawn = self.slots[0].id == id::NONE;
        for _ in 0..4 {
            if !self.slots[1].step(t, spawn, out) {
                break;
            }
            self.reset_second(t);
        }
    }

    /// What shows: the first slot's while one plays there, else the second's
    /// (`ftCo_800C0658`).
    pub fn look(&self) -> Look {
        if self.slots[0].id != id::NONE {
            self.slots[0].look()
        } else {
            self.slots[1].look()
        }
    }
}

/// The colour animation a hit of element `element` (the game's `HitElement`) and level `level`
/// starts on the one hit (`ftCo_8008DA4C`).
pub fn for_hit(element: u8, level: u8) -> u8 {
    let level = level.min(3);
    match element {
        1 => id::FIRE + level,
        2 => id::ELECTRIC + level,
        5 => id::ICE + level,
        13 => id::DARK + level,
        _ => id::HIT,
    }
}

/// A fighter's colour with its team shade and its colour animation's colour (`ftMaterial_800BF6BC`):
/// the colour the fighter is mixed toward and how far, 0..1. `shade`: the team shade's RGBA
/// (0–255), if any.
pub fn mixed(shade: Option<[u8; 4]>, overlay: Option<[f32; 4]>) -> Option<[f32; 4]> {
    let to255 = |c: [f32; 4]| c.map(|v| (v * 255.0).round().clamp(0.0, 255.0) as i32);
    match (shade, overlay) {
        (None, None) => None,
        (None, Some(c)) => Some(c),
        (Some(s), None) => Some(s.map(|v| f32::from(v) / 255.0)),
        (Some(s), Some(c)) => {
            let s = s.map(i32::from);
            let o = to255(c);
            // both mixes in one: the game's own arithmetic
            let kept = ((255 - s[3]) * (255 - o[3])) / 255;
            if kept == 255 {
                return Some(c);
            }
            let inv = (255 - kept).max(1);
            let through = |k: usize| s[k] + (o[3] * (o[k] - s[k])) / 255;
            let r = through(0);
            let out_r = ((r * 255) / inv) as u8;
            let alpha = if out_r != 0 {
                (r * 255) / i32::from(out_r)
            } else {
                ((inv - r) * 255) / 255
            };
            let g = ((through(1) * 255) / inv) as u8;
            let b = ((through(2) * 255) / inv) as u8;
            Some([out_r, g, b, alpha as u8].map(|v| f32::from(v) / 255.0))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::archive::tests::Builder;

    /// A table whose entries' scripts are `scripts` (words; `PTR + n` is a pointer to word `n`
    /// of the same script).
    const PTR: u32 = 0xDEAD_0000;

    fn table(scripts: &[(u8, u8, &[u32])]) -> Table {
        let mut b = Builder::default();
        let root = b.alloc(0x1C);
        let data = b.alloc(0x6F0);
        b.put_ptr(root, data);
        b.put_f32(data + LEVELS_AT, 0.4);
        b.put_f32(data + LEVELS_AT + 4, 10.0);
        b.put_f32(data + LEVELS_AT + 8, 21.0);
        b.put_f32(data + LEVELS_AT + 12, 32.0);
        for i in 0..FLASH_LIMITS as u32 {
            b.put_f32(data + FLASH_LIMITS_AT + 4 * i, 160.0 + i as f32);
        }
        let t = b.alloc(COUNT * ENTRY_SIZE as usize);
        b.put_ptr(root + TABLE_AT, t);
        for (i, (priority, slot, words)) in scripts.iter().enumerate() {
            let e = t + i as u32 * ENTRY_SIZE;
            b.put_bytes(e + 4, &[*priority, *slot]);
            if words.is_empty() {
                continue;
            }
            let s = b.alloc(words.len() * 4);
            for (k, w) in words.iter().enumerate() {
                let at = s + k as u32 * 4;
                if *w & 0xFFFF_0000 == PTR {
                    b.put_ptr(at, s + (*w - PTR) * 4);
                } else {
                    b.put_u32(at, *w);
                }
            }
            b.put_ptr(e, s);
        }
        b.public("ftLoadCommonData", root);
        let a = Archive::parse(&b.build()).expect("parses");
        Table::parse(a).expect("reads").expect("has a table")
    }

    fn cmd(code: u32, low: u32) -> u32 {
        code << 26 | low
    }

    #[test]
    fn getting_up_from_a_bounce_is_early() {
        assert!(early(183, 196) && early(191, 187));
        // out of lying there: by input
        assert!(!early(184, 196) && !early(183, 184) && !early(183, 75));
    }

    #[test]
    fn the_strongest_hits_flash_the_background_by_element() {
        let t = table(&[]);
        assert_eq!(t.background_for_hit(0, 160.0), None);
        assert_eq!(t.background_for_hit(3, 160.5), Some(2));
        assert_eq!(t.background_for_hit(1, 161.0), None);
        assert_eq!(t.background_for_hit(1, 162.0), Some(3));
        assert_eq!(t.background_for_hit(13, 170.0), Some(6));
        // green at once, faded out over two frames, from the frame after the hit
        let words = [
            cmd(0x12, 0),
            0x00ff_0014,
            cmd(0x13, 2),
            0x00ff_0000,
            cmd(0xB, 2),
            cmd(0xA, 0),
        ];
        let t = table(&[(0, 0, &[]), (60, 0, &words)]);
        let alpha = |f| background(&t, &[(10, 1)], f).map(|c| (c[3] * 255.0).round() as i32);
        assert_eq!(
            [9, 10, 11, 12, 13].map(alpha),
            [None, None, Some(10), Some(0), None]
        );
    }

    #[test]
    fn a_shadow_ball_gets_full_in_the_animation_phase() {
        assert!(full_charge("Mt", 342, 343) && full_charge("Mt", 347, 348) && full_charge("Kb", 501, 502));
        assert!(!full_charge("Mt", 343, 344) && !full_charge("Fx", 342, 343));
        // its glow starts there, what charging coloured is gone
        assert!(reset_carried("Mt", 343) && !reset_carried("Mt", 342));
    }

    #[test]
    fn colours_are_set_faded_and_waited_on() {
        // white at alpha 200, fade to alpha 0 over 4 frames, wait 4, end
        let t = table(&[
            (0, 0, &[]),
            (
                10,
                0,
                &[
                    cmd(0x12, 0),
                    0xFFFF_FFC8,
                    cmd(0x13, 4),
                    0xFFFF_FF00,
                    cmd(0xB, 4),
                    cmd(0xA, 0),
                ],
            ),
        ]);
        let mut f = Fighter::default();
        assert!(f.start(&t, 1, 0));
        let mut out = Vec::new();
        let mut alphas = Vec::new();
        for _ in 0..6 {
            f.step(&t, Lasting::default(), &mut out);
            alphas.push(f.look().color.map(|c| (c[3] * 255.0).round() as u8));
        }
        // the fade runs on the frame it starts: 200 → 150 → 100 → 50 → 0, then it ends
        assert_eq!(alphas, [Some(150), Some(100), Some(50), Some(0), None, None]);
        assert_eq!(f.slots[0].id, id::NONE);
    }

    #[test]
    fn loops_and_subroutines_run_as_the_game_runs_them() {
        // loop 3 times: call (colour on, wait 1, colour off, return), wait 1; then end
        let t = table(&[
            (0, 0, &[]),
            (
                10,
                1,
                &[
                    cmd(3, 3),
                    cmd(5, 0),
                    PTR + 6,
                    cmd(0xB, 1),
                    cmd(4, 0),
                    cmd(0xA, 0),
                    cmd(0x12, 0),
                    0x0000_FF80,
                    cmd(0xB, 1),
                    cmd(0x14, 0),
                    cmd(6, 0),
                ],
            ),
        ]);
        let mut f = Fighter::default();
        f.start(&t, 1, 0);
        let mut out = Vec::new();
        let mut on = Vec::new();
        for _ in 0..8 {
            f.step(&t, Lasting::default(), &mut out);
            on.push(f.look().color.is_some());
        }
        assert_eq!(on, [true, false, true, false, true, false, false, false]);
    }

    #[test]
    fn priority_slots_and_the_frames_limit() {
        let flash = [cmd(0x12, 0), 0xFFFF_FFFF, cmd(7, 0), PTR];
        let t = table(&[(0, 0, &[]), (30, 0, &flash), (100, 0, &flash), (60, 1, &flash)]);
        let mut f = Fighter::default();
        assert!(f.start(&t, 2, 0));
        assert!(!f.start(&t, 1, 0), "a less important one doesn't replace it");
        assert!(f.start(&t, 3, 2), "the other slot");
        let mut out = Vec::new();
        f.step(&t, Lasting::default(), &mut out);
        assert_eq!(f.look().color, Some([1.0; 4]), "the first slot shows");
        f.end(&t, 2, Lasting::default());
        f.step(&t, Lasting::default(), &mut out);
        assert_eq!(f.slots[1].id, id::NONE, "two frames, then it ends");
        assert!(f.start(&t, 3, 0));
        f.state_changed(&t);
        assert_eq!(
            f.slots[1].id,
            id::NONE,
            "a new action state ends the second slot's"
        );
        f.full = Some(3);
        f.state_changed(&t);
        assert_eq!(f.slots[1].id, 3, "a full charge's comes back");
    }

    #[test]
    fn some_actions_keep_the_colours() {
        assert!(kept_from("Fx", 12, 13) && !kept_from("Fx", 13, 13) && !kept_from("Fx", 13, 14));
        assert!(kept_from("Fx", 205, 206) && body_kept_from(206, 208) && !kept_from("Fx", 210, 211));
        assert!(!body_kept_from(12, 13));
        assert!(kept_from("Ms", 341, 342) && !kept_from("Fx", 341, 342));
        assert!(kept_from("Kb", 477, 485) && kept_from("Kb", 485, 477) && !kept_from("Kb", 477, 478));
    }

    #[test]
    fn an_action_that_ran_out_goes_through_standing() {
        // an item throw, then a crouch; a landing, then a special move
        assert!(stood_between(108, 39));
        assert!(stood_between(42, 353));
        // standing itself; the jump after its crouch; one part of a special move after another
        assert!(!stood_between(108, 14));
        assert!(!stood_between(24, 25));
        assert!(!stood_between(341, 342));
        assert!(fell_between(25, 66) && fell_between(66, 27) && fell_between(350, 236));
        assert!(!fell_between(25, 29) && !fell_between(341, 342) && !fell_between(24, 65));
        assert!(jumped_between(24, 69) && jumped_between(24, 236) && jumped_between(24, 353));
        assert!(!jumped_between(24, 25) && !jumped_between(25, 65));
    }

    #[test]
    fn techs_flash_but_rolling_ones_do_not() {
        assert_eq!(on_entry(202, Some(90)), Some(id::TECH));
        assert_eq!(on_entry(203, Some(29)), Some(id::TECH));
        assert_eq!(on_entry(203, Some(202)), None);
        assert_eq!(on_entry(199, Some(38)), Some(id::TECH));
        assert_eq!(on_entry(200, Some(38)), None);
        assert_eq!(on_entry(14, None), None);
    }

    #[test]
    fn the_invincibility_pulse_comes_back_while_invincible() {
        let mut scripts: Vec<(u8, u8, &[u32])> = vec![(0, 0, &[]); 10];
        let short = [cmd(0x12, 0), 0xFFFF_FF80, cmd(0xA, 0)];
        let pulse = [cmd(0x12, 0), 0xFFFF_FF20, cmd(0xB, 1), cmd(7, 0), PTR];
        scripts[4] = (100, 0, &short);
        scripts[9] = (11, 0, &pulse);
        let t = table(&scripts);
        let mut f = Fighter::default();
        f.start(&t, id::HIT, 0);
        let mut out = Vec::new();
        f.step(&t, Lasting { invincible: true }, &mut out);
        assert_eq!(f.slots[0].id, id::INVINCIBLE);
        assert_eq!(f.look().color.map(|c| (c[3] * 255.0).round() as u8), Some(0x20));
    }

    #[test]
    fn lights_and_effects() {
        let t = table(&[
            (0, 0, &[]),
            (
                60,
                1,
                &[
                    // light on top, x -70, yz -10, orange
                    cmd(0xD, 1 << 25 | (0xFBA << 12) | 0xFF6),
                    0xFF64_0000,
                    cmd(0x15, 2 << 18),
                    0x0412_0000,
                    0,
                    0,
                    0,
                    cmd(0xB, 1),
                    cmd(0xA, 0),
                ],
            ),
        ]);
        let mut f = Fighter::default();
        f.start(&t, 1, 0);
        let mut out = Vec::new();
        f.step(&t, Lasting::default(), &mut out);
        let l = f.look().light.expect("lit");
        assert!(l.on_top);
        assert_eq!(l.rot, [-70.0, -10.0]);
        assert_eq!(out.len(), 1);
        assert!(matches!(
            out[0],
            Event::Gfx {
                id: 0x412,
                bone: 2,
                ..
            }
        ));
    }

    #[test]
    fn hits_pick_by_element_and_level() {
        let l = HitLevels {
            scale: 0.4,
            steps: [10.0, 21.0, 32.0],
        };
        assert_eq!(l.level(20.0), 0);
        assert_eq!(l.level(25.0), 1);
        assert_eq!(l.level(80.0), 3);
        assert_eq!(for_hit(2, l.level(60.0)), id::ELECTRIC + 2);
        assert_eq!(for_hit(1, 0), id::FIRE);
        assert_eq!(for_hit(0, 3), id::HIT);
    }

    #[test]
    fn a_shade_and_a_colour_mix_as_one() {
        assert_eq!(mixed(None, None), None);
        let c = [1.0, 0.0, 0.0, 0.5];
        assert_eq!(mixed(None, Some(c)), Some(c));
        // a fully covering colour wins over the shade
        let full = [0.0, 1.0, 0.0, 1.0];
        let m = mixed(Some([255, 255, 255, 80]), Some(full)).expect("some");
        assert!((m[1] - 1.0).abs() < 0.01 && m[0] < 0.01 && (m[3] - 1.0).abs() < 0.01);
    }
}
