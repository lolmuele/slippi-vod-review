//! Session files (plan 4.1): `.svrsession`, JSON. The data model is [`SessionFile`] (in
//! [`crate::types`]); this module reads, migrates and writes it.
//!
//! Every file carries `schema_version`. Reading goes through [`migrate`], which brings an older
//! file up to [`SCHEMA_VERSION`] on a `serde_json::Value` before it is parsed, so later versions
//! can rename or reshape fields without breaking old sessions. A file from a newer version is
//! refused rather than half-read (and so never overwritten by accident).

pub use crate::types::SessionFile;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The schema this build writes.
pub const SCHEMA_VERSION: u32 = 1;

/// File extension of session files (without the dot).
pub const EXTENSION: &str = "svrsession";

/// Why a session file couldn't be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionError {
    /// The file couldn't be read at all.
    Io(String),
    /// Not JSON, or JSON that isn't a session.
    NotASession(String),
    /// Written by a newer version of the app.
    TooNew(u32),
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "can't read the file: {e}"),
            Self::NotASession(e) => write!(f, "not a session file ({e})"),
            Self::TooNew(v) => write!(
                f,
                "made by a newer version of the app (session format {v}; this version reads up to {SCHEMA_VERSION})"
            ),
        }
    }
}

impl std::error::Error for SessionError {}

/// Bring session JSON of any older schema version up to [`SCHEMA_VERSION`] and parse it.
/// Unknown fields are ignored and missing optional ones take their defaults.
pub fn migrate(mut value: serde_json::Value) -> Result<SessionFile, SessionError> {
    let obj = value
        .as_object_mut()
        .ok_or_else(|| SessionError::NotASession("not a JSON object".into()))?;
    let version = obj
        .get("schema_version")
        .ok_or_else(|| SessionError::NotASession("no schema_version".into()))?
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| SessionError::NotASession("schema_version is not a number".into()))?;
    if version > SCHEMA_VERSION {
        return Err(SessionError::TooNew(version));
    }
    if version == 0 {
        return Err(SessionError::NotASession("schema_version 0".into()));
    }
    // Future migrations go here, one block per version, each editing `obj` in place:
    // if version < 2 { /* rename or reshape fields */ }
    obj.insert("schema_version".into(), SCHEMA_VERSION.into());
    let mut file: SessionFile =
        serde_json::from_value(value).map_err(|e| SessionError::NotASession(e.to_string()))?;
    if file.active_tab.is_some_and(|i| i >= file.tabs.len()) {
        file.active_tab = None;
    }
    Ok(file)
}

/// Parse session JSON text (see [`migrate`]).
pub fn from_json(text: &[u8]) -> Result<SessionFile, SessionError> {
    let value: serde_json::Value =
        serde_json::from_slice(text).map_err(|e| SessionError::NotASession(e.to_string()))?;
    migrate(value)
}

/// The JSON written for a session (pretty-printed, so it diffs well and can be read by hand).
pub fn to_json(file: &SessionFile) -> Vec<u8> {
    // Serializing these plain structs can't fail (no maps with non-string keys, no custom
    // serializers); an empty object is still better than a panic.
    let mut out = serde_json::to_vec_pretty(file).unwrap_or_else(|_| b"{}".to_vec());
    out.push(b'\n');
    out
}

/// Read and migrate a session file.
pub fn read(path: &Path) -> Result<SessionFile, SessionError> {
    let bytes = std::fs::read(path).map_err(|e| SessionError::Io(e.to_string()))?;
    from_json(&bytes)
}

/// Write a session file atomically (see [`write_atomic`]).
pub fn write(path: &Path, file: &SessionFile) -> std::io::Result<()> {
    write_atomic(path, &to_json(file))
}

/// Write `bytes` to `path` so that a crash leaves either the old file or the new one, never a
/// half-written one: a temporary file in the same folder, flushed to disk, then renamed over
/// the old one. Creates the folder if needed.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    };
    std::fs::create_dir_all(&dir)?;
    let mut tmp_name = path.file_name().unwrap_or_default().to_os_string();
    tmp_name.push(format!(".tmp-{}", std::process::id()));
    let tmp = dir.join(tmp_name);
    let result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// `path` with the session extension added if it has another one (or none), as save
