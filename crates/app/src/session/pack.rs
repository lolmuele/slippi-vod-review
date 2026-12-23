//! Session packs (plan 10.1): a `.svrpack` is a zip with a session, its replays and, if wanted, their HQ
//! renders, to send to somebody who has none of them.
//!
//! ```text
//! session.svrsession        the session; its replays by their place in the pack
//! replays/<name>.slp
//! renders/<sha256>.mp4      by the replay's hash, as in the render cache, with its sidecar .json
//! ```
//!
//! A pack comes from somebody else, so nothing in it is believed: only entries with exactly these names are
//! unpacked ([`safe_name`]), what each may unpack to is limited, and a replay path in the session that isn't
//! in the pack is cut down to its file name. (A path as it stands could be any file of this computer, or on
//! Windows another computer's share, which would be asked with the user's login.)

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use svr_core::msg::RenderInfo;
use svr_core::session::{self, SessionFile};
use svr_core::types::ReplayRef;
use svr_dolphin::render::cache::RenderCache;
use svr_indexer::hash::{Hasher, sha256_hex};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// File extension of packs (without the dot).
pub const EXTENSION: &str = "svrpack";

const SESSION: &str = "session.svrsession";
const REPLAYS: &str = "replays/";
const RENDERS: &str = "renders/";

/// What one entry may unpack to. The longest games are some 20 MB; a session is text and strokes.
const MAX_SESSION: u64 = 64 << 20;
const MAX_REPLAY: u64 = 256 << 20;
const MAX_INFO: u64 = 1 << 20;
/// All replays of a pack together, and how many entries it may have.
const MAX_REPLAYS: u64 = 4 << 30;
const MAX_ENTRIES: usize = 4000;
/// The longest file name taken or given (bytes).
const MAX_NAME: usize = 120;

/// What was put in a pack.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Packed {
    pub replays: usize,
    pub videos: usize,
    /// Replays that aren't where the session says: not in the pack.
    pub missing: Vec<String>,
    /// The pack's size.
    pub bytes: u64,
}

/// An unpacked pack.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unpacked {
    /// The session file to open.
    pub session: PathBuf,
    /// It had been unpacked before: that copy was kept, with what the user changed in it.
    pub again: bool,
}

/// Whether `path` is named like a pack.
pub fn is_pack(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
}

/// `name` as a file name that means the same harmless thing on every system: no separators, no drive or stream (`:`),
/// not hidden, not a device of Windows (`CON`). A name that already is one comes back unchanged.
fn safe_name(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        let c = if c.is_alphanumeric() || " -_.,()[]+#'".contains(c) {
            c
        } else {
            '_'
        };
        if out.len() + c.len_utf8() > MAX_NAME {
            break;
        }
        out.push(c);
    }
    let out = out.trim_start_matches(['.', ' ']).trim_end_matches(['.', ' ']);
    let stem = out.split('.').next().unwrap_or_default().trim_end();
    let device = ["CON", "PRN", "AUX", "NUL"]
        .iter()
        .any(|d| stem.eq_ignore_ascii_case(d))
        || (stem.chars().count() == 4
            && stem
                .get(..3)
                .is_some_and(|s| s.eq_ignore_ascii_case("COM") || s.eq_ignore_ascii_case("LPT")));
    if out.is_empty() || device {
        format!("_{out}")
    } else {
        out.to_string()
    }
}

/// The last part of a path from any system.
fn last_part(path: &Path) -> String {
    let s = path.to_string_lossy();
    s.rsplit(['/', '\\']).next().unwrap_or_default().to_string()
}

/// A replay's name in the pack: its own, made safe, and unlike those in `taken` on every system.
fn replay_name(path: &Path, taken: &mut HashSet<String>) -> String {
    let name = last_part(path);
    let stem = match name.len().checked_sub(4).and_then(|i| name.split_at_checked(i)) {
        Some((s, ext)) if ext.eq_ignore_ascii_case(".slp") => s.to_string(),
        _ => name,
    };
    // (cut to where the ending and a number still fit)
    let short: String = stem.chars().take(MAX_NAME / 8).collect();
    let stem = safe_name(if stem.len() > MAX_NAME - 16 { &short } else { &stem });
    (1..)
        .map(|n| match n {
            1 => format!("{stem}.slp"),
            n => format!("{stem} ({n}).slp"),
        })
        .find(|n| taken.insert(n.to_lowercase()))
        .unwrap_or_default()
}

fn hidden_path(path: &Path) -> PathBuf {
    PathBuf::from(safe_name(&last_part(path)))
}

