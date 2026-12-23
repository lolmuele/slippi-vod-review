//! Finding a session's replays again (plan 4.2), on the session worker's thread.
//!
//! A session refers to each replay by path, SHA-256 and size. When a session is opened, each
//! replay is checked: the file at the path with the same hash is the one. Otherwise the same
//! file is looked for next to the session file (a folder shared with its replays) and among
//! the indexed library's replays of the same size (and files known to have had that hash),
//! and relinked to the first one whose hash matches. Whatever isn't found is left for the user
//! to locate: picking one file also finds the others in its folder.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use svr_core::session::SessionFile;
use svr_core::types::ReplayRef;
use svr_indexer::hash::Hasher;
use uuid::Uuid;

/// A tab whose replay was found somewhere else.
#[derive(Clone, Debug, PartialEq)]
pub struct Relinked {
    pub tab: Uuid,
    /// What the session file said.
    pub from: ReplayRef,
    /// Where it is now.
    pub to: ReplayRef,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Nothing at the path.
    Missing,
    /// There is a file at the path, but it isn't the replay the session was saved with.
    Changed,
}

/// A tab whose replay wasn't found.
#[derive(Clone, Debug, PartialEq)]
pub struct Unfound {
    pub tab: Uuid,
    pub title: String,
    pub wanted: ReplayRef,
    pub trouble: Trouble,
    /// A file the user picked that isn't the same replay (they can still use it).
    pub offered: Option<ReplayRef>,
}

/// What checking a session's replays found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Check {
    pub relinked: Vec<Relinked>,
    pub unfound: Vec<Unfound>,
}

/// The file the user picked for a missing replay, and what else that found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Located {
    /// Tabs whose replay was found (the picked one, and others in its folder).
    pub found: Vec<(Uuid, ReplayRef)>,
    /// The picked file isn't the replay that tab was saved with.
    pub different: Option<(Uuid, ReplayRef)>,
    /// The picked file couldn't be read.
    pub error: Option<String>,
}

/// Check every replay of `file` and relink the moved ones (in `file` too). `near`: the session
/// file's folder (`None` for an autosave).
pub fn check(hasher: &mut Hasher, file: &mut SessionFile, near: Option<&Path>) -> Check {
    let mut out = Check::default();
    for tab in &mut file.tabs {
        let wanted = &tab.replay;
        let here = hasher.replay_ref(&wanted.path);
        if let Ok(r) = &here
            && (wanted.sha256.is_empty() || r.sha256 == wanted.sha256)
        {
            continue;
        }
        match find(hasher, wanted, near, &[]) {
            Some(to) => {
                let from = std::mem::replace(&mut tab.replay, to.clone());
                out.relinked.push(Relinked {
                    tab: tab.id,
                    from,
                    to,
                });
            }
            None => out.unfound.push(Unfound {
                tab: tab.id,
                title: tab.title.clone(),
                wanted: wanted.clone(),
                trouble: if here.is_ok() {
                    Trouble::Changed
                } else {
                    Trouble::Missing
                },
                offered: None,
            }),
        }
    }
    out
}

/// Look for the replays of `unfound` again (the library may have indexed more since), also
/// among `more` (replays the library just found).
pub fn search(hasher: &mut Hasher, unfound: Vec<Unfound>, near: Option<&Path>, more: &[PathBuf]) -> Check {
    let mut out = Check::default();
    for u in unfound {
        match find(hasher, &u.wanted, near, more) {
            Some(to) => out.relinked.push(Relinked {
                tab: u.tab,
                from: u.wanted,
                to,
            }),
            None => out.unfound.push(u),
        }
    }
    out
}

/// Where the replay `wanted` is now, if it can be found (never at its own path).
fn find(hasher: &mut Hasher, wanted: &ReplayRef, near: Option<&Path>, more: &[PathBuf]) -> Option<ReplayRef> {
    let name = wanted.path.file_name();
    let beside = near.zip(name).map(|(d, n)| d.join(n));
    if wanted.sha256.is_empty() {
        // Nothing to compare with: only the same name next to the session is taken.
        return beside
            .filter(|p| p.is_file())
            .and_then(|p| hasher.replay_ref(&p).ok());
    }
    let mut candidates: Vec<PathBuf> = beside.into_iter().collect();
    candidates.extend(more.iter().cloned());
    candidates.extend(hasher.candidates(wanted));
    first_match(hasher, wanted, candidates)
}

fn first_match(
    hasher: &mut Hasher,
    wanted: &ReplayRef,
    candidates: impl IntoIterator<Item = PathBuf>,
) -> Option<ReplayRef> {
    let mut seen = HashSet::new();
    candidates
        .into_iter()
        .filter(|p| *p != wanted.path && seen.insert(p.clone()))
        .find_map(|p| {
            hasher
                .replay_ref(&p)
                .ok()
                .filter(|r| r.size == wanted.size && r.sha256 == wanted.sha256)
        })
}

