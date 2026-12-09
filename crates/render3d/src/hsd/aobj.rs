//! HSD animation objects: an AObj (a list of keyframe tracks on one clock), the AnimJoint tree
//! (joint animation, one AObj per joint) and the MatAnimJoint tree (material and texture
//! animation, one MatAnim per DObj of each joint, each with its TexAnims).
//!
//! The layouts are HSDLib's (MIT, Ploaj: `HSD_AOBJ`, `HSD_FOBJDesc`, `HSD_AnimJoint`,
//! `HSD_MatAnimJoint`, `HSD_MatAnim`, `HSD_TexAnim`); the trees are flattened in preorder alongside
//! the joints as melee-3d-viewer's `loadAnimJoint` / `loadMatAnimJoint` (`hsd.ts`, MIT) do. The keys
//! are decoded by [`crate::anim::decode_keys`]. Every read is bounds-checked and every list and tree
//! walk guarded, so a damaged file gives [`HsdError`], never a panic or a hang.

use super::archive::{Archive, HsdError, Result, malformed};
use super::scene::{Image, Tlut, load_image, load_tlut};
use crate::anim::{Track, decode_keys, sample};
use std::collections::HashSet;

/// AObj flag: the animation starts over at its end.
pub const AOBJ_LOOP: u32 = 1 << 29;

/// The longest list or deepest tree followed (real files are far below this).
const MAX_LIST: usize = 1 << 14;
const MAX_DEPTH: usize = 256;
const AOBJ_SIZE: usize = 0x10;
const FOBJ_SIZE: usize = 0x14;
const ANIMJOINT_SIZE: usize = 0x14;
const MATANIMJOINT_SIZE: usize = 0x0c;
const MATANIM_SIZE: usize = 0x10;
const TEXANIM_SIZE: usize = 0x18;

/// Joint track types beyond the ones [`crate::anim::track`] names.
pub mod jtrack {
    /// A share (0..1) of the way along another joint's spline.
    pub const PATH: u8 = 4;
    /// The joint shown (value > 0.5) or hidden.
    pub const NODE: u8 = 11;
    /// The joint and everything under it shown or hidden.
    pub const BRANCH: u8 = 12;
}

/// An animation object: tracks on one clock.
#[derive(Clone, Debug, PartialEq)]
pub struct AObj {
    pub flags: u32,
    /// The frame it ends (or starts over) at.
    pub end: f32,
    pub tracks: Vec<Track>,
    /// The object it drives, by offset (for a PATH track: the joint whose spline it follows).
    pub object: Option<u32>,
}

impl AObj {
    pub fn looping(&self) -> bool {
        self.flags & AOBJ_LOOP != 0
    }

    /// `frame` on this AObj's clock: a looping one wraps at its end, the rest stop there.
    /// `force_loop` loops every AObj (a stage's background plays its animations over and over).
    pub fn clock(&self, frame: f32, force_loop: bool) -> f32 {
        if self.end.is_nan() || self.end <= 0.0 || !frame.is_finite() {
            return frame.max(0.0);
        }
        if self.looping() || force_loop {
            frame.rem_euclid(self.end)
        } else {
            frame.clamp(0.0, self.end)
        }
    }

    /// Each track's value at `t` (on this AObj's clock), skipping tracks whose own clock hasn't
    /// started yet (a negative start frame: they leave their value as it was) and empty ones.
    pub fn values(&self, t: f32) -> impl Iterator<Item = (u8, f32)> + '_ {
        self.tracks.iter().filter_map(move |tr| {
            let first = tr.keys.first()?;
            let at = t + tr.start;
            if at < first.frame {
                return None;
            }
            let v = sample(&tr.keys, at);
            v.is_finite().then_some((tr.kind, v))
        })
    }
}

