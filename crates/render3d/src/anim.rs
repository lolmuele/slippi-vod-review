//! Joint animation: figatrees (the per-joint keyframe tracks of a fighter's animations, one HSD
//! archive per animation inside `PlXxAJ.dat`) and their keyframe interpolation.
//!
//! Written from HSDLib's description of the format (MIT, Ploaj: `HSD_FigaTree`, `HSD_Track`,
//! `FOBJ_Decoder`, `FOBJ_Player`), in our own plain-`f32` code; nothing here comes from
//! melee-3d-viewer or the decompilation. Every read is bounds-checked, so a damaged file gives
//! [`HsdError`], never a panic.

use crate::hsd::archive::{Archive, HsdError, Result};
use crate::hsd::scene::JointTree;

/// Joint track types (`HSD_A_J_*`): the joint value a track drives.
pub mod track {
    pub const ROT_X: u8 = 1;
    pub const ROT_Y: u8 = 2;
    pub const ROT_Z: u8 = 3;
    pub const TRA_X: u8 = 5;
    pub const TRA_Y: u8 = 6;
    pub const TRA_Z: u8 = 7;
    pub const SCA_X: u8 = 8;
    pub const SCA_Y: u8 = 9;
    pub const SCA_Z: u8 = 10;
}

/// How a key interpolates (`HSD_A_OP_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    /// Hold the value until the next key.
    Constant,
    Linear,
    /// Hermite spline with a zero slope at this key.
    Spline0,
    /// Hermite spline with this key's slope.
    Spline,
    /// Only a slope: sets the slope the next segment leaves with.
    Slope,
    /// Only a value: jumps to it.
    Key,
}

impl Op {
    fn from_bits(b: u32) -> Option<Op> {
        Some(match b {
            1 => Op::Constant,
            2 => Op::Linear,
            3 => Op::Spline0,
            4 => Op::Spline,
            5 => Op::Slope,
            6 => Op::Key,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub frame: f32,
    pub value: f32,
    /// The slope (value change per frame) for spline and slope keys.
    pub tan: f32,
    pub op: Op,
}

/// One track of one joint.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// See [`track`].
    pub kind: u8,
    /// The frame the track's clock starts at (`HSD_Track` +2).
    pub start: f32,
    pub keys: Vec<Key>,
}

/// More keys in one track than this is a damaged file (a track's data is at most 64 KiB).
const MAX_KEYS: usize = 1 << 16;
/// More joints than this in an animation is a damaged file (fighters have under 128).
const MAX_NODES: usize = 1024;
const TRACK_SIZE: u32 = 0x0c;
const FIGATREE_SIZE: usize = 0x14;

/// Reads the packed key data: little-endian numbers in the track's formats.
struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N]> {
        let end = self.at.checked_add(N);
        let s = end
            .and_then(|e| self.b.get(self.at..e))
            .ok_or(HsdError::OutOfBounds {
                offset: self.at as u64,
                len: N,
            })?;
        self.at += N;
        let mut out = [0u8; N];
        out.copy_from_slice(s);
        Ok(out)
    }

    /// A variable-length unsigned number: 7 bits a byte, low bits first, high bit = more.
    fn packed(&mut self) -> Result<u32> {
        let mut v: u32 = 0;
        for shift in (0..35).step_by(7) {
            let [b] = self.bytes::<1>()?;
            v |= u32::from(b & 0x7f).checked_shl(shift).unwrap_or(0);
            if b & 0x80 == 0 {
                return Ok(v);
            }
        }
        Err(HsdError::Malformed("animation key number too long".into()))
    }

    /// A number in the format a flag byte gives: bits 5..7 the type (float, s16, u16, s8, u8),
    /// bits 0..4 the power of two the integer types are divided by.
    fn number(&mut self, flag: u8) -> Result<f32> {
        let scale = (1u64 << (flag & 0x1f)) as f32;
        Ok(match flag & 0xe0 {
            0x00 => f32::from_le_bytes(self.bytes()?),
            0x20 => f32::from(i16::from_le_bytes(self.bytes()?)) / scale,
            0x40 => f32::from(u16::from_le_bytes(self.bytes()?)) / scale,
            0x60 => f32::from(i8::from_le_bytes(self.bytes()?)) / scale,
            0x80 => f32::from(self.bytes::<1>()?[0]) / scale,
            f => return Err(HsdError::Malformed(format!("animation value format {f:#x}"))),
        })
    }
}

