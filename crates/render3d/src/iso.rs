//! Reading files out of a GameCube disc image (plain `.iso` / `.gcm`): the disc header, the file
//! system table (FST) and `main.dol`. This is all the 3D view needs from the user's Melee disc;
//! the files can be read straight from the image or extracted once into a folder.
//!
//! Layout (public GameCube knowledge, also what `docs/research/R2-test/gcm_extract.py` reads):
//! - `0x000` game id (6 ASCII bytes), `0x006` disc number, `0x007` revision.
//! - `0x420` offset of `main.dol`, `0x424` offset of the FST, `0x428` its size (all big-endian u32).
//! - The FST is an array of 12-byte entries followed by a string table. Entry 0 is the root
//!   directory; its third word is the number of entries. Each entry: a flags byte (1 = directory)
//!   with a 24-bit name offset into the string table, then for files `(offset, size)` and for
//!   directories `(parent index, index one past its last entry)`.
//!
//! Everything read from the disc is checked: a damaged or foreign image gives an [`IsoError`],
//! never a panic or an allocation the size of a garbage field.

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Melee's game id.
pub const MELEE_GAME_ID: &str = "GALE01";
/// NTSC 1.02's revision byte.
pub const MELEE_102_REVISION: u8 = 2;

/// The largest FST we accept (Melee's is ~32 KB).
const MAX_FST_SIZE: u32 = 4 << 20;
/// The largest single file we read into memory (Melee's `.dat` files are under 30 MB; the movies,
/// up to ~490 MB, are only ever extracted, streamed).
const MAX_FILE_SIZE: u32 = 256 << 20;

#[derive(Debug)]
pub enum IsoError {
    Io(io::Error),
    /// The image is not a GameCube disc, or its header or file table doesn't make sense.
    Malformed(String),
    /// A GameCube disc, but not Melee NTSC 1.02 (`found` is e.g. "GALE01 revision 0").
    WrongGame {
        found: String,
    },
    /// No file of that name on the disc.
    NotFound(String),
}

impl fmt::Display for IsoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IsoError::Io(e) => write!(f, "can't read the disc image: {e}"),
            IsoError::Malformed(m) => write!(f, "not a readable GameCube disc image: {m}"),
            IsoError::WrongGame { found } => write!(f, "not Melee NTSC 1.02 (it is {found})"),
            IsoError::NotFound(n) => write!(
                f,
                "{n} is not on the disc (a modified disc image may have removed it)"
            ),
        }
    }
}

impl std::error::Error for IsoError {}

impl From<io::Error> for IsoError {
    fn from(e: io::Error) -> Self {
        IsoError::Io(e)
    }
}

fn malformed(m: impl Into<String>) -> IsoError {
    IsoError::Malformed(m.into())
}

/// The first bytes of a disc.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscHeader {
    pub game_id: String,
    pub revision: u8,
    pub dol_offset: u32,
    pub fst_offset: u32,
    pub fst_size: u32,
}

impl DiscHeader {
    pub fn is_melee_102(&self) -> bool {
        self.game_id == MELEE_GAME_ID && self.revision == MELEE_102_REVISION
    }
}

/// One file of the disc's file system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscFile {
    /// Its path on the disc, `/`-separated, without a leading slash (`"GrIz.dat"`, `"audio/1padv.ssm"`).
    pub path: String,
    pub offset: u32,
    pub size: u32,
}

/// An open disc image: its header and file table, and the image to read files from.
pub struct Disc<R> {
    reader: R,
    len: u64,
    pub header: DiscHeader,
    pub files: Vec<DiscFile>,
}

impl Disc<File> {
    /// Open a disc image file. Doesn't check which game it is; see [`Disc::require_melee_102`].
    pub fn open(path: &Path) -> Result<Self, IsoError> {
        Disc::new(File::open(path)?)
    }
}