/// Read the AObj at `o`.
pub fn load_aobj(a: &Archive, o: u32) -> Result<AObj> {
    a.bytes(o, AOBJ_SIZE)?;
    let flags = a.u32(o)?;
    let end = a.f32(o + 4)?;
    let mut tracks = Vec::new();
    let mut seen = HashSet::new();
    let mut f = a.ptr(o + 8)?;
    while let Some(at) = f {
        if !seen.insert(at) || seen.len() > 256 {
            return malformed("animation track list loops back on itself");
        }
        a.bytes(at, FOBJ_SIZE)?;
        let len = a.u32(at + 4)? as usize;
        let start = a.f32(at + 8)?;
        let kind = a.u8(at + 0x0c)?;
        let (vf, tf) = (a.u8(at + 0x0d)?, a.u8(at + 0x0e)?);
        let keys = match a.ptr(at + 0x10)? {
            Some(data) => decode_keys(a.bytes(data, len)?, vf, tf)?,
            None => Vec::new(),
        };
        tracks.push(Track {
            kind,
            start: if start.is_finite() { start } else { 0.0 },
            keys,
        });
        f = a.ptr(at)?;
    }
    Ok(AObj {
        flags,
        end: if end.is_finite() { end } else { 0.0 },
        tracks,
        object: a.ptr(o + 0x0c)?,
    })
}

/// Walk a tree of `child @0, next @4` nodes in preorder (children before the next sibling),
/// calling `visit` on each node's offset. Guards against loops and runaway depth.
fn walk_tree(a: &Archive, root: u32, size: usize, visit: &mut dyn FnMut(u32) -> Result<()>) -> Result<()> {
    let mut seen = HashSet::new();
    // (node, depth); a stack of the siblings still to visit keeps preorder without recursion
    let mut stack: Vec<(u32, usize)> = vec![(root, 0)];
    while let Some((first, depth)) = stack.pop() {
        if depth > MAX_DEPTH {
            return malformed("animation tree too deep");
        }
        a.bytes(first, size)?;
        if !seen.insert(first) || seen.len() > MAX_LIST {
            return malformed("animation tree loops back on itself");
        }
        visit(first)?;
        // the next sibling after this node's whole subtree, so push it first
        if let Some(next) = a.ptr(first + 4)? {
            stack.push((next, depth));
        }
        if let Some(child) = a.ptr(first)? {
            stack.push((child, depth + 1));
        }
    }
    Ok(())
}

/// An AnimJoint tree flattened in preorder alongside the joints: joint `i` takes entry `i`.
pub fn load_anim_joint(a: &Archive, root: u32) -> Result<Vec<Option<AObj>>> {
    let mut out = Vec::new();
    walk_tree(a, root, ANIMJOINT_SIZE, &mut |o| {
        out.push(a.ptr(o + 8)?.map(|ao| load_aobj(a, ao)).transpose()?);
        Ok(())
    })?;
    Ok(out)
}

/// A texture animation, matched to a TObj by its texture map id.
#[derive(Clone, Debug, PartialEq)]
pub struct TexAnim {
    pub id: u32,
    pub aobj: Option<AObj>,
    /// The images and palettes an image track picks from.
    pub images: Vec<Image>,
    pub tluts: Vec<Tlut>,
}

/// One DObj's material animation.
#[derive(Clone, Debug, PartialEq)]
pub struct MatAnim {
    /// The material's colours and alpha (`HSD_A_M_*`).
    pub aobj: Option<AObj>,
    pub tex: Vec<TexAnim>,
}

/// Material track types (`HSD_A_M_*`).
pub mod mtrack {
    pub const AMBIENT_R: u8 = 1;
    pub const DIFFUSE_R: u8 = 4;
    pub const SPECULAR_R: u8 = 7;
    /// The material's transparency (1 - alpha).
    pub const ALPHA: u8 = 10;
    pub const PE_REF0: u8 = 11;
    pub const PE_REF1: u8 = 12;
}

/// Texture track types (`HSD_A_T_*`).
pub mod ttrack {
    pub const TIMG: u8 = 1;
    pub const TRAU: u8 = 2;
    pub const TRAV: u8 = 3;
    pub const SCAU: u8 = 4;
    pub const SCAV: u8 = 5;
    pub const ROTX: u8 = 6;
    pub const ROTY: u8 = 7;
    pub const ROTZ: u8 = 8;
    pub const BLEND: u8 = 9;
    pub const TCLT: u8 = 10;
    pub const KONST_R: u8 = 12;
    pub const TEV1_A: u8 = 23;
    pub const TS_BLEND: u8 = 24;
}

