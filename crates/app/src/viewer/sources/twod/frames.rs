//! What the 2D renderer needs from a replay, extracted once (on a background thread) from
//! [`svr_replay::Replay`] into plain arrays indexed by frame, so painting any frame is a lookup.
//!
//! Rollbacks are already resolved by `Replay::row` (one row per frame index). Frames missing in
//! the middle of a damaged replay repeat the previous frame.

use super::stages::{FOD_START_LEFT, FOD_START_RIGHT, fod_surface};
use svr_core::Frame;
use svr_core::melee;
use svr_replay::Replay;
use svr_replay::peppi::frame::immutable::{Data, Frame as Columns};
use svr_replay::peppi::game::PlayerType;

/// Hurtbox collision state (post-frame `hurtbox_state`, Slippi ≥ 2.1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hurtbox {
    #[default]
    Vulnerable,
    Invulnerable,
    Intangible,
}

/// One character on one frame (post-frame update).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlayerState {
    /// False when the character isn't in the game on this frame (e.g. Nana after dying).
    pub present: bool,
    pub x: f32,
    pub y: f32,
    /// +1 facing right, −1 facing left.
    pub facing: f32,
    pub percent: f32,
    /// Shield health, 0–60.
    pub shield: f32,
    pub stocks: u8,
    pub state: u16,
    /// Frames since the action state started (Slippi ≥ 0.2).
    pub state_age: f32,
    pub airborne: bool,
    pub hurtbox: Hurtbox,
    /// Hitlag frames left (Slippi ≥ 3.8).
    pub hitlag: f32,
    /// The action state's own value (Slippi ≥ 2.0): in the damage states, the hitstun frames
    /// left (knockback × 0.4 when the hit lands).
    pub misc: f32,
    /// The knockback velocity (x, y; Slippi ≥ 3.5, else zero).
    pub knockback: [f32; 2],
    /// The velocity of its own movement (x in the air, y; Slippi ≥ 3.5, else zero).
    pub velocity: [f32; 2],
    /// The stick as the game read it on this frame (−1 to 1 each way).
    pub stick: [f32; 2],
    /// How far a trigger is pressed (0 to 1), as the game read it.
    pub trigger: f32,
    /// The C-stick as the game read it.
    pub cstick: [f32; 2],
    /// The controller's buttons held on this frame (the bits are named in
    /// `viewer::analysis::evidence`), and its L and R triggers (0 to 1).
    pub buttons: u16,
    pub triggers: [f32; 2],
    /// The animation it plays, as its number in the fighter's action table (Slippi ≥ 3.11):
    /// `Some(None)` when it plays none.
    pub animation: Option<Option<u16>>,
    /// External character id; changes when Zelda/Sheik transform.
    pub character: u8,
    /// The five state bit-flag bytes (Slippi ≥ 2.0).
    pub flags: Option<[u8; 5]>,
}

/// Every frame of one character: a port's player, or the Ice Climbers' follower (Nana).
#[derive(Clone, Debug)]
pub struct PlayerTrack {
    /// 0 = P1.
    pub port: u8,
    pub follower: bool,
    pub cpu: bool,
    /// Online display name or name tag, if any.
    pub name: Option<String>,
    /// The replay's costume index (in team battles already the team's costume).
    pub costume: u8,
    /// The team shade of a team battle (0 normal, 1 light, 2 dark: told apart teammates with
    /// the same character and costume); 0 outside team battles.
    pub shade: u8,
    /// The team's colour in a team battle (0 red, 1 blue, 2 green), `None` outside them.
    pub team: Option<u8>,
    states: Vec<PlayerState>,
}

impl PlayerTrack {
    /// A track with just these states.
    #[cfg(test)]
    pub fn for_tests(states: Vec<PlayerState>) -> PlayerTrack {
        PlayerTrack {
            port: 0,
            follower: false,
            cpu: false,
            name: None,
            costume: 0,
            shade: 0,
            team: None,
            states,
        }
    }

