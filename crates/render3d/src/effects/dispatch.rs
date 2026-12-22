//! What the game spawns for an effect id a fighter's action script starts (plan step 6.7).
//!
//! Ported from the game's own code as the Melee decompilation (`doldecomp/melee`) has it: the
//! script's effect command goes to `ftCo_8009F834`, which picks how the effect is placed (at a
//! point the script's offset gives in its joint's space, or on the joint itself) and with which
//! of the fighter's values; `efAsync_Dispatch`, `efAlt_Spawn` and `efSync_Spawn` then make an
//! effect model or a particle generator for the id and place, turn and size it. An effect id
//! names a model as `file * 1000 + index`, `file` being an entry of the game's effect file list
//! ([`file_name`]); a generator id names its particle bank the same way.
//!
//! Ids the scripts never use, and the few whose placement needs what a replay doesn't have, are
//! left out (they show nothing); see [`spawns`].

/// What an effect shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Thing {
    /// An effect model: its file ([`file_name`]) and its index in the file's model table.
    Model { file: usize, index: usize },
    /// A particle generator (its id; `id / 1000` is its bank).
    Generator(u32),
}

/// Where an effect is placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    /// Where the script's offset, spread by its random range, puts it in the joint's space on
    /// the frame it starts; it stays there.
    Point,
    /// On the script's joint, following its position every frame.
    Joint,
    /// On the script's joint, following its position and turning with it.
    JointTurning,
    /// The script's offset (in the world's axes, not spread) from the joint, following it.
    JointPlus,
    /// Above the script's joint by the script's y offset times the fighter's size, following.
    JointAbove,
    /// On the fighter's `TransN` joint, following it (whatever joint the script names).
    TransN,
}

/// How an effect is turned about the vertical axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Facing {
    /// Not turned.
    None,
    /// A quarter turn toward the way the fighter faces when it starts.
    Facing,
    /// A quarter turn away from it.
    Reversed,
    /// As [`Facing::Facing`], kept up to date every frame.
    Follow,
    /// A half turn when the fighter faces right as it starts, none when left.
    HalfRight,
}

impl Facing {
    /// The turn about the vertical axis (radians) of an effect whose fighter faces `way`
    /// (below 0: left).
    pub fn turn(self, way: f32) -> f32 {
        use std::f32::consts::{FRAC_PI_2, PI};
        let quarter = if way < 0.0 { -FRAC_PI_2 } else { FRAC_PI_2 };
        match self {
            Facing::None => 0.0,
            Facing::Facing | Facing::Follow => quarter,
            Facing::Reversed => -quarter,
            Facing::HalfRight => {
                if way < 0.0 {
                    0.0
                } else {
                    -PI
                }
            }
        }
    }

    /// Whether the game mirrors the textures of a generator turned so
    /// (`efLib_CreateGenerator_Translate_FacingDir`: those turned to the left).
    pub fn mirrors(self, way: f32) -> bool {
        matches!(self, Facing::Facing | Facing::Reversed) && self.turn(way) < 0.0
    }
}

/// How an effect is sized.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    One,
    /// The fighter's model scale.
    Fighter,
    /// One of the fighter's common attributes (by its offset in the attribute block).
    Attribute(u16),
    /// The fighter's model scale times one of its common attributes.
    FighterAttribute(u16),
}

/// One thing an effect id starts and how.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spawn {
    pub thing: Thing,
    pub anchor: Anchor,
    pub facing: Facing,
    /// Turned about the depth axis by the slope of the floor the fighter stands on.
    pub floor: bool,
    /// Turned about the depth axis by a random angle.
    pub random_z: bool,
    pub size: Size,
    /// Frames it lasts, whatever its own length.
    pub lifetime: Option<u16>,
}

