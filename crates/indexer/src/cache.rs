//! The index cache: one SQLite row per replay file, keyed by path, valid while the file's size and
//! mtime are unchanged. It's only a cache: when it is unreadable or from another version, it is
//! thrown away and rebuilt.
//!
//! A second table keeps replays' SHA-256 hashes for session files (4.1), also keyed by path and
//! valid while size and mtime are unchanged. It survives cache version bumps (a hash doesn't
//! depend on how summaries are computed) and is shared with the session worker, which opens
//! the same file with [`Cache::open_shared`].

use rusqlite::{Connection, OptionalExtension, params};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use svr_core::types::LibraryEntry;

/// Bump when `LibraryEntry`/`ReplaySummary` or the way they are computed changes: old caches are
/// then rebuilt instead of showing stale data.
pub const CACHE_VERSION: i32 = 2;

pub struct Cache {
    conn: Connection,
}

fn sql_err(e: rusqlite::Error) -> String {
    e.to_string()
}

impl Cache {
    /// Open (or create) the cache file. A broken file is deleted and recreated once.
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        match Self::open_at(path) {
            Ok(c) => Ok(c),
            Err(_) => {
                for suffix in ["", "-wal", "-shm"] {
                    let mut p = path.as_os_str().to_owned();
                    p.push(suffix);
                    let _ = std::fs::remove_file(PathBuf::from(p));
                }
                Self::open_at(path)
            }
        }
    }

    /// A cache that lives only as long as the process (when the file can't be used).
    pub fn in_memory() -> Result<Self, String> {
        let conn = Connection::open_in_memory().map_err(sql_err)?;
        Self::init(conn)
    }

    /// Open (or create) the cache file next to another connection (the indexer's): unlike
    /// [`Cache::open`], a file that can't be opened is left alone.
    pub fn open_shared(path: &Path) -> Result<Self, String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        Self::open_at(path)
    }

    fn open_at(path: &Path) -> Result<Self, String> {
        let conn = Connection::open(path).map_err(sql_err)?;
        // The indexer and the session worker each have a connection; wait for the other's
        // write instead of failing.
        conn.busy_timeout(std::time::Duration::from_secs(5))
            .map_err(sql_err)?;
        conn.pragma_update(None, "journal_mode", "WAL").map_err(sql_err)?;
        conn.pragma_update(None, "synchronous", "NORMAL")
            .map_err(sql_err)?;
        Self::init(conn)
    }

    fn init(conn: Connection) -> Result<Self, String> {
        let version: i32 = conn
            .pragma_query_value(None, "user_version", |r| r.get(0))
            .map_err(sql_err)?;
        if version != CACHE_VERSION {
            conn.execute_batch("DROP TABLE IF EXISTS replays;")
                .map_err(sql_err)?;
        }
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS replays (
                path TEXT PRIMARY KEY NOT NULL,
                size INTEGER NOT NULL,
                mtime_ms INTEGER NOT NULL,
                entry TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS hashes (
                path TEXT PRIMARY KEY NOT NULL,
                size INTEGER NOT NULL,
                mtime_ms INTEGER NOT NULL,
                sha256 TEXT NOT NULL
            );",
        )
        .map_err(sql_err)?;
        conn.pragma_update(None, "user_version", CACHE_VERSION)
            .map_err(sql_err)?;
        // Make sure the file really is a database (opening is lazy).
        conn.query_row("SELECT count(*) FROM replays", [], |r| r.get::<_, i64>(0))
            .optional()
            .map_err(sql_err)?;
        Ok(Self { conn })
    }

    /// Every cached entry. Rows that don't parse are skipped (they get re-read).
    pub fn load_all(&self) -> Result<HashMap<PathBuf, LibraryEntry>, String> {
        let mut stmt = self.conn.prepare("SELECT entry FROM replays").map_err(sql_err)?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(sql_err)?;
        let mut out = HashMap::new();
        for json in rows.flatten() {
            if let Ok(e) = serde_json::from_str::<LibraryEntry>(&json) {
                out.insert(e.path.clone(), e);
            }
        }
        Ok(out)
    }

    /// Insert or replace entries in one transaction. Paths that aren't valid UTF-8 aren't cached
    /// (they are read again on each start).
    pub fn upsert(&mut self, entries: &[LibraryEntry]) -> Result<(), String> {
        let tx = self.conn.transaction().map_err(sql_err)?;
        {
            let mut stmt = tx
                .prepare_cached(
                    "INSERT OR REPLACE INTO replays (path, size, mtime_ms, entry) VALUES (?1, ?2, ?3, ?4)",
                )
                .map_err(sql_err)?;
            for e in entries {
                let Some(path) = e.path.to_str() else { continue };
                let Ok(json) = serde_json::to_string(e) else {
                    continue;
                };
                stmt.execute(params![path, e.size as i64, e.mtime_ms, json])
                    .map_err(sql_err)?;
            }
        }
        tx.commit().map_err(sql_err)
    }

    /// The stored SHA-256 of `path`, if it was hashed at this size and mtime.
    pub fn sha256(&self, path: &Path, size: u64, mtime_ms: i64) -> Option<String> {
        let path = path.to_str()?;
        self.conn
            .query_row(
                "SELECT sha256 FROM hashes WHERE path = ?1 AND size = ?2 AND mtime_ms = ?3",
                params![path, size as i64, mtime_ms],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Store the SHA-256 of `path` at this size and mtime (replacing an older one).
    pub fn set_sha256(&mut self, path: &Path, size: u64, mtime_ms: i64, sha256: &str) -> Result<(), String> {
        let Some(p) = path.to_str() else { return Ok(()) };
        self.conn
            .execute(
                "INSERT OR REPLACE INTO hashes (path, size, mtime_ms, sha256) VALUES (?1, ?2, ?3, ?4)",
                params![p, size as i64, mtime_ms, sha256],
            )
            .map(|_| ())
            .map_err(sql_err)
    }

    /// Indexed replays of exactly `size` bytes (candidates for a moved replay, plan 4.2).
    pub fn paths_with_size(&self, size: u64) -> Vec<PathBuf> {
        self.paths("SELECT path FROM replays WHERE size = ?1", params![size as i64])
    }

    /// Files that had this SHA-256 when they were hashed (they may have changed since).
    pub fn paths_with_sha256(&self, sha256: &str) -> Vec<PathBuf> {
        self.paths("SELECT path FROM hashes WHERE sha256 = ?1", params![sha256])
    }

    fn paths(&self, sql: &str, args: impl rusqlite::Params) -> Vec<PathBuf> {
        let Ok(mut stmt) = self.conn.prepare_cached(sql) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(args, |r| r.get::<_, String>(0)) else {
            return Vec::new();
        };
        rows.flatten().map(PathBuf::from).collect()
    }

    pub fn remove(&mut self, paths: &[PathBuf]) -> Result<(), String> {
        let tx = self.conn.transaction().map_err(sql_err)?;
        {
            let mut stmt = tx
                .prepare_cached("DELETE FROM replays WHERE path = ?1")
                .map_err(sql_err)?;
            for p in paths.iter().filter_map(|p| p.to_str()) {
                stmt.execute(params![p]).map_err(sql_err)?;
            }
        }
        tx.commit().map_err(sql_err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use svr_core::types::LibraryEntry;

    fn entry(path: &str, size: u64) -> LibraryEntry {
        LibraryEntry {
            path: path.into(),
            size,
            mtime_ms: 1000,
            replay: Err("unreadable replay: test".into()),
        }
    }

    #[test]
    fn round_trip_replace_and_remove() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("sub/index.sqlite3");
        let mut c = Cache::open(&path).unwrap();
        c.upsert(&[entry("/a.slp", 1), entry("/b.slp", 2)]).unwrap();
        c.upsert(&[entry("/a.slp", 10)]).unwrap();
        c.remove(&["/b.slp".into()]).unwrap();
        drop(c);
        let all = Cache::open(&path).unwrap().load_all().unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[Path::new("/a.slp")].size, 10);
    }

    #[test]
    fn finds_paths_by_size_and_hash() {
        let mut c = Cache::in_memory().unwrap();
        c.upsert(&[entry("/a.slp", 5), entry("/b.slp", 7), entry("/c.slp", 5)])
            .unwrap();
        let mut five = c.paths_with_size(5);
        five.sort();
        assert_eq!(five, [PathBuf::from("/a.slp"), PathBuf::from("/c.slp")]);
        assert!(c.paths_with_size(6).is_empty());
        c.set_sha256(Path::new("/d.slp"), 5, 1, "ff").unwrap();
        assert_eq!(c.paths_with_sha256("ff"), [PathBuf::from("/d.slp")]);
        assert!(c.paths_with_sha256("ee").is_empty());
    }

    #[test]
    fn garbage_file_and_old_versions_are_rebuilt() {
        let t = tempfile::tempdir().unwrap();
        let path = t.path().join("index.sqlite3");
        std::fs::write(&path, b"this is not a database, just bytes...").unwrap();
        let mut c = Cache::open(&path).unwrap();
        c.upsert(&[entry("/a.slp", 1)]).unwrap();
        c.conn
            .pragma_update(None, "user_version", CACHE_VERSION + 1)
            .unwrap();
        drop(c);
        assert!(Cache::open(&path).unwrap().load_all().unwrap().is_empty());
    }
}
