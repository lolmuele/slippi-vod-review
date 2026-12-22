//! The game's text ("SIS" strings: glyph codes mixed with commands for place, size, colour,
//! spacing and alignment), laid out and drawn into a picture as the game does. The font is read
//! from the user's own executable, the strings from their files. Written from the behaviour of
//! `hsd_3A64.c` and `hsd_3A76.c` in the Melee decompilation.
//!
//! Only what stays still is done: the commands that make text appear bit by bit are passed over.

use crate::gx::texture::Rgba;
use crate::hsd::archive::Archive;
use crate::motion::{Section, read, sections};

/// Where NTSC 1.02 keeps the glyph codes and their Shift-JIS characters, the glyphs' margins and
/// their pictures.
const CODES: u32 = 0x8040_C680;
const CHARS: u32 = 0x8040_C8C0;
const MARGINS: u32 = 0x8040_CB00;
const GLYPHS: u32 = 0x8040_CD40;
const COUNT: usize = 287;
/// A glyph's side in pixels, and its bytes (I4).
const SIDE: usize = 32;
const GLYPH_BYTES: usize = SIDE * SIDE / 2;

/// The first code of the executable's glyphs; from [`OWN`] on they are the string file's.
const COMMON: u16 = 0x2000;
const OWN: u16 = 0x4000;

/// The game's font.
#[derive(Clone, Debug)]
pub struct Font {
    /// `(Shift-JIS character, glyph code)`.
    codes: Vec<(u16, u16)>,
    margins: Vec<[u8; 2]>,
    /// [`GLYPH_BYTES`] each.
    glyphs: Vec<u8>,
}

impl Font {
    /// The font in `main.dol`; `None` when it isn't where it should be.
    pub fn from_dol(dol: &[u8]) -> Option<Font> {
        let secs = sections(dol).ok()?;
        let table = |va: u32, len: usize| read(dol, &secs, va, u32::try_from(len).ok()?);
        let pairs = |va| -> Option<Vec<[u8; 2]>> { Some(table(va, COUNT * 2)?.as_chunks::<2>().0.to_vec()) };
        let codes = pairs(CODES)?.into_iter().map(u16::from_be_bytes);
        let chars = pairs(CHARS)?.into_iter().map(u16::from_be_bytes);
        let codes: Vec<_> = chars.zip(codes).collect();
        // (the first is the wide space)
        (codes.first()?.0 == 0x8140).then_some(())?;
        Some(Font {
            codes,
            margins: pairs(MARGINS)?,
            glyphs: table(GLYPHS, COUNT * GLYPH_BYTES)?.to_vec(),
        })
    }

    /// `text` as the game writes it: ASCII in wide characters, digits, spaces, dots and colons
    /// closer together (`HSD_SisLib_803A67EC`).
    pub fn encode(&self, text: &str) -> Vec<u8> {
        let mut out = Vec::new();
        let mut close = false;
        for c in text.chars() {
            let (sjis, closer) = match c {
                ' ' => (0x8140, true),
                '.' => (0x8144, true),
                ':' => (0x8146, true),
                '0'..='9' => (0x8200 + c as u16 + 0x1F, true),
                '"' => (0x8168, false),
                '\'' => (0x8166, false),
                ',' => (0x8143, false),
                '-' => (0x817C, false),
                'A'..='Z' => (0x8200 + c as u16 + 0x1F, false),
                'a'..='z' => (0x8200 + c as u16 + 0x20, false),
                '&' => (0x8195, false),
                // (wide characters stay as they are)
                _ => match wide().find(|w| w.1 == c || ascii(w.1) == Some(c)) {
                    Some((sjis, _)) => (sjis, false),
                    None => continue,
                },
            };
            let Some(&(_, code)) = self.codes.iter().find(|&&(s, _)| s == sjis) else {
                continue;
            };
            if closer && !close {
                out.extend([10, 0xF4, 0, 0, 0]);
            } else if !closer && close {
                out.push(11);
            }
            close = closer;
            out.extend(code.to_be_bytes());
        }
        if close {
            out.push(11);
        }
        out
    }
}

