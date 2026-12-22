//! Effects the fighters' own code starts during their special moves (Fox's reflector and
//! Firefox flames, Captain Falcon's Falcon Punch and Falcon Kick fire, Raptor Boost, ...), not
//! their action scripts (plan step 6.7).
//!
//! Ported from the game's code as the Melee decompilation (`doldecomp/melee`) has it: each move's
//! state code (`ft/kinds/ft<Name>/`) calls `efSync_Spawn` with an effect id and the joints it
//! hands over, usually from the callback the state sets for the frame it starts
//! (`accessory4_cb`), and marks the fighter as having a live effect (`x2219_b0`), which the next
//! state change destroys unless the change keeps effects (`Ft_MF_KeepGfx`, as a move's ground
//! and air states switching do). `efAlt_Spawn` and `efSync_Spawn` ([`pieces`]) then make the
//! effect models and particle generators for the id and place, turn and size them. Effects the
//! code doesn't mark live last their own length.
//!
//! The replay has the fighters' states, ages and positions but not the values the code keeps
//! between frames: what those decide is worked out from what the replay has (Firefox's angle
//! from the fighter's path, a script's flag commands from its script).

use super::dispatch::Thing;
use crate::hsd::archive::Archive;

/// A joint the code hands an effect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum At {
    /// The fighter's joint by its index (`fp->parts[n]`).
    Raw(u8),
    /// The joint the fighter's part table gives for a common part id
    /// (`fp->parts[ftParts_GetBoneIndex(fp, n)]`).
    Part(u8),
    /// The fighter's position (`fp->cur_pos`), not a joint.
    Position,
    /// So far above the fighter's position, sized as it.
    Over(f32),
    /// Above the fighter's position by two of its own attributes (byte offsets).
    OverAttributes(u16, u16),
    /// The joint others are held by (`ft_data->x8->x11`).
    Grip,
    /// The ledge the fighter hangs from.
    Ledge,
    /// Where the fighter touches the wall at its side, or the ceiling.
    Wall,
    Ceiling,
    /// The fighter's position as a surface throws it back ([`bounced_off`]).
    Bounced,
}

/// How an effect stays with its joint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    /// It follows the joint's position (`efLib_Create_Attach`, generators made on a joint).
    Follow,
    /// It follows the joint's position and turn (`efLib_Create_AttachChild`).
    FollowTurning,
    /// It stays where it started (`efLib_Create_Attach_Pos`, `efLib_CreateGenerator`).
    Fixed,
}

/// How an effect is turned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    None,
    /// A quarter turn about the vertical toward the way the fighter faces when it starts
    /// (`Effect_SetFacingDir`, a generator's `AppSRT_SetFacingDir`).
    Facing,
    /// As [`Turn::Facing`], kept up to date every frame (`_FacingDir`, `SetRotY_FromFighterDir`).
    FacingFollow,
    /// Turned every frame to point the way the fighter flies (Firefox: `SetRotYZ_FromFighter`,
    /// the quarter turn of [`Turn::FacingFollow`] and a tilt about the depth axis by the angle
    /// of its path).
    Travel,
    /// As [`Turn::FacingFollow`] with a tilt about the depth axis by the move's angle ([`Param`];
    /// `SetRotYZ_FromParamZ_FighterDir`).
    Tilted,
    /// Standing off the surface at [`At::Wall`] or [`At::Ceiling`], or off the floor
    /// (`Effect_SetRotationZ`).
    Surface,
}

/// One effect model or particle generator an effect id makes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub thing: Thing,
    /// Which of the joints the code hands over it is put on (0: the first).
    pub arg: usize,
    pub hold: Hold,
    pub turn: Turn,
    /// Sized as the fighter (`_Scale`).
    pub fighter_scale: bool,
    /// Animation frames it has run already when it first shows, beyond other effects (its
    /// code animates it once more as it makes it: `HSD_JObjAnimAll`).
    pub ahead: i32,
    /// A generator in a space of its own there (`efLib_CreateGenerator_AddAppSRT`), which those
    /// it starts turn to the camera in.
    pub apart: bool,
}

const fn model(id: u32) -> Thing {
    Thing::Model {
        file: (id / 1000) as usize,
        index: (id % 1000) as usize,
    }
}

const fn piece(thing: Thing, hold: Hold) -> Piece {
    Piece {
        thing,
        arg: 0,
        hold,
        turn: Turn::None,
        fighter_scale: false,
        ahead: 0,
        apart: false,
    }
}

impl Piece {
    const fn turn(mut self, t: Turn) -> Piece {
        self.turn = t;
        self
    }
    const fn scaled(mut self) -> Piece {
        self.fighter_scale = true;
        self
    }
    const fn apart(mut self) -> Piece {
        self.apart = true;
        self
    }
    const fn arg(mut self, a: usize) -> Piece {
        self.arg = a;
        self
    }
    const fn animated_once(mut self) -> Piece {
        self.ahead = 1;
        self
    }
}

