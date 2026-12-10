//! An effect file's particle bank (HSDLib's `HSD_ParticleGroup`, MIT) and its texture bank
//! (`HSD_TEXGraphicBank` / `HSD_TexGraphic`).
//!
//! The group: a bank number (`+0x02`), the first particle id (`+0x04`, the bank number times
//! 1000), the generator count (`+0x08`), then one offset per generator from the group's start (0:
//! a blank slot); a generator runs to the next one. A generator (`HSD_ParticleGenerator`): shape
//! and flags, texture group, generator and particle life, kind bits, gravity, friction, velocity,
//! radius, angle, spawn rate, size, three shape parameters, then the particles' command list.
//!
//! The texture bank: a count, then per texture group an offset from the bank's start; a group is
//! an image count, a GX format, a palette format, width, height, and per image an offset (and per
//! image a palette offset for the colour-indexed formats), also from the bank's start.

use crate::gx::texture::{Rgba, data_size, decode_image};
use crate::hsd::archive::{Archive, HsdError, Result};
use crate::hsd::scene::{Image, Tlut};
use glam::Vec3;

/// More generators or texture groups than any bank has: a table claiming more is damaged.
const MAX_ENTRIES: u32 = 4096;
/// More images in one texture group than any has.
const MAX_IMAGES: u32 = 256;

/// One particle generator's description.
#[derive(Clone, Debug, PartialEq)]
pub struct GeneratorDesc {
    /// The low 4 bits of the first half-word: how particles are placed ([`Shape`]).
    pub shape: u16,
    /// The rest of the first half-word.
    pub flags: u16,
    pub tex_group: i16,
    /// Frames the generator lives (0: until told to stop).
    pub gen_life: i16,
    /// Frames each particle lives.
    pub life: i16,
    /// The particles' kind bits (see [`kind`](super::kind)).
    pub kind: u32,
    pub gravity: f32,
    pub friction: f32,
    pub velocity: Vec3,
    pub radius: f32,
    pub angle: f32,
    /// Particles a frame: `>= 0` up to this many at random, `< 0` exactly `-random`.
    pub random: f32,
    pub size: f32,
    pub params: [f32; 3],
    /// The particles' command list.
    pub commands: Vec<u8>,
}

/// One texture group: images of the same size and format (a particle picks one by its pose).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TexGroup {
    /// Index into [`ParticleBank::images`] per pose (`None`: it didn't decode).
    pub images: Vec<Option<usize>>,
}

/// A particle bank with its textures, decoded.
#[derive(Clone, Debug, Default)]
pub struct ParticleBank {
    /// The bank number (`id / 1000` of its particles).
    pub bank: u32,
    /// The first particle id (`bank * 1000` in the game's files).
    pub id_start: u32,
    /// By index (`id - id_start`); `None`: a blank slot.
    pub generators: Vec<Option<GeneratorDesc>>,
    pub tex_groups: Vec<TexGroup>,
    pub images: Vec<Rgba>,
}

impl ParticleBank {
    /// Read the bank at `group` and the texture bank at `textures` (offsets in `a`).
    pub fn parse(a: &Archive, group: u32, textures: Option<u32>) -> Result<ParticleBank> {
        a.bytes(group, 0x0c)?;
        let bank = u32::from(a.u16(group + 2)?);
        let id_start = a.u32(group + 4)?;
        let count = a.u32(group + 8)?;
        if count > MAX_ENTRIES {
            return Err(HsdError::Malformed(format!("{count} particle generators")));
        }
        let end = group as usize + a.extent(group);
        let offsets: Vec<u32> = (0..count)
            .map(|i| a.u32(group + 0x0c + i * 4))
            .collect::<Result<_>>()?;
        let mut generators = Vec::with_capacity(count as usize);
        for (i, &o) in offsets.iter().enumerate() {
            if o == 0 {
                generators.push(None);
                continue;
            }
            let start = group.saturating_add(o);
            // ends at the next generator that has data, or the group's end
            let next = offsets[i + 1..]
                .iter()
                .find(|&&n| n != 0)
                .map_or(end, |&n| group.saturating_add(n) as usize);
            generators.push(read_generator(a, start, next.saturating_sub(start as usize)).ok());
        }
        let mut out = ParticleBank {
            bank,
            id_start,
            generators,
            ..Default::default()
        };
        if let Some(t) = textures {
            out.read_textures(a, t)?;
        }
        Ok(out)
    }

    /// The generator for particle id `id` of this bank.
    pub fn generator(&self, id: u32) -> Option<&GeneratorDesc> {
        let i = id.checked_sub(self.id_start)?;
        self.generators.get(i as usize)?.as_ref()
    }

    /// Whether `id` is one of this bank's particle ids.
    pub fn holds(&self, id: u32) -> bool {
        id / 1000 == self.bank
    }

    /// The image a particle of texture group `group` shows at pose `pose`.
    pub fn image(&self, group: i16, pose: u8) -> Option<usize> {
        let g = self.tex_groups.get(usize::try_from(group).ok()?)?;
        *g.images.get(usize::from(pose))?
    }

