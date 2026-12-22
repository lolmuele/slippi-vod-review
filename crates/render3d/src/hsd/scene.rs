//! The HSD scene graph: joints (JObj) with their meshes (DObj), materials (MObj), textures
//! (TObj, image and palette descriptors) and primitive lists (PObj: vertex attribute descriptors,
//! a GX display list and the envelope weights of skinned meshes).
//!
//! Ported from melee-3d-viewer's `loadJoint`, `loadMObj`, `loadPObjs` and friends
//! (`src/render3d/hsd.ts`, MIT). Field offsets are the community-documented HSD layouts (also in
//! HSDLib, MIT). Lists and trees are walked with loop and depth guards, so a damaged file gives an
//! error instead of hanging or overflowing the stack.

use super::archive::{Archive, HsdError, Result, malformed};
use std::collections::{HashMap, HashSet};

/// JObj flags.
pub mod jflag {
    pub const SKELETON: u32 = 1 << 0;
    pub const SKELETON_ROOT: u32 = 1 << 1;
    pub const ENVELOPE: u32 = 1 << 2;
    pub const CLASSICAL_SCALE: u32 = 1 << 3;
    pub const HIDDEN: u32 = 1 << 4;
    pub const PTCL: u32 = 1 << 5;
    /// How the joint's own meshes face the camera (see [`crate::billboard`]): 3 bits.
    pub const BILLBOARD_MASK: u32 = 0x7 << 9;
    pub const INSTANCE: u32 = 1 << 12;
    /// A billboard faces the camera's place, not its plane.
    pub const PBILLBOARD: u32 = 1 << 13;
    pub const SPLINE: u32 = 1 << 14;
    pub const USE_QUATERNION: u32 = 1 << 17;
}

/// The longest linked list or deepest tree we follow; real files are far below this.
const MAX_LIST: usize = 1 << 16;
const MAX_DEPTH: usize = 512;

/// A joint. Indices are preorder positions in the tree it was loaded from.
#[derive(Clone, Debug)]
pub struct JObj {
    pub offset: u32,
    pub index: usize,
    /// Preorder index of the parent, `None` for a root.
    pub parent: Option<usize>,
    pub flags: u32,
    pub rot: [f32; 3],
    pub scale: [f32; 3],
    pub trans: [f32; 3],
    /// Inverse bind matrix (HSD's 3x4 row-major `Mtx`), for joints skinned meshes bind to.
    pub inv_bind: Option<[f32; 12]>,
    /// Child joint indices.
    pub children: Vec<usize>,
    /// Indices into [`JointTree::dobjs`].
    pub dobjs: Vec<usize>,
    pub spline: Option<Spline>,
    /// A copy of a joint drawn again through an instance joint (`JOBJ_INSTANCE`): the instance's
    /// index, the instanced subtree's root and the joint this one copies.
    pub instance: Option<Instance>,
}

