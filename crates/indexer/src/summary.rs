//! Turning a replay's [`Overview`] into the library's [`ReplaySummary`]: players, winner, stock
//! difference, match mode, date.

use svr_core::types::{DamageKind, GameEndKind, MatchMode, PlayerSummary, ReplaySummary};
use svr_replay::peppi::game::PlayerType;
use svr_replay::{Damage, EndMethod, GameEnd, Overview, PortEnd};

/// One player as the winner rules see them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Side {
    pub port: u8,
    pub team: Option<u8>,
    /// End state; `None` when the replay has none (ended before the first complete frame).
    pub end: Option<PortEnd>,
}

/// The winners' ports, following slippi-js 9.1.3 `getWinners`:
/// 1. LRAS / unresolved: in a 1v1 the player who didn't quit wins; otherwise nobody.
/// 2. Everybody at 0 stocks: a draw.
/// 3. Timeout, or no Game End at all: more stocks wins, then lower percent (teams: totals per team).
/// 4. Otherwise the Game End placements (teams: the whole team of the first place).
///
/// Two deliberate extensions, both for files slippi-js gives no winner: a KO without placements
/// (Slippi before 3.13) uses rule 3, and a missing end state doesn't count as "all at 0 stocks".
pub fn winners(end: Option<&GameEnd>, sides: &[Side], is_teams: bool) -> Vec<u8> {
    let method = end.map(|e| e.method);
    if let Some(EndMethod::NoContest | EndMethod::Unresolved) = method {
        let quitter = end.and_then(|e| e.lras_initiator);
        return match (quitter, sides) {
            (Some(q), [a, b]) if a.port == q => vec![b.port],
            (Some(q), [a, b]) if b.port == q => vec![a.port],
            _ => Vec::new(),
        };
    }
    let active: Vec<(Side, PortEnd)> = sides.iter().filter_map(|s| s.end.map(|e| (*s, e))).collect();
    if !active.is_empty() && active.iter().all(|(_, e)| e.stocks == 0) {
        return Vec::new();
    }
    let placements = end.and_then(|e| e.placements.as_ref()).filter(|p| !p.is_empty());
    let by_last_frame = match method {
        None | Some(EndMethod::Time) => true,
        Some(EndMethod::Game) => placements.is_none(),
        _ => false,
    };
    if by_last_frame && active.len() >= 2 {
        return if is_teams {
            team_winners(&active)
        } else {
            ffa_winners(&active)
        };
    }
    if let Some(placements) = placements {
        let Some(&(first, _)) = placements.iter().find(|(_, place)| *place == 0) else {
            return Vec::new();
        };
        let team_of = |port: u8| sides.iter().find(|s| s.port == port).and_then(|s| s.team);
        if is_teams && let Some(team) = team_of(first) {
            return placements
                .iter()
                .filter(|(port, _)| team_of(*port) == Some(team))
                .map(|(port, _)| *port)
                .collect();
        }
        return vec![first];
    }
    Vec::new()
}

/// How the game ended. "Resolved" (3) is a normal finish: Slippi writes it for team games that
/// ended by elimination, and before 2.0 for every finished game; the winners come from placements.
fn end_kind(end: Option<&GameEnd>) -> GameEndKind {
    match end.map(|e| (e.method, e.lras_initiator)) {
        None => GameEndKind::Unfinished,
        Some((EndMethod::Game | EndMethod::Resolved, _)) => GameEndKind::Ko,
        Some((EndMethod::Time, _)) => GameEndKind::Time,
        Some((EndMethod::NoContest, quitter)) => GameEndKind::Quit { quitter },
        Some((EndMethod::Unresolved, _)) => GameEndKind::Other { method: 0 },
        Some((EndMethod::Unknown(m), _)) => GameEndKind::Other { method: m },
    }
}

/// Better = more stocks, then lower percent.
fn better(a: (u32, f32), b: (u32, f32)) -> std::cmp::Ordering {
    b.0.cmp(&a.0).then(a.1.total_cmp(&b.1))
}

fn ffa_winners(active: &[(Side, PortEnd)]) -> Vec<u8> {
    let key = |e: &PortEnd| (u32::from(e.stocks), e.percent);
    let Some(top) = active.iter().map(|(_, e)| key(e)).min_by(|a, b| better(*a, *b)) else {
        return Vec::new();
    };
    let mut w: Vec<u8> = active
        .iter()
        .filter(|(_, e)| key(e) == top)
        .map(|(s, _)| s.port)
        .collect();
    w.sort_unstable();
    w
}