    /// The state on frame index `i` (frame − first frame).
    pub fn at(&self, i: usize) -> Option<&PlayerState> {
        self.states.get(i).filter(|s| s.present)
    }

    /// How many frames it has (present or not).
    pub fn len(&self) -> usize {
        self.states.len()
    }

    /// The first frame this character is in the game (its starting character, port colour).
    pub fn first_state(&self) -> Option<&PlayerState> {
        self.states.iter().find(|s| s.present)
    }
}

/// An item or projectile on one frame (Slippi ≥ 3.0).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemState {
    pub kind: u16,
    pub x: f32,
    pub y: f32,
    /// Port of the owner (Slippi ≥ 3.6).
    pub owner: Option<u8>,
    /// The item's own state (its meaning differs per type).
    pub state: u8,
    /// Frames the item has been in `state` (0 on the frame it entered it). The replay doesn't
    /// record this; it is counted by spawn id from the previous frame.
    pub state_age: u32,
    /// −1 left, +1 right, 0 for some items.
    pub facing: f32,
    pub vel: [f32; 2],
    pub spawn_id: u32,
    /// Frames it has left before it goes by itself.
    pub timer: f32,
    /// How much it was hit for so far.
    pub damage: u16,
    /// The spec's four misc bytes (Slippi ≥ 3.2): missile type, turnip face, charge shot launched,
    /// charge power.
    pub misc: Option<[u8; 4]>,
}

/// The whole replay as the 2D renderer reads it.
#[derive(Clone, Debug)]
pub struct GameFrames {
    pub stage: u16,
    /// The match's time limit in seconds, when its clock counts down.
    pub time_limit: Option<u32>,
    pub first: Frame,
    pub last: Frame,
    pub players: Vec<PlayerTrack>,
    items: Vec<ItemState>,
    /// `items[item_start[i]..item_start[i + 1]]` are the items of frame index `i`.
    item_start: Vec<u32>,
    /// Fountain of Dreams: surface height of the `[left, right]` side platforms per frame index.
    fod: Option<Vec<[f32; 2]>>,
    /// The replay's stage events (FoD platforms, Whispy, Stadium transformations; 3D view).
    pub stage_events: svr_replay::stage_events::StageEvents,
}

/// Value of an arrow column at `row` (peppi doesn't re-export arrow2's types, so these are macros).
macro_rules! at {
    ($col:expr, $row:expr) => {
        $col.values().get($row).copied()
    };
}

/// Value of an optional (version-dependent) column at `row`.
macro_rules! opt_at {
    ($col:expr, $row:expr) => {
        $col.as_ref().and_then(|c| c.values().get($row).copied())
    };
}

fn valid(data: &Data, row: usize) -> bool {
    data.validity.as_ref().is_none_or(|b| b.get_bit(row))
        && data.post.validity.as_ref().is_none_or(|b| b.get_bit(row))
}