/// A file's strings (`SIS_...`): its own glyphs, their margins, then the strings.
#[derive(Clone, Copy)]
pub struct Strings<'a> {
    archive: &'a Archive,
    table: u32,
}

impl<'a> Strings<'a> {
    pub fn new(archive: &'a Archive, symbol: &str) -> Option<Strings<'a>> {
        let table = archive.public(symbol)?;
        Some(Strings { archive, table })
    }

    /// Where entry `n` starts.
    fn at(&self, n: u32) -> Option<u32> {
        self.archive.ptr(self.table + 4 * n).ok()?
    }

    /// The bytes of string `n` up to its end, without following jumps
    /// (`HSD_SisLib_803A6478`).
    pub fn copy(&self, n: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let Some(mut at) = self.at(n) else { return out };
        let b = |at: u32| self.archive.u8(at).unwrap_or(0);
        while b(at) != 0 && out.len() < 0x400 {
            let len = 1 + operands(b(at));
            out.extend((at..at + len).map(b));
            at += len;
        }
        out
    }
}

/// The bytes that belong to a command or glyph after its first.
fn operands(op: u8) -> u32 {
    match op {
        6..=10 | 14 => 4,
        12 => 3,
        5 | 0x20.. => {
            if op == 5 {
                2
            } else {
                1
            }
        }
        _ => 0,
    }
}

/// How a text starts out (`HSD_Text`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// The box it is fitted and centred in.
    pub size: [f32; 2],
    pub scale: [f32; 2],
    pub color: [u8; 3],
    /// 0 left, 1 centre, 2 right.
    pub align: u8,
    /// Glyphs take the room they need rather than all the same.
    pub kerning: bool,
    /// A line too long for the box is squeezed.
    pub fitting: bool,
}

/// A line put at a place of its own (`HSD_SisLib_803A6B98`).
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub at: [f32; 2],
    pub scale: [f32; 2],
    pub color: [u8; 3],
    pub text: String,
}

/// The bytes of a text made of `lines`.
pub fn lines(font: &Font, lines: &[Line]) -> Vec<u8> {
    let mut out = Vec::new();
    for l in lines {
        let place = l.at.map(|v| (v as i16).to_be_bytes());
        out.push(7);
        out.extend(place.as_flattened());
        out.push(12);
        out.extend(l.color);
        out.push(14);
        out.extend(l.scale.map(|v| ((256.0 * v) as u16).to_be_bytes()).as_flattened());
        out.extend(font.encode(&l.text));
        out.extend([15, 13]);
    }
    out
}

/// One glyph to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Glyph {
    pub code: u16,
    /// Its corners: left, top, right, bottom.
    pub quad: [f32; 4],
    pub color: [u8; 3],
}

/// What a command took the place of, until its counterpart brings it back.
#[derive(Clone, Copy, Debug)]
enum Kept {
    Spacing([f32; 2]),
    Color([u8; 3]),
    Scale([f32; 2]),
    Align(u8),
    Cursor(usize),
}

#[derive(Clone, Debug)]
struct State {
    scale: [f32; 2],
    spacing: [f32; 2],
    color: [u8; 3],
    align: u8,
    kerning: bool,
    kept: Vec<Kept>,
}

impl State {
    /// Bring back the last one kept that `pick` recognises.
    fn back<T>(&mut self, pick: impl Fn(&Kept) -> Option<T>) -> Option<T> {
        let k = self.kept.iter().rposition(|k| pick(k).is_some())?;
        pick(&self.kept.remove(k))
    }
}

/// Text to lay out.
struct Stream<'a> {
    bytes: &'a [u8],
    margins: &'a [[u8; 2]],
    /// The file's own margins.
    own: &'a [[u8; 2]],
    look: Look,
    /// Written at run time ([`lines`]), where kerning wins over spacing commands.
    written: bool,
}

/// Commands and glyphs one text may have (a jump may lead back).
const MOST: usize = 4096;

