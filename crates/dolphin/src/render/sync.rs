//! Which replay frames a whole-game dump holds, and the sync check (R1, measured again for
//! whole games in 6.2).
//!
//! Dolphin is asked to start one frame before the game ([`REQUEST_START`]). It then shows every
//! frame from [`FIRST_FRAME`] on, but its dump starts [`HEAD_NOT_DUMPED`] frames later (measured on
//! three dumps of two replays with the game timer and the frame a hit's percent appears), and the
//! last 3–4 frames before it is stopped are never dumped (R1). Dolphin is given the game's last
//! frame as its end frame and stopped once it shows it, so the final video is: the first dumped frame repeated to fill the head, the dump, and
//! its last frame repeated to fill the tail (the frozen "GAME!" screen). Video frame `k` then
//! shows replay frame `FIRST_FRAME + k`.

use svr_core::Frame;
use svr_core::consts::FIRST_FRAME;
use svr_core::msg::RenderInfo;

/// The comm file's `startFrame` for a whole game.
pub const REQUEST_START: Frame = FIRST_FRAME - 1;

/// Frames at the start of a game that are shown but not dumped.
pub const HEAD_NOT_DUMPED: u32 = 2;

/// The frames before the stop that are never dumped: R1 saw 3 or 4 when Dolphin was given the
/// end frame (it then waits on the frame after it); fewer when it plays on while stopping.
pub const TAIL_NOT_DUMPED: std::ops::RangeInclusive<u32> = 0..=4;

/// More missing frames than this at the end, and the dump is treated as broken.
const TAIL_LIMIT: u32 = 30;

pub const FPS: u32 = 60;

/// What Dolphin reported while dumping: the `[CURRENT_FRAME]` lines, summed up.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FrameLog {
    pub first: Option<Frame>,
    pub last: Option<Frame>,
    pub count: u32,
    /// A frame that wasn't the one after the last (a skip, a repeat or a jump back).
    pub out_of_order: u32,
}

impl FrameLog {
    pub fn push(&mut self, frame: Frame) {
        if let Some(last) = self.last
            && frame != last + 1
        {
            self.out_of_order += 1;
        }
        self.first.get_or_insert(frame);
        self.last = Some(frame);
        self.count += 1;
    }
}

/// Check a whole-game dump of a game ending on `game_end`, holding `dumped` video frames, and
/// say how to turn it into the final video.
pub fn check(log: &FrameLog, game_end: Frame, dumped: u32) -> Result<RenderInfo, String> {
    let total = u32::try_from(game_end - FIRST_FRAME + 1)
        .map_err(|_| format!("the game ends on frame {game_end}, before it starts"))?;
    if dumped == 0 {
        return Err("Dolphin dumped no frames".into());
    }
    let shown_all = log.first == Some(FIRST_FRAME) && log.last.is_some_and(|l| l >= game_end);
    let wanted = total.saturating_sub(HEAD_NOT_DUMPED);
    if dumped > wanted {
        // More than expected: keep the start (where the mapping was measured), cut the rest.
        return Ok(RenderInfo {
            start_frame: FIRST_FRAME,
            frame_count: total,
            fps: FPS,
            verified: false,
            padded_head: HEAD_NOT_DUMPED,
            padded_tail: 0,
        });
    }
    let tail = wanted - dumped;
    if tail > TAIL_LIMIT {
        return Err(format!(
            "the dump is missing {tail} frames at the end (Dolphin was stopped early?)"
        ));
    }
    Ok(RenderInfo {
        start_frame: FIRST_FRAME,
        frame_count: total,
        fps: FPS,
        verified: shown_all && log.out_of_order == 0 && TAIL_NOT_DUMPED.contains(&tail),
        padded_head: HEAD_NOT_DUMPED,
        padded_tail: tail,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(from: Frame, to: Frame) -> FrameLog {
        let mut l = FrameLog::default();
        for f in from..=to {
            l.push(f);
        }
        l
    }

    #[test]
    fn frame_log_notices_skips_and_repeats() {
        let l = log(-123, 120);
        assert_eq!(
            (l.first, l.last, l.count, l.out_of_order),
            (Some(-123), Some(120), 244, 0)
        );
        let mut l = log(-123, 10);
        l.push(10);
        l.push(12);
        assert_eq!(l.out_of_order, 2);
    }

    /// The dumps measured for 6.2 (Xvfb, Dolphin 3.7.0): stopped on frame 120 and 200, they
    /// held 239 and 319 frames, the first one being frame -121.
    #[test]
    fn measured_dumps_verify() {
        for (end, dumped) in [(120, 239), (200, 319)] {
            let info = check(&log(-123, end), end, dumped).unwrap();
            assert_eq!(
                info,
                RenderInfo {
                    start_frame: -123,
                    frame_count: (end + 124) as u32,
                    fps: 60,
                    verified: true,
                    padded_head: 2,
                    padded_tail: 3,
                }
            );
            assert_eq!(info.padded_head + dumped + info.padded_tail, info.frame_count);
        }
        // Four frames short at the end is still what R1 saw.
        assert!(check(&log(-123, 120), 120, 238).unwrap().verified);
    }

    #[test]
    fn suspicious_dumps_are_not_verified() {
        // A skipped frame.
        let mut l = log(-123, 50);
        l.push(52);
        for f in 53..=120 {
            l.push(f);
        }
        assert!(!check(&l, 120, 239).unwrap().verified);
        // Didn't start at the first frame.
        assert!(!check(&log(-100, 120), 120, 239).unwrap().verified);
        // Stopped before the game's end.
        assert!(!check(&log(-123, 110), 120, 239).unwrap().verified);
        // Too many frames: cut to the game's length, not verified.
        let info = check(&log(-123, 120), 120, 300).unwrap();
        assert_eq!(
            (info.verified, info.frame_count, info.padded_tail),
            (false, 244, 0)
        );
        // One frame short (Dolphin played on while stopping) is fine.
        assert!(check(&log(-123, 120), 120, 241).unwrap().verified);
        // Ten frames short: padded, but not what Dolphin normally does.
        let info = check(&log(-123, 120), 120, 232).unwrap();
        assert_eq!((info.verified, info.padded_tail), (false, 10));
    }

    #[test]
    fn broken_dumps_fail() {
        assert!(check(&log(-123, 120), 120, 0).is_err());
        assert!(check(&log(-123, 120), 120, 100).is_err(), "100 frames missing");
        assert!(check(&FrameLog::default(), -200, 10).is_err());
    }
}