/// What effect id `id` of the fighters' code makes (`efAlt_Spawn`, `efSync_Spawn`; only the ids
/// [`MOVES`] uses).
pub fn pieces(id: u32) -> Vec<Piece> {
    use Hold::*;
    use Turn::*;
    let m = |i| piece(model(i), Follow);
    let g = |i| piece(Thing::Generator(i), Follow);
    match id {
        // Fox and Falco: reflector, Firefox, Illusion
        0x488 => vec![m(0xBB8).scaled()],
        0x489 => vec![m(0xBB9).scaled()],
        0x48A => vec![m(0xBBA).scaled()],
        0x48B => vec![m(0xBBB)],
        0x48C => vec![m(0xBBC).turn(Travel)],
        0x48D => vec![g(0xBC0).turn(Facing)],
        // Firefox hitting a floor or wall, a knockdown, ...: the common landing flash
        0x406 => vec![piece(model(4), Fixed).turn(Surface)],
        // Captain Falcon: Falcon Punch (two models: the fist's fire and the bird), Falcon
        // Kick, Raptor Boost
        0x48F => vec![
            m(0xFA0).scaled().turn(FacingFollow),
            m(0xFA1).scaled().turn(FacingFollow).arg(1),
        ],
        0x490 => vec![m(0xFA2).turn(Tilted)],
        0x491 => vec![m(0xFA4)],
        0x492 => vec![m(0xFA3).scaled().turn(Facing)],
        0x493 => vec![m(0xFA5).scaled().turn(Facing)],
        // Ganondorf's
        0x50B => vec![
            m(0x4A38).scaled().turn(FacingFollow),
            m(0x4A39).scaled().turn(FacingFollow).arg(1),
        ],
        0x50C => vec![m(0x4A3A).turn(Tilted)],
        0x50D => vec![m(0x4A3B)],
        0x50E => vec![m(0x4A3C).scaled().turn(Facing)],
        0x50F => vec![m(0x4A3D).scaled().turn(Facing)],
        // Mario's and Dr. Mario's Tornado
        0x47C => vec![m(0x3E9).scaled()],
        // Samus's Screw Attack
        0x482 => vec![m(0x7D0).scaled().turn(FacingFollow)],
        // Link's and Young Link's Spin Attack (ground, air): a ring and the sword's glow
        0x4BB => vec![
            m(0x1770).scaled().turn(FacingFollow),
            piece(model(0x1772), FollowTurning).scaled().arg(1),
        ],
        0x4BC => vec![
            m(0x1771).scaled().turn(FacingFollow),
            piece(model(0x1773), FollowTurning).scaled().arg(1),
        ],
        // Donkey Kong's Spinning Kong
        0x4CA => vec![m(0x1F44).scaled()],
        // Jigglypuff's Sing
        0x4D6 => vec![m(0x2AF8).scaled()],
        // Bowser's Whirling Fortress
        0x4DA => vec![m(0x2EE1).scaled(), m(0x2EE2).scaled()],
        // Marth's Counter flash, Shield Breaker's end (ground, air); Roy's
        0x4F1 => vec![g(0x3E80).turn(Facing)],
        0x4F2 => vec![m(0x3E80).scaled().turn(FacingFollow)],
        0x4F3 => vec![m(0x3E81).scaled().turn(FacingFollow)],
        0x510 => vec![g(0xBF68).turn(Facing)],
        0x511 => vec![m(0xBF68).scaled().turn(FacingFollow)],
        0x512 => vec![m(0xBF69).scaled().turn(FacingFollow)],
        // Zelda's Nayru's Love (ground, air), Farore's Wind's start (ground, air)
        0x4F4 => vec![piece(model(0x4268), FollowTurning).scaled()],
        0x4F5 => vec![piece(model(0x4269), FollowTurning).scaled()],
        0x4F6 => vec![m(0x426A).scaled()],
        0x4F7 => vec![m(0x426B).scaled()],
        // Sheik's and Zelda's change (the sparkles on the hand, then about the hips)
        0x4FC => vec![g(0x426D)],
        0x4FD => vec![g(0x4271)],
        // Sheik reappearing from Vanish (where she shows, sized as her)
        0x505 => vec![piece(Thing::Generator(0x79), Fixed).scaled()],
        // Pikachu: Skull Bash charging and launched at full charge, Thunder striking him
        0x4BE => vec![g(0x1B5C)],
        0x4BF => vec![g(0x1B5D), g(0x5F)],
        0x4C0 => vec![m(0x1B58)],
        // the puff a dash leaves (Pikachu's Quick Attack ending)
        0x3F4 => vec![piece(Thing::Generator(0x48), Fixed)],
        // Luigi: Green Missile (and its misfire), Luigi Cyclone
        0x50A => vec![g(0x5F)],
        0x509 => vec![m(0x4651).scaled()],
        // Ness: PK Thunder steered, PK Thunder 2 (the body), PSI Magnet
        0x4EE => vec![m(0x2710)],
        0x4EF => vec![m(0x2711)],
        0x4F0 => vec![m(0x2712).scaled()],
        // Donkey Kong: Headbutt (ground, air), Giant Punch's swing (ground, air), Hand Slap
        0x4C6 => vec![m(0x1F40).scaled().turn(FacingFollow)],
        0x4C7 => vec![m(0x1F41).scaled().turn(FacingFollow)],
        0x4C8 => vec![m(0x1F42).scaled().turn(Facing).animated_once()],
        0x4C9 => vec![m(0x1F43).scaled().turn(Facing).animated_once()],
        0x4CC => vec![piece(model(0x1F46), Fixed).scaled().turn(FacingFollow)],
        // Mewtwo's Teleport starting (where his waist is)
        0x4E8 => vec![piece(model(0x32CB), Fixed)],
        // Peach pulling a turnip (at her feet)
        0x4D2 => vec![piece(model(0x3A98), Fixed)],
        // the Ice Climbers' Blizzard (the breath from the hand)
        0x4EC => vec![g(0x36B7)],
        // Zelda's Din's Fire leaving her hand
        0x4FB => vec![g(0x71)],
        // Bowser Bomb: the trail as he drops, the dust as he lands
        0x4DF => vec![g(0x143).scaled()],
        0x4D8 => vec![piece(Thing::Generator(0x61), Fixed).scaled()],
        // what every fighter's code starts: a dash's dust, a knockdown's, a hand on something,
        // a grab or a wall tech, a flash on a hold, an ice block and its shards, being buried,
        // the light a fighter appears in
        0x3FF => vec![piece(model(5), Fixed).turn(Facing)],
        0x407 => vec![piece(Thing::Generator(0x3C), Fixed)],
        0x41C => vec![piece(Thing::Generator(0x5D), Fixed)],
        0x41D => vec![piece(model(0xF), Fixed)],
        0x1B => vec![piece(Thing::Generator(0x1B), Fixed)],
        // (the ice is sized by [`ICE_SIZE`])
        0x415 => vec![piece(model(0x25), FollowTurning)],
        0x443 => vec![piece(Thing::Generator(0x1F1), Fixed)],
        0x447 => vec![piece(model(0x28), Fixed).scaled()],
        0x43E => vec![m(0x24).scaled()],
        // Mario's, Luigi's and Kirby's copied fireballs leaving the hand
        0x47A => vec![m(0x3E8).turn(Facing), g(0x3E9)],
        0x507 => vec![m(0x4650).turn(Facing), g(0x4650)],
        0x49F => vec![m(0x7D00).turn(Facing), g(0x7D00)],
        0x4B1 => vec![m(0x9088).turn(Facing), g(0x9088)],
        // Sheik vanishing, Thunder called, Peach floating
        0x504 => vec![piece(Thing::Generator(0x6D), Fixed).scaled()],
        0x4C3 => vec![piece(Thing::Generator(0x24C), Fixed).apart()],
        0x4D4 => vec![g(0x11E)],
        // Kirby: Final Cutter (the blade, its glow, the wind about him), the hammer (ground,
        // air), the breath as he inhales, turning to stone and back
        0x494 => vec![
            piece(model(0x1388), FollowTurning),
            m(0x1389).turn(FacingFollow),
            m(0x138A).turn(FacingFollow).arg(1),
        ],
        0x496 => vec![m(0x138C)],
        0x497 => vec![m(0x138D).turn(FacingFollow)],
        0x49A => vec![g(0x138B).turn(Facing)],
        0x49B => vec![g(0x138F)],
        0x49C => vec![g(0x1395)],
        // his copies of Giant Punch (ground, air), Falcon Punch, Warlock Punch, Shield Breaker's
        // and Flare Blade's swings (ground, air), Nayru's Love (ground, air)
        0x4A9 => vec![m(0x9858).scaled().turn(Facing).animated_once()],
        0x4AA => vec![m(0x9859).scaled().turn(Facing).animated_once()],
        0x4AB => vec![
            m(0x9471).scaled().turn(FacingFollow),
            m(0x9470).scaled().turn(FacingFollow).arg(1),
        ],
        0x4B3 => vec![
            m(0xB799).scaled().turn(FacingFollow),
            m(0xB798).scaled().turn(FacingFollow).arg(1),
        ],
        0x4B4 => vec![m(0x4E20).scaled().turn(FacingFollow)],
        0x4B5 => vec![m(0x4E21).scaled().turn(FacingFollow)],
        0x4B8 => vec![m(0xBB80).scaled().turn(FacingFollow)],
        0x4B9 => vec![m(0xBB81).scaled().turn(FacingFollow)],
        0x4B6 => vec![piece(model(0x5208), FollowTurning).scaled()],
        0x4B7 => vec![piece(model(0x5209), FollowTurning).scaled()],
        // a stage's own
        _ if id / 1000 == 30 => vec![piece(Thing::Generator(id), Fixed)],
        _ => Vec::new(),
    }
}

/// The effect ids of the ice a fighter is frozen in and of its shards: sized by the fighter's
/// common attribute at this byte offset, over the common data's number for all, not by its model's
/// scale
/// ([`ice_size`]).
pub const ICE: [u32; 2] = [0x415, 0x443];
pub const ICE_SIZE: u16 = 0x14C;
const COMMON_ICE_SIZE: u32 = 0x7A0;

/// `PlCo.dat`'s size of the ice ([`ICE_SIZE`] is taken over it).
pub fn ice_size(a: &Archive) -> Option<f32> {
    let data = a.ptr(a.public("ftLoadCommonData")?).ok()??;
    let v = a.f32(data.checked_add(COMMON_ICE_SIZE)?).ok()?;
    (v.is_finite() && v > 0.0).then_some(v)
}