/// Write `file` with its replays to a pack at `to`; with `videos`, also the renders that cache has of them. The
/// pack appears at `to` once it is whole.
pub fn export(
    to: &Path,
    file: &SessionFile,
    videos: Option<&RenderCache>,
    hasher: &mut Hasher,
) -> io::Result<Packed> {
    let partial = to.with_extension(format!("{EXTENSION}.partial"));
    let done = write_pack(&partial, file, videos, hasher).and_then(|mut p| {
        p.bytes = std::fs::metadata(&partial)?.len();
        std::fs::rename(&partial, to)?;
        Ok(p)
    });
    if done.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    done
}

fn write_pack(
    to: &Path,
    file: &SessionFile,
    videos: Option<&RenderCache>,
    hasher: &mut Hasher,
) -> io::Result<Packed> {
    let small = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    // (videos don't get smaller; the import takes them only like this)
    let stored = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Stored)
        .large_file(true);
    let mut zip = ZipWriter::new(io::BufWriter::new(File::create(to)?));
    let mut out = Packed::default();
    let mut file = file.clone();
    let mut taken = HashSet::new();
    let mut names: HashMap<String, String> = HashMap::new();
    for tab in &mut file.tabs {
        let found = hasher.replay_ref(&tab.replay.path).ok();
        // (a changed file isn't the replay this tab is about)
        let same = |r: &ReplayRef| tab.replay.sha256.is_empty() || r.sha256 == tab.replay.sha256;
        let Some(found) = found.filter(same) else {
            out.missing.push(last_part(&tab.replay.path));
            tab.replay.path = hidden_path(&tab.replay.path);
            continue;
        };
        if !names.contains_key(&found.sha256) {
            let name = format!("{REPLAYS}{}", replay_name(&found.path, &mut taken));
            zip.start_file(&name, small)?;
            io::copy(&mut File::open(&found.path)?, &mut zip)?;
            out.replays += 1;
            if let Some((video, info)) = videos.and_then(|c| c.lookup(&found.sha256)) {
                zip.start_file(format!("{RENDERS}{}.mp4", found.sha256), stored)?;
                io::copy(&mut File::open(video)?, &mut zip)?;
                zip.start_file(format!("{RENDERS}{}.json", found.sha256), small)?;
                zip.write_all(&serde_json::to_vec(&info).map_err(io::Error::other)?)?;
                out.videos += 1;
            }
            names.insert(found.sha256.clone(), name);
        }
        let name = names.get(&found.sha256).cloned().unwrap_or_default();
        tab.replay = ReplayRef {
            path: name.into(),
            ..found
        };
    }
    zip.start_file(SESSION, small)?;
    zip.write_all(&session::to_json(&file))?;
    zip.finish()?
        .into_inner()
        .map_err(|e| e.into_error())?
        .sync_all()?;
    Ok(out)
}

/// What an entry of a pack is, by its name.
#[derive(Debug, PartialEq, Eq)]
enum Entry<'a> {
    Session,
    Replay(&'a str),
    Video(&'a str),
    Info(&'a str),
}

fn entry(name: &str) -> Option<Entry<'_>> {
    let hash = |s: &str| s.len() == 64 && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if name == SESSION {
        return Some(Entry::Session);
    }
    if let Some(n) = name.strip_prefix(REPLAYS) {
        return (n.ends_with(".slp") && safe_name(n) == n).then_some(Entry::Replay(n));
    }
    let n = name.strip_prefix(RENDERS)?;
    if let Some(h) = n.strip_suffix(".mp4") {
        return hash(h).then_some(Entry::Video(h));
    }
    let h = n.strip_suffix(".json")?;
    hash(h).then_some(Entry::Info(h))
}

fn damaged(why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("the pack is damaged ({why})"))
}

/// Read at most `max` bytes; more is an error.
fn read_limited(r: impl Read, max: u64) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    r.take(max + 1).read_to_end(&mut out)?;
    if out.len() as u64 > max {
        return Err(damaged("too big inside"));
    }
    Ok(out)
}

/// Write `r` to a new file at `to`, at most `max` bytes. Returns how many.
fn copy_limited(r: impl Read, to: &Path, max: u64) -> io::Result<u64> {
    let mut f = File::create_new(to)?;
    let n = io::copy(&mut r.take(max + 1), &mut f)?;
    if n > max {
        return Err(damaged("too big inside"));
    }
    Ok(n)
}

