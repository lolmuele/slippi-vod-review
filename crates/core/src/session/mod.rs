//! Session files (plan 4.1): `.svrsession`, JSON. The data model is [`SessionFile`] (in
//! [`crate::types`]); this module reads, migrates and writes it.
//!
//! Every file carries `schema_version`. Reading goes through [`migrate`], which brings an older
//! file up to [`SCHEMA_VERSION`] on a `serde_json::Value` before it is parsed, so later versions
//! can rename or reshape fields without breaking old sessions. A file from a newer version is
//! refused rather than half-read (and so never overwritten by accident).
//!
//! Replay paths (4.2): a replay in the session file's folder or under it is written relative to
//! it ([`portable`]), and resolved again after reading ([`resolve`]).

use crate::consts::FIRST_FRAME;
pub use crate::types::SessionFile;
use crate::types::{Frame, MarkerAction, NPoint, Shape, ViewerTabState, Visibility, VisibleUntil};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// The schema this build writes. 2 (11.2): views and layers can be `threeD`, which version 1 of the
/// app can't read; nothing in older files changes.
pub const SCHEMA_VERSION: u32 = 2;

/// File extension of session files (without the dot).
pub const EXTENSION: &str = "svrsession";

/// No replay is this long (12 hours).
/// The last frame a marker or layer can be on (12 h).
pub const MAX_FRAME: Frame = 60 * 60 * 60 * 12;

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
    let mut ids = HashSet::new();
    for tab in &mut file.tabs {
        // Two tabs with one id (a file put together by hand) would be taken for one another.
        if !ids.insert(tab.id) {
            tab.id = Uuid::new_v4();
            ids.insert(tab.id);
        }
        limit(tab);
    }
    Ok(file)
}

/// The farthest a drawing's points may be from the view's corner, in views, and the largest line width and
/// text size, in view heights. Far more than the tools make.
const MAX_COORD: f32 = 100.0;
const MAX_LENGTH: f32 = 0.5;

/// Bring numbers no session of ours has into range. The file may come from somebody else: text a million
/// pixels high ends the app when it is painted, and an infinite number (`1e300` read as `f32`) is written
/// back as `null`, which can't be read again.
fn limit(tab: &mut ViewerTabState) {
    fn number(v: &mut f32, min: f32, max: f32, otherwise: f32) {
        *v = if v.is_finite() {
            v.clamp(min, max)
        } else {
            otherwise
        };
    }
    fn point(p: &mut NPoint) {
        number(&mut p.x, -MAX_COORD, MAX_COORD, 0.0);
        number(&mut p.y, -MAX_COORD, MAX_COORD, 0.0);
    }
    let frame = |f: &mut Frame| *f = (*f).clamp(FIRST_FRAME, MAX_FRAME);

    number(&mut tab.view.speed, 0.0, 100.0, 1.0);
    frame(&mut tab.view.frame);
    for m in &mut tab.markers {
        frame(&mut m.frame);
        for a in &mut m.actions {
            if let MarkerAction::SetSpeed { speed } = a {
                number(speed, 0.0, 100.0, 1.0);
            }
        }
    }
    for layer in &mut tab.layers {
        match &mut layer.visibility {
            Visibility::Range { from, to } => {
                frame(from);
                frame(to);
            }
            Visibility::Marker {
                until: VisibleUntil::Frame { frame: f },
                ..
            } => frame(f),
            _ => {}
        }
        for shape in &mut layer.shapes {
            let stroke = match shape {
                Shape::Pen { points, stroke } => {
                    points.iter_mut().for_each(point);
                    stroke
                }
                Shape::Line {
                    from: a,
                    to: b,
                    stroke,
                }
                | Shape::Arrow {
                    from: a,
                    to: b,
                    stroke,
                }
                | Shape::Rect {
                    min: a,
                    max: b,
                    stroke,
                }
                | Shape::Ellipse {
                    min: a,
                    max: b,
                    stroke,
                } => {
                    point(a);
                    point(b);
                    stroke
                }
                Shape::Text { at, size, .. } => {
                    point(at);
                    number(size, 0.0, MAX_LENGTH, 0.04);
                    continue;
                }
            };
            number(&mut stroke.width, 0.0, MAX_LENGTH, 0.004);
        }
    }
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
    with_ending(path, EXTENSION)
}