impl Stream<'_> {
    fn u8(&self, at: usize) -> u8 {
        self.bytes.get(at).copied().unwrap_or(0)
    }
    fn u16(&self, at: usize) -> u16 {
        u16::from_be_bytes([self.u8(at), self.u8(at + 1)])
    }
    fn fixed(&self, at: usize) -> [f32; 2] {
        [self.u16(at), self.u16(at + 2)].map(|v| f32::from(v) / 256.0)
    }
    fn signed(&self, at: usize) -> [f32; 2] {
        [self.u16(at), self.u16(at + 2)].map(|v| f32::from(v as i16))
    }
    fn jump(&self, at: usize) -> usize {
        usize::from(self.u16(at)) << 16 | usize::from(self.u16(at + 2))
    }
    /// A glyph's margins, one pixel of each left over.
    fn margins(&self, code: u16) -> [f32; 2] {
        let m = if code < OWN {
            self.margins.get(usize::from(code - COMMON))
        } else {
            self.own.get(usize::from(code - OWN))
        };
        m.map_or([0.0; 2], |m| m.map(|v| f32::from(v) - 1.0))
    }

    /// The width and height of the line from `at` on (`HSD_SisLib_803A8134`).
    fn measure(&self, mut at: usize, state: &State) -> (f32, f32) {
        let mut s = state.clone();
        let (mut w, mut h) = (0.0f32, 32.0 * s.scale[1]);
        for _ in 0..MOST {
            let op = self.u8(at);
            match op {
                0 => match s.back(|k| if let Kept::Cursor(c) = k { Some(*c) } else { None }) {
                    Some(c) => at = c + 4,
                    None => break,
                },
                1..=3 | 7 => break,
                8 | 9 => {
                    if op == 9 {
                        s.kept.push(Kept::Cursor(at));
                    }
                    at = self.jump(at + 1);
                    continue;
                }
                14 => {
                    s.kept.push(Kept::Scale(s.scale));
                    s.scale = self.fixed(at + 1);
                }
                15 => {
                    if let Some(v) = s.back(|k| if let Kept::Scale(v) = k { Some(*v) } else { None }) {
                        s.scale = v;
                    }
                }
                10 if !(self.written && s.kerning) => {
                    s.kept.push(Kept::Spacing(s.spacing));
                    s.spacing[0] = self.signed(at + 1)[0] / 256.0;
                }
                11 if !(self.written && s.kerning) => {
                    if let Some(v) = s.back(|k| if let Kept::Spacing(v) = k { Some(*v) } else { None }) {
                        s.spacing = v;
                    }
                }
                22 => s.kerning = true,
                23 => s.kerning = false,
                26 => {
                    w += s.scale[0] * (16.0 + s.spacing[0]);
                    h = h.max(32.0 * s.scale[1]);
                }
                0x20.. => {
                    w += s.scale[0] * (32.0 + s.spacing[0]);
                    if s.kerning {
                        let [l, r] = self.margins(self.u16(at));
                        w -= s.scale[0] * (l + r);
                    }
                    h = h.max(32.0 * s.scale[1]);
                }
                _ => {}
            }
            at += 1 + operands(op) as usize;
        }
        (w - s.spacing[0], h)
    }

    /// Its glyphs (`HSD_SisLib_803A84BC`).
    fn glyphs(&self, start: usize) -> Vec<Glyph> {
        let look = self.look;
        let fresh = State {
            scale: look.scale,
            spacing: [0.0; 2],
            color: look.color,
            align: look.align,
            kerning: look.kerning,
            kept: Vec::new(),
        };
        let mut s = fresh.clone();
        let mut fitting = look.fitting;
        let mut out = Vec::new();
        let (mut x, mut y, mut squeeze) = (0.0f32, 0.0f32, 1.0f32);
        let (mut started, mut height) = (false, 32.0 * s.scale[1]);
        let mut at = start;
        for _ in 0..MOST {
            let op = self.u8(at);
            if (op == 26 || op >= 0x20) && !started {
                // a line without a place of its own goes in the box
                started = true;
                let (w, h) = self.measure(at, &s);
                height = h;
                let fits = !(fitting && look.size[0] < w);
                squeeze = if fits { 1.0 } else { look.size[0] / w };
                x = match s.align {
                    1 if fits => 0.5 * (look.size[0] - w),
                    2 if fits => look.size[0] - w,
                    _ => 0.0,
                };
            }
            match op {
                0 => match s.back(|k| if let Kept::Cursor(c) = k { Some(*c) } else { None }) {
                    Some(c) => at = c + 4,
                    None => break,
                },
                1 | 2 => {
                    if op == 1 {
                        s = fresh.clone();
                        fitting = look.fitting;
                    }
                    (y, started) = (0.0, false);
                }
                3 => {
                    if !started {
                        height = 32.0 * s.scale[1];
                    }
                    started = false;
                    y += s.scale[1] * s.spacing[1] + height;
                }
                7 => {
                    started = true;
                    let (w, h) = self.measure(at + 5, &s);
                    height = h;
                    let [px, py] = self.signed(at + 1);
                    let fits = !(fitting && look.size[0] < w);
                    squeeze = if fits { 1.0 } else { look.size[0] / w };
                    x = match s.align {
                        1 => px - 0.5 * w * squeeze,
                        2 => px - w * squeeze,
                        _ => px,
                    };
                    y = py;
                }
                8 | 9 => {
                    if op == 9 {
                        s.kept.push(Kept::Cursor(at));
                    }
                    at = self.jump(at + 1);
                    continue;
                }
                10 if !(self.written && look.kerning) => {
                    s.kept.push(Kept::Spacing(s.spacing));
                    s.spacing = self.signed(at + 1).map(|v| v / 256.0);
                }
                11 if !(self.written && look.kerning) => {
                    if let Some(v) = s.back(|k| if let Kept::Spacing(v) = k { Some(*v) } else { None }) {
                        s.spacing = v;
                    }
                }
                12 => {
                    s.kept.push(Kept::Color(s.color));
                    s.color = [1, 2, 3].map(|k| self.u8(at + k));
                }
                13 => {
                    if let Some(v) = s.back(|k| if let Kept::Color(v) = k { Some(*v) } else { None }) {
                        s.color = v;
                    }
                }
                14 => {
                    s.kept.push(Kept::Scale(s.scale));
                    s.scale = self.fixed(at + 1);
                }
                15 => {
                    if let Some(v) = s.back(|k| if let Kept::Scale(v) = k { Some(*v) } else { None }) {
                        s.scale = v;
                    }
                }
                16 | 18 | 20 => {
                    s.kept.push(Kept::Align(s.align));
                    s.align = match op {
                        16 => 1,
                        18 => 0,
                        _ => 2,
                    };
                }
                17 | 19 | 21 => {
                    if let Some(v) = s.back(|k| if let Kept::Align(v) = k { Some(*v) } else { None }) {
                        s.align = v;
                    }
                }
                22 => s.kerning = true,
                23 => s.kerning = false,
                24 => fitting = true,
                25 => fitting = false,
                26 => x += squeeze * s.scale[0] * (16.0 + s.spacing[0]),
                0x20.. => {
                    let code = self.u16(at);
                    let [l, r] = if s.kerning { self.margins(code) } else { [0.0; 2] };
                    let (left, size) = (x - s.scale[0] * l, 32.0 * s.scale[1]);
                    let top = y + height - size;
                    out.push(Glyph {
                        code,
                        quad: [left, top, left + squeeze * 32.0 * s.scale[0], top + size],
                        color: s.color,
                    });
                    x += squeeze * s.scale[0] * (32.0 + s.spacing[0] - l - r);
                }
                _ => {}
            }
            at += 1 + operands(op) as usize;
        }
        out
    }
}

