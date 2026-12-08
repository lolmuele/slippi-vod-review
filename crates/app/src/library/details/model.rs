//! What the details panel shows, built from 5.0's [`Stats`]: pure and tested.
//!
//! Every number is formatted here, once, so the test can build the same [`Details`] from our
//! stats and from slippi-js's reference output and compare what the user would read.

use svr_analysis::stats::{Ratio, Stats, Stock};
use svr_core::Frame;
use svr_core::consts::FPS;
use svr_core::melee::move_name;

/// Everything the panel shows for one replay. Player columns follow `ports`.
#[derive(Clone, Debug, PartialEq)]
pub struct Details {
    /// The players, in the game's settings order (port index, 0 = P1).
    pub ports: Vec<u8>,
    /// A 1v1 game: slippi-js only computes conversions, stocks and action counts for those.
    pub singles: bool,
    /// The replay has a Game End event (else the stats stop at its last complete frame).
    pub complete: bool,
    pub last_frame: Frame,
    pub sections: Vec<Section>,
    /// Lost stocks, in the order they were lost.
    pub stock_losses: Vec<StockLoss>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub title: &'static str,
    pub rows: Vec<StatRow>,
}

/// One stat, one value per player (in [`Details::ports`] order).
#[derive(Clone, Debug, PartialEq)]
pub struct StatRow {
    pub label: &'static str,
    /// What the number means, for the hover text.
    pub hint: &'static str,
    pub values: Vec<String>,
}

/// Which blast zone a stock was lost through (slippi-js `getDeathDirection`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

impl Direction {
    fn from_death_animation(state: u16) -> Option<Self> {
        match state {
            0 => Some(Self::Down),
            1 => Some(Self::Left),
            2 => Some(Self::Right),
            3..=10 => Some(Self::Up),
            _ => None,
        }
    }

