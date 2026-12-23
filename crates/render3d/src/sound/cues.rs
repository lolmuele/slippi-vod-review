//! Which sounds the game's code starts, beyond those the action scripts name
//! ([`crate::script::Event::Sound`]): the hits', the fighters' voices, shields, techs, ledges,
//! deaths and the announcer's.
//!
//! Sounds are named by their numbers in the game's sound list; where each is started was read from
//! the Melee decompilation (`ftcoll.c`, `ftCo_*.c`, `ft_0D31.c`, `lbaudio_ax.c`, `gmvs.c`). The
//! tables come from the user's own disc: the hit sounds from the executable, the voices from each
//! fighter's file.

use super::mixer::Start;
use super::{NONE, SoundId, is_sound};
use crate::hsd::archive::Archive;
use crate::motion::{read, sections};
use crate::script::ScriptSound;

/// The tracks each fighter has for itself, by the first player's number: a sound stops the last
/// one on its track.
pub mod track {
    /// What it says.
    pub const VOICE: u8 = 0x1E;
    /// What it says in the air or at an edge.
    pub const VOICE_2: u8 = 0x2A;
    /// Two tracks for the sounds of its actions: they stop as the action does.
    pub const ACTION: u8 = 0x42;
    pub const ACTION_2: u8 = 0x4E;
    pub const FROZEN: u8 = 0x72;
    pub const HIT: u8 = 0x7E;
    /// All it has.
    pub const ALL: [u8; 8] = [VOICE, VOICE_2, 0x36, ACTION, ACTION_2, 0x5A, FROZEN, HIT];

    /// `base` of player `port` (0 the first), or of the one that follows it.
    pub fn of(base: u8, port: u8, follower: bool) -> u32 {
        u32::from(base) + u32::from(port) * 2 + u32::from(follower)
    }

    /// One of the two of an item, clear of all the game has.
    pub fn of_item(which: u8, spawned: u32) -> u32 {
        1 << 31 | spawned << 2 | u32::from(which)
    }

    /// Nobody's: the clash of an entrance, the announcer's, the crowd's.
    pub const ENTRANCE: u32 = 22;
    pub const CROWD: u32 = 21;
}

/// Sounds the game's code starts itself.
pub mod id {
    use super::SoundId;
    pub const TECH: SoundId = 3;
    pub const LEDGE: SoundId = 4;
    pub const WALL_JUMP: SoundId = 8;
    /// Hitting the floor on one's back: from the hardest to the softest.
    pub const KNOCKED_DOWN: [SoundId; 3] = [9, 10, 12];
    /// Sent flying hard, and harder.
    pub const LAUNCHED: SoundId = 80;
    pub const LAUNCHED_FAR: SoundId = 79;
    pub const DIZZY: SoundId = 95;
    pub const BELOW: SoundId = 96;
    pub const DEAD: SoundId = 97;
    pub const SHIELD_STOPS_IT: SoundId = 104;
    pub const CLANK: SoundId = 106;
    /// Two swords meet: one of these.
    pub const SWORDS: [SoundId; 3] = [107, 108, 109];
    pub const SHIELD_UP: SoundId = 110;
    pub const CHARGED: SoundId = 123;
    pub const SHIELD_DOWN: SoundId = 127;
    pub const REFLECTED: SoundId = 128;
    pub const SHIELD_GONE: SoundId = 129;
    pub const SHIELD_BROKEN: SoundId = 130;
    pub const TWINKLE: SoundId = 131;
    pub const DEAD_LEFT: SoundId = 136;
    pub const DEAD_RIGHT: SoundId = 137;
    pub const ENTRANCE: SoundId = 139;
    /// A hit on somebody invincible, by its strength.
    pub const NO_HARM: [SoundId; 3] = [141, 142, 143];
    pub const FAST_FALL: SoundId = 150;
    /// Somebody is out of the picture.
    pub const AWAY: SoundId = 176;
    /// The crowd, from the least to the most: cheering, taken by a combo, and by a hit.
    pub const CHEER: [SoundId; 3] = [319, 318, 317];
    pub const OOH: [SoundId; 3] = [322, 321, 320];
    pub const GASP: [SoundId; 3] = [326, 325, 324];
    pub const MARTHS_SHIELD: SoundId = 190_115;