/// The effect id of an egg's shell breaking: its pieces are [`super::items::shell`]'s.
pub const SHELL: u32 = 0x4CF;

/// The effect id of the dust a knockdown raises.
pub const FALL_DUST: u32 = 0x407;

/// The effect id of the sparks Quick Attack leaves.
pub const ZIP_SPARK: u32 = 0x3F4;

/// Ness flying as PK Thunder hit him.
const ROCKET: [u16; 2] = [361, 365];

/// Whether fighter `code`'s move takes all its effects away on a frame within an action, given
/// its states, the last one last: PK Thunder 2 does as its glow starts
/// (`ftNs_SpecialAirHi_Anim`).
pub fn clears(code: &str, states: [Option<u16>; 3]) -> bool {
    let [Some(from), Some(before), Some(now)] = states else {
        return false;
    };
    code == "Ns" && matches!(from, 359 | 363) && ROCKET.contains(&before) && ROCKET.contains(&now)
}

/// How much of his speed Ness keeps as a wall or ceiling throws him back.
const BOUNCE: f32 = 0.5;

/// The direction out of a surface that Ness, flying into it with speed `before`, bounced off
/// with speed `after`: mirrored on it, halved, its sideways part then capped
/// (`ftNs_SpecialAirHi_Coll`).
pub fn bounced_off(before: [f32; 2], after: [f32; 2]) -> [f32; 2] {
    let up = after[1] / BOUNCE;
    // (the cap hides how fast he would go sideways, but he goes no faster than before)
    let whole = before[0].powi(2) + before[1].powi(2);
    let side = (whole - up * up).max(0.0).sqrt().copysign(after[0]);
    let out = [side - before[0], up - before[1]];
    let long = out[0].hypot(out[1]);
    if long > 1e-3 {
        [out[0] / long, out[1] / long]
    } else {
        [0.0, 1.0]
    }
}

/// What starts an effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// The fighter entering one of these states (from a state the effect doesn't last through,
    /// or starting the state again), not when it only carries its move on as another state.
    Enter(&'static [u16]),
    /// The fighter getting into one of these states from another, in whatever way.
    Reach(&'static [u16]),
    /// A flag command of the state's script in one of these states (`throw_flags` bit `bit`),
    /// which starts it the first time and ends it the next.
    Toggle { states: &'static [u16], bit: u8 },
    /// Each raise of a flag in one of these states starts it: a flag command (`throw_flags`
    /// bit `bit`) or, for `bit` [`VAR`] + n, the script setting value n to other than zero.
    Raised { states: &'static [u16], bit: u8 },
    /// As [`Start::Raised`], only the first time while in these states.
    First { states: &'static [u16], bit: u8 },
    /// The fighter entering one of these states from one of `from`.
    EnterFrom {
        states: &'static [u16],
        from: &'static [u16],
    },
    /// The second frame of one of these states entered from one of `from`: the animation code of a
    /// state the hits start runs first then.
    SecondFrom {
        states: &'static [u16],
        from: &'static [u16],
    },
    /// The fighter leaving these states.
    Leave(&'static [u16]),
    /// Every so many frames of these states on the ground, from the one after their first: one of
    /// the fighter's own attributes (a whole number) by its byte offset.
    Every { states: &'static [u16], attribute: u16 },
    /// Every step of the animation in one of these states after their first frame, somewhere this
    /// far away at most, each way.
    Steps { states: &'static [u16], around: u8 },
    /// The fighter turned round by a wall in one of these states.
    Rebound(&'static [u16]),
    /// A hit driving the fighter, standing, into the floor on its way to one of these states
    /// ([`super::knock::Knock::drives_in`]; [`Now::flag`] says so).
    DrivenIn(&'static [u16]),
}

/// What of a fighter's frame starts and ends its effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now {
    pub state: u16,
    /// Its script raised the effect's flag.
    pub flag: bool,
    /// The script of the action it left on this frame did, in its last step.
    pub parted: bool,
    pub airborne: bool,
    /// It goes the other way than the frame before.
    pub turned: bool,
    /// The state carries the last one on ([`super::events::Begins::Carried`]).
    pub carried: Carried,
}

/// Whether a state carries the last one on, as a move that lands does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Carried {
    #[default]
    No,
    /// It does, and the last one's effects end.
    Ending,
    /// It does, and the last one's effects go on ([`super::events::keeps_effects`]).
    Keeping,
}

/// The flag number [`Start::Raised`] gives the script's values (`cmd_vars`): `VAR` + index.
pub const VAR: u8 = 8;

/// The angle a [`Turn::Tilted`] effect is tilted by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Param {
    Zero,
    /// One of the fighter's own attributes (degrees), by its byte offset.
    SpecialAttribute(u16),
}

/// An effect a move's code starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MoveEffect {
    /// The fighters (codes) it is for; [`ALL`]: every one.
    pub fighters: &'static [&'static str],
    pub start: Start,
    /// The effect id ([`pieces`]).
    pub id: u32,
    /// The joints the code hands over.
    pub at: &'static [At],
    /// The states it lasts through, ending when the fighter is in none of them; `None`: its own
    /// length.
    pub keep: Option<&'static [u16]>,
    pub param: Param,
}

impl MoveEffect {
    /// Whether it stands still while its fighter does, hit or hitting something: the special
    /// moves' code asks for that (`Fighter_SetEffectHitlagCallbacks`), what all fighters share
    /// doesn't.
    pub fn stops(&self) -> bool {
        self.fighters != ALL
    }
}

/// Effects of the code all fighters share.
const ALL: &[&str] = &["*"];
const SPACIES: &[&str] = &["Fx", "Fc"];
const FALCON: &[&str] = &["Ca"];
const GANON: &[&str] = &["Gn"];

// common part ids (`FtPart`)
pub const TRANS_N: u8 = 1;
const X_ROT_N: u8 = 2;
pub const Y_ROT_N: u8 = 3;
/// Where a thrown fighter is held.
pub const THROW_N: u8 = 51;
const HIP_N: u8 = 4;
const WAIST_N: u8 = 5;
const L_FOOT: u8 = 9;
const R_FOOT: u8 = 14;
const L_2ND_NA: u8 = 24;
const L_2ND_NB: u8 = 25;
const L_3RD_NA: u8 = 26;
const HEAD_N: u8 = 34;
const R_SHOULDER_N: u8 = 38;
const R_2ND_NB: u8 = 43;
const R_3RD_NA: u8 = 44;
const L_HAND_N: u8 = 21;
const L_1ST_NB: u8 = 23;
const L_4TH_NB: u8 = 29;

const fn on(
    fighters: &'static [&'static str],
    states: &'static [u16],
    id: u32,
    at: &'static [At],
    keep: Option<&'static [u16]>,
) -> MoveEffect {
    MoveEffect {
        fighters,
        start: Start::Enter(states),
        id,
        at,
        keep,
        param: Param::Zero,
    }
}

const fn raised(
    fighters: &'static [&'static str],
    states: &'static [u16],
    bit: u8,
    id: u32,
    at: &'static [At],
    keep: Option<&'static [u16]>,
) -> MoveEffect {
    MoveEffect {
        fighters,
        start: Start::Raised { states, bit },
        id,
        at,
        keep,
        param: Param::Zero,
    }
}

const fn at_start(
    fighters: &'static [&'static str],
    start: Start,
    id: u32,
    at: &'static [At],
    keep: Option<&'static [u16]>,
) -> MoveEffect {
    MoveEffect {
        fighters,
        start,
        id,
        at,
        keep,
        param: Param::Zero,
    }
}

const fn toggle(
    fighters: &'static [&'static str],
    states: &'static [u16],
    id: u32,
    at: &'static [At],
    param: Param,
) -> MoveEffect {
    MoveEffect {
        fighters,
        start: Start::Toggle { states, bit: 1 },
        id,
        at,
        keep: Some(states),
        param,
    }
}

