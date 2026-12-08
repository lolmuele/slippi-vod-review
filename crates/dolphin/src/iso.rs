//! Checking the Melee ISO: the disc header says which game and revision it is (cheap, done
//! first), the MD5 hash says whether it is the unmodified NTSC 1.02 dump (reads the whole file,
//! about 1.4 GB, so it runs after the header check and is cached by the service).

use md5::{Digest, Md5};
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

/// MD5 of the unmodified Super Smash Bros. Melee NTSC 1.02 disc image, the one Slippi expects.
pub const VANILLA_NTSC_102_MD5: &str = "0e63d4223b01d9aba596259dc155a174";

/// Where the disc header starts in a CISO file (after its block map).
const CISO_DATA_START: u64 = 0x8000;

/// What the header check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IsoKind {
    /// Melee NTSC 1.02 (game id `GALE01`, revision 2). `plain`: an uncompressed `.iso`/`.gcm`,
    /// so the hash can be checked.
    Melee102 { plain: bool },
    /// A GameCube image whose game or revision is wrong, e.g. `"GALE01 revision 0"`.
    OtherDisc(String),
    /// A compressed image Dolphin reads but whose header we can't (GCZ).
    Unchecked(&'static str),
    /// A format the playback Dolphin can't open, or not a disc image at all.
    NotAnImage(String),
}

/// Read the disc header of `path`.
pub fn check_header(path: &Path) -> io::Result<IsoKind> {
    let mut file = File::open(path)?;
    let mut head = [0u8; 8];
    file.read_exact(&mut head)?;
    let kind = match &head[..4] {
        b"CISO" => {
            file.seek(SeekFrom::Start(CISO_DATA_START))?;
            file.read_exact(&mut head)?;
            disc_kind(&head, false)
        }
        [0x01, 0xC0, 0x0B, 0xB1] => IsoKind::Unchecked("GCZ"),
        b"RVZ\x01" | b"WIA\x01" => IsoKind::NotAnImage(
            "an RVZ/WIA image, which the playback Dolphin can't open: convert it to ISO in Dolphin".into(),
        ),
        _ => disc_kind(&head, true),
    };
    Ok(kind)
}

fn disc_kind(head: &[u8; 8], plain: bool) -> IsoKind {
    let id = &head[..6];
    if !id.iter().all(|b| b.is_ascii_alphanumeric()) {
        return IsoKind::NotAnImage("not a GameCube disc image".into());
    }
    let id = String::from_utf8_lossy(id).into_owned();
    let revision = head[7];
    if id == "GALE01" && revision == 2 {
        IsoKind::Melee102 { plain }
    } else {
        IsoKind::OtherDisc(format!("{id} revision {revision}"))
    }
}

/// The MD5 of the whole file, as lowercase hex.
pub fn md5_hex(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Md5::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn image(bytes: &[u8]) -> tempfile::NamedTempFile {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        f.write_all(bytes).unwrap();
        f
    }

    fn disc(id: &[u8; 6], revision: u8) -> Vec<u8> {
        let mut v = id.to_vec();
        v.extend([0, revision]);
        v.resize(0x40, 0);
        v
    }

    #[test]
    fn headers() {
        let f = image(&disc(b"GALE01", 2));
        assert_eq!(check_header(f.path()).unwrap(), IsoKind::Melee102 { plain: true });
        let f = image(&disc(b"GALE01", 0));
        assert_eq!(
            check_header(f.path()).unwrap(),
            IsoKind::OtherDisc("GALE01 revision 0".into())
        );
        let f = image(&disc(b"GALP01", 0));
        assert!(matches!(check_header(f.path()).unwrap(), IsoKind::OtherDisc(_)));

        let mut ciso = b"CISO".to_vec();
        ciso.resize(CISO_DATA_START as usize, 0);
        ciso.extend(disc(b"GALE01", 2));
        let f = image(&ciso);
        assert_eq!(
            check_header(f.path()).unwrap(),
            IsoKind::Melee102 { plain: false }
        );

        let f = image(&[0x01, 0xC0, 0x0B, 0xB1, 0, 0, 0, 0, 0]);
        assert_eq!(check_header(f.path()).unwrap(), IsoKind::Unchecked("GCZ"));
        let f = image(b"RVZ\x01\0\0\0\0\0\0");
        assert!(matches!(check_header(f.path()).unwrap(), IsoKind::NotAnImage(_)));
        let f = image(b"\x7fELF\x02\x01\x01\0\0\0");
        assert!(matches!(check_header(f.path()).unwrap(), IsoKind::NotAnImage(_)));
        // Too short to have a header.
        let f = image(b"GAL");
        assert!(check_header(f.path()).is_err());
        assert!(check_header(Path::new("/no/such/melee.iso")).is_err());
    }

    #[test]
    fn md5_of_a_file() {
        let f = image(b"hello");
        assert_eq!(md5_hex(f.path()).unwrap(), "5d41402abc4b2a76b9719d911017c592");
    }
}