    pub const GAME: SoundId = 510_037;
    pub const GO: SoundId = 510_039;
    pub const READY: SoundId = 510_045;
    pub const TIME: SoundId = 510_048;
    /// Five to one.
    pub const COUNTDOWN: [SoundId; 5] = [510_035, 510_036, 510_047, 510_050, 510_040];
}

impl Start {
    /// As the game starts a sound: `volume` up to 127, `pan` 64 in the middle.
    pub fn of(id: SoundId, volume: u8, pan: u8, track: u32) -> Start {
        Start {
            id,
            volume: volume.saturating_mul(2),
            pan: pan.saturating_mul(2),
            track,
            pitch: 0,
        }
    }

    /// One a script starts, on a fighter's track or none.
    pub fn of_script(s: &ScriptSound, port: u8, follower: bool) -> Start {
        let track = match s.track {
            0 => 0,
            base => track::of(base, port, follower),
        };
        Start::of(s.id, s.volume, s.pan, track)
    }
}

/// Sounds the game plays a little higher or lower each time (`ft_PlaySFX`).
pub fn varies(id: SoundId) -> bool {
    (332..=370).contains(&id)
}

/// The hit sounds: a kind (the hitbox names it) in three strengths.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HitSounds(Vec<SoundId>);

const HIT_SOUNDS_AT: u32 = 0x803B_9880;
const HIT_KINDS: u32 = 14;
/// Ice's sound at its strongest has a track of its own.
const ICE: (u8, u8) = (13, 2);

impl HitSounds {
    /// From Melee NTSC 1.02's executable.
    pub fn from_dol(dol: &[u8]) -> Option<HitSounds> {
        let secs = sections(dol).ok()?;
        let b = read(dol, &secs, HIT_SOUNDS_AT, HIT_KINDS * 12)?;
        let words = b.as_chunks::<4>().0.iter().map(|w| u32::from_be_bytes(*w));
        Some(HitSounds(words.collect()))
    }

    /// The sound of a hit of this kind and strength on player `port`.
    pub fn start(&self, kind: u8, severity: u8, port: u8, follower: bool) -> Option<Start> {
        let severity = severity.min(2);
        let id = *self.0.get(usize::from(kind) * 3 + usize::from(severity))?;
        let base = if (kind, severity) == ICE {
            track::FROZEN
        } else {
            track::HIT
        };
        is_sound(id).then(|| Start::of(id, 127, 64, hit_track(id, track::of(base, port, follower))))
    }

    /// All of them.
    pub fn all(&self) -> impl Iterator<Item = SoundId> + '_ {
        self.0.iter().copied()
    }
}

/// The track a hit sound plays on (`lbAudioAx_80024184`): one for each of the common ones, so that
/// the same doesn't sound twice at once.
fn hit_track(id: SoundId, own: u32) -> u32 {
    match id {
        0x56 => 9,
        0x57 => 8,
        0x58 => 7,
        0x59 => 12,
        0x5A => 11,
        0x5B => 10,
        0x6F => 13,
        0x70 => 14,
        0x71 => 15,
        0x65 => 16,
        0x66 => 17,
        0x67 => 18,
        0x54 => 23,
        0x12E => 24,
        0x20D => own,
        _ => 0,
    }
}

/// What a fighter says (its file's `ftData` +0x4C).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Voices {
    /// For a smash attack: one of these.
    pub smash: Vec<SoundId>,
    /// Leaving the stage: one after the other.
    pub dead: [SoundId; 2],
    pub star_ko: SoundId,
    pub jump: SoundId,
    pub air_jump: SoundId,
    pub teeter: SoundId,
    /// Hurt, and hurt badly: one of these.
    pub hurt: Vec<SoundId>,
    pub hurt_badly: Vec<SoundId>,
    pub tech: SoundId,
    pub ledge: SoundId,
    pub lift: SoundId,
    /// Not a voice: grabbing somebody.
    pub grab: SoundId,
    /// What the crowd chants.
    pub chant: SoundId,
}

const VOICES: u32 = 0x4C;
const MOST_VOICES: i32 = 32;

