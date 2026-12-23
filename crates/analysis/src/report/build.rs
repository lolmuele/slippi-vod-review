//! Adds the games up.

use super::{GameFacts, Moment, Report, Row, Section, Trend};
use crate::attribution::{CLASSES, DECISION, EXECUTION, SUBCATEGORIES};
use crate::execution::{ACCIDENTAL, CHECKS, L_CANCEL};
use crate::habits::{SITUATIONS, tables_by};
use crate::neutral;
use svr_core::Frame;

/// Fewer games than this aren't split into earlier and later ones.
pub const MIN_TREND_GAMES: usize = 6;

const EARLIER_LATER: &str = "Earlier to later";

/// The report on these games (any order), all about the same player. `compared_with` is how many games the
/// benchmark given to [`super::facts`] was made of.
pub fn build(mut games: Vec<GameFacts>, compared_with: u32) -> Report {
    games.sort_by(|a, b| {
        let key = |g: &GameFacts| (g.info.played_at_ms, g.info.path.clone());
        key(a).cmp(&key(b))
    });
    let g = &games[..];
    let sections = [
        results(g),
        mistakes(g),
        technique(g),
        neutral_game(g),
        punishes(g, compared_with),
        defence(g),
        habits(g),
    ];
    Report {
        sections: sections.into_iter().filter(|s| !s.rows.is_empty()).collect(),
        trends: trends(g),
        compared_with,
        games: games.into_iter().map(|f| f.info).collect(),
    }
}

// ---- Numbers ----

fn percent(part: usize, of: usize) -> Option<f64> {
    (of > 0).then(|| part as f64 * 100.0 / of as f64)
}

fn whole(v: Option<f64>) -> String {
    v.map_or("–".into(), |v| format!("{v:.0}%"))
}

fn one(v: Option<f64>) -> String {
    v.map_or("–".into(), |v| format!("{v:.1}"))
}

fn per(n: usize, games: usize) -> Option<f64> {
    (games > 0).then(|| n as f64 / games as f64)
}

/// The same number over the earlier and over the later half of the games: `61% to 72%`.
fn change(
    g: &[GameFacts],
    of: impl Fn(&[GameFacts]) -> Option<f64>,
    show: impl Fn(Option<f64>) -> String,
) -> String {
    if g.len() < MIN_TREND_GAMES {
        return "–".into();
    }
    let (a, b) = g.split_at(g.len() / 2);
    match (of(a), of(b)) {
        (None, None) => "–".into(),
        (a, b) => format!("{} to {}", show(a), show(b)),
    }
}

