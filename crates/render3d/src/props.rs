//! The models a fighter's code sets beside it, one at a time (the game's `x20A0_accessory`; from
//! the Melee decompilation, `ft_0D4D.c`, `ft_0C31.c`, `ftCo_YoshiEgg.c`, `ftCo_ThrownKirby.c`; our
//! own code): the platform it comes back on, the stand it appears on at the start, the egg Yoshi
//! laid it in, the star Kirby spat it out as and the Grapple Beam Samus throws with
//! (`ftSs_Init_CreateThrowGrappleBeam`).

use crate::LoadError;
use crate::anim::{Srt, rest_pose};
use crate::effects::{Changes, EffectModel, PosedEffect, PreparedEffect};
use crate::fighter::FighterAssets;
use crate::hsd::aobj::{load_anim_joint, load_mat_anim_joint};
use crate::hsd::archive::{Archive, HsdError, Result};
use crate::hsd::scene::load_joint;
use crate::iso::GameFiles;
use crate::model::{Textures, WorldMesh};
use crate::pose::pose;
use crate::status::{ENTRY_END, ENTRY_START};
use crate::thrown::COMMON_FILE;
use glam::{Mat4, Vec3};

/// Which of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Platform,
    Stand,
    Egg,
    Star,
    /// The Grapple Beam in a throw: forward, back, up, down.
    Beam(u8),
}

/// The fighter's attribute of each one's size.
const PLATFORM_SIZE: u16 = 0x160;
const STAND_SIZE: u16 = 0x110;
const EGG_SIZE: u16 = 0xBC;
const STAR_SIZE: u16 = 0xDC;

/// Where the fighters' common file names the platform and the stand (`ftLoadCommonData`), and a
/// fighter's file its own things (`ftData` +0x48): the third of Yoshi's is the egg, the fourth of
/// Kirby's the star, the fifth of Samus's her beam.
const PLATFORM: u32 = 0x20;
const STAND: u32 = 0x40;
const THINGS: u32 = 0x48;
const EGG: (&str, u32) = ("PlYs.dat", 3);
const STAR: (&str, u32) = ("PlKb.dat", 4);
const BEAM: (&str, u32) = ("PlSs.dat", 4);
/// Her first throw (`ThrowF`), and how many there are.
const THROW: u16 = 219;
const THROWS: u8 = 4;

/// Which beam she throws with in action `state`.
pub fn beam(state: u16) -> Option<Kind> {
    let n = u8::try_from(state.checked_sub(THROW)?).ok()?;
    (n < THROWS).then_some(Kind::Beam(n))
}

/// How the fighters come in, from `p_ftCommonData` (+0x6BC, +0x6C0, +0x6C4).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entrance {
    /// How many frames they grow for, and stay on the stand as it sinks.
    rise: f32,
    stay: f32,
    /// How tall they are at first.
    flat: f32,
}

impl Entrance {
    fn read(a: &Archive, common: u32) -> Option<Entrance> {
        let own = a.ptr(common).ok()??;
        let at = |o: u32| own.checked_add(o);
        let count = |o| Some(a.u32(at(o)?).ok()? as f32).filter(|n| (1.0..1000.0).contains(n));
        Some(Entrance {
            rise: count(0x6BC)?,
            stay: count(0x6C0)?,
            flat: a.f32(at(0x6C4)?).ok().filter(|v| (0.0..=1.0).contains(v))?,
        })
    }

    /// How tall a fighter of size `size` is, of its full height, `since` frames into `state`.
    pub fn height(&self, state: u16, since: f32, size: f32) -> f32 {
        if state != ENTRY_START || size <= 0.0 {
            return 1.0;
        }
        let flat = self.flat / size;
        flat + (1.0 - flat) * (since / self.rise).clamp(0.0, 1.0)
    }

    /// How tall the stand is then, of its full height (`None`: there is none).
    pub fn stand(&self, state: u16, since: f32) -> Option<f32> {
        match state {
            ENTRY_START => Some((since / self.rise).clamp(0.0, 1.0)),
            ENTRY_END => Some(((self.stay - since) / self.rise).clamp(0.0, 1.0)),
            _ => None,
        }
    }
}

/// How a fighter laid in an egg grows back in it, from Yoshi's own attributes (+0x1C, +0x20).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Growing {
    shrink: f32,
    frames: f32,
}