/// The user picked `picked` for the first of `missing`. It's taken if it's the same replay
/// (or the session didn't know the hash); the others are looked for in the same folder (by
/// name first, then any replay of the same size).
pub fn locate(hasher: &mut Hasher, picked: &Path, missing: &[(Uuid, ReplayRef)]) -> Located {
    let mut out = Located::default();
    let Some(((tab, wanted), others)) = missing.split_first() else {
        return out;
    };
    match hasher.replay_ref(picked) {
        Ok(r) if wanted.sha256.is_empty() || r.sha256 == wanted.sha256 => out.found.push((*tab, r)),
        Ok(r) => out.different = Some((*tab, r)),
        Err(e) => out.error = Some(format!("Couldn't read {}: {e}", picked.display())),
    }
    let Some(dir) = picked.parent() else { return out };
    let same_size = |size: u64| -> Vec<PathBuf> {
        std::fs::read_dir(dir)
            .map(|entries| {
                entries
                    .flatten()
                    .filter(|e| e.metadata().is_ok_and(|m| m.is_file() && m.len() == size))
                    .map(|e| e.path())
                    .collect()
            })
            .unwrap_or_default()
    };
    for (tab, wanted) in others {
        let by_name = wanted.path.file_name().map(|n| dir.join(n));
        let found = if wanted.sha256.is_empty() {
            by_name
                .filter(|p| p.is_file())
                .and_then(|p| hasher.replay_ref(&p).ok())
        } else {
            let mut candidates: Vec<PathBuf> = by_name.into_iter().collect();
            candidates.extend(same_size(wanted.size));
            first_match(hasher, wanted, candidates)
        };
        if let Some(r) = found {
            out.found.push((*tab, r));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use svr_core::session::SCHEMA_VERSION;
    use svr_core::types::{LibraryEntry, ViewState, ViewerTabState};
    use svr_indexer::cache::Cache;

    /// A small "replay" (relinking only looks at bytes, not at what's in them).
    fn write(path: &Path, bytes: &[u8]) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn tab(r: ReplayRef) -> ViewerTabState {
        ViewerTabState {
            id: Uuid::new_v4(),
            title: "t".into(),
            custom_title: false,
            replay: r,
            markers: Vec::new(),
            layers: Vec::new(),
            reviews: Vec::new(),
            view: ViewState::default(),
        }
    }

    fn session(tabs: Vec<ViewerTabState>) -> SessionFile {
        SessionFile {
            schema_version: SCHEMA_VERSION,
            name: "s".into(),
            tabs,
            active_tab: None,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    /// Tell the library cache about `paths`, as the indexer does.
    fn index(db: &Path, paths: &[&Path]) {
        let mut c = Cache::open(db).unwrap();
        let entries: Vec<_> = paths
            .iter()
            .map(|p| LibraryEntry {
                path: p.to_path_buf(),
                size: std::fs::metadata(p).unwrap().len(),
                mtime_ms: 0,
                replay: Err("test".into()),
            })
            .collect();
        c.upsert(&entries).unwrap();
    }

    #[test]
    fn a_replay_moved_to_another_indexed_folder_is_relinked() {
        let t = tempfile::tempdir().unwrap();
        let db = t.path().join("cache.sqlite3");
        let old = t.path().join("old/game.slp");
        let other = t.path().join("old/other.slp");
        write(&old, b"the replay");
        write(&other, b"another replay");
        let mut h = Hasher::new(Some(&db));
        let wanted = h.replay_ref(&old).unwrap();
        let stays = h.replay_ref(&other).unwrap();
        let mut file = session(vec![tab(wanted.clone()), tab(stays.clone())]);
        assert_eq!(check(&mut h, &mut file.clone(), None), Check::default());

        // Moved (and renamed) into another library folder, next to a same-size decoy.
        let new = t.path().join("library/2026/renamed.slp");
        let decoy = t.path().join("library/2026/decoy.slp");
        std::fs::create_dir_all(new.parent().unwrap()).unwrap();
        std::fs::rename(&old, &new).unwrap();
        write(&decoy, b"not replay");
        index(&db, &[&decoy, &new]);

        let mut h = Hasher::new(Some(&db));
        let c = check(&mut h, &mut file, None);
        assert!(c.unfound.is_empty());
        assert_eq!(c.relinked.len(), 1);
        assert_eq!(
            (c.relinked[0].tab, &c.relinked[0].from),
            (file.tabs[0].id, &wanted)
        );
        assert_eq!(c.relinked[0].to.path, new);
        assert_eq!(file.tabs[0].replay.path, new);
        assert_eq!(file.tabs[0].replay.sha256, wanted.sha256);
        assert_eq!(file.tabs[1].replay, stays);
    }

    #[test]
    fn replays_next_to_the_session_are_found_without_the_library() {
        let t = tempfile::tempdir().unwrap();
        let old = t.path().join("teacher/game.slp");
        write(&old, b"the replay");
        let mut h = Hasher::new(None);
        let wanted = h.replay_ref(&old).unwrap();
        let unhashed = ReplayRef {
            path: t.path().join("teacher/hand-written.slp"),
            sha256: String::new(),
            size: 0,
        };
        std::fs::remove_file(&old).unwrap();
        let student = t.path().join("student");
        write(&student.join("game.slp"), b"the replay");
        write(&student.join("hand-written.slp"), b"x");
        let mut file = session(vec![tab(wanted), tab(unhashed)]);
        let c = check(&mut h, &mut file, Some(&student));
        assert_eq!(c.relinked.len(), 2);
        assert_eq!(file.tabs[0].replay.path, student.join("game.slp"));
        assert_eq!(file.tabs[1].replay.path, student.join("hand-written.slp"));
    }

    #[test]
    fn what_isnt_found_says_why() {
        let t = tempfile::tempdir().unwrap();
        let changed = t.path().join("changed.slp");
        write(&changed, b"before");
        let mut h = Hasher::new(None);
        let was = h.replay_ref(&changed).unwrap();
        write(&changed, b"after!"); // same size, other contents
        let gone = ReplayRef {
            path: t.path().join("gone.slp"),
            sha256: "ab".repeat(32),
            size: 6,
        };
        let mut file = session(vec![tab(was.clone()), tab(gone.clone())]);
        let before = file.clone();
        let mut h = Hasher::new(None);
        let c = check(&mut h, &mut file, Some(t.path()));
        assert!(c.relinked.is_empty());
        let why: Vec<_> = c.unfound.iter().map(|u| (u.tab, u.trouble)).collect();
        assert_eq!(
            why,
            [
                (before.tabs[0].id, Trouble::Changed),
                (before.tabs[1].id, Trouble::Missing)
            ]
        );
        assert_eq!(c.unfound[1].wanted, gone);
        assert_eq!(file, before, "nothing changed");

        // Searching again: `changed.slp` still isn't the replay; one saved as being elsewhere
        // is found once a file with its contents is next to the session.
        write(&t.path().join("gone.slp"), b"before");
        let still_changed = c.unfound[0].clone();
        let mut elsewhere = still_changed.clone();
        elsewhere.wanted.path = t.path().join("elsewhere/gone.slp");
        let c2 = search(
            &mut h,
            vec![still_changed.clone(), elsewhere],
            Some(t.path()),
            &[],
        );
        assert_eq!(c2.unfound.len(), 1);
        assert_eq!(c2.relinked.len(), 1);
        assert_eq!(c2.relinked[0].to.path, t.path().join("gone.slp"));
        // Or among replays the library just found.
        let found = t.path().join("library/new.slp");
        write(&found, b"before");
        let c3 = search(&mut h, vec![still_changed], None, std::slice::from_ref(&found));
        assert_eq!(c3.relinked.len(), 1);
        assert_eq!(c3.relinked[0].to.path, found);
    }

    #[test]
    fn locating_one_replay_finds_the_others_in_its_folder() {
        let t = tempfile::tempdir().unwrap();
        let mut h = Hasher::new(None);
        let mut refs = Vec::new();
        for (name, bytes) in [
            ("a.slp", &b"game a"[..]),
            ("b.slp", b"game b"),
            ("c.slp", b"game c"),
        ] {
            let p = t.path().join("old").join(name);
            write(&p, bytes);
            refs.push((Uuid::new_v4(), h.replay_ref(&p).unwrap()));
        }
        std::fs::remove_dir_all(t.path().join("old")).unwrap();
        let new = t.path().join("new");
        write(&new.join("a.slp"), b"game a");
        write(&new.join("b renamed.slp"), b"game b");
        write(&new.join("c.slp"), b"game C"); // same name, not the same replay

        let l = locate(&mut h, &new.join("a.slp"), &refs);
        assert_eq!(l.error, None);
        assert_eq!(l.different, None);
        let found: Vec<_> = l.found.iter().map(|(id, r)| (*id, r.path.clone())).collect();
        assert_eq!(
            found,
            [
                (refs[0].0, new.join("a.slp")),
                (refs[1].0, new.join("b renamed.slp"))
            ]
        );

        // Picking a different replay is reported, not taken.
        let l = locate(&mut h, &new.join("c.slp"), &refs[2..]);
        assert!(l.found.is_empty());
        assert_eq!(
            l.different.map(|(id, r)| (id, r.path)),
            Some((refs[2].0, new.join("c.slp")))
        );
        let l = locate(&mut h, &new.join("nope.slp"), &refs[2..]);
        assert!(l.error.is_some());
    }
}