fn load_tex_anims(a: &Archive, first: Option<u32>) -> Result<Vec<TexAnim>> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut t = first;
    while let Some(at) = t {
        if !seen.insert(at) || seen.len() > 64 {
            return malformed("texture animation list loops back on itself");
        }
        a.bytes(at, TEXANIM_SIZE)?;
        let offsets = |list: Option<u32>, count: u16| -> Result<Vec<u32>> {
            let Some(list) = list else { return Ok(Vec::new()) };
            let mut v = Vec::new();
            for i in 0..u32::from(count) {
                if let Some(p) = a.ptr(list.saturating_add(i * 4))? {
                    v.push(p);
                }
            }
            Ok(v)
        };
        let images = offsets(a.ptr(at + 0x0c)?, a.u16(at + 0x14)?)?
            .into_iter()
            .map(|p| load_image(a, p))
            .collect::<Result<Vec<_>>>()?;
        let tluts = offsets(a.ptr(at + 0x10)?, a.u16(at + 0x16)?)?
            .into_iter()
            .map(|p| load_tlut(a, p))
            .collect::<Result<Vec<_>>>()?;
        out.push(TexAnim {
            id: a.u32(at + 4)?,
            aobj: a.ptr(at + 8)?.map(|o| load_aobj(a, o)).transpose()?,
            images,
            tluts,
        });
        t = a.ptr(at)?;
    }
    Ok(out)
}

/// A MatAnimJoint tree flattened in preorder alongside the joints: for joint `i`, one entry per
/// DObj of that joint, in the joint's DObj order.
pub fn load_mat_anim_joint(a: &Archive, root: u32) -> Result<Vec<Vec<MatAnim>>> {
    let mut out = Vec::new();
    walk_tree(a, root, MATANIMJOINT_SIZE, &mut |o| {
        let mut list = Vec::new();
        let mut seen = HashSet::new();
        let mut m = a.ptr(o + 8)?;
        while let Some(at) = m {
            if !seen.insert(at) || seen.len() > 256 {
                return malformed("material animation list loops back on itself");
            }
            a.bytes(at, MATANIM_SIZE)?;
            list.push(MatAnim {
                aobj: a.ptr(at + 4)?.map(|ao| load_aobj(a, ao)).transpose()?,
                tex: load_tex_anims(a, a.ptr(at + 8)?)?,
            });
            m = a.ptr(at)?;
        }
        out.push(list);
        Ok(())
    })?;
    Ok(out)
}

