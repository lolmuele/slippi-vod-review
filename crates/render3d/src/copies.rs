//! What Kirby wears once he has swallowed someone.
//!
//! Each fighter's copy has a data file of its own (`PlKbCpFx.dat`), in one of two shapes (from
//! the Melee decompilation, `ftKirby/ftkirby.c`; our own code):
//!
//! - most are a model of their own that sits on Kirby's joint 6, as Jigglypuff's costumes' hats
//!   do ([`crate::accessory`]);
//! - Donkey Kong's, Jigglypuff's, Mewtwo's, Falco's and Mr. Game & Watch's take the place of
//!   Kirby's body. Their model is in a file per costume (`PlKbNrCpFc.dat`), on Kirby's own joints
//!   and a few that his model leaves out.
//!
//! While he is a stone neither shows.

use crate::LoadError;
use crate::accessory::{Accessory, Worn};
use crate::actions::ActionTable;
use crate::anim::{Animation, Srt, rest_pose};
use crate::costume::costume_code;
use crate::fighter::{FighterData, FighterModel};
use crate::held::{L_THUMB, R_THUMB};
use crate::hsd::archive::HsdError;
use crate::hsd::scene::{JointTree, load_joint};
use crate::iso::GameFiles;
use crate::model::{PreparedModel, Textures, WorldMesh};
use crate::pose::srt_matrix;
use crate::sway::{Chains, Sway};
use crate::thrown::{PartMap, apply};
use crate::wardrobe::Faces;
use glam::Mat4;
use std::collections::HashSet;

/// Kirby's file code.
pub const KIRBY: &str = "Kb";

/// The options of his first mesh group that are the shapes of a stone.
const STONES: std::ops::RangeInclusive<i8> = 2..=6;

/// The fighters whose copy takes the place of Kirby's body.
fn is_body(code: &str) -> bool {
    matches!(code, "Dk" | "Pr" | "Mt" | "Fc" | "Gw")
}

/// The fighter whose move Kirby's own state `state` is (`ftKb_MS_MrSpecialN` on).
pub fn move_of(state: u16) -> Option<&'static str> {
    const FIRST: [(u16, &str); 27] = [
        (399, "Mr"),
        (401, "Lk"),
        (407, "Ss"),
        (413, "Ys"),
        (423, "Fx"),
        (429, "Pk"),
        (431, "Lg"),
        (433, "Ca"),
        (435, "Ns"),
        (443, "Kp"),
        (449, "Pe"),
        (453, "Pp"),
        (455, "Dk"),
        (465, "Zd"),
        (467, "Sk"),
        (475, "Pr"),
        (492, "Ms"),
        (500, "Mt"),
        (510, "Gw"),
        (512, "Dr"),
        (514, "Cl"),
        (520, "Fc"),
        (526, "Pc"),
        (528, "Gn"),
        (530, "Fe"),
        (538, "Kp"),
        (544, ""),
    ];
    let i = FIRST.partition_point(|(first, _)| *first <= state);
    let (_, code) = FIRST.get(i.checked_sub(1)?)?;
    (!code.is_empty()).then_some(code)
}

/// Kirby's states of the moves he holds something of the other fighter's in: Marth's and Roy's
/// swords, the Ice Climbers' hammer.
pub(crate) fn has_tool(state: u16) -> bool {
    matches!(state, 453 | 454 | 492..=499 | 530..=537)
}

/// Where the swinging parts of a copy are in its file: the entry of its list from +0xC on
/// (`ftCo_8009D074` to `ftCo_8009DB50`).
fn hangs(code: &str) -> Option<u32> {
    Some(match code {
        "Zd" => 0,
        "Kp" | "Ms" | "Fe" => 1,
        "Lk" | "Cl" | "Pk" | "Pc" | "Sk" => 2,
        "Pr" => 3,
        "Mt" => 4,
        _ => return None,
    })
}