/// Unpack `pack` to a folder of its own in `into`, and its videos to `renders`. The same pack again gives the
/// folder it already has.
pub fn import(pack: &Path, into: &Path, renders: Option<&RenderCache>) -> io::Result<Unpacked> {
    let hash = sha256_hex(pack)?;
    let id = hash.get(..16).unwrap_or(&hash);
    let stem = pack.file_stem().unwrap_or_default().to_string_lossy();
    let stem: String = stem.chars().take(40).collect();
    let stem = safe_name(&stem);
    if let Some(session) = unpacked_before(into, id) {
        return Ok(Unpacked { session, again: true });
    }
    let partial = into.join(format!(".partial-{id}-{}", std::process::id()));
    if partial.exists() {
        std::fs::remove_dir_all(&partial)?;
    }
    let session = format!("{stem}.{}", session::EXTENSION);
    let folder = into.join(format!("{stem}-{id}"));
    let done = unpack(pack, &partial, &session, renders).and_then(|()| std::fs::rename(&partial, &folder));
    if let Err(e) = done {
        let _ = std::fs::remove_dir_all(&partial);
        return Err(e);
    }
    Ok(Unpacked {
        session: folder.join(session),
        again: false,
    })
}

/// The session of the pack with this id, if it was unpacked (under any name the pack had).
fn unpacked_before(into: &Path, id: &str) -> Option<PathBuf> {
    std::fs::read_dir(into).ok()?.flatten().find_map(|e| {
        let name = e.file_name().into_string().ok()?;
        let stem = name.strip_suffix(id)?.strip_suffix('-')?;
        let session = e.path().join(format!("{stem}.{}", session::EXTENSION));
        session.is_file().then_some(session)
    })
}

fn unpack(pack: &Path, to: &Path, session_name: &str, renders: Option<&RenderCache>) -> io::Result<()> {
    let mut zip = ZipArchive::new(io::BufReader::new(File::open(pack)?))
        .map_err(|_| damaged("not a pack, or only part of one"))?;
    if zip.len() > MAX_ENTRIES {
        return Err(damaged("too many files"));
    }
    std::fs::create_dir_all(to.join(REPLAYS))?;
    let mut file: Option<SessionFile> = None;
    let mut replays = HashSet::new();
    let mut lower = HashSet::new();
    let mut infos: HashMap<String, RenderInfo> = HashMap::new();
    let mut videos = Vec::new();
    let mut left = MAX_REPLAYS;
    for i in 0..zip.len() {
        let mut e = zip.by_index(i)?;
        let name = e.name().map(|n| n.into_owned()).unwrap_or_default();
        match entry(&name) {
            Some(Entry::Session) => {
                let json = read_limited(&mut e, MAX_SESSION)?;
                file = Some(session::from_json(&json).map_err(io::Error::other)?);
            }
            Some(Entry::Replay(n)) => {
                if !lower.insert(n.to_lowercase()) {
                    return Err(damaged("a replay is in it twice"));
                }
                left -= copy_limited(&mut e, &to.join(REPLAYS).join(n), left.min(MAX_REPLAY))?;
                replays.insert(name.clone());
            }
            Some(Entry::Info(h)) => {
                if let Ok(info) = serde_json::from_slice(&read_limited(&mut e, MAX_INFO)?) {
                    infos.insert(h.to_string(), info);
                }
            }
            // Stored, a video can't be bigger than the pack itself.
            Some(Entry::Video(h)) if e.compression() == CompressionMethod::Stored => {
                videos.push((i, h.to_string()));
            }
            _ => {} // a newer version's, or nothing of ours
        }
    }
    let mut file = file.ok_or_else(|| damaged("no session in it"))?;
    for tab in &mut file.tabs {
        if !tab.replay.path.to_str().is_some_and(|p| replays.contains(p)) {
            tab.replay.path = hidden_path(&tab.replay.path);
        }
    }
    session::write(&to.join(session_name), &file)?;

    let Some(cache) = renders else { return Ok(()) };
    let used: HashSet<&str> = file.tabs.iter().map(|t| t.replay.sha256.as_str()).collect();
    for (i, hash) in videos {
        let Some(info) = infos.get(&hash) else { continue };
        if !used.contains(hash.as_str()) || cache.lookup(&hash).is_some() {
            continue; // one's own render stays
        }
        std::fs::create_dir_all(&cache.dir)?;
        let part = cache.dir.join(format!("{hash}.{}.part", std::process::id()));
        let _ = std::fs::remove_file(&part);
        let e = zip.by_index(i)?;
        let max = e.compressed_size();
        let moved = copy_limited(e, &part, max).and_then(|_| {
            std::fs::rename(&part, cache.video(&hash))?;
            cache.store_info(&hash, info)
        });
        if let Err(e) = moved {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
