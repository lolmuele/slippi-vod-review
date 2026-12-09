//! Timeline tracks: rows of items at a frame or over a range of frames. Anything can make a
//! track (the markers of 3.3, the event tracks of 5.2) and hand it to the viewer tab; the
//! timeline only draws them and reports clicks.

use crate::viewer::sources::twod::frames::GameFrames;
use crate::viewer::sources::twod::paint::port_color;
use eframe::egui::Color32;
use svr_core::Frame;
use svr_core::melee;

/// One thing on a track.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackItem {
    pub start: Frame,
    /// Last frame of a range (inclusive); `None` for an item at a single frame.
    pub end: Option<Frame>,
    pub color: Color32,
    /// Drawn on the item when there's room.
    pub label: Option<String>,
    /// Shown when the pointer is over the item.
    pub tooltip: Option<String>,
    /// Can be dragged to another frame (markers); the timeline reports
    /// [`TimelineAction::ItemMoved`](super::TimelineAction::ItemMoved).
    pub draggable: bool,
    /// Where a click seeks to; `None` = the item's start (events seek a little before it, 5.2).
    pub seek: Option<Frame>,
}

impl TrackItem {
    pub fn at(frame: Frame, color: Color32) -> Self {
        Self {
            start: frame,
            end: None,
            color,
            label: None,
            tooltip: None,
            draggable: false,
            seek: None,
        }
    }

    pub fn range(start: Frame, end: Frame, color: Color32) -> Self {
        Self {
            start: start.min(end),
            end: Some(start.max(end)),
            color,
            label: None,
            tooltip: None,
            draggable: false,
            seek: None,
        }
    }

    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn draggable(mut self) -> Self {
        self.draggable = true;
        self
    }

    /// Make a click seek to `frame` instead of the start.
    pub fn seek_to(mut self, frame: Frame) -> Self {
        self.seek = Some(frame);
        self
    }

    /// The last frame the item covers.
    pub fn last(&self) -> Frame {
        self.end.unwrap_or(self.start)
    }
}

/// A row of the timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    /// Stable id, used to replace or remove the track and in click reports (`"stocks.p1"`).
    pub id: String,
    /// Shown in the timeline's left column.
    pub label: String,
    /// Colour of the label (e.g. the port colour); the default text colour if `None`.
    pub label_color: Option<Color32>,
    pub items: Vec<TrackItem>,
}

impl Track {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            label_color: None,
            items: Vec::new(),
        }
    }
}

/// The frames on which a character lost a stock (its stock count went down).
pub fn stock_losses(game: &GameFrames, track: usize) -> Vec<Frame> {
    let Some(t) = game.players.get(track) else {
        return Vec::new();
    };
    let frames = usize::try_from(game.last - game.first + 1).unwrap_or(0);
    let mut out = Vec::new();
    let mut prev: Option<u8> = None;
    for i in 0..frames {
        let Some(s) = t.at(i) else { continue };
        if prev.is_some_and(|p| s.stocks < p) {
            out.push(game.first + i as Frame);
        }
        prev = Some(s.stocks);
    }
    out
}

/// One track per player (Nana left out) with a tick where they lost a stock. These are always
/// shown (plan 2.5).
pub fn stock_tracks(game: &GameFrames) -> Vec<Track> {
    game.players
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.follower)
        .map(|(i, p)| {
            let character = p
                .first_state()
                .map_or("?", |s| melee::character_short_name(s.character));
            let color = port_color(p.port);
            let mut track = Track::new(
                format!("stocks.p{}", p.port + 1),
                format!("P{} {character}", p.port + 1),
            );
            track.label_color = Some(color);
            let losses = stock_losses(game, i);
            let n = losses.len();
            track.items = losses
                .into_iter()
                .enumerate()
                .map(|(k, f)| {
                    TrackItem::at(f, color).tooltip(format!(
                        "P{} {character} lost stock {} of {}",
                        p.port + 1,
                        k + 1,
                        n.max(start_stocks(p.first_state().map(|s| s.stocks)))
                    ))
                })
                .collect();
            track
        })
        .collect()
}

fn start_stocks(stocks: Option<u8>) -> usize {
    stocks.map_or(0, usize::from)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn game(name: &str) -> GameFrames {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../test/fixtures")
            .join(name);
        crate::viewer::sources::twod::load(&path).unwrap().game
    }

    #[test]
    fn stock_losses_of_a_game_that_ended_by_ko() {
        // Roy (P1) beat Puff (P2) on Stadium by taking all four stocks.
        let g = game("ko-ps-roy-puff-v3.19.1.slp");
        let tracks = stock_tracks(&g);
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0].label, "P1 Roy");
        assert_eq!(tracks[1].label, "P2 Puff");
        let puff = &tracks[1].items;
        assert_eq!(puff.len(), 4, "{puff:?}");
        assert!(puff.windows(2).all(|w| w[0].start < w[1].start));
        assert!(puff.iter().all(|i| i.start > g.first && i.start <= g.last));
        assert_eq!(puff[3].tooltip.as_deref(), Some("P2 Puff lost stock 4 of 4"));
        // Each tick is on the frame the count went down.
        let puff_index = g.players.iter().position(|p| p.port == 1).unwrap();
        for item in puff {
            let i = (item.start - g.first) as usize;
            let before = g.players[puff_index].at(i - 1).unwrap().stocks;
            let after = g.players[puff_index].at(i).unwrap().stocks;
            assert_eq!(after + 1, before);
        }
        assert!(tracks[0].items.len() < 4, "the winner kept a stock");
    }

    #[test]
    fn doubles_has_a_track_per_port_and_no_nana() {
        let g = game("doubles-lras-v3.19.1.slp");
        let tracks = stock_tracks(&g);
        assert_eq!(tracks.len(), g.players.iter().filter(|p| !p.follower).count());
        let ids: Vec<_> = tracks.iter().map(|t| t.id.as_str()).collect();
        assert!(ids.iter().all(|id| id.starts_with("stocks.p")), "{ids:?}");
    }

    #[test]
    fn items_normalise_ranges() {
        let r = TrackItem::range(50, 10, Color32::RED).label("x");
        assert_eq!((r.start, r.end, r.last()), (10, Some(50), 50));
        assert_eq!(TrackItem::at(7, Color32::RED).last(), 7);
    }
}
