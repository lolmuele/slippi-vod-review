//! Pokémon Stadium's big screen: what it shows and when. This is the stage's own code
//! (`grpstadium.c` in the decompilation), written from its behaviour.
//!
//! It says "Ready?" and "Go!", then shows the match's facts (field, fighters, clock),
//! and from then on one thing after another, by weighted dice: a close-up of one fighter, the
//! whole picture, the facts, and now and then who leads. A transformation's picture and a
//! defeated player cut in. A close-up ends early when the fighter comes near the edge of the
//! picture. We can't know the game's dice, so ours are thrown from the frame: the order and the
//! lengths differ from what was seen that day, the rules don't.
//!
//! The numbers (`yakumono_param`), the text and the font are read from the user's own files.

use crate::gx::texture::Rgba;
use crate::hsd::archive::Archive;
use crate::motion::{read, sections};
use crate::particles::Rng;
use crate::sis::{self, Font, Line, Look, Strings};
use crate::stadium::Event;

/// What the screen shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shows {
    /// Nothing but its grid.
    #[default]
    Black,
    Ready,
    Go,
    /// The field, the fighters and the clock.
    Facts,
    /// Who leads.
    Leaders,
    /// The player (port, 0..4) who has lost their last stock.
    Defeated(u8),
    /// A transformation's picture, by its event type.
    Picture(u16),
    /// The match itself, as last seen.
    Wide,
    /// The same, close to this player (port, 0..4).
    Close(u8),
}

impl Shows {
    /// Whether it is a picture of the match.
    pub fn live(self) -> bool {
        matches!(self, Shows::Wide | Shows::Close(_))
    }

    /// The same for two that count as the same for the dice.
    fn number(self) -> u8 {
        match self {
            Shows::Black => 0,
            Shows::Facts => 1,
            Shows::Picture(_) => 2,
            Shows::Wide => 7,
            Shows::Close(_) => 8,
            Shows::Defeated(_) => 9,
            Shows::Ready => 10,
            Shows::Go => 11,
            Shows::Leaders => 14,
        }
    }
}

/// The stage's numbers for the screen (`yakumono_param`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rules {
    /// How long each shows, in frames; close-ups and whole pictures between two.
    facts: i32,
    defeated: i32,
    picture: i32,
    leaders: i32,
    close: [i32; 2],
    wide: [i32; 2],
    /// The dice's weights: close-up, whole picture, facts.
    weights: [f32; 3],
    /// After this many the leaders have their turn.
    leaders_after: i32,
    /// The colour the live pictures are multiplied by.
    pub tint: [f32; 3],
}

impl Rules {
    pub fn read(a: &Archive) -> Option<Rules> {
        let at = a.public("yakumono_param")?;
        let int = |o: u32| a.i32(at + o).ok().map(|v| v.clamp(1, 100_000));
        let short = |o: u32| a.i16(at + o).ok().map(|v| f32::from(v.max(0)));
        let c = a.rgba(at + 0x1C).ok()?;
        Some(Rules {
            facts: int(0x20)?,
            defeated: int(0x24)?,
            picture: int(0x28)?,
            leaders: int(0x2C)?,
            close: [int(0x30)?, int(0x34)?],
            wide: [int(0x38)?, int(0x3C)?],
            weights: [short(0x48)?, short(0x4C)?, short(0x4A)?],
            leaders_after: a.i16(at + 0x50).ok()?.into(),
            tint: [c[0], c[1], c[2]],
        })
    }
}

/// "Go!": the players can move from here on.
const GO: i32 = -39;
/// The screen's own "Go!" is over and the facts come up.
const FACTS: i32 = 1;

/// The match, as the screen needs to know it.
pub struct Match<'a> {
    pub first: i32,
    pub last: i32,
    /// The ports played, in order.
    pub ports: &'a [u8],
    pub transformations: &'a [Event],
    /// `(frame, port)`: a player is out.
    pub defeats: &'a [(i32, u8)],
}

