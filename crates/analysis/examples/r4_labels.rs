//! Write the labelling sheet of research step R4 (`docs/research/R4-mistakes.md`): one row per
//! conversion (5.0) and per self-destruct (5.1) of 1v1 replays, with what the analysis already
//! knows about the punished player in the frames before, a machine pre-guess, and empty columns
//! for the coach's labels.
//!
//! ```sh
//! cargo run -p svr-analysis --example r4_labels -- --out test/fixtures/R4-labels.csv test/fixtures/*.slp
//! ```
//!
//! Without `--out` the sheet goes to standard output. With `--out`, labels already in that file
//! (`class`, `subcategory`, `mistake_frame`, `notes`, matched by `id`) are kept, so the sheet can be
//! regenerated after adding replays without losing work; rows whose replay isn't passed again are
//! kept as they were. Replays that aren't 1v1 have no conversions and add no rows.

use std::collections::HashMap;
use std::path::Path;
use svr_analysis::execution::Attempt;
use svr_analysis::habits::Choice;
use svr_analysis::neutral::Opening;
use svr_analysis::stats::{Game, OpeningType};
use svr_core::Frame;
use svr_core::melee;
use svr_core::settings::EventThresholds;
use svr_core::types::GameEvent;

/// Frames looked back from the first hit (9.2's default window).
const WINDOW: i32 = 30;
/// States listed per player (the last ones before the hit).
const STATES: usize = 3;

const HEADER: [&str; 23] = [
    "id",
    "file",
    "frame",
    "kind",
    "attacker",
    "defender",
    "first_move",
    "hits",
    "damage",
    "kill",
    "start_percent",
    "defender_states",
    "attacker_states",
    "neutral_class",
    "execution_misses",
    "defender_choice",
    "guess_class",
    "guess_subcategory",
    "guess_basis",
    "class",
    "subcategory",
    "mistake_frame",
    "notes",
];
/// The columns the coach fills; kept on regeneration.
const LABELS: [&str; 4] = ["class", "subcategory", "mistake_frame", "notes"];

fn main() {
    let mut out_path: Option<String> = None;
    let mut files = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        if a == "--out" {
            out_path = args.next();
        } else {
            files.push(a);
        }
    }

    // Labels (and whole rows) already in the output file.
    let old = out_path
        .as_deref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|text| parse_csv(&text))
        .unwrap_or_default();
    let old_header: Vec<String> = old.first().cloned().unwrap_or_default();
    let col = |name: &str| old_header.iter().position(|h| h == name);
    let mut kept: HashMap<String, Vec<String>> = HashMap::new();
    let mut old_rows: Vec<(String, String, Vec<String>)> = Vec::new();
    if let Some(id_col) = col("id") {
        for r in old.iter().skip(1) {
            let Some(id) = r.get(id_col) else { continue };
            let labels: Vec<String> = LABELS
                .iter()
                .map(|l| col(l).and_then(|c| r.get(c)).cloned().unwrap_or_default())
                .collect();
            kept.insert(id.clone(), labels);
            let file = col("file").and_then(|c| r.get(c)).cloned().unwrap_or_default();
            // Re-ordered into the current header for rows that are carried over unchanged.
            let row = HEADER
                .iter()
                .map(|h| col(h).and_then(|c| r.get(c)).cloned().unwrap_or_default())
                .collect();
            old_rows.push((file, id.clone(), row));
        }
    }

    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut done_files = Vec::new();
    for path in &files {
        let p = Path::new(path);
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.clone());
        let replay = match svr_replay::read_frames(p) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("{path}: can't read: {e}");
                continue;
            }
        };
        done_files.push(name.clone());
        for mut row in sheet(&name, &replay) {
            if let Some(labels) = row.first().and_then(|id| kept.get(id)).cloned() {
                let n = row.len();
                for (i, l) in labels.iter().enumerate() {
                    if let Some(cell) = row.get_mut(n - LABELS.len() + i) {
                        cell.clone_from(l);
                    }
                }
            }
            rows.push(row);
        }
    }
    // Rows of replays not passed this time stay as they were.
    let new_ids: Vec<String> = rows.iter().filter_map(|r| r.first().cloned()).collect();
    for (file, id, row) in old_rows {
        if !done_files.contains(&file) && !new_ids.contains(&id) {
            rows.push(row);
        }
    }

    let mut text = csv_line(HEADER.iter().map(|s| s.to_string()));
    for r in rows {
        text.push_str(&csv_line(r));
    }
    match out_path {
        Some(p) => {
            if let Err(e) = std::fs::write(&p, text) {
                eprintln!("{p}: can't write: {e}");
                std::process::exit(1);
            }
        }
        None => print!("{text}"),
    }
}