fn read_state(data: &Data, row: usize) -> PlayerState {
    let post = &data.post;
    let internal = at!(post.character, row).unwrap_or(u8::MAX);
    PlayerState {
        present: true,
        x: at!(post.position.x, row).unwrap_or_default(),
        y: at!(post.position.y, row).unwrap_or_default(),
        facing: if at!(post.direction, row).unwrap_or_default() < 0.0 {
            -1.0
        } else {
            1.0
        },
        percent: at!(post.percent, row).unwrap_or_default(),
        shield: at!(post.shield, row).unwrap_or_default(),
        stocks: at!(post.stocks, row).unwrap_or_default(),
        state: at!(post.state, row).unwrap_or_default(),
        state_age: opt_at!(post.state_age, row).unwrap_or_default(),
        airborne: opt_at!(post.airborne, row).is_some_and(|v| v != 0),
        hurtbox: match opt_at!(post.hurtbox_state, row) {
            Some(1) => Hurtbox::Invulnerable,
            Some(2) => Hurtbox::Intangible,
            _ => Hurtbox::Vulnerable,
        },
        hitlag: opt_at!(post.hitlag, row).unwrap_or_default(),
        misc: opt_at!(post.misc_as, row).unwrap_or_default(),
        knockback: post
            .velocities
            .as_ref()
            .and_then(|v| Some([at!(v.knockback_x, row)?, at!(v.knockback_y, row)?]))
            .unwrap_or_default(),
        velocity: post
            .velocities
            .as_ref()
            .and_then(|v| Some([at!(v.self_x_air, row)?, at!(v.self_y, row)?]))
            .unwrap_or_default(),
        stick: [
            at!(data.pre.joystick.x, row).unwrap_or_default(),
            at!(data.pre.joystick.y, row).unwrap_or_default(),
        ],
        trigger: at!(data.pre.triggers, row).unwrap_or_default(),
        cstick: [
            at!(data.pre.cstick.x, row).unwrap_or_default(),
            at!(data.pre.cstick.y, row).unwrap_or_default(),
        ],
        buttons: at!(data.pre.buttons_physical, row).unwrap_or_default(),
        triggers: [
            at!(data.pre.triggers_physical.l, row).unwrap_or_default(),
            at!(data.pre.triggers_physical.r, row).unwrap_or_default(),
        ],
        animation: opt_at!(post.animation_index, row).map(|i| u16::try_from(i).ok()),
        character: melee::external_character(internal).unwrap_or(u8::MAX),
        flags: post.state_flags.as_ref().and_then(|f| {
            Some([
                at!(f.0, row)?,
                at!(f.1, row)?,
                at!(f.2, row)?,
                at!(f.3, row)?,
                at!(f.4, row)?,
            ])
        }),
    }
}

/// Indices of a row's sub-events (items, FoD platforms) given the column's offsets:
/// `offsets[row]..offsets[row + 1]`.
fn range(offsets: Option<&[i32]>, row: usize) -> std::ops::Range<usize> {
    let Some(o) = offsets else { return 0..0 };
    match (o.get(row), o.get(row + 1)) {
        (Some(&a), Some(&b)) if a >= 0 && b >= a => a as usize..b as usize,
        _ => 0..0,
    }
}

/// Append row `row`'s items; `prev` are the previous frame's, to count each item's state age.
fn read_items(cols: &Columns, row: usize, prev: &[ItemState], out: &mut Vec<ItemState>) {
    let mut raw = Vec::new();
    svr_replay::items::items_in_row(cols, row, &mut raw);
    out.extend(raw.into_iter().map(|it| {
        let state_age = prev
            .iter()
            .find(|p| p.spawn_id == it.spawn_id && p.kind == it.kind && p.state == it.state)
            .map_or(0, |p| p.state_age.saturating_add(1));
        ItemState {
            kind: it.kind,
            x: it.position[0],
            y: it.position[1],
            owner: it.owner,
            state: it.state,
            state_age,
            facing: it.facing,
            vel: it.velocity,
            spawn_id: it.spawn_id,
            timer: it.timer,
            damage: it.damage,
            misc: it.misc,
        }
    }));
}

