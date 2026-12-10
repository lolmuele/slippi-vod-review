//! The render cache: `<dir>/<replay sha256>.mp4` with its sidecar `<sha256>.json`
//! ([`RenderInfo`]), keyed by the replay's content so a moved or renamed replay keeps its video.
//! Dumps in progress live in `<dir>/work/`.

use sha2::{Digest, Sha256};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use svr_core::msg::{RenderCacheUsage, RenderInfo};

/// The SHA-256 of a file, as lowercase hex.
pub fn sha256_hex(path: &Path) -> io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

#[derive(Clone, Debug)]
pub struct RenderCache {
    pub dir: PathBuf,
}

impl RenderCache {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    pub fn video(&self, hash: &str) -> PathBuf {
        self.dir.join(format!("{hash}.mp4"))
    }

    pub fn info_path(&self, hash: &str) -> PathBuf {
        self.dir.join(format!("{hash}.json"))
    }

    /// A folder for one job's dump.
    pub fn work_dir(&self, hash: &str) -> PathBuf {
        self.dir.join("work").join(hash)
    }

    /// The finished render of the replay with this hash, if there is one.
    pub fn lookup(&self, hash: &str) -> Option<(PathBuf, RenderInfo)> {
        let video = self.video(hash);
        if !video.is_file() {
            return None;
        }
        let text = std::fs::read_to_string(self.info_path(hash)).ok()?;
        let info = serde_json::from_str(&text).ok()?;
        Some((video, info))
    }

    /// Write the sidecar, then nothing else is needed for [`Self::lookup`] (the video is moved
    /// into place before).
    pub fn store_info(&self, hash: &str, info: &RenderInfo) -> io::Result<()> {
        let text = serde_json::to_string_pretty(info).map_err(io::Error::other)?;
        crate::comm::write_atomic(&self.info_path(hash), text.as_bytes())
    }

    /// The finished videos and the space the cache takes (work folders included).
    pub fn usage(&self) -> RenderCacheUsage {
        let mut u = RenderCacheUsage::default();
        let mut dirs = vec![self.dir.clone()];
        while let Some(dir) = dirs.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for e in entries.flatten() {
                let Ok(meta) = e.metadata() else { continue };
                if meta.is_dir() {
                    dirs.push(e.path());
                    continue;
                }
                u.bytes += meta.len();
                if dir == self.dir && e.path().extension().is_some_and(|x| x == "mp4") {
                    u.videos += 1;
                }
            }
        }
        u
    }

    /// Delete the finished videos and their sidecars, and the work folders unless `keep_work`
    /// (a render is running).
    pub fn clear(&self, keep_work: bool) -> io::Result<()> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return Ok(());
        };
        for e in entries.flatten() {
            let path = e.path();
            if path.is_file() {
                std::fs::remove_file(&path)?;
            }
        }
        let work = self.dir.join("work");
        if !keep_work && work.exists() {
            std::fs::remove_dir_all(work)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_lookup_usage_and_clear() {
        let dir = tempfile::tempdir().unwrap();
        let replay = dir.path().join("a.slp");
        std::fs::write(&replay, b"abc").unwrap();
        let hash = sha256_hex(&replay).unwrap();
        assert_eq!(
            hash,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        let cache = RenderCache::new(dir.path().join("renders"));
        assert!(cache.lookup(&hash).is_none());
        assert_eq!(cache.usage(), RenderCacheUsage::default(), "no folder yet");
        std::fs::create_dir_all(cache.work_dir(&hash)).unwrap();
        std::fs::write(cache.work_dir(&hash).join("d.avi"), [0u8; 100]).unwrap();
        std::fs::create_dir_all(cache.work_dir("other")).unwrap();
        std::fs::write(cache.video(&hash), [0u8; 1000]).unwrap();
        assert!(cache.lookup(&hash).is_none(), "no sidecar yet");
        let info = RenderInfo {
            start_frame: -123,
            frame_count: 244,
            fps: 60,
            verified: true,
            padded_head: 2,
            padded_tail: 3,
        };
        cache.store_info(&hash, &info).unwrap();
        let (video, found) = cache.lookup(&hash).unwrap();
        assert_eq!((video, found), (cache.video(&hash), info));
        let sidecar = std::fs::read_to_string(cache.info_path(&hash)).unwrap();
        assert!(sidecar.contains("\"startFrame\": -123"), "{sidecar}");
        assert!(sidecar.contains("\"paddedTail\": 3"), "{sidecar}");

        let u = cache.usage();
        assert_eq!(u.videos, 1);
        assert!(u.bytes > 1100, "{u:?}");

        cache.clear(true).unwrap();
        assert!(cache.lookup(&hash).is_none());
        assert!(
            cache.work_dir(&hash).join("d.avi").is_file(),
            "a running job's dump stays"
        );
        assert_eq!(cache.usage().videos, 0);
        cache.clear(false).unwrap();
        assert_eq!(cache.usage(), RenderCacheUsage::default());
    }
}