/// The move effects, by fighter (states are the fighters' own, `ft<Xx>_MS_*`).
pub const MOVES: &[MoveEffect] = &[
    // Fox and Falco. Reflector: a flash as it starts, the hexagon while it is held or turned
    // (its ground and air states keep it), a flash when it reflects, then the hexagon again.
    on(SPACIES, &[360, 365], 0x489, &[At::Raw(HIP_N)], Some(&[360, 365])),
    on(
        SPACIES,
        &[361, 366],
        0x488,
        &[At::Raw(HIP_N)],
        Some(&[361, 364, 366, 369]),
    ),
    on(SPACIES, &[362, 367], 0x48A, &[At::Raw(HIP_N)], Some(&[362, 367])),
    // Firefox: the flame gathering while it charges, the flame along its path as it flies,
    // the flash where it hits a wall or floor
    on(
        SPACIES,
        &[353, 354],
        0x48B,
        &[At::Part(TRANS_N)],
        Some(&[353, 354]),
    ),
    on(SPACIES, &[355, 356], 0x48C, &[At::Part(HIP_N)], Some(&[355, 356])),
    on(SPACIES, &[359], 0x406, &[At::Position], Some(&[359])),
    // Illusion's dash
    on(SPACIES, &[348, 351], 0x48D, &[At::Raw(0)], Some(&[348, 351])),
    // Captain Falcon. Falcon Punch: its script's flag starts the fire and the bird and ends
    // them.
    toggle(
        FALCON,
        &[347, 348],
        0x48F,
        &[At::Raw(0), At::Raw(57)],
        Param::Zero,
    ),
    // Falcon Kick: on the right foot on the ground, the left in the air, tilted there
    toggle(FALCON, &[357], 0x490, &[At::Part(R_FOOT)], Param::Zero),
    toggle(
        FALCON,
        &[359],
        0x490,
        &[At::Part(L_FOOT)],
        Param::SpecialAttribute(0x70),
    ),
    // Raptor Boost: the flash on the head as it starts, the rush when it goes
    on(FALCON, &[349, 351], 0x491, &[At::Raw(HEAD_N)], None),
    at_start(
        FALCON,
        Start::SecondFrom {
            states: &[350],
            from: &[349],
        },
        0x492,
        &[At::Raw(TRANS_N)],
        None,
    ),
    at_start(
        FALCON,
        Start::SecondFrom {
            states: &[352],
            from: &[351],
        },
        0x493,
        &[At::Raw(TRANS_N)],
        None,
    ),
    // Ganondorf (the same moves, his own effects)
    toggle(GANON, &[347, 348], 0x50B, &[At::Raw(0), At::Raw(78)], Param::Zero),
    toggle(GANON, &[357], 0x50C, &[At::Part(R_FOOT)], Param::Zero),
    toggle(
        GANON,
        &[359],
        0x50C,
        &[At::Part(L_FOOT)],
        Param::SpecialAttribute(0x70),
    ),
    on(GANON, &[349, 351], 0x50D, &[At::Raw(L_2ND_NB)], None),
    at_start(
        GANON,
        Start::SecondFrom {
            states: &[350],
            from: &[349],
        },
        0x50E,
        &[At::Raw(TRANS_N)],
        None,
    ),
    at_start(
        GANON,
        Start::SecondFrom {
            states: &[352],
            from: &[351],
        },
        0x50F,
        &[At::Raw(TRANS_N)],
        None,
    ),
    // Mario's and Dr. Mario's Tornado
    on(
        &["Mr", "Dr"],
        &[349, 350],
        0x47C,
        &[At::Raw(0)],
        Some(&[349, 350]),
    ),
    // Samus's Screw Attack
    on(&["Ss"], &[353, 354], 0x482, &[At::Raw(Y_ROT_N)], None),
    // Link's and Young Link's Spin Attack
    on(
        &["Lk"],
        &[356],
        0x4BB,
        &[At::Part(TRANS_N), At::Raw(L_2ND_NA)],
        Some(&[356, 357]),
    ),
    on(
        &["Lk"],
        &[357],
        0x4BC,
        &[At::Part(TRANS_N), At::Raw(L_2ND_NA)],
        Some(&[356, 357]),
    ),
    on(
        &["Cl"],
        &[356],
        0x4BB,
        &[At::Part(TRANS_N), At::Raw(L_3RD_NA)],
        Some(&[356, 357]),
    ),
    on(
        &["Cl"],
        &[357],
        0x4BC,
        &[At::Part(TRANS_N), At::Raw(L_3RD_NA)],
        Some(&[356, 357]),
    ),
    // Donkey Kong's Spinning Kong
    on(&["Dk"], &[381, 382], 0x4CA, &[At::Raw(0)], None),
    // Jigglypuff's Sing
    on(
        &["Pr"],
        &[365, 366, 367, 368],
        0x4D6,
        &[At::Raw(WAIST_N)],
        Some(&[365, 366, 367, 368]),
    ),
    // Bowser's Whirling Fortress
    on(&["Kp"], &[359, 360], 0x4DA, &[At::Raw(0)], Some(&[359, 360])),
    // Marth's Counter taking a hit, Shield Breaker's swing (ground, air); Roy's
    on(&["Ms"], &[370, 372], 0x4F1, &[At::Part(R_SHOULDER_N)], None),
    on(&["Ms"], &[343, 344], 0x4F2, &[At::Raw(0)], Some(&[343, 344])),
    on(&["Ms"], &[347, 348], 0x4F3, &[At::Raw(0)], Some(&[347, 348])),
    on(&["Fe"], &[370, 372], 0x510, &[At::Part(R_SHOULDER_N)], None),
    on(&["Fe"], &[343, 344], 0x511, &[At::Raw(0)], Some(&[343, 344])),
    on(&["Fe"], &[347, 348], 0x512, &[At::Raw(0)], Some(&[347, 348])),
    // Zelda's Nayru's Love (ground, air) and Farore's Wind's start (ground, air)
    on(&["Zd"], &[341], 0x4F4, &[At::Raw(TRANS_N)], Some(&[341])),
    on(&["Zd"], &[342], 0x4F5, &[At::Raw(TRANS_N)], Some(&[342])),
    on(&["Zd"], &[349, 350], 0x4F6, &[At::Raw(0)], None),
    on(&["Zd"], &[352, 353], 0x4F7, &[At::Raw(0)], None),
    // Zelda's and Sheik's change: sparkles on the hand, then about the hips
    on(&["Zd"], &[355, 357], 0x4FC, &[At::Raw(104)], Some(&[355, 357])),
    on(&["Zd"], &[356, 358], 0x4FD, &[At::Raw(HIP_N)], Some(&[356, 358])),
    on(
        &["Sk"],
        &[361, 363],
        0x4FC,
        &[At::Raw(R_2ND_NB)],
        Some(&[361, 363]),
    ),
    on(&["Sk"], &[362, 364], 0x4FD, &[At::Raw(HIP_N)], Some(&[362, 364])),
    // Sheik reappearing from Vanish (ground, air: `fn_80113038`)
    on(&["Sk"], &[357, 360], 0x505, &[At::Raw(HIP_N)], None),
    // Pikachu. Skull Bash: the charge (its hold states, ground and air), the launch at full
    // charge (`ftPk_SpecialN_SpawnEffect0/1`)
    on(
        &["Pk", "Pc"],
        &[344, 349],
        0x4BE,
        &[At::Part(HIP_N)],
        Some(&[344, 349]),
    ),
    on(
        &["Pk", "Pc"],
        &[347, 352],
        0x4BF,
        &[At::Part(HIP_N)],
        Some(&[347, 352]),
    ),
    // Thunder striking him (`ftPk_SpecialLwLoop0_Anim`), Quick Attack's last zip ending
    on(
        &["Pk", "Pc"],
        &[361, 365],
        0x4C0,
        &[At::Raw(0)],
        Some(&[361, 365]),
    ),
    on(&["Pk"], &[355, 358], 0x3F4, &[At::Part(X_ROT_N)], None),
    // and the sparks a zip leaves (`ftPk_SpecialHiStart1_Anim`)
    at_start(
        &["Pk"],
        Start::Steps {
            states: &[354],
            around: 3,
        },
        0x3F4,
        &[At::Part(X_ROT_N)],
        None,
    ),
    at_start(
        &["Pk"],
        Start::Steps {
            states: &[357],
            around: 5,
        },
        0x3F4,
        &[At::Part(X_ROT_N)],
        None,
    ),
    // Luigi: Green Missile launched or misfired (ground, air), Luigi Cyclone (ground, air)
    on(
        &["Lg"],
        &[347, 348, 353, 354],
        0x50A,
        &[At::Raw(HIP_N)],
        Some(&[347, 348, 353, 354]),
    ),
    on(&["Lg"], &[357, 358], 0x509, &[At::Raw(0)], Some(&[357, 358])),
    // Ness: PK Thunder's glow while he steers it, PK Thunder 2, PSI Magnet held (it lasts
    // through its hold, absorb and turn states)
    on(
        &["Ns"],
        &[359, 363],
        0x4EE,
        &[At::Raw(HIP_N)],
        Some(&[359, 360, 363, 364]),
    ),
    at_start(
        &["Ns"],
        Start::SecondFrom {
            states: &ROCKET,
            from: &[359, 363],
        },
        0x4EF,
        &[At::Raw(HIP_N)],
        Some(&ROCKET),
    ),
    // (a wall or ceiling throwing him back)
    on(&["Ns"], &[366], 0x406, &[At::Bounced], None),
    on(
        &["Ns"],
        &[368, 373],
        0x4F0,
        &[At::Raw(L_1ST_NB)],
        Some(&[368, 369, 371, 373, 374, 376]),
    ),
    // Donkey Kong. Headbutt (`ftDk_SpecialS_Enter`, kept through its ground/air switch)
    on(&["Dk"], &[379], 0x4C6, &[At::Raw(TRANS_N)], Some(&[379, 380])),
    on(&["Dk"], &[380], 0x4C7, &[At::Raw(TRANS_N)], Some(&[379, 380])),
    // Giant Punch: when the swing's script sets its value 0 (`ftDk_SpecialN_Anim`), the
    // ground or the air one by where he is then
    raised(&["Dk"], &[372, 373], VAR, 0x4C8, &[At::Raw(0)], None),
    raised(&["Dk"], &[377, 378], VAR, 0x4C9, &[At::Raw(0)], None),
    // Hand Slap: each slap (`ftDonkey_8010DE88_inner`, where his root is)
    on(&["Dk"], &[384], 0x4CC, &[At::Raw(0)], Some(&[384])),
    // Mewtwo's Teleport start (ground, air: `ftMt_SpecialHi_SetStartGFX`)
    on(
        &["Mt"],
        &[353, 356],
        0x4E8,
        &[At::Raw(WAIST_N)],
        Some(&[353, 356]),
    ),
    // Zelda's Din's Fire, when the script sets value 0 to make the fire (`ftZd_SpecialSStart_Anim`,
    // ground and air, on her hand's joint)
    raised(&["Zd"], &[343, 346], VAR, 0x4FB, &[At::Raw(76)], None),
    // Peach pulling a turnip, on the script's flag 0 (`spawnVeg`)
    raised(&["Pe"], &[352, 353], 0, 0x4D2, &[At::Position], None),
    // the Ice Climbers' Blizzard, when the script sets value 0 (`fn_80122D2C`)
    raised(&["Pp", "Nn"], &[357, 358], VAR, 0x4EC, &[At::Raw(L_4TH_NB)], None),
    // Bowser Bomb: dropping, when the script sets value 1 (`ftKp_SpecialAirLw_Phys`), and landing
    raised(
        &["Kp"],
        &[361, 362],
        VAR + 1,
        0x4DF,
        &[At::Raw(0)],
        Some(&[361, 362]),
    ),
    on(&["Kp"], &[363], 0x4D8, &[At::Position], Some(&[363])),
    // Mario's and Luigi's fireballs leaving the hand, on the script's flag 0
    raised(&["Mr"], &[343, 344], 0, 0x47A, &[At::Part(L_1ST_NB)], None),
    raised(&["Lg"], &[341, 342], 0, 0x507, &[At::Part(L_1ST_NB)], None),
    // Sheik vanishing (`ftSk_SpecialHi_80112FA8`, when the script sets its value 0)
    raised(&["Sk"], &[356, 359], VAR, 0x504, &[At::Raw(HIP_N)], None),
    // Thunder called, on flag 0 (`ftPk_SpecialLw_SpawnEffect`)
    at_start(
        &["Pk", "Pc"],
        Start::First {
            states: &[359, 360, 363, 364],
            bit: 0,
        },
        0x4C3,
        &[At::OverAttributes(0xD0, 0xCC)],
        None,
    ),
    // Peach floating
    on(&["Pe"], &[341], 0x4D4, &[At::Part(TRANS_N)], Some(&[341])),
    // Mewtwo's Shadow Ball fully charged
    at_start(&["Mt"], Start::Reach(&[343, 348]), 0x1B, &[At::Over(7.0)], None),
    // Jigglypuff's Rollout and Kirby's: the dust turning round and landing, a wall turning them
    at_start(
        &["Pr"],
        Start::Every {
            states: &[351],
            attribute: 0x70,
        },
        0x3FF,
        &[At::Position],
        None,
    ),
    at_start(
        &["Pr"],
        Start::EnterFrom {
            states: &[350],
            from: &[358],
        },
        0x3FF,
        &[At::Position],
        None,
    ),
    at_start(
        &["Kb"],
        Start::Every {
            states: &[480],
            attribute: 0x2F0,
        },
        0x3FF,
        &[At::Position],
        None,
    ),
    at_start(
        &["Kb"],
        Start::EnterFrom {
            states: &[479],
            from: &[487],
        },
        0x3FF,
        &[At::Position],
        None,
    ),
    at_start(
        &["Kb"],
        Start::Rebound(&[479, 480, 487, 488]),
        0x406,
        &[At::Wall],
        None,
    ),
    at_start(
        &["Pr"],
        Start::Rebound(&[350, 351, 358, 359]),
        0x406,
        &[At::Wall],
        None,
    ),
    // Yoshi's Egg Roll: the dust turning round, a wall turning him round, the egg breaking as it ends; his
    // shield's egg breaking
    at_start(
        &["Ys"],
        Start::Every {
            states: &[358],
            attribute: 0xA4,
        },
        0x3FF,
        &[At::Position],
        None,
    ),
    at_start(
        &["Ys"],
        Start::Rebound(&[357, 358, 361, 362]),
        0x406,
        &[At::Wall],
        None,
    ),
    raised(&["Ys"], &[359, 363], VAR + 1, SHELL, &[At::Raw(HIP_N)], None),
    on(&["Ys"], &[343], SHELL, &[At::Part(HIP_N)], None),
    // Kirby. Final Cutter, the hammer (ground, air), inhaling (when the script sets value 0),
    // turning to stone and back
    on(
        &["Kb"],
        &[385, 389],
        0x494,
        &[At::Raw(R_3RD_NA), At::Raw(TRANS_N)],
        Some(&[385, 386, 387, 388, 389, 390, 391, 392]),
    ),
    on(&["Kb"], &[383], 0x496, &[At::Raw(HIP_N)], Some(&[383])),
    on(&["Kb"], &[384], 0x497, &[At::Raw(HIP_N)], Some(&[384])),
    raised(
        &["Kb"],
        &[353, 371],
        VAR,
        0x49A,
        &[At::Raw(Y_ROT_N)],
        Some(&[353, 354, 356, 357, 371, 372, 374, 375]),
    ),
    on(&["Kb"], &[393, 396], 0x49B, &[At::Raw(Y_ROT_N)], None),
    on(&["Kb"], &[395, 398], 0x49C, &[At::Raw(Y_ROT_N)], None),
    // his copies: the fireballs, Giant Punch, Falcon Punch, Warlock Punch, Shield Breaker, Flare
    // Blade, Nayru's Love, Shadow Ball at full charge
    raised(&["Kb"], &[399, 400], 0, 0x49F, &[At::Part(L_1ST_NB)], None),
    raised(&["Kb"], &[431, 432], 0, 0x4B1, &[At::Part(L_HAND_N)], None),
    raised(&["Kb"], &[458, 459], VAR, 0x4A9, &[At::Raw(0)], None),
    raised(&["Kb"], &[463, 464], VAR, 0x4AA, &[At::Raw(0)], None),
    toggle(
        &["Kb"],
        &[433, 434],
        0x4AB,
        &[At::Raw(0), At::Raw(R_3RD_NA)],
        Param::Zero,
    ),
    toggle(
        &["Kb"],
        &[528, 529],
        0x4B3,
        &[At::Raw(0), At::Raw(R_3RD_NA)],
        Param::Zero,
    ),
    on(&["Kb"], &[494, 495], 0x4B4, &[At::Raw(0)], Some(&[494, 495])),
    on(&["Kb"], &[498, 499], 0x4B5, &[At::Raw(0)], Some(&[498, 499])),
    on(&["Kb"], &[532, 533], 0x4B8, &[At::Raw(0)], Some(&[532, 533])),
    on(&["Kb"], &[536, 537], 0x4B9, &[At::Raw(0)], Some(&[536, 537])),
    on(&["Kb"], &[465], 0x4B6, &[At::Raw(TRANS_N)], Some(&[465])),
    on(&["Kb"], &[466], 0x4B7, &[At::Raw(TRANS_N)], Some(&[466])),
    at_start(&["Kb"], Start::Reach(&[502, 507]), 0x1B, &[At::Over(7.0)], None),
    at_start(
        &["Kb"],
        Start::Rebound(&[479, 480, 487]),
        0x406,
        &[At::Wall],
        None,
    ),
    // Every fighter. A ledge caught
    on(ALL, &[252], 0x41C, &[At::Ledge], None),
    // a grab holding (`fn_800DA1D8`)
    at_start(
        ALL,
        Start::EnterFrom {
            states: &[216],
            from: &[212, 213, 214, 215],
        },
        0x41D,
        &[At::Grip],
        None,
    ),
    // knocked down on the floor, or falling on it with a broken shield (`ftCo_800978D4`)
    on(ALL, &[183, 191, 207, 208], 0x406, &[At::Position], None),
    on(ALL, &[183, 191, 207, 208], FALL_DUST, &[At::Position], None),
    // hit into the floor it stands on (`ftCo_8008DCE0`)
    at_start(
        ALL,
        Start::DrivenIn(&[87, 88, 89, 90, 91, 294]),
        0x406,
        &[At::Position],
        None,
    ),
    // thrown against a wall or a ceiling (`ftCo_800C18A8`)
    on(ALL, &[247, 249], 0x406, &[At::Wall], None),
    on(ALL, &[248, 250], 0x406, &[At::Ceiling], None),
    // teched there, or jumped off a wall
    on(ALL, &[202, 203], 0x41D, &[At::Wall], None),
    on(ALL, &[204], 0x41D, &[At::Ceiling], None),
    // frozen in ice, and free of it
    on(ALL, &[325], 0x415, &[At::Part(X_ROT_N)], Some(&[325])),
    on(ALL, &[326], 0x443, &[At::Part(X_ROT_N)], None),
    // buried
    on(ALL, &[294], 0x447, &[At::Position], Some(&[294, 295])),
    // out of Yoshi's or Kirby's egg
    at_start(ALL, Start::Leave(&[277, 332]), SHELL, &[At::Raw(0)], None),
    // appearing at the start
    on(ALL, &[323], 0x43E, &[At::Raw(0)], None),
];