/// Everything `of` finds in the games, as moments.
fn moments<'a, I>(g: &'a [GameFacts], of: impl Fn(&'a GameFacts) -> I) -> Vec<Moment>
where
    I: IntoIterator<Item = (Frame, String)>,
{
    let mut out: Vec<Moment> = Vec::new();
    for (game, f) in g.iter().enumerate() {
        let in_game = of(f);
        out.extend(
            in_game
                .into_iter()
                .map(|(frame, text)| Moment { game, frame, text }),
        );
    }
    out.sort_by_key(|m| (m.game, m.frame));
    out
}

fn sum<'a>(g: &'a [GameFacts], of: impl Fn(&'a GameFacts) -> usize) -> usize {
    g.iter().map(of).sum()
}

/// `No input` for `no-input`.
fn words(id: &str) -> String {
    let s = id.replace('-', " ");
    let mut c = s.chars();
    c.next()
        .map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

fn row(name: impl Into<String>, hint: &str, cells: Vec<String>, moments: Vec<Moment>) -> Row {
    Row {
        name: name.into(),
        hint: hint.into(),
        part: false,
        cells,
        moments,
    }
}

fn part(r: Row) -> Row {
    Row { part: true, ..r }
}

/// A row that counts moments: how often, how often per game, and the change.
fn counted<'a, I>(
    g: &'a [GameFacts],
    name: impl Into<String>,
    hint: &str,
    of: impl Fn(&'a GameFacts) -> I + Copy,
) -> Option<Row>
where
    I: IntoIterator<Item = (Frame, String)>,
{
    let found = moments(g, of);
    if found.is_empty() {
        return None;
    }
    let mean = |n: usize, games| per(n, games);
    let half = g.len() / 2;
    let later = found.iter().filter(|m| m.game >= half).count();
    let change = if g.len() < MIN_TREND_GAMES {
        "–".into()
    } else {
        format!(
            "{} to {}",
            one(mean(found.len() - later, half)),
            one(mean(later, g.len() - half))
        )
    };
    let cells = vec![found.len().to_string(), one(mean(found.len(), g.len())), change];
    Some(row(name, hint, cells, found))
}

const COUNTED: [&str; 3] = ["Times", "Per game", EARLIER_LATER];

// ---- Sections ----

fn results(g: &[GameFacts]) -> Section {
    let of = |won: Option<bool>| {
        moments(g, move |f| {
            (f.info.won == won).then(|| (svr_core::consts::FIRST_FRAME, String::new()))
        })
    };
    let rows = [
        ("Won", Some(true)),
        ("Lost", Some(false)),
        ("Without a winner", None),
    ];
    Section {
        title: "Games",
        about: "The games in this report.",
        columns: vec!["Games", "Share"],
        rows: rows
            .into_iter()
            .map(|(name, won)| (name, of(won)))
            .filter(|(_, m)| !m.is_empty())
            .map(|(name, m)| {
                let cells = vec![m.len().to_string(), whole(percent(m.len(), g.len()))];
                row(name, "", cells, m)
            })
            .collect(),
    }
}

fn mistakes(g: &[GameFacts]) -> Section {
    let mut rows = Vec::new();
    for (class, name) in CLASSES {
        let all = |f: &GameFacts| -> Vec<(Frame, String)> {
            let theirs = f.verdicts.iter().filter(|v| v.class == class);
            theirs.map(|v| (GameFacts::at(v), v.text.clone())).collect()
        };
        rows.extend(counted(g, name, "", all));
        if ![EXECUTION, DECISION].contains(&class) {
            continue;
        }
        let mut kinds: Vec<Row> = SUBCATEGORIES
            .iter()
            .filter(|s| s.class == class)
            .filter_map(|s| {
                let of = |f: &GameFacts| -> Vec<(Frame, String)> {
                    let theirs = f
                        .verdicts
                        .iter()
                        .filter(|v| v.class == class && v.subcategory.as_deref() == Some(s.id));
                    theirs.map(|v| (GameFacts::at(v), v.text.clone())).collect()
                };
                counted(g, s.name, s.description, of).map(part)
            })
            .collect();
        kinds.sort_by_key(|r| std::cmp::Reverse(r.moments.len()));
        rows.extend(kinds);
    }
    Section {
        title: "Why they were punished",
        about: "Every punish they took: an execution mistake (it didn't come out), a decision mistake (it was the wrong thing), or no mistake of theirs.",
        columns: COUNTED.to_vec(),
        rows,
    }
}

fn technique(g: &[GameFacts]) -> Section {
    let mut rows = Vec::new();
    for c in &CHECKS {
        let of = |f: &GameFacts, ok: Option<bool>| {
            let theirs = f.attempts.iter().filter(|a| a.check == c.id);
            theirs.filter(|a| ok.is_none_or(|ok| a.success == ok)).count()
        };
        let all = sum(g, |f| of(f, None));
        if all == 0 {
            continue;
        }
        let worked = sum(g, |f| of(f, Some(true)));
        let found = |miss: Option<&str>| {
            moments(g, |f| -> Vec<(Frame, String)> {
                f.attempts
                    .iter()
                    .filter(|a| a.check == c.id)
                    .filter(|a| match miss {
                        Some(m) => !a.success && a.miss.as_deref().unwrap_or_default() == m,
                        None => a.success,
                    })
                    .map(|a| (a.frame, a.text.clone()))
                    .collect()
            })
        };
        let mut misses: Vec<&str> = Vec::new();
        for a in g.iter().flat_map(|f| &f.attempts) {
            let m = a.miss.as_deref().unwrap_or_default();
            if a.check == c.id && !a.success && !misses.contains(&m) {
                misses.push(m);
            }
        }
        let mut parts: Vec<Row> = misses
            .into_iter()
            .map(|m| {
                let at = found(Some(m));
                let name = if m.is_empty() { "Missed".into() } else { words(m) };
                let share = percent(at.len(), all).filter(|_| c.id != ACCIDENTAL);
                let cells = vec![whole(share), at.len().to_string(), String::new()];
                part(row(name, "", cells, at))
            })
            .collect();
        parts.sort_by_key(|r| std::cmp::Reverse(r.moments.len()));
        let good = found(None);
        let missed: Vec<Moment> = {
            let mut m: Vec<Moment> = parts.iter().flat_map(|r| r.moments.clone()).collect();
            m.sort_by_key(|m| (m.game, m.frame));
            m
        };
        let (rate, times, change) = if c.id == ACCIDENTAL {
            // (every one of these is a miss)
            let mean = |g: &[GameFacts]| per(sum(g, |f| of(f, None)), g.len());
            let change = change(g, mean, |v| format!("{} a game", one(v)));
            ("–".into(), all.to_string(), change)
        } else {
            let rate = |g: &[GameFacts]| percent(sum(g, |f| of(f, Some(true))), sum(g, |f| of(f, None)));
            (
                whole(percent(worked, all)),
                format!("{worked} of {all}"),
                change(g, rate, whole),
            )
        };
        let shown = if missed.is_empty() { good.clone() } else { missed };
        rows.push(row(c.name, c.description, vec![rate, times, change], shown));
        rows.extend(parts);
        if !good.is_empty() {
            let cells = vec![whole(percent(worked, all)), worked.to_string(), String::new()];
            rows.push(part(row("Worked", "", cells, good)));
        }
    }
    Section {
        title: "Technique",
        about: "How often each technique worked when they went for it, and how it failed.",
        columns: vec!["Rate", "Times", EARLIER_LATER],
        rows,
    }
}

fn neutral_game(g: &[GameFacts]) -> Section {
    let count = |f: &GameFacts, won: bool| {
        let decided = f.openings.iter().filter_map(neutral::Opening::winner);
        decided.filter(|&w| (w == f.info.port) == won).count()
    };
    let rate = |g: &[GameFacts]| {
        let (w, l) = (sum(g, |f| count(f, true)), sum(g, |f| count(f, false)));
        percent(w, w + l)
    };
    let (won, lost) = (sum(g, |f| count(f, true)), sum(g, |f| count(f, false)));
    let mut rows = Vec::new();
    for (title, all, ok) in [("Lost", lost, false), ("Won", won, true)] {
        let of = |class: Option<&str>| {
            moments(g, |f| -> Vec<(Frame, String)> {
                f.openings
                    .iter()
                    .filter(|o| o.winner().is_some_and(|w| (w == f.info.port) == ok))
                    .filter(|o| class.is_none_or(|c| o.class == c))
                    .map(|o| {
                        let class = neutral::class(&o.class).map_or(o.class.as_str(), |c| c.name);
                        let what = format!("{class}: {}, {:.0}%", o.first_move, o.damage);
                        (o.frame, what + if o.kill { " and the stock" } else { "" })
                    })
                    .collect()
            })
        };
        if all == 0 {
            continue;
        }
        let total = of(None);
        let share = percent(all, won + lost);
        let trend = change(g, |g| rate(g).map(|r| if ok { r } else { 100.0 - r }), whole);
        rows.push(row(title, "", vec![all.to_string(), whole(share), trend], total));
        let mut kinds: Vec<Row> = neutral::CLASSES
            .iter()
            .filter_map(|c| {
                let m = of(Some(c.id));
                let cells = vec![m.len().to_string(), whole(percent(m.len(), all)), String::new()];
                (!m.is_empty()).then(|| part(row(c.name, c.description, cells, m)))
            })
            .collect();
        kinds.sort_by_key(|r| std::cmp::Reverse(r.moments.len()));
        rows.extend(kinds);
    }
    Section {
        title: "Neutral",
        about: "Exchanges that began with both players free: who got the first hit, and how.",
        columns: vec!["Times", "Share", EARLIER_LATER],
        rows,
    }
}

fn mean_damage(g: &[GameFacts]) -> Option<f64> {
    let n = sum(g, |f| f.conversions.len());
    let total: f64 = g.iter().flat_map(|f| &f.conversions).map(|c| c.damage).sum();
    (n > 0).then(|| total / n as f64)
}

/// `1 stock`, `2 stocks`.
fn of(n: usize, one: &str, more: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { more })
}

/// How much more (or less) damage than usual their punishes did, in percent of the usual.
fn against_usual(g: &[GameFacts]) -> Option<f64> {
    let (mut got, mut usual) = (0.0, 0.0);
    for c in g.iter().flat_map(|f| &f.conversions) {
        if let Some(e) = c.expected {
            got += c.damage;
            usual += e;
        }
    }
    (usual > 0.0).then(|| (got / usual - 1.0) * 100.0)
}

fn punishes(g: &[GameFacts], compared_with: u32) -> Section {
    let all = moments(g, |f| -> Vec<(Frame, String)> {
        let text = |c: &crate::punish_quality::ConversionQuality| {
            let kill = if c.kill { " and the stock" } else { "" };
            let usual = c
                .expected
                .map_or(String::new(), |e| format!(" (usually {e:.0}%)"));
            format!("{:.0}% from {:.0}%{kill}{usual}", c.damage, c.start_percent)
        };
        f.conversions.iter().map(|c| (c.frame, text(c))).collect()
    });
    if all.is_empty() {
        return Section::default();
    }
    let n = all.len();
    let kills = |g: &[GameFacts]| sum(g, |f| f.conversions.iter().filter(|c| c.kill).count());
    let killing = moments(g, |f| -> Vec<(Frame, String)> {
        let kills = f.conversions.iter().filter(|c| c.kill);
        kills
            .map(|c| (c.frame, format!("Killed from {:.0}%", c.start_percent)))
            .collect()
    });
    let signed = |v: Option<f64>| v.map_or("–".into(), |v| format!("{v:+.0}%"));
    let per_kill = |g: &[GameFacts]| {
        let k = kills(g);
        (k > 0).then(|| sum(g, |f| f.conversions.len()) as f64 / k as f64)
    };
    let mut rows = vec![row(
        "Damage per punish",
        "On average",
        vec![
            whole(mean_damage(g)),
            of(n, "punish", "punishes"),
            change(g, mean_damage, whole),
        ],
        all.clone(),
    )];
    if against_usual(g).is_some() {
        let known = |f: &GameFacts| f.conversions.iter().filter(|c| c.expected.is_some()).count();
        // Those that fell short, which is what there is to look at.
        let short = moments(g, |f| -> Vec<(Frame, String)> {
            f.conversions
                .iter()
                .filter_map(|c| Some((c, c.expected?)))
                .filter(|(c, e)| c.damage < *e && !c.kill)
                .map(|(c, e)| {
                    (
                        c.frame,
                        format!("{:.0}% from {:.0}%, usually {e:.0}%", c.damage, c.start_percent),
                    )
                })
                .collect()
        });
        rows.push(row(
            "Compared with the usual",
            "The damage of their punishes next to what punishes of the same matchup, from a similar percent, get in your other replays. The examples are those that got less.",
            vec![
                signed(against_usual(g)),
                format!("{} compared, {compared_with} other games", sum(g, known)),
                change(g, against_usual, signed),
            ],
            short,
        ));
    }
    if !killing.is_empty() {
        rows.push(row(
            "Punishes per stock taken",
            "",
            vec![
                one(per_kill(g)),
                of(killing.len(), "stock", "stocks"),
                change(g, per_kill, one),
            ],
            killing,
        ));
    }
    let per_game = |found: Vec<Moment>, name: String, hint: &str| {
        let half = g.len() / 2;
        let of = |g: &[GameFacts], n: usize| one(per(n, g.len()));
        let later = found.iter().filter(|m| m.game >= half).count();
        let change = if g.len() < MIN_TREND_GAMES {
            "–".into()
        } else {
            format!(
                "{} to {}",
                of(&g[..half], found.len() - later),
                of(&g[half..], later)
            )
        };
        let cells = vec![
            format!("{} a game", of(g, found.len())),
            format!("{} times", found.len()),
            change,
        ];
        row(name, hint, cells, found)
    };
    for (kind, name) in [
        ("missed tech", "Dropped: missed tech not followed"),
        ("offstage", "Dropped: let them back from offstage"),
        ("regrab missed", "Dropped: missed the regrab"),
    ] {
        let found = moments(g, |f| -> Vec<(Frame, String)> {
            let theirs = f.dropped.iter().filter(|d| d.kind == kind);
            theirs
                .map(|d| (d.at, format!("At {:.0}%: {kind}", d.percent)))
                .collect()
        });
        if !found.is_empty() {
            rows.push(per_game(
                found,
                name.into(),
                "The punish ended while the opponent was still in a bad spot",
            ));
        }
    }
    let missed = moments(g, |f| -> Vec<(Frame, String)> {
        f.missed_kills
            .iter()
            .map(|m| {
                let text = format!(
                    "{} at {:.0}% didn't lead to a kill; these usually come at {:.0}%",
                    m.move_name, m.percent, m.kill_percent
                );
                (m.frame, text)
            })
            .collect()
    });
    if !missed.is_empty() {
        rows.push(per_game(
            missed,
            "Missed kills".into(),
            "A hit at kill percent, with a move that usually kills or sets up the kill in this matchup, in a punish that didn't kill",
        ));
    }
    Section {
        title: "Punishes",
        about: "What they got out of the openings they won.",
        columns: vec!["", "Out of", EARLIER_LATER],
        rows,
    }
}

fn defence(g: &[GameFacts]) -> Section {
    let mut rows = Vec::new();
    for (mistake, name, hint) in [
        (
            "mechanical",
            "No DI",
            "The stick was left alone on a hit where DI would plausibly have helped",
        ),
        ("knowledge", "Wrong DI", "DI was held, but not the one that helps"),
    ] {
        let of = |helped: Option<&'static str>| {
            move |f: &GameFacts| -> Vec<(Frame, String)> {
                f.di.iter()
                    .filter(|h| h.mistake.as_deref() == Some(mistake))
                    .filter(|h| helped.is_none_or(|k| h.could_have_helped.as_deref() == Some(k)))
                    .map(|h| (h.di_frame, format!("{} at {:.0}%", h.move_name, h.percent)))
                    .collect()
            }
        };
        rows.extend(counted(g, name, hint, of(None)));
        rows.extend(
            counted(
                g,
                "Cost the stock",
                "Better DI would have survived",
                of(Some("stock")),
            )
            .map(part),
        );
        rows.extend(
            counted(
                g,
                "Led to a combo",
                "Better DI would have made it harder to follow",
                of(Some("combo")),
            )
            .map(part),
        );
    }
    Section {
        title: "DI",
        about: "Hits they took that better DI would plausibly have helped against.",
        columns: COUNTED.to_vec(),
        rows,
    }
}

