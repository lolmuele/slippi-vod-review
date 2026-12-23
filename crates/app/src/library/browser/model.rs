//! The browser's pure logic: one display [`Row`] per library entry (built when the entry
//! arrives, so the list never formats text while scrolling), [`Filter`]s, the player
//! perspective (win/loss and stock difference seen from a filtered player), and sorting.

use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use std::cmp::Ordering;
use std::path::Path;
use svr_core::consts::{FIRST_PLAYABLE_FRAME, FPS};
use svr_core::melee::{character_name, character_short_name, stage_name, stage_short_name};
use svr_core::types::{GameEndKind, LibraryEntry, MatchMode, ReplaySummary};

/// One library entry, with everything the list shows already formatted.
#[derive(Clone, Debug)]
pub struct Row {
    pub entry: LibraryEntry,
    /// When the game was played (metadata), or the file's mtime if the replay has no date.
    pub date_ms: i64,
    pub date_from_file: bool,
    pub date: String,
    pub stage_name: String,
    pub players: Vec<PlayerCell>,
    /// Frames from the first playable frame to the last one.
    pub frames: Option<i32>,
    pub duration: String,
    /// Parent folder, with the home folder shortened to `~`.
    pub folder: String,
    pub file_name: String,
    players_key: String,
    /// Lower-case text that free-text search looks in.
    search: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PlayerCell {
    pub port: u8,
    pub character: u8,
    pub team: Option<u8>,
    pub cpu: bool,
    /// `Name (CODE#123)` online, the name tag offline, `CPU` for computer players; may be empty.
    pub label: String,
    name_lc: String,
    code_lc: String,
    tag_lc: String,
}

impl PlayerCell {
    pub fn character_short(&self) -> &'static str {
        character_short_name(self.character)
    }
}