impl Voices {
    /// From the fighter data file whose `ftData` is at `root`.
    pub fn parse(a: &Archive, root: u32) -> Option<Voices> {
        let at = a.ptr(root.checked_add(VOICES)?).ok()??;
        let one = |o: u32| a.u32(at.saturating_add(o)).unwrap_or(NONE);
        let some = |o: u32| -> Vec<SoundId> {
            let list = || {
                let list = a.ptr(at.checked_add(o)?).ok()??;
                let n = a.i32(list).ok()?.clamp(0, MOST_VOICES) as u32;
                let ids = a.ptr(list.checked_add(4)?).ok()??;
                Some(
                    (0..n)
                        .map_while(|i| a.u32(ids.checked_add(i * 4)?).ok())
                        .collect(),
                )
            };
            list().unwrap_or_default()
        };
        Some(Voices {
            smash: some(0),
            dead: [one(4), one(8)],
            star_ko: one(0x0C),
            jump: one(0x10),
            air_jump: one(0x14),
            teeter: one(0x18),
            hurt: some(0x1C),
            hurt_badly: some(0x20),
            tech: one(0x24),
            ledge: one(0x28),
            lift: one(0x2C),
            grab: one(0x30),
            chant: one(0x34),
        })
    }
}

/// What the game's code goes by, from `PlCo.dat`'s common fighter data.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limits {
    /// How fast (times its weight) a fighter hits the floor for the hardest and the next sound.
    pub floor: [f32; 2],
    /// The hitstun from which one is heard flying off, and flying far.
    pub launched: f32,
    pub launched_far: f32,
    /// Frames a smash attack is held until it is charged.
    pub charged: f32,
    /// How far down the stick has to be for a fast fall, for how many frames at most.
    pub fast_fall: (f32, i32),
}

impl Limits {
    pub fn parse(a: &Archive) -> Option<Limits> {
        let data = a.ptr(a.public("ftLoadCommonData")?).ok()??;
        let f = |o: u32| a.f32(data.checked_add(o)?).ok().filter(|v| v.is_finite());
        Some(Limits {
            floor: [f(0x1F0)?, f(0x1F4)?],
            launched: f(0x208)?,
            launched_far: f(0x20C)?,
            charged: f(0x7C8)?,
            fast_fall: (f(0x88)?, a.i32(data.checked_add(0x8C)?).ok()?),
        })
    }

    /// How hard one hits the floor with `force`: 0, 1 or 2, the hardest first.
    pub fn hardness(&self, force: f32) -> usize {
        self.floor.iter().position(|f| force >= *f).unwrap_or(2)
    }
}

/// What an action begins with, besides what its script starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// This sound, on no track.
    Plain(SoundId),
    /// This on the fighter's own track.
    On(u8, SoundId),
    /// The fighter stops saying what it does.
    Hush,
}

/// The sounds of an action's code as fighter `code` enters `state` from `before`: common states,
/// by their numbers in the public Slippi spec.
pub fn entering(code: &str, before: u16, state: u16, v: &Voices) -> Vec<Said> {
    use Said::{Hush, On, Plain};
    let voice = |id| On(track::VOICE, id);
    match state {
        // jumping, from the ground
        25 | 26 => vec![voice(v.jump)],
        27 | 28 => vec![Hush, On(track::VOICE_2, v.air_jump)],
        // the shield
        178 if code == "Ms" => vec![Plain(id::SHIELD_UP), Plain(id::MARTHS_SHIELD)],
        178 => vec![Plain(id::SHIELD_UP)],
        180 => vec![Plain(id::SHIELD_DOWN)],
        182 if code == "Ms" && before != 178 => vec![Plain(id::SHIELD_UP), Plain(id::MARTHS_SHIELD)],
        182 if before != 178 => vec![Plain(id::SHIELD_UP)],
        // techs
        199..=202 | 204 => vec![voice(v.tech), Plain(id::TECH)],
        203 if before != 202 => vec![voice(v.tech), Plain(id::WALL_JUMP)],
        205 => vec![Plain(id::SHIELD_BROKEN)],
        211 => vec![On(track::ACTION_2, id::DIZZY)],
        246 => vec![Hush, On(track::VOICE_2, v.teeter)],
        252 => vec![voice(v.ledge), Plain(id::LEDGE)],
        // deaths
        0..=3 => {
            let blast = match state {
                1 => id::DEAD_LEFT,
                2 => id::DEAD_RIGHT,
                _ => id::DEAD,
            };
            vec![voice(v.dead[0]), voice(v.dead[1]), Plain(blast)]
        }
        4 | 5 => vec![voice(v.star_ko)],
        _ => Vec::new(),
    }
}