/// Decode a track's key data. Each run starts with a packed number: the low 4 bits the
/// interpolation, the rest the run's key count minus one; 0 ends the data. Value, slope and the
/// frames to the next key follow per key, as the interpolation needs them.
pub fn decode_keys(data: &[u8], value_flag: u8, tan_flag: u8) -> Result<Vec<Key>> {
    let mut r = Reader { b: data, at: 0 };
    let mut keys = Vec::new();
    let mut clock: f32 = 0.0;
    while r.at < data.len() {
        let head = r.packed()?;
        if head & 0x0f == 0 {
            break;
        }
        let op = Op::from_bits(head & 0x0f)
            .ok_or_else(|| HsdError::Malformed(format!("animation interpolation {}", head & 0x0f)))?;
        let n = (head >> 4) as usize + 1;
        if keys.len() + n > MAX_KEYS {
            return Err(HsdError::Malformed("too many animation keys".into()));
        }
        for _ in 0..n {
            let (mut value, mut tan, mut wait) = (0.0, 0.0, 0);
            match op {
                // a key, like a constant, is followed by the frames to the next (the game's
                // `FObjAnimKey` goes on to load a wait)
                Op::Constant | Op::Linear | Op::Spline0 | Op::Key => {
                    value = r.number(value_flag)?;
                    wait = r.packed()?;
                }
                Op::Spline => {
                    value = r.number(value_flag)?;
                    tan = r.number(tan_flag)?;
                    wait = r.packed()?;
                }
                Op::Slope => tan = r.number(tan_flag)?,
            }
            keys.push(Key {
                frame: clock,
                value,
                tan,
                op,
            });
            clock += wait as f32;
        }
    }
    Ok(keys)
}

/// Cubic Hermite between `p0` (slope `d0`) and `p1` (slope `d1`), `len` frames apart, at `t`
/// frames after the first.
fn hermite(t: f32, len: f32, p0: f32, p1: f32, d0: f32, d1: f32) -> f32 {
    let s = t / len;
    let (s2, s3) = (s * s, s * s * s);
    let h00 = 2.0 * s3 - 3.0 * s2 + 1.0;
    let h01 = -2.0 * s3 + 3.0 * s2;
    let h10 = s3 - 2.0 * s2 + s;
    let h11 = s3 - s2;
    h00 * p0 + h01 * p1 + len * (h10 * d0 + h11 * d1)
}

impl Track {
    /// The track's value at `frame` of the animation.
    pub fn sample(&self, frame: f32) -> f32 {
        sample(&self.keys, frame + self.start)
    }
}

/// The value of `keys` at `frame`. The keys are walked up to the segment holding `frame`; each
/// segment interpolates as the key that starts it says, with the slopes the spline and slope keys
/// set. Before the first key the first value holds, after the last the last.
pub fn sample(keys: &[Key], frame: f32) -> f32 {
    let Some(last) = keys.last() else {
        return 0.0;
    };
    if keys.len() > 1 && frame >= last.frame {
        return last.value;
    }
    let (mut p0, mut p1, mut d0, mut d1, mut t0, mut t1) = (0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32, 0.0f32);
    // the interpolation of the segment ending at the current key, and the current key's
    let mut seg = Op::Constant;
    let mut op = Op::Constant;
    for k in keys {
        seg = op;
        op = k.op;
        match op {
            Op::Constant | Op::Linear => {
                p0 = p1;
                p1 = k.value;
                if seg != Op::Slope {
                    d0 = d1;
                    d1 = 0.0;
                }
                t0 = t1;
                t1 = k.frame;
            }
            Op::Spline0 => {
                p0 = p1;
                p1 = k.value;
                d0 = d1;
                d1 = 0.0;
                t0 = t1;
                t1 = k.frame;
            }
            Op::Spline => {
                p0 = p1;
                p1 = k.value;
                d0 = d1;
                d1 = k.tan;
                t0 = t1;
                t1 = k.frame;
            }
            Op::Slope => {
                d0 = d1;
                d1 = k.tan;
            }
            Op::Key => {
                p0 = k.value;
                p1 = k.value;
            }
        }
        if t1 > frame && op != Op::Slope {
            break;
        }
        seg = op;
    }
    if frame <= t0 {
        return p0;
    }
    if frame >= t1 {
        return p1;
    }
    let len = t1 - t0;
    match seg {
        _ if len <= 0.0 => p0,
        Op::Linear => p0 + (p1 - p0) * (frame - t0) / len,
        Op::Spline | Op::Spline0 | Op::Slope => hermite(frame - t0, len, p0, p1, d0, d1),
        Op::Constant | Op::Key => p0,
    }
}