impl Spawn {
    pub(crate) const fn of(thing: Thing, anchor: Anchor) -> Spawn {
        Spawn {
            thing,
            anchor,
            facing: Facing::None,
            floor: false,
            random_z: false,
            size: Size::One,
            lifetime: None,
        }
    }
    pub(crate) const fn facing(mut self, f: Facing) -> Spawn {
        self.facing = f;
        self
    }
    pub(crate) const fn floor(mut self) -> Spawn {
        self.floor = true;
        self
    }
    pub(crate) const fn random_z(mut self) -> Spawn {
        self.random_z = true;
        self
    }
    pub(crate) const fn size(mut self, s: Size) -> Spawn {
        self.size = s;
        self
    }
    pub(crate) const fn lifetime(mut self, frames: u16) -> Spawn {
        self.lifetime = Some(frames);
        self
    }
}

/// Model `id` (`file * 1000 + index`).
const fn model(id: u32) -> Thing {
    Thing::Model {
        file: (id / 1000) as usize,
        index: (id % 1000) as usize,
    }
}

const fn particle(id: u32) -> Thing {
    Thing::Generator(id)
}

/// The generators the game starts directly from a script id: those below this, and those of
/// bank 30.
const DIRECT_GENERATORS: u32 = 0x250;

/// What the effect id `id` of a fighter's script starts (nothing for an id the game ignores,
/// a camera shake or one left out).
///
/// Left out: 0x3E8 (its size comes from a common table the replay view doesn't read; no script
/// uses it), 0x415 and 0x41E (no script uses them), 0x439 (scripts send it as 0x438), 0x49D
/// (Kirby: the script's random range is read as an angle) and 0x513 to 0x515 (camera shakes,
/// see [`crate::gamecam`]).
pub fn spawns(id: u32) -> Vec<Spawn> {
    use Anchor::*;
    let p = |thing| Spawn::of(thing, Point);
    if id < DIRECT_GENERATORS || id / 1000 == 30 {
        return vec![p(particle(id))];
    }
    let one = match id {
        0x3E9 => p(particle(0xC)),
        0x3EA => p(particle(0x14)),
        0x3EB => p(model(7)),
        0x3EC => p(model(8)).random_z(),
        0x3ED => {
            // a burst at the point and a second generator turned against the fighter
            return vec![p(particle(0x50)), p(particle(0x54)).facing(Facing::HalfRight)];
        }
        0x3EE => p(model(0x27)).random_z(),
        0x3EF => p(particle(0x42)).facing(Facing::Reversed),
        0x3F0 => p(particle(0x42)).facing(Facing::Facing),
        0x3F1 => p(particle(0x14B)).facing(Facing::Reversed),
        0x3F2 => p(particle(0x14B)).facing(Facing::Facing),
        0x3F3 => p(particle(0xB)),
        0x3F4 => p(particle(0x48)),
        0x3F5 => p(model(0x10)).facing(Facing::Facing),
        0x3F6 => p(model(0x11)),
        0x3F7 => p(model(0x12)).facing(Facing::Facing).floor(),
        0x3F8 => p(model(0x13)).facing(Facing::Facing).floor(),
        0x3F9 => p(model(0x14)).facing(Facing::Facing).floor(),
        0x3FA => p(model(0x15)),
        0x3FB => p(model(0x16)),
        0x3FC => p(model(0x17)),
        0x3FD => p(model(3)).facing(Facing::Facing).floor(),
        0x3FE => p(particle(0x107)).facing(Facing::Facing),
        0x3FF => p(model(5)).facing(Facing::Facing).floor(),
        0x400 => p(particle(0x5A)).facing(Facing::Reversed),
        0x401 => p(particle(0x5A)).facing(Facing::Facing),
        0x402 => Spawn::of(particle(0x59), Joint),
        0x403 => Spawn::of(particle(0x5E), Joint),
        0x404 => p(model(0x18)).floor(),
        0x405 => p(particle(0x2C)),
        0x406 => p(model(4)).floor(),
        0x407 => p(particle(0x3C)),
        0x409 => Spawn::of(particle(0xE2), Joint),
        0x40C => p(particle(0x19)),
        0x40D => p(particle(0x19)).size(Size::Fighter),
        0x40E => p(particle(0x43)),
        0x40F => p(particle(0xE3)),
        0x410 => p(particle(0x22A)),
        0x411 => p(particle(0x4B)),
        0x412 => Spawn::of(particle(0x13), Joint),
        0x413 => Spawn::of(particle(0x37), Joint),
        0x414 => Spawn::of(particle(0xE1), Joint),
        0x416 => p(particle(0x196)),
        0x41C => p(particle(0x5D)),
        0x41D => p(model(0xF)),
        0x41F => p(particle(0x5C)),
        0x421 => p(particle(0x3F)),
        0x422 => Spawn::of(particle(0x5B), Joint),
        0x423 => Spawn::of(model(1), Joint).floor(),
        0x424 => Spawn::of(model(2), Joint).floor(),
        0x425 => p(particle(0x7E)),
        0x426 => p(particle(0x7F)),
        0x428 => Spawn::of(particle(0xCA), Joint).size(Size::Attribute(0x168)),
        0x429 => Spawn::of(particle(0xCE), Joint).size(Size::Attribute(0x168)),
        0x42A => Spawn::of(particle(0xCF), Joint).size(Size::Attribute(0x168)),
        0x438 => Spawn::of(model(0x22), Joint)
            .facing(Facing::Facing)
            .size(Size::FighterAttribute(0x144)),
        0x446 => Spawn::of(particle(0x1B), JointPlus).lifetime(0x16),
        0x448 => Spawn::of(particle(0x92), JointPlus).lifetime(0xB4),
        0x44B => p(particle(0x237)),
        0x487 => Spawn::of(model(0x7D2), JointTurning).size(Size::Fighter),
        0x495 => Spawn::of(model(0x138B), Joint)
            .facing(Facing::Facing)
            .size(Size::Fighter),
        0x4C1 => pikachu(0x1B59),
        0x4C2 => pikachu(0x1B5A),
        0x4C4 => pikachu(0x1B5B),
        0x4C5 => pikachu(0x1B5C),
        // the star where Kirby touches something
        0x49E => p(particle(0x206)),
        0x4D1 => Spawn::of(particle(0x64), Joint),
        0x4D9 => p(model(0x2EE0)).facing(Facing::Facing).size(Size::Fighter),
        0x4E1 => Spawn::of(model(0x32C9), JointAbove),
        0x4E2 => p(model(0x32CA)),
        0x4E3 => p(particle(0x18A)),
        0x4E4 => p(particle(0x194)),
        0x4E5 => Spawn::of(particle(0x17D), Joint),
        0x4E6 => Spawn::of(particle(0x17E), Joint),
        0x4FE => Spawn::of(model(0x426C), Joint),
        0x500 => Spawn::of(model(0x426D), TransN).size(Size::Fighter),
        0x501 => Spawn::of(model(0x426E), TransN)
            .facing(Facing::Facing)
            .size(Size::Fighter)
            .lifetime(6),
        0x502 => Spawn::of(particle(0x1A6), Joint),
        _ => return Vec::new(),
    };
    vec![one]
}