/// What he holds in the copied move, and in which of the game's common joints: the entry of the
/// same list.
fn tool(code: &str) -> Option<(u32, u8)> {
    match code {
        "Ms" | "Fe" => Some((0, R_THUMB)),
        "Pp" => Some((1, L_THUMB)),
        _ => None,
    }
}

/// A copy that takes the place of his body.
#[derive(Clone, Debug)]
struct Body {
    tree: JointTree,
    prepared: PreparedModel,
    rest: Vec<Srt>,
    /// Kirby's joint each of its joints is, `None` for one of its own.
    whose: Vec<Option<usize>>,
    faces: Faces,
    chains: Chains,
}

#[derive(Clone, Debug)]
enum Look {
    Hat(Box<Accessory>),
    Body(Box<Body>),
}

/// One fighter's copy, decoded once for posing. Its textures are among Kirby's.
#[derive(Clone, Debug)]
pub struct Copy {
    /// The file code of the fighter.
    pub code: String,
    look: Look,
    /// What he holds in its move, and the joint it is on.
    tool: Option<(Accessory, usize)>,
}

/// What of a copy is seen on a frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Seen<'a> {
    /// The picture on each of the face's places.
    pub faces: &'a [f32],
    /// The animation his body plays, and its frame.
    pub animation: Option<(&'a Animation, f32)>,
    pub sway: Option<&'a Sway>,
    /// The hat or body, and what he holds.
    pub look: bool,
    pub tool: bool,
}

impl Copy {
    /// The copy of fighter `code` for a Kirby in costume `costume`, whose joints are as `parts`
    /// says.
    pub fn load(
        files: &mut GameFiles,
        code: &str,
        costume: u8,
        parts: Option<&PartMap>,
        textures: &mut Textures,
    ) -> Result<Copy, LoadError> {
        let name = format!("PlKbCp{code}.dat");
        let data = FighterData::load(files, &name)?;
        let bad = |file: &str| {
            let file = file.to_owned();
            move |source| LoadError::Damaged { file, source }
        };
        let look = if is_body(code) {
            // (Mr. Game & Watch's has one file for all)
            let of = |c: u8| format!("PlKb{}Cp{code}.dat", costume_code(KIRBY, c));
            let (model_name, model) = match FighterModel::load(files, &of(costume)) {
                Ok(m) => (of(costume), m),
                Err(_) => (of(0), FighterModel::load(files, &of(0))?),
            };
            let body = Body::read(&data, model, code, costume, parts, textures);
            Look::Body(Box::new(body.map_err(bad(&model_name))?))
        } else {
            Look::Hat(Box::new(hat(&data, code, textures).map_err(bad(&name))?))
        };
        let held = |(entry, joint): (u32, u8)| -> Result<Option<(Accessory, usize)>, HsdError> {
            let a = &data.archive;
            let at = a.ptr(data.root() + LIST + 4 * entry)?;
            let joint = parts.and_then(|p| p.joints.get(usize::from(joint)).copied().flatten());
            let (Some(at), Some(joint)) = (at, joint) else {
                return Ok(None);
            };
            let tool = Accessory::new(a, load_joint(a, at)?, &HashSet::new(), textures)?;
            Ok(Some((tool, usize::from(joint))))
        };
        Ok(Copy {
            code: code.to_owned(),
            look,
            tool: tool(code).map_or(Ok(None), held).map_err(bad(&name))?,
        })
    }

    /// Whether Kirby's own body goes while he has it.
    pub fn is_body(&self) -> bool {
        matches!(self.look, Look::Body(_))
    }

    /// Whether it shows on a Kirby whose first mesh group shows option `body`, and whose scripts
    /// took his hat off (`bare`): a stone has neither.
    pub(crate) fn shows(&self, body: Option<i8>, bare: bool) -> bool {
        match self.look {
            Look::Hat(_) => !bare,
            Look::Body(_) => !body.is_some_and(|b| STONES.contains(&b)),
        }
    }