/// A figatree: one track list per joint (preorder, as the model's joints), and its length.
#[derive(Clone, Debug, PartialEq)]
pub struct FigaTree {
    pub frame_count: f32,
    pub nodes: Vec<Vec<Track>>,
}

impl FigaTree {
    /// Parse the figatree at `at`.
    pub fn parse(a: &Archive, at: u32) -> Result<FigaTree> {
        a.bytes(at, FIGATREE_SIZE)?;
        let frame_count = a.f32(at + 0x08)?;
        let frame_count = if frame_count.is_finite() && frame_count >= 0.0 {
            frame_count
        } else {
            0.0
        };
        let (Some(counts), Some(tracks)) = (a.ptr(at + 0x0c)?, a.ptr(at + 0x10)?) else {
            return Ok(FigaTree {
                frame_count,
                nodes: Vec::new(),
            });
        };
        // per joint its track count, the list ended by 0xff
        let per_joint: Vec<u8> = a
            .tail(counts)
            .iter()
            .take(MAX_NODES + 1)
            .copied()
            .take_while(|&c| c != 0xff)
            .collect();
        if per_joint.len() > MAX_NODES {
            return Err(HsdError::Malformed("animation for too many joints".into()));
        }
        let mut nodes = Vec::with_capacity(per_joint.len());
        let mut t: u32 = 0;
        for n in per_joint {
            let mut list = Vec::with_capacity(usize::from(n));
            for _ in 0..n {
                let o = tracks
                    .checked_add(t * TRACK_SIZE)
                    .ok_or(HsdError::Malformed("animation track past the end".into()))?;
                a.bytes(o, TRACK_SIZE as usize)?;
                t += 1;
                let len = usize::from(a.u16(o)?);
                let start = f32::from(a.i16(o + 2)?);
                let kind = a.u8(o + 4)?;
                let (vf, tf) = (a.u8(o + 5)?, a.u8(o + 6)?);
                let keys = match a.ptr(o + 8)? {
                    Some(buf) => decode_keys(a.bytes(buf, len)?, vf, tf)?,
                    None => Vec::new(),
                };
                list.push(Track { kind, start, keys });
            }
            nodes.push(list);
        }
        Ok(FigaTree { frame_count, nodes })
    }
}

/// A joint's scale, rotation (Euler, radians, applied X then Y then Z) and translation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Srt {
    pub scale: [f32; 3],
    pub rot: [f32; 3],
    pub trans: [f32; 3],
}

/// Every joint's rest values (what the file has).
pub fn rest_pose(tree: &JointTree) -> Vec<Srt> {
    tree.joints
        .iter()
        .map(|j| Srt {
            scale: j.scale,
            rot: j.rot,
            trans: j.trans,
        })
        .collect()
}