/// The common part Firefox's code turns ([`body_turn`]).
pub const BODY_PART: u8 = X_ROT_N;

/// The turn about its x axis Firefox's code gives the fighter's `XRotN` part in flight, for a
/// path at `angle` (radians from level toward the way it faces): `ftFox_SpecialHi_RotateModel`
/// sets it to 2π less the angle. `None` for other fighters and states.
pub fn body_turn(code: &str, state: u16, angle: f32) -> Option<f32> {
    (SPACIES.contains(&code) && (state == 355 || state == 356)).then_some(std::f32::consts::TAU - angle)
}

/// The move effects of fighter `code`.
pub fn moves_of(code: &str) -> impl Iterator<Item = &'static MoveEffect> + '_ {
    MOVES
        .iter()
        .filter(move |m| m.fighters.contains(&code) || m.fighters == ALL)
}

/// The effect files the move effects of the fighters `codes` need beyond the fighters' own
/// (each once, by their place in the game's list).
pub fn files_for<'a>(codes: impl IntoIterator<Item = &'a str>) -> Vec<usize> {
    let mut out = Vec::new();
    for code in codes {
        for m in moves_of(code) {
            for p in pieces(m.id) {
                let file = match p.thing {
                    Thing::Model { file, .. } => file,
                    Thing::Generator(id) => (id / 1000) as usize,
                };
                if !out.contains(&file) {
                    out.push(file);
                }
            }
        }
    }
    out
}