/// A null-ended array of pointers (HSDLib's `HSDNullPointerArrayAccessor`) at `at`.
pub fn pointer_array(a: &Archive, at: Option<u32>) -> Result<Vec<u32>> {
    let mut out = Vec::new();
    let Some(at) = at else { return Ok(out) };
    for i in 0..MAX_LIST as u32 {
        let slot = at
            .checked_add(i * 4)
            .ok_or_else(|| HsdError::Malformed("pointer array past the end".into()))?;
        if slot as usize + 4 > a.len() {
            break;
        }
        match a.ptr(slot)? {
            Some(p) => out.push(p),
            None => break,
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::archive::tests::{Builder, fuzz};

    /// An AObj with one linear track: 0 at frame 0, 10 at frame 10.
    fn aobj(b: &mut Builder, kind: u8, start: f32, flags: u32) -> u32 {
        let ao = b.alloc(AOBJ_SIZE);
        b.put_u32(ao, flags);
        b.put_f32(ao + 4, 20.0);
        let f = b.alloc(FOBJ_SIZE);
        // two linear keys (op 2, count-1 = 1): 0 then wait 10, 10 then wait 0; u8 values
        let keys = [0x12, 0, 10, 10, 0, 0];
        let data = b.alloc(keys.len());
        b.put_bytes(data, &keys);
        b.put_u32(f + 4, keys.len() as u32);
        b.put_f32(f + 8, start);
        b.put_bytes(f + 0x0c, &[kind, 0x80, 0x80]);
        b.put_ptr(f + 0x10, data);
        b.put_ptr(ao + 8, f);
        ao
    }

    #[test]
    fn aobj_clock_and_values() {
        let mut b = Builder::default();
        let ao = aobj(&mut b, 5, 0.0, AOBJ_LOOP);
        let a = Archive::parse(&b.build()).unwrap();
        let o = load_aobj(&a, ao).unwrap();
        assert!(o.looping());
        assert_eq!(o.clock(25.0, false), 5.0);
        assert_eq!(o.values(5.0).collect::<Vec<_>>(), vec![(5, 5.0)]);
        let mut once = o.clone();
        once.flags = 0;
        assert_eq!(once.clock(25.0, false), 20.0);
        assert_eq!(once.clock(25.0, true), 5.0);
        // a track that starts 3 frames late writes nothing before then
        let mut late = o.clone();
        late.tracks[0].start = -3.0;
        assert_eq!(late.values(2.0).count(), 0);
        assert_eq!(late.values(5.0).collect::<Vec<_>>(), vec![(5, 2.0)]);
    }

    /// A two-joint AnimJoint tree (root and one child), the child animated, and a
    /// MatAnimJoint for the root with one MatAnim (an AObj and a TexAnim with one image).
    fn trees() -> (Builder, u32, u32) {
        let mut b = Builder::default();
        let root = b.alloc(ANIMJOINT_SIZE);
        let child = b.alloc(ANIMJOINT_SIZE);
        let sib = b.alloc(ANIMJOINT_SIZE);
        b.put_ptr(root, child);
        b.put_ptr(child + 4, sib);
        let ao = aobj(&mut b, 6, 0.0, 0);
        b.put_ptr(child + 8, ao);

        let mroot = b.alloc(MATANIMJOINT_SIZE);
        let ma = b.alloc(MATANIM_SIZE);
        b.put_ptr(mroot + 8, ma);
        let mao = aobj(&mut b, mtrack::ALPHA, 0.0, 0);
        b.put_ptr(ma + 4, mao);
        let ta = b.alloc(TEXANIM_SIZE);
        b.put_u32(ta + 4, 1);
        let tao = aobj(&mut b, ttrack::TRAU, 0.0, AOBJ_LOOP);
        b.put_ptr(ta + 8, tao);
        let img = b.alloc(0x18);
        b.put_u16(img + 4, 8);
        b.put_u16(img + 6, 8);
        let imgs = b.alloc(4);
        b.put_ptr(imgs, img);
        b.put_ptr(ta + 0x0c, imgs);
        b.put_u16(ta + 0x14, 1);
        b.put_ptr(ma + 8, ta);
        b.public("anim", root);
        b.public("mat", mroot);
        (b, root, mroot)
    }

    #[test]
    fn trees_flatten_in_preorder() {
        let (b, root, mroot) = trees();
        let a = Archive::parse(&b.build()).unwrap();
        let j = load_anim_joint(&a, root).unwrap();
        assert_eq!(j.len(), 3);
        assert!(j[0].is_none() && j[2].is_none());
        assert_eq!(j[1].as_ref().unwrap().tracks[0].kind, 6);
        let m = load_mat_anim_joint(&a, mroot).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].len(), 1);
        assert_eq!(m[0][0].tex[0].id, 1);
        assert_eq!(m[0][0].tex[0].images.len(), 1);
        assert_eq!(m[0][0].aobj.as_ref().unwrap().tracks[0].kind, mtrack::ALPHA);
    }

    #[test]
    fn loops_are_errors() {
        let mut b = Builder::default();
        let root = b.alloc(ANIMJOINT_SIZE);
        b.put_ptr(root + 4, root);
        let a = Archive::parse(&b.build()).unwrap();
        assert!(load_anim_joint(&a, root).is_err());
        let mut b = Builder::default();
        let root = b.alloc(MATANIMJOINT_SIZE);
        b.put_ptr(root, root);
        let a = Archive::parse(&b.build()).unwrap();
        assert!(load_mat_anim_joint(&a, root).is_err());
    }

    #[test]
    fn damaged_trees_never_panic() {
        let (b, _, _) = trees();
        fuzz(&b, |a| {
            for (_, o) in &a.publics {
                let _ = load_anim_joint(a, *o);
                let _ = load_mat_anim_joint(a, *o);
                let _ = load_aobj(a, *o);
                let _ = pointer_array(a, Some(*o));
            }
        });
    }
}