impl FigaTree {
    /// The joints' values at `frame`: each joint's rest values, with the ones this animation has
    /// tracks for replaced. Joint `i` takes node `i` (a model's own joints come first in
    /// [`JointTree::joints`], so instance copies are left at rest).
    pub fn pose(&self, tree: &JointTree, frame: f32) -> Vec<Srt> {
        let mut out = rest_pose(tree);
        for (srt, tracks) in out.iter_mut().zip(&self.nodes) {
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
        out
    }
}

/// One animation of a fighter's animation file.
#[derive(Clone, Debug)]
pub struct Animation {
    /// The name between `_ACTION_` and `_figatree` (`Wait1`, `Dash`, ...).
    pub name: String,
    pub tree: FigaTree,
    /// Where its archive starts in the animation file (what the fighter's action table names it
    /// by: [`crate::actions::ActionEntry::offset`]).
    pub offset: u32,
    /// The tracks of parts the fighter's own model hasn't got ([`crate::copies`]).
    pub more: Vec<Vec<Track>>,
}

/// Every animation in a fighter's animation file (`PlFxAJ.dat`): HSD archives one after the
/// other, each starting on a 32-byte boundary, each with one `..._figatree` root. Animations that
/// don't parse are skipped and counted in `damaged`.
#[derive(Clone, Debug, Default)]
pub struct AnimationFile {
    pub animations: Vec<Animation>,
    pub damaged: usize,
}

/// More archives than this in one animation file is a damaged file (fighters have a few hundred).
const MAX_ANIMATIONS: usize = 4096;

impl AnimationFile {
    pub fn parse(file: &[u8]) -> AnimationFile {
        let mut out = AnimationFile::default();
        let mut at = 0usize;
        while at + 0x20 <= file.len() && out.animations.len() + out.damaged < MAX_ANIMATIONS {
            let size = file
                .get(at..at + 4)
                .map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize);
            if size < 0x20 {
                break;
            }
            let end = at.saturating_add(size).min(file.len());
            match Self::one(&file[at..end]) {
                Some(mut a) => {
                    a.offset = u32::try_from(at).unwrap_or(u32::MAX);
                    out.animations.push(a);
                }
                None => out.damaged += 1,
            }
            at = at.saturating_add(size).saturating_add(0x1f) & !0x1f;
        }
        out
    }

    fn one(bytes: &[u8]) -> Option<Animation> {
        let a = Archive::parse(bytes).ok()?;
        let (name, root) = a.publics.iter().find(|(n, _)| n.ends_with("_figatree"))?;
        let short = name.strip_suffix("_figatree")?;
        let short = short.rsplit_once("_ACTION_").map_or(short, |(_, s)| s);
        Some(Animation {
            more: Vec::new(),
            name: short.to_owned(),
            tree: FigaTree::parse(&a, *root).ok()?,
            offset: 0,
        })
    }

    pub fn get(&self, name: &str) -> Option<&Animation> {
        self.animations.iter().find(|a| a.name == name)
    }