/// The glyphs of string `n` of a file.
pub fn stored(font: &Font, strings: Strings, n: u32, look: Look) -> Vec<Glyph> {
    let Some(at) = strings.at(n) else {
        return Vec::new();
    };
    laid_out(font, strings, strings.archive.data(), at as usize, look, false)
}

/// The glyphs of a text put together at run time: `bytes` from [`Strings::copy`] or [`lines`]
/// (`written`).
pub fn made(font: &Font, strings: Strings, bytes: &[u8], look: Look, written: bool) -> Vec<Glyph> {
    laid_out(font, strings, bytes, 0, look, written)
}

fn laid_out(font: &Font, strings: Strings, bytes: &[u8], at: usize, look: Look, written: bool) -> Vec<Glyph> {
    let own = strings.at(1).map_or(&[][..], |at| strings.archive.tail(at));
    let stream = Stream {
        bytes,
        margins: &font.margins,
        own: own.as_chunks::<2>().0,
        look,
        written,
    };
    stream.glyphs(at)
}

/// `glyphs` drawn over black into a picture `w` by `h`.
pub fn draw(font: &Font, strings: Strings, glyphs: &[Glyph], w: u32, h: u32) -> Rgba {
    let mut px = [0u8, 0, 0, 255].repeat((w * h) as usize);
    let own = strings.at(0).map_or(&[][..], |at| strings.archive.tail(at));
    for g in glyphs {
        let (from, k) = if g.code < OWN {
            (&font.glyphs[..], g.code.wrapping_sub(COMMON))
        } else {
            (own, g.code - OWN)
        };
        let at = usize::from(k) * GLYPH_BYTES;
        let Some(tex) = from.get(at..at + GLYPH_BYTES) else {
            continue;
        };
        let [x0, y0, x1, y1] = g.quad;
        if !(x1 > x0 && y1 > y0) {
            continue;
        }
        // the pixels whose middle is inside
        let span = |a: f32, b: f32, n: u32| {
            let clamp = |v: f32| (v - 0.5).ceil().clamp(0.0, n as f32) as u32;
            clamp(a)..clamp(b)
        };
        for y in span(y0, y1, h) {
            let v = (y as f32 + 0.5 - y0) / (y1 - y0) * SIDE as f32 - 0.5;
            for x in span(x0, x1, w) {
                let u = (x as f32 + 0.5 - x0) / (x1 - x0) * SIDE as f32 - 0.5;
                let a = sample(tex, u, v);
                let at = ((y * w + x) * 4) as usize;
                for (p, c) in px[at..at + 3].iter_mut().zip(g.color) {
                    *p = (f32::from(c) * a + f32::from(*p) * (1.0 - a)).round() as u8;
                }
            }
        }
    }
    Rgba {
        width: w,
        height: h,
        pixels: px,
        mips: Vec::new(),
    }
}

