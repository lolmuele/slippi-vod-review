//! An HSD archive (HAL's sysdolphin `.dat` file): a header, a data block whose pointers are
//! offsets into itself, a relocation table saying which words of the data block are pointers,
//! and named root ("public") and reference ("extern") nodes.
//!
//! Ported from melee-3d-viewer's `parseArchive`/`ptr` (`src/render3d/hsd.ts`, MIT). Every read is
//! bounds-checked and returns [`HsdError`] instead of panicking: the files come from the user's
//! disc and may be damaged or not HSD at all.

use std::collections::HashSet;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HsdError {
    /// The file isn't an HSD archive (or its header doesn't fit it).
    NotAnArchive(String),
    /// A read at `offset` (`len` bytes) past the end of the data block.
    OutOfBounds { offset: u64, len: usize },
    /// A structure that makes no sense: a joint tree that loops, a missing root, an absurd count.
    Malformed(String),
}

impl fmt::Display for HsdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HsdError::NotAnArchive(m) => write!(f, "not an HSD archive: {m}"),
            HsdError::OutOfBounds { offset, len } => {
                write!(
                    f,
                    "damaged HSD archive: a read of {len} bytes at {offset:#x} is past its end"
                )
            }
            HsdError::Malformed(m) => write!(f, "damaged HSD archive: {m}"),
        }
    }
}

impl std::error::Error for HsdError {}

pub type Result<T> = std::result::Result<T, HsdError>;

pub(crate) fn malformed<T>(m: impl Into<String>) -> Result<T> {
    Err(HsdError::Malformed(m.into()))
}

/// A parsed archive. Offsets everywhere are into [`Archive::data`] (the data block).
#[derive(Clone, Debug)]
pub struct Archive {
    data: Vec<u8>,
    reloc: HashSet<u32>,
    /// Every offset something points at (pointer values and root nodes), sorted: where one
    /// structure ends and the next begins, as HSDLib (MIT) sizes structures.
    targets: Vec<u32>,
    /// Root nodes by name, in file order (`map_head`, `ftDataFox`, ...).
    pub publics: Vec<(String, u32)>,
    /// Reference nodes (unresolved symbols other files provide), in file order.
    pub externs: Vec<(String, u32)>,
}

const HEADER: usize = 0x20;
/// Counts beyond this are garbage, not a real file (Melee's largest has ~60k relocations).
const MAX_ENTRIES: u32 = 1 << 22;

impl Archive {
    /// Parse a whole file.
    pub fn parse(file: &[u8]) -> Result<Archive> {
        if file.len() < HEADER {
            return Err(HsdError::NotAnArchive("too short".into()));
        }
        let be = |at: usize| u32::from_be_bytes([file[at], file[at + 1], file[at + 2], file[at + 3]]);
        let file_size = be(0x00) as usize;
        let data_size = be(0x04) as usize;
        let n_reloc = be(0x08);
        let n_public = be(0x0c);
        let n_extern = be(0x10);
        if n_reloc > MAX_ENTRIES || n_public > MAX_ENTRIES || n_extern > MAX_ENTRIES {
            return Err(HsdError::NotAnArchive("absurd table sizes in its header".into()));
        }
        let tables = (n_reloc as usize) * 4 + (n_public as usize + n_extern as usize) * 8;
        let end = HEADER + data_size + tables;
        if file_size > file.len() || end > file.len() || data_size == 0 {
            return Err(HsdError::NotAnArchive("its header does not fit the file".into()));
        }
        let data = file[HEADER..HEADER + data_size].to_vec();
        let mut p = HEADER + data_size;
        let mut reloc = HashSet::with_capacity(n_reloc as usize);
        for _ in 0..n_reloc {
            reloc.insert(be(p));
            p += 4;
        }
        let str_base = p + (n_public as usize + n_extern as usize) * 8;
        // names are read up to the file's stated size (or its end when that is 0)
        let limit = if file_size == 0 {
            file.len()
        } else {
            file_size.min(file.len())
        };
        let read_name = |at: usize| -> String {
            let mut s = String::new();
            let mut i = at;
            while i < limit && file[i] != 0 {
                s.push(char::from(file[i]));
                i += 1;
            }
            s
        };
        let mut publics = Vec::with_capacity(n_public as usize);
        for _ in 0..n_public {
            publics.push((read_name(str_base.saturating_add(be(p + 4) as usize)), be(p)));
            p += 8;
        }
        let mut externs = Vec::with_capacity(n_extern as usize);
        for _ in 0..n_extern {
            externs.push((read_name(str_base.saturating_add(be(p + 4) as usize)), be(p)));
            p += 8;
        }
        let mut targets: Vec<u32> = reloc
            .iter()
            .filter_map(|&at| {
                let i = at as usize;
                data.get(i..i.checked_add(4)?)
                    .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
            })
            .chain(publics.iter().map(|&(_, o)| o))
            .collect();
        targets.sort_unstable();
        targets.dedup();
        Ok(Archive {
            data,
            reloc,
            targets,
            publics,
            externs,
        })
    }