/// The rows of one replay, by frame.
fn sheet(file: &str, replay: &svr_replay::Replay) -> Vec<Vec<String>> {
    let game = Game::from_replay(replay);
    let stats = svr_analysis::stats::compute(&game);
    let events = svr_analysis::events::detect(&game, &stats, &EventThresholds::default());
    let attempts = svr_analysis::execution::analyze(&game);
    let choices = svr_analysis::habits::analyze(&game, &events);
    let neutral = svr_analysis::neutral::analyze(&game, &stats, &events);
    let stem = Path::new(file)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| file.to_string());
    let who = |p: u8| format!("P{} {}", p + 1, character(&game, p));

    let mut rows: Vec<(Frame, Vec<String>)> = Vec::new();
    for c in &stats.conversions {
        let combo = &c.combo;
        let (a, d, h) = (combo.last_hit_by, combo.player_index, combo.start_frame);
        let kind = match c.opening_type {
            OpeningType::NeutralWin => "neutral-win",
            OpeningType::CounterAttack => "counter-attack",
            OpeningType::Trade => "trade",
            OpeningType::Unknown => "unknown",
        };
        let opening = neutral
            .openings
            .iter()
            .find(|o| o.frame == h && (o.defender == d || (o.trade && o.attacker == d)));
        let misses = misses_before(&attempts, d, h);
        let choice = choices
            .iter()
            .find(|ch| ch.port == d && ch.punished_at == Some(h));
        let habit = events
            .iter()
            .any(|e| e.kind == "punished-habit" && e.target_port == Some(d) && e.frame_end == Some(h));
        let chase = events
            .iter()
            .find(|e| e.kind == "tech-chase" && e.target_port == Some(d) && e.frame_end == Some(h));
        let (gc, gs, basis) = guess(
            &game,
            c.opening_type,
            opening,
            &misses,
            choice,
            habit,
            chase,
            a,
            d,
            h,
        );
        let first_move = combo.moves.first().map_or("", |m| melee::move_name(m.move_id));
        let row = vec![
            format!("{stem}@{h}#P{}", d + 1),
            file.to_string(),
            h.to_string(),
            kind.to_string(),
            who(a),
            who(d),
            first_move.to_string(),
            combo.moves.len().to_string(),
            format!("{:.1}", (combo.current_percent - combo.start_percent).max(0.0)),
            if combo.did_kill { "yes" } else { "" }.to_string(),
            format!("{:.1}", combo.start_percent),
            states(&game, d, h - WINDOW, h - 1),
            states(&game, a, h - WINDOW, h - 1),
            opening.map_or(String::new(), |o| match &o.detail {
                Some(dt) => format!("{} ({dt})", o.class),
                None => o.class.clone(),
            }),
            misses
                .iter()
                .map(|m| {
                    format!(
                        "{}:{}@{}{}",
                        m.check,
                        m.miss.as_deref().unwrap_or("?"),
                        m.frame,
                        if m.confident { "" } else { "?" }
                    )
                })
                .collect::<Vec<_>>()
                .join(" "),
            choice.map_or(String::new(), |ch| {
                format!(
                    "{}: {}@{}{}",
                    ch.situation,
                    ch.option,
                    ch.frame,
                    if habit { " (habit)" } else { "" }
                )
            }),
            gc.to_string(),
            gs.to_string(),
            basis,
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ];
        rows.push((h, row));
    }

    // Stocks lost without being hit: 5.1's self-destructs.
    for e in events.iter().filter(|e| e.kind == "self-destruct") {
        let (Some(p), Some(death)) = (e.actor_port, e.frame_end) else {
            continue;
        };
        let sd = attempts
            .iter()
            .find(|t| t.port == p && t.check == "accidental" && t.frame_end == Some(death));
        let (gc, gs, basis) = match sd {
            Some(t) => (
                "execution",
                "sd-input-error",
                format!(
                    "9.1 accidental {} from {}",
                    t.miss.as_deref().unwrap_or("?"),
                    t.frame
                ),
            ),
            None => ("unclear", "", "self-destruct without a 9.1 accident".to_string()),
        };
        let row = vec![
            format!("{stem}@{death}#P{}", p + 1),
            file.to_string(),
            death.to_string(),
            "self-destruct".to_string(),
            String::new(),
            who(p),
            String::new(),
            "0".to_string(),
            "0.0".to_string(),
            "yes".to_string(),
            e.data
                .get("percent")
                .and_then(serde_json::Value::as_f64)
                .map_or(String::new(), |v| format!("{v:.1}")),
            states(&game, p, e.frame_start, death - 1),
            String::new(),
            String::new(),
            sd.map_or(String::new(), |t| {
                format!("{}:{}@{}", t.check, t.miss.as_deref().unwrap_or("?"), t.frame)
            }),
            String::new(),
            gc.to_string(),
            gs.to_string(),
            basis,
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ];
        rows.push((death, row));
    }
    // Other stocks lost without a conversion that killed (a shield break, …).
    for e in events.iter().filter(|e| e.kind == "stock-taken") {
        let Some(p) = e.target_port else { continue };
        let death = e.frame_start;
        let sd = e.data.get("self_destruct").and_then(serde_json::Value::as_bool) == Some(true);
        let killed = stats.conversions.iter().any(|c| {
            c.combo.player_index == p
                && c.combo.did_kill
                && c.combo.start_frame <= death
                && c.combo.end_frame.is_none_or(|f| f + 1 >= death)
        });
        if sd || killed {
            continue;
        }
        let what = e
            .data
            .get("move")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        // A shield break: the row is at the break, not the death.
        let broke = events.iter().find(|b| {
            b.kind == "shield-break"
                && b.target_port == Some(p)
                && b.frame_start <= death
                && b.frame_end.is_some_and(|f| f + 60 >= death)
        });
        let h = broke.map_or(death, |b| b.frame_start);
        let (gc, gs, basis) = if broke.is_some() {
            (
                "decision",
                "held-shield",
                "5.1 shield break, then died".to_string(),
            )
        } else {
            (
                "unclear",
                "",
                format!("stock lost without a killing conversion ({what})"),
            )
        };
        let row = vec![
            format!("{stem}@{h}#P{}", p + 1),
            file.to_string(),
            h.to_string(),
            "stock-lost".to_string(),
            e.actor_port.map_or(String::new(), who),
            who(p),
            what.to_string(),
            "0".to_string(),
            "0.0".to_string(),
            "yes".to_string(),
            e.data
                .get("percent")
                .and_then(serde_json::Value::as_f64)
                .map_or(String::new(), |v| format!("{v:.1}")),
            states(&game, p, h - WINDOW, h - 1),
            e.actor_port
                .map_or(String::new(), |a| states(&game, a, h - WINDOW, h - 1)),
            String::new(),
            misses_before(&attempts, p, h)
                .iter()
                .map(|m| format!("{}:{}@{}", m.check, m.miss.as_deref().unwrap_or("?"), m.frame))
                .collect::<Vec<_>>()
                .join(" "),
            String::new(),
            gc.to_string(),
            gs.to_string(),
            basis,
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ];
        rows.push((h, row));
    }
    rows.sort_by_key(|(f, _)| *f);
    rows.into_iter().map(|(_, r)| r).collect()
}