/// A team, its (stocks, percent) totals and its players' ports.
type TeamTotal = (Option<u8>, (u32, f32), Vec<u8>);

/// Totals per team, in order of each team's first player (slippi-js keeps insertion order).
fn team_totals(active: &[(Side, PortEnd)]) -> Vec<TeamTotal> {
    let mut teams: Vec<TeamTotal> = Vec::new();
    for (s, e) in active {
        match teams.iter_mut().find(|t| t.0 == s.team) {
            Some(t) => {
                t.1.0 += u32::from(e.stocks);
                t.1.1 += e.percent;
                t.2.push(s.port);
            }
            None => teams.push((s.team, (u32::from(e.stocks), e.percent), vec![s.port])),
        }
    }
    teams
}

fn team_winners(active: &[(Side, PortEnd)]) -> Vec<u8> {
    let mut teams = team_totals(active);
    // Stable sort: on a full tie the earlier team wins, as in slippi-js.
    teams.sort_by(|a, b| better(a.1, b.1));
    let mut w = teams.into_iter().next().map(|t| t.2).unwrap_or_default();
    w.sort_unstable();
    w
}

/// Stocks left on the winning side minus the best other side (teams: summed per team).
pub fn stock_diff(winners: &[u8], sides: &[Side], is_teams: bool) -> Option<i8> {
    if winners.is_empty() {
        return None;
    }
    let mut win = 0i32;
    let mut others: Vec<(Option<u8>, i32)> = Vec::new();
    for s in sides {
        let stocks = i32::from(s.end?.stocks);
        if winners.contains(&s.port) {
            win += stocks;
        } else {
            // In FFA every player is their own side.
            let key = if is_teams { s.team } else { Some(s.port) };
            match others.iter_mut().find(|o| o.0 == key) {
                Some(o) => o.1 += stocks,
                None => others.push((key, stocks)),
            }
        }
    }
    let best_other = others.iter().map(|o| o.1).max()?;
    i8::try_from(win - best_other).ok()
}

/// Slippi Online match ids look like `mode.ranked-2026-11-20T21:58:41.72Z-0`.
pub fn match_mode(match_id: Option<&str>) -> MatchMode {
    let Some(id) = match_id.filter(|id| !id.is_empty()) else {
        return MatchMode::Offline;
    };
    let mode = id.split('-').next().unwrap_or(id);
    match mode.strip_prefix("mode.").unwrap_or(mode) {
        "ranked" => MatchMode::Ranked,
        "unranked" => MatchMode::Unranked,
        "direct" => MatchMode::Direct,
        "teams" => MatchMode::Teams,
        other => MatchMode::OtherOnline(other.to_string()),
    }
}