    /// The data block.
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// The data block, writable (a stage sets render flags in its materials as it loads).
    pub fn data_mut(&mut self) -> &mut [u8] {
        &mut self.data
    }

    pub fn len(&self) -> usize {
        self.data.len()
    }

    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    /// A root node's offset by name.
    pub fn public(&self, name: &str) -> Option<u32> {
        self.publics.iter().find(|(n, _)| n == name).map(|&(_, o)| o)
    }

    /// `len` bytes at `at`.
    pub fn bytes(&self, at: u32, len: usize) -> Result<&[u8]> {
        let start = at as usize;
        start
            .checked_add(len)
            .and_then(|end| self.data.get(start..end))
            .ok_or(HsdError::OutOfBounds {
                offset: u64::from(at),
                len,
            })
    }

    /// Everything from `at` to the end of the data block (empty when `at` is past it).
    pub fn tail(&self, at: u32) -> &[u8] {
        self.data.get(at as usize..).unwrap_or(&[])
    }

    fn arr<const N: usize>(&self, at: u32) -> Result<[u8; N]> {
        let b = self.bytes(at, N)?;
        let mut out = [0u8; N];
        out.copy_from_slice(b);
        Ok(out)
    }

    pub fn u8(&self, at: u32) -> Result<u8> {
        Ok(self.arr::<1>(at)?[0])
    }
    pub fn i8(&self, at: u32) -> Result<i8> {
        Ok(self.u8(at)? as i8)
    }
    pub fn u16(&self, at: u32) -> Result<u16> {
        Ok(u16::from_be_bytes(self.arr(at)?))
    }
    pub fn i16(&self, at: u32) -> Result<i16> {
        Ok(i16::from_be_bytes(self.arr(at)?))
    }
    pub fn u32(&self, at: u32) -> Result<u32> {
        Ok(u32::from_be_bytes(self.arr(at)?))
    }
    pub fn i32(&self, at: u32) -> Result<i32> {
        Ok(i32::from_be_bytes(self.arr(at)?))
    }
    pub fn f32(&self, at: u32) -> Result<f32> {
        Ok(f32::from_be_bytes(self.arr(at)?))
    }
    /// Three floats (a vector).
    pub fn vec3(&self, at: u32) -> Result<[f32; 3]> {
        Ok([
            self.f32(at)?,
            self.f32(at.wrapping_add(4))?,
            self.f32(at.wrapping_add(8))?,
        ])
    }
    /// Four bytes as an RGBA colour in 0..1.
    pub fn rgba(&self, at: u32) -> Result<[f32; 4]> {
        let b: [u8; 4] = self.arr(at)?;
        Ok(b.map(|v| f32::from(v) / 255.0))
    }

    /// How many bytes the structure at `at` can have: up to the next offset anything points at
    /// (or the end of the data block). Arrays without a stored length (HSDLib's
    /// `HSDArrayAccessor`) are sized this way.
    pub fn extent(&self, at: u32) -> usize {
        let end = match self.targets.binary_search(&at) {
            Ok(i) => self.targets.get(i + 1),
            Err(i) => self.targets.get(i),
        };
        let end = end.map_or(self.data.len(), |&e| (e as usize).min(self.data.len()));
        end.saturating_sub(at as usize)
    }

    /// Whether the word at `at` is a pointer (listed in the relocation table).
    pub fn is_pointer(&self, at: u32) -> bool {
        self.reloc.contains(&at)
    }