/// 9.1 misses of `p` from `WINDOW` frames before `h` up to `h`.
fn misses_before(attempts: &[Attempt], p: u8, h: Frame) -> Vec<&Attempt> {
    attempts
        .iter()
        .filter(|t| t.port == p && !t.success && t.frame >= h - WINDOW && t.frame <= h)
        .collect()
}

/// The machine pre-guess: (class, subcategory, why). Deliberately simple: it only joins what
/// 5.0, 5.1, 9.1, 9.4 and 9.5 already say. It's not 9.2; it's there to speed the labelling up.
#[allow(clippy::too_many_arguments)]
fn guess(
    game: &Game,
    opening_type: OpeningType,
    opening: Option<&Opening>,
    misses: &[&Attempt],
    choice: Option<&Choice>,
    habit: bool,
    chase: Option<&GameEvent>,
    a: u8,
    d: u8,
    h: Frame,
) -> (&'static str, &'static str, String) {
    if opening_type == OpeningType::Trade {
        return ("trade", "trade", "5.0: both hit on the same frame".into());
    }
    // The latest miss explains the hit best.
    if let Some(m) = misses.last() {
        let sub = match (m.check.as_str(), m.miss.as_deref()) {
            ("l-cancel", _) => "missed-l-cancel",
            ("tech", Some("early" | "lockout")) => "tech-lockout",
            ("tech", _) => "missed-tech",
            ("wavedash" | "waveland", _) => "failed-wavedash",
            ("ledgedash", _) => "failed-ledgedash",
            ("accidental", Some("roll" | "spot-dodge")) => "accidental-roll",
            ("accidental", _) => "sd-input-error",
            _ => "failed-technique",
        };
        return (
            "execution",
            sub,
            format!(
                "9.1 {} miss ({}) at {}",
                m.check,
                m.miss.as_deref().unwrap_or("?"),
                m.frame
            ),
        );
    }
    if habit {
        let what = choice.map_or(String::new(), |c| format!("{} {}", c.situation, c.option));
        return (
            "decision",
            "committal-option-read",
            format!("9.4 punished habit: {what}"),
        );
    }
    if let Some(e) = chase {
        return (
            "decision",
            "committal-option-read",
            format!("5.1 tech chase: {}", e.label),
        );
    }
    let shielding = |p: u8| {
        game.frame(h - 1)
            .and_then(|f| f.player(p))
            .is_some_and(|q| (0xb2..=0xb6).contains(&q.post.state))
    };
    if shielding(d) {
        return (
            "decision",
            "held-shield",
            "defender was shielding on the frame before".into(),
        );
    }
    let Some(o) = opening else {
        return (
            "unclear",
            "",
            "counter-hit: hit while punishing or being punished".into(),
        );
    };
    let detail = o.detail.as_deref().unwrap_or("");
    match o.class.as_str() {
        "whiff-punish" => match detail {
            "roll" | "spot dodge" | "air dodge" => (
                "decision",
                "committal-option-read",
                format!("9.5 whiff punish of a {detail}"),
            ),
            _ => ("decision", "whiffed-move", format!("9.5 whiff punish ({detail})")),
        },
        "out-of-shield" => {
            let stunned = (h - WINDOW..h).any(|f| {
                game.frame(f)
                    .and_then(|fr| fr.player(a))
                    .is_some_and(|q| q.post.state == 0xb5)
            });
            if stunned {
                (
                    "decision",
                    "unsafe-on-shield",
                    "9.5 out of shield after a hit on the shield".into(),
                )
            } else {
                (
                    "decision",
                    "whiffed-move",
                    "9.5 out of shield, no hit on the shield".into(),
                )
            }
        }
        "ran-into" => ("decision", "ran-into-hitbox", "9.5 ran into a move".into()),
        "approach" => (
            "outplayed",
            "beaten-in-neutral",
            format!("9.5 approach ({detail})"),
        ),
        "projectile" => ("outplayed", "projectile", "9.5 projectile".into()),
        _ => ("unclear", "", format!("9.5 {}", o.class)),
    }
}