impl Row {
    pub fn new(entry: LibraryEntry, tz: &TimeZone, home: Option<&Path>) -> Self {
        let summary = entry.replay.as_ref().ok();
        let played = summary.and_then(|s| s.played_at_ms);
        let date_ms = played.unwrap_or(entry.mtime_ms);
        let date = Timestamp::from_millisecond(date_ms)
            .map(|t| {
                t.to_zoned_datetime(tz.clone())
                    .strftime("%Y-%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_default();
        let stage_name = summary
            .map(|s| stage_short_name(s.stage).map_or_else(|| format!("Stage {}", s.stage), str::to_string))
            .unwrap_or_default();
        let players: Vec<PlayerCell> = summary
            .map(|s| s.players.iter().map(player_cell).collect())
            .unwrap_or_default();
        let frames = summary
            .and_then(|s| s.last_frame)
            .map(|f| (f - FIRST_PLAYABLE_FRAME + 1).max(0));
        let duration = frames.map(format_duration).unwrap_or_default();
        let folder = entry
            .path
            .parent()
            .map(|p| shorten_home(p, home))
            .unwrap_or_default();
        let file_name = entry
            .path
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        let players_key = players
            .iter()
            .map(|p| {
                format!(
                    "{} {}",
                    p.label.to_lowercase(),
                    p.character_short().to_lowercase()
                )
            })
            .collect::<Vec<_>>()
            .join(" ");

        let mut search = String::new();
        for part in [&date, &stage_name, &folder, &file_name] {
            search.push_str(&part.to_lowercase());
            search.push('\n');
        }
        if let Some(s) = summary {
            if let Some(name) = stage_name_full(s) {
                search.push_str(&name.to_lowercase());
                search.push('\n');
            }
            search.push_str(&s.version);
            search.push('\n');
        }
        for p in &players {
            for part in [&p.name_lc, &p.code_lc, &p.tag_lc] {
                search.push_str(part);
                search.push('\n');
            }
            search.push_str(&character_name(p.character).to_lowercase());
            search.push('\n');
            search.push_str(&p.character_short().to_lowercase());
            search.push('\n');
        }
        let mut row = Self {
            entry,
            date_ms,
            date_from_file: played.is_none(),
            date,
            stage_name,
            players,
            frames,
            duration,
            folder,
            file_name,
            players_key,
            search,
        };
        // Results are searchable too ("lras", "time", "unfinished", "incomplete").
        let mut extra = row.result_text(None).to_lowercase();
        if row.summary().is_some_and(|s| s.damaged.is_some()) {
            extra.push_str("\nincomplete");
        }
        row.search.push_str(&extra);
        row
    }

    pub fn summary(&self) -> Option<&ReplaySummary> {
        self.entry.replay.as_ref().ok()
    }

    /// One line about the replay for the status bar, e.g.
    /// `Game_1.slp · Slippi 3.19.1 · ranked · Fox 0 stocks 120% vs Marth 2 stocks 35%`.
    pub fn status_line(&self) -> String {
        let Some(s) = self.summary() else {
            return match &self.entry.replay {
                Err(e) => format!("{} · unreadable: {e}", self.file_name),
                Ok(_) => self.file_name.clone(),
            };
        };
        let mode = match &s.mode {
            MatchMode::Ranked => "ranked".to_string(),
            MatchMode::Unranked => "unranked".to_string(),
            MatchMode::Direct => "direct".to_string(),
            MatchMode::Teams => "online teams".to_string(),
            MatchMode::OtherOnline(m) => format!("online ({m})"),
            MatchMode::Offline => "offline".to_string(),
        };
        let players: Vec<String> = s
            .players
            .iter()
            .map(|p| {
                let mut t = character_short_name(p.character).to_string();
                if let Some(st) = p.final_stocks {
                    t += &format!(" {st} stock{}", if st == 1 { "" } else { "s" });
                }
                if let Some(pc) = p.final_percent {
                    t += &format!(" {pc:.0}%");
                }
                t
            })
            .collect();
        format!(
            "{} · Slippi {} · {mode} · {}",
            self.file_name,
            s.version,
            players.join(" vs ")
        )
    }

    /// The players grouped into sides (teams, or one player each), the `focus` player's side
    /// first, otherwise in port order.
    pub fn sides(&self, focus: Option<u8>) -> Vec<Vec<&PlayerCell>> {
        let mut sides: Vec<Vec<&PlayerCell>> = Vec::new();
        let teams = self.summary().is_some_and(|s| s.is_teams);
        for p in &self.players {
            match sides
                .iter_mut()
                .find(|side| teams && p.team.is_some() && side[0].team == p.team)
            {
                Some(side) => side.push(p),
                None => sides.push(vec![p]),
            }
        }
        if let Some(f) = focus
            && let Some(i) = sides.iter().position(|side| side.iter().any(|p| p.port == f))
        {
            let side = sides.remove(i);
            sides.insert(0, side);
        }
        sides
    }

    pub fn is_winner(&self, port: u8) -> bool {
        self.summary().is_some_and(|s| s.winners.contains(&port))
    }

    /// Win or loss of `focus`; `None` without a winner or when `focus` tied for first.
    pub fn outcome(&self, focus: u8) -> Option<bool> {
        let s = self.summary()?;
        let won = s.winners.contains(&focus);
        match (s.winners.is_empty(), won && self.is_tie()) {
            (true, _) | (_, true) => None,
            _ => Some(won),
        }
    }

    /// Several winners without teams: they tied (e.g. same stocks and percent at the end).
    pub fn is_tie(&self) -> bool {
        self.summary().is_some_and(|s| !s.is_teams && s.winners.len() > 1)
    }

    /// Stock difference as shown: the winner's, or seen from `focus` (negative on a loss).
    pub fn stock_diff(&self, focus: Option<u8>) -> Option<i8> {
        let d = self.summary()?.stock_diff?;
        match focus.and_then(|f| self.outcome(f)) {
            Some(false) => Some(d.saturating_neg()),
            _ => Some(d),
        }
    }

    /// The result column: who won and how the game ended. With a `focus` player, "Win"/"Loss".
    pub fn result_text(&self, focus: Option<u8>) -> String {
        let Some(s) = self.summary() else {
            return "unreadable".into();
        };
        let how = match &s.end {
            GameEndKind::Ko => None,
            GameEndKind::Time => Some("time".to_string()),
            GameEndKind::Quit { quitter: Some(q) } => Some(format!("LRAS by P{}", q + 1)),
            GameEndKind::Quit { quitter: None } => Some("LRAS".to_string()),
            GameEndKind::Unfinished => Some("unfinished".to_string()),
            GameEndKind::Other { method } => Some(format!("ended ({method})")),
        };
        let who = match focus.and_then(|f| self.outcome(f)) {
            Some(true) => "Win".to_string(),
            Some(false) => "Loss".to_string(),
            None if s.winners.is_empty() => match s.end {
                GameEndKind::Unfinished | GameEndKind::Quit { .. } => "No contest".to_string(),
                _ => "Draw".to_string(),
            },
            None if self.is_tie() => {
                let names: Vec<String> = s.winners.iter().map(|w| format!("P{}", w + 1)).collect();
                format!("Tie {}", names.join(" & "))
            }
            None if s.is_teams => {
                let names: Vec<String> = s.winners.iter().map(|w| format!("P{}", w + 1)).collect();
                names.join(" & ")
            }
            None => {
                let w = s.winners[0];
                let ch = self
                    .players
                    .iter()
                    .find(|p| p.port == w)
                    .map_or("", |p| p.character_short());
                format!("P{} {ch}", w + 1)
            }
        };
        match how {
            Some(how) => format!("{who} · {how}"),
            None => who,
        }
    }
}

fn stage_name_full(s: &ReplaySummary) -> Option<&'static str> {
    stage_name(s.stage)
}

fn player_cell(p: &svr_core::types::PlayerSummary) -> PlayerCell {
    let name = p.display_name.clone().unwrap_or_default();
    let code = p.connect_code.clone().unwrap_or_default();
    let tag = p.name_tag.clone().unwrap_or_default();
    let label = match (name.is_empty(), code.is_empty()) {
        (false, false) => format!("{name} ({code})"),
        (false, true) => name.clone(),
        (true, false) => code.clone(),
        (true, true) if !tag.is_empty() => tag.clone(),
        _ if p.cpu => "CPU".to_string(),
        _ => String::new(),
    };
    PlayerCell {
        port: p.port,
        character: p.character,
        team: p.team,
        cpu: p.cpu,
        label,
        name_lc: name.to_lowercase(),
        code_lc: code.to_lowercase(),
        tag_lc: tag.to_lowercase(),
    }
}

/// `m:ss` for a number of frames.
pub fn format_duration(frames: i32) -> String {
    let secs = frames.max(0) / FPS;
    format!("{}:{:02}", secs / 60, secs % 60)
}

fn shorten_home(p: &Path, home: Option<&Path>) -> String {
    if let Some(home) = home
        && let Ok(rest) = p.strip_prefix(home)
    {
        let sep = std::path::MAIN_SEPARATOR;
        return if rest.as_os_str().is_empty() {
            "~".to_string()
        } else {
            format!("~{sep}{}", rest.display())
        };
    }
    p.display().to_string()
}

/// What the user typed and picked in the filter bar.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filter {
    /// Free text: every word must appear somewhere (names, codes, characters, stage, file, folder).
    pub search: String,
    /// A connect code (`ABC#123`, matched exactly) or part of a name, code or name tag; several of them with
    /// `|` between (10.2).
    pub player: String,
    /// External character id; with `player` set, that player must be on this character.
    pub character: Option<u8>,
    pub stage: Option<u16>,
    /// `YYYY`, `YYYY-MM` or `YYYY-MM-DD`, inclusive on both ends; empty = open.
    pub from: String,
    pub to: String,
    /// Hide games shorter than [`SHORT_GAME_FRAMES`] (unreadable files and files without a
    /// length stay visible).
    pub hide_short: bool,
}

/// 30 seconds: shorter games are mostly handwarmers and quick quits.
pub const SHORT_GAME_FRAMES: i32 = 30 * FPS;

#[derive(Clone, Debug, PartialEq, Eq)]
enum PlayerQuery {
    Code(String),
    Text(String),
}

/// A [`Filter`] parsed once per change, for checking thousands of rows.
#[derive(Clone, Debug)]
pub struct CompiledFilter {
    terms: Vec<String>,
    /// Any of these; none: any player.
    player: Vec<PlayerQuery>,
    character: Option<u8>,
    stage: Option<u16>,
    from_ms: Option<i64>,
    to_ms: Option<i64>,
    hide_short: bool,
}

/// Which date fields couldn't be read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DateErrors {
    pub from: bool,
    pub to: bool,
}