struct Director<'a> {
    rules: &'a Rules,
    ports: &'a [u8],
    rng: Rng,
    now: Shows,
    before: Shows,
    /// Frames it still has.
    left: i32,
    turns: i32,
    /// Whom the last close-up was of.
    of: Option<u8>,
    cues: Vec<(i32, Shows)>,
}

impl Director<'_> {
    fn between(&mut self, [a, b]: [i32; 2]) -> i32 {
        let (lo, hi) = (a.min(b), a.max(b));
        lo + (self.rng.unit() * (hi - lo) as f32) as i32
    }

    /// `grStadium_801D2528`.
    fn show(&mut self, frame: i32, shows: Shows) {
        self.before = self.now;
        self.now = shows;
        let r = self.rules;
        self.left = match shows {
            Shows::Facts => r.facts,
            Shows::Leaders => r.leaders,
            Shows::Defeated(p) => {
                self.of = Some(p);
                r.defeated
            }
            Shows::Picture(_) => r.picture,
            Shows::Wide => self.between(r.wide),
            Shows::Close(p) => {
                self.of = Some(p);
                self.between(r.close)
            }
            _ => i32::MAX,
        };
        self.cues.push((frame, shows));
    }

    /// `grStadium_801D2A60`.
    fn next(&mut self, frame: i32) {
        let mut shows = Shows::Leaders;
        if self.turns >= self.rules.leaders_after {
            self.turns = 0;
        } else {
            // the port after the last one's
            let after = self.ports.iter().find(|&&p| self.of.is_some_and(|o| p > o));
            let next = after.or(self.ports.first()).copied().unwrap_or(0);
            let choice = [Shows::Close(next), Shows::Wide, Shows::Facts];
            let total: f32 = self.rules.weights.iter().sum();
            for _ in 0..64 {
                let mut v = self.rng.unit() * total;
                shows = Shows::Facts;
                for (s, w) in choice.into_iter().zip(self.rules.weights) {
                    v -= w;
                    if v < 0.0 {
                        shows = s;
                        break;
                    }
                }
                if ![self.now, self.before]
                    .map(Shows::number)
                    .contains(&shows.number())
                {
                    break;
                }
            }
        }
        self.turns += 1;
        self.show(frame, shows);
    }
}

/// What comes on when, from the first frame on: `(frame, what)`. `in_view`: whether a player is
/// alive and far enough from the edge of the picture for a close-up on a frame.
pub fn cues(rules: &Rules, game: &Match, mut in_view: impl FnMut(i32, u8) -> bool) -> Vec<(i32, Shows)> {
    let events = game.transformations.iter().map(|e| e.0);
    let events = events.chain(game.defeats.iter().map(|d| d.0));
    let seed = events.fold(game.last as u64, |s, n| s.wrapping_mul(0x100_0193) ^ n as u64);
    let mut d = Director {
        rules,
        ports: game.ports,
        rng: Rng::new(seed),
        now: Shows::Ready,
        before: Shows::Black,
        left: i32::MAX,
        turns: 0,
        of: None,
        cues: vec![(game.first, Shows::Ready)],
    };
    for n in game.first..=game.last {
        match n {
            GO => d.show(n, Shows::Go),
            FACTS => d.show(n, Shows::Facts),
            _ if n > FACTS => {
                d.left -= 1;
                if d.left < -1 {
                    d.next(n);
                } else if let Shows::Close(p) = d.now
                    && !in_view(n, p)
                {
                    d.next(n);
                }
            }
            _ => {}
        }
        for e in game.transformations.iter().filter(|e| e.0 == n && e.1 == 3) {
            d.show(n, Shows::Picture(e.2));
        }
        for &(_, p) in game.defeats.iter().filter(|e| e.0 == n) {
            d.show(n, Shows::Defeated(p));
        }
    }
    d.cues
}