/// `p`'s action states from `from` to `to` (frame numbers), the last [`STATES`] distinct ones,
/// with the last one's frame counter on `to`: `Dash > Turn > Attack 11 (age 3)`.
fn states(game: &Game, p: u8, from: Frame, to: Frame) -> String {
    let mut seq: Vec<u16> = Vec::new();
    let mut age = None;
    for f in from..=to {
        let Some(q) = game.frame(f).and_then(|fr| fr.player(p)) else {
            continue;
        };
        if seq.last() != Some(&q.post.state) {
            seq.push(q.post.state);
        }
        age = q.post.state_age;
    }
    let start = seq.len().saturating_sub(STATES);
    let names: Vec<String> = seq[start..].iter().map(|s| state_name(*s)).collect();
    let mut s = names.join(" > ");
    if let Some(a) = age.filter(|a| *a >= 0.0) {
        s.push_str(&format!(" (age {})", a.floor()));
    }
    s
}

fn state_name(s: u16) -> String {
    match melee::action_state_name(s) {
        Some(n) => n.to_string(),
        None => format!("0x{s:x}"),
    }
}

fn character(game: &Game, p: u8) -> &'static str {
    game.frames
        .first()
        .and_then(|f| f.player(p))
        .and_then(|q| melee::external_character(q.post.character))
        .map_or("?", melee::character_short_name)
}

fn csv_line(fields: impl IntoIterator<Item = String>) -> String {
    let cells: Vec<String> = fields
        .into_iter()
        .map(|f| {
            if f.contains([',', '"', '\n', '\r']) {
                format!("\"{}\"", f.replace('"', "\"\""))
            } else {
                f
            }
        })
        .collect();
    format!("{}\n", cells.join(","))
}

/// A small RFC 4180 reader: quoted fields may hold commas, quotes (doubled) and line breaks.
fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    cell.push('"');
                    chars.next();
                }
                '"' => quoted = false,
                _ => cell.push(c),
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            ',' => row.push(std::mem::take(&mut cell)),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            _ => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}