/// `path` with `.extension` added unless it has it. (`Path::with_extension` would make "lesson 1.2"
/// "lesson 1.svrsession".)
pub fn with_ending(path: PathBuf, extension: &str) -> PathBuf {
    let has = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(extension));
    if has {
        path
    } else {
        let mut s = path.into_os_string();
        s.push(".");
        s.push(extension);
        PathBuf::from(s)
    }
}

/// The folder a session's relative replay paths are relative to: the one the file is in.
pub fn base_dir(session_path: &Path) -> PathBuf {
    match session_path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// How `replay` is written in a session file kept in `dir` (plan 4.2): relative, with `/`
/// between the parts on every platform, when the replay is in that folder or under it, so the
/// folder can be moved, or copied to another computer, with its replays. `None`: it isn't
/// (it's kept as it is).
pub fn portable_path(replay: &Path, dir: &Path) -> Option<PathBuf> {
    use std::path::Component;
    if !replay.is_absolute() {
        return None;
    }
    let rest = replay.strip_prefix(dir).ok()?;
    let mut parts = Vec::new();
    for c in rest.components() {
        match c {
            Component::Normal(s) => parts.push(s.to_str()?),
            _ => return None,
        }
    }
    (!parts.is_empty()).then(|| PathBuf::from(parts.join("/")))
}

/// Where a replay path read from a session file in `dir` points: relative paths (written by
/// [`portable_path`], or by hand with either separator) are relative to `dir`.
pub fn resolve_path(replay: &Path, dir: &Path) -> PathBuf {
    if replay.is_absolute() || replay.has_root() || replay.as_os_str().is_empty() {
        return replay.to_path_buf();
    }
    let Some(text) = replay.to_str() else {
        return dir.join(replay);
    };
    let mut out = dir.to_path_buf();
    for part in text.split(['/', '\\']).filter(|p| !p.is_empty() && *p != ".") {
        out.push(part);
    }
    out
}

/// The session as written to `session_path`: replays in its folder (or under it) by relative
/// path (see [`portable_path`]). This is also the hook for bundling replays with a session
/// (F.1): copy them under the session's folder and they are written relative to it.
pub fn portable(file: &SessionFile, session_path: &Path) -> SessionFile {
    let dir = base_dir(session_path);
    let mut out = file.clone();
    for tab in &mut out.tabs {
        if let Some(p) = portable_path(&tab.replay.path, &dir) {
            tab.replay.path = p;
        }
    }
    out
}

/// The session read from `session_path` with every replay path made usable: relative ones
/// resolved against the file's folder (see [`resolve_path`]).
pub fn resolve(file: &mut SessionFile, session_path: &Path) {
    let dir = base_dir(session_path);
    for tab in &mut file.tabs {
        tab.replay.path = resolve_path(&tab.replay.path, &dir);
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
    fn numbers_out_of_range_dont_make_a_session_unreadable() {
        let ours = sample();
        assert_eq!(
            from_json(&to_json(&ours)).unwrap(),
            ours,
            "nothing of ours changes"
        );

        let mut v = serde_json::to_value(&ours).unwrap();
        let tab = &mut v["tabs"][0];
        tab["view"]["speed"] = json!(1e300);
        tab["markers"][0]["frame"] = json!(i32::MIN);
        tab["markers"][0]["actions"][2]["speed"] = json!(-1e300);
        tab["layers"][0]["shapes"][0]["from"]["x"] = json!(1e300);
        tab["layers"][0]["shapes"][0]["stroke"]["width"] = json!(1e30);
        tab["layers"][0]["shapes"][1]["size"] = json!(1e9);
        let s = migrate(v).unwrap();
        assert_eq!(
            from_json(&to_json(&s)).unwrap(),
            s,
            "written, it can be read again"
        );
        assert_eq!(s.tabs[0].markers[0].frame, FIRST_FRAME);
        assert_eq!(s.tabs[0].view.speed, 1.0);
        assert!(matches!(&s.tabs[0].layers[0].shapes[1], Shape::Text { size, .. } if *size <= 0.5));
    }

    #[test]
    fn tabs_with_the_same_id_get_their_own() {
        let mut s = sample();
        s.tabs[1].id = s.tabs[0].id;
        let read = from_json(&to_json(&s)).unwrap();
        assert_eq!(read.tabs[0].id, s.tabs[0].id);
        assert_ne!(read.tabs[1].id, s.tabs[0].id);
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
        assert_eq!(
            with_ending("a/lesson 1.2".into(), "svrpack"),
            PathBuf::from("a/lesson 1.2.svrpack")
        );
        assert_eq!(name_from_path(Path::new("x/lesson 3.svrsession")), "lesson 3");
        assert_eq!(name_from_path(Path::new("")), "Session");
    }

    /// An absolute path on this platform.
    fn abs(parts: &[&str]) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push("svr-abs");
        for part in parts {
            p.push(part);
        }
        p
    }

    #[test]
    fn replays_under_the_session_folder_are_written_relative() {
        let dir = abs(&["lessons"]);
        assert_eq!(
            portable_path(&abs(&["lessons", "game.slp"]), &dir),
            Some(PathBuf::from("game.slp"))
        );
        // `/` on every platform, so the file reads the same on Linux and Windows.
        let deep = portable_path(&abs(&["lessons", "replays", "set 1", "g.slp"]), &dir).unwrap();
        assert_eq!(deep.to_str(), Some("replays/set 1/g.slp"));
        // Elsewhere: kept absolute.
        assert_eq!(portable_path(&abs(&["other", "g.slp"]), &dir), None);
        assert_eq!(portable_path(&abs(&["lessons2", "g.slp"]), &dir), None);
        assert_eq!(portable_path(&dir, &dir), None);
        assert_eq!(portable_path(Path::new("already/relative.slp"), &dir), None);
    }

    #[test]
    fn relative_paths_resolve_against_the_session_folder() {
        let dir = abs(&["moved", "lessons"]);
        assert_eq!(
            resolve_path(Path::new("replays/set 1/g.slp"), &dir),
            abs(&["moved", "lessons", "replays", "set 1", "g.slp"])
        );
        // Written by hand on Windows.
        assert_eq!(
            resolve_path(Path::new("replays\\g.slp"), &dir),
            abs(&["moved", "lessons", "replays", "g.slp"])
        );
        assert_eq!(
            resolve_path(Path::new("./g.slp"), &dir),
            abs(&["moved", "lessons", "g.slp"])
        );
        let elsewhere = abs(&["other", "g.slp"]);
        assert_eq!(resolve_path(&elsewhere, &dir), elsewhere);
        assert_eq!(base_dir(Path::new("x.svrsession")), PathBuf::from("."));
    }

    #[test]
    fn a_session_folder_can_be_moved_with_its_replays() {
        let mut s = sample();
        let old = abs(&["old", "lesson.svrsession"]);
        let outside = abs(&["library", "x.slp"]);
        s.tabs[0].replay.path = abs(&["old", "replays", "a.slp"]);
        s.tabs[1].replay.path = outside.clone();
        let written = portable(&s, &old);
        assert_eq!(written.tabs[0].replay.path, PathBuf::from("replays/a.slp"));
        assert_eq!(written.tabs[1].replay.path, outside);
        assert_eq!(
            s.tabs[0].replay.path,
            abs(&["old", "replays", "a.slp"]),
            "unchanged"
        );

        let mut read = from_json(&to_json(&written)).unwrap();
        resolve(&mut read, &abs(&["new", "lesson.svrsession"]));
        assert_eq!(read.tabs[0].replay.path, abs(&["new", "replays", "a.slp"]));
        assert_eq!(read.tabs[1].replay.path, outside);
    }
}
