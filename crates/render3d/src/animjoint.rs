//! Joint animations stored as an animation-joint tree (`HSD_AnimJoint`), the form items' (and
//! stages') animations take, as opposed to fighters' figatrees.
//!
//! Written from HSDLib's description of the format (MIT, Ploaj): `HSD_AnimJoint` (+0 child,
//! +4 next, +8 AOBJ, +0x10 flags), `HSD_AOBJ` (+0 flags, +4 end frame, +8 the first
//! `HSD_FOBJDesc`), `HSD_FOBJDesc` (+0 next, +4 data length, +8 start frame as a float, +0xC track
//! type, +0xD value format, +0xE slope format, +0x10 data). The key data is the same as a
//! figatree track's, so it is decoded and sampled by [`crate::anim`]. Every read is bounds-checked
//! and loops in the tree are errors, never hangs or panics.

use crate::anim::{FigaTree, Track, decode_keys};
use crate::hsd::archive::{Archive, HsdError, Result};
use std::collections::HashSet;

const ANIM_JOINT_SIZE: usize = 0x14;
const AOBJ_SIZE: usize = 0x10;
const FOBJ_DESC_SIZE: usize = 0x14;
/// More joints or tracks than this is a damaged file (items have a few dozen joints).
const MAX_NODES: usize = 1024;
const MAX_TRACKS: usize = 64;
/// `HSD_AOBJ` flag: the animation loops by itself (HSDLib's `AOBJ_Flags.ANIM_LOOP`).
pub const AOBJ_LOOP: u32 = 1 << 29;

/// One animation-joint tree's animation: the tracks of each joint, in the preorder of the joint
/// tree it animates (so [`FigaTree::pose`] applies it), and the AOBJ's end frame and loop flag.
#[derive(Clone, Debug, PartialEq)]
pub struct JointAnimation {
    /// `frame_count` is the largest AOBJ end frame of the tree.
    pub tree: FigaTree,
    /// Some joint's AOBJ has [`AOBJ_LOOP`].
    pub loops: bool,
}

impl JointAnimation {
    /// Read the animation-joint tree at `at`. The tree is walked like a joint tree (a node, its
    /// children, then its next siblings), so node `i` animates joint `i`.
    pub fn parse(a: &Archive, at: u32) -> Result<JointAnimation> {
        let mut nodes: Vec<Vec<Track>> = Vec::new();
        let mut end: f32 = 0.0;
        let mut loops = false;
        let mut seen = HashSet::new();
        let mut stack = vec![at];
        while let Some(n) = stack.pop() {
            if !seen.insert(n) {
                return Err(HsdError::Malformed("animation joint tree loops".into()));
            }
            if nodes.len() >= MAX_NODES {
                return Err(HsdError::Malformed("animation joint tree too large".into()));
            }
            a.bytes(n, ANIM_JOINT_SIZE)?;
            let mut tracks = Vec::new();
            if let Some(aobj) = a.ptr(n + 0x08)? {
                a.bytes(aobj, AOBJ_SIZE)?;
                let flags = a.u32(aobj)?;
                let e = a.f32(aobj + 0x04)?;
                if e.is_finite() && e > end {
                    end = e;
                }
                loops |= flags & AOBJ_LOOP != 0;
                tracks = read_tracks(a, a.ptr(aobj + 0x08)?)?;
            }
            nodes.push(tracks);
            // the next sibling after this node's children
            if let Some(next) = a.ptr(n + 0x04)? {
                stack.push(next);
            }
            if let Some(child) = a.ptr(n)? {
                stack.push(child);
            }
        }
        Ok(JointAnimation {
            tree: FigaTree {
                frame_count: end,
                nodes,
            },
            loops,
        })
    }

    /// The animation's frame `age` frames after it started: looping past its end when it loops,
    /// else held on its last frame.
    pub fn frame_at(&self, age: f32) -> f32 {
        let len = self.tree.frame_count;
        let f = if age.is_finite() { age.max(0.0) } else { 0.0 };
        if len <= 0.0 {
            0.0
        } else if self.loops {
            f % len
        } else {
            f.min(len)
        }
    }
}

