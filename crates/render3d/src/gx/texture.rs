//! GX textures decoded to RGBA8: I4, I8, IA4, IA8, RGB565, RGB5A3, RGBA8, CMPR, and the
//! colour-indexed C4, C8 and C14X2 with their palettes (IA8, RGB565 or RGB5A3).
//!
//! Ported from melee-3d-viewer's `decodeImage` (`src/render3d/hsd.ts`, MIT); the GX formats are
//! the publicly documented ones (tiles of 32 bytes, CMPR as 2x2 DXT1 sub-blocks). Every read is
//! bounds-checked: an image whose data doesn't fit the archive is an error.

use crate::hsd::archive::{Archive, Result, malformed};
use crate::hsd::scene::{Image, Tlut};

/// GameCube textures are at most 1024 pixels a side.
pub const MAX_SIDE: u16 = 1024;

/// A decoded picture, 4 bytes a pixel, rows top to bottom.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
    /// The smaller levels the image comes with (each half the size of the one before), if any.
    pub mips: Vec<Vec<u8>>,
}

/// Block width, height and bytes per block of each format (`None`: not a GX texture format).
fn block(format: u32) -> Option<(usize, usize, usize)> {
    Some(match format {
        0 => (8, 8, 32),  // I4
        1 => (8, 4, 32),  // I8
        2 => (8, 4, 32),  // IA4
        3 => (4, 4, 32),  // IA8
        4 => (4, 4, 32),  // RGB565
        5 => (4, 4, 32),  // RGB5A3
        6 => (4, 4, 64),  // RGBA8
        8 => (8, 8, 32),  // C4
        9 => (8, 4, 32),  // C8
        10 => (4, 4, 32), // C14X2
        14 => (8, 8, 32), // CMPR
        _ => return None,
    })
}

/// 5, 6 and 3 bit values widened to 8 bits.
fn e5(v: u16) -> u8 {
    ((u32::from(v & 31) * 255) / 31) as u8
}
fn e6(v: u16) -> u8 {
    ((u32::from(v & 63) * 255) / 63) as u8
}
fn e3(v: u16) -> u8 {
    ((u32::from(v & 7) * 255) / 7) as u8
}

fn rgb565(v: u16) -> [u8; 4] {
    [e5(v >> 11), e6(v >> 5), e5(v), 255]
}

fn rgb5a3(v: u16) -> [u8; 4] {
    if v & 0x8000 != 0 {
        [e5(v >> 10), e5(v >> 5), e5(v), 255]
    } else {
        let n = |s: u16| (((v >> s) & 15) * 17) as u8;
        [n(8), n(4), n(0), e3(v >> 12)]
    }
}

fn be16(b: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([b[at], b[at + 1]])
}

/// The number of bytes an image's data takes.
pub fn data_size(width: u16, height: u16, format: u32) -> Option<usize> {
    let (bw, bh, bytes) = block(format)?;
    Some(usize::from(width).div_ceil(bw) * usize::from(height).div_ceil(bh) * bytes)
}