impl GameFrames {
    pub fn from_replay(replay: &Replay) -> Result<Self, String> {
        let (Some(first), Some(last)) = (replay.first_frame(), replay.last_frame()) else {
            return Err("the replay has no frames".into());
        };
        let start = &replay.summary.start;
        let cols = &replay.frames;
        let len = usize::try_from(last - first + 1).map_err(|_| "bad frame range".to_string())?;

        // One track per character: every port's player, then followers.
        let mut tracks = Vec::new();
        for (ci, pd) in cols.ports.iter().enumerate() {
            let port = pd.port as u8;
            let Some(sp) = start.players.iter().find(|p| p.port as u8 == port) else {
                continue;
            };
            let name = sp
                .netplay
                .as_ref()
                .map(|n| n.name.to_normalized())
                .or_else(|| sp.name_tag.as_ref().map(|t| t.to_normalized()))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let base = PlayerTrack {
                port,
                follower: false,
                cpu: matches!(sp.r#type, PlayerType::Cpu),
                name,
                costume: sp.costume,
                shade: sp.team.as_ref().map_or(0, |t| t.shade),
                team: sp.team.as_ref().map(|t| t.color),
                states: Vec::with_capacity(len),
            };
            tracks.push((ci, false, base.clone()));
            if pd.follower.is_some() {
                tracks.push((
                    ci,
                    true,
                    PlayerTrack {
                        follower: true,
                        states: Vec::with_capacity(len),
                        ..base
                    },
                ));
            }
        }

        let mut items = Vec::new();
        let mut item_start = Vec::with_capacity(len + 1);
        // where the previous frame's items start in `items`
        let mut prev_start = 0usize;
        // Replays ≥ 3.18 carry an (empty) FoD platform column on every stage.
        let is_fod = start.stage == 2;
        let mut fod_now = [fod_surface(FOD_START_LEFT), fod_surface(FOD_START_RIGHT)];
        let mut fod = is_fod.then(|| Vec::with_capacity(len));

        for f in first..=last {
            item_start.push(u32::try_from(items.len()).unwrap_or(u32::MAX));
            let row = replay.row(f);
            for (ci, follower, track) in &mut tracks {
                let pd = &cols.ports[*ci];
                let data = if *follower {
                    pd.follower.as_ref()
                } else {
                    Some(&pd.leader)
                };
                let state = match (row, data) {
                    (Some(row), Some(data)) if valid(data, row) => read_state(data, row),
                    (Some(_), _) => PlayerState::default(),
                    // A frame missing from a damaged file: repeat the previous one.
                    (None, _) => track.states.last().copied().unwrap_or_default(),
                };
                track.states.push(state);
            }
            if let Some(row) = row {
                let at = items.len();
                let prev = items[prev_start.min(at)..].to_vec();
                read_items(cols, row, &prev, &mut items);
                prev_start = at;
                if let Some(ev) = &cols.fod_platform {
                    for i in range(cols.fod_platform_offset.as_ref().map(|o| &o.buffer()[..]), row) {
                        let (Some(p), Some(h)) = (at!(ev.platform, i), at!(ev.height, i)) else {
                            continue;
                        };
                        // 0 = right, 1 = left.
                        match p {
                            0 => fod_now[1] = fod_surface(h),
                            1 => fod_now[0] = fod_surface(h),
                            _ => {}
                        }
                    }
                }
            }
            if let Some(fod) = &mut fod {
                fod.push(fod_now);
            }
        }
        item_start.push(u32::try_from(items.len()).unwrap_or(u32::MAX));

        Ok(Self {
            stage: start.stage,
            // (the clock's kind is in the lowest bits: 2 counts down)
            time_limit: (start.bitfield[0] & 3 == 2).then_some(start.timer),
            first,
            last,
            players: tracks.into_iter().map(|(_, _, t)| t).collect(),
            items,
            item_start,
            fod,
            stage_events: svr_replay::stage_events::StageEvents::read(replay),
        })
    }

    /// Frame index of `frame` (clamped into the replay).
    pub fn index(&self, frame: Frame) -> usize {
        usize::try_from(frame.clamp(self.first, self.last) - self.first).unwrap_or(0)
    }

    pub fn items(&self, frame: Frame) -> &[ItemState] {
        let i = self.index(frame);
        let (Some(&a), Some(&b)) = (self.item_start.get(i), self.item_start.get(i + 1)) else {
            return &[];
        };
        self.items.get(a as usize..b as usize).unwrap_or(&[])
    }

    /// Fountain of Dreams side-platform surfaces `[left, right]` on `frame`.
    pub fn fod_platforms(&self, frame: Frame) -> Option<[f32; 2]> {
        self.fod.as_ref()?.get(self.index(frame)).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> GameFrames {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../test/fixtures")
            .join(name);
        let r = svr_replay::read_frames(&p).unwrap();
        GameFrames::from_replay(&r).unwrap()
    }

    #[test]
    fn every_fixture_converts() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../test/fixtures");
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            if p.extension().is_some_and(|x| x == "slp") {
                let r = svr_replay::read_frames(&p).unwrap();
                let g = GameFrames::from_replay(&r).unwrap();
                assert_eq!(Some(g.first), r.first_frame(), "{p:?}");
                assert_eq!(Some(g.last), r.last_frame(), "{p:?}");
                assert!(!g.players.is_empty(), "{p:?}");
                for t in &g.players {
                    assert_eq!(t.states.len(), (g.last - g.first + 1) as usize, "{p:?}");
                }
            }
        }
    }