fn habits(g: &[GameFacts]) -> Section {
    let mut rows = Vec::new();
    for t in tables_by(g.iter().flat_map(|f| f.choices.iter().map(|c| ((), c)))) {
        let Some(s) = SITUATIONS.iter().find(|s| s.id == t.situation) else {
            continue;
        };
        let of = |option: Option<&str>| {
            moments(g, |f| -> Vec<(Frame, String)> {
                f.choices
                    .iter()
                    .filter(|c| c.situation == s.id && option.is_none_or(|o| c.option == o))
                    .map(|c| {
                        let punished = if c.punished() { ", punished" } else { "" };
                        (c.frame, format!("{}{punished}", words(&c.option)))
                    })
                    .collect()
            })
        };
        let punished = |n: u32| if n == 0 { "–".into() } else { n.to_string() };
        rows.push(row(
            s.name,
            s.description,
            vec![
                String::new(),
                t.total.to_string(),
                punished(t.options.iter().map(|o| o.punished).sum()),
            ],
            of(None),
        ));
        for o in &t.options {
            let share = percent(o.count as usize, t.total as usize);
            let cells = vec![whole(share), o.count.to_string(), punished(o.punished)];
            rows.push(part(row(words(&o.option), "", cells, of(Some(&o.option)))));
        }
    }
    Section {
        title: "Habits",
        about: "What they do in situations that come up again and again, and how often it was punished.",
        columns: vec!["Share", "Times", "Punished"],
        rows,
    }
}