/// Where a move's effects start and end, from the fighter's frames, oldest first.
///
/// `now(n)`: the fighter on frame `n` (`None`: not in the game). A state that starts again (its
/// looping animation's age going back) is taken as kept, not entered again. Looks back from
/// `frame` at most `lookback` frames; each start comes with the frame it ended on (`None`: still
/// on on `frame`). An effect that lasts through its states gives only its last start, one of its
/// own length every start. `every`: the frames between two of a [`Start::Every`].
pub fn spans(
    m: &MoveEffect,
    now: impl Fn(i32) -> Option<Now>,
    frame: i32,
    lookback: i32,
    every: i32,
) -> Vec<(i32, Option<i32>)> {
    let on = match m.start {
        Start::Enter(on)
        | Start::Reach(on)
        | Start::Toggle { states: on, .. }
        | Start::Raised { states: on, .. }
        | Start::First { states: on, .. }
        | Start::EnterFrom { states: on, .. }
        | Start::Every { states: on, .. }
        | Start::SecondFrom { states: on, .. }
        | Start::Steps { states: on, .. }
        | Start::Leave(on)
        | Start::Rebound(on)
        | Start::DrivenIn(on) => on,
    };
    let keep = |s: u16| m.keep.unwrap_or(on).contains(&s);
    let from = frame - lookback;
    let before = |n: i32| now(n - 1).map(|b| b.state);
    // the first frame of the run of its states `n` is in
    let run_start = |n: i32| {
        let mut first = n;
        while first > from && before(first).is_some_and(|s| on.contains(&s)) {
            first -= 1;
        }
        first
    };
    let starts = |n: i32| -> bool {
        let Some(s) = now(n) else { return false };
        let is_on = on.contains(&s.state);
        match m.start {
            Start::Enter(_) => {
                is_on
                    && s.carried == Carried::No
                    && before(n).is_none_or(|b| b != s.state && (m.keep.is_none() || !keep(b)))
            }
            Start::Reach(_) => is_on && before(n).is_none_or(|b| !on.contains(&b)),
            Start::EnterFrom { from, .. } => is_on && before(n).is_some_and(|b| from.contains(&b)),
            Start::Leave(_) => !is_on && before(n).is_some_and(|b| on.contains(&b)),
            Start::Toggle { .. } | Start::DrivenIn(_) => is_on && s.flag,
            Start::Raised { .. } | Start::First { .. }
                if s.parted
                    && before(n).is_some_and(|b| on.contains(&b))
                    && (m.keep.is_none() || keep(s.state)) =>
            {
                let raised = |g: i32| now(g).is_some_and(|s| s.flag);
                matches!(m.start, Start::Raised { .. }) || !(run_start(n - 1)..n).any(raised)
            }
            Start::Raised { .. } => is_on && s.flag,
            Start::First { .. } => {
                let raised = |g: i32| now(g).is_some_and(|s| s.flag);
                is_on && s.flag && !(run_start(n)..n).any(raised)
            }
            Start::Every { .. } => {
                let since = n - run_start(n);
                is_on && !s.airborne && since > 0 && (since - 1) % every.max(1) == 0
            }
            Start::SecondFrom { from, .. } => {
                is_on && run_start(n) == n - 1 && before(n - 1).is_some_and(|b| from.contains(&b))
            }
            Start::Steps { .. } => is_on && before(n) == Some(s.state),
            Start::Rebound(_) => is_on && s.turned && before(n).is_some_and(|b| on.contains(&b)),
        }
    };
    let last = || (from..=frame).rev().find(|&n| starts(n));
    let started: Vec<i32> = if let Start::Toggle { .. } = m.start {
        let Some(last) = last() else {
            return Vec::new();
        };
        // the flag's raises in this run of the states alternate starting and ending it
        let raises: Vec<i32> = (run_start(last)..=last).filter(|&n| starts(n)).collect();
        if raises.len().is_multiple_of(2) {
            let started = raises.get(raises.len().wrapping_sub(2)).copied();
            return started.map(|n| (n, Some(last))).into_iter().collect();
        }
        vec![last]
    } else if m.keep.is_some() {
        last().into_iter().collect()
    } else {
        (from..=frame).filter(|&n| starts(n)).collect()
    };
    let end = |start: i32| {
        // a state beyond its own it goes on through
        let mut also = None;
        (start + 1..=frame).find(|&n| {
            let Some(s) = now(n) else { return true };
            if m.keep.is_none() || keep(s.state) {
                return false;
            }
            if s.carried == Carried::Keeping {
                also = Some(s.state);
            }
            also != Some(s.state)
        })
    };
    started.into_iter().map(|n| (n, end(n))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_special_moves_effects_stop_in_hitlag() {
        assert!(MOVES.iter().any(|m| m.fighters == SPACIES && m.stops()));
        let floor = |m: &&MoveEffect| matches!(m.start, Start::DrivenIn(_));
        assert!(MOVES.iter().filter(floor).all(|m| !m.stops()));
        assert_eq!(MOVES.iter().filter(floor).count(), 1);
    }

    #[test]
    fn ids_make_what_the_game_makes() {
        // Fox's reflector: one model of his effect file, sized as the fighter
        let p = pieces(0x488);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].thing, Thing::Model { file: 3, index: 0 });
        assert!(p[0].fighter_scale);
        // Falcon Punch: two models, the second on the second joint handed over
        let p = pieces(0x48F);
        assert_eq!(p.len(), 2);
        assert_eq!(p[1].thing, Thing::Model { file: 4, index: 1 });
        assert_eq!(p[1].arg, 1);
        assert_eq!(pieces(0x48D)[0].thing, Thing::Generator(3008));
        // every id the table uses makes something
        for m in MOVES.iter().filter(|m| m.id != SHELL) {
            assert!(!pieces(m.id).is_empty(), "{:#x}", m.id);
            assert!(pieces(m.id).iter().all(|p| p.arg < m.at.len()), "{:#x}", m.id);
        }
    }

    #[test]
    fn ness_loses_his_effects_as_he_takes_off() {
        assert!(clears("Ns", [363, 365, 365].map(Some)));
        assert!(!clears("Ns", [363, 363, 365].map(Some)));
        assert!(!clears("Ns", [365, 365, 365].map(Some)));
        assert!(!clears("Fx", [363, 365, 365].map(Some)));
        assert!(!clears("Ns", [None, Some(365), Some(365)]));
    }

    #[test]
    fn a_bounce_tells_the_wall() {
        // flying up left into a wall that faces right
        let n = bounced_off([-3.0, 2.0], [0.9, 1.0]);
        assert!((n[0] - 1.0).abs() < 1e-5 && n[1].abs() < 1e-5, "{n:?}");
        // straight up into a ceiling that leans (its way out: down and right)
        let out = [0.6, -0.8];
        let against = 2.0 * (3.0 * out[1]);
        let after = [-against * out[0] * BOUNCE, (3.0 - against * out[1]) * BOUNCE];
        let n = bounced_off([0.0, 3.0], [after[0].min(0.9), after[1]]);
        assert!((n[0] - 0.6).abs() < 1e-4 && (n[1] + 0.8).abs() < 1e-4, "{n:?}");
        assert_eq!(bounced_off([0.0; 2], [0.0; 2]), [0.0, 1.0]);
    }

    #[test]
    fn a_flag_raised_in_an_actions_last_step_counts() {
        let inhale = MOVES.iter().find(|m| m.id == 0x49A).unwrap();
        // someone is caught (374) or he is hit (75) as the script raises the flag, on frame 10
        let spans = |next: u16| {
            let now = |n: i32| {
                let state = if n < 10 { 371 } else { next };
                (0..30).contains(&n).then(|| Now {
                    parted: n == 10,
                    ..on_frame(state, false)
                })
            };
            spans(inhale, now, 20, 20, 1)
        };
        assert_eq!(spans(374), [(10, None)]);
        assert_eq!(spans(75), []);
    }

    #[test]
    fn a_zip_leaves_sparks_from_its_second_frame_on() {
        let zip = MOVES
            .iter()
            .find(|m| matches!(m.start, Start::Steps { states: [357], .. }))
            .unwrap();
        // (356 before it, 358 after it)
        let state = |n: i32| [356, 357, 357, 357, 358, 358][n as usize];
        let now = |n: i32| (0..6).contains(&n).then(|| on_frame(state(n), false));
        let from: Vec<i32> = spans(zip, now, 5, 5, 1).into_iter().map(|(n, _)| n).collect();
        assert_eq!(from, [2, 3]);
    }

    #[test]
    fn firefox_turns_the_body_along_its_path() {
        let up = std::f32::consts::FRAC_PI_2;
        assert_eq!(body_turn("Fc", 356, up), Some(std::f32::consts::TAU - up));
        assert_eq!(body_turn("Fx", 355, 0.0), Some(std::f32::consts::TAU));
        assert_eq!(body_turn("Fx", 353, up), None);
        assert_eq!(body_turn("Ca", 356, up), None);
    }

    #[test]
    fn files_needed() {
        assert_eq!(files_for(["Fx", "Fc"]), vec![3, 0]);
        assert_eq!(files_for(["Ca"]), vec![4, 0]);
        assert_eq!(files_for(["Gw"]), vec![0]);
    }

    /// The last span, from the fighter's state and flag.
    fn span(
        m: &MoveEffect,
        st: impl Fn(i32) -> Option<(u16, bool)>,
        frame: i32,
        lookback: i32,
    ) -> Option<(i32, Option<i32>)> {
        spans(m, |n| st(n).map(|(s, f)| on_frame(s, f)), frame, lookback, 1)
            .last()
            .copied()
    }

    fn on_frame(state: u16, flag: bool) -> Now {
        Now {
            state,
            flag,
            parted: false,
            airborne: false,
            turned: false,
            carried: Carried::No,
        }
    }

    #[test]
    fn effects_all_fighters_share_start_where_the_game_starts_them() {
        let find = |id: u32, at: At| *moves_of("Gw").find(|m| m.id == id && m.at[0] == at).unwrap();
        // a grab: from the pull, not after a pummel
        let grab = find(0x41D, At::Grip);
        let st = |n: i32| {
            Some(match n {
                0..=5 => (213, false),
                6..=9 => (216, false),
                10..=14 => (217, false),
                15.. => (216, false),
                _ => (14, false),
            })
        };
        assert_eq!(span(&grab, st, 30, 100), Some((6, None)));
        // the egg breaks as its captive gets out
        let egg = find(SHELL, At::Raw(0));
        let st = |n: i32| Some((if n < 20 { 277 } else { 29 }, false));
        assert_eq!(span(&egg, st, 19, 15), None);
        assert_eq!(span(&egg, st, 25, 15), Some((20, None)));
    }

    #[test]
    fn a_carried_move_keeps_its_effect_and_starts_no_other() {
        let of = |id| moves_of("Ms").find(|m| m.id == id).unwrap();
        // Shield Breaker let go in the air on frame 10, landing on 30, over on 50
        let now = |n: i32, carried| {
            let state = match n {
                10..30 => 347,
                30..50 => 343,
                _ => 14,
            };
            let carried = if n == 30 { carried } else { Carried::No };
            Some(Now {
                carried,
                ..on_frame(state, false)
            })
        };
        let kept = |n| now(n, Carried::Keeping);
        assert_eq!(spans(of(0x4F2), kept, 40, 100, 1), []);
        assert_eq!(spans(of(0x4F3), kept, 40, 100, 1), [(10, None)]);
        assert_eq!(spans(of(0x4F3), kept, 60, 100, 1), [(10, Some(50))]);
        let cut = |n| now(n, Carried::Ending);
        assert_eq!(spans(of(0x4F3), cut, 40, 100, 1), [(10, Some(30))]);
        // a full Shadow Ball blinks although the state goes on from the charge
        let full = moves_of("Mt").find(|m| m.id == 0x1B).unwrap();
        let now = |n: i32| {
            Some(Now {
                carried: if n == 20 { Carried::Keeping } else { Carried::No },
                ..on_frame(if n < 20 { 342 } else { 343 }, false)
            })
        };
        assert_eq!(spans(full, now, 30, 100, 1), [(20, None)]);
    }

    #[test]
    fn raptor_boost_blasts_a_frame_after_it_finds_someone() {
        let blast = *moves_of("Ca").find(|m| m.id == 0x492).unwrap();
        let of = |first: u16| move |n: i32| Some(on_frame(if n >= 10 { 350 } else { first }, false));
        assert_eq!(spans(&blast, of(349), 30, 100, 1), [(11, None)]);
        // not when the move only comes down to the ground
        assert_eq!(spans(&blast, of(352), 30, 100, 1), []);
    }

    #[test]
    fn a_roll_leaves_dust_and_turns_at_walls() {
        let find = |f: fn(&Start) -> bool| *moves_of("Pr").find(|m| f(&m.start)).unwrap();
        let dust = find(|s| matches!(s, Start::Every { .. }));
        // turning on 10.., in the air on 18..=22, turned round on 26
        let now = |n: i32| {
            Some(Now {
                airborne: (18..=22).contains(&n),
                turned: n == 26,
                ..on_frame(if n >= 10 { 351 } else { 350 }, false)
            })
        };
        let starts: Vec<i32> = spans(&dust, now, 30, 100, 5).iter().map(|s| s.0).collect();
        assert_eq!(starts, [11, 16, 26]);
        let wall = find(|s| matches!(s, Start::Rebound(_)));
        assert_eq!(spans(&wall, now, 30, 100, 1), [(26, None)]);
    }

    fn shine(n: i32) -> MoveEffect {
        *moves_of("Fx").nth(usize::try_from(n).unwrap_or(0)).unwrap()
    }

    #[test]
    fn an_entered_effect_lasts_through_its_states() {
        let loop_ = shine(1);
        assert_eq!(loop_.id, 0x488);
        // start 360 on 10..=12, loop 361 from 13, turn 364 on 20..=24, loop again, end 363 on 40
        let st = |n: i32| -> Option<(u16, bool)> {
            Some(match n {
                10..=12 => (360, false),
                13..=19 => (361, false),
                20..=24 => (364, false),
                25..=39 => (361, false),
                40..=60 => (363, false),
                _ => (14, false),
            })
        };
        assert_eq!(span(&loop_, st, 30, 100), Some((13, None)));
        assert_eq!(span(&loop_, st, 45, 100), Some((13, Some(40))));
        assert_eq!(span(&loop_, st, 12, 100), None);
        let start = shine(0);
        assert_eq!(span(&start, st, 11, 100), Some((10, None)));
        assert_eq!(span(&start, st, 30, 100), Some((10, Some(13))));
    }

    #[test]
    fn a_toggled_effect_starts_and_ends_with_its_flag() {
        let punch = moves_of("Ca").next().copied().unwrap();
        // Falcon Punch on 100..=150, flag on 115 and 140
        let st = |n: i32| -> Option<(u16, bool)> {
            Some(match n {
                100..=150 => (347, n == 115 || n == 140),
                _ => (14, false),
            })
        };
        assert_eq!(span(&punch, st, 110, 100), None);
        assert_eq!(span(&punch, st, 120, 100), Some((115, None)));
        assert_eq!(span(&punch, st, 145, 100), Some((115, Some(140))));
        // a punch left before its second flag ends with the state
        let cut =
            |n: i32| -> Option<(u16, bool)> { Some(if n <= 130 { (347, n == 115) } else { (14, false) }) };
        assert_eq!(span(&punch, cut, 160, 100), Some((115, Some(131))));
    }

    #[test]
    fn a_raised_effect_starts_at_each_raise() {
        // Giant Punch: the swing's script sets value 0 on frame 208 of a punch from 200 to 240;
        // the effect lasts its own length (no end), in the air the other effect id
        let ground = MOVES.iter().find(|m| m.id == 0x4C8).unwrap();
        let air = MOVES.iter().find(|m| m.id == 0x4C9).unwrap();
        assert_eq!(
            ground.start,
            Start::Raised {
                states: &[372, 373],
                bit: VAR
            }
        );
        let st = |n: i32| -> Option<(u16, bool)> {
            Some(match n {
                200..=240 => (372, n == 208),
                _ => (14, false),
            })
        };
        assert_eq!(span(ground, st, 207, 100), None);
        assert_eq!(span(ground, st, 208, 100), Some((208, None)));
        assert_eq!(span(ground, st, 260, 100), Some((208, None)));
        assert_eq!(span(air, st, 260, 100), None);
        // a raise in other states starts nothing
        let other = |n: i32| -> Option<(u16, bool)> { Some((370, n == 208)) };
        assert_eq!(span(ground, other, 260, 100), None);
    }
}
