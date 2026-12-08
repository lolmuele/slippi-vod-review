//! GX display lists: a PObj's draw commands decoded into flat triangle lists.
//!
//! Ported from melee-3d-viewer's `decodePObj` (`src/render3d/hsd.ts`, MIT). A display list is a
//! run of draw commands: an opcode byte (primitive type in the top five bits), a big-endian vertex
//! count, then each vertex's attributes in descriptor order, each either inline ("direct") or an
//! 8/16-bit index into the attribute's array. Quads, strips and fans are turned into triangles.

use crate::hsd::archive::{Archive, Result};
use crate::hsd::scene::{PObj, VtxAttr};

pub const A_PNMTX: u32 = 0;
pub const A_POS: u32 = 9;
pub const A_NRM: u32 = 10;
pub const A_CLR0: u32 = 11;
pub const A_CLR1: u32 = 12;
pub const A_TEX0: u32 = 13;
pub const A_TEX1: u32 = 14;
pub const A_TEX2: u32 = 15;
pub const A_NBT: u32 = 25;

/// Vertices past this in one PObj are garbage, not a model.
const MAX_VERTICES: usize = 1 << 20;

/// A PObj's geometry: one entry per vertex in each array, and triangle (or point) indices.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    /// 3 per vertex.
    pub pos: Vec<f32>,
    /// 3 per vertex (`0, 0, 1` when the mesh has none).
    pub nrm: Vec<f32>,
    /// 2 per vertex: TEX0, TEX1, TEX2 (zeros when absent).
    pub uv: Vec<f32>,
    pub uv1: Vec<f32>,
    pub uv2: Vec<f32>,
    /// 4 per vertex, 0..1 (white when absent).
    pub clr: Vec<f32>,
    /// Each vertex's matrix slot (PNMTXIDX / 3): which envelope it is skinned by.
    pub mtx: Vec<f32>,
    /// Binormal and tangent (3 each) when the mesh has NBT normals, else empty.
    pub bin: Vec<f32>,
    pub tan: Vec<f32>,
    pub has_normals: bool,
    pub has_colors: bool,
    pub has_uv2: bool,
    pub indices: Vec<u32>,
    /// A list of points only (`GX_POINTS`), drawn a few pixels wide.
    pub points: bool,
}

impl Mesh {
    pub fn vertex_count(&self) -> usize {
        self.mtx.len()
    }
}

/// Bounds-checked big-endian reads straight from the archive's data block.
struct Rd<'a> {
    a: &'a Archive,
}

impl Rd<'_> {
    /// One component of `comp_type` (u8, s8, u16, s16, f32) scaled by `2^-shift`, and its size.
    fn comp(&self, at: u32, comp_type: u32, shift: u8) -> Result<(f32, u32)> {
        let s = 1.0 / (1u32 << shift.min(31)) as f32;
        Ok(match comp_type {
            0 => (f32::from(self.a.u8(at)?) * s, 1),
            1 => (f32::from(self.a.i8(at)?) * s, 1),
            2 => (f32::from(self.a.u16(at)?) * s, 2),
            3 => (f32::from(self.a.i16(at)?) * s, 2),
            _ => (self.a.f32(at)?, 4),
        })
    }

    /// A colour of `comp_type` (RGB565, RGB8, RGBX8, RGBA4, RGBA6, RGBA8) and its size.
    fn color(&self, at: u32, comp_type: u32) -> Result<([f32; 4], u32)> {
        let a = self.a;
        let b = |i: u32| -> Result<f32> { Ok(f32::from(a.u8(at + i)?) / 255.0) };
        Ok(match comp_type {
            0 => {
                let v = a.u16(at)?;
                (
                    [
                        f32::from((v >> 11) & 31) / 31.0,
                        f32::from((v >> 5) & 63) / 63.0,
                        f32::from(v & 31) / 31.0,
                        1.0,
                    ],
                    2,
                )
            }
            1 => ([b(0)?, b(1)?, b(2)?, 1.0], 3),
            2 => ([b(0)?, b(1)?, b(2)?, 1.0], 4),
            3 => {
                let v = a.u16(at)?;
                let n = |s: u16| f32::from((v >> s) & 15) / 15.0;
                ([n(12), n(8), n(4), n(0)], 2)
            }
            4 => {
                let v =
                    (u32::from(a.u8(at)?) << 16) | (u32::from(a.u8(at + 1)?) << 8) | u32::from(a.u8(at + 2)?);
                let n = |s: u32| ((v >> s) & 63) as f32 / 63.0;
                ([n(18), n(12), n(6), n(0)], 3)
            }
            _ => ([b(0)?, b(1)?, b(2)?, b(3)?], 4),
        })
    }

    /// Read one non-colour attribute's components into `out`; returns its size in bytes.
    fn attr(&self, t: &VtxAttr, at: u32, out: &mut Vec<f32>) -> Result<u32> {
        let attr = if t.attr == A_NBT { A_NRM } else { t.attr };
        let n = match attr {
            A_POS => {
                if t.cnt == 0 {
                    2
                } else {
                    3
                }
            }
            A_NRM => {
                if t.attr == A_NBT {
                    9
                } else {
                    3
                }
            }
            13..=20 => {
                if t.cnt == 0 {
                    1
                } else {
                    2
                }
            }
            _ => 0,
        };
        // normals use a fixed fraction: s8 = 6 bits, s16 = 14 bits
        let shift = if attr == A_NRM {
            match t.comp_type {
                1 => 6,
                3 => 14,
                _ => 0,
            }
        } else {
            t.shift
        };
        let mut size = 0;
        for _ in 0..n {
            let (v, sz) = self.comp(at + size, t.comp_type, shift)?;
            out.push(v);
            size += sz;
        }
        if attr == A_POS && n == 2 {
            out.push(0.0);
        }
        if (13..=20).contains(&attr) && n == 1 {
            out.push(0.0);
        }
        Ok(size)
    }
}

