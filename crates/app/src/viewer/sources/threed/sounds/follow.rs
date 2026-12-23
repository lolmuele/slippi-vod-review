//! The sounds follow the player: those of the frames shown since the last picture, none while it
//! is paused, no burst of what lies between after a jump.

use super::{Act, Sounds};
use crate::audio::{Player, Timed, What};
use crate::viewer::sources::video::Sound;
use svr_core::Frame;

/// What the player shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shows {
    pub frame: Frame,
    pub first: Frame,
    pub last: Frame,
    pub playing: bool,
    pub speed: f32,
}

/// What follows from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Heard {
    /// Nothing new: it stands still.
    Nothing,
    Hush,
    /// It goes on: what is after the one frame up to the other.
    Until(Frame, Frame),
    /// The same, and then the match is over.
    End(Frame, Frame),
}

/// Pictures may be so many seconds of the match apart before they count as a jump.
const JUMP: f32 = 0.25;

/// Where the player was when it last played.
#[derive(Clone, Copy, Debug, Default)]
struct Follow {
    last: Option<Frame>,
    /// The match is over and its last sounds are heard, unless the player moves away.
    rings: Option<Frame>,
}

impl Follow {
    fn step(&mut self, now: Shows) -> Heard {
        let n = now.frame;
        let most = ((JUMP * 60.0 * now.speed.max(1.0)) as Frame).max(1);
        let goes_on = |last: Frame| (last..=last.saturating_add(most)).contains(&n);
        if !now.playing {
            if self.rings.is_some_and(|at| at == n) {
                return Heard::Nothing;
            }
            let rang = self.rings.take().is_some();
            return match self.last.take() {
                Some(last) if goes_on(last) && n >= now.last => {
                    self.rings = Some(n);
                    Heard::End(last, n)
                }
                None if !rang => Heard::Nothing,
                _ => Heard::Hush,
            };
        }
        let rang = self.rings.take().is_some();
        match self.last.replace(n) {
            Some(last) if goes_on(last) => Heard::Until(last, n),
            // (from the start: with its first frame's)
            None if !rang => Heard::Until(if n <= now.first { n - 1 } else { n }, n),
            _ => Heard::Hush,
        }
    }
}

/// How loud a volume setting makes the sounds: as the HQ video's player does it.
fn gain(sound: Sound) -> f32 {
    if sound.muted {
        return 0.0;
    }
    (f32::from(sound.volume.min(100)) / 100.0).powi(3)
}

/// Plays a match's sounds along with its picture.
#[derive(Default)]
pub struct Playing {
    follow: Follow,
    /// Made once there is something to hear.
    player: Option<Player>,
}

impl Playing {
    /// The player shows `now` (`None`: something else is in view), with the sounds of the match.
    pub fn follow(&mut self, sounds: &Sounds, now: Option<Shows>, sound: Sound) {
        let heard = match now {
            Some(now) => self.follow.step(now),
            None => {
                let was = std::mem::take(&mut self.follow);
                if was.last.is_some() || was.rings.is_some() {
                    Heard::Hush
                } else {
                    Heard::Nothing
                }
            }
        };
        let speed = now.map_or(1.0, |n| n.speed).max(0.05);
        match heard {
            Heard::Nothing => {}
            Heard::Hush => {
                if let Some(p) = &self.player {
                    p.hush();
                }
            }
            Heard::Until(from, to) | Heard::End(from, to) => {
                let player = self
                    .player
                    .get_or_insert_with(|| Player::new(sounds.library.clone()));
                player.go(timed(sounds, from, to, speed), gain(sound));
                if matches!(heard, Heard::End(..)) {
                    player.ring_out();
                }
            }
        }
    }
}

/// The sounds after `from` up to `to`, as far apart as their frames are at that speed.
fn timed(sounds: &Sounds, from: Frame, to: Frame, speed: f32) -> Vec<Timed> {
    let all = sounds.between(from, to).iter();
    all.map(|c| Timed {
        after: (c.frame - from - 1) as f32 / 60.0 / speed,
        what: match c.act {
            Act::Start(s) => What::Start(s),
            Act::Stop(track) => What::Stop(track),
        },
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::super::{List, When};
    use super::*;

    fn at(frame: Frame, playing: bool) -> Shows {
        Shows {
            frame,
            first: -123,
            last: 1000,
            playing,
            speed: 1.0,
        }
    }

    #[test]
    fn it_follows_the_player() {
        let mut f = Follow::default();
        assert_eq!(f.step(at(-123, false)), Heard::Nothing);
        assert_eq!(f.step(at(-123, true)), Heard::Until(-124, -123));
        assert_eq!(f.step(at(-122, true)), Heard::Until(-123, -122));
        // a slow picture
        assert_eq!(f.step(at(-118, true)), Heard::Until(-122, -118));
        // jumps, forward and back
        assert_eq!(f.step(at(500, true)), Heard::Hush);
        assert_eq!(f.step(at(501, true)), Heard::Until(500, 501));
        assert_eq!(f.step(at(300, true)), Heard::Hush);
        // paused, stepped through, and on
        assert_eq!(f.step(at(300, false)), Heard::Hush);
        assert_eq!(f.step(at(301, false)), Heard::Nothing);
        assert_eq!(f.step(at(301, true)), Heard::Until(301, 301));
        assert_eq!(f.step(at(302, true)), Heard::Until(301, 302));
        // faster: further apart
        let fast = |n| Shows {
            speed: 4.0,
            ..at(n, true)
        };
        assert_eq!(f.step(fast(340)), Heard::Until(302, 340));
    }

    #[test]
    fn the_end_is_heard_out() {
        let mut f = Follow::default();
        f.step(at(998, true));
        assert_eq!(f.step(at(1000, false)), Heard::End(998, 1000));
        assert_eq!(f.step(at(1000, false)), Heard::Nothing);
        // away from it
        assert_eq!(f.step(at(400, false)), Heard::Hush);
        assert_eq!(f.step(at(400, false)), Heard::Nothing);
        // or played again
        f.step(at(999, true));
        f.step(at(1000, false));
        assert_eq!(f.step(at(-123, true)), Heard::Hush);
    }

    #[test]
    fn sounds_are_as_far_apart_as_their_frames() {
        let mut l = List::default();
        for n in 10..14 {
            l.plain(n, When::Rest, n as u32);
        }
        let s = Sounds {
            cues: l.done(),
            library: Default::default(),
        };
        let after = |v: Vec<Timed>| v.iter().map(|t| (t.after * 600.0).round()).collect::<Vec<_>>();
        assert_eq!(after(timed(&s, 10, 13, 1.0)), [0.0, 10.0, 20.0]);
        assert_eq!(after(timed(&s, 10, 13, 2.0)), [0.0, 5.0, 10.0]);
        let quiet = Sound {
            volume: 50,
            muted: false,
        };
        assert_eq!(gain(quiet), 0.125);
        assert_eq!(gain(Sound { muted: true, ..quiet }), 0.0);
    }
}