    /// How it is on a Kirby posed as `joints` by `animation` at that frame.
    pub(crate) fn worn(&self, joints: &[Mat4], animation: Option<(&Animation, f32)>) -> Option<Worn<'_>> {
        match &self.look {
            Look::Hat(h) => h.worn(joints),
            Look::Body(b) => {
                let own = b.moved(animation);
                Some(Worn {
                    tree: &b.tree,
                    chains: &b.chains,
                    world: b.place(joints, &own),
                    joints: own,
                })
            }
        }
    }

    /// Its meshes on a Kirby posed as `joints`; empty ones for what isn't seen, so that the list
    /// stays the same.
    pub(crate) fn pose(&self, joints: &[Mat4], seen: Seen) -> Vec<WorldMesh> {
        let mut out = match &self.look {
            Look::Hat(h) if seen.look => h.pose(joints, seen.sway),
            Look::Hat(h) => h.none(),
            Look::Body(b) if seen.look => {
                let mut own = b.moved(seen.animation);
                if let Some(s) = seen.sway {
                    b.chains.dress(s, &b.tree, &mut own);
                }
                let mut meshes = b.prepared.pose(&b.tree, &b.place(joints, &own));
                for m in &mut meshes {
                    m.material = b.faces.on(m.dobj, m.material, seen.faces);
                }
                meshes
            }
            Look::Body(b) => b.prepared.meshes.iter().map(WorldMesh::empty).collect(),
        };
        if let Some((t, joint)) = &self.tool {
            let at = joints.get(*joint).filter(|_| seen.tool);
            out.extend(at.map_or_else(|| t.none(), |at| t.pose_at(*at, None)));
        }
        out
    }
}

/// A copy's list of whatever else it needs, in its file.
const LIST: u32 = 0x0c;

/// The chains of the copy in `data`.
fn chains(
    data: &FighterData,
    code: &str,
    tree: &JointTree,
    joint: &dyn Fn(usize) -> Option<usize>,
) -> Result<Chains, HsdError> {
    let a = &data.archive;
    let at = hangs(code).map_or(Ok(None), |k| a.ptr(data.root() + LIST + 4 * k))?;
    Ok(at.map_or_else(Chains::default, |at| {
        Chains::worn(a, at, 0..a.u32(at).unwrap_or(0), tree, joint)
    }))
}

fn hat(data: &FighterData, code: &str, textures: &mut Textures) -> Result<Accessory, HsdError> {
    let (a, root) = (&data.archive, data.root());
    let joint = a
        .ptr(root)?
        .ok_or_else(|| HsdError::Malformed("a copy without a model".into()))?;
    let tree = load_joint(a, joint)?;
    let hidden = data
        .visibility_at(root + 4, 0, 0x08)?
        .map(|v| v.never_shown())
        .unwrap_or_default();
    let chains = chains(data, code, &tree, &|j| Some(j))?;
    let mut hat = Accessory::new(a, tree, &hidden, textures)?;
    hat.chains = chains;
    Ok(hat)
}

impl Body {
    fn read(
        data: &FighterData,
        model: FighterModel,
        code: &str,
        costume: u8,
        parts: Option<&PartMap>,
        textures: &mut Textures,
    ) -> Result<Body, HsdError> {
        let (a, root) = (&data.archive, data.root());
        let hidden = match data.visibility_at(root, usize::from(costume), 0x0c)? {
            Some(v) => Some(v),
            None => data.visibility_at(root, 0, 0x0c)?,
        };
        let hidden = hidden.map(|v| v.never_shown()).unwrap_or_default();
        let mut prepared = model.prepare(&hidden, textures)?;
        if code == crate::fighter::GAME_WATCH
            && let (Some(shells), Some(colours)) = (a.ptr(root + 0x18)?, a.ptr(root + 0x1c)?)
        {
            let shells: HashSet<usize> = data
                .groups(shells, None)?
                .into_iter()
                .flatten()
                .flatten()
                .map(usize::from)
                .collect();
            prepared.outline(&|m| shells.contains(&m.dobj));
            let rgba = |at: u32| -> Result<[f32; 4], HsdError> {
                let b = a.bytes(at, 4)?;
                Ok(std::array::from_fn(|i| {
                    f32::from(b.get(i).copied().unwrap_or(255)) / 255.0
                }))
            };
            let paint = (rgba(colours + 4)?, rgba(colours + 8)?);
            prepared.meshes.iter_mut().for_each(|m| m.material.paint(paint));
        }
        let faces = Faces::read(a, root, &model, costume, textures).unwrap_or_default();
        let (whose, of_part) = own_joints(model.tree.joints.len(), a.u32(root + 0x10)?, parts);
        let chains = chains(data, code, &model.tree, &|p| of_part.iter().position(|q| *q == p))?;
        Ok(Body {
            rest: rest_pose(&model.tree),
            tree: model.tree,
            prepared,
            whose,
            faces,
            chains,
        })
    }