impl<R: Read + Seek> Disc<R> {
    /// Read the header and file table of a disc image.
    pub fn new(mut reader: R) -> Result<Self, IsoError> {
        let len = reader.seek(SeekFrom::End(0))?;
        let mut head = [0u8; 0x440];
        read_at(&mut reader, len, 0, &mut head).map_err(|_| malformed("too short for a disc header"))?;
        let id = &head[..6];
        if !id.iter().all(|b| b.is_ascii_alphanumeric()) {
            return Err(malformed("no GameCube game id at its start"));
        }
        let header = DiscHeader {
            game_id: String::from_utf8_lossy(id).into_owned(),
            revision: head[7],
            dol_offset: be32(&head, 0x420),
            fst_offset: be32(&head, 0x424),
            fst_size: be32(&head, 0x428),
        };
        if header.fst_size < 12 || header.fst_size > MAX_FST_SIZE {
            return Err(malformed(format!(
                "its file table size ({}) is out of range",
                header.fst_size
            )));
        }
        let mut fst = vec![0u8; header.fst_size as usize];
        read_at(&mut reader, len, u64::from(header.fst_offset), &mut fst)
            .map_err(|_| malformed("its file table lies past the end of the image"))?;
        let files = parse_fst(&fst, len)?;
        Ok(Disc {
            reader,
            len,
            header,
            files,
        })
    }

    /// Fail unless this is Melee NTSC 1.02.
    pub fn require_melee_102(&self) -> Result<(), IsoError> {
        if self.header.is_melee_102() {
            Ok(())
        } else {
            Err(IsoError::WrongGame {
                found: format!("{} revision {}", self.header.game_id, self.header.revision),
            })
        }
    }

    /// Look a file up by its disc path, ignoring ASCII case (`"griz.dat"` finds `"GrIz.dat"`).
    pub fn find(&self, path: &str) -> Option<&DiscFile> {
        let path = path.trim_start_matches('/');
        self.files.iter().find(|f| f.path.eq_ignore_ascii_case(path))
    }

    /// Read a whole file.
    pub fn read(&mut self, file: &DiscFile) -> Result<Vec<u8>, IsoError> {
        if file.size > MAX_FILE_SIZE {
            return Err(malformed(format!(
                "{} is too large ({} bytes)",
                file.path, file.size
            )));
        }
        let mut buf = vec![0u8; file.size as usize];
        read_at(&mut self.reader, self.len, u64::from(file.offset), &mut buf)
            .map_err(|_| malformed(format!("{} lies past the end of the image", file.path)))?;
        Ok(buf)
    }

    /// Read a file by its disc path (see [`Disc::find`]).
    pub fn read_path(&mut self, path: &str) -> Result<Vec<u8>, IsoError> {
        let file = self
            .find(path)
            .cloned()
            .ok_or_else(|| IsoError::NotFound(path.to_owned()))?;
        self.read(&file)
    }

    /// `main.dol`, the game's executable (not in the FST): its size is the end of its furthest section.
    pub fn read_dol(&mut self) -> Result<Vec<u8>, IsoError> {
        let at = u64::from(self.header.dol_offset);
        let mut head = [0u8; 0x100];
        read_at(&mut self.reader, self.len, at, &mut head)
            .map_err(|_| malformed("main.dol is past the end"))?;
        let mut size = 0x100u64;
        for i in 0..18 {
            let off = u64::from(be32(&head, i * 4));
            let sz = u64::from(be32(&head, 0x90 + i * 4));
            size = size.max(off + sz);
        }
        if size > u64::from(MAX_FILE_SIZE) {
            return Err(malformed("main.dol's sections are out of range"));
        }
        let mut buf = vec![0u8; size as usize];
        read_at(&mut self.reader, self.len, at, &mut buf)
            .map_err(|_| malformed("main.dol is past the end"))?;
        Ok(buf)
    }