impl Growing {
    /// Its size and the egg's, of the full one, `since` frames after it was laid.
    pub fn size(&self, since: f32) -> f32 {
        1.0 - self.shrink + self.shrink * ((since + 1.0) / self.frames).clamp(0.0, 1.0)
    }
}

/// One of the models, decoded once.
#[derive(Debug)]
pub struct Prop {
    pub kind: Kind,
    model: PreparedEffect,
    pub textures: Textures,
    /// Undoes the place of the joint the game puts somewhere.
    undo: Mat4,
}

impl Prop {
    /// The model `joint` with the animations `anims`, each joint's the last of them that has one
    /// for it, and its materials' one.
    fn new(a: &Archive, kind: Kind, joint: u32, anims: &[u32], materials: Option<u32>) -> Result<Prop> {
        let tree = load_joint(a, joint)?;
        let mut merged = Vec::new();
        for &anim in anims {
            let own = load_anim_joint(a, anim)?;
            merged.resize_with(own.len().max(merged.len()), || None);
            for (to, from) in merged.iter_mut().zip(own) {
                *to = from.or(to.take());
            }
        }
        let mat_anims = materials.map(|m| load_mat_anim_joint(a, m)).transpose()?;
        // (the egg by its first joint inside; the platform's own place is nowhere)
        let held = usize::from(kind == Kind::Egg);
        let undo = match kind {
            Kind::Platform | Kind::Beam(_) => Mat4::IDENTITY,
            _ => pose(&tree, &rest_pose(&tree), Mat4::IDENTITY)
                .get(held)
                .map_or(Mat4::IDENTITY, |m| Mat4::from_translation(-m.w_axis.truncate())),
        };
        let model = EffectModel {
            index: 0,
            // (until the fighter leaves it)
            frames: 0.0,
            tree,
            anims: merged,
            mat_anims: mat_anims.unwrap_or_default(),
            emits: Vec::new(),
        };
        let mut textures = Textures::default();
        let model = PreparedEffect::new(a, model, &mut textures)?;
        Ok(Prop {
            kind,
            model,
            textures,
            undo,
        })
    }

    /// It `to` a place, `age` frames after it appeared. What of a beam doesn't go round and round
    /// goes on with the throw, which is `action` frames in.
    pub fn pose(&self, to: Mat4, age: f32, action: f32) -> PosedEffect {
        let anims = &self.model.model.anims;
        let once = |j: usize| {
            anims
                .get(j)
                .and_then(Option::as_ref)
                .is_some_and(|a| !a.looping())
        };
        let with_throw = |j: usize| (matches!(self.kind, Kind::Beam(_)) && once(j)).then_some(action);
        // (the beam's first joint is put on the hand whatever its own animation says)
        let first = |j: usize, s: &mut Srt| {
            if j == 0 && matches!(self.kind, Kind::Beam(_)) {
                (s.rot, s.trans, s.scale) = ([0.0; 3], [0.0; 3], [1.0; 3]);
            }
        };
        let changes = Changes {
            joints: &first,
            clocks: &with_throw,
            ..Changes::default()
        };
        self.model.pose_with(age, to * self.undo, &changes)
    }

    /// Its meshes, for a renderer to set up.
    pub fn meshes(&self) -> Vec<WorldMesh> {
        self.model.pose(0.0, Mat4::IDENTITY).meshes
    }

    /// How big it is for fighter `f`.
    pub fn size(&self, f: &FighterAssets) -> f32 {
        let own = |o| f.attribute(o).filter(|s| *s > 0.0).unwrap_or(1.0);
        match self.kind {
            Kind::Platform => own(PLATFORM_SIZE),
            Kind::Stand => own(STAND_SIZE) * f.scale,
            Kind::Egg => own(EGG_SIZE),
            Kind::Star => own(STAR_SIZE),
            Kind::Beam(_) => f.scale,
        }
    }
}

/// Where something of `size` is that follows the joint `joint`: at its place, turned as it is.
pub fn on_joint(joint: Mat4, size: f32) -> Mat4 {
    let (_, turn, at) = joint.to_scale_rotation_translation();
    let to = Mat4::from_scale_rotation_translation(Vec3::splat(size), turn, at);
    if to.is_finite() {
        to
    } else {
        Mat4::from_translation(at)
    }
}