    /// Its joints' values, those of its own as `animation` has them.
    fn moved(&self, animation: Option<(&Animation, f32)>) -> Vec<Srt> {
        let mut out = self.rest.clone();
        if let Some((a, frame)) = animation {
            let own = out.iter_mut().zip(&self.whose).filter(|(_, w)| w.is_none());
            for ((s, _), tracks) in own.zip(&a.more) {
                apply(s, tracks, frame);
            }
        }
        out
    }

    /// Where its joints are on a Kirby posed as `joints`, its own ones having the values `srt`.
    fn place(&self, joints: &[Mat4], srt: &[Srt]) -> Vec<Mat4> {
        let mut world: Vec<Mat4> = Vec::with_capacity(self.whose.len());
        for (i, j) in self.tree.joints.iter().enumerate() {
            let kirbys = self.whose.get(i).copied().flatten().and_then(|k| joints.get(k));
            world.push(match kirbys {
                Some(&m) => m,
                None => {
                    let parent = j.parent.and_then(|p| world.get(p)).or(joints.first());
                    let own = srt.get(i).map_or(Mat4::IDENTITY, srt_matrix);
                    parent.copied().unwrap_or(Mat4::IDENTITY) * own
                }
            });
        }
        world
    }
}

/// The extra parts an action's animation has nodes for (`ftAnim_8006F628`), as a copy's `more`.
fn more_parts(flags: u32) -> u32 {
    flags >> 9 & 0x1fff
}

/// Take the tracks of the parts Kirby's own model leaves out from between the others: the
/// animations of the copies that replace his body have them.
pub(crate) fn set_apart(anims: &mut [Animation], actions: &ActionTable, parts: &PartMap) {
    for a in anims {
        let entry = actions
            .entries
            .iter()
            .find(|e| e.has_animation() && e.offset == a.offset);
        let more = entry.map_or(0, |e| more_parts(e.flags));
        if more == 0 {
            continue;
        }
        let (whose, _) = own_joints(a.tree.nodes.len(), more, Some(parts));
        let nodes = std::mem::take(&mut a.tree.nodes);
        for (i, node) in nodes.into_iter().enumerate() {
            match whose.get(i) {
                Some(None) => a.more.push(node),
                _ => a.tree.nodes.push(node),
            }
        }
    }
}

/// Which of Kirby's joints each of the `n` joints of a copy's body is: his own in order, with
/// those between that his model leaves out ([`PartMap::gaps`]) and the bits of `more` add; and
/// each one's part number.
fn own_joints(n: usize, more: u32, parts: Option<&PartMap>) -> (Vec<Option<usize>>, Vec<usize>) {
    let Some(parts) = parts else {
        return ((0..n).map(Some).collect(), (0..n).collect());
    };
    let added: Vec<usize> = parts
        .gaps
        .iter()
        .enumerate()
        .filter(|(i, _)| *i < 32 && more >> i & 1 != 0)
        .map(|(_, &p)| usize::from(p))
        .collect();
    (0..=usize::from(u8::MAX))
        .filter_map(|p| match parts.joint_of_part(p) {
            Some(j) => Some((Some(j), p)),
            None => added.contains(&p).then_some((None, p)),
        })
        .take(n)
        .unzip()
}

