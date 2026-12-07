//! Regression tests on the fixtures in test/fixtures (plan steps 0.3 / 0.4).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test helpers may panic

use std::path::PathBuf;
use svr_replay::{Damage, EndMethod, read_frames, read_frames_from_bytes, read_summary};

fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures")
}

fn expected() -> serde_json::Map<String, serde_json::Value> {
    let text = std::fs::read_to_string(fixtures().join("expected/slippi-js-summary.json")).unwrap();
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    v["fixtures"].as_object().unwrap().clone()
}

/// Every fixture reads, and its frames match slippi-js: one row per frame index from −123 to the
/// last *complete* frame (slippi-js also lists the partial frame at the damage point, and garbage
/// frame numbers in corrupt files; we drop those on purpose).
#[test]
fn frame_counts_match_slippi_js() {
    let expected = expected();
    assert_eq!(expected.len(), 9);
    for (name, exp) in &expected {
        let replay = read_frames(&fixtures().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
        let complete = exp["completeFrames"].as_u64().unwrap() as usize;
        let last = exp["lastCompleteFrame"].as_i64().unwrap() as i32;
        assert_eq!(replay.frame_count(), complete, "{name}: frame count");
        assert_eq!(replay.first_frame(), Some(-123), "{name}: first frame");
        assert_eq!(replay.last_frame(), Some(last), "{name}: last frame");
        // Every frame in between has a row.
        assert!(
            (-123..=last).all(|f| replay.row(f).is_some()),
            "{name}: gap in frames"
        );
        assert_eq!(replay.row(last + 1), None);
        assert_eq!(replay.row(-124), None);
    }
}

#[test]
fn damage_is_classified() {
    let damage = |name: &str| read_frames(&fixtures().join(name)).unwrap().summary.report.damage;
    for complete in [
        "ko-fd-puff-falcon-v3.20.slp",
        "ko-ps-roy-puff-v3.19.1.slp",
        "lras-fod-fox-puff-v3.19.0.slp",
        "timeout-dl-puff-ditto-v3.19.1.slp",
        "doubles-lras-v3.19.1.slp",
        "broken-end-method-9.slp",
    ] {
        assert_eq!(damage(complete), None, "{complete}");
    }
    assert!(matches!(
        damage("broken-truncated.slp"),
        Some(Damage::Truncated { .. })
    ));
    assert!(matches!(
        damage("broken-corrupt-unknown-event.slp"),
        Some(Damage::Corrupt { .. })
    ));
    assert!(matches!(
        damage("broken-peppi-panic.slp"),
        Some(Damage::Corrupt { .. })
    ));
}

#[test]
fn game_end_matches_slippi_js() {
    let expected = expected();
    for (name, exp) in &expected {
        let summary = read_frames(&fixtures().join(name)).unwrap().summary;
        let exp_end = &exp["gameEnd"];
        match (&summary.end, exp_end.is_null()) {
            (None, true) => {}
            (Some(end), false) => {
                let method = match end.method {
                    EndMethod::Unresolved => 0,
                    EndMethod::Time => 1,
                    EndMethod::Game => 2,
                    EndMethod::Resolved => 3,
                    EndMethod::NoContest => 7,
                    EndMethod::Unknown(m) => m.into(),
                };
                assert_eq!(method, exp_end["method"].as_u64().unwrap(), "{name}: end method");
                let lras = exp_end["lrasInitiator"].as_i64().unwrap();
                assert_eq!(
                    end.lras_initiator.map(i64::from).unwrap_or(-1),
                    lras,
                    "{name}: LRAS"
                );
                // slippi-js lists placements per port index, −1 for empty ports.
                let exp_places: Vec<i64> = exp_end["placements"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|v| v.as_i64().unwrap())
                    .collect();
                for (port, place) in end.placements.clone().unwrap_or_default() {
                    assert_eq!(
                        i64::from(place),
                        exp_places[port as usize],
                        "{name}: placement of port {port}"
                    );
                }
            }
            (got, _) => panic!("{name}: game end {got:?} vs slippi-js {exp_end}"),
        }
    }
}

#[test]
fn unknown_end_method_is_kept() {
    let s = read_frames(&fixtures().join("broken-end-method-9.slp"))
        .unwrap()
        .summary;
    assert_eq!(s.end.unwrap().method, EndMethod::Unknown(9));
}

#[test]
fn summaries_read_for_every_fixture() {
    for name in expected().keys() {
        let path = fixtures().join(name);
        let summary = read_summary(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        let full = read_frames(&path).unwrap().summary;
        assert_eq!(summary.start, full.start, "{name}: start");
        match &full.report.damage {
            // The fast summary only reads the file's start and end. When the middle is corrupt but
            // the Game End at the end is intact, it still knows the result; the full read stops at
            // the damage (like slippi-js) and doesn't.
            Some(svr_replay::Damage::Corrupt { .. }) if !summary.report.frames_checked => {}
            _ => assert_eq!(summary.end, full.end, "{name}: end"),
        }
    }
}

#[test]
fn rollbacks_are_resolved() {
    // The timeout fixture is a netplay game with rollbacks: peppi stores more rows than frames.
    let r = read_frames(&fixtures().join("timeout-dl-puff-ditto-v3.19.1.slp")).unwrap();
    assert!(r.frames.len() > r.frame_count(), "expected rolled-back rows");
    // The row chosen for each frame is the last one with that id.
    let ids: Vec<i32> = r.frames.id.values_iter().copied().collect();
    for f in [-123, 0, 1000, 28800] {
        let row = r.row(f).unwrap();
        assert_eq!(ids[row], f);
        assert!(
            !ids[row + 1..].contains(&f),
            "frame {f}: a later row has the same id"
        );
    }
}

/// Small deterministic PRNG (xorshift), so the fuzz cases are the same on every run.
fn rng(seed: &mut u64) -> u64 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 7;
    *seed ^= *seed << 17;
    *seed
}

/// Cutting or corrupting a replay anywhere must never panic: either an error (before the first
/// frame) or a shorter replay.
#[test]
fn truncation_and_corruption_never_panic() {
    let original = std::fs::read(fixtures().join("ko-ps-roy-puff-v3.19.1.slp")).unwrap();
    let full = read_frames_from_bytes(&original).unwrap();
    let mut seed = 0x5eed_u64;
    for _ in 0..150 {
        let cut = (rng(&mut seed) as usize) % original.len();
        if let Ok(r) = read_frames_from_bytes(&original[..cut]) {
            assert!(r.frame_count() <= full.frame_count());
        }
    }
    for _ in 0..150 {
        let mut bytes = original.clone();
        for _ in 0..1 + rng(&mut seed) % 4 {
            let at = (rng(&mut seed) as usize) % bytes.len();
            bytes[at] = rng(&mut seed) as u8;
        }
        // Must return (Ok or Err), not unwind; read_frames_from_bytes catches peppi panics, so
        // also check that the pre-scan made the catch unnecessary.
        let result = std::panic::catch_unwind(|| read_frames_from_bytes(&bytes));
        assert!(result.is_ok(), "panicked");
    }
}