    /// Extract every file (keeping the disc's folders) plus `main.dol` into `out`. Returns the number of
    /// files written. Disc paths are checked so that nothing is written outside `out`.
    pub fn extract_all(&mut self, out: &Path) -> Result<usize, IsoError> {
        std::fs::create_dir_all(out)?;
        let dol = self.read_dol()?;
        std::fs::write(out.join("main.dol"), dol)?;
        let files = self.files.clone();
        for f in &files {
            let dest = safe_join(out, &f.path)
                .ok_or_else(|| malformed(format!("unsafe file name on the disc: {:?}", f.path)))?;
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)?;
            }
            // streamed: the movies are up to ~490 MB
            if u64::from(f.offset) + u64::from(f.size) > self.len {
                return Err(malformed(format!("{} lies past the end of the image", f.path)));
            }
            self.reader.seek(SeekFrom::Start(u64::from(f.offset)))?;
            let mut src = (&mut self.reader).take(u64::from(f.size));
            let mut dst = io::BufWriter::new(File::create(&dest)?);
            if io::copy(&mut src, &mut dst)? != u64::from(f.size) {
                return Err(malformed(format!("{} is cut short", f.path)));
            }
            io::Write::flush(&mut dst)?;
        }
        Ok(files.len() + 1)
    }
}

/// `out` joined with a `/`-separated disc path, or `None` if a component could escape `out`.
fn safe_join(out: &Path, disc_path: &str) -> Option<PathBuf> {
    let mut p = out.to_path_buf();
    for part in disc_path.split('/') {
        let bad = part.is_empty()
            || part == "."
            || part == ".."
            || part.contains(['\\', ':', '\0'])
            || Path::new(part).is_absolute();
        if bad {
            return None;
        }
        p.push(part);
    }
    Some(p)
}

fn read_at<R: Read + Seek>(r: &mut R, len: u64, at: u64, buf: &mut [u8]) -> io::Result<()> {
    if at.checked_add(buf.len() as u64).is_none_or(|end| end > len) {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "past the end"));
    }
    r.seek(SeekFrom::Start(at))?;
    r.read_exact(buf)
}

fn be32(b: &[u8], at: usize) -> u32 {
    match b.get(at..at + 4) {
        Some(s) => u32::from_be_bytes([s[0], s[1], s[2], s[3]]),
        None => 0,
    }
}

/// Parse a file table. `disc_len` bounds the files' extents.
pub fn parse_fst(fst: &[u8], disc_len: u64) -> Result<Vec<DiscFile>, IsoError> {
    if fst.len() < 12 {
        return Err(malformed("file table too short"));
    }
    if fst[0] != 1 {
        return Err(malformed("file table's first entry is not the root folder"));
    }
    let n = be32(fst, 8) as usize;
    let strings_at = n.checked_mul(12).filter(|&s| s <= fst.len() && n >= 1);
    let Some(strings_at) = strings_at else {
        return Err(malformed(format!(
            "file table claims {n} entries, which don't fit"
        )));
    };
    let strings = &fst[strings_at..];
    let name = |off: usize| -> Result<String, IsoError> {
        let rest = strings
            .get(off..)
            .ok_or_else(|| malformed("a file name lies outside the string table"))?;
        let end = rest
            .iter()
            .position(|&b| b == 0)
            .ok_or_else(|| malformed("unterminated file name"))?;
        // Disc names are Shift-JIS/ASCII; Melee's are ASCII. Anything else is kept readable.
        Ok(rest[..end].iter().map(|&b| char::from(b)).collect())
    };
    let mut files = Vec::new();
    // Open directories: (index one past their last entry, path prefix).
    let mut dirs: Vec<(usize, String)> = vec![(n, String::new())];
    for i in 1..n {
        while dirs.len() > 1 && dirs.last().is_some_and(|d| i >= d.0) {
            dirs.pop();
        }
        let at = i * 12;
        let word = be32(fst, at);
        let (a, b) = (be32(fst, at + 4), be32(fst, at + 8));
        let is_dir = word >> 24 != 0;
        let nm = name((word & 0x00ff_ffff) as usize)?;
        let prefix = dirs.last().map(|d| d.1.as_str()).unwrap_or("");
        let path = if prefix.is_empty() {
            nm
        } else {
            format!("{prefix}/{nm}")
        };
        if is_dir {
            let end = b as usize;
            let parent_end = dirs.last().map(|d| d.0).unwrap_or(n);
            if end <= i || end > parent_end {
                return Err(malformed(format!("folder {path:?} has a bad extent")));
            }
            dirs.push((end, path));
        } else {
            if u64::from(a) + u64::from(b) > disc_len {
                return Err(malformed(format!("{path} lies past the end of the image")));
            }
            files.push(DiscFile {
                path,
                offset: a,
                size: b,
            });
        }
    }
    Ok(files)
}