/// The action states of a fighter Kirby breathes in, and of one coming out of him or of his star.
pub const BREATHED_IN: u16 = 288;
pub const LET_OUT: u16 = 292;

/// How Kirby's mouth shrinks those he breathes in, from his own attributes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mouth {
    /// Where it is, from his place: the way he faces, and up (+0x38).
    at: [f32; 2],
    /// How near they begin to shrink (+0x40), and by how much at most (+0x44).
    near: f32,
    shrink: f32,
    /// How many frames they take to grow back: a count (+0x70), and what of it a frame takes
    /// (+0x64).
    growing: f32,
}

impl Mouth {
    /// Read with `attribute(offset)`.
    pub fn read(attribute: impl Fn(u16) -> Option<f32>) -> Option<Mouth> {
        Some(Mouth {
            at: [attribute(0x38)?, attribute(0x3c)?],
            near: attribute(0x40)?,
            shrink: attribute(0x44)?.clamp(0.0, 1.0),
            growing: (attribute(0x70)? / attribute(0x64)?).max(1.0),
        })
    }

    /// The size of somebody at `them` whom Kirby, at `kirby` and facing `facing`, breathes in
    /// (`ftCo_800BD39C`).
    pub fn sucked(&self, kirby: [f32; 2], facing: f32, them: [f32; 2]) -> f32 {
        let far = (them[0] - kirby[0] - self.at[0] * facing).hypot(them[1] - kirby[1] - self.at[1]);
        if far < self.near {
            1.0 - self.shrink + self.shrink * far / self.near
        } else {
            1.0
        }
    }