/// dialogs don't always add it.
pub fn with_extension(path: PathBuf) -> PathBuf {
    let has = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION));
    if has {
        path
    } else {
        let mut s = path.into_os_string();
        s.push(".");
        s.push(EXTENSION);
        PathBuf::from(s)
    }
}

/// A default session name from its file name ("lesson 3.svrsession" → "lesson 3").
pub fn name_from_path(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Session".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::tests::sample_tab;
    use serde_json::json;

    fn sample() -> SessionFile {
        SessionFile {
            schema_version: SCHEMA_VERSION,
            name: "lesson 1".into(),
            tabs: vec![sample_tab(), sample_tab()],
            active_tab: Some(1),
            created_at: "2026-12-08T10:00:00Z".into(),
            updated_at: "2026-12-08T11:00:00Z".into(),
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("svr-core-session-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn round_trips_through_a_file() {
        let dir = temp_dir("round-trip");
        let path = dir.join("sub").join("lesson.svrsession");
        let s = sample();
        write(&path, &s).unwrap();
        assert_eq!(read(&path).unwrap(), s);
        // Overwriting leaves no temporary file behind.
        let mut s2 = s.clone();
        s2.name = "lesson 2".into();
        write(&path, &s2).unwrap();
        assert_eq!(read(&path).unwrap(), s2);
        let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["lesson.svrsession"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_written_json_is_stable() {
        // The keys a v1 file has; renaming any of them needs a migration.
        let v = serde_json::to_value(sample()).unwrap();
        let mut keys: Vec<_> = v.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                "active_tab",
                "created_at",
                "name",
                "schema_version",
                "tabs",
                "updated_at"
            ]
        );
        let tab = &v["tabs"][0];
        assert_eq!(tab["custom_title"], json!(true));
        assert_eq!(tab["view"]["display"]["camera"], json!("follow"));
        assert_eq!(tab["replay"]["path"], json!("a/b.slp"));
        assert_eq!(tab["layers"][0]["visibility"]["kind"], json!("marker"));
    }

    #[test]
    fn a_minimal_v1_file_reads_with_defaults() {
        let v = json!({
            "schema_version": 1, "name": "n", "created_at": "", "updated_at": "",
            "tabs": [{"id": uuid::Uuid::nil(), "title": "t",
                      "replay": {"path": "x.slp", "sha256": "", "size": 0}}],
            "something_from_later": 5
        });
        let s = migrate(v).unwrap();
        assert_eq!(s.tabs.len(), 1);
        assert_eq!(s.active_tab, None);
        assert!(!s.tabs[0].custom_title);
        assert!(s.tabs[0].view.display.is_empty());
    }

    #[test]
    fn bad_files_say_why() {
        assert!(matches!(
            from_json(b"not json"),
            Err(SessionError::NotASession(_))
        ));
        assert!(matches!(from_json(b"[1, 2]"), Err(SessionError::NotASession(_))));
        assert!(matches!(
            from_json(br#"{"name": "settings?"}"#),
            Err(SessionError::NotASession(_))
        ));
        assert!(matches!(
            from_json(br#"{"schema_version": 1, "name": 3}"#),
            Err(SessionError::NotASession(_))
        ));
        assert_eq!(
            from_json(br#"{"schema_version": 99}"#),
            Err(SessionError::TooNew(99))
        );
        assert!(matches!(
            read(Path::new("/no/such/dir/x.svrsession")),
            Err(SessionError::Io(_))
        ));
        assert!(SessionError::TooNew(2).to_string().contains("newer version"));
    }

    #[test]
    fn an_active_tab_past_the_end_shows_the_library() {
        let mut v = serde_json::to_value(sample()).unwrap();
        v["active_tab"] = json!(7);
        assert_eq!(migrate(v).unwrap().active_tab, None);
    }

    #[test]
    fn extension_and_name() {
        assert_eq!(
            with_extension("a/lesson".into()),
            PathBuf::from("a/lesson.svrsession")
        );
        assert_eq!(
            with_extension("a/lesson.SVRSESSION".into()),
            PathBuf::from("a/lesson.SVRSESSION")
        );
        assert_eq!(
            with_extension("a/v1.2".into()),
            PathBuf::from("a/v1.2.svrsession")
        );
        assert_eq!(name_from_path(Path::new("x/lesson 3.svrsession")), "lesson 3");
        assert_eq!(name_from_path(Path::new("")), "Session");
    }
}