impl Filter {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn compile(&self, tz: &TimeZone) -> (CompiledFilter, DateErrors) {
        let player = self
            .player
            .split(svr_core::students::OR)
            .map(|p| p.trim().to_lowercase())
            .filter(|p| !p.is_empty())
            .map(|p| match p.contains('#') {
                true => PlayerQuery::Code(p),
                false => PlayerQuery::Text(p),
            })
            .collect();
        let from = parse_period(&self.from, tz);
        let to = parse_period(&self.to, tz);
        let errors = DateErrors {
            from: from.is_err(),
            to: to.is_err(),
        };
        let compiled = CompiledFilter {
            terms: self.search.split_whitespace().map(str::to_lowercase).collect(),
            player,
            character: self.character,
            stage: self.stage,
            from_ms: from.ok().flatten().map(|(start, _)| start),
            to_ms: to.ok().flatten().map(|(_, end)| end),
            hide_short: self.hide_short,
        };
        (compiled, errors)
    }
}

/// `YYYY`, `YYYY-MM` or `YYYY-MM-DD` → `[start, end)` in ms, in `tz`. Empty → `Ok(None)`.
pub fn parse_period(s: &str, tz: &TimeZone) -> Result<Option<(i64, i64)>, ()> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    let parts: Vec<&str> = s.split(['-', '.', '/']).collect();
    let num = |i: usize| -> Result<i16, ()> {
        let p = parts.get(i).ok_or(())?;
        if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
            return Err(());
        }
        p.parse().map_err(|_| ())
    };
    let year = num(0)?;
    if !(1000..=9999).contains(&year) {
        return Err(());
    }
    let (start, end) = match parts.len() {
        1 => {
            let start = Date::new(year, 1, 1).map_err(|_| ())?;
            (start, Date::new(year + 1, 1, 1).map_err(|_| ())?)
        }
        2 => {
            let start = Date::new(year, i8::try_from(num(1)?).map_err(|_| ())?, 1).map_err(|_| ())?;
            (start, start.last_of_month().tomorrow().map_err(|_| ())?)
        }
        3 => {
            let month = i8::try_from(num(1)?).map_err(|_| ())?;
            let day = i8::try_from(num(2)?).map_err(|_| ())?;
            let start = Date::new(year, month, day).map_err(|_| ())?;
            (start, start.tomorrow().map_err(|_| ())?)
        }
        _ => return Err(()),
    };
    let ms = |d: Date| -> Result<i64, ()> {
        Ok(d.to_zoned_datetime(tz.clone())
            .map_err(|_| ())?
            .timestamp()
            .as_millisecond())
    };
    Ok(Some((ms(start)?, ms(end)?)))
}