fn trends(g: &[GameFacts]) -> Vec<Trend> {
    let each = |of: &dyn Fn(&[GameFacts]) -> Option<f64>| -> Vec<Option<f64>> {
        g.iter().map(|f| of(std::slice::from_ref(f))).collect()
    };
    let l_cancels = |ok: Option<bool>| {
        move |f: &GameFacts| {
            let all = f.attempts.iter().filter(|a| a.check == L_CANCEL);
            all.filter(|a| ok.is_none_or(|ok| a.success == ok)).count()
        }
    };
    let won = |f: &GameFacts, won: bool| {
        let decided = f.openings.iter().filter_map(neutral::Opening::winner);
        decided.filter(|&w| (w == f.info.port) == won).count()
    };
    let own = |f: &GameFacts| {
        let mistakes = f
            .verdicts
            .iter()
            .filter(|v| [EXECUTION, DECISION].contains(&v.class.as_str()));
        mistakes.count()
    };
    let all = [
        ("Punished for a mistake", "", each(&|g| Some(sum(g, own) as f64))),
        (
            "L-cancels",
            "%",
            each(&|g| percent(sum(g, l_cancels(Some(true))), sum(g, l_cancels(None)))),
        ),
        (
            "Neutral won",
            "%",
            each(&|g| {
                let (w, l) = (sum(g, |f| won(f, true)), sum(g, |f| won(f, false)));
                percent(w, w + l)
            }),
        ),
        ("Damage per punish", "%", each(&mean_damage)),
    ];
    all.into_iter()
        .map(|(name, unit, points)| Trend { name, unit, points })
        .collect()
}