/// Decode an image (with its palette, for the colour-indexed formats) and the smaller levels it
/// comes with. A palette index past the palette's end reads as transparent black.
pub fn decode_image(a: &Archive, img: &Image, tlut: Option<&Tlut>) -> Result<Rgba> {
    let (w, h) = (img.width, img.height);
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return malformed(format!("a {w}x{h} texture"));
    }
    if block(img.format).is_none() {
        return malformed(format!("texture format {}", img.format));
    }
    let size = |w: u16, h: u16| data_size(w, h, img.format).unwrap_or(0);
    let data = a.bytes(img.data_off, size(w, h))?;
    let palette: Vec<[u8; 4]> = match tlut {
        Some(t) if matches!(img.format, 8..=10) => {
            let raw = a.bytes(t.data_off, usize::from(t.count) * 2)?;
            (0..usize::from(t.count))
                .map(|i| {
                    let v = be16(raw, i * 2);
                    match t.format {
                        0 => {
                            let i = (v & 0xff) as u8;
                            [i, i, i, (v >> 8) as u8]
                        }
                        1 => rgb565(v),
                        _ => rgb5a3(v),
                    }
                })
                .collect()
        }
        _ => Vec::new(),
    };
    let mut out = Rgba {
        width: u32::from(w),
        height: u32::from(h),
        pixels: decode_level(data, w, h, img.format, &palette),
        mips: Vec::new(),
    };
    if img.mipmap && img.max_lod.is_finite() {
        // the levels follow each other; one that doesn't fit in the file ends them
        let (mut at, mut lw, mut lh) = (img.data_off, w, h);
        for _ in 0..img.max_lod.ceil().clamp(0.0, 10.0) as u32 {
            if (lw, lh) == (1, 1) {
                break;
            }
            let Some(next) = at.checked_add(size(lw, lh) as u32) else {
                break;
            };
            (at, lw, lh) = (next, (lw / 2).max(1), (lh / 2).max(1));
            let Ok(data) = a.bytes(at, size(lw, lh)) else {
                break;
            };
            out.mips.push(decode_level(data, lw, lh, img.format, &palette));
        }
    }
    Ok(out)
}