/// Days from 1970-01-01 to a civil date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Parse Slippi's `startAt` (`2026-11-20T22:03:13Z`, also with fractions or a `+01:00` offset;
/// very old replays have no zone and are taken as UTC) into ms since the Unix epoch.
pub fn parse_timestamp_ms(s: &str) -> Option<i64> {
    let b = s.trim().as_bytes();
    let num = |r: std::ops::Range<usize>| -> Option<i64> {
        let part = b.get(r)?;
        if part.is_empty() || !part.iter().all(u8::is_ascii_digit) {
            return None;
        }
        std::str::from_utf8(part).ok()?.parse().ok()
    };
    if b.len() < 19
        || b[4] != b'-'
        || b[7] != b'-'
        || !matches!(b[10], b'T' | b' ')
        || b[13] != b':'
        || b[16] != b':'
    {
        return None;
    }
    let (y, mo, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (h, mi, sec) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    let mut i = 19;
    let mut ms = 0;
    if b.get(i) == Some(&b'.') {
        let start = i + 1;
        i = start;
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        let frac = std::str::from_utf8(&b[start..i]).ok()?;
        let padded = format!("{:0<3}", &frac[..frac.len().min(3)]);
        ms = padded.parse::<i64>().ok()?;
    }
    let offset_min = match b.get(i) {
        None | Some(b'Z' | b'z') => 0,
        Some(sign @ (b'+' | b'-')) => {
            let oh = num(i + 1..i + 3)?;
            let om = match b.get(i + 3) {
                Some(b':') => num(i + 4..i + 6)?,
                _ => num(i + 3..i + 5)?,
            };
            let m = oh * 60 + om;
            if *sign == b'-' { -m } else { m }
        }
        Some(_) => return None,
    };
    let secs = days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + sec - offset_min * 60;
    Some(secs * 1000 + ms)
}

fn non_empty(s: String) -> Option<String> {
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// A name from the metadata (`players.<port>.names.netplay` / `.code`), for replays from before
/// Slippi wrote them into the Game Start (v3.9).
fn metadata_name(o: &Overview, port: u8, key: &str) -> Option<String> {
    let m = o.summary.metadata.as_ref()?;
    let s = m
        .get("players")?
        .get(port.to_string())?
        .get("names")?
        .get(key)?
        .as_str()?;
    non_empty(s.to_string())
}

pub fn summarize(o: &Overview) -> ReplaySummary {
    let start = &o.summary.start;
    let players: Vec<PlayerSummary> = start
        .players
        .iter()
        .map(|p| {
            let port = p.port as u8;
            let end = o.final_state.get(port as usize).copied().flatten();
            let netplay = p.netplay.as_ref();
            PlayerSummary {
                port,
                character: p.character,
                costume: p.costume,
                cpu: matches!(p.r#type, PlayerType::Cpu),
                team: p.team.map(|t| t.color),
                display_name: netplay
                    .and_then(|n| non_empty(n.name.to_normalized()))
                    .or_else(|| metadata_name(o, port, "netplay")),
                connect_code: netplay
                    .and_then(|n| non_empty(n.code.to_normalized()))
                    .or_else(|| metadata_name(o, port, "code")),
                name_tag: p.name_tag.as_ref().and_then(|t| non_empty(t.to_normalized())),
                final_stocks: end.map(|e| e.stocks),
                final_percent: end.map(|e| e.percent),
            }
        })
        .collect();
    let sides: Vec<Side> = players
        .iter()
        .map(|p| Side {
            port: p.port,
            team: p.team,
            end: o.final_state.get(p.port as usize).copied().flatten(),
        })
        .collect();
    let end = o.summary.end.as_ref();
    let winners = winners(end, &sides, start.is_teams);
    let stock_diff = stock_diff(&winners, &sides, start.is_teams);
    let end_kind = end_kind(end);
    let played_at_ms = o
        .summary
        .metadata
        .as_ref()
        .and_then(|m| m.get("startAt"))
        .and_then(|v| v.as_str())
        .and_then(parse_timestamp_ms);
    let v = start.slippi.version;
    ReplaySummary {
        played_at_ms,
        stage: start.stage,
        last_frame: o.last_frame,
        is_teams: start.is_teams,
        players,
        end: end_kind,
        winners,
        stock_diff,
        version: format!("{}.{}.{}", v.0, v.1, v.2),
        mode: match_mode(start.r#match.as_ref().map(|m| m.id.as_str())),
        damaged: o.summary.report.damage.as_ref().map(|d| match d {
            Damage::Truncated { .. } => DamageKind::Truncated,
            Damage::Corrupt { .. } => DamageKind::Corrupt,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn side(port: u8, team: Option<u8>, stocks: u8, percent: f32) -> Side {
        Side {
            port,
            team,
            end: Some(PortEnd { stocks, percent }),
        }
    }

    fn end(method: EndMethod, lras: Option<u8>, placements: Option<Vec<(u8, u8)>>) -> GameEnd {
        GameEnd {
            method,
            lras_initiator: lras,
            placements,
        }
    }

    #[test]
    fn lras_in_1v1_makes_the_other_player_win() {
        let sides = [side(0, None, 1, 80.0), side(3, None, 4, 0.0)];
        let e = end(EndMethod::NoContest, Some(3), None);
        assert_eq!(winners(Some(&e), &sides, false), [0]);
        assert_eq!(stock_diff(&[0], &sides, false), Some(-3));
        // Unknown quitter, or more than two players: nobody.
        assert!(winners(Some(&end(EndMethod::NoContest, None, None)), &sides, false).is_empty());
        let four = [sides[0], sides[1], side(1, None, 4, 0.0), side(2, None, 4, 0.0)];
        assert!(winners(Some(&e), &four, false).is_empty());
    }

    #[test]
    fn timeout_and_unfinished_games_compare_stocks_then_percent() {
        let sides = [side(0, None, 3, 51.16), side(1, None, 3, 0.0)];
        assert_eq!(
            winners(Some(&end(EndMethod::Time, None, None)), &sides, false),
            [1]
        );
        assert_eq!(winners(None, &sides, false), [1]);
        let sides = [side(0, None, 2, 0.0), side(1, None, 3, 150.0)];
        assert_eq!(winners(None, &sides, false), [1]);
        // A full tie is a draw: both are "winners" in slippi-js' FFA rule.
        let tie = [side(0, None, 2, 10.0), side(1, None, 2, 10.0)];
        assert_eq!(winners(None, &tie, false), [0, 1]);
    }

    #[test]
    fn everyone_at_zero_stocks_is_a_draw() {
        let sides = [side(0, None, 0, 10.0), side(1, None, 0, 50.0)];
        assert!(
            winners(
                Some(&end(EndMethod::Game, None, Some(vec![(0, 0), (1, 1)]))),
                &sides,
                false
            )
            .is_empty()
        );
    }

    #[test]
    fn ko_uses_placements_or_the_last_frame_before_3_13() {
        let sides = [side(0, None, 0, 60.0), side(1, None, 3, 0.0)];
        let with = end(EndMethod::Game, None, Some(vec![(0, 1), (1, 0)]));
        assert_eq!(winners(Some(&with), &sides, false), [1]);
        assert_eq!(stock_diff(&[1], &sides, false), Some(3));
        let without = end(EndMethod::Game, None, None);
        assert_eq!(winners(Some(&without), &sides, false), [1]);
        assert_eq!(end_kind(Some(&with)), GameEndKind::Ko);
        assert_eq!(
            end_kind(Some(&end(EndMethod::Resolved, None, None))),
            GameEndKind::Ko
        );
        assert_eq!(
            end_kind(Some(&end(EndMethod::NoContest, Some(1), None))),
            GameEndKind::Quit { quitter: Some(1) }
        );
        assert_eq!(end_kind(None), GameEndKind::Unfinished);
        // Unknown methods go by placements, like slippi-js.
        let odd = end(EndMethod::Unknown(9), None, Some(vec![(0, 0), (1, 1)]));
        assert_eq!(winners(Some(&odd), &sides, false), [0]);
    }

    #[test]
    fn teams_win_together() {
        let sides = [
            side(0, Some(0), 2, 30.0),
            side(1, Some(1), 0, 90.0),
            side(2, Some(0), 1, 10.0),
            side(3, Some(1), 1, 0.0),
        ];
        assert_eq!(
            winners(Some(&end(EndMethod::Time, None, None)), &sides, true),
            [0, 2]
        );
        assert_eq!(stock_diff(&[0, 2], &sides, true), Some(2));
        let placed = end(EndMethod::Game, None, Some(vec![(0, 1), (1, 3), (2, 0), (3, 2)]));
        assert_eq!(winners(Some(&placed), &sides, true), [0, 2]);
    }

    #[test]
    fn match_modes() {
        assert_eq!(
            match_mode(Some("mode.ranked-2026-01-01T00:00:00.00Z-0")),
            MatchMode::Ranked
        );
        assert_eq!(match_mode(Some("mode.unranked-2026")), MatchMode::Unranked);
        assert_eq!(
            match_mode(Some("mode.direct-2026-11-20T21:58:41.72Z-0-v3")),
            MatchMode::Direct
        );
        assert_eq!(match_mode(Some("mode.teams-2026")), MatchMode::Teams);
        assert_eq!(
            match_mode(Some("mode.fun-2026")),
            MatchMode::OtherOnline("fun".into())
        );
        assert_eq!(match_mode(Some("")), MatchMode::Offline);
        assert_eq!(match_mode(None), MatchMode::Offline);
    }

    #[test]
    fn timestamps() {
        assert_eq!(parse_timestamp_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_timestamp_ms("2026-11-20T22:03:13Z"),
            Some(1_795_212_193_000)
        );
        assert_eq!(
            parse_timestamp_ms("2026-11-20T22:03:13.5Z"),
            Some(1_795_212_193_500)
        );
        assert_eq!(
            parse_timestamp_ms("2026-11-20T23:03:13+01:00"),
            Some(1_795_212_193_000)
        );
        assert_eq!(
            parse_timestamp_ms("2026-11-20T21:03:13-0100"),
            Some(1_795_212_193_000)
        );
        assert_eq!(parse_timestamp_ms("2019-01-26T18:33:09"), Some(1_548_527_589_000));
        assert_eq!(parse_timestamp_ms("2000-02-29T00:00:00Z"), Some(951_782_400_000));
        for bad in [
            "",
            "yesterday",
            "2026-13-01T00:00:00Z",
            "2026-11-20T22:03:13Q",
            "2026-1x-20T22:03:13Z",
        ] {
            assert_eq!(parse_timestamp_ms(bad), None, "{bad}");
        }
    }
}