impl Default for JObj {
    /// A joint that does nothing.
    fn default() -> Self {
        JObj {
            offset: 0,
            index: 0,
            parent: None,
            flags: 0,
            rot: [0.0; 3],
            scale: [1.0; 3],
            trans: [0.0; 3],
            inv_bind: None,
            children: Vec::new(),
            dobjs: Vec::new(),
            spline: None,
            instance: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instance {
    pub joint: usize,
    pub template: usize,
    pub source: usize,
}

/// An HSD spline (a joint's curve that a PATH track moves another joint along).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spline {
    /// 0 straight segments, 1 Bezier, 2 B-spline, 3 cardinal.
    pub kind: u8,
    pub n: i16,
    pub tension: f32,
    pub cv: Vec<f32>,
    pub total: f32,
    pub seg: Vec<f32>,
    pub poly: Vec<f32>,
}

#[derive(Clone, Debug)]
pub struct DObj {
    /// Preorder index of this DObj in its tree.
    pub index: usize,
    /// The joint it hangs off.
    pub joint: usize,
    pub mobj: Option<MObj>,
    pub pobjs: Vec<PObj>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Image {
    pub offset: u32,
    pub data_off: u32,
    pub width: u16,
    pub height: u16,
    pub format: u32,
    pub mipmap: bool,
    pub min_lod: f32,
    pub max_lod: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tlut {
    pub offset: u32,
    pub data_off: u32,
    /// 0 IA8, 1 RGB565, 2 RGB5A3.
    pub format: u32,
    pub count: u16,
}

/// `HSD_TObjTevDesc`: a texture's own TEV stage.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TevDesc {
    pub color_op: u8,
    pub alpha_op: u8,
    pub color_bias: u8,
    pub alpha_bias: u8,
    pub color_scale: u8,
    pub alpha_scale: u8,
    pub color_clamp: u8,
    pub alpha_clamp: u8,
    pub color_in: [u8; 4],
    pub alpha_in: [u8; 4],
    pub konst: [f32; 4],
    pub tev0: [f32; 4],
    pub tev1: [f32; 4],
    pub active: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TObj {
    /// GXTexMapID: what a texture animation is matched by.
    pub id: u32,
    pub src: u32,
    pub flags: u32,
    pub rotate: [f32; 3],
    pub scale: [f32; 3],
    pub translate: [f32; 3],
    pub wrap_s: u32,
    pub wrap_t: u32,
    pub repeat_s: u8,
    pub repeat_t: u8,
    pub blending: f32,
    /// 0 GX_NEAR, 1 GX_LINEAR.
    pub mag_filt: u32,
    /// Minification filter (GX_NEAR .. GX_LIN_MIP_LIN) and LOD bias.
    pub lod: Option<(u32, f32)>,
    pub image: Image,
    pub tlut: Option<Tlut>,
    pub tev: Option<TevDesc>,
}

/// `HSD_PEDesc`: blending, alpha test and depth settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PeDesc {
    pub flags: u8,
    pub ref0: u8,
    pub ref1: u8,
    pub dest_alpha: u8,
    /// 0 none, 1 blend, 2 logic, 3 subtract.
    pub kind: u8,
    pub src: u8,
    pub dst: u8,
    pub logic_op: u8,
    pub z_comp: u8,
    pub alpha_comp0: u8,
    pub alpha_op: u8,
    pub alpha_comp1: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MObj {
    /// Its offset (how a stage file names it).
    pub offset: u32,
    pub render_mode: u32,
    pub tobjs: Vec<TObj>,
    pub ambient: [f32; 4],
    pub diffuse: [f32; 4],
    pub specular: [f32; 4],
    pub alpha: f32,
    pub shininess: f32,
    pub pe: Option<PeDesc>,
}

/// One vertex attribute descriptor (`GXVtxDescList` + `GXVtxAttrFmtList` as HSD stores them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VtxAttr {
    /// GXAttr: 0 PNMTXIDX, 9 POS, 10 NRM, 11/12 CLR0/1, 13.. TEX0.., 25 NBT.
    pub attr: u32,
    /// 0 none, 1 direct, 2 index8, 3 index16.
    pub kind: u32,
    pub cnt: u32,
    pub comp_type: u32,
    pub shift: u8,
    pub stride: u16,
    pub data_off: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PObjKind {
    Rigid,
    Envelope,
    Shape,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PObj {
    pub flags: u16,
    pub kind: PObjKind,
    pub attrs: Vec<VtxAttr>,
    pub dl_off: u32,
    pub dl_size: u32,
    /// Skinned meshes: one envelope per matrix slot, each a list of (joint offset, weight).
    pub envelopes: Vec<Vec<(u32, f32)>>,
    /// A rigid mesh's second joint (by offset), for HSD's shared-vertex skin.
    pub skin_joint: Option<u32>,
}

/// A loaded joint tree, flattened in preorder.
#[derive(Clone, Debug)]
pub struct JointTree {
    pub joints: Vec<JObj>,
    pub dobjs: Vec<DObj>,
}

impl JointTree {
    /// Joint index by its offset in the archive (copies through instance joints excluded).
    pub fn index_by_offset(&self) -> HashMap<u32, usize> {
        self.joints
            .iter()
            .filter(|j| j.instance.is_none())
            .map(|j| (j.offset, j.index))
            .collect()
    }
}

pub(super) fn load_spline(a: &Archive, o: u32) -> Result<Spline> {
    a.bytes(o, SPLINE_SIZE)?;
    let kind = a.u8(o)?;
    let n = a.i16(o + 2)?;
    let floats = |at: Option<u32>, count: i64| -> Result<Vec<f32>> {
        let count = count.clamp(0, 1 << 16) as u32;
        match at {
            None => Ok(vec![0.0; count as usize]),
            Some(at) => (0..count).map(|i| a.f32(at + i * 4)).collect(),
        }
    };
    // a Bezier has three points a segment; the others read one either side
    let n64 = i64::from(n);
    let cvs = if kind == 1 { (n64 - 1) * 3 + 1 } else { n64 + 2 };
    Ok(Spline {
        kind,
        n,
        tension: a.f32(o + 4)?,
        cv: floats(a.ptr(o + 8)?, cvs * 3)?,
        total: a.f32(o + 0x0c)?,
        seg: floats(a.ptr(o + 0x10)?, n64)?,
        poly: floats(a.ptr(o + 0x14)?, (n64 - 1).max(0) * 5)?,
    })
}

/// Struct sizes: a struct's start is checked to have this many bytes after it before its fields
/// are read, so offset arithmetic on a start taken from the file can never overflow.
const JOBJ_SIZE: usize = 0x40;
const DOBJ_SIZE: usize = 0x10;
const MOBJ_SIZE: usize = 0x18;
const TOBJ_SIZE: usize = 0x5c;
const POBJ_SIZE: usize = 0x18;
const SPLINE_SIZE: usize = 0x18;
const IMAGE_SIZE: usize = 0x0c;
const TLUT_SIZE: usize = 0x0e;
const TEV_SIZE: usize = 0x20;
const PE_SIZE: usize = 0x0c;
const MATERIAL_SIZE: usize = 0x14;

/// Load the joint tree rooted at `off` (and its siblings).
pub fn load_joint(a: &Archive, off: u32) -> Result<JointTree> {
    // the offsets of every joint reachable without passing through an instance joint
    let mut in_tree = HashSet::new();
    let mut stack = vec![off];
    while let Some(first) = stack.pop() {
        let mut o = Some(first);
        let mut guard = 0;
        while let Some(at) = o {
            if !in_tree.insert(at) {
                break;
            }
            a.bytes(at, JOBJ_SIZE)?;
            guard += 1;
            if guard > MAX_LIST || in_tree.len() > MAX_LIST {
                return malformed("joint tree too large");
            }
            let flags = a.u32(at + 0x04)?;
            if let Some(child) = a.ptr(at + 0x08)?
                && flags & jflag::INSTANCE == 0
            {
                stack.push(child);
            }
            o = a.ptr(at + 0x0c)?;
        }
    }
    let mut w = Walker {
        a,
        joints: Vec::new(),
        dobjs: Vec::new(),
        seen: HashSet::new(),
        in_tree,
        instances: Vec::new(),
    };
    w.walk(off, None, 0)?;
    // copies of instanced subtrees go after every joint of the file, so animations keep their indices
    let by_offset: HashMap<u32, usize> = w.joints.iter().map(|j| (j.offset, j.index)).collect();
    let instances = std::mem::take(&mut w.instances);
    for (joint, child) in instances {
        let Some(&template) = by_offset.get(&child) else {
            continue;
        };
        let copy = w.copy_of(
            template,
            joint,
            Instance {
                joint,
                template,
                source: template,
            },
            0,
        )?;
        if let Some(j) = w.joints.get_mut(joint) {
            j.children = vec![copy];
        }
    }
    Ok(JointTree {
        joints: w.joints,
        dobjs: w.dobjs,
    })
}

struct Walker<'a> {
    a: &'a Archive,
    joints: Vec<JObj>,
    dobjs: Vec<DObj>,
    seen: HashSet<u32>,
    in_tree: HashSet<u32>,
    instances: Vec<(usize, u32)>,
}

impl Walker<'_> {
    fn walk(&mut self, off: u32, parent: Option<usize>, depth: usize) -> Result<Vec<usize>> {
        if depth > MAX_DEPTH {
            return malformed("joint tree too deep");
        }
        let a = self.a;
        let mut out = Vec::new();
        let mut o = Some(off);
        while let Some(at) = o {
            if !self.seen.insert(at) {
                return malformed("joint tree loops back on itself");
            }
            a.bytes(at, JOBJ_SIZE)?;
            let flags = a.u32(at + 0x04)?;
            let index = self.joints.len();
            let inv_bind = match a.ptr(at + 0x38)? {
                Some(ib) => {
                    let mut m = [0f32; 12];
                    for (i, v) in m.iter_mut().enumerate() {
                        *v = a.f32(ib + i as u32 * 4)?;
                    }
                    Some(m)
                }
                None => None,
            };
            let content = a.ptr(at + 0x10)?;
            let spline = match content {
                Some(c) if flags & jflag::SPLINE != 0 => Some(load_spline(a, c)?),
                _ => None,
            };
            self.joints.push(JObj {
                offset: at,
                index,
                parent,
                flags,
                rot: a.vec3(at + 0x14)?,
                scale: a.vec3(at + 0x20)?,
                trans: a.vec3(at + 0x2c)?,
                inv_bind,
                children: Vec::new(),
                dobjs: Vec::new(),
                spline,
                instance: None,
            });
            if let Some(first) = content
                && flags & (jflag::SPLINE | jflag::PTCL) == 0
            {
                let mut d = Some(first);
                let mut seen = HashSet::new();
                while let Some(dob) = d {
                    if !seen.insert(dob) || seen.len() > MAX_LIST {
                        return malformed("mesh list loops back on itself");
                    }
                    a.bytes(dob, DOBJ_SIZE)?;
                    let mobj = a.ptr(dob + 0x08)?.map(|m| load_mobj(a, m)).transpose()?;
                    let pobjs = match a.ptr(dob + 0x0c)? {
                        Some(p) => load_pobjs(a, p)?,
                        None => Vec::new(),
                    };
                    let di = self.dobjs.len();
                    self.dobjs.push(DObj {
                        index: di,
                        joint: index,
                        mobj,
                        pobjs,
                    });
                    self.joints[index].dobjs.push(di);
                    d = a.ptr(dob + 0x04)?;
                }
            }
            match a.ptr(at + 0x08)? {
                Some(child) if flags & jflag::INSTANCE != 0 && self.in_tree.contains(&child) => {
                    self.instances.push((index, child));
                }
                Some(child) => {
                    let kids = self.walk(child, Some(index), depth + 1)?;
                    self.joints[index].children = kids;
                }
                None => {}
            }
            out.push(index);
            o = a.ptr(at + 0x0c)?;
        }
        Ok(out)
    }

    fn copy_of(&mut self, src: usize, parent: usize, inst: Instance, depth: usize) -> Result<usize> {
        if depth > MAX_DEPTH || self.joints.len() > MAX_LIST {
            return malformed("instanced joint tree too large");
        }
        let Some(s) = self.joints.get(src).cloned() else {
            return malformed("instance of a missing joint");
        };
        let index = self.joints.len();
        let kids = s.children.clone();
        self.joints.push(JObj {
            index,
            parent: Some(parent),
            children: Vec::new(),
            instance: Some(Instance { source: src, ..inst }),
            ..s
        });
        let mut children = Vec::with_capacity(kids.len());
        for k in kids {
            children.push(self.copy_of(k, index, inst, depth + 1)?);
        }
        self.joints[index].children = children;
        Ok(index)
    }
}

pub fn load_image(a: &Archive, img: u32) -> Result<Image> {
    a.bytes(img, IMAGE_SIZE)?;
    let has = (img as usize).saturating_add(0x18) <= a.len();
    Ok(Image {
        offset: img,
        data_off: a.u32(img)?,
        width: a.u16(img + 4)?,
        height: a.u16(img + 6)?,
        format: a.u32(img + 8)?,
        mipmap: has && a.u32(img + 0x0c)? != 0,
        min_lod: if has { a.f32(img + 0x10)? } else { 0.0 },
        max_lod: if has { a.f32(img + 0x14)? } else { 0.0 },
    })
}

pub fn load_tlut(a: &Archive, tl: u32) -> Result<Tlut> {
    a.bytes(tl, TLUT_SIZE)?;
    Ok(Tlut {
        offset: tl,
        data_off: a.u32(tl)?,
        format: a.u32(tl + 4)?,
        count: a.u16(tl + 0x0c)?,
    })
}

fn load_tev(a: &Archive, o: u32) -> Result<Option<TevDesc>> {
    a.bytes(o, TEV_SIZE)?;
    let active = a.u32(o + 0x1c)?;
    if active & 0xc000_0000 == 0 {
        return Ok(None);
    }
    let b = |i: u32| a.u8(o + i);
    let four = |i: u32| -> Result<[u8; 4]> { Ok([b(i)?, b(i + 1)?, b(i + 2)?, b(i + 3)?]) };
    Ok(Some(TevDesc {
        color_op: b(0)?,
        alpha_op: b(1)?,
        color_bias: b(2)?,
        alpha_bias: b(3)?,
        color_scale: b(4)?,
        alpha_scale: b(5)?,
        color_clamp: b(6)?,
        alpha_clamp: b(7)?,
        color_in: four(8)?,
        alpha_in: four(12)?,
        konst: a.rgba(o + 0x10)?,
        tev0: a.rgba(o + 0x14)?,
        tev1: a.rgba(o + 0x18)?,
        active,
    }))
}

pub fn load_mobj(a: &Archive, o: u32) -> Result<MObj> {
    a.bytes(o, MOBJ_SIZE)?;
    let mut tobjs = Vec::new();
    let mut t = a.ptr(o + 0x08)?;
    let mut seen = HashSet::new();
    while let Some(at) = t {
        if !seen.insert(at) || seen.len() > 64 {
            return malformed("texture list loops back on itself");
        }
        a.bytes(at, TOBJ_SIZE)?;
        t = a.ptr(at + 0x04)?;
        let Some(img) = a.ptr(at + 0x4c)? else { continue };
        let lod = match a.ptr(at + 0x54)? {
            Some(l) => Some((a.u32(l)? & 7, a.f32(l + 4)?)),
            None => None,
        };
        tobjs.push(TObj {
            id: a.u32(at + 0x08)?,
            src: a.u32(at + 0x0c)?,
            rotate: a.vec3(at + 0x10)?,
            scale: a.vec3(at + 0x1c)?,
            translate: a.vec3(at + 0x28)?,
            wrap_s: a.u32(at + 0x34)?,
            wrap_t: a.u32(at + 0x38)?,
            repeat_s: a.u8(at + 0x3c)?,
            repeat_t: a.u8(at + 0x3d)?,
            flags: a.u32(at + 0x40)?,
            blending: a.f32(at + 0x44)?,
            mag_filt: u32::from(a.u32(at + 0x48)? != 0),
            lod,
            image: load_image(a, img)?,
            tlut: a.ptr(at + 0x50)?.map(|p| load_tlut(a, p)).transpose()?,
            tev: match a.ptr(at + 0x58)? {
                Some(p) => load_tev(a, p)?,
                None => None,
            },
        });
    }
    let mat = a.ptr(o + 0x0c)?;
    if let Some(m) = mat {
        a.bytes(m, MATERIAL_SIZE)?;
    }
    let pe = match a.ptr(o + 0x14)? {
        Some(p) => {
            a.bytes(p, PE_SIZE)?;
            let b = |i: u32| a.u8(p + i);
            Some(PeDesc {
                flags: b(0)?,
                ref0: b(1)?,
                ref1: b(2)?,
                dest_alpha: b(3)?,
                kind: b(4)?,
                src: b(5)?,
                dst: b(6)?,
                logic_op: b(7)?,
                z_comp: b(8)?,
                alpha_comp0: b(9)?,
                alpha_op: b(10)?,
                alpha_comp1: b(11)?,
            })
        }
        None => None,
    };
    Ok(MObj {
        offset: o,
        render_mode: a.u32(o + 0x04)?,
        tobjs,
        ambient: mat
            .map(|m| a.rgba(m))
            .transpose()?
            .unwrap_or([0.5, 0.5, 0.5, 1.0]),
        diffuse: mat.map(|m| a.rgba(m + 4)).transpose()?.unwrap_or([1.0; 4]),
        specular: mat.map(|m| a.rgba(m + 8)).transpose()?.unwrap_or([1.0; 4]),
        alpha: mat.map(|m| a.f32(m + 0x0c)).transpose()?.unwrap_or(1.0),
        shininess: mat.map(|m| a.f32(m + 0x10)).transpose()?.unwrap_or(50.0),
        pe,
    })
}

pub fn load_pobjs(a: &Archive, first: u32) -> Result<Vec<PObj>> {
    let mut out = Vec::new();
    let mut o = Some(first);
    let mut seen = HashSet::new();
    while let Some(at) = o {
        if !seen.insert(at) || seen.len() > MAX_LIST {
            return malformed("primitive list loops back on itself");
        }
        a.bytes(at, POBJ_SIZE)?;
        o = a.ptr(at + 0x04)?;
        let Some(al) = a.ptr(at + 0x08)? else { continue };
        let mut attrs = Vec::new();
        let mut p = al;
        loop {
            let attr = a.u32(p)?;
            if attr == 0xff {
                break;
            }
            if attrs.len() >= 32 {
                return malformed("vertex descriptor list without an end");
            }
            a.bytes(p, 0x18)?;
            attrs.push(VtxAttr {
                attr,
                kind: a.u32(p + 0x04)?,
                cnt: a.u32(p + 0x08)?,
                comp_type: a.u32(p + 0x0c)?,
                shift: a.u8(p + 0x10)?,
                stride: a.u16(p + 0x12)?,
                data_off: a.u32(p + 0x14)?,
            });
            p = p.checked_add(0x18).ok_or(HsdError::OutOfBounds {
                offset: u64::from(p),
                len: 0x18,
            })?;
        }
        let flags = a.u16(at + 0x0c)?;
        let kind = match flags & 0x3000 {
            0x2000 => PObjKind::Envelope,
            0x1000 => PObjKind::Shape,
            _ => PObjKind::Rigid,
        };
        let contents = a.ptr(at + 0x14)?;
        let mut envelopes = Vec::new();
        if let (PObjKind::Envelope, Some(c)) = (kind, contents) {
            let mut q = c;
            while let Some(env) = a.ptr(q)? {
                if envelopes.len() >= 256 {
                    return malformed("envelope list without an end");
                }
                let mut list = Vec::new();
                let mut e = env;
                while let Some(j) = a.ptr(e)? {
                    if list.len() >= 64 {
                        return malformed("envelope without an end");
                    }
                    list.push((j, a.f32(e + 4)?));
                    e += 8;
                }
                envelopes.push(list);
                q += 4;
            }
        }
        out.push(PObj {
            flags,
            kind,
            attrs,
            dl_off: a.u32(at + 0x10)?,
            dl_size: u32::from(a.u16(at + 0x0e)?) * 32,
            envelopes,
            skin_joint: if kind == PObjKind::Rigid { contents } else { None },
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gx::dlist::decode_pobj;
    use crate::hsd::archive::tests::Builder;

    /// A small model: a root joint (an inverse bind matrix, a mesh with a textured material and
    /// a PE desc, one triangle) with a child joint (a skinned mesh) and a sibling.
    fn model() -> (Builder, u32) {
        let mut b = Builder::default();
        let root = b.alloc(JOBJ_SIZE);
        let child = b.alloc(JOBJ_SIZE);
        let sibling = b.alloc(JOBJ_SIZE);
        for j in [root, child, sibling] {
            for k in 0..3 {
                b.put_f32(j + 0x20 + k * 4, 1.0);
            }
        }
        b.put_f32(root + 0x2c, 5.0);
        b.put_ptr(root + 0x08, child);
        b.put_ptr(root + 0x0c, sibling);
        let ib = b.alloc(48);
        for k in [0, 5, 10] {
            b.put_f32(ib + k * 4, 1.0);
        }
        b.put_ptr(root + 0x38, ib);

        // the root's mesh: material, texture, image, PE, one triangle of s16 positions
        let dobj = b.alloc(DOBJ_SIZE);
        b.put_ptr(root + 0x10, dobj);
        let mobj = b.alloc(MOBJ_SIZE);
        b.put_ptr(dobj + 0x08, mobj);
        b.put_u32(mobj + 0x04, 0x4);
        let mat = b.alloc(MATERIAL_SIZE);
        b.put_bytes(mat, &[10, 20, 30, 255, 200, 200, 200, 255, 255, 255, 255, 255]);
        b.put_f32(mat + 0x0c, 1.0);
        b.put_ptr(mobj + 0x0c, mat);
        let pe = b.alloc(PE_SIZE);
        b.put_bytes(pe, &[0, 0, 0, 0, 1, 4, 5, 0, 3, 7, 0, 7]);
        b.put_ptr(mobj + 0x14, pe);
        let tobj = b.alloc(TOBJ_SIZE);
        b.put_ptr(mobj + 0x08, tobj);
        let img = b.alloc(0x18);
        let pixels = b.alloc(32);
        b.put_u32(img, pixels);
        b.put_u16(img + 4, 4);
        b.put_u16(img + 6, 4);
        b.put_u32(img + 8, 1);
        b.put_ptr(tobj + 0x4c, img);
        let pobj = b.alloc(POBJ_SIZE);
        b.put_ptr(dobj + 0x0c, pobj);
        let pos = b.alloc(18);
        for (i, v) in [0i16, 0, 0, 16, 0, 0, 0, 16, 0].iter().enumerate() {
            b.put_u16(pos + i as u32 * 2, *v as u16);
        }
        let attrs = b.alloc(0x18 * 2);
        b.put_u32(attrs, 9); // POS
        b.put_u32(attrs + 0x04, 2); // index8
        b.put_u32(attrs + 0x08, 1); // xyz
        b.put_u32(attrs + 0x0c, 3); // s16
        b.put_bytes(attrs + 0x10, &[4]);
        b.put_u16(attrs + 0x12, 6);
        b.put_u32(attrs + 0x14, pos);
        b.put_u32(attrs + 0x18, 0xff);
        b.put_ptr(pobj + 0x08, attrs);
        let dl = b.alloc(32);
        b.put_bytes(dl, &[0x90, 0, 3, 0, 1, 2]);
        b.put_u16(pobj + 0x0e, 1);
        b.put_u32(pobj + 0x10, dl);

        // the child's mesh: skinned to the root and the child, half each
        let dobj2 = b.alloc(DOBJ_SIZE);
        b.put_ptr(child + 0x10, dobj2);
        let pobj2 = b.alloc(POBJ_SIZE);
        b.put_ptr(dobj2 + 0x0c, pobj2);
        b.put_ptr(pobj2 + 0x08, attrs);
        b.put_u16(pobj2 + 0x0c, 0x2000);
        b.put_u16(pobj2 + 0x0e, 1);
        b.put_u32(pobj2 + 0x10, dl);
        let envs = b.alloc(8);
        let env = b.alloc(24);
        b.put_ptr(envs, env);
        b.put_ptr(env, root);
        b.put_f32(env + 4, 0.5);
        b.put_ptr(env + 8, child);
        b.put_f32(env + 12, 0.5);
        b.put_ptr(pobj2 + 0x14, envs);
        (b, root)
    }

    #[test]
    fn loads_a_small_model() {
        let (b, root) = model();
        let a = Archive::parse(&b.build()).unwrap();
        let t = load_joint(&a, root).unwrap();
        assert_eq!(t.joints.len(), 3);
        assert_eq!(t.joints[0].children, vec![1]);
        assert_eq!(t.joints[1].parent, Some(0));
        assert_eq!(t.joints[2].parent, None);
        assert_eq!(t.joints[0].trans, [5.0, 0.0, 0.0]);
        assert!(t.joints[0].inv_bind.is_some());
        assert_eq!(t.dobjs.len(), 2);
        let m = t.dobjs[0].mobj.as_ref().unwrap();
        assert_eq!(m.tobjs.len(), 1);
        assert_eq!((m.tobjs[0].image.width, m.tobjs[0].image.format), (4, 1));
        assert_eq!(m.pe.unwrap().kind, 1);
        assert_eq!(t.dobjs[1].joint, 1);
        let p = &t.dobjs[1].pobjs[0];
        assert_eq!(p.kind, PObjKind::Envelope);
        assert_eq!(p.envelopes, vec![vec![(root, 0.5), (t.joints[1].offset, 0.5)]]);
        let mesh = decode_pobj(&a, &t.dobjs[0].pobjs[0]).unwrap();
        assert_eq!(mesh.indices, vec![0, 1, 2]);
        assert_eq!(&mesh.pos[3..6], &[1.0, 0.0, 0.0]);
    }

    #[test]
    fn loops_and_bad_offsets_are_errors() {
        let (mut b, root) = model();
        b.put_ptr(root + 0x0c, root); // the root is its own sibling
        let a = Archive::parse(&b.build()).unwrap();
        assert!(load_joint(&a, root).is_err());
        let a = Archive::parse(&model().0.build()).unwrap();
        for off in [u32::MAX, u32::MAX - 3, a.len() as u32, a.len() as u32 - 4] {
            assert!(load_joint(&a, off).is_err());
            assert!(load_mobj(&a, off).is_err());
            assert!(load_pobjs(&a, off).is_err());
            assert!(load_image(&a, off).is_err());
            assert!(load_tlut(&a, off).is_err());
        }
    }

    /// Load and decode everything reachable; the result doesn't matter, only that it returns.
    fn load_all(a: &Archive, root: u32) {
        if let Ok(t) = load_joint(a, root) {
            for d in &t.dobjs {
                for p in &d.pobjs {
                    let _ = decode_pobj(a, p);
                }
            }
        }
    }

    #[test]
    fn truncated_models_never_panic() {
        let (b, root) = model();
        for n in 0..b.data.len() {
            let cut = Builder {
                data: b.data[..n].to_vec(),
                reloc: b.reloc.clone(),
                publics: Vec::new(),
            };
            if let Ok(a) = Archive::parse(&cut.build()) {
                assert!(load_joint(&a, root).is_err() || n >= root as usize + JOBJ_SIZE);
                load_all(&a, root);
            }
        }
    }

    /// A small xorshift, so the "random" damage is the same on every run.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    #[test]
    fn damaged_models_never_panic() {
        let (b, root) = model();
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for _ in 0..3000 {
            let mut d = Builder {
                data: b.data.clone(),
                reloc: b.reloc.clone(),
                publics: Vec::new(),
            };
            for _ in 0..1 + rng.below(8) {
                let at = rng.below(d.data.len());
                let v = match rng.below(4) {
                    0 => 0xff,
                    1 => 0,
                    2 => rng.next() as u8,
                    _ => d.data[at] ^ (1 << rng.below(8)),
                };
                d.data[at] = v;
            }
            // and now and then a word made a pointer, or a pointer's value replaced
            if rng.below(3) == 0 {
                let at = (rng.below(d.data.len() / 4) * 4) as u32;
                d.reloc.push(at);
            }
            if rng.below(3) == 0 {
                let r = d.reloc[rng.below(d.reloc.len())];
                let v = match rng.below(3) {
                    0 => u32::MAX - rng.below(64) as u32,
                    1 => (rng.below(d.data.len() / 4) * 4) as u32,
                    _ => rng.next() as u32,
                };
                d.put_u32(r, v);
            }
            if let Ok(a) = Archive::parse(&d.build()) {
                load_all(&a, root);
            }
        }
    }

    #[test]
    fn random_bytes_never_panic() {
        let mut rng = Rng(0x0123_4567_89ab_cdef);
        for _ in 0..300 {
            let len = 4 + rng.below(1024) * 4;
            let data: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
            // most words pointers, so the walk goes somewhere
            let reloc = (0..len as u32 / 4)
                .map(|i| i * 4)
                .filter(|_| rng.below(4) != 0)
                .collect();
            // pointers kept inside the block, or the walk ends at once
            let mut b = Builder {
                data,
                reloc,
                publics: Vec::new(),
            };
            for r in b.reloc.clone() {
                let v = (rng.below(len / 4) * 4) as u32;
                b.put_u32(r, v);
            }
            let a = Archive::parse(&b.build()).unwrap();
            for _ in 0..8 {
                load_all(&a, (rng.below(len / 4) * 4) as u32);
            }
        }
    }
}