/// The I4 glyph `tex` between its pixels at `u`, `v` (0..1).
fn sample(tex: &[u8], u: f32, v: f32) -> f32 {
    let texel = |x: i32, y: i32| {
        let (x, y) = (x.clamp(0, 31) as usize, y.clamp(0, 31) as usize);
        // blocks of 8x8, 4 bytes a row
        let at = (y / 8 * 4 + x / 8) * 32 + y % 8 * 4 + x % 8 / 2;
        let b = tex.get(at).copied().unwrap_or(0);
        f32::from(if x % 2 == 0 { b >> 4 } else { b & 15 }) / 15.0
    };
    let (x, y) = (u.floor(), v.floor());
    let (fx, fy) = (u - x, v - y);
    let (x, y) = (x as i32, y as i32);
    let row = |y| texel(x, y) * (1.0 - fx) + texel(x + 1, y) * fx;
    row(y) * (1.0 - fy) + row(y + 1) * fy
}

/// The wide characters the game's names are written in: Shift-JIS and Unicode.
fn wide() -> impl Iterator<Item = (u16, char)> {
    let run = |sjis: u16, first: u32, n: u16| {
        (0..n).filter_map(move |k| Some((sjis + k, char::from_u32(first + u32::from(k))?)))
    };
    let signs = [
        (0x8140, '\u{3000}'),
        (0x8144, '\u{ff0e}'),
        (0x8166, '\u{2019}'),
        (0x817C, '\u{ff0d}'),
        (0x8195, '\u{ff06}'),
        (0x8141, '\u{3001}'),
        (0x8142, '\u{3002}'),
        (0x8143, '\u{ff0c}'),
        (0x8145, '\u{30fb}'),
        (0x8146, '\u{ff1a}'),
        (0x8147, '\u{ff1b}'),
        (0x8148, '\u{ff1f}'),
        (0x8149, '\u{ff01}'),
        (0x814F, '\u{ff3e}'),
        (0x8151, '\u{ff3f}'),
        (0x815B, '\u{30fc}'),
        (0x815E, '\u{ff0f}'),
        (0x815F, '\u{ff3c}'),
        (0x8160, '\u{ff5e}'),
        (0x8162, '\u{ff5c}'),
        (0x8165, '\u{ff40}'),
        (0x8169, '\u{ff08}'),
        (0x816A, '\u{ff09}'),
        (0x816D, '\u{ff3b}'),
        (0x816E, '\u{ff3d}'),
        (0x816F, '\u{ff5b}'),
        (0x8170, '\u{ff5d}'),
        (0x817B, '\u{ff0b}'),
        (0x8181, '\u{ff1d}'),
        (0x8183, '\u{ff1c}'),
        (0x8184, '\u{ff1e}'),
        (0x8190, '\u{ff04}'),
        (0x8193, '\u{ff05}'),
        (0x8194, '\u{ff03}'),
        (0x8196, '\u{ff0a}'),
        (0x8197, '\u{ff20}'),
    ];
    run(0x824F, 0xFF10, 10)
        .chain(run(0x8260, 0xFF21, 26))
        .chain(run(0x8281, 0xFF41, 26))
        // (hiragana, and katakana in two runs)
        .chain(run(0x829F, 0x3041, 83))
        .chain(run(0x8340, 0x30A1, 63))
        .chain(run(0x8380, 0x30E0, 23))
        .chain(signs)
}

