//! Being thrown: the victim plays an animation that comes with the thrower.
//!
//! A thrower's action table has, at the indices the victim's throw states (`ThrownF`, ...) point
//! to, animations named `PlyTaro_Share_ACTION_T<Thrower>Throw<Dir>`: one node per *named part*
//! (`TopN`, `TransN`, `XRotN`, `YRotN`, `HipN`, ..., the 0x36 parts HSDLib's
//! `SBM_BoneLookupTable` lists), not per joint of any one model. `PlCo.dat` holds, per fighter
//! (by internal character id), the joint each named part is (`ftLoadCommonData` +0x10, HSDLib's
//! `BoneTables`), so the thrower's animation can be laid on any victim. HSDLib's script viewer
//! does the same for its throw dummy (`ScriptRenderer`: node `i` goes to the dummy's joint
//! `ThrowDummyLookup[i]`, which is Mario's table in `PlCo.dat`).
//!
//! Three fighters' tables count parts their model doesn't have (Kirby, Link, Young Link): their
//! table's part count is larger than the model's joint count, and `ftLoadCommonData` +0x14
//! (HSDLib's `SBM_PlCoFighterBoneExt`) lists as many 4-byte entries as there are missing joints.
//! Each entry's first byte is a part the model leaves out; the joints after it move up by one.
//! (Checked on the files: with that rule every part of every table lands inside its model, and
//! Link's `TransN` .. `RFoot` land on the same joints as everybody's.)

use crate::LoadError;
use crate::actions::{ROOT_MOTION, Source, StateAnimation};
use crate::anim::{Animation, Srt, Track, rest_pose, track};
use crate::fighter::FighterAssets;
use crate::hsd::archive::{Archive, Result};
use crate::iso::GameFiles;
use crate::motion::{COMMON_STATES, MotionTables};
use crate::pose::pose;
use crate::puppet::Puppet;
use glam::Mat4;

/// The common data file holding the part tables.
pub const COMMON_FILE: &str = "PlCo.dat";

/// How many named parts a table has (HSDLib's `SBM_BoneLookupTable`: `TopN` .. `Extra`).
pub const PARTS: usize = 0x36;

/// Named part 1, `TransN` (the joint root motion takes its place from).
pub const TRANS_N: usize = 1;
/// Named part 2, `XRotN` (what a held fighter hangs by).
const X_ROT_N: usize = 2;

/// File codes by internal character id (the Slippi spec's internal id list: Mario 0, Fox 1, ...,
/// Roy 26), which is the order of `PlCo.dat`'s tables.
pub const INTERNAL_CODES: [&str; 27] = [
    "Mr", "Fx", "Ca", "Dk", "Kb", "Kp", "Lk", "Sk", "Ns", "Pe", "Pp", "Nn", "Pk", "Ss", "Ys", "Pr", "Mt",
    "Lg", "Ms", "Zd", "Cl", "Dr", "Fc", "Pc", "Gw", "Gn", "Fe",
];

/// The internal character id of file code `code`.
pub fn internal_id(code: &str) -> Option<usize> {
    INTERNAL_CODES.iter().position(|c| *c == code)
}

/// One fighter's joint for each named part (`None`: the fighter has no such part).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartMap {
    pub joints: [Option<u8>; PARTS],
    /// The part numbers the model leaves out (filled from other models by the game,
    /// `ftParts_SetupParts`), so later parts are that many joints earlier.
    pub gaps: Vec<u8>,
}

impl PartMap {
    /// The table of internal character `internal` in `PlCo.dat` (`a`), with the parts its model
    /// leaves out taken out. `None` when the file has no table for it.
    pub fn parse(a: &Archive, internal: usize) -> Result<Option<PartMap>> {
        let Some(root) = a.public("ftLoadCommonData") else {
            return Ok(None);
        };
        let i = u32::try_from(internal).unwrap_or(u32::MAX).saturating_mul(4);
        let Some(tables) = a.ptr(root.saturating_add(0x10))? else {
            return Ok(None);
        };
        let Some(table) = a.ptr(tables.saturating_add(i))? else {
            return Ok(None);
        };
        let Some(parts) = a.ptr(table.saturating_add(4))? else {
            return Ok(None);
        };
        let bytes = a.bytes(parts, PARTS)?;
        let mut gaps = Vec::new();
        if let Some(ext) = a.ptr(root.saturating_add(0x14))?
            && let Some(mine) = a.ptr(ext.saturating_add(i))?
            && let Some(list) = a.ptr(mine)?
        {
            let n = a.i32(mine.saturating_add(4))?.clamp(0, 0xff) as u32;
            for k in 0..n {
                gaps.push(a.u8(list.saturating_add(k * 4))?);
            }
        }
        let mut joints = [None; PARTS];
        for (j, &p) in joints.iter_mut().zip(bytes) {
            *j = (p != 0xff && !gaps.contains(&p)).then(|| {
                let below = gaps.iter().filter(|&&g| g < p).count() as u8;
                p - below
            });
        }
        Ok(Some(PartMap { joints, gaps }))
    }

