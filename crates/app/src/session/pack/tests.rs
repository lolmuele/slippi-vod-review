use super::*;
use std::io::Cursor;
use svr_core::types::{ViewState, ViewerTabState};
use uuid::Uuid;

fn tab(path: impl Into<PathBuf>) -> ViewerTabState {
    ViewerTabState {
        id: Uuid::new_v4(),
        title: "t".into(),
        custom_title: false,
        replay: ReplayRef {
            path: path.into(),
            sha256: String::new(),
            size: 0,
        },
        markers: Vec::new(),
        layers: Vec::new(),
        reviews: Vec::new(),
        view: ViewState::default(),
    }
}

fn file(tabs: Vec<ViewerTabState>) -> SessionFile {
    SessionFile {
        schema_version: session::SCHEMA_VERSION,
        name: "lesson".into(),
        tabs,
        active_tab: None,
        created_at: "2026-12-23T10:00:00Z".into(),
        updated_at: "2026-12-23T10:00:00Z".into(),
    }
}

fn put(path: &Path, bytes: &[u8]) -> PathBuf {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
    path.to_path_buf()
}

/// A pack made by hand, as somebody with bad intentions would.
fn by_hand(to: &Path, entries: &[(&str, &[u8])]) {
    let mut z = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        z.start_file(*name, SimpleFileOptions::default()).unwrap();
        z.write_all(bytes).unwrap();
    }
    put(to, &z.finish().unwrap().into_inner());
}

fn opened(session: &Path) -> SessionFile {
    let mut f = session::read(session).unwrap();
    session::resolve(&mut f, session);
    f
}