    fn read_textures(&mut self, a: &Archive, bank: u32) -> Result<()> {
        let n = a.u32(bank)?;
        if n > MAX_ENTRIES {
            return Err(HsdError::Malformed(format!("{n} particle texture groups")));
        }
        for i in 0..n {
            let o = a.u32(bank + 4 + i * 4)?;
            let g = bank.saturating_add(o);
            let group = self.read_group(a, bank, g).unwrap_or_default();
            self.tex_groups.push(group);
        }
        Ok(())
    }

    fn read_group(&mut self, a: &Archive, bank: u32, g: u32) -> Result<TexGroup> {
        let count = a.u32(g)?;
        if count > MAX_IMAGES {
            return Err(HsdError::Malformed(format!("{count} particle images")));
        }
        let format = a.u32(g + 4)?;
        let tlut_format = a.u32(g + 8)?;
        let (w, h) = (a.u32(g + 0x0c)?, a.u32(g + 0x10)?);
        let (Ok(width), Ok(height)) = (u16::try_from(w), u16::try_from(h)) else {
            return Err(HsdError::Malformed(format!("a {w}x{h} particle image")));
        };
        let indexed = matches!(format, 8..=10);
        let mut group = TexGroup::default();
        for k in 0..count {
            let data = a.u32(g + 0x18 + k * 4)?;
            let tlut = if indexed {
                let p = a.u32(g + 0x18 + (count + k) * 4)?;
                Some(Tlut {
                    offset: bank.saturating_add(p),
                    data_off: bank.saturating_add(p),
                    format: tlut_format,
                    count: if format == 8 { 16 } else { 256 },
                })
            } else {
                None
            };
            let img = Image {
                offset: bank.saturating_add(data),
                data_off: bank.saturating_add(data),
                width,
                height,
                format,
                mipmap: false,
                min_lod: 0.0,
                max_lod: 0.0,
            };
            let decoded = data_size(width, height, format)
                .ok_or_else(|| HsdError::Malformed(format!("particle image format {format}")))
                .and_then(|_| decode_image(a, &img, tlut.as_ref()));
            group.images.push(decoded.ok().map(|rgba| {
                self.images.push(rgba);
                self.images.len() - 1
            }));
        }
        Ok(group)
    }
}

fn read_generator(a: &Archive, at: u32, len: usize) -> Result<GeneratorDesc> {
    if len < 0x3c {
        return Err(HsdError::Malformed(format!("a {len} byte particle generator")));
    }
    let first = a.u16(at)?;
    let commands = a.bytes(at + 0x3c, len - 0x3c)?.to_vec();
    Ok(GeneratorDesc {
        shape: first & 0xf,
        flags: first & !0xf,
        tex_group: a.i16(at + 2)?,
        gen_life: a.i16(at + 4)?,
        life: a.i16(at + 6)?,
        kind: a.u32(at + 8)?,
        gravity: a.f32(at + 0x0c)?,
        friction: a.f32(at + 0x10)?,
        velocity: Vec3::from(a.vec3(at + 0x14)?),
        radius: a.f32(at + 0x20)?,
        angle: a.f32(at + 0x24)?,
        random: a.f32(at + 0x28)?,
        size: a.f32(at + 0x2c)?,
        params: [a.f32(at + 0x30)?, a.f32(at + 0x34)?, a.f32(at + 0x38)?],
        commands,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::archive::tests::Builder;

    #[test]
    fn a_group_with_one_generator_and_a_blank() {
        let mut b = Builder::default();
        let g = b.alloc(0x0c + 8 + 0x40);
        b.public("effTestDataTable", g);
        b.put_u16(g + 2, 3);
        b.put_u32(g + 4, 3000);
        b.put_u32(g + 8, 2);
        b.put_u32(g + 0x0c, 0);
        b.put_u32(g + 0x10, 0x14);
        let gn = g + 0x14;
        b.put_u16(gn, 0x0008); // sphere
        b.put_u16(gn + 6, 30);
        b.put_f32(gn + 0x2c, 2.5);
        b.put_bytes(gn + 0x3c, &[0x05, 0xff, 0, 0]);
        let a = Archive::parse(&b.build()).expect("archive");
        let bank = ParticleBank::parse(&a, g, None).expect("bank");
        assert_eq!((bank.bank, bank.id_start), (3, 3000));
        assert!(bank.generator(3000).is_none());
        let d = bank.generator(3001).expect("generator 1");
        assert_eq!((d.shape, d.life, d.size), (8, 30, 2.5));
        assert_eq!(&d.commands[..2], &[0x05, 0xff]);
        assert!(bank.generator(2999).is_none() && bank.generator(3002).is_none());
        assert!(bank.holds(3005) && !bank.holds(4000));
    }

    #[test]
    fn garbage_never_panics() {
        let mut seed = 0x9e37_79b9_u64;
        for len in [0usize, 0x10, 0x40, 0x100, 0x400] {
            for _ in 0..64 {
                let mut b = Builder::default();
                let g = b.alloc(len.max(4));
                let bytes: Vec<u8> = (0..len)
                    .map(|_| {
                        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                        (seed >> 33) as u8
                    })
                    .collect();
                b.put_bytes(g, &bytes);
                b.public("x", g);
                if let Ok(a) = Archive::parse(&b.build()) {
                    let _ = ParticleBank::parse(&a, g, Some(g));
                }
            }
        }
    }
}
