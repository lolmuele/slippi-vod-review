//! Finding replay files in the configured folders. Used by the folder check in the settings UI
//! (1.1) and by the indexer's scan (1.2), so both always agree on what's a replay.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use svr_core::settings::{ReplayDir, ReplayDirStatus};

/// `*.slp`, any case (`Game.SLP` copied from a FAT-formatted drive counts too).
pub fn is_replay_file(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("slp"))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WalkReport {
    /// Subfolders that couldn't be listed (permissions, vanished mid-walk) and were skipped.
    pub unreadable_subdirs: u32,
}

/// Call `on_replay` for every replay file in `root` (and its subfolders if `recursive`).
///
/// Errors only when `root` itself can't be listed. Symlinked folders are followed, each real
/// folder at most once, so links pointing back up the tree can't loop.
pub fn walk_replays(
    root: &Path,
    recursive: bool,
    mut on_replay: impl FnMut(&Path),
) -> io::Result<WalkReport> {
    let mut report = WalkReport::default();
    let mut visited = HashSet::<PathBuf>::new();
    let mut stack = vec![root.to_path_buf()];
    let mut is_root = true;
    while let Some(dir) = stack.pop() {
        if recursive
            && let Ok(real) = std::fs::canonicalize(&dir)
            && !visited.insert(real)
        {
            continue;
        }
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if is_root => return Err(e),
            Err(_) => {
                report.unreadable_subdirs += 1;
                continue;
            }
        };
        is_root = false;
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(mut file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                // Follow the link; a dangling one is skipped.
                match std::fs::metadata(&path) {
                    Ok(m) => file_type = m.file_type(),
                    Err(_) => continue,
                }
            }
            if file_type.is_dir() {
                if recursive {
                    stack.push(path);
                }
            } else if file_type.is_file() && is_replay_file(&path) {
                on_replay(&path);
            }
        }
    }
    Ok(report)
}

/// Count the replays in a configured folder and say what state it's in.
pub fn check_replay_dir(dir: &ReplayDir) -> ReplayDirStatus {
    match std::fs::metadata(&dir.path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return ReplayDirStatus::Missing,
        Err(e) => return ReplayDirStatus::Unreadable(e.to_string()),
        Ok(m) if !m.is_dir() => return ReplayDirStatus::NotAFolder,
        Ok(_) => {}
    }
    let mut replays = 0u64;
    match walk_replays(&dir.path, dir.recursive, |_| replays += 1) {
        Ok(report) => ReplayDirStatus::Ok {
            replays,
            unreadable_subdirs: report.unreadable_subdirs,
        },
        Err(e) => ReplayDirStatus::Unreadable(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn touch(p: &Path) {
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(p, b"").unwrap();
    }

    fn found(root: &Path, recursive: bool) -> Vec<String> {
        let mut v = Vec::new();
        walk_replays(root, recursive, |p| {
            v.push(p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
        })
        .unwrap();
        v.sort();
        v
    }

    #[test]
    fn finds_replays_by_extension() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        touch(&r.join("a.slp"));
        touch(&r.join("B.SLP"));
        touch(&r.join("notes.txt"));
        touch(&r.join("slp")); // no extension
        touch(&r.join("2026-11/c.slp"));
        touch(&r.join("2026-11/deep/d.slp"));
        fs::create_dir_all(r.join("folder.slp")).unwrap(); // a folder named like a replay
        assert_eq!(found(r, false), ["B.SLP", "a.slp"]);
        assert_eq!(
            found(r, true),
            ["2026-11/c.slp", "2026-11/deep/d.slp", "B.SLP", "a.slp"]
        );
    }

    #[test]
    fn check_reports_counts_and_states() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path().to_path_buf();
        touch(&r.join("a.slp"));
        touch(&r.join("sub/b.slp"));
        let dir = |path: PathBuf, recursive| ReplayDir { path, recursive };
        assert_eq!(
            check_replay_dir(&dir(r.clone(), true)),
            ReplayDirStatus::Ok {
                replays: 2,
                unreadable_subdirs: 0
            }
        );
        assert_eq!(
            check_replay_dir(&dir(r.clone(), false)),
            ReplayDirStatus::Ok {
                replays: 1,
                unreadable_subdirs: 0
            }
        );
        assert_eq!(
            check_replay_dir(&dir(r.join("gone"), true)),
            ReplayDirStatus::Missing
        );
        assert_eq!(
            check_replay_dir(&dir(r.join("a.slp"), true)),
            ReplayDirStatus::NotAFolder
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlink_loops_terminate_and_links_are_followed() {
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        touch(&r.join("sub/a.slp"));
        std::os::unix::fs::symlink(r, r.join("sub/loop")).unwrap();
        let other = tempfile::tempdir().unwrap();
        touch(&other.path().join("linked.slp"));
        std::os::unix::fs::symlink(other.path(), r.join("elsewhere")).unwrap();
        std::os::unix::fs::symlink(r.join("nowhere"), r.join("dangling.slp")).unwrap();
        assert_eq!(found(r, true), ["elsewhere/linked.slp", "sub/a.slp"]);
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_subfolders_are_counted_not_fatal() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let r = t.path();
        touch(&r.join("a.slp"));
        touch(&r.join("locked/b.slp"));
        fs::set_permissions(r.join("locked"), fs::Permissions::from_mode(0o000)).unwrap();
        // Root ignores permissions; skip the check there.
        let readable = fs::read_dir(r.join("locked")).is_ok();
        let status = check_replay_dir(&ReplayDir {
            path: r.to_path_buf(),
            recursive: true,
        });
        fs::set_permissions(r.join("locked"), fs::Permissions::from_mode(0o755)).unwrap();
        if !readable {
            assert_eq!(
                status,
                ReplayDirStatus::Ok {
                    replays: 1,
                    unreadable_subdirs: 1
                }
            );
        }
    }
}