impl CompiledFilter {
    fn player_matches(&self, p: &PlayerCell) -> bool {
        let who = |q: &PlayerQuery| match q {
            PlayerQuery::Code(c) => p.code_lc == *c,
            PlayerQuery::Text(t) => p.name_lc.contains(t) || p.code_lc.contains(t) || p.tag_lc.contains(t),
        };
        (self.player.is_empty() || self.player.iter().any(who))
            && self.character.is_none_or(|c| p.character == c)
    }

    /// `None` if the row is filtered out; otherwise the focus player (the single player the
    /// player filter picked, whose perspective the result and stock difference are shown from).
    pub fn check(&self, row: &Row) -> Option<Option<u8>> {
        if let Some(from) = self.from_ms
            && row.date_ms < from
        {
            return None;
        }
        if let Some(to) = self.to_ms
            && row.date_ms >= to
        {
            return None;
        }
        if self.hide_short && row.frames.is_some_and(|f| f < SHORT_GAME_FRAMES) {
            return None;
        }
        if !self.terms.iter().all(|t| row.search.contains(t.as_str())) {
            return None;
        }
        let summary = row.summary();
        if let Some(stage) = self.stage
            && summary.is_none_or(|s| s.stage != stage)
        {
            return None;
        }
        if self.player.is_empty() && self.character.is_none() {
            return Some(None);
        }
        let mut matched = row.players.iter().filter(|p| self.player_matches(p));
        let first = matched.next()?;
        let only_one = matched.next().is_none();
        Some((!self.player.is_empty() && only_one).then_some(first.port))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Date,
    Stage,
    Players,
    Result,
    Stocks,
    Duration,
    Folder,
}

impl Column {
    pub const ALL: [Column; 7] = [
        Column::Date,
        Column::Stage,
        Column::Players,
        Column::Result,
        Column::Stocks,
        Column::Duration,
        Column::Folder,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Column::Date => "Date",
            Column::Stage => "Stage",
            Column::Players => "Players",
            Column::Result => "Result",
            Column::Stocks => "Stocks",
            Column::Duration => "Length",
            Column::Folder => "Folder",
        }
    }

    /// What the column shows, for somebody new to it.
    pub fn explained(self) -> &'static str {
        match self {
            Column::Date => "When the game was played (grey: when the file was written)",
            Column::Stage => "The stage",
            Column::Players => "Character, name and connect code; the winner is green",
            Column::Result => "Who won, and how the game ended if not by the last stock",
            Column::Stocks => {
                "How many stocks the winner had left, less the loser's. With a player filtered: from their side"
            }
            Column::Duration => "How long the game took",
            Column::Folder => "The folder the replay is in",
        }
    }

    /// Clicking a header sorts this way first: newest, longest and biggest first.
    pub fn descending_first(self) -> bool {
        matches!(
            self,
            Column::Date | Column::Stocks | Column::Duration | Column::Result
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort {
    pub column: Column,
    pub descending: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Self {
            column: Column::Date,
            descending: true,
        }
    }
}

/// One visible line of the list: an index into the library's rows and its focus player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewItem {
    pub row: usize,
    pub focus: Option<u8>,
}

