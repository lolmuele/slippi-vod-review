//! The comm file playback Dolphin reads (`-i <file>`): which replay to show and from which frame.
//! Dolphin watches the file, so rewriting it while Dolphin runs makes it jump (R1: picked up
//! after ~0.05 s), but only when the file's modification time changed by a whole second: the
//! Launcher waits a second between writes for that reason, and so does the service.

use serde::Serialize;
use std::io;
use std::path::{Path, PathBuf};
use svr_core::Frame;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommFile {
    /// `"normal"`: play one replay. (`"queue"` plays a list; not used.)
    pub mode: String,
    pub replay: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_frame: Option<Frame>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_frame: Option<Frame>,
    /// `false` plays the replay as recorded (with the rollback the player saw when `true`).
    pub is_real_time_mode: bool,
    /// Dolphin only acts on a file whose command id it hasn't seen yet.
    pub command_id: String,
}

impl CommFile {
    pub fn normal(replay: &Path, start_frame: Option<Frame>, end_frame: Option<Frame>) -> Self {
        Self {
            mode: "normal".into(),
            replay: replay.to_path_buf(),
            start_frame,
            end_frame,
            is_real_time_mode: false,
            command_id: uuid::Uuid::new_v4().simple().to_string(),
        }
    }

    pub fn to_json(&self) -> String {
        // Serializing plain strings, paths and numbers can't fail, except for a path that isn't
        // UTF-8, which Dolphin couldn't read either; it then gets an empty replay path.
        serde_json::to_string(self).unwrap_or_else(|_| {
            serde_json::to_string(&CommFile {
                replay: PathBuf::new(),
                ..self.clone()
            })
            .unwrap_or_default()
        })
    }

    /// Write the file so Dolphin never reads half of it: to a temporary file next to it, then
    /// renamed over it.
    pub fn write(&self, path: &Path) -> io::Result<()> {
        write_atomic(path, self.to_json().as_bytes())
    }
}

/// Write a file so a reader never sees half of it.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, bytes)?;
    if std::fs::rename(&tmp, path).is_err() {
        // On Windows a file another program has open can't be replaced; write it in place.
        let _ = std::fs::remove_file(&tmp);
        std::fs::write(path, bytes)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_shape() {
        let c = CommFile::normal(Path::new("/r/game.slp"), Some(1000), None);
        let v: serde_json::Value = serde_json::from_str(&c.to_json()).unwrap();
        assert_eq!(v["mode"], "normal");
        assert_eq!(v["replay"], "/r/game.slp");
        assert_eq!(v["startFrame"], 1000);
        assert!(v.get("endFrame").is_none());
        assert_eq!(v["isRealTimeMode"], false);
        assert_eq!(v["commandId"].as_str().unwrap().len(), 32);
        let other = CommFile::normal(Path::new("/r/game.slp"), Some(1000), None);
        assert_ne!(c.command_id, other.command_id);
    }

    #[test]
    fn writes_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("comm.json");
        let c = CommFile::normal(Path::new("a.slp"), Some(-123), Some(600));
        c.write(&path).unwrap();
        let c2 = CommFile::normal(Path::new("b.slp"), Some(5), Some(6));
        c2.write(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("b.slp") && text.contains(&c2.command_id));
        assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }
}