/// One of `ids`, by the dice.
pub fn any(ids: &[SoundId], dice: u64) -> SoundId {
    let n = ids.len().max(1) as u64;
    ids.get((dice % n) as usize).copied().unwrap_or(NONE)
}

/// Dice that fall the same way for the same things.
pub fn dice(of: [u64; 3]) -> u64 {
    let mut v = 0x9E37_79B9_7F4A_7C15u64;
    for x in of {
        v = (v ^ x).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        v ^= v >> 29;
    }
    v ^ v >> 32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::archive::tests::Builder;

    #[test]
    fn a_fighters_voices() {
        let mut b = Builder::default();
        let root = b.alloc(0x60);
        let at = b.alloc(0x38);
        b.put_ptr(root + VOICES, at);
        for (o, v) in [(0x0C, 60_001), (0x10, 60_046), (0x24, 60_010), (0x30, 13)] {
            b.put_u32(at + o, v);
        }
        let list = b.alloc(8);
        let ids = b.alloc(8);
        b.put_u32(list, 2);
        b.put_ptr(list + 4, ids);
        b.put_u32(ids, 60_019);
        b.put_u32(ids + 4, 60_022);
        b.put_ptr(at + 0x1C, list);
        b.public("ftDataX", root);
        let a = Archive::parse(&b.build()).unwrap();
        let v = Voices::parse(&a, root).unwrap();
        assert_eq!((v.star_ko, v.jump, v.tech, v.grab), (60_001, 60_046, 60_010, 13));
        assert_eq!(v.hurt, [60_019, 60_022]);
        assert_eq!((v.smash.len(), v.hurt_badly.len()), (0, 0));
        assert_eq!(any(&v.hurt, 3), 60_022);
        assert_eq!(any(&v.smash, 3), NONE);

        assert_eq!(entering("Ca", 24, 25, &v), [Said::On(track::VOICE, 60_046)]);
        assert_eq!(entering("Ca", 14, 178, &v), [Said::Plain(110)]);
        assert_eq!(entering("Ms", 14, 178, &v).len(), 2);
        assert_eq!(entering("Ca", 202, 203, &v), []);
        assert_eq!(entering("Ca", 38, 14, &v), []);
    }

    #[test]
    fn hits_sound_by_kind_and_strength() {
        let mut ids: Vec<u32> = (0..42).collect();
        ids[3] = 0x56;
        ids[41] = 0x20D;
        let h = HitSounds(ids);
        assert_eq!(h.start(1, 0, 2, false).unwrap(), Start::of(0x56, 127, 64, 9));
        assert_eq!(h.start(2, 1, 0, false).unwrap().track, 0);
        // ice at its strongest has its own track, each player another
        assert_eq!(h.start(13, 2, 1, true).unwrap().track, 0x72 + 3);
        // (there is no fourth strength, nor a kind past the last)
        assert_eq!(h.start(2, 7, 0, false), h.start(2, 2, 0, false));
        assert_eq!(h.start(14, 0, 0, false), None);
    }

    #[test]
    fn floors_by_force() {
        let l = Limits {
            floor: [300.0, 200.0],
            launched: 100.0,
            launched_far: 150.0,
            charged: 60.0,
            fast_fall: (0.66, 4),
        };
        assert_eq!([350.0, 250.0, 10.0].map(|f| l.hardness(f)), [0, 1, 2]);
    }

    /// The real tables from `SVR_MELEE_ISO`; skipped (passes) without it.
    #[test]
    fn real_tables_when_available() {
        let Some(mut files) = crate::iso::GameFiles::from_env() else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        let h = HitSounds::from_dol(&files.read_dol().unwrap()).unwrap();
        assert!(h.all().all(|id| is_sound(id) || id == NONE), "{h:?}");
        assert!(h.all().any(|id| (84..=90).contains(&id)), "{h:?}");
        let a = Archive::parse(&files.read("PlCo.dat").unwrap()).unwrap();
        let l = Limits::parse(&a).unwrap();
        assert!(l.launched_far > l.launched && l.launched > 0.0, "{l:?}");
        assert!(l.floor[0] > l.floor[1] && l.floor[1] > 0.0, "{l:?}");
    }
}
