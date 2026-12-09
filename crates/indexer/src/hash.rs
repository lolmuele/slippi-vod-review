//! Content hashes of replays for session files (plan 4.1): a session refers to a replay by path
//! **and** SHA-256, so a moved file can be found again (4.2).
//!
//! Hashing reads the whole file, so it's only done when a session first references a replay,
//! on the session worker's thread, and the result is cached by path + size + mtime: in memory,
//! and in the library cache's `hashes` table when there is one.

use crate::cache::Cache;
use crate::walk::mtime_ms;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use svr_core::types::ReplayRef;

/// SHA-256 of the whole file, as lowercase hex.
pub fn sha256_hex(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Hashes replays, remembering what it already hashed.
pub struct Hasher {
    cache: Option<Cache>,
    memory: HashMap<PathBuf, (u64, i64, String)>,
    /// Files actually read (not answered from a cache), for tests.
    reads: usize,
}

impl Hasher {
    /// A hasher that also uses (and fills) the library cache at `cache_path`. Without one, or
    /// if it can't be opened, hashes are only remembered while the app runs.
    pub fn new(cache_path: Option<&Path>) -> Self {
        Self {
            cache: cache_path.and_then(|p| Cache::open_shared(p).ok()),
            memory: HashMap::new(),
            reads: 0,
        }
    }

    /// Files read so far (hashes that weren't cached).
    pub fn reads(&self) -> usize {
        self.reads
    }

    /// Where a replay with this hash and size may be now (plan 4.2): indexed replays of the
    /// same size, and files that had this hash when they were hashed. Only the library cache
    /// knows them; check each with [`Hasher::replay_ref`].
    pub fn candidates(&self, wanted: &ReplayRef) -> Vec<PathBuf> {
        let Some(c) = &self.cache else { return Vec::new() };
        let mut out = c.paths_with_sha256(&wanted.sha256);
        for p in c.paths_with_size(wanted.size) {
            if !out.contains(&p) {
                out.push(p);
            }
        }
        out
    }

    /// Path, size and hash of the replay as it is on disk now.
    pub fn replay_ref(&mut self, path: &Path) -> io::Result<ReplayRef> {
        let meta = std::fs::metadata(path)?;
        if !meta.is_file() {
            return Err(io::Error::other("not a file"));
        }
        let (size, mtime) = (meta.len(), mtime_ms(&meta));
        let reference = |sha256: String| ReplayRef {
            path: path.to_path_buf(),
            sha256,
            size,
        };
        if let Some((s, m, h)) = self.memory.get(path)
            && (*s, *m) == (size, mtime)
        {
            return Ok(reference(h.clone()));
        }
        if let Some(h) = self.cache.as_ref().and_then(|c| c.sha256(path, size, mtime)) {
            self.memory.insert(path.to_path_buf(), (size, mtime, h.clone()));
            return Ok(reference(h));
        }
        let h = sha256_hex(path)?;
        self.reads += 1;
        if let Some(c) = &mut self.cache {
            // Only a cache: a failed write means the file is hashed again next time.
            let _ = c.set_sha256(path, size, mtime, &h);
        }
        self.memory.insert(path.to_path_buf(), (size, mtime, h.clone()));
        Ok(reference(h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn known_digest() {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        f.write_all(b"abc").unwrap();
        assert_eq!(
            sha256_hex(f.path()).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn hashes_are_cached_until_the_file_changes() {
        let t = tempfile::tempdir().unwrap();
        let replay = t.path().join("game.slp");
        let db = t.path().join("cache/library.sqlite3");
        std::fs::write(&replay, b"first").unwrap();

        let mut h = Hasher::new(Some(&db));
        let a = h.replay_ref(&replay).unwrap();
        assert_eq!((a.size, a.sha256.len()), (5, 64));
        assert_eq!(h.replay_ref(&replay).unwrap(), a);
        assert_eq!(h.reads(), 1, "the second time comes from memory");

        // A new hasher (the next app start) finds it in the cache file.
        let mut h2 = Hasher::new(Some(&db));
        assert_eq!(h2.replay_ref(&replay).unwrap(), a);
        assert_eq!(h2.reads(), 0);

        // Changing the file (size and mtime) makes both hash it again.
        std::fs::write(&replay, b"second!").unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        File::options()
            .write(true)
            .open(&replay)
            .unwrap()
            .set_modified(later)
            .unwrap();
        let b = h2.replay_ref(&replay).unwrap();
        assert_ne!(b.sha256, a.sha256);
        assert_eq!((b.size, h2.reads()), (7, 1));
        assert_eq!(h.replay_ref(&replay).unwrap(), b);
    }

    #[test]
    fn missing_files_and_folders_are_errors() {
        let t = tempfile::tempdir().unwrap();
        let mut h = Hasher::new(None);
        assert!(h.replay_ref(&t.path().join("gone.slp")).is_err());
        assert!(h.replay_ref(t.path()).is_err());
    }

    #[test]
    fn the_cache_table_survives_a_cache_version_bump() {
        let t = tempfile::tempdir().unwrap();
        let db = t.path().join("library.sqlite3");
        let mut c = Cache::open(&db).unwrap();
        c.set_sha256(Path::new("/a.slp"), 1, 2, "ff").unwrap();
        drop(c);
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.pragma_update(None, "user_version", crate::cache::CACHE_VERSION + 1)
            .unwrap();
        drop(conn);
        let c = Cache::open(&db).unwrap();
        assert_eq!(c.sha256(Path::new("/a.slp"), 1, 2).as_deref(), Some("ff"));
        assert_eq!(c.sha256(Path::new("/a.slp"), 1, 3), None);
    }
}