/// Pikachu's and Pichu's: on the joint, sized as the fighter, turned its way every frame and
/// along the floor.
const fn pikachu(id: u32) -> Spawn {
    Spawn::of(model(id), Anchor::Joint)
        .facing(Facing::Follow)
        .floor()
        .size(Size::Fighter)
}

/// The game's effect files, by their place in its list (`efAsync_DatEntries`): the common file,
/// then one per fighter and Kirby's copies of the others' abilities.
const FILES: &[(usize, &str)] = &[
    (0, "EfCoData.dat"),
    (1, "EfMrData.dat"),
    (2, "EfSsData.dat"),
    (3, "EfFxData.dat"),
    (4, "EfCaData.dat"),
    (5, "EfKbData.dat"),
    (6, "EfLkData.dat"),
    (7, "EfPkData.dat"),
    (8, "EfDkData.dat"),
    (9, "EfYsData.dat"),
    (10, "EfNsData.dat"),
    (11, "EfPrData.dat"),
    (12, "EfKpData.dat"),
    (13, "EfMtData.dat"),
    (14, "EfIcData.dat"),
    (15, "EfPeData.dat"),
    (16, "EfMsData.dat"),
    (17, "EfZdData.dat"),
    (18, "EfLgData.dat"),
    (19, "EfGnData.dat"),
    (20, "EfKbMs.dat"),
    (21, "EfKbZd.dat"),
    (32, "EfKbMr.dat"),
    (33, "EfKbFx.dat"),
    (34, "EfKbSs.dat"),
    (36, "EfKbPk.dat"),
    (37, "EfKbLg.dat"),
    (38, "EfKbCa.dat"),
    (39, "EfKbDk.dat"),
    (41, "EfKbKp.dat"),
    (46, "EfKbIc.dat"),
    (47, "EfKbGn.dat"),
    (48, "EfKbFe.dat"),
    (49, "EfFeData.dat"),
];