/// The ASCII character the wide one `c` is a form of.
fn ascii(c: char) -> Option<char> {
    let c = u32::from(c).checked_sub(0xFEE0)?;
    char::from_u32(c).filter(char::is_ascii_graphic)
}

/// The zero-ended string (ASCII or wide characters) a pointer in the executable leads to.
pub(crate) fn dol_string(dol: &[u8], secs: &[Section], slot: u32) -> Option<String> {
    let mut at = crate::motion::be32(read(dol, secs, slot, 4)?, 0)?;
    let mut out = String::new();
    while out.chars().count() < 64 {
        let c = *read(dol, secs, at, 1)?.first()?;
        at += 1;
        if c == 0 {
            return Some(out);
        }
        if c.is_ascii() {
            out.push(c as char);
            continue;
        }
        let low = *read(dol, secs, at, 1)?.first()?;
        at += 1;
        let sjis = u16::from_be_bytes([c, low]);
        out.extend(wide().find(|w| w.0 == sjis).map(|w| w.1));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font() -> Font {
        let mut codes = vec![(0x8140, 0x20E3), (0x8146, 0x20E9)];
        codes.extend((0..10).map(|k| (0x824F + k, 0x2000 + k)));
        codes.extend((0..26).map(|k| (0x8260 + k, 0x200A + k)));
        Font {
            codes,
            margins: vec![[5, 4]; COUNT],
            glyphs: vec![0xFF; COUNT * GLYPH_BYTES],
        }
    }

    fn look() -> Look {
        Look {
            size: [200.0, 100.0],
            scale: [1.0; 2],
            color: [255; 3],
            align: 0,
            kerning: false,
            fitting: false,
        }
    }

    fn stream<'a>(bytes: &'a [u8], f: &'a Font, look: Look, written: bool) -> Stream<'a> {
        Stream {
            bytes,
            margins: &f.margins,
            own: &[],
            look,
            written,
        }
    }

    #[test]
    fn digits_stand_closer_than_letters() {
        let f = font();
        let one = |t: &str| Line {
            at: [100.0, 20.0],
            scale: [0.5, 1.0],
            color: [1, 2, 3],
            text: t.into(),
        };
        let b = lines(&f, &[one("AB")]);
        let g = stream(&b, &f, look(), true).glyphs(0);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].quad, [100.0, 20.0, 116.0, 52.0]);
        assert_eq!(g[1].quad[0], 116.0);
        assert_eq!((g[0].code, g[0].color), (0x200A, [1, 2, 3]));
        let b = lines(&f, &[one("12")]);
        let g = stream(&b, &f, look(), true).glyphs(0);
        assert_eq!(g[1].quad[0], 110.0);
        // in the middle: half its width to each side
        let b = lines(&f, &[one("AB")]);
        let g = stream(&b, &f, Look { align: 1, ..look() }, true).glyphs(0);
        assert_eq!(g[0].quad[0], 84.0);
        // too long for its box: squeezed
        let b = lines(&f, &[one("ABCDEFGHIJKLMNOP")]);
        let l = Look {
            fitting: true,
            align: 1,
            ..look()
        };
        let g = stream(&b, &f, l, true).glyphs(0);
        assert!((g[0].quad[0] - 0.0).abs() < 1e-3 && (g[15].quad[2] - 200.0).abs() < 1e-3);
    }

    #[test]
    fn lines_in_the_box() {
        let f = font();
        // centred: "A", then a taller "B" on the next line, kerned
        let b = [16, 0x20, 0x0A, 3, 14, 2, 0, 2, 0, 22, 0x20, 0x0B, 23, 15, 0];
        let g = stream(&b, &f, look(), false).glyphs(0);
        assert_eq!(g[0].quad, [84.0, 0.0, 116.0, 32.0]);
        // (its margins are 5 and 4: one of each stays)
        assert_eq!(
            g[1].quad,
            [100.0 - 25.0 - 8.0, 32.0, 100.0 - 25.0 - 8.0 + 64.0, 96.0]
        );
    }

    #[test]
    fn garbage_ends() {
        let f = font();
        for b in [&[8, 0, 0, 0, 0][..], &[9, 0, 0, 0, 0], &[14, 1], &[0xFF], &[]] {
            stream(b, &f, look(), false).glyphs(0);
        }
    }

    #[test]
    fn glyphs_cover_their_quads() {
        let f = font();
        let mut b = crate::hsd::archive::tests::Builder::default();
        b.alloc(16);
        let a = b.build();
        let a = Archive::parse(&a).unwrap();
        let s = Strings {
            archive: &a,
            table: 0,
        };
        let g = Glyph {
            code: 0x2000,
            quad: [2.0, 1.0, 6.0, 3.0],
            color: [200, 100, 0],
        };
        let p = draw(&f, s, &[g], 8, 4);
        let at = |x: usize, y: usize| &p.pixels[(y * 8 + x) * 4..][..4];
        assert_eq!(at(2, 1), [200, 100, 0, 255]);
        assert_eq!(at(5, 2), [200, 100, 0, 255]);
        assert_eq!(at(6, 2), [0, 0, 0, 255]);
        assert_eq!(at(3, 0), [0, 0, 0, 255]);
    }

    /// The real font; skipped (passes) without `SVR_MELEE_ISO`.
    #[test]
    fn the_games_font_when_available() {
        let Some(mut files) = crate::iso::GameFiles::from_env() else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        let f = Font::from_dol(&files.read_dol().unwrap()).unwrap();
        // a letter two bytes, a run of digits in its two commands
        assert_eq!(f.encode("Az").len(), 4);
        assert_eq!(f.encode("Ａｚ"), f.encode("Az"));
        assert_eq!(f.encode("08:00 00").len(), 5 + 16 + 1);
        // what players' names have besides
        assert_eq!(f.encode("!"), f.encode("！"));
        assert_eq!(f.encode("!#ぁンー").len(), 10);
    }
}