/// What shows on `frame`.
pub fn at(cues: &[(i32, Shows)], frame: i32) -> Shows {
    let k = cues.partition_point(|c| c.0 <= frame);
    k.checked_sub(1)
        .and_then(|k| cues.get(k))
        .map_or(Shows::Black, |c| c.1)
}

/// The part of the picture (640 by 480) a close-up of what is at `x`, `y` in it shows: left,
/// top, width, height; `None` when it would go over the edge (`grStadium_801D32D0`).
pub fn close_up([x, y]: [f32; 2]) -> Option<[f32; 4]> {
    let [w, h] = [124.0, 80.0];
    let (left, top) = (x - 0.5 * w, y - 0.5 * h);
    let inside = left >= 0.0 && top >= 0.0 && left + w <= 640.0 && top + h <= 480.0;
    // (to even pixels)
    inside.then(|| [(left / 2.0).floor() * 2.0, (top / 2.0).floor() * 2.0, w, h])
}

/// The part of the picture the whole-picture view shows.
pub const WIDE: [f32; 4] = [0.0, 36.0, 640.0, 406.0];

/// The size of the pictures with text.
pub const TEXT: [u32; 2] = [250, 160];

/// Where NTSC 1.02 keeps the fighters' English names (pointers, by character select id) and the
/// players' colours.
const NAMES: u32 = 0x803D_4FDC;
const NAME_COUNT: u8 = 33;
const PLAYER_COLORS: u32 = 0x803B_7864;

/// What the text needs from the executable.
#[derive(Clone, Debug)]
pub struct Letters {
    font: Font,
    names: Vec<String>,
    colors: [[u8; 3]; 4],
}

impl Letters {
    pub fn from_dol(dol: &[u8]) -> Option<Letters> {
        let secs = sections(dol).ok()?;
        let name = |k: u8| sis::dol_string(dol, &secs, NAMES + 4 * u32::from(k)).unwrap_or_default();
        let c = read(dol, &secs, PLAYER_COLORS, 16)?.as_chunks::<4>().0;
        Some(Letters {
            font: Font::from_dol(dol)?,
            names: (0..NAME_COUNT).map(name).collect(),
            colors: std::array::from_fn(|k| c.get(k).map_or([255; 3], |c| [c[0], c[1], c[2]])),
        })
    }
}

/// The match on one frame, for the text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Now {
    /// The field that is up (its event type).
    pub field: u16,
    /// Port, character select id and stocks of each player.
    pub players: Vec<(u8, u8, u8)>,
    /// The clock: `minutes:seconds hundredths`.
    pub clock: [u32; 3],
}

/// The clock `frame` frames into a match of `limit` seconds, counting down (`gm_8016AEEC`,
/// `gm_8016AF0C`); all zeros without a limit.
pub fn clock(limit: Option<u32>, frame: i32) -> [u32; 3] {
    let Some(limit) = limit else { return [0; 3] };
    let ticks = u32::try_from(frame - 2).unwrap_or(0);
    let left = match ticks {
        0 => return [limit / 60, limit % 60, 0],
        t => limit.saturating_sub(t / 60 + 1),
    };
    [left / 60, left % 60, 99 - 99 * (ticks % 60) / 59]
}

/// The light blue of names and values.
const BLUE: [u8; 3] = [0xC0, 0xC0, 0xFF];