    /// The size of somebody `frames` after coming out (`ftCo_800BE6AC`).
    pub fn grown(&self, frames: f32) -> f32 {
        1.0 - self.shrink + self.shrink * (frames / self.growing).clamp(0.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fighter::FighterAssets;

    #[test]
    fn those_breathed_in_shrink_and_grow_back() {
        let own = |o| match o {
            0x38 => Some(4.0),
            0x3c => Some(3.0),
            0x40 => Some(10.0),
            0x44 => Some(0.8),
            0x64 => Some(2.0),
            0x70 => Some(20.0),
            _ => None,
        };
        let m = Mouth::read(own).unwrap();
        // far away, half way, and in the mouth of one facing left
        assert_eq!(m.sucked([0.0, 0.0], -1.0, [-30.0, 3.0]), 1.0);
        assert!((m.sucked([0.0, 0.0], -1.0, [-9.0, 3.0]) - 0.6).abs() < 1e-6);
        assert!((m.sucked([0.0, 0.0], -1.0, [-4.0, 3.0]) - 0.2).abs() < 1e-6);
        assert!((m.grown(0.0) - 0.2).abs() < 1e-6 && (m.grown(5.0) - 0.6).abs() < 1e-6);
        assert_eq!(m.grown(40.0), 1.0);
        assert_eq!(Mouth::read(|_| None), None);
    }

    #[test]
    fn states_say_whose_move_they_are() {
        assert_eq!(move_of(398), None);
        assert_eq!(move_of(399), Some("Mr"));
        assert_eq!(move_of(400), Some("Mr"));
        assert_eq!(move_of(401), Some("Lk"));
        assert_eq!(move_of(491), Some("Pr"));
        assert_eq!(move_of(525), Some("Fc"));
        assert_eq!(move_of(543), Some("Kp"));
        assert_eq!(move_of(544), None);
    }

    #[test]
    fn a_copys_animation_gives_its_own_parts_apart() {
        use crate::actions::ActionEntry;
        use crate::anim::FigaTree;
        let parts = PartMap {
            joints: [None; crate::thrown::PARTS],
            gaps: vec![1],
        };
        let track = |start| crate::anim::Track {
            kind: 0,
            start,
            keys: Vec::new(),
        };
        let mut anims = [0, 0x20].map(|offset| Animation {
            name: String::new(),
            tree: FigaTree {
                nodes: vec![vec![track(0.0)], vec![track(1.0)], vec![track(2.0)]],
                frame_count: 1.0,
            },
            offset,
            more: Vec::new(),
        });
        let entry = |offset, flags| ActionEntry {
            symbol: Some("a".into()),
            offset,
            size: 1,
            flags,
        };
        let table = ActionTable {
            entries: vec![entry(0, 0x20_0004), entry(0x20, 0x0204)],
        };
        set_apart(&mut anims, &table, &parts);
        assert_eq!((anims[0].tree.nodes.len(), anims[0].more.len()), (3, 0));
        assert_eq!(anims[1].tree.nodes, [vec![track(0.0)], vec![track(2.0)]]);
        assert_eq!(anims[1].more, [vec![track(1.0)]]);
    }

    #[test]
    fn a_body_takes_kirbys_joints_and_adds_some() {
        let parts = PartMap {
            joints: [None; crate::thrown::PARTS],
            gaps: vec![2, 4],
        };
        // parts 0, 1, 3, 5, 6 are Kirby's joints 0 to 4; part 4 is added
        assert_eq!(
            own_joints(6, 0b10, Some(&parts)),
            (
                vec![Some(0), Some(1), Some(2), None, Some(3), Some(4)],
                vec![0, 1, 3, 4, 5, 6]
            )
        );
        assert_eq!(own_joints(3, 0, Some(&parts)).0, [Some(0), Some(1), Some(2)]);
        assert_eq!(own_joints(2, 7, None).0, [Some(0), Some(1)]);
    }

    /// Every copy from `SVR_MELEE_ISO`; skipped (passes) without it.
    #[test]
    fn every_copy_loads_when_available() {
        let Some(mut files) = GameFiles::from_env() else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        let codes = [
            "Mr", "Lk", "Ss", "Ys", "Fx", "Pk", "Lg", "Ca", "Ns", "Kp", "Pe", "Pp", "Dk", "Zd", "Sk", "Pr",
            "Ms", "Mt", "Gw", "Dr", "Cl", "Fc", "Pc", "Gn", "Fe",
        ];
        let mut k = FighterAssets::load_costume(&mut files, KIRBY, 1).unwrap();
        let failed = k.add_copies(&mut files, codes);
        assert!(failed.is_empty(), "{failed:?}");
        let plain = k.wardrobe.plain();
        let joints = k.pose_joints(14, 0.0, false, Mat4::IDENTITY).0;
        let bare = k.posed(joints.clone(), None, true, &plain, None);
        let shown = |p: &crate::fighter::Posed, r: std::ops::Range<usize>| {
            r.filter(|&i| p.visible[i] && !p.meshes[i].indices.is_empty())
                .count()
        };
        let own = shown(&bare, 0..bare.body);
        for (i, c) in codes.iter().enumerate() {
            let worn = crate::wardrobe::Worn {
                copy: u8::try_from(i).ok(),
                ..plain.clone()
            };
            let p = k.posed(joints.clone(), None, true, &worn, None);
            assert_eq!(p.meshes.len(), bare.meshes.len(), "{c}");
            assert!(shown(&p, p.body..p.meshes.len()) > 0, "{c}");
            assert_eq!(shown(&p, 0..p.body) < own, is_body(c), "{c}");
            // a stone has none
            let stone = crate::wardrobe::Worn {
                groups: vec![2, -1],
                bare: true,
                ..worn.clone()
            };
            let q = k.posed(joints.clone(), None, true, &stone, None);
            assert_eq!(shown(&q, q.body..q.meshes.len()), 0, "{c}");
            // about on him
            for m in p.meshes[p.body..].iter().flat_map(|m| m.pos.as_chunks::<3>().0) {
                assert!(m.iter().all(|x| x.abs() < 25.0), "{c}: {m:?}");
            }
        }
    }
}