/// All a game needs of them.
#[derive(Debug, Default)]
pub struct Props {
    pub all: Vec<Prop>,
    pub entrance: Option<Entrance>,
    pub growing: Option<Growing>,
}

impl Props {
    /// Those for a game among the fighters `codes`. What doesn't load is left out, and said why.
    pub fn load(files: &mut GameFiles, codes: &[&str]) -> (Props, Vec<LoadError>) {
        let mut out = Props::default();
        let mut errors = Vec::new();
        let mut read = |name: &str, out: &mut Props, parse: &dyn Fn(&[u8], &mut Props) -> Result<()>| {
            let done = files
                .read(name)
                .map_err(|e| LoadError::read(name, e))
                .and_then(|b| {
                    parse(&b, out).map_err(|source| LoadError::Damaged {
                        file: name.to_owned(),
                        source,
                    })
                });
            errors.extend(done.err());
        };
        read(COMMON_FILE, &mut out, &|b, out| out.common(b));
        if codes.contains(&"Ys") {
            read(EGG.0, &mut out, &|b, out| out.own(b, Kind::Egg, EGG.1));
        }
        if codes.contains(&"Kb") {
            read(STAR.0, &mut out, &|b, out| out.own(b, Kind::Star, STAR.1));
        }
        if codes.contains(&"Ss") {
            read(BEAM.0, &mut out, &|b, out| out.beams(b));
        }
        (out, errors)
    }

    pub fn get(&self, kind: Kind) -> Option<&Prop> {
        self.all.iter().find(|p| p.kind == kind)
    }

    fn common(&mut self, file: &[u8]) -> Result<()> {
        let a = Archive::parse(file)?;
        let missing = || HsdError::Malformed("no respawn platform".into());
        let root = a.public("ftLoadCommonData").ok_or_else(missing)?;
        self.entrance = Entrance::read(&a, root);
        let at = a.ptr(root.saturating_add(PLATFORM))?.ok_or_else(missing)?;
        let joint = a.ptr(at)?.ok_or_else(missing)?;
        let anim = a.ptr(at.saturating_add(4))?;
        self.all
            .push(Prop::new(&a, Kind::Platform, joint, anim.as_slice(), None)?);
        if let Some(joint) = a.ptr(root.saturating_add(STAND))? {
            self.all.push(Prop::new(&a, Kind::Stand, joint, &[], None)?);
        }
        Ok(())
    }

    /// Samus's beam: a model, a list with an animation for each throw, one for all of them and
    /// one of its materials.
    fn beams(&mut self, file: &[u8]) -> Result<()> {
        let data = crate::fighter::FighterData::parse(file)?;
        let missing = || HsdError::Malformed("Samus without her beam".into());
        let a = &data.archive;
        let at = |o: u32, n: u32| a.ptr(o.saturating_add(n))?.ok_or_else(missing);
        let own = at(at(data.root(), THINGS)?, 4 * BEAM.1)?;
        let (joint, throws, all, materials) = (at(own, 0)?, at(own, 4)?, at(own, 8)?, at(own, 12)?);
        for n in 0..THROWS {
            let anims = [all, at(throws, 4 * u32::from(n))?];
            let beam = Prop::new(a, Kind::Beam(n), joint, &anims, Some(materials))?;
            self.all.push(beam);
        }
        Ok(())
    }