/// Sort key of the result column: wins, then games with a winner (by port), then the rest.
fn result_key(row: &Row, focus: Option<u8>) -> (u8, u8) {
    match (focus.and_then(|f| row.outcome(f)), row.summary()) {
        (Some(true), _) => (3, 0),
        (Some(false), _) => (1, 0),
        (None, Some(s)) if !s.winners.is_empty() => (2, 4 - s.winners[0].min(3)),
        (None, Some(_)) => (0, 1),
        (None, None) => (0, 0),
    }
}

fn compare(rows: &[Row], a: &ViewItem, b: &ViewItem, column: Column) -> Ordering {
    let (ra, rb) = (&rows[a.row], &rows[b.row]);
    match column {
        Column::Date => ra.date_ms.cmp(&rb.date_ms),
        Column::Stage => ra.stage_name.cmp(&rb.stage_name),
        Column::Players => ra.players_key.cmp(&rb.players_key),
        Column::Result => result_key(ra, a.focus).cmp(&result_key(rb, b.focus)),
        Column::Stocks => ra.stock_diff(a.focus).cmp(&rb.stock_diff(b.focus)),
        Column::Duration => ra.frames.cmp(&rb.frames),
        Column::Folder => ra.folder.cmp(&rb.folder),
    }
}

/// Rows without a value in the sorted column go last in either direction.
fn missing(row: &Row, item: &ViewItem, column: Column) -> bool {
    match column {
        Column::Stocks => row.stock_diff(item.focus).is_none(),
        Column::Duration => row.frames.is_none(),
        Column::Result | Column::Stage | Column::Players => row.summary().is_none(),
        Column::Date | Column::Folder => false,
    }
}