/// Where the 3D view gets game files from: the disc image itself or a folder it was extracted to.
pub enum GameFiles {
    Iso(Box<Disc<File>>),
    Dir(PathBuf),
}

/// The path in `SVR_MELEE_ISO`; `None` when it is unset or empty (an empty value means unset, as
/// `SVR_MELEE_ISO= cargo test` gives it).
pub fn env_iso() -> Option<PathBuf> {
    std::env::var_os("SVR_MELEE_ISO")
        .filter(|p| !p.is_empty())
        .map(PathBuf::from)
}

impl GameFiles {
    /// Open a Melee NTSC 1.02 disc image (checked).
    pub fn open_iso(path: &Path) -> Result<Self, IsoError> {
        let disc = Disc::open(path)?;
        disc.require_melee_102()?;
        Ok(GameFiles::Iso(Box::new(disc)))
    }

    /// Use a folder of extracted files (as [`Disc::extract_all`] writes it).
    pub fn dir(path: &Path) -> Self {
        GameFiles::Dir(path.to_path_buf())
    }

    /// Read a file by its disc path (`"GrIz.dat"`). On an ISO the case of the name doesn't matter.
    /// A few files (Pokémon Stadium, the common items, red Falcon) come in an American version
    /// beside the Japanese one: that one is read, as the game does in English.
    pub fn read(&mut self, name: &str) -> Result<Vec<u8>, IsoError> {
        if let Some(stem) = name.strip_suffix(".dat")
            && let Ok(b) = self.read_exact(&format!("{stem}.usd"))
        {
            return Ok(b);
        }
        self.read_exact(name)
    }

    fn read_exact(&mut self, name: &str) -> Result<Vec<u8>, IsoError> {
        match self {
            GameFiles::Iso(d) => d.read_path(name),
            GameFiles::Dir(dir) => {
                let p = safe_join(dir, name).ok_or_else(|| IsoError::NotFound(name.to_owned()))?;
                match std::fs::read(&p) {
                    Ok(b) => Ok(b),
                    Err(e) if e.kind() == io::ErrorKind::NotFound => Err(IsoError::NotFound(name.to_owned())),
                    Err(e) => Err(IsoError::Io(e)),
                }
            }
        }
    }

    /// The game's executable: from the disc, or the folder's `main.dol` (as [`Disc::extract_all`]
    /// writes it).
    pub fn read_dol(&mut self) -> Result<Vec<u8>, IsoError> {
        match self {
            GameFiles::Iso(d) => d.read_dol(),
            GameFiles::Dir(_) => self.read("main.dol"),
        }
    }

