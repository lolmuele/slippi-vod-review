//! What the stats read from a replay: per frame and player, the few pre- and post-frame fields
//! slippi-js's stat computers use. Extracted once from [`svr_replay::Replay`], so the computers are
//! plain functions over plain data (and the tests can build games by hand).

use svr_core::Frame;
use svr_core::consts::FIRST_FRAME;
use svr_replay::Replay;
use svr_replay::peppi::frame::immutable::Data;

/// A player in the game's settings (slippi-js `settings.players`), in settings order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Player {
    /// Port index, 0 = P1 (slippi-js `playerIndex`).
    pub index: u8,
    /// Team id in team games.
    pub team: Option<u8>,
}

/// Pre-frame update fields (the controller inputs).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pre {
    /// Physical buttons bitfield (slippi-js `physicalButtons`).
    pub buttons: u16,
    pub joystick: [f32; 2],
    pub cstick: [f32; 2],
    /// Physical L and R trigger, 0–1.
    pub triggers: [f32; 2],
}

/// Post-frame update fields (the character's state after the frame).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Post {
    /// Action state id.
    pub state: u16,
    /// Frames since the action state started; missing before Slippi 0.2.
    pub state_age: Option<f32>,
    pub percent: f32,
    pub stocks: u8,
    pub last_attack_landed: u8,
    pub x: f32,
    pub y: f32,
    /// +1 facing right, −1 facing left.
    pub direction: f32,
    /// 0 = not an aerial landing, 1 = L-cancelled, 2 = missed; missing before Slippi 2.0.
    pub l_cancel: Option<u8>,
    /// Internal character id.
    pub character: u8,
    /// In the air (5.1); missing before Slippi 2.0.
    pub airborne: Option<bool>,
    /// Jumps left, the ground jump included (5.1); missing before Slippi 2.0.
    pub jumps_left: Option<u8>,
    /// Shield health, 60 when full (5.1).
    pub shield: f32,
    /// Port index of the player who last hit this one (5.1); `None` when nobody did.
    pub last_hit_by: Option<u8>,
    /// 0 = vulnerable, 1 = invulnerable, 2 = intangible (9.1); missing before Slippi 2.1.
    pub hurtbox: Option<u8>,
    /// Hitlag frames left (9.6); missing before Slippi 3.8.
    pub hitlag: Option<f32>,
    /// Knockback velocity (x, y) in units per frame, after DI (9.6); missing before Slippi 3.5.
    pub knockback: Option<[f32; 2]>,
}

/// One player (the port's leader; Nana is ignored, like slippi-js) on one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PlayerFrame {
    pub pre: Pre,
    pub post: Post,
}

/// One frame: the players by port index.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GameFrame {
    pub frame: Frame,
    pub players: [Option<PlayerFrame>; 4],
}

impl GameFrame {
    pub fn player(&self, index: u8) -> Option<&PlayerFrame> {
        self.players.get(usize::from(index))?.as_ref()
    }
}

/// A game as the stats read it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Game {
    pub players: Vec<Player>,
    pub is_teams: bool,
    /// Stage id (Slippi's, as in slippi-js `settings.stageId`) (5.1).
    pub stage: u16,
    /// Every frame from [`FIRST_FRAME`] on, in order, up to the first frame that is missing or
    /// lacks a player (slippi-js only computes stats on completely received frames, in order).
    pub frames: Vec<GameFrame>,
    /// The latest frame the replay has (slippi-js `lastFrame`); may be after the last of `frames`.
    pub latest_frame: Frame,
    /// The replay has a Game End event.
    pub complete: bool,
}

impl Game {
    /// The frame with number `frame`, if it is in [`Game::frames`].
    pub fn frame(&self, frame: Frame) -> Option<&GameFrame> {
        let first = self.frames.first()?.frame;
        let i = usize::try_from(i64::from(frame) - i64::from(first)).ok()?;
        self.frames.get(i)
    }
}

/// Value of an arrow column at `row` (peppi doesn't re-export arrow2's types, so these are macros).
macro_rules! at {
    ($col:expr, $row:expr) => {
        $col.values().get($row).copied().unwrap_or_default()
    };
}

/// Value of an optional (version-dependent) column at `row`.
macro_rules! opt_at {
    ($col:expr, $row:expr) => {
        $col.as_ref().and_then(|c| c.values().get($row).copied())
    };
}

fn read_player(data: &Data, row: usize) -> Option<PlayerFrame> {
    let valid = data.validity.as_ref().is_none_or(|b| b.get_bit(row))
        && data.post.validity.as_ref().is_none_or(|b| b.get_bit(row));
    if !valid || row >= data.post.state.len() {
        return None;
    }
    let (pre, post) = (&data.pre, &data.post);
    Some(PlayerFrame {
        pre: Pre {
            buttons: at!(pre.buttons_physical, row),
            joystick: [at!(pre.joystick.x, row), at!(pre.joystick.y, row)],
            cstick: [at!(pre.cstick.x, row), at!(pre.cstick.y, row)],
            triggers: [
                at!(pre.triggers_physical.l, row),
                at!(pre.triggers_physical.r, row),
            ],
        },
        post: Post {
            state: at!(post.state, row),
            state_age: opt_at!(post.state_age, row),
            percent: at!(post.percent, row),
            stocks: at!(post.stocks, row),
            last_attack_landed: at!(post.last_attack_landed, row),
            x: at!(post.position.x, row),
            y: at!(post.position.y, row),
            direction: at!(post.direction, row),
            l_cancel: opt_at!(post.l_cancel, row),
            character: at!(post.character, row),
            airborne: opt_at!(post.airborne, row).map(|a: u8| a != 0),
            jumps_left: opt_at!(post.jumps, row),
            shield: at!(post.shield, row),
            last_hit_by: Some(at!(post.last_hit_by, row)).filter(|&p: &u8| p < 4),
            hurtbox: opt_at!(post.hurtbox_state, row),
            hitlag: opt_at!(post.hitlag, row),
            knockback: post.velocities.as_ref().and_then(|v| {
                Some([
                    v.knockback_x.values().get(row).copied()?,
                    v.knockback_y.values().get(row).copied()?,
                ])
            }),
        },
    })
}

impl Game {
    pub fn from_replay(replay: &Replay) -> Self {
        let start = &replay.summary.start;
        let players: Vec<Player> = start
            .players
            .iter()
            .map(|p| Player {
                index: p.port as u8,
                team: p.team.map(|t| t.color),
            })
            .collect();
        let cols = &replay.frames;

        let mut frames = Vec::new();
        let mut frame = FIRST_FRAME;
        while let Some(row) = replay.row(frame) {
            let mut gf = GameFrame {
                frame,
                players: [None; 4],
            };
            for pd in &cols.ports {
                if let Some(slot) = gf.players.get_mut(pd.port as usize) {
                    *slot = read_player(&pd.leader, row);
                }
            }
            // With more than two players, those out of stocks have no frames any more: the game goes on.
            let missing = players.iter().filter(|p| gf.player(p.index).is_none()).count();
            if missing > 0 && (players.len() <= 2 || missing == players.len()) {
                break;
            }
            frames.push(gf);
            frame += 1;
        }

        Self {
            players,
            is_teams: start.is_teams,
            stage: start.stage,
            frames,
            latest_frame: replay.last_frame().unwrap_or(FIRST_FRAME),
            complete: replay.summary.end.is_some(),
        }
    }
}