/// Decode a PObj's display list into triangles (or points). Malformed lists end the decode with an
/// error; a list that simply ends early (a zero opcode run or a non-draw opcode) stops there.
pub fn decode_pobj(a: &Archive, p: &PObj) -> Result<Mesh> {
    let rd = Rd { a };
    let has = |x: u32| {
        p.attrs
            .iter()
            .any(|t| t.attr == x || (x == A_NRM && t.attr == A_NBT))
    };
    let has_nbt = p.attrs.iter().any(|t| t.attr == A_NBT);
    let mut m = Mesh {
        has_normals: has(A_NRM),
        has_colors: has(A_CLR0),
        has_uv2: has(A_TEX2),
        ..Mesh::default()
    };
    let mut pts: Vec<u32> = Vec::new();
    let mut scratch: Vec<f32> = Vec::with_capacity(9);
    let mut o = p.dl_off;
    let end = (p.dl_off as usize)
        .saturating_add(p.dl_size as usize)
        .min(a.len());
    while (o as usize) < end {
        let op = a.u8(o)?;
        o += 1;
        if op == 0 {
            continue;
        }
        let prim = op & 0xf8;
        if prim < 0x80 {
            break; // not a draw command: the list is over
        }
        let count = u32::from(a.u16(o)?);
        o += 2;
        let first = m.mtx.len() as u32;
        if m.mtx.len() + count as usize > MAX_VERTICES {
            return crate::hsd::archive::malformed("display list with too many vertices");
        }
        for _ in 0..count {
            let mut mtx = 0.0;
            let (mut got_pos, mut got_n, mut got_c, mut got_t, mut got_t1, mut got_t2) =
                (false, false, false, false, false, false);
            for t in &p.attrs {
                let at = if t.kind == 1 {
                    // direct
                    if t.attr <= 8 {
                        let val = a.u8(o)?;
                        o += 1;
                        if t.attr == A_PNMTX {
                            mtx = f32::from(val) / 3.0;
                        }
                        continue;
                    }
                    o
                } else {
                    let i = if t.kind == 2 {
                        let v = u32::from(a.u8(o)?);
                        o += 1;
                        v
                    } else {
                        let v = u32::from(a.u16(o)?);
                        o += 2;
                        v
                    };
                    t.data_off.wrapping_add(i.wrapping_mul(u32::from(t.stride)))
                };
                let attr = if t.attr == A_NBT { A_NRM } else { t.attr };
                let size = if attr == A_CLR0 || attr == A_CLR1 {
                    let (c, sz) = rd.color(at, t.comp_type)?;
                    if attr == A_CLR0 {
                        m.clr.extend_from_slice(&c);
                        got_c = true;
                    }
                    sz
                } else if t.attr == A_NBT {
                    scratch.clear();
                    let sz = rd.attr(t, at, &mut scratch)?;
                    m.nrm.extend_from_slice(&scratch[0..3]);
                    m.bin.extend_from_slice(&scratch[3..6]);
                    m.tan.extend_from_slice(&scratch[6..9]);
                    got_n = true;
                    sz
                } else {
                    let target = match attr {
                        A_POS => {
                            got_pos = true;
                            &mut m.pos
                        }
                        A_NRM => {
                            got_n = true;
                            &mut m.nrm
                        }
                        A_TEX0 => {
                            got_t = true;
                            &mut m.uv
                        }
                        A_TEX1 => {
                            got_t1 = true;
                            &mut m.uv1
                        }
                        A_TEX2 => {
                            got_t2 = true;
                            &mut m.uv2
                        }
                        _ => {
                            scratch.clear();
                            &mut scratch
                        }
                    };
                    rd.attr(t, at, target)?
                };
                if t.kind == 1 {
                    o += size;
                }
            }
            if !got_pos {
                m.pos.extend_from_slice(&[0.0; 3]);
            }
            if !got_n {
                m.nrm.extend_from_slice(&[0.0, 0.0, 1.0]);
            }
            if has_nbt && m.bin.len() < m.nrm.len() {
                m.bin.extend_from_slice(&[0.0; 3]);
                m.tan.extend_from_slice(&[0.0; 3]);
            }
            if !got_c {
                m.clr.extend_from_slice(&[1.0; 4]);
            }
            if !got_t {
                m.uv.extend_from_slice(&[0.0; 2]);
            }
            if !got_t1 {
                m.uv1.extend_from_slice(&[0.0; 2]);
            }
            if m.has_uv2 && !got_t2 {
                m.uv2.extend_from_slice(&[0.0; 2]);
            }
            m.mtx.push(mtx);
        }
        let n = count;
        let idx = &mut m.indices;
        match prim {
            0x90 => {
                let mut i = 0;
                while i + 2 < n {
                    idx.extend_from_slice(&[first + i, first + i + 1, first + i + 2]);
                    i += 3;
                }
            }
            0x98 => {
                for i in 0..n.saturating_sub(2) {
                    if i & 1 == 1 {
                        idx.extend_from_slice(&[first + i + 1, first + i, first + i + 2]);
                    } else {
                        idx.extend_from_slice(&[first + i, first + i + 1, first + i + 2]);
                    }
                }
            }
            0xa0 => {
                for i in 1..n.saturating_sub(1) {
                    idx.extend_from_slice(&[first, first + i, first + i + 1]);
                }
            }
            0x80 | 0x88 => {
                let mut i = 0;
                while i + 3 < n {
                    let q = first + i;
                    idx.extend_from_slice(&[q, q + 1, q + 2, q, q + 2, q + 3]);
                    i += 4;
                }
            }
            0xb8 => pts.extend(first..first + n),
            _ => {} // lines are not drawn
        }
    }
    // (a list of points alone is drawn as its points)
    if m.indices.is_empty() && !pts.is_empty() {
        m.points = true;
        m.indices = pts;
    }
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::archive::tests::Builder;
    use crate::hsd::scene::PObjKind;

    fn attr(
        attr: u32,
        kind: u32,
        cnt: u32,
        comp_type: u32,
        shift: u8,
        stride: u16,
        data_off: u32,
    ) -> VtxAttr {
        VtxAttr {
            attr,
            kind,
            cnt,
            comp_type,
            shift,
            stride,
            data_off,
        }
    }

    /// Four positions as s16 with 4 fractional bits (index8), a direct PNMTXIDX, and one quad.
    fn quad_archive(prim: u8) -> (Archive, PObj) {
        let mut b = Builder::default();
        let posarr = b.alloc(4 * 6);
        let verts: [[i16; 3]; 4] = [[0, 0, 0], [16, 0, 0], [16, 16, 0], [0, 16, 0]];
        for (i, v) in verts.iter().enumerate() {
            for (c, x) in v.iter().enumerate() {
                b.put_u16(posarr + (i * 6 + c * 2) as u32, *x as u16);
            }
        }
        let dl = b.alloc(32);
        let mut cmd = vec![prim, 0, 4];
        for i in 0..4u8 {
            cmd.extend_from_slice(&[i * 3, i]); // pnmtx = slot i, pos index i
        }
        b.put_bytes(dl, &cmd);
        let a = Archive::parse(&b.build()).unwrap();
        let p = PObj {
            flags: 0,
            kind: PObjKind::Rigid,
            attrs: vec![
                attr(A_PNMTX, 1, 0, 0, 0, 0, 0),
                attr(A_POS, 2, 1, 3, 4, 6, posarr),
            ],
            dl_off: dl,
            dl_size: 32,
            envelopes: vec![],
            skin_joint: None,
        };
        (a, p)
    }

    #[test]
    fn decodes_a_quad_into_two_triangles() {
        let (a, p) = quad_archive(0x80);
        let m = decode_pobj(&a, &p).unwrap();
        assert_eq!(m.vertex_count(), 4);
        assert_eq!(&m.pos[3..6], &[1.0, 0.0, 0.0]);
        assert_eq!(&m.pos[6..9], &[1.0, 1.0, 0.0]);
        assert_eq!(m.mtx, vec![0.0, 1.0, 2.0, 3.0]);
        assert_eq!(m.indices, vec![0, 1, 2, 0, 2, 3]);
        assert_eq!(&m.nrm[0..3], &[0.0, 0.0, 1.0]);
        assert!(!m.has_normals);
    }

    #[test]
    fn strips_and_fans() {
        let (a, p) = quad_archive(0x98);
        assert_eq!(decode_pobj(&a, &p).unwrap().indices, vec![0, 1, 2, 2, 1, 3]);
        let (a, p) = quad_archive(0xa0);
        assert_eq!(decode_pobj(&a, &p).unwrap().indices, vec![0, 1, 2, 0, 2, 3]);
        let (a, p) = quad_archive(0xb8);
        let m = decode_pobj(&a, &p).unwrap();
        assert!(m.points);
        assert_eq!(m.indices, vec![0, 1, 2, 3]);
    }

    #[test]
    fn direct_float_attributes_and_colors() {
        let mut b = Builder::default();
        let dl = b.alloc(96);
        let mut cmd = vec![0x90, 0, 3];
        for i in 0..3 {
            for c in [i as f32, 2.0, 3.0] {
                cmd.extend_from_slice(&c.to_be_bytes());
            }
            cmd.extend_from_slice(&[255, 0, 0, 128]); // RGBA8
            cmd.extend_from_slice(&0.5f32.to_be_bytes());
            cmd.extend_from_slice(&0.25f32.to_be_bytes());
        }
        b.put_bytes(dl, &cmd);
        let a = Archive::parse(&b.build()).unwrap();
        let p = PObj {
            flags: 0,
            kind: PObjKind::Rigid,
            attrs: vec![
                attr(A_POS, 1, 1, 4, 0, 0, 0),
                attr(A_CLR0, 1, 1, 5, 0, 0, 0),
                attr(A_TEX0, 1, 1, 4, 0, 0, 0),
            ],
            dl_off: dl,
            dl_size: 96,
            envelopes: vec![],
            skin_joint: None,
        };
        let m = decode_pobj(&a, &p).unwrap();
        assert_eq!(m.pos, vec![0.0, 2.0, 3.0, 1.0, 2.0, 3.0, 2.0, 2.0, 3.0]);
        assert_eq!(&m.clr[0..4], &[1.0, 0.0, 0.0, 128.0 / 255.0]);
        assert_eq!(&m.uv[0..2], &[0.5, 0.25]);
        assert_eq!(m.indices, vec![0, 1, 2]);
        assert!(m.has_colors);
    }

    #[test]
    fn truncated_lists_are_errors_not_panics() {
        let (a, mut p) = quad_archive(0x80);
        p.dl_size = 4096; // runs past the data block: clamped, then the read fails or ends
        let _ = decode_pobj(&a, &p);
        let (a, mut p) = quad_archive(0x80);
        p.attrs[1].data_off = 0xffff_fff0; // indices point outside the archive
        assert!(decode_pobj(&a, &p).is_err());
        let (a, mut p) = quad_archive(0x80);
        p.attrs[1].stride = 0xffff;
        assert!(decode_pobj(&a, &p).is_err());
    }
}