/// A list of `HSD_FOBJDesc` tracks starting at `first`.
fn read_tracks(a: &Archive, first: Option<u32>) -> Result<Vec<Track>> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut at = first;
    while let Some(d) = at {
        if !seen.insert(d) || out.len() >= MAX_TRACKS {
            return Err(HsdError::Malformed("animation track list loops".into()));
        }
        a.bytes(d, FOBJ_DESC_SIZE)?;
        let len = usize::try_from(a.i32(d + 0x04)?)
            .map_err(|_| HsdError::Malformed("negative animation track length".into()))?;
        let start = a.f32(d + 0x08)?;
        let kind = a.u8(d + 0x0c)?;
        let (vf, tf) = (a.u8(d + 0x0d)?, a.u8(d + 0x0e)?);
        let keys = match a.ptr(d + 0x10)? {
            Some(buf) => decode_keys(a.bytes(buf, len)?, vf, tf)?,
            None => Vec::new(),
        };
        out.push(Track {
            kind,
            start: if start.is_finite() { start } else { 0.0 },
            keys,
        });
        at = a.ptr(d)?;
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::anim::track;
    use crate::hsd::archive::tests::{Builder, fuzz};

    /// One float key: run header (op, count 1), value, frames to the next key.
    fn key(op: u8, v: f32, wait: u8) -> Vec<u8> {
        let mut d = vec![op];
        d.extend_from_slice(&v.to_le_bytes());
        d.push(wait);
        d
    }

    /// A track list with one linear X-translation track 0 → 10 over 10 frames.
    pub(crate) fn tracks(b: &mut Builder, kind: u8) -> u32 {
        let mut data = key(2, 0.0, 10);
        data.extend(key(2, 10.0, 0));
        data.push(0);
        let buf = b.alloc(data.len());
        b.put_bytes(buf, &data);
        let d = b.alloc(FOBJ_DESC_SIZE);
        b.put_u32(d + 4, data.len() as u32);
        b.put_bytes(d + 0x0c, &[kind, 0, 0]);
        b.put_ptr(d + 0x10, buf);
        d
    }

    /// An animation-joint tree: a root (with a child that has a sibling), the root and the
    /// sibling animated, the root's AOBJ ending at 20 and looping.
    pub(crate) fn anim_tree(b: &mut Builder) -> u32 {
        let root = b.alloc(ANIM_JOINT_SIZE);
        let child = b.alloc(ANIM_JOINT_SIZE);
        let sibling = b.alloc(ANIM_JOINT_SIZE);
        b.put_ptr(root, child);
        b.put_ptr(child + 4, sibling);
        for (node, end, flags) in [(root, 20.0, AOBJ_LOOP), (sibling, 12.0, 0)] {
            let aobj = b.alloc(AOBJ_SIZE);
            b.put_u32(aobj, flags);
            b.put_f32(aobj + 4, end);
            let t = tracks(b, track::TRA_X);
            b.put_ptr(aobj + 8, t);
            b.put_ptr(node + 8, aobj);
        }
        root
    }

    #[test]
    fn reads_the_tree_in_joint_order() {
        let mut b = Builder::default();
        let root = anim_tree(&mut b);
        let built = b.build();
        let a = Archive::parse(&built).unwrap();
        let j = JointAnimation::parse(&a, root).unwrap();
        assert_eq!(j.tree.nodes.len(), 3);
        assert_eq!(j.tree.nodes.iter().map(Vec::len).collect::<Vec<_>>(), [1, 0, 1]);
        assert_eq!(j.tree.frame_count, 20.0);
        assert!(j.loops);
        let t = &j.tree.nodes[2][0];
        assert_eq!(t.kind, track::TRA_X);
        assert_eq!(t.sample(5.0), 5.0);
        assert_eq!(j.frame_at(25.0), 5.0);
        assert_eq!(j.frame_at(f32::NAN), 0.0);
        let held = JointAnimation {
            loops: false,
            ..j.clone()
        };
        assert_eq!(held.frame_at(25.0), 20.0);
    }

    #[test]
    fn loops_are_errors() {
        let mut b = Builder::default();
        let root = b.alloc(ANIM_JOINT_SIZE);
        b.put_ptr(root, root);
        let built = b.build();
        let a = Archive::parse(&built).unwrap();
        assert!(JointAnimation::parse(&a, root).is_err());
    }

    #[test]
    fn damaged_animation_trees_never_panic() {
        let mut b = Builder::default();
        let root = anim_tree(&mut b);
        b.public("x_animjoint", root);
        fuzz(&b, |a| {
            if let Some(&(_, r)) = a.publics.first() {
                let _ = JointAnimation::parse(a, r).map(|j| j.frame_at(3.0));
            }
        });
    }
}