    /// The table of fighter `code`, read from the game's `PlCo.dat`.
    pub fn load(files: &mut GameFiles, code: &str) -> std::result::Result<Option<PartMap>, LoadError> {
        let Some(id) = internal_id(code) else {
            return Ok(None);
        };
        let file = files
            .read(COMMON_FILE)
            .map_err(|e| LoadError::read(COMMON_FILE, e))?;
        let damaged = |source| LoadError::Damaged {
            file: COMMON_FILE.to_owned(),
            source,
        };
        let a = Archive::parse(&file).map_err(damaged)?;
        PartMap::parse(&a, id).map_err(damaged)
    }

    /// Our joint of the game's part number `part` (its place in the fighter's parts list, as the
    /// data file's shield part is given); `None` for a part the model leaves out.
    pub fn joint_of_part(&self, part: usize) -> Option<usize> {
        let p = u8::try_from(part).ok()?;
        if self.gaps.contains(&p) {
            return None;
        }
        Some(part - self.gaps.iter().filter(|&&g| g < p).count())
    }

    /// The joint of named part `part`.
    pub fn joint(&self, part: usize) -> Option<usize> {
        self.joints.get(part).copied().flatten().map(usize::from)
    }
}

/// What a fighter needs to throw and to be thrown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Throws {
    /// This fighter's joints by named part (`None` without `PlCo.dat`).
    pub parts: Option<PartMap>,
    /// Per action state: the animation this fighter's throw plays on a victim in that state (an
    /// index into the fighter's animations and the entry's flags).
    pub victim: Vec<Option<StateAnimation>>,
}

impl Throws {
    /// The victim animations of fighter `code`: every state whose action-table entry (first
    /// source that has one, as [`crate::actions::ActionMap::build`] picks them) is a throw
    /// victim's.
    pub fn build(
        code: &str,
        parts: Option<PartMap>,
        motion: &MotionTables,
        anims: &[Animation],
        sources: &[Source],
    ) -> Throws {
        let n = usize::from(COMMON_STATES) + motion.own_states(code);
        let victim = (0..n)
            .map(|s| {
                let index = motion.animation_index(code, u16::try_from(s).ok()?)?;
                sources.iter().find_map(|src| {
                    let e = src.table.entries.get(index)?;
                    if !e.has_animation() || !e.is_throw_victim() {
                        return None;
                    }
                    let end = src.first.saturating_add(src.count).min(anims.len());
                    let i = anims
                        .get(src.first..end)?
                        .iter()
                        .position(|a| a.offset == e.offset)?;
                    Some(StateAnimation {
                        animation: src.first + i,
                        flags: e.flags,
                    })
                })
            })
            .collect();
        Throws { parts, victim }
    }

    /// Whether this fighter has an animation for a victim in state `state`.
    pub fn has_victim(&self, state: u16) -> bool {
        self.victim.get(usize::from(state)).is_some_and(Option::is_some)
    }
}

/// Lay one node's tracks at `frame` over `srt`.
pub(crate) fn apply(srt: &mut Srt, tracks: &[Track], frame: f32) {
    for t in tracks {
        let v = t.sample(frame);
        if !v.is_finite() {
            continue;
        }
        match t.kind {
            track::ROT_X => srt.rot[0] = v,
            track::ROT_Y => srt.rot[1] = v,
            track::ROT_Z => srt.rot[2] = v,
            track::TRA_X => srt.trans[0] = v,
            track::TRA_Y => srt.trans[1] = v,
            track::TRA_Z => srt.trans[2] = v,
            track::SCA_X => srt.scale[0] = v,
            track::SCA_Y => srt.scale[1] = v,
            track::SCA_Z => srt.scale[2] = v,
            _ => {}
        }
    }
}