    /// A pointer field: `None` unless the relocation table says the word at `at` is a pointer.
    /// A pointer that points outside the data block is an error.
    pub fn ptr(&self, at: u32) -> Result<Option<u32>> {
        if !self.reloc.contains(&at) {
            return Ok(None);
        }
        let p = self.u32(at)?;
        if p as usize >= self.data.len() {
            return Err(HsdError::OutOfBounds {
                offset: u64::from(p),
                len: 1,
            });
        }
        Ok(Some(p))
    }

    /// A NUL-terminated string at `at` (empty when out of range).
    pub fn string(&self, at: u32) -> String {
        self.tail(at)
            .iter()
            .take_while(|&&b| b != 0)
            .map(|&b| char::from(b))
            .collect()
    }

    /// Set the 32-bit word at `at` (a render-mode flag the loader adds).
    pub fn set_u32(&mut self, at: u32, v: u32) -> Result<()> {
        let start = at as usize;
        let slot = self
            .data
            .get_mut(start..start.saturating_add(4))
            .filter(|s| s.len() == 4)
            .ok_or(HsdError::OutOfBounds {
                offset: u64::from(at),
                len: 4,
            })?;
        slot.copy_from_slice(&v.to_be_bytes());
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Builds an archive in memory: data words, which of them are pointers, and named roots.
    #[derive(Default)]
    pub(crate) struct Builder {
        pub data: Vec<u8>,
        pub reloc: Vec<u32>,
        pub publics: Vec<(String, u32)>,
    }

    impl Builder {
        /// Reserve `n` zero bytes (aligned to 4) and return their offset.
        pub fn alloc(&mut self, n: usize) -> u32 {
            while !self.data.len().is_multiple_of(4) {
                self.data.push(0);
            }
            let at = self.data.len() as u32;
            self.data.resize(self.data.len() + n, 0);
            at
        }
        pub fn put_u16(&mut self, at: u32, v: u16) {
            self.data[at as usize..at as usize + 2].copy_from_slice(&v.to_be_bytes());
        }
        pub fn put_u32(&mut self, at: u32, v: u32) {
            self.data[at as usize..at as usize + 4].copy_from_slice(&v.to_be_bytes());
        }
        pub fn put_f32(&mut self, at: u32, v: f32) {
            self.put_u32(at, v.to_bits());
        }
        pub fn put_bytes(&mut self, at: u32, b: &[u8]) {
            self.data[at as usize..at as usize + b.len()].copy_from_slice(b);
        }
        /// A pointer field at `at` pointing to `to`.
        pub fn put_ptr(&mut self, at: u32, to: u32) {
            self.put_u32(at, to);
            self.reloc.push(at);
        }
        pub fn public(&mut self, name: &str, at: u32) {
            self.publics.push((name.into(), at));
        }
        pub fn build(&self) -> Vec<u8> {
            let mut strings = Vec::new();
            let mut table = Vec::new();
            for (name, at) in &self.publics {
                table.extend_from_slice(&at.to_be_bytes());
                table.extend_from_slice(&(strings.len() as u32).to_be_bytes());
                strings.extend_from_slice(name.as_bytes());
                strings.push(0);
            }
            let mut out = vec![0u8; HEADER];
            out.extend_from_slice(&self.data);
            for r in &self.reloc {
                out.extend_from_slice(&r.to_be_bytes());
            }
            out.extend_from_slice(&table);
            out.extend_from_slice(&strings);
            let size = out.len() as u32;
            out[0..4].copy_from_slice(&size.to_be_bytes());
            out[4..8].copy_from_slice(&(self.data.len() as u32).to_be_bytes());
            out[8..12].copy_from_slice(&(self.reloc.len() as u32).to_be_bytes());
            out[12..16].copy_from_slice(&(self.publics.len() as u32).to_be_bytes());
            out
        }
    }

    /// A small xorshift, so the "random" damage is the same on every run.
    pub(crate) struct Rng(pub u64);
    impl Rng {
        pub fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        pub fn below(&mut self, n: usize) -> usize {
            (self.next() % n.max(1) as u64) as usize
        }
    }

    /// Fuzz-style checks for a reader of the archive `b` builds: `read` runs on every truncation
    /// of its data block, on 3000 randomly damaged copies (bytes changed, words made pointers,
    /// pointers redirected) and on random blocks of mostly pointers. It must return, not panic.
    pub(crate) fn fuzz(b: &Builder, read: impl Fn(&Archive)) {
        for n in 0..b.data.len() {
            let cut = Builder {
                data: b.data[..n].to_vec(),
                reloc: b.reloc.clone(),
                publics: b.publics.clone(),
            };
            if let Ok(a) = Archive::parse(&cut.build()) {
                read(&a);
            }
        }
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for _ in 0..3000 {
            let mut d = Builder {
                data: b.data.clone(),
                reloc: b.reloc.clone(),
                publics: b.publics.clone(),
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
            if rng.below(3) == 0 {
                let at = (rng.below(d.data.len() / 4) * 4) as u32;
                d.reloc.push(at);
            }
            if rng.below(3) == 0 && !d.reloc.is_empty() {
                let r = d.reloc[rng.below(d.reloc.len())];
                let v = match rng.below(3) {
                    0 => u32::MAX - rng.below(64) as u32,
                    1 => (rng.below(d.data.len() / 4) * 4) as u32,
                    _ => rng.next() as u32,
                };
                d.put_u32(r, v);
            }
            if let Ok(a) = Archive::parse(&d.build()) {
                read(&a);
            }
        }
        for _ in 0..300 {
            let len = 4 + rng.below(1024) * 4;
            let mut r = Builder {
                data: (0..len).map(|_| rng.next() as u8).collect(),
                reloc: Vec::new(),
                publics: b.publics.clone(),
            };
            for i in 0..len as u32 / 4 {
                if rng.below(4) != 0 {
                    let v = (rng.below(len / 4) * 4) as u32;
                    r.put_ptr(i * 4, v);
                }
            }
            for p in &mut r.publics {
                p.1 = (rng.below(len / 4) * 4) as u32;
            }
            if let Ok(a) = Archive::parse(&r.build()) {
                read(&a);
            }
        }
    }

    #[test]
    fn parses_header_pointers_and_names() {
        let mut b = Builder::default();
        let root = b.alloc(8);
        let target = b.alloc(4);
        b.put_ptr(root, target);
        b.put_u32(root + 4, target); // the same value, but not a pointer
        b.put_f32(target, 1.5);
        b.public("map_head", root);
        b.public("other", target);
        let a = Archive::parse(&b.build()).unwrap();
        assert_eq!(a.public("map_head"), Some(root));
        assert_eq!(a.public("other"), Some(target));
        assert_eq!(a.public("nope"), None);
        assert_eq!(a.ptr(root).unwrap(), Some(target));
        assert_eq!(a.ptr(root + 4).unwrap(), None);
        assert_eq!(a.f32(target).unwrap(), 1.5);
        assert!(a.u32(target + 1).is_err());
        assert!(a.u8(u32::MAX).is_err());
        assert!(a.bytes(u32::MAX, 8).is_err());
    }

    #[test]
    fn rejects_non_archives() {
        assert!(Archive::parse(&[]).is_err());
        assert!(Archive::parse(&[0u8; 0x1f]).is_err());
        assert!(Archive::parse(&[0u8; 0x40]).is_err()); // data size 0
        let mut h = vec![0u8; 0x40];
        h[4..8].copy_from_slice(&0x1000u32.to_be_bytes()); // data bigger than the file
        assert!(Archive::parse(&h).is_err());
        let mut h = vec![0u8; 0x40];
        h[4..8].copy_from_slice(&4u32.to_be_bytes());
        h[8..12].copy_from_slice(&u32::MAX.to_be_bytes());
        assert!(Archive::parse(&h).is_err());
    }

    #[test]
    fn extents_end_where_the_next_target_starts() {
        let mut b = Builder::default();
        let root = b.alloc(8);
        let a1 = b.alloc(12);
        let a2 = b.alloc(4);
        b.put_ptr(root, a1);
        b.put_ptr(root + 4, a2);
        b.public("root", root);
        let a = Archive::parse(&b.build()).unwrap();
        assert_eq!(a.extent(root), 8);
        assert_eq!(a.extent(a1), 12);
        assert_eq!(a.extent(a1 + 4), 8);
        assert_eq!(a.extent(a2), 4);
        assert_eq!(a.extent(u32::MAX), 0);
    }

    #[test]
    fn pointer_past_the_end_is_an_error() {
        let mut b = Builder::default();
        let root = b.alloc(4);
        b.put_ptr(root, 0x1000);
        let a = Archive::parse(&b.build()).unwrap();
        assert!(a.ptr(root).is_err());
    }
}