    /// The index in [`AnimationFile::animations`] of the animation whose archive starts at
    /// `offset` in the file.
    pub fn index_at(&self, offset: u32) -> Option<usize> {
        self.animations.iter().position(|a| a.offset == offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::archive::tests::{Builder, fuzz};

    fn key(frame: f32, value: f32, tan: f32, op: Op) -> Key {
        Key {
            frame,
            value,
            tan,
            op,
        }
    }

    #[test]
    fn decodes_runs_of_keys_in_each_format() {
        // two linear keys as floats 10 frames apart, then one constant key, then the end
        let mut d = vec![0x12];
        d.extend_from_slice(&1.5f32.to_le_bytes());
        d.push(10);
        d.extend_from_slice(&(-2.0f32).to_le_bytes());
        d.push(5);
        d.push(0x01);
        d.extend_from_slice(&4.0f32.to_le_bytes());
        d.push(0);
        d.push(0);
        let k = decode_keys(&d, 0x00, 0x00).unwrap();
        assert_eq!(
            k,
            vec![
                key(0.0, 1.5, 0.0, Op::Linear),
                key(10.0, -2.0, 0.0, Op::Linear),
                key(15.0, 4.0, 0.0, Op::Constant)
            ]
        );
        // s16 values over 2^4, u8 slopes over 2^1, a two-byte frame count (200)
        let mut d = vec![0x04];
        d.extend_from_slice(&(-32i16).to_le_bytes());
        d.push(6);
        d.extend_from_slice(&[0xc8, 0x01]);
        let k = decode_keys(&d, 0x20 | 4, 0x80 | 1).unwrap();
        assert_eq!(k, vec![key(0.0, -2.0, 3.0, Op::Spline)]);
        // a packed number spanning bytes: 0x95 0x01 = 0x15 + (1 << 7) = 149 -> op 5, 10 keys
        let d = [0x95, 0x00];
        assert!(decode_keys(&d, 0, 0).is_err()); // ten slopes promised, none there
        // two keys (a particle track's): each value is followed by the frames to the next
        let mut d = vec![0x16];
        d.extend_from_slice(&f32::from_bits(9 << 6).to_le_bytes());
        d.push(10);
        d.extend_from_slice(&f32::from_bits(266 << 6).to_le_bytes());
        d.push(0);
        let k = decode_keys(&d, 0x00, 0x00).unwrap();
        assert_eq!(k.len(), 2);
        assert_eq!((k[1].frame, k[1].value.to_bits() >> 6), (10.0, 266));
    }

    #[test]
    fn bad_key_data_is_an_error() {
        assert!(decode_keys(&[0x07], 0, 0).is_err()); // interpolation 7
        assert!(decode_keys(&[0x02, 0, 0], 0, 0).is_err()); // a float cut short
        assert!(decode_keys(&[0x02], 0xa0, 0).is_err()); // value format 0xa0
        assert!(decode_keys(&[0xff, 0xff, 0xff, 0xff, 0xff, 0xff], 0, 0).is_err());
        assert_eq!(decode_keys(&[], 0, 0).unwrap(), vec![]);
    }

    #[test]
    fn interpolates_each_kind_of_segment() {
        let lin = [key(0.0, 0.0, 0.0, Op::Linear), key(10.0, 10.0, 0.0, Op::Linear)];
        assert_eq!(sample(&lin, -5.0), 0.0);
        assert_eq!(sample(&lin, 2.5), 2.5);
        assert_eq!(sample(&lin, 10.0), 10.0);
        assert_eq!(sample(&lin, 99.0), 10.0);
        let con = [key(0.0, 1.0, 0.0, Op::Constant), key(4.0, 3.0, 0.0, Op::Constant)];
        assert_eq!(sample(&con, 3.9), 1.0);
        assert_eq!(sample(&con, 4.0), 3.0);
        // a spline with zero slopes is smoothstep: halfway is halfway, a quarter is 0.15625
        let spl = [key(0.0, 0.0, 0.0, Op::Spline), key(8.0, 1.0, 0.0, Op::Spline)];
        assert!((sample(&spl, 4.0) - 0.5).abs() < 1e-6);
        assert!((sample(&spl, 2.0) - 0.15625).abs() < 1e-6);
        // slopes equal to the straight line's give the straight line
        let spl = [key(0.0, 0.0, 0.5, Op::Spline), key(8.0, 4.0, 0.5, Op::Spline)];
        assert!((sample(&spl, 3.0) - 1.5).abs() < 1e-6);
        // a slope key sets the slope the next spline segment starts with
        let slp = [
            key(0.0, 0.0, 0.0, Op::Spline0),
            key(0.0, 0.0, 0.5, Op::Slope),
            key(8.0, 4.0, 0.5, Op::Spline),
        ];
        assert!((sample(&slp, 3.0) - 1.5).abs() < 1e-6);
        assert_eq!(sample(&[key(0.0, 7.0, 0.0, Op::Key)], 3.0), 7.0);
        assert_eq!(sample(&[], 3.0), 0.0);
        let t = Track {
            kind: track::ROT_X,
            start: 2.0,
            keys: lin.to_vec(),
        };
        assert_eq!(t.sample(2.5), 4.5);
    }

    /// A figatree for two joints: the first with a linear X translation track, the second none.
    fn figatree() -> (Builder, u32) {
        let mut b = Builder::default();
        let root = b.alloc(FIGATREE_SIZE);
        b.public("PlyTest5K_Share_ACTION_Wait1_figatree", root);
        b.put_f32(root + 8, 20.0);
        let counts = b.alloc(4);
        b.put_bytes(counts, &[1, 0, 0xff]);
        let tracks = b.alloc(TRACK_SIZE as usize);
        let mut keys = vec![0x12];
        keys.extend_from_slice(&0.0f32.to_le_bytes());
        keys.push(10);
        keys.extend_from_slice(&5.0f32.to_le_bytes());
        keys.push(0);
        let buf = b.alloc(keys.len());
        b.put_bytes(buf, &keys);
        b.put_u16(tracks, keys.len() as u16);
        b.put_bytes(tracks + 4, &[track::TRA_X, 0, 0]);
        b.put_ptr(tracks + 8, buf);
        b.put_ptr(root + 0x0c, counts);
        b.put_ptr(root + 0x10, tracks);
        (b, root)
    }

    #[test]
    fn parses_a_figatree_and_poses_joints() {
        let (b, root) = figatree();
        let a = Archive::parse(&b.build()).unwrap();
        let f = FigaTree::parse(&a, root).unwrap();
        assert_eq!(f.frame_count, 20.0);
        assert_eq!(f.nodes.len(), 2);
        assert_eq!(f.nodes[0][0].kind, track::TRA_X);
        assert!(f.nodes[1].is_empty());
        assert_eq!(f.nodes[0][0].sample(5.0), 2.5);
        // two figatree archives back to back, the second at the next 32-byte boundary
        let one = b.build();
        let mut file = one.clone();
        file.resize(one.len().next_multiple_of(0x20), 0);
        file.extend_from_slice(&one);
        let anims = AnimationFile::parse(&file);
        assert_eq!(anims.animations.len(), 2);
        assert_eq!(anims.damaged, 0);
        assert_eq!(anims.get("Wait1").map(|a| a.tree.frame_count), Some(20.0));
        assert!(anims.get("Dash").is_none());
    }

    #[test]
    fn damaged_figatrees_never_panic() {
        let (b, _) = figatree();
        fuzz(&b, |a| {
            if let Some(&(_, root)) = a.publics.first()
                && let Ok(f) = FigaTree::parse(a, root)
            {
                for t in f.nodes.iter().flatten() {
                    let _ = t.sample(3.0);
                }
            }
        });
        let one = b.build();
        for n in 0..one.len() {
            AnimationFile::parse(&one[..n]);
        }
        let mut rng = crate::hsd::archive::tests::Rng(42);
        for _ in 0..500 {
            let mut f = one.clone();
            for _ in 0..4 {
                let at = rng.below(f.len());
                f[at] = rng.next() as u8;
            }
            AnimationFile::parse(&f);
            let data: Vec<u8> = (0..rng.below(64)).map(|_| rng.next() as u8).collect();
            if let Ok(k) = decode_keys(&data, rng.next() as u8, rng.next() as u8) {
                let _ = sample(&k, rng.below(100) as f32);
            }
        }
    }

    /// Real animation files from `SVR_MELEE_ISO`; skipped (passes) without it.
    #[test]
    fn real_animations_when_available() {
        let Some(mut files) = crate::iso::GameFiles::from_env() else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        let model = crate::fighter::FighterModel::load(&mut files, "PlFxNr.dat").unwrap();
        for name in ["PlFxAJ.dat", "PlMrAJ.dat", "PlKbAJ.dat", "PlPpAJ.dat"] {
            let f = AnimationFile::parse(&files.read(name).unwrap());
            let tracks: Vec<&Track> = f
                .animations
                .iter()
                .flat_map(|a| a.tree.nodes.iter().flatten())
                .collect();
            let shifted = tracks.iter().filter(|t| t.start != 0.0).count();
            let loops = ["Wait1", "Run", "Dash", "SquatWait", "Guard", "CliffWait", "Fall"];
            for an in f.animations.iter().filter(|a| loops.contains(&a.name.as_str())) {
                // a looping animation's last frame meets its first when a track's start frame
                // moves its clock forward, as HSDLib reads it (the opposite sign leaves gaps)
                let fc = an.tree.frame_count;
                let (mut plus, mut minus) = (0.0f32, 0.0f32);
                for t in an.tree.nodes.iter().flatten().filter(|t| t.start != 0.0) {
                    plus += (sample(&t.keys, fc + t.start) - sample(&t.keys, t.start)).abs();
                    minus += (sample(&t.keys, fc - t.start) - sample(&t.keys, -t.start)).abs();
                }
                assert!(plus < 0.1, "{name} {}: {plus} (other sign {minus})", an.name);
            }
            eprintln!(
                "{name}: {} animations ({} damaged), {} tracks, {shifted} with a start frame",
                f.animations.len(),
                f.damaged,
                tracks.len()
            );
            assert_eq!(f.damaged, 0);
            assert!(f.animations.len() > 100);
        }
        let f = AnimationFile::parse(&files.read("PlFxAJ.dat").unwrap());
        for name in ["Wait1", "Dash"] {
            let a = f.get(name).unwrap();
            assert!(a.tree.frame_count > 1.0);
            assert!(a.tree.nodes.len() <= model.tree.joints.len());
            for fr in 0..a.tree.frame_count as u32 {
                let srt = a.tree.pose(&model.tree, fr as f32);
                let w = crate::pose::pose(&model.tree, &srt, glam::Mat4::IDENTITY);
                assert!(w.iter().all(|m| m.is_finite()), "{name} frame {fr}");
            }
            eprintln!(
                "{name}: {} frames, {} joints",
                a.tree.frame_count,
                a.tree.nodes.len()
            );
        }
    }
}