/// The effect file at place `index` of the game's list.
pub fn file_name(index: usize) -> Option<&'static str> {
    FILES.iter().find(|(i, _)| *i == index).map(|(_, n)| *n)
}

/// The place in the game's list of fighter `code`'s own effect file (clones share their
/// original's: Falco Fox's, Pichu Pikachu's; Sheik Zelda's; Game & Watch has none).
pub fn fighter_file(code: &str) -> Option<usize> {
    Some(match code {
        "Mr" | "Dr" => 1,
        "Ss" => 2,
        "Fx" | "Fc" => 3,
        "Ca" => 4,
        "Kb" => 5,
        "Lk" | "Cl" => 6,
        "Pk" | "Pc" => 7,
        "Dk" => 8,
        "Ys" => 9,
        "Ns" => 10,
        "Pr" => 11,
        "Kp" => 12,
        "Mt" => 13,
        "Pp" | "Nn" => 14,
        "Pe" => 15,
        "Ms" => 16,
        "Zd" | "Sk" => 17,
        "Lg" => 18,
        "Gn" => 19,
        "Fe" => 49,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn low_ids_are_common_generators_at_the_scripts_point() {
        assert_eq!(spawns(416), vec![Spawn::of(particle(416), Anchor::Point)]);
        assert_eq!(spawns(30_005)[0].thing, Thing::Generator(30_005));
    }

    #[test]
    fn the_common_ids_start_what_the_game_starts() {
        // a dash's dust: model 5, turned the fighter's way and along the floor
        let dash = spawns(0x3FF);
        assert_eq!(dash[0].thing, Thing::Model { file: 0, index: 5 });
        assert_eq!(dash[0].facing, Facing::Facing);
        assert!(dash[0].floor);
        // a landing: model 24; a wavedash's: generator 60
        assert_eq!(spawns(0x404)[0].thing, Thing::Model { file: 0, index: 24 });
        assert_eq!(spawns(0x407)[0].thing, Thing::Generator(60));
        // on the joint, following it
        assert_eq!(spawns(0x422)[0].anchor, Anchor::Joint);
        // two at once, the second turned round when the fighter faces right
        let ice = spawns(0x3ED);
        assert_eq!(ice.len(), 2);
        assert_eq!(ice[1].facing.turn(-1.0), 0.0);
        assert!((ice[1].facing.turn(1.0).abs() - std::f32::consts::PI).abs() < 1e-6);
        assert!(!ice[1].facing.mirrors(1.0));
        assert!(Facing::Reversed.mirrors(1.0) && Facing::Facing.mirrors(-1.0));
    }

    #[test]
    fn fighter_files_are_named_by_their_place_in_the_list() {
        assert_eq!(spawns(0x4C1)[0].thing, Thing::Model { file: 7, index: 1 });
        assert_eq!(file_name(7), Some("EfPkData.dat"));
        assert_eq!(fighter_file("Pc"), Some(7));
        assert_eq!(file_name(fighter_file("Fe").unwrap()), Some("EfFeData.dat"));
        assert_eq!(fighter_file("Gw"), None);
        assert_eq!(file_name(30), None);
    }

    #[test]
    fn shakes_and_unknown_ids_show_nothing() {
        for id in [0x513, 0x514, 0x515, 0x43A, 65_000] {
            assert!(spawns(id).is_empty(), "{id:#x}");
        }
    }
}