    /// The disc image named by `SVR_MELEE_ISO`, for tests and dev tools that need real game files.
    /// `None` when it is unset, empty or not Melee 1.02 (with the reason on stderr).
    pub fn from_env() -> Option<Self> {
        let path = env_iso()?;
        match GameFiles::open_iso(&path) {
            Ok(g) => Some(g),
            Err(e) => {
                eprintln!("SVR_MELEE_ISO: {e}");
                None
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Cursor;

    /// A tiny synthetic disc: header, a main.dol with one section, an FST with a root file,
    /// a folder with two files, and another root file after the folder.
    pub(crate) fn synthetic_disc(game: &[u8; 6], revision: u8, files: &[(&str, &[u8])]) -> Vec<u8> {
        // Entries: root, then files in order; a name containing '/' goes in folder "audio".
        let mut entries: Vec<(bool, String, u32, u32)> = Vec::new();
        let mut data: Vec<(usize, Vec<u8>)> = Vec::new();
        let (root, sub): (Vec<_>, Vec<_>) = files.iter().partition(|(n, _)| !n.contains('/'));
        let mut order: Vec<(&str, &[u8])> = Vec::new();
        order.extend(root.iter().take(1).map(|(n, d)| (*n, *d)));
        order.extend(sub.iter().map(|(n, d)| (*n, *d)));
        order.extend(root.iter().skip(1).map(|(n, d)| (*n, *d)));
        let mut cursor = 0x8000u32;
        let mut in_dir = false;
        // the folder's FST index (after the root and the first root file) and one past its last entry
        let dir_index = 1 + usize::from(!root.is_empty());
        let dir_end = (dir_index + 1 + sub.len()) as u32;
        for (n, d) in &order {
            if n.contains('/') && !in_dir {
                entries.push((true, "audio".into(), 0, dir_end));
                in_dir = true;
            }
            let leaf = n.rsplit('/').next().unwrap_or(n).to_string();
            entries.push((false, leaf, cursor, d.len() as u32));
            data.push((cursor as usize, d.to_vec()));
            cursor += (d.len() as u32 + 31) & !31;
        }
        let n = entries.len() + 1;
        let mut fst = vec![0u8; n * 12];
        fst[0] = 1;
        fst[8..12].copy_from_slice(&(n as u32).to_be_bytes());
        let mut strings = Vec::new();
        for (i, (dir, name, a, b)) in entries.iter().enumerate() {
            let at = (i + 1) * 12;
            let word = (u32::from(*dir) << 24) | strings.len() as u32;
            fst[at..at + 4].copy_from_slice(&word.to_be_bytes());
            fst[at + 4..at + 8].copy_from_slice(&a.to_be_bytes());
            fst[at + 8..at + 12].copy_from_slice(&b.to_be_bytes());
            strings.extend_from_slice(name.as_bytes());
            strings.push(0);
        }
        fst.extend_from_slice(&strings);
        let fst_off = 0x2000u32;
        let dol_off = 0x1000u32;
        let mut img = vec![0u8; cursor as usize];
        img[..6].copy_from_slice(game);
        img[7] = revision;
        img[0x420..0x424].copy_from_slice(&dol_off.to_be_bytes());
        img[0x424..0x428].copy_from_slice(&fst_off.to_be_bytes());
        img[0x428..0x42c].copy_from_slice(&(fst.len() as u32).to_be_bytes());
        // main.dol: one text section at 0x100, 0x20 bytes
        let d = dol_off as usize;
        img[d..d + 4].copy_from_slice(&0x100u32.to_be_bytes());
        img[d + 0x90..d + 0x94].copy_from_slice(&0x20u32.to_be_bytes());
        img[d + 0x100..d + 0x120].fill(0xAB);
        img[fst_off as usize..fst_off as usize + fst.len()].copy_from_slice(&fst);
        for (at, bytes) in data {
            img[at..at + bytes.len()].copy_from_slice(&bytes);
        }
        img
    }

    fn sample() -> Vec<u8> {
        synthetic_disc(
            b"GALE01",
            2,
            &[
                ("GrIz.dat", b"fountain"),
                ("audio/a.ssm", b"aa"),
                ("audio/b.ssm", b"bbb"),
                ("PlFxNr.dat", b"fox"),
            ],
        )
    }

    #[test]
    fn reads_header_and_files() {
        let mut disc = Disc::new(Cursor::new(sample())).unwrap();
        assert_eq!(disc.header.game_id, "GALE01");
        assert_eq!(disc.header.revision, 2);
        disc.require_melee_102().unwrap();
        let paths: Vec<_> = disc.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["GrIz.dat", "audio/a.ssm", "audio/b.ssm", "PlFxNr.dat"]);
        assert_eq!(disc.read_path("griz.DAT").unwrap(), b"fountain");
        assert_eq!(disc.read_path("/audio/b.ssm").unwrap(), b"bbb");
        assert_eq!(disc.read_path("PlFxNr.dat").unwrap(), b"fox");
        assert!(matches!(disc.read_path("nope.dat"), Err(IsoError::NotFound(_))));
        let dol = disc.read_dol().unwrap();
        assert_eq!(dol.len(), 0x120);
        assert!(dol[0x100..].iter().all(|&b| b == 0xAB));
    }

    #[test]
    fn rejects_other_games_and_revisions() {
        let other = synthetic_disc(b"GALE01", 0, &[("a.dat", b"x")]);
        let disc = Disc::new(Cursor::new(other)).unwrap();
        match disc.require_melee_102() {
            Err(IsoError::WrongGame { found }) => assert_eq!(found, "GALE01 revision 0"),
            other => panic!("{other:?}"),
        }
        let pal = synthetic_disc(b"GALP01", 2, &[("a.dat", b"x")]);
        assert!(Disc::new(Cursor::new(pal)).unwrap().require_melee_102().is_err());
    }

    #[test]
    fn extracts_into_a_folder() {
        let dir = std::env::temp_dir().join(format!("svr-render3d-iso-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut disc = Disc::new(Cursor::new(sample())).unwrap();
        assert_eq!(disc.extract_all(&dir).unwrap(), 5);
        assert_eq!(std::fs::read(dir.join("audio").join("b.ssm")).unwrap(), b"bbb");
        assert_eq!(std::fs::read(dir.join("main.dol")).unwrap().len(), 0x120);
        let mut files = GameFiles::dir(&dir);
        assert_eq!(files.read("GrIz.dat").unwrap(), b"fountain");
        assert!(matches!(files.read("../x"), Err(IsoError::NotFound(_))));
        // the American version before the Japanese one
        std::fs::write(dir.join("GrIz.usd"), b"USA").unwrap();
        assert_eq!(files.read("GrIz.dat").unwrap(), b"USA");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn safe_join_refuses_escapes() {
        let base = Path::new("out");
        assert!(safe_join(base, "a/b.dat").is_some());
        for bad in ["../x", "a/../../x", "/abs", "", "a//b", "c:\\x", "a\\..\\b", "."] {
            assert!(safe_join(base, bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn garbage_and_truncated_images_are_errors() {
        let good = sample();
        // every truncation either parses (when the cut is past what's read) or errors; never panics
        for len in (0..good.len()).step_by(97).chain([0, 1, 6, 0x43f, 0x440]) {
            let cut = good[..len.min(good.len())].to_vec();
            if let Ok(mut d) = Disc::new(Cursor::new(cut)) {
                let files = d.files.clone();
                for f in &files {
                    let _ = d.read(f);
                }
                let _ = d.read_dol();
            }
        }
        // pseudo-random garbage in the header and FST
        let mut seed = 0x1234_5678u32;
        for _ in 0..300 {
            let mut img = good.clone();
            for _ in 0..16 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = if seed & 1 == 0 {
                    0x420 + (seed >> 8) as usize % 16
                } else {
                    0x2000 + (seed >> 8) as usize % 120
                };
                img[at] = (seed >> 24) as u8;
            }
            if let Ok(mut d) = Disc::new(Cursor::new(img)) {
                let files = d.files.clone();
                for f in &files {
                    let _ = d.read(f);
                }
                let _ = d.read_dol();
            }
        }
        assert!(Disc::new(Cursor::new(vec![0u8; 0x1000])).is_err());
    }

    /// Real disc, when `SVR_MELEE_ISO` points at one: list it and read a stage file. Logs counts only.
    #[test]
    fn real_iso_when_available() {
        let Some(path) = env_iso() else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        let mut disc = Disc::open(&path).unwrap();
        disc.require_melee_102().unwrap();
        let griz = disc.read_path("GrIz.dat").unwrap();
        eprintln!(
            "{} files on the disc; GrIz.dat {} bytes",
            disc.files.len(),
            griz.len()
        );
        assert!(disc.files.len() > 900);
    }
}