/// The picture with text for `shows` (`None`: it isn't text). `stage` is the stage's file.
pub fn text(letters: &Letters, stage: &Archive, shows: Shows, now: &Now) -> Option<Rgba> {
    let [w, h] = TEXT;
    let look = Look {
        size: TEXT.map(|v| v as f32),
        scale: [1.0; 2],
        color: [255; 3],
        align: 0,
        kerning: false,
        fitting: false,
    };
    let centred = Look { align: 1, ..look };
    let s = Strings::new(stage, "SIS_GrPStadiumData")?;
    let font = &letters.font;
    let stored = |n| sis::stored(font, s, n, look);
    let written = |look, lines: &[Line]| sis::made(font, s, &sis::lines(font, lines), look, true);
    let name = |c: u8| letters.names.get(usize::from(c)).cloned().unwrap_or_default();
    let glyphs = match shows {
        Shows::Black => Vec::new(),
        Shows::Ready => stored(18),
        Shows::Go => stored(19),
        Shows::Facts => {
            let field = match now.field {
                3 => 9,
                9 => 10,
                6 => 11,
                4 => 12,
                _ => 8,
            };
            let fixed: Vec<u8> = [6, field, 7].into_iter().flat_map(|n| s.copy(n)).collect();
            let mut g = sis::made(font, s, &fixed, look, false);
            let places: &[[f32; 2]] = match now.players.len() {
                1 => &[[124.0, 70.0]],
                2 => &[[62.0, 70.0], [186.0, 70.0]],
                3 => &[[62.0, 60.0], [186.0, 60.0], [124.0, 80.0]],
                _ => &[[62.0, 60.0], [186.0, 60.0], [62.0, 80.0], [186.0, 80.0]],
            };
            let mut l: Vec<Line> = places
                .iter()
                .zip(&now.players)
                .map(|(&at, p)| Line {
                    at,
                    scale: [0.26, 0.625],
                    color: BLUE,
                    text: name(p.1),
                })
                .collect();
            let [m, sec, c] = now.clock;
            l.push(Line {
                at: [125.0, 120.0],
                scale: [0.625; 2],
                color: BLUE,
                text: format!("{m:02}:{sec:02} {c:02}"),
            });
            g.extend(written(centred, &l));
            g
        }
        Shows::Leaders => {
            let most = now.players.iter().map(|p| p.2).max().unwrap_or(0);
            let lead: Vec<_> = now.players.iter().filter(|p| p.2 == most && most > 0).collect();
            let n = u32::try_from(lead.len()).unwrap_or(0).min(4);
            let mut g = stored(if n == 0 { 3 } else { 13 + n });
            let top = 0x60 - 0x10 * n as i32;
            let l: Vec<Line> = lead
                .iter()
                .zip(0..4)
                .map(|(p, k)| Line {
                    at: [125.0, (top + 0x20 * k) as f32],
                    scale: [0.8, 1.0],
                    color: letters.colors[usize::from(p.0 & 3)]
                        .map(|c| (1.25 * f32::from(c)).min(255.0) as u8),
                    text: name(p.1),
                })
                .collect();
            let look = Look {
                kerning: true,
                fitting: true,
                ..centred
            };
            g.extend(written(look, &l));
            g
        }
        Shows::Defeated(p) => {
            let l = Line {
                at: [125.0, 56.0],
                scale: [0.625, 1.5],
                color: BLUE,
                text: format!("Player {} Defeated", p + 1),
            };
            let look = Look {
                kerning: true,
                ..centred
            };
            written(look, &[l])
        }
        Shows::Picture(_) | Shows::Wide | Shows::Close(_) => return None,
    };
    Some(sis::draw(font, s, &glyphs, w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULES: Rules = Rules {
        facts: 600,
        defeated: 240,
        picture: 600,
        leaders: 300,
        close: [600, 1200],
        wide: [600, 1200],
        weights: [5.0, 2.0, 2.0],
        leaders_after: 7,
        tint: [1.0; 3],
    };

    fn game<'a>(transformations: &'a [Event], defeats: &'a [(i32, u8)]) -> Match<'a> {
        Match {
            first: -123,
            last: 20_000,
            ports: &[0, 2],
            transformations,
            defeats,
        }
    }

    #[test]
    fn the_facts_come_after_go() {
        let c = cues(&RULES, &game(&[], &[]), |_, _| true);
        assert_eq!(at(&c, -123), Shows::Ready);
        assert_eq!(at(&c, -124), Shows::Black);
        assert_eq!(at(&c, GO), Shows::Go);
        assert_eq!(at(&c, 500), Shows::Facts);
        assert_ne!(at(&c, 700), Shows::Facts);
        // never one of the last two again, and the leaders on every eighth
        for w in c[2..].windows(3) {
            assert!(w[0].1.number() != w[1].1.number() && w[0].1.number() != w[2].1.number());
        }
        assert_eq!(c[2 + 8].1, Shows::Leaders);
        // the players take turns
        let close: Vec<_> = c
            .iter()
            .filter_map(|c| if let Shows::Close(p) = c.1 { Some(p) } else { None })
            .collect();
        assert!(close.len() > 3 && close.iter().zip([0, 2].iter().cycle()).all(|(a, b)| a == b));
    }

    #[test]
    fn a_close_up_ends_at_the_edge() {
        let mut seen = 0;
        let c = cues(&RULES, &game(&[], &[]), |_, _| {
            seen += 1;
            seen % 50 != 0
        });
        for w in c.windows(2).filter(|w| matches!(w[0].1, Shows::Close(_))) {
            assert_eq!(w[1].0 - w[0].0, 50);
        }
        assert_eq!(close_up([320.0, 241.0]), Some([258.0, 200.0, 124.0, 80.0]));
        assert_eq!(close_up([60.0, 240.0]), None);
        assert_eq!(close_up([320.0, 441.0]), None);
    }

    #[test]
    fn events_cut_in() {
        let ev = [(3700, 2, 9), (3701, 3, 9), (4003, 4, 9)];
        let c = cues(&RULES, &game(&ev, &[(9000, 2)]), |_, _| true);
        assert_eq!(at(&c, 3701), Shows::Picture(9));
        assert_eq!(at(&c, 3701 + 601), Shows::Picture(9));
        assert_ne!(at(&c, 3701 + 602), Shows::Picture(9));
        assert_eq!(at(&c, 9000), Shows::Defeated(2));
        assert_eq!(at(&c, 9241), Shows::Defeated(2));
        assert_ne!(at(&c, 9242), Shows::Defeated(2));
    }

    #[test]
    fn the_clock_runs_down() {
        assert_eq!(clock(Some(480), -50), [8, 0, 0]);
        assert_eq!(clock(Some(480), 8), [7, 59, 89]);
        assert_eq!(clock(Some(480), 3692), [6, 58, 49]);
        assert_eq!(clock(None, 3692), [0, 0, 0]);
        assert_eq!(clock(Some(10), 100_000)[..2], [0, 0]);
    }

    /// The real numbers and text; skipped (passes) without `SVR_MELEE_ISO`.
    #[test]
    fn the_games_text_when_available() {
        let Some(mut files) = crate::iso::GameFiles::from_env() else {
            eprintln!("SVR_MELEE_ISO not set: skipped");
            return;
        };
        let stage = crate::stage::StageFile::load(&mut files, "GrPs.dat").unwrap();
        let rules = Rules::read(&stage.archive).unwrap();
        assert_eq!((rules.facts, rules.picture), (600, 600));
        let letters = Letters::from_dol(&files.read_dol().unwrap()).unwrap();
        assert_eq!(letters.names[2], "Ｆｏｘ");
        let now = Now {
            field: 5,
            players: vec![(0, 2, 4), (1, 0, 3)],
            clock: [7, 59, 89],
        };
        let lit = |s| {
            let p = text(&letters, &stage.archive, s, &now).unwrap();
            p.pixels.chunks(4).filter(|p| p[0] > 100).count()
        };
        assert_eq!(lit(Shows::Black), 0);
        let all = [Shows::Ready, Shows::Go, Shows::Facts, Shows::Leaders];
        assert!(all.map(lit).iter().all(|&n| n > 300));
        assert!(text(&letters, &stage.archive, Shows::Wide, &now).is_none());
    }
}