    pub fn arrow(self) -> &'static str {
        match self {
            Self::Up => "↑",
            Self::Down => "↓",
            Self::Left => "←",
            Self::Right => "→",
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Self::Up => "top",
            Self::Down => "bottom",
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// A stock that was lost.
#[derive(Clone, Debug, PartialEq)]
pub struct StockLoss {
    /// Who lost it.
    pub port: u8,
    /// Stocks they had before losing it (4 = their first stock in a 4-stock game).
    pub count: u8,
    /// The frame it was lost.
    pub frame: Frame,
    /// Percent when it was lost (whole percent, as Slippi Launcher shows it).
    pub percent: u32,
    pub kill: Kill,
    pub direction: Option<Direction>,
    /// Where the link into the viewer goes: [`LEAD_IN`] before the killing hit (before the
    /// loss for a self-destruct), never before the stock started.
    pub jump_to: Frame,
}

/// How a stock was lost, the way Slippi Launcher decides it: the last move of the punish that
/// ended with the stock, else a self-destruct.
#[derive(Clone, Debug, PartialEq)]
pub enum Kill {
    By {
        port: u8,
        /// The killing move's name; `"Grab Release"` for a punish without moves.
        move_name: &'static str,
        /// The frame of the killing hit.
        frame: Option<Frame>,
    },
    SelfDestruct,
}

/// How much of the lead-up the stock links show.
pub const LEAD_IN: Frame = 2 * FPS;

impl Details {
    pub fn new(stats: &Stats, ports: Vec<u8>) -> Self {
        let singles = ports.len() == 2;
        let mut sections = vec![Section {
            title: "Inputs",
            rows: vec![
                row(
                    &ports,
                    "Inputs / minute",
                    "Every button, trigger and stick change, per minute",
                    |p| {
                        let o = stats.overall.iter().find(|o| o.player_index == p)?;
                        Some(decimal(o.inputs_per_minute.ratio))
                    },
                ),
                row(
                    &ports,
                    "Digital inputs / minute",
                    "Button presses per minute (no sticks or analog triggers)",
                    |p| {
                        let o = stats.overall.iter().find(|o| o.player_index == p)?;
                        Some(decimal(o.digital_inputs_per_minute.ratio))
                    },
                ),
            ],
        }];
        if singles {
            sections.splice(0..0, singles_sections(stats, &ports));
        }
        let mut stock_losses: Vec<StockLoss> = if singles {
            stats.stocks.iter().filter_map(|s| stock_loss(stats, s)).collect()
        } else {
            Vec::new()
        };
        stock_losses.sort_by_key(|s| (s.frame, s.port));
        Self {
            ports,
            singles,
            complete: stats.game_complete,
            last_frame: stats.last_frame,
            sections,
            stock_losses,
        }
    }
}

fn singles_sections(stats: &Stats, ports: &[u8]) -> Vec<Section> {
    let overall = |p: u8| stats.overall.iter().find(|o| o.player_index == p);
    let actions = |p: u8| stats.action_counts.iter().find(|a| a.player_index == p);
    vec![
        Section {
            title: "Punishes",
            rows: vec![
                row(ports, "Kills", "Stocks taken", |p| {
                    Some(overall(p)?.kill_count.to_string())
                }),
                row(ports, "Damage done", "Percent dealt in punishes", |p| {
                    Some(format!("{:.1}", overall(p)?.total_damage))
                }),
                row(
                    ports,
                    "Openings / kill",
                    "Punishes started per stock taken (lower is better)",
                    |p| Some(decimal(overall(p)?.openings_per_kill.ratio)),
                ),
                row(ports, "Damage / opening", "Average percent per punish", |p| {
                    Some(decimal(overall(p)?.damage_per_opening.ratio))
                }),
                row(
                    ports,
                    "Conversions",
                    "Punishes with more than one hit, of all punishes started",
                    |p| Some(ratio(&overall(p)?.successful_conversions)),
                ),
            ],
        },
        Section {
            title: "Neutral",
            rows: vec![
                row(
                    ports,
                    "Neutral wins",
                    "Punishes started from neutral, of all punishes either player started from neutral",
                    |p| Some(ratio(&overall(p)?.neutral_win_ratio)),
                ),
                row(
                    ports,
                    "Counter hits",
                    "Punishes started while being punished, of all such counter-attacks in the game",
                    |p| Some(ratio(&overall(p)?.counter_hit_ratio)),
                ),
                row(
                    ports,
                    "Beneficial trades",
                    "Trades (both hit on the same frame) that this player came out ahead of, of all trades",
                    |p| Some(ratio(&overall(p)?.beneficial_trade_ratio)),
                ),
            ],
        },
        Section {
            title: "Technique",
            rows: vec![
                row(
                    ports,
                    "L-cancels",
                    "Successful L-cancels, of all aerial landings that could be",
                    |p| {
                        let l = actions(p)?.l_cancel_count;
                        Some(count_of(l.success.into(), (l.success + l.fail).into()))
                    },
                ),
                row(
                    ports,
                    "Techs",
                    "Ground techs (in place, toward, away) and wall techs",
                    |p| {
                        let a = actions(p)?;
                        let g = a.ground_tech_count;
                        Some((g.away + g.toward + g.neutral + a.wall_tech_count.success).to_string())
                    },
                ),
                row(ports, "Missed techs", "Missed ground and wall techs", |p| {
                    let a = actions(p)?;
                    Some((a.ground_tech_count.fail + a.wall_tech_count.fail).to_string())
                }),
                row(ports, "Grabs", "Grabs that caught, of all grabs", |p| {
                    let g = actions(p)?.grab_count;
                    Some(count_of(g.success.into(), (g.success + g.fail).into()))
                }),
                row(ports, "Ledge grabs", "Times this player grabbed the ledge", |p| {
                    Some(actions(p)?.ledgegrab_count.to_string())
                }),
                row(
                    ports,
                    "Wavedashes",
                    "Air dodges into the ground right after a jump",
                    |p| Some(actions(p)?.wavedash_count.to_string()),
                ),
                row(
                    ports,
                    "Wavelands",
                    "Air dodges into the ground (not out of a jump)",
                    |p| Some(actions(p)?.waveland_count.to_string()),
                ),
                row(ports, "Dash dances", "Turnarounds during a dash", |p| {
                    Some(actions(p)?.dash_dance_count.to_string())
                }),
                row(ports, "Rolls", "Rolls (on the ground)", |p| {
                    Some(actions(p)?.roll_count.to_string())
                }),
                row(ports, "Spot dodges", "Spot dodges", |p| {
                    Some(actions(p)?.spot_dodge_count.to_string())
                }),
                row(
                    ports,
                    "Air dodges",
                    "Air dodges that weren't wavedashes or wavelands",
                    |p| Some(actions(p)?.air_dodge_count.to_string()),
                ),
            ],
        },
    ]
}

fn row(
    ports: &[u8],
    label: &'static str,
    hint: &'static str,
    value: impl Fn(u8) -> Option<String>,
) -> StatRow {
    StatRow {
        label,
        hint,
        values: ports
            .iter()
            .map(|&p| value(p).unwrap_or_else(|| NONE.into()))
            .collect(),
    }
}

/// Shown where there's no number (no data, or a ratio of nothing).
pub const NONE: &str = "–";

/// One decimal, or [`NONE`].
fn decimal(v: Option<f64>) -> String {
    v.map_or_else(|| NONE.into(), |v| format!("{v:.1}"))
}

/// `3 / 7 (43%)`, or `0 / 0`.
fn count_of(count: i64, total: i64) -> String {
    // L-cancel counts are signed in slippi-js (a failure can be taken back).
    if total <= 0 {
        return "0 / 0".into();
    }
    // Counts far below 2^52: exact in f64.
    let pct = (count as f64 / total as f64 * 100.0).round();
    format!("{count} / {total} ({pct:.0}%)")
}

/// A slippi-js [`Ratio`] of counts, as [`count_of`].
fn ratio(r: &Ratio) -> String {
    // Counts in slippi-js ratios are whole numbers stored as f64.
    let whole = |v: f64| if v.is_finite() { v.round() as i64 } else { 0 };
    count_of(whole(r.count), whole(r.total))
}

fn stock_loss(stats: &Stats, stock: &Stock) -> Option<StockLoss> {
    let frame = stock.end_frame?;
    // Slippi Launcher's `findKillMove`: the killing punish on this player that ended this frame.
    let punish = stats.conversions.iter().find(|c| {
        c.combo.player_index == stock.player_index && c.combo.did_kill && c.combo.end_frame == Some(frame)
    });
    let kill = match punish {
        Some(c) => {
            let last = c.combo.moves.last();
            Kill::By {
                port: c.combo.last_hit_by,
                move_name: last.map_or("Grab Release", |m| move_name(m.move_id)),
                frame: last.map(|m| m.frame),
            }
        }
        None => Kill::SelfDestruct,
    };
    let from = match &kill {
        Kill::By { frame: Some(f), .. } => *f,
        _ => frame,
    };
    Some(StockLoss {
        port: stock.player_index,
        count: stock.count,
        frame,
        // Percent is never negative or huge; truncated like Launcher's `Math.trunc`.
        percent: stock.current_percent.clamp(0.0, 999.0) as u32,
        kill,
        direction: stock.death_animation.and_then(Direction::from_death_animation),
        jump_to: (from - LEAD_IN).max(stock.start_frame),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use svr_analysis::stats::{Game, compute};

    fn fixtures() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures")
    }

    fn ports(game: &Game) -> Vec<u8> {
        game.players.iter().map(|p| p.index).collect()
    }

    /// The panel shows exactly what slippi-js's stats would show, on every fixture slippi-js
    /// reads correctly. Damaged replays are cut where slippi-js stopped, as in 5.0's test.
    #[test]
    fn every_number_matches_slippi_js() {
        for name in [
            "ko-fd-puff-falcon-v3.20",
            "ko-ps-roy-puff-v3.19.1",
            "lras-fod-fox-puff-v3.19.0",
            "timeout-dl-puff-ditto-v3.19.1",
            "doubles-lras-v3.19.1",
            "broken-truncated",
            "broken-corrupt-unknown-event",
            "broken-end-method-9",
        ] {
            let text =
                std::fs::read_to_string(fixtures().join(format!("expected/stats/{name}.json"))).unwrap();
            let theirs: Stats = serde_json::from_str(&text).unwrap();
            let raw: serde_json::Value = serde_json::from_str(&text).unwrap();
            let replay = svr_replay::read_frames(&fixtures().join(format!("{name}.slp"))).unwrap();
            let mut game = Game::from_replay(&replay);
            if !game.complete {
                let processed = raw["_lastProcessedFrame"].as_i64().unwrap();
                game.frames.retain(|f| i64::from(f.frame) <= processed);
                game.latest_frame = theirs.last_frame;
            }
            let ours = Details::new(&compute(&game), ports(&game));
            let expected = Details::new(&theirs, ports(&game));
            assert_eq!(ours, expected, "{name}");
            // Every row has a value for every player.
            for s in &ours.sections {
                for r in &s.rows {
                    assert_eq!(r.values.len(), ours.ports.len(), "{name} {}", r.label);
                }
            }
        }
    }

    fn details(name: &str) -> Details {
        let replay = svr_replay::read_frames(&fixtures().join(format!("{name}.slp"))).unwrap();
        let game = Game::from_replay(&replay);
        Details::new(&compute(&game), ports(&game))
    }

    fn value<'a>(d: &'a Details, label: &str) -> &'a [String] {
        d.sections
            .iter()
            .flat_map(|s| &s.rows)
            .find(|r| r.label == label)
            .map(|r| r.values.as_slice())
            .unwrap()
    }

    #[test]
    fn a_four_stock_game() {
        // P1 Roy takes every stock off P2 Puff (see the 5.0 reference: kills 4, 4 openings).
        let d = details("ko-ps-roy-puff-v3.19.1");
        assert!(d.singles && d.complete);
        assert_eq!(value(&d, "Kills"), ["4", "0"]);
        assert_eq!(value(&d, "Openings / kill"), ["1.0", NONE]);
        assert_eq!(value(&d, "Neutral wins")[0], "4 / 4 (100%)");
        assert_eq!(value(&d, "Counter hits")[0], "0 / 0");
        assert_eq!(value(&d, "Inputs / minute")[0], "478.2");
        assert_eq!(d.stock_losses.len(), 4);
        let first = &d.stock_losses[0];
        assert_eq!(
            (first.port, first.count, first.frame, first.percent),
            (1, 4, 265, 5)
        );
        assert_eq!(first.direction, Some(Direction::Up));
        let Kill::By {
            port: 0,
            move_name,
            frame: Some(hit),
        } = first.kill
        else {
            panic!("{:?}", first.kill)
        };
        assert!(move_name != "Unknown Move", "{move_name}");
        assert_eq!(first.jump_to, (hit - LEAD_IN).max(-123));
        // Stock counts go down for the player losing them, in time order.
        let counts: Vec<u8> = d.stock_losses.iter().map(|s| s.count).collect();
        assert_eq!(counts, [4, 3, 2, 1]);
        assert!(d.stock_losses.windows(2).all(|w| w[0].frame < w[1].frame));
    }

    #[test]
    fn doubles_have_only_inputs() {
        let d = details("doubles-lras-v3.19.1");
        assert!(!d.singles);
        assert_eq!(d.ports.len(), 4);
        assert_eq!(d.sections.len(), 1);
        assert_eq!(d.sections[0].title, "Inputs");
        assert!(d.stock_losses.is_empty());
    }

    #[test]
    fn formats() {
        assert_eq!(count_of(0, 0), "0 / 0");
        assert_eq!(count_of(1, 3), "1 / 3 (33%)");
        assert_eq!(count_of(2, 3), "2 / 3 (67%)");
        assert_eq!(decimal(None), NONE);
        assert_eq!(decimal(Some(4.375)), "4.4");
        assert_eq!(ratio(&Ratio::new(3.0, 4.0)), "3 / 4 (75%)");
        assert_eq!(Direction::from_death_animation(0), Some(Direction::Down));
        assert_eq!(Direction::from_death_animation(2), Some(Direction::Right));
        assert_eq!(Direction::from_death_animation(10), Some(Direction::Up));
        assert_eq!(Direction::from_death_animation(11), None);
    }

    #[test]
    fn self_destructs_and_grab_releases() {
        use svr_analysis::stats::{Combo, Conversion, OpeningType};
        let stock = |end: Frame| Stock {
            player_index: 1,
            start_frame: 100,
            end_frame: Some(end),
            start_percent: 0.0,
            current_percent: 42.7,
            end_percent: Some(42.7),
            count: 3,
            death_animation: Some(1),
        };
        let punish = Conversion {
            combo: Combo {
                player_index: 1,
                start_frame: 150,
                end_frame: Some(400),
                start_percent: 0.0,
                current_percent: 42.7,
                end_percent: Some(42.7),
                moves: Vec::new(),
                did_kill: true,
                last_hit_by: 0,
            },
            opening_type: OpeningType::NeutralWin,
        };
        let mut stats = Stats {
            game_complete: true,
            last_frame: 500,
            playable_frame_count: 539,
            stocks: Vec::new(),
            conversions: Vec::new(),
            combos: Vec::new(),
            action_counts: Vec::new(),
            overall: Vec::new(),
        };
        stats.stocks = vec![stock(400), stock(130)];
        stats.conversions = vec![punish];
        let d = Details::new(&stats, vec![0, 1]);
        // Sorted by frame: the self-destruct at 130 first.
        assert_eq!(d.stock_losses[0].kill, Kill::SelfDestruct);
        assert_eq!(d.stock_losses[0].jump_to, 100, "not before the stock started");
        assert_eq!(d.stock_losses[0].percent, 42);
        assert_eq!(d.stock_losses[0].direction, Some(Direction::Left));
        assert_eq!(
            d.stock_losses[1].kill,
            Kill::By {
                port: 0,
                move_name: "Grab Release",
                frame: None
            }
        );
        assert_eq!(d.stock_losses[1].jump_to, 400 - LEAD_IN);
    }
}