/// The victim's joints for `animation` (one node per named part) at `frame`: each joint's rest
/// values with the animated parts' tracks laid on, `TransN` left where the rest pose has it when
/// `flags` has [`ROOT_MOTION`] (the replay's position places the victim).
pub fn victim_pose(
    rest: Vec<Srt>,
    parts: &PartMap,
    animation: &Animation,
    flags: u32,
    frame: f32,
) -> Vec<Srt> {
    let mut srt = rest;
    for (part, tracks) in animation.tree.nodes.iter().enumerate() {
        if let Some(s) = parts.joint(part).and_then(|j| srt.get_mut(j)) {
            apply(s, tracks, frame);
        }
    }
    if flags & ROOT_MOTION != 0
        && let Some(s) = parts.joint(TRANS_N).and_then(|j| srt.get_mut(j))
    {
        s.trans = [0.0; 3];
    }
    srt
}

impl FighterAssets {
    /// This fighter's joints as the victim of `thrower`'s throw: action state `state`, `frame`
    /// frames into it (the state age, held at the animation's last frame). `None` when the
    /// thrower has no animation for that state or either fighter has no part table.
    pub fn held_by(&self, state: u16, frame: f32, thrower: &FighterAssets) -> Option<Puppet> {
        let s = (*thrower.throws.victim.get(usize::from(state))?)?;
        let a = thrower.anims.animations.get(s.animation)?;
        let parts = self.throws.parts.as_ref()?;
        thrower.throws.parts.as_ref()?;
        let len = a.tree.frame_count;
        let f = if frame.is_finite() { frame.max(0.0) } else { 0.0 };
        let f = if len > 0.0 { f.min(len) } else { f };
        Some(Puppet {
            joints: victim_pose(rest_pose(&self.model.tree), parts, a, s.flags, f),
            animation: Some((a.name.clone(), f)),
            matched: true,
            hangs: true,
        })
    }