/// The pixels of one level; `data` is its [`data_size`] bytes.
fn decode_level(data: &[u8], w: u16, h: u16, format: u32, palette: &[[u8; 4]]) -> Vec<u8> {
    let Some((bw, bh, block_bytes)) = block(format) else {
        return Vec::new();
    };
    let pal = |i: usize| palette.get(i).copied().unwrap_or([0; 4]);
    let (w, h) = (usize::from(w), usize::from(h));
    let mut out = vec![0u8; w * h * 4];
    let mut put = |x: usize, y: usize, c: [u8; 4]| {
        if x < w && y < h {
            let i = (y * w + x) * 4;
            out[i..i + 4].copy_from_slice(&c);
        }
    };
    // (`data` holds every block, so the reads below stay inside it)
    let mut o = 0;
    for by in (0..h).step_by(bh) {
        for bx in (0..w).step_by(bw) {
            let blk = &data[o..o + block_bytes];
            match format {
                14 => {
                    // CMPR: four DXT1 sub-blocks, 2x2
                    for s in 0..4 {
                        let sb = &blk[s * 8..s * 8 + 8];
                        let (c0, c1) = (be16(sb, 0), be16(sb, 2));
                        let (p0, p1) = (rgb565(c0), rgb565(c1));
                        let mix = |a: u8, b: u8, wa: u16, wb: u16| {
                            ((u16::from(a) * wa + u16::from(b) * wb) / (wa + wb)) as u8
                        };
                        let mut cs = [p0, p1, [0; 4], [0; 4]];
                        if c0 > c1 {
                            for k in 0..3 {
                                // (the GameCube mixes by eighths, not thirds)
                                cs[2][k] = mix(p0[k], p1[k], 5, 3);
                                cs[3][k] = mix(p0[k], p1[k], 3, 5);
                            }
                            cs[2][3] = 255;
                            cs[3][3] = 255;
                        } else {
                            for k in 0..3 {
                                cs[2][k] = mix(p0[k], p1[k], 1, 1);
                                // (the see-through one keeps the colour)
                                cs[3][k] = cs[2][k];
                            }
                            cs[2][3] = 255;
                        }
                        let (sx, sy) = (bx + (s & 1) * 4, by + (s >> 1) * 4);
                        for y in 0..4 {
                            let row = sb[4 + y];
                            for x in 0..4 {
                                put(sx + x, sy + y, cs[usize::from((row >> (6 - x * 2)) & 3)]);
                            }
                        }
                    }
                }
                6 => {
                    // RGBA8: an AR plane, then a GB plane
                    for i in 0..16 {
                        let c = [blk[i * 2 + 1], blk[32 + i * 2], blk[32 + i * 2 + 1], blk[i * 2]];
                        put(bx + (i & 3), by + (i >> 2), c);
                    }
                }
                f => {
                    for y in 0..bh {
                        for x in 0..bw {
                            let p = y * bw + x;
                            let nib = |c: u8| if x & 1 == 1 { c & 15 } else { c >> 4 };
                            let c = match f {
                                0 => {
                                    let i = nib(blk[p >> 1]) * 17;
                                    [i, i, i, i]
                                }
                                1 => {
                                    let i = blk[p];
                                    [i, i, i, i]
                                }
                                2 => {
                                    let c = blk[p];
                                    let i = (c & 15) * 17;
                                    [i, i, i, (c >> 4) * 17]
                                }
                                3 => {
                                    let i = blk[p * 2 + 1];
                                    [i, i, i, blk[p * 2]]
                                }
                                4 => rgb565(be16(blk, p * 2)),
                                5 => rgb5a3(be16(blk, p * 2)),
                                8 => pal(usize::from(nib(blk[p >> 1]))),
                                9 => pal(usize::from(blk[p])),
                                _ => pal(usize::from(be16(blk, p * 2) & 0x3fff)),
                            };
                            put(bx + x, by + y, c);
                        }
                    }
                }
            }
            o += block_bytes;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hsd::archive::tests::Builder;

    fn image(data_off: u32, width: u16, height: u16, format: u32) -> Image {
        Image {
            offset: 0,
            data_off,
            width,
            height,
            format,
            mipmap: false,
            min_lod: 0.0,
            max_lod: 0.0,
        }
    }

    fn archive_with(bytes: &[u8]) -> (Archive, u32) {
        let mut b = Builder::default();
        let at = b.alloc(bytes.len());
        b.put_bytes(at, bytes);
        (Archive::parse(&b.build()).unwrap(), at)
    }

    fn px(r: &Rgba, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * r.width + x) * 4) as usize;
        [r.pixels[i], r.pixels[i + 1], r.pixels[i + 2], r.pixels[i + 3]]
    }

    #[test]
    fn i4_and_i8_tiles() {
        // I4: one 8x8 tile, first byte 0xF0 = white then black
        let mut t = vec![0u8; 32];
        t[0] = 0xf0;
        t[4] = 0x0f; // row 1, first two pixels: 0, 15
        let (a, at) = archive_with(&t);
        let r = decode_image(&a, &image(at, 8, 8, 0), None).unwrap();
        assert_eq!(px(&r, 0, 0), [255; 4]);
        assert_eq!(px(&r, 1, 0), [0; 4]);
        assert_eq!(px(&r, 1, 1), [255; 4]);
        // I8: 8x4 tiles; a 16x4 image is two tiles side by side
        let mut t = vec![0u8; 64];
        t[32] = 200; // the second tile's first pixel
        let (a, at) = archive_with(&t);
        let r = decode_image(&a, &image(at, 16, 4, 1), None).unwrap();
        assert_eq!(px(&r, 8, 0), [200; 4]);
    }

    #[test]
    fn color_formats() {
        // RGB565 red, RGB5A3 opaque green and translucent blue, in one 4x4 tile each
        let mut t = vec![0u8; 64];
        t[0..2].copy_from_slice(&0xf800u16.to_be_bytes());
        t[32..34].copy_from_slice(&0x83e0u16.to_be_bytes());
        t[34..36].copy_from_slice(&0x400fu16.to_be_bytes());
        let (a, at) = archive_with(&t);
        assert_eq!(
            px(&decode_image(&a, &image(at, 4, 4, 4), None).unwrap(), 0, 0),
            [255, 0, 0, 255]
        );
        let r = decode_image(&a, &image(at + 32, 4, 4, 5), None).unwrap();
        assert_eq!(px(&r, 0, 0), [0, 255, 0, 255]);
        assert_eq!(px(&r, 1, 0), [0, 0, 255, e3(4)]);
        // RGBA8: an AR plane, then a GB plane
        let mut t = vec![0u8; 64];
        t[0] = 0x80;
        t[1] = 0x10;
        t[32] = 0x20;
        t[33] = 0x30;
        let (a, at) = archive_with(&t);
        let r = decode_image(&a, &image(at, 4, 4, 6), None).unwrap();
        assert_eq!(px(&r, 0, 0), [0x10, 0x20, 0x30, 0x80]);
    }

    #[test]
    fn palettes() {
        let mut t = vec![0u8; 40];
        t[0] = 0x01; // C4: pixels 0 and 1 use entries 0 and 1
        t[1] = 0x2f; // entry 2, and 15 (past the palette)
        // palette (RGB565): black, white, red
        t[32..34].copy_from_slice(&0x0000u16.to_be_bytes());
        t[34..36].copy_from_slice(&0xffffu16.to_be_bytes());
        t[36..38].copy_from_slice(&0xf800u16.to_be_bytes());
        let (a, at) = archive_with(&t);
        let tl = Tlut {
            offset: 0,
            data_off: at + 32,
            format: 1,
            count: 3,
        };
        let r = decode_image(&a, &image(at, 8, 8, 8), Some(&tl)).unwrap();
        assert_eq!(px(&r, 0, 0), [0, 0, 0, 255]);
        assert_eq!(px(&r, 1, 0), [255; 4]);
        assert_eq!(px(&r, 2, 0), [255, 0, 0, 255]);
        assert_eq!(px(&r, 3, 0), [0; 4]);
    }

    #[test]
    fn cmpr() {
        // the first 4x4 sub-block: colours red and blue, c0 > c1; rows pick 0,1,2,3
        let mut t = vec![0u8; 32];
        t[0..2].copy_from_slice(&0xf800u16.to_be_bytes());
        t[2..4].copy_from_slice(&0x001fu16.to_be_bytes());
        t[4] = 0b00_01_10_11;
        // the second: c0 <= c1, so index 3 is transparent
        t[8..10].copy_from_slice(&0x0000u16.to_be_bytes());
        t[10..12].copy_from_slice(&0xffffu16.to_be_bytes());
        t[12] = 0b11_00_00_00;
        let (a, at) = archive_with(&t);
        let r = decode_image(&a, &image(at, 8, 8, 14), None).unwrap();
        assert_eq!(px(&r, 0, 0), [255, 0, 0, 255]);
        assert_eq!(px(&r, 1, 0), [0, 0, 255, 255]);
        assert_eq!(px(&r, 2, 0), [159, 0, 95, 255]);
        // see-through, but still with a colour (the average)
        assert_eq!(px(&r, 4, 0), [127, 127, 127, 0]);
    }

    #[test]
    fn smaller_levels() {
        // I8: 8x4 at 0, then 4x2 in a block of its own
        let mut t = vec![10u8; 32];
        t.extend([20u8; 32]);
        let (a, at) = archive_with(&t);
        let mut img = image(at, 8, 4, 1);
        assert!(decode_image(&a, &img, None).unwrap().mips.is_empty());
        img.mipmap = true;
        img.max_lod = 1.0;
        let r = decode_image(&a, &img, None).unwrap();
        assert_eq!(r.mips.len(), 1);
        assert_eq!(r.mips[0].len(), 4 * 2 * 4);
        assert_eq!(r.mips[0][0], 20);
    }

    #[test]
    fn bad_images_are_errors() {
        let (a, at) = archive_with(&[0u8; 32]);
        assert!(decode_image(&a, &image(at, 8, 8, 7), None).is_err()); // not a format
        assert!(decode_image(&a, &image(at, 0, 8, 1), None).is_err());
        assert!(decode_image(&a, &image(at, 2048, 8, 1), None).is_err());
        assert!(decode_image(&a, &image(at, 16, 16, 1), None).is_err()); // data past the end
        assert!(decode_image(&a, &image(u32::MAX, 8, 4, 1), None).is_err());
        // a palette past the end
        let tl = Tlut {
            offset: 0,
            data_off: at,
            format: 2,
            count: 4096,
        };
        assert!(decode_image(&a, &image(at, 8, 8, 8), Some(&tl)).is_err());
        // a size that isn't whole blocks reads whole blocks and keeps the picture's part
        let r = decode_image(&a, &image(at, 3, 3, 1), None).unwrap();
        assert_eq!(r.pixels.len(), 3 * 3 * 4);
    }
}