    #[test]
    fn states_match_the_replay_rows() {
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../test/fixtures/timeout-dl-puff-ditto-v3.19.1.slp");
        let r = svr_replay::read_frames(&p).unwrap();
        let g = GameFrames::from_replay(&r).unwrap();
        assert_eq!(g.first, -123);
        assert_eq!(g.last, 28800);
        assert_eq!(g.players.len(), 2);
        for f in [-123, -39, 0, 1000, 15000, 28800] {
            let row = r.row(f).unwrap();
            for (t, pd) in g.players.iter().zip(&r.frames.ports) {
                let s = t.at(g.index(f)).unwrap();
                assert_eq!(s.x, pd.leader.post.position.x.values()[row], "{f}");
                assert_eq!(s.y, pd.leader.post.position.y.values()[row], "{f}");
                assert_eq!(s.state, pd.leader.post.state.values()[row], "{f}");
                assert_eq!(s.percent, pd.leader.post.percent.values()[row], "{f}");
                assert_eq!(s.character, 15, "Jigglypuff");
            }
        }
        // Clamped lookups.
        assert_eq!(g.index(-1000), 0);
        assert_eq!(g.index(99999), (28800 + 123) as usize);
    }

    #[test]
    fn ports_names_and_followers() {
        let g = fixture("doubles-lras-v3.19.1.slp");
        let ports: Vec<u8> = g.players.iter().map(|t| t.port).collect();
        assert_eq!(ports, [0, 1, 2, 3]);
        assert!(g.players.iter().all(|t| !t.follower));
        let g = fixture("ko-fd-puff-falcon-v3.20.slp");
        // Anonymized netplay names.
        assert_eq!(g.players[0].name.as_deref(), Some("Player 1"));
        assert_eq!(
            g.players[1].at(g.index(0)).map(|s| s.character),
            Some(0),
            "Falcon"
        );
    }

    #[test]
    fn fod_platforms_follow_the_events() {
        let g = fixture("lras-fod-fox-puff-v3.19.0.slp");
        // Before any event: the start heights every FoD game has.
        assert_eq!(g.fod_platforms(-123), Some([16.125, 22.125]));
        assert_eq!(g.fod_platforms(744), Some([16.125, 22.125]));
        // Platform 1 (left) moves from frame 745 on; the right one stays.
        let [l, r] = g.fod_platforms(745).unwrap();
        assert_eq!((l, r), (fod_surface(20.15), 22.125));
        let [l, r] = g.fod_platforms(800).unwrap();
        assert!(l > 19.0 && r == 22.125, "{l}");
        assert_eq!(fixture("ko-fd-puff-falcon-v3.20.slp").fod_platforms(0), None);
    }

    #[test]
    fn items_are_listed_per_frame() {
        let g = fixture("broken-truncated.slp");
        let total: usize = (g.first..=g.last).map(|f| g.items(f).len()).sum();
        assert_eq!(total, 236);
        assert!(g.items(g.first).is_empty());
    }

    #[test]
    fn item_state_age_counts_by_spawn_id() {
        let g = fixture("broken-truncated.slp");
        let mut checked = 0;
        for f in g.first + 1..=g.last {
            for it in g.items(f) {
                let before = g.items(f - 1).iter().find(|p| p.spawn_id == it.spawn_id);
                match before {
                    Some(p) if p.state == it.state && p.kind == it.kind => {
                        assert_eq!(it.state_age, p.state_age + 1);
                        checked += 1;
                    }
                    _ => assert_eq!(it.state_age, 0),
                }
            }
        }
        assert!(checked > 0);
    }
}