fn files_under(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            if e.path().is_dir() {
                dirs.push(e.path());
            } else {
                let p = e
                    .path()
                    .strip_prefix(dir)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/");
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

#[test]
fn replays_travel_with_the_session() {
    let t = tempfile::tempdir().unwrap();
    let a = put(&t.path().join("coach/one/Game.slp"), b"first");
    let b = put(&t.path().join("coach/two/game.SLP"), b"second");
    let mut s = file(vec![
        tab(&a),
        tab(&b),
        tab(&a),
        tab(t.path().join("coach/private/gone.slp")),
    ]);
    s.tabs[1].title = "the second".into();
    let pack = t.path().join("Lesson 1.svrpack");
    let p = export(&pack, &s, None, &mut Hasher::new(None)).unwrap();
    assert_eq!((p.replays, p.videos), (2, 0), "the same replay once");
    assert_eq!(p.missing, ["gone.slp"]);
    assert_eq!(p.bytes, std::fs::metadata(&pack).unwrap().len());
    let mut zip = ZipArchive::new(File::open(&pack).unwrap()).unwrap();
    let mut json = String::new();
    zip.by_name(SESSION).unwrap().read_to_string(&mut json).unwrap();
    assert!(!json.contains("coach") && !json.contains("private"), "{json}");

    std::fs::remove_dir_all(t.path().join("coach")).unwrap();
    let u = import(&pack, &t.path().join("student"), None).unwrap();
    assert!(!u.again);
    assert_eq!(u.session.file_name().unwrap(), "Lesson 1.svrsession");
    let f = opened(&u.session);
    let bytes = |i: usize| std::fs::read(&f.tabs[i].replay.path).unwrap();
    assert_eq!(
        (bytes(0), bytes(1), bytes(2)),
        (b"first".into(), b"second".into(), b"first".into())
    );
    assert_eq!(f.tabs[1].title, "the second");
    assert!(!f.tabs[3].replay.path.exists());
    // No leftovers of either.
    assert_eq!(files_under(t.path()).len(), 1 + 1 + 2);
}

#[test]
fn the_same_pack_again_keeps_what_was_changed() {
    let t = tempfile::tempdir().unwrap();
    let a = put(&t.path().join("a.slp"), b"first");
    let pack = t.path().join("lesson.svrpack");
    export(&pack, &file(vec![tab(a)]), None, &mut Hasher::new(None)).unwrap();
    let into = t.path().join("packs");
    let first = import(&pack, &into, None).unwrap();
    let mut changed = session::read(&first.session).unwrap();
    changed.tabs[0].title = "my note".into();
    session::write(&first.session, &changed).unwrap();
    let renamed = t.path().join("lesson (1).svrpack");
    std::fs::rename(&pack, &renamed).unwrap();
    let again = import(&renamed, &into, None).unwrap();
    assert!(again.again);
    assert_eq!(again.session, first.session);
    assert_eq!(session::read(&again.session).unwrap().tabs[0].title, "my note");
}

#[test]
fn renders_go_to_the_cache_and_never_over_ones_own() {
    let t = tempfile::tempdir().unwrap();
    let a = put(&t.path().join("a.slp"), b"first");
    let hash = sha256_hex(&a).unwrap();
    let cache = |n: &str, video: &[u8]| {
        let c = RenderCache::new(t.path().join(n));
        put(&c.video(&hash), video);
        let info = RenderInfo {
            start_frame: -123,
            frame_count: 9,
            fps: 60,
            verified: true,
            padded_head: 0,
            padded_tail: 0,
        };
        c.store_info(&hash, &info).unwrap();
        c
    };
    let coach = cache("coach", b"video");
    let pack = t.path().join("lesson.svrpack");
    let s = file(vec![tab(&a)]);
    let p = export(&pack, &s, Some(&coach), &mut Hasher::new(None)).unwrap();
    assert_eq!(p.videos, 1);

    let student = RenderCache::new(t.path().join("student"));
    import(&pack, &t.path().join("p1"), Some(&student)).unwrap();
    let (video, info) = student.lookup(&hash).unwrap();
    assert_eq!(std::fs::read(video).unwrap(), b"video");
    assert_eq!(info.frame_count, 9);
    assert_eq!(files_under(&student.dir).len(), 2);

    let own = cache("own", b"own video");
    import(&pack, &t.path().join("p2"), Some(&own)).unwrap();
    assert_eq!(std::fs::read(own.video(&hash)).unwrap(), b"own video");

    // Not asked for: not in it.
    let p = export(&pack, &s, None, &mut Hasher::new(None)).unwrap();
    assert_eq!(p.videos, 0);
}

#[test]
fn nothing_leaves_the_packs_folder() {
    let t = tempfile::tempdir().unwrap();
    let secret = put(&t.path().join("secret.slp"), b"mine");
    let mut s = file(vec![
        tab(&secret),
        tab("//server/share/x.slp"),
        tab(r"\\server\share\y.slp"),
        tab("replays/../../../secret.slp"),
        tab("replays/ok.slp"),
    ]);
    s.name = "../../name".into();
    let json = session::to_json(&s);
    let pack = t.path().join("evil.svrpack");
    let h = "a".repeat(64);
    by_hand(
        &pack,
        &[
            (SESSION, &json),
            ("replays/ok.slp", b"ok"),
            ("../up.slp", b"x"),
            ("replays/../../up2.slp", b"x"),
            ("/abs.slp", b"x"),
            (r"replays/..\up3.slp", b"x"),
            ("replays/sub/x.slp", b"x"),
            ("replays/C:x.slp", b"x"),
            ("replays/nul.slp", b"x"),
            ("replays/run.exe", b"x"),
            ("renders/../x.mp4", b"x"),
            (&format!("renders/{h}.mp4"), b"no tab has this one"),
            (&format!("renders/{h}.json"), b"{}"),
        ],
    );
    let cache = RenderCache::new(t.path().join("cache"));
    let u = import(&pack, &t.path().join("deep/packs"), Some(&cache)).unwrap();
    let all = files_under(t.path());
    assert_eq!(all.len(), 4, "{all:?}");
    let folder = u.session.parent().unwrap();
    assert_eq!(files_under(folder), ["evil.svrsession", "replays/ok.slp"]);
    for (i, tab) in opened(&u.session).tabs.iter().enumerate() {
        assert!(tab.replay.path.starts_with(folder), "{:?}", tab.replay.path);
        assert!(!tab.replay.path.to_string_lossy().contains(".."));
        assert_eq!(tab.replay.path.exists(), i == 4);
    }
}

#[test]
fn damaged_packs_say_so_and_leave_nothing() {
    let t = tempfile::tempdir().unwrap();
    let into = t.path().join("packs");
    let fails = |name: &str| {
        let e = import(&t.path().join(name), &into, None).unwrap_err().to_string();
        let left = if into.exists() {
            files_under(&into)
        } else {
            Vec::new()
        };
        assert!(left.is_empty(), "{left:?}");
        assert!(!into.exists() || std::fs::read_dir(&into).unwrap().next().is_none());
        e
    };
    put(&t.path().join("text.svrpack"), b"hello");
    assert!(fails("text.svrpack").contains("damaged"));
    by_hand(&t.path().join("none.svrpack"), &[("replays/a.slp", b"x")]);
    assert!(fails("none.svrpack").contains("no session"));
    by_hand(&t.path().join("json.svrpack"), &[(SESSION, b"{")]);
    assert!(fails("json.svrpack").contains("not a session"));
    by_hand(
        &t.path().join("twice.svrpack"),
        &[("replays/a.slp", b"x"), ("replays/A.slp", b"x"), (SESSION, b"{}")],
    );
    assert!(fails("twice.svrpack").contains("twice"));
    fails("not there.svrpack");

    // Cut off, as a broken download is; and with a byte changed.
    let a = put(
        &t.path().join("a.slp"),
        &(0..60_000u32).flat_map(u32::to_le_bytes).collect::<Vec<_>>(),
    );
    let whole = t.path().join("whole.svrpack");
    export(&whole, &file(vec![tab(a)]), None, &mut Hasher::new(None)).unwrap();
    let mut bytes = std::fs::read(&whole).unwrap();
    put(&t.path().join("cut.svrpack"), &bytes[..bytes.len() / 2]);
    assert!(fails("cut.svrpack").contains("damaged"));
    bytes[5000] ^= 0xff;
    put(&t.path().join("bit.svrpack"), &bytes);
    fails("bit.svrpack");
}

#[test]
fn what_an_entry_may_unpack_to_is_limited() {
    let t = tempfile::tempdir().unwrap();
    let zeros = [0u8; 1000];
    assert_eq!(read_limited(&zeros[..], 1000).unwrap().len(), 1000);
    assert!(read_limited(&zeros[..], 999).is_err());
    assert_eq!(copy_limited(&zeros[..], &t.path().join("a"), 1000).unwrap(), 1000);
    assert!(copy_limited(&zeros[..], &t.path().join("b"), 999).is_err());
    assert!(
        copy_limited(&zeros[..], &t.path().join("a"), 1000).is_err(),
        "never over a file"
    );
}

#[test]
fn a_failed_export_leaves_the_old_pack() {
    let t = tempfile::tempdir().unwrap();
    let to = t.path().join("no such folder/lesson.svrpack");
    assert!(export(&to, &file(Vec::new()), None, &mut Hasher::new(None)).is_err());
    assert!(files_under(t.path()).is_empty());
}

#[test]
fn names_are_safe_everywhere_and_stay_as_they_are_when_they_were() {
    let long = "x".repeat(500);
    let names = [
        "Game_20261221T221411.slp",
        "日本語.slp",
        "a/b.slp",
        "..",
        "",
        ".hidden",
        "CON",
        "con.slp",
        "Lpt1.slp",
        "a:b",
        "trailing. ",
        "tab\tnew\nline",
        long.as_str(),
        "é".repeat(200).as_str(),
    ]
    .map(str::to_string);
    for n in &names {
        let s = safe_name(n);
        assert_eq!(safe_name(&s), s, "{n:?}");
        assert!(!s.is_empty() && s.len() <= MAX_NAME + 1, "{n:?}");
        assert!(
            !s.contains(['/', '\\', ':', '\n']) && !s.starts_with('.'),
            "{s:?}"
        );
        let mut taken = HashSet::new();
        let (a, b) = (
            replay_name(Path::new(n), &mut taken),
            replay_name(Path::new(n), &mut taken),
        );
        assert_ne!(a.to_lowercase(), b.to_lowercase());
        for r in [a, b] {
            let whole = format!("{REPLAYS}{r}");
            assert_eq!(entry(&whole), Some(Entry::Replay(&r)), "{n:?} gave {r:?}");
        }
    }
    assert_eq!(safe_name(&names[0]), names[0]);
    assert_eq!(safe_name(&names[1]), names[1]);
}