/// The filtered, sorted list. Ties are broken by date (newest first), then path.
pub fn build_view(rows: &[Row], filter: &CompiledFilter, sort: Sort) -> Vec<ViewItem> {
    let mut view: Vec<ViewItem> = rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| filter.check(r).map(|focus| ViewItem { row: i, focus }))
        .collect();
    view.sort_by(|a, b| {
        let missing_a = missing(&rows[a.row], a, sort.column);
        let missing_b = missing(&rows[b.row], b, sort.column);
        let primary = compare(rows, a, b, sort.column);
        let primary = if sort.descending {
            primary.reverse()
        } else {
            primary
        };
        missing_a
            .cmp(&missing_b)
            .then(primary)
            .then_with(|| rows[b.row].date_ms.cmp(&rows[a.row].date_ms))
            .then_with(|| rows[a.row].entry.path.cmp(&rows[b.row].entry.path))
    });
    view
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use svr_core::types::PlayerSummary;

    pub fn player(port: u8, character: u8, code: Option<&str>) -> PlayerSummary {
        PlayerSummary {
            port,
            character,
            costume: 0,
            cpu: false,
            team: None,
            display_name: code.map(|c| format!("Name{}", &c[..c.find('#').unwrap_or(0)])),
            connect_code: code.map(str::to_string),
            name_tag: None,
            final_stocks: Some(0),
            final_percent: Some(0.0),
        }
    }

    pub fn summary(players: Vec<PlayerSummary>, winners: Vec<u8>, diff: Option<i8>) -> ReplaySummary {
        ReplaySummary {
            played_at_ms: Some(1_764_590_400_000), // 2025-12-01 12:00 UTC
            stage: 32,
            last_frame: Some(FIRST_PLAYABLE_FRAME + 3 * 60 * FPS + 25 * FPS),
            is_teams: false,
            players,
            end: GameEndKind::Ko,
            winners,
            stock_diff: diff,
            version: "3.19.1".into(),
            mode: MatchMode::Ranked,
            damaged: None,
        }
    }

    pub fn row(path: &str, s: ReplaySummary) -> Row {
        Row::new(
            LibraryEntry {
                path: path.into(),
                size: 1,
                mtime_ms: 0,
                replay: Ok(s),
            },
            &TimeZone::UTC,
            Some(Path::new("/home/u")),
        )
    }

    fn fox_vs_marth() -> Row {
        row(
            "/home/u/Slippi/2025-12/Game_1.slp",
            summary(
                vec![player(0, 2, Some("AAA#1")), player(1, 9, Some("BBB#22"))],
                vec![1],
                Some(2),
            ),
        )
    }

    #[test]
    fn row_formats_columns() {
        let r = fox_vs_marth();
        assert_eq!(r.date, "2025-12-01 12:00");
        assert!(!r.date_from_file);
        assert_eq!(r.stage_name, "FD");
        assert_eq!(r.duration, "3:25");
        let sep = std::path::MAIN_SEPARATOR;
        // The rest of the path is shown as stored (Windows keeps the test's `/`).
        assert_eq!(
            r.folder,
            format!("~{sep}{}", Path::new("Slippi/2025-12").display())
        );
        assert_eq!(r.file_name, "Game_1.slp");
        assert_eq!(r.players[0].label, "NameAAA (AAA#1)");
        assert_eq!(r.players[1].character_short(), "Marth");
        assert_eq!(r.result_text(None), "P2 Marth");
        assert_eq!(r.stock_diff(None), Some(2));
        assert_eq!(
            r.status_line(),
            "Game_1.slp · Slippi 3.19.1 · ranked · Fox 0 stocks 0% vs Marth 0 stocks 0%"
        );
    }

    #[test]
    fn rows_without_metadata_use_the_file_date() {
        let mut s = summary(vec![player(0, 2, None), player(1, 9, None)], vec![], None);
        s.played_at_ms = None;
        s.end = GameEndKind::Unfinished;
        s.last_frame = None;
        let r = Row::new(
            LibraryEntry {
                path: "/x/Game.slp".into(),
                size: 1,
                mtime_ms: 86_400_000,
                replay: Ok(s),
            },
            &TimeZone::UTC,
            None,
        );
        assert!(r.date_from_file);
        assert_eq!(r.date, "1970-01-02 00:00");
        assert_eq!(r.duration, "");
        assert_eq!(r.result_text(None), "No contest · unfinished");
        assert_eq!(r.players[0].label, "");
    }

    #[test]
    fn unreadable_rows() {
        let r = Row::new(
            LibraryEntry {
                path: "/x/bad.slp".into(),
                size: 1,
                mtime_ms: 0,
                replay: Err("broken".into()),
            },
            &TimeZone::UTC,
            None,
        );
        assert_eq!(r.result_text(None), "unreadable");
        let (f, _) = Filter::default().compile(&TimeZone::UTC);
        assert_eq!(f.check(&r), Some(None));
        let (f, _) = Filter {
            stage: Some(32),
            ..Default::default()
        }
        .compile(&TimeZone::UTC);
        assert_eq!(f.check(&r), None);
        let (f, _) = Filter {
            search: "bad".into(),
            ..Default::default()
        }
        .compile(&TimeZone::UTC);
        assert_eq!(f.check(&r), Some(None));
    }

    #[test]
    fn player_filter_sets_the_perspective() {
        let r = fox_vs_marth();
        let check = |f: Filter| f.compile(&TimeZone::UTC).0.check(&r);
        // Codes match exactly, case-insensitively.
        assert_eq!(
            check(Filter {
                player: "aaa#1".into(),
                ..Default::default()
            }),
            Some(Some(0))
        );
        assert_eq!(
            check(Filter {
                player: "BBB#2".into(),
                ..Default::default()
            }),
            None
        );
        // Text matches part of a name, code or tag.
        assert_eq!(
            check(Filter {
                player: "bbb".into(),
                ..Default::default()
            }),
            Some(Some(1))
        );
        // Any of several (one student's codes).
        let player = |p: &str| {
            check(Filter {
                player: p.into(),
                ..Default::default()
            })
        };
        assert_eq!(player("zzz#9 | AAA#1"), Some(Some(0)));
        assert_eq!(
            player("aaa#1|bbb#22|"),
            check(Filter::default()),
            "both, so nobody's view"
        );
        assert_eq!(player("zzz#9 | yyy#8"), None);
        assert_eq!(player(" | "), Some(None), "nobody named: everything");
        // Matching both players gives no perspective.
        assert_eq!(
            check(Filter {
                player: "name".into(),
                ..Default::default()
            }),
            Some(None)
        );
        // Character alone: any player on it, no perspective.
        assert_eq!(
            check(Filter {
                character: Some(9),
                ..Default::default()
            }),
            Some(None)
        );
        assert_eq!(
            check(Filter {
                character: Some(20),
                ..Default::default()
            }),
            None
        );
        // Player and character: the same player.
        assert_eq!(
            check(Filter {
                player: "AAA#1".into(),
                character: Some(2),
                ..Default::default()
            }),
            Some(Some(0))
        );
        assert_eq!(
            check(Filter {
                player: "AAA#1".into(),
                character: Some(9),
                ..Default::default()
            }),
            None
        );

        assert_eq!(r.result_text(Some(0)), "Loss");
        assert_eq!(r.stock_diff(Some(0)), Some(-2));
        assert_eq!(r.result_text(Some(1)), "Win");
        assert_eq!(r.stock_diff(Some(1)), Some(2));
        assert_eq!(r.sides(Some(1))[0][0].port, 1);
        assert_eq!(r.sides(None)[0][0].port, 0);
    }

    #[test]
    fn search_stage_and_dates() {
        let r = fox_vs_marth();
        let check = |f: Filter| f.compile(&TimeZone::UTC).0.check(&r).is_some();
        assert!(check(Filter {
            search: "final marth".into(),
            ..Default::default()
        }));
        assert!(check(Filter {
            search: "FOX game_1".into(),
            ..Default::default()
        }));
        assert!(!check(Filter {
            search: "marth falco".into(),
            ..Default::default()
        }));
        assert!(check(Filter {
            search: "p2 marth".into(),
            ..Default::default()
        }));
        assert!(!check(Filter {
            search: "lras".into(),
            ..Default::default()
        }));
        assert!(check(Filter {
            hide_short: true,
            ..Default::default()
        }));
        let mut short = r.clone();
        short.frames = Some(SHORT_GAME_FRAMES - 1);
        let (f, _) = Filter {
            hide_short: true,
            ..Default::default()
        }
        .compile(&TimeZone::UTC);
        assert_eq!(f.check(&short), None);
        assert!(check(Filter {
            stage: Some(32),
            ..Default::default()
        }));
        assert!(!check(Filter {
            stage: Some(31),
            ..Default::default()
        }));
        for (from, to, ok) in [
            ("2025-12-01", "2025-12-01", true),
            ("2025-12", "", true),
            ("", "2025", true),
            ("2025-12-02", "", false),
            ("", "2025-11-30", false),
            ("2025-11", "2025-11", false),
        ] {
            let f = Filter {
                from: from.into(),
                to: to.into(),
                ..Default::default()
            };
            assert_eq!(check(f), ok, "{from}..{to}");
        }
        let (_, errors) = Filter {
            from: "2025-13".into(),
            to: "yesterday".into(),
            ..Default::default()
        }
        .compile(&TimeZone::UTC);
        assert_eq!(errors, DateErrors { from: true, to: true });
    }

    #[test]
    fn periods() {
        let tz = TimeZone::UTC;
        let day = 86_400_000;
        let (s, e) = parse_period("2025-12-01", &tz).unwrap().unwrap();
        assert_eq!((s, e - s), (1_764_547_200_000, day));
        let (s2, e2) = parse_period("2025-12", &tz).unwrap().unwrap();
        assert_eq!((s2, e2 - s2), (s, 31 * day));
        let (_, e3) = parse_period("2024", &tz).unwrap().unwrap();
        assert_eq!(e3, parse_period("2025-01-01", &tz).unwrap().unwrap().0);
        assert_eq!(parse_period("2025/2/3", &tz), parse_period("2025-02-03", &tz));
        assert_eq!(parse_period(" ", &tz), Ok(None));
        for bad in ["2025-02-30", "25-01-01", "2025-1-1-1", "x", "2025--01", "-2025"] {
            assert!(parse_period(bad, &tz).is_err(), "{bad}");
        }
    }

    #[test]
    fn ties() {
        let mut s = summary(
            vec![player(0, 2, Some("AAA#1")), player(1, 9, Some("BBB#1"))],
            vec![0, 1],
            None,
        );
        s.end = GameEndKind::Unfinished;
        let r = row("/tie.slp", s);
        assert!(r.is_tie());
        assert_eq!(r.result_text(None), "Tie P1 & P2 · unfinished");
        assert_eq!(r.outcome(0), None);
        assert_eq!(r.result_text(Some(0)), "Tie P1 & P2 · unfinished");
        assert_eq!(r.stock_diff(Some(1)), None);
    }

    #[test]
    fn teams_sides_and_result() {
        let mut ps = vec![
            player(0, 2, Some("AAA#1")),
            player(1, 20, Some("BBB#1")),
            player(2, 9, Some("CCC#1")),
            player(3, 19, Some("DDD#1")),
        ];
        for (p, team) in ps.iter_mut().zip([0, 1, 0, 1]) {
            p.team = Some(team);
        }
        let mut s = summary(ps, vec![1, 3], Some(1));
        s.is_teams = true;
        s.end = GameEndKind::Time;
        let r = row("/t.slp", s);
        let sides: Vec<Vec<u8>> = r
            .sides(None)
            .iter()
            .map(|s| s.iter().map(|p| p.port).collect())
            .collect();
        assert_eq!(sides, vec![vec![0, 2], vec![1, 3]]);
        assert_eq!(r.sides(Some(3))[0][0].port, 1);
        assert_eq!(r.result_text(None), "P2 & P4 · time");
        assert_eq!(r.result_text(Some(2)), "Loss · time");
    }

    #[test]
    fn sorting() {
        let mk = |path: &str, ms: i64, frames: i32, winners: Vec<u8>, diff: Option<i8>| {
            let mut s = summary(
                vec![player(0, 2, Some("AAA#1")), player(1, 9, Some("BBB#1"))],
                winners,
                diff,
            );
            s.played_at_ms = Some(ms);
            s.last_frame = Some(FIRST_PLAYABLE_FRAME + frames - 1);
            row(path, s)
        };
        let rows = vec![
            mk("/a.slp", 3_000, 600, vec![0], Some(1)),
            mk("/b.slp", 1_000, 1200, vec![1], Some(3)),
            mk("/c.slp", 2_000, 60, vec![], None),
        ];
        let all = Filter::default().compile(&TimeZone::UTC).0;
        let order = |sort: Sort, f: &CompiledFilter| -> Vec<usize> {
            build_view(&rows, f, sort).iter().map(|v| v.row).collect()
        };
        assert_eq!(order(Sort::default(), &all), vec![0, 2, 1]);
        let by = |column, descending| Sort { column, descending };
        assert_eq!(order(by(Column::Date, false), &all), vec![1, 2, 0]);
        assert_eq!(order(by(Column::Duration, true), &all), vec![1, 0, 2]);
        assert_eq!(order(by(Column::Stocks, true), &all), vec![1, 0, 2]);
        // From AAA#1's side: a win by 1 beats a loss by 3.
        let aaa = Filter {
            player: "AAA#1".into(),
            ..Default::default()
        }
        .compile(&TimeZone::UTC)
        .0;
        assert_eq!(order(by(Column::Stocks, true), &aaa), vec![0, 1, 2]);
        assert_eq!(order(by(Column::Stocks, false), &aaa), vec![1, 0, 2]);
        assert_eq!(order(by(Column::Result, true), &aaa), vec![0, 1, 2]);
        assert!(
            build_view(&rows, &aaa, Sort::default())
                .iter()
                .all(|v| v.focus == Some(0))
        );
    }

    /// `cargo test --release -p app view_speed -- --ignored --nocapture`
    #[test]
    #[ignore = "timing, run in release"]
    fn view_speed() {
        let t = std::time::Instant::now();
        let rows: Vec<Row> = (0..32_000u32)
            .map(|i| {
                let code_a = format!("P{}#{}", i % 97, i % 13);
                let code_b = format!("Q{}#{}", i % 89, i % 7);
                let mut s = summary(
                    vec![
                        player(0, (i % 26) as u8, Some(&code_a)),
                        player(1, (i % 25) as u8, Some(&code_b)),
                    ],
                    vec![(i % 2) as u8],
                    Some((i % 4) as i8 + 1),
                );
                s.played_at_ms = Some(1_700_000_000_000 + i64::from(i) * 600_000);
                s.stage = VERSUS[(i % 6) as usize];
                row(&format!("/home/u/Slippi/{}/Game_{i}.slp", i % 24), s)
            })
            .collect();
        println!("32k rows built in {:?}", t.elapsed());
        let filters = [
            Filter::default(),
            Filter {
                search: "fox final".into(),
                ..Default::default()
            },
            Filter {
                player: "P5#5".into(),
                ..Default::default()
            },
            Filter {
                player: "p1".into(),
                character: Some(2),
                stage: Some(31),
                ..Default::default()
            },
            Filter {
                from: "2024-01".into(),
                to: "2024-06".into(),
                ..Default::default()
            },
        ];
        for f in &filters {
            let c = f.compile(&TimeZone::UTC).0;
            for column in Column::ALL {
                let t = std::time::Instant::now();
                let v = build_view(
                    &rows,
                    &c,
                    Sort {
                        column,
                        descending: true,
                    },
                );
                println!("{f:?} by {column:?}: {} rows in {:?}", v.len(), t.elapsed());
            }
        }
    }

    const VERSUS: [u16; 6] = [31, 32, 8, 2, 3, 28];

    #[test]
    fn durations() {
        assert_eq!(format_duration(0), "0:00");
        assert_eq!(format_duration(59), "0:00");
        assert_eq!(format_duration(8 * 60 * FPS), "8:00");
        assert_eq!(format_duration(-5), "0:00");
    }
}