    fn own(&mut self, file: &[u8], kind: Kind, nth: u32) -> Result<()> {
        let data = crate::fighter::FighterData::parse(file)?;
        let missing = || HsdError::Malformed("a fighter without its things".into());
        let a = &data.archive;
        let list = a.ptr(data.root().saturating_add(THINGS))?.ok_or_else(missing)?;
        let joint = a.ptr(list.saturating_add(4 * nth))?.ok_or_else(missing)?;
        self.all.push(Prop::new(a, kind, joint, &[], None)?);
        if kind == Kind::Egg {
            let own = data.special_attributes();
            let at = |o: usize| own.get(o / 4).copied().filter(|v| v.is_finite());
            self.growing = at(0x1C).zip(at(0x20)).map(|(shrink, frames)| Growing {
                shrink: shrink.clamp(0.0, 1.0),
                frames: frames.max(1.0),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_without_them_is_an_error() {
        assert!(Props::default().common(&[]).is_err());
        assert!(Props::default().own(&[], Kind::Egg, 3).is_err());
        let mut b = crate::hsd::archive::tests::Builder::default();
        let root = b.alloc(0x60);
        b.public("ftLoadCommonData", root);
        assert!(Props::default().common(&b.build()).is_err());
    }

    #[test]
    fn a_throw_has_its_beam() {
        assert_eq!((beam(219), beam(222)), (Some(Kind::Beam(0)), Some(Kind::Beam(3))));
        assert_eq!((beam(218), beam(223)), (None, None));
    }

    #[test]
    fn fighters_grow_as_they_come_in_and_the_stand_sinks() {
        let e = Entrance {
            rise: 30.0,
            stay: 30.0,
            flat: 0.01,
        };
        assert!((e.height(ENTRY_START, 0.0, 1.0) - 0.01).abs() < 1e-6);
        assert!((e.height(ENTRY_START, 15.0, 0.5) - 0.51).abs() < 1e-6);
        assert_eq!(e.height(ENTRY_END, 0.0, 1.0), 1.0);
        assert_eq!(e.stand(ENTRY_START, 15.0), Some(0.5));
        assert_eq!(e.stand(ENTRY_END, 0.0), Some(1.0));
        assert_eq!(e.stand(ENTRY_END, 30.0), Some(0.0));
        assert_eq!(e.stand(14, 0.0), None);
        let g = Growing {
            shrink: 0.5,
            frames: 20.0,
        };
        assert!((g.size(9.0) - 0.75).abs() < 1e-6 && g.size(40.0) == 1.0);
    }

    #[test]
    fn what_follows_a_joint_keeps_its_own_size() {
        let turn = Mat4::from_rotation_z(0.5);
        let joint =
            Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0)) * turn * Mat4::from_scale(Vec3::splat(4.0));
        let m = on_joint(joint, 2.0);
        assert!((m.transform_vector3(Vec3::X).length() - 2.0).abs() < 1e-5);
        assert!((m.transform_point3(Vec3::ZERO) - Vec3::new(1.0, 2.0, 3.0)).length() < 1e-5);
    }

    fn bounds(p: &PosedEffect) -> (Vec3, Vec3) {
        let points = p.meshes.iter().flat_map(|m| m.pos.as_chunks::<3>().0);
        points
            .map(|p| Vec3::from_array(*p))
            .fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(a, b), p| {
                (a.min(p), b.max(p))
            })
    }

    /// The real ones from `SVR_MELEE_ISO`; skipped (passes) without it.
    #[test]
    fn they_are_where_the_fighter_is_when_available() {
        let Some(mut files) = GameFiles::from_env() else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        let (props, errors) = Props::load(&mut files, &["Ys", "Kb", "Ss"]);
        assert!(errors.is_empty(), "{errors:?}");
        assert!(props.entrance.is_some() && props.growing.is_some());
        let fox = FighterAssets::load_costume(&mut files, "Fx", 0).unwrap();
        let feet = Vec3::new(10.0, 50.0, 0.0);
        let at = |kind, age| {
            let p = props.get(kind).unwrap();
            p.pose(
                Mat4::from_translation(feet) * Mat4::from_scale(Vec3::splat(p.size(&fox))),
                age,
                age,
            )
        };
        let shown = at(Kind::Platform, 25.0);
        let (low, high) = bounds(&shown);
        assert!(
            low.x < 5.0 && high.x > 15.0 && low.x > -10.0 && high.x < 30.0,
            "{low} {high}"
        );
        assert!(low.y < 50.0 && high.y < 60.0, "{low} {high}");
        // it moves
        let later = at(Kind::Platform, 40.0);
        assert!(
            shown
                .meshes
                .iter()
                .zip(&later.meshes)
                .any(|(a, b)| a.pos != b.pos)
        );
        // each throw has its own beam
        for n in 0..THROWS {
            let shown = at(Kind::Beam(n), 10.0);
            assert!(!shown.meshes.is_empty());
        }
        // the stand is right under the feet, the egg and the star around their joint
        let (low, high) = bounds(&at(Kind::Stand, 0.0));
        assert!(
            (high.y - 50.0).abs() < 0.6 && low.y > 45.0 && low.y < 49.5,
            "{low} {high}"
        );
        for kind in [Kind::Egg, Kind::Star] {
            let (low, high) = bounds(&at(kind, 0.0));
            assert!(
                low.x < 9.0 && high.x > 11.0 && high.y > 51.0,
                "{kind:?} {low} {high}"
            );
        }
    }
}
