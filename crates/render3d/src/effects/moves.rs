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

/// A joint the code hands an effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// The fighter's joint by its index (`fp->parts[n]`).
    Raw(u8),
    /// The joint the fighter's part table gives for a common part id
    /// (`fp->parts[ftParts_GetBoneIndex(fp, n)]`).
    Part(u8),
    /// The fighter's position (`fp->cur_pos`), not a joint.
    Position,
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
        // Firefox hitting a floor or wall: the common landing flash at the fighter's feet
        0x406 => vec![piece(model(4), Fixed)],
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
        _ => Vec::new(),
    }
}

/// What starts an effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// The fighter entering one of these states (from a state the effect doesn't last through,
    /// or starting the state again).
    Enter(&'static [u16]),
    /// A flag command of the state's script in one of these states (`throw_flags` bit `bit`),
    /// which starts it the first time and ends it the next.
    Toggle { states: &'static [u16], bit: u8 },
    /// Each raise of a flag in one of these states starts it: a flag command (`throw_flags`
    /// bit `bit`) or, for `bit` [`VAR`] + n, the script setting value n to other than zero.
    Raised { states: &'static [u16], bit: u8 },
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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MoveEffect {
    /// The fighters (codes) it is for.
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

const SPACIES: &[&str] = &["Fx", "Fc"];
const FALCON: &[&str] = &["Ca"];
const GANON: &[&str] = &["Gn"];

// common part ids (`FtPart`)
const TRANS_N: u8 = 1;
const X_ROT_N: u8 = 2;
const Y_ROT_N: u8 = 3;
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
    on(FALCON, &[350], 0x492, &[At::Raw(TRANS_N)], None),
    on(FALCON, &[352], 0x493, &[At::Raw(TRANS_N)], None),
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
    on(GANON, &[350], 0x50E, &[At::Raw(TRANS_N)], None),
    on(GANON, &[352], 0x50F, &[At::Raw(TRANS_N)], None),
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
    on(&["Pk"], &[344, 349], 0x4BE, &[At::Part(HIP_N)], Some(&[344, 349])),
    on(&["Pk"], &[347, 352], 0x4BF, &[At::Part(HIP_N)], Some(&[347, 352])),
    // Thunder striking him (`ftPk_SpecialLwLoop0_Anim`), Quick Attack's last zip ending
    on(&["Pk"], &[361, 365], 0x4C0, &[At::Raw(0)], Some(&[361, 365])),
    on(&["Pk"], &[355, 358], 0x3F4, &[At::Part(X_ROT_N)], None),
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
    on(&["Ns"], &[361, 365], 0x4EF, &[At::Raw(HIP_N)], Some(&[361, 365])),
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
    MOVES.iter().filter(move |m| m.fighters.contains(&code))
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

/// Where a move's effect starts and ends, from the fighter's states.
///
/// `state(n)`: the fighter's state on frame `n` and whether its script raised the effect's flag
/// then (`None`: not in the game). A state that starts again (its looping animation's age going
/// back) is taken as kept, not entered again. Looks back from `frame` at most `lookback` frames
/// for the last start; returns it and the frame it ended (`None`: still on on `frame`).
pub fn span(
    m: &MoveEffect,
    state: impl Fn(i32) -> Option<(u16, bool)>,
    frame: i32,
    lookback: i32,
) -> Option<(i32, Option<i32>)> {
    let on = match m.start {
        Start::Enter(on) | Start::Toggle { states: on, .. } | Start::Raised { states: on, .. } => on,
    };
    let keep = |s: u16| m.keep.unwrap_or(on).contains(&s);
    let from = frame - lookback;
    let start = match m.start {
        Start::Enter(on) => (from..=frame).rev().find(|&n| {
            let Some((s, _)) = state(n) else { return false };
            let before = state(n - 1).map(|(b, _)| b);
            on.contains(&s) && before.is_none_or(|b| b != s && (m.keep.is_none() || !keep(b)))
        })?,
        Start::Toggle { states, .. } => {
            let raised = |n: i32| state(n).is_some_and(|(s, f)| f && states.contains(&s));
            let last = (from..=frame).rev().find(|&n| raised(n))?;
            // the flag's raises in this run of the states alternate starting and ending it
            let mut first = last;
            while first > from && state(first - 1).is_some_and(|(s, _)| states.contains(&s)) {
                first -= 1;
            }
            let raises: Vec<i32> = (first..=last).filter(|&n| raised(n)).collect();
            if raises.len().is_multiple_of(2) {
                let started = raises.get(raises.len().wrapping_sub(2)).copied()?;
                return Some((started, Some(last)));
            }
            last
        }
        Start::Raised { states, .. } => (from..=frame)
            .rev()
            .find(|&n| state(n).is_some_and(|(s, f)| f && states.contains(&s)))?,
    };
    let end = (start + 1..=frame).find(|&n| match state(n) {
        None => true,
        Some((s, _)) => m.keep.is_some() && !keep(s),
    });
    Some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        for m in MOVES {
            assert!(!pieces(m.id).is_empty(), "{:#x}", m.id);
            assert!(pieces(m.id).iter().all(|p| p.arg < m.at.len()), "{:#x}", m.id);
        }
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
        assert_eq!(files_for(["Ca"]), vec![4]);
        assert!(files_for(["Gw"]).is_empty());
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