    /// Hang a victim's `joints` (the fighter at `place`, its size in it) where the game does: its
    /// `XRotN` is on the thrower's hand and its position is worked back from there with their
    /// places in the model at rest (`ftCo_800DE508`).
    pub(crate) fn hang(&self, joints: &mut [Mat4], place: Mat4) {
        let Some(parts) = &self.throws.parts else { return };
        if let (Some(t), Some(x)) = (parts.joint(TRANS_N), parts.joint(X_ROT_N)) {
            let rest = pose(&self.model.tree, &rest_pose(&self.model.tree), Mat4::IDENTITY);
            let at = |list: &[Mat4], j: usize| list.get(j).map(|m| m.w_axis.truncate());
            if let (Some(t), Some(r), Some(now)) = (at(&rest, t), at(&rest, x), at(joints, x)) {
                let hangs = place.transform_point3(glam::Vec3::new(0.0, r.y - t.y, r.z - t.z));
                let by = Mat4::from_translation(hangs - now);
                joints.iter_mut().for_each(|j| *j = by * *j);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::anim::{FigaTree, Key, Op};
    use crate::hsd::archive::tests::Builder;

    /// A `PlCo.dat` with tables for internal ids 0 and 1: id 0 plain, id 1 with part 7 left out.
    fn plco() -> Vec<u8> {
        let mut b = Builder::default();
        let root = b.alloc(0x60);
        b.public("ftLoadCommonData", root);
        let tables = b.alloc(8);
        b.put_ptr(root + 0x10, tables);
        let ext = b.alloc(8);
        b.put_ptr(root + 0x14, ext);
        for id in 0..2u32 {
            let t = b.alloc(0x0c);
            b.put_ptr(tables + 4 * id, t);
            let p = b.alloc(0x38);
            b.put_ptr(t + 4, p);
            let mut bytes = [0xffu8; PARTS];
            for (k, v) in bytes.iter_mut().enumerate().take(10) {
                *v = k as u8;
            }
            b.put_bytes(p, &bytes);
        }
        let e = b.alloc(8);
        b.put_ptr(ext + 4, e);
        let list = b.alloc(4);
        b.put_ptr(e, list);
        b.put_u32(e + 4, 1);
        b.put_bytes(list, &[7, 6, 1, 7]);
        b.build()
    }

    #[test]
    fn reads_part_tables_and_takes_out_missing_parts() {
        let file = plco();
        let a = Archive::parse(&file).unwrap();
        let plain = PartMap::parse(&a, 0).unwrap().unwrap();
        assert_eq!(plain.joint(0), Some(0));
        assert_eq!(plain.joint(9), Some(9));
        assert_eq!(plain.joint(10), None);
        let gap = PartMap::parse(&a, 1).unwrap().unwrap();
        assert_eq!(gap.joint(6), Some(6));
        assert_eq!(gap.joint(7), None);
        assert_eq!(gap.joint(8), Some(7));
        assert_eq!(gap.joint(9), Some(8));
        // no table for that id
        assert_eq!(PartMap::parse(&a, 5).unwrap(), None);
    }

    #[test]
    fn damaged_part_tables_never_panic() {
        let file = plco();
        for cut in 0..file.len() {
            if let Ok(a) = Archive::parse(&file[..cut]) {
                let _ = PartMap::parse(&a, 0);
                let _ = PartMap::parse(&a, 1);
            }
        }
        let mut bad = file.clone();
        for i in (0..bad.len()).step_by(3) {
            bad[i] ^= 0x5a;
            if let Ok(a) = Archive::parse(&bad) {
                let _ = PartMap::parse(&a, 1);
            }
        }
    }

    fn key(frame: f32, value: f32) -> Key {
        Key {
            op: Op::Linear,
            frame,
            value,
            tan: 0.0,
        }
    }

    #[test]
    fn part_numbers_skip_the_parts_the_model_leaves_out() {
        let parts = PartMap {
            joints: [None; PARTS],
            gaps: vec![7, 9],
        };
        assert_eq!(parts.joint_of_part(5), Some(5));
        assert_eq!(parts.joint_of_part(7), None);
        assert_eq!(parts.joint_of_part(8), Some(7));
        assert_eq!(parts.joint_of_part(57), Some(55));
        assert_eq!(parts.joint_of_part(300), None);
    }

    #[test]
    fn victim_pose_lays_parts_on_joints_and_keeps_trans_n_for_root_motion() {
        let mut joints = [None; PARTS];
        // part 0 -> joint 0, part 1 (TransN) -> joint 2, part 2 -> joint 1
        joints[0] = Some(0);
        joints[1] = Some(2);
        joints[2] = Some(1);
        let parts = PartMap {
            joints,
            gaps: Vec::new(),
        };
        let t = |kind, v| Track {
            kind,
            start: 0.0,
            keys: vec![key(0.0, v), key(10.0, v * 2.0)],
        };
        let animation = Animation {
            more: Vec::new(),
            name: "TFoxThrowF".into(),
            tree: FigaTree {
                frame_count: 10.0,
                nodes: vec![vec![], vec![t(track::TRA_Y, 3.0)], vec![t(track::ROT_Z, 1.0)]],
            },
            offset: 0,
        };
        let rest = vec![
            Srt {
                scale: [1.0; 3],
                rot: [0.0; 3],
                trans: [0.0; 3],
            };
            3
        ];
        let p = victim_pose(rest.clone(), &parts, &animation, 0, 5.0);
        assert_eq!(p[1].rot[2], 1.5);
        assert_eq!(p[2].trans[1], 4.5);
        let p = victim_pose(rest, &parts, &animation, ROOT_MOTION, 5.0);
        assert_eq!(p[1].rot[2], 1.5);
        assert_eq!(p[2].trans, [0.0; 3]);
    }

    #[test]
    fn internal_ids_follow_the_spec() {
        assert_eq!(internal_id("Mr"), Some(0));
        assert_eq!(internal_id("Fx"), Some(1));
        assert_eq!(internal_id("Nn"), Some(11));
        assert_eq!(internal_id("Fe"), Some(26));
        assert_eq!(internal_id("Xx"), None);
    }

    /// With the disc: every fighter's table lands inside its model, Mario's is HSDLib's throw
    /// dummy lookup, and every fighter has victim animations for the four common throws.
    #[test]
    fn real_part_tables_when_available() {
        let Some(iso) = crate::iso::env_iso() else {
            return;
        };
        let mut files = GameFiles::open_iso(&iso).unwrap();
        for code in INTERNAL_CODES {
            let parts = PartMap::load(&mut files, code).unwrap().unwrap();
            let model = crate::fighter::FighterModel::load(&mut files, &format!("Pl{code}Nr.dat")).unwrap();
            let n = model.tree.joints.len();
            for p in 0..PARTS {
                if let Some(j) = parts.joint(p) {
                    assert!(j < n, "{code}: part {p} -> joint {j} of {n}");
                }
            }
            assert!(parts.joint(TRANS_N).is_some(), "{code}");
        }
        let mario = PartMap::load(&mut files, "Mr").unwrap().unwrap();
        let hsdlib: [u8; 8] = [0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x2F, 0x30];
        for (p, j) in hsdlib.iter().enumerate() {
            assert_eq!(mario.joint(p), Some(usize::from(*j)));
        }
        let fox = FighterAssets::load(&mut files, "Fx").unwrap();
        for name in ["ThrownF", "ThrownB", "ThrownHi", "ThrownLw"] {
            let s = crate::actions::action_state(name).unwrap();
            assert!(fox.throws.has_victim(s), "{name}");
        }
    }
}
