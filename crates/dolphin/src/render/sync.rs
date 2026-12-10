//! Which replay frames a whole-game dump holds, and the sync check (R1, measured again for
//! whole games in 6.2).
//!
//! Dolphin is asked to start at [`REQUEST_START`], a little after the game's first frame: it
//! fast-forwards there and dumps from the frame after it on (R1's rule, video frame k = replay
//! frame `startFrame + 1 + k`; measured again in 6.2 by the game timer in six dumps: with a
//! second Dolphin running, on a fresh Xvfb, with a short end frame and the game's). Asked to start before the game instead, its dump starts whenever it has
//! booted: 2 frames late in one run, 4 in another, so that isn't used. Dolphin is given the game's
//! last frame as its end frame and stopped once it shows it; the last few frames before the stop
//! aren't dumped ([`TAIL_NOT_DUMPED`]). ffmpeg places the dumped frames by position, not by the
//! AVI's timestamps (see `ffmpeg::Encode`). The final video is the first dumped frame repeated for the
//! [`HEAD`] frames before it (the "Ready" zoom), the dump, and its last frame repeated for the
//! missing tail (the frozen "GAME!" screen), so video frame `k` shows replay frame
//! `FIRST_FRAME + k`.

use svr_core::Frame;
use svr_core::consts::FIRST_FRAME;
use svr_core::msg::RenderInfo;

/// The comm file's `startFrame` for a whole game.
pub const REQUEST_START: Frame = -110;

/// Frames before the first dumped one (`REQUEST_START + 1`), filled with copies of it.
pub const HEAD: u32 = (REQUEST_START + 1 - FIRST_FRAME) as u32;

/// The frames before the stop that weren't dumped: R1 saw 3 or 4, 6.2 saw 0 to 5 (it depends on
/// how far Dolphin plays while it's being stopped). They're the frozen end of the game, so this
/// doesn't move the rest of the video; more than this is treated as a broken dump.
pub const TAIL_NOT_DUMPED: std::ops::RangeInclusive<u32> = 0..=8;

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
    let shown_all = log.first == Some(REQUEST_START) && log.last.is_some_and(|l| l >= game_end);
    let wanted = total.saturating_sub(HEAD);
    if dumped > wanted {
        // More than expected: keep the start (where the mapping was measured), cut the rest.
        return Ok(RenderInfo {
            start_frame: FIRST_FRAME,
            frame_count: total,
            fps: FPS,
            verified: false,
            padded_head: HEAD,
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
        padded_head: HEAD,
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
        let l = log(-110, 120);
        assert_eq!(
            (l.first, l.last, l.count, l.out_of_order),
            (Some(-110), Some(120), 231, 0)
        );
        let mut l = log(-110, 10);
        l.push(10);
        l.push(12);
        assert_eq!(l.out_of_order, 2);
    }

    /// The dumps measured for 6.2 (Xvfb, Dolphin 3.7.0, two runs, one with a second Dolphin
    /// running): asked to start at -110 and stopped on frame 30, they held 137 frames, the first
    /// being frame -109 (the timer reads 7:59.98 on frame 1, video frame 110).
    #[test]
    fn measured_dumps_verify() {
        assert_eq!(HEAD, 14);
        let info = check(&log(-110, 30), 30, 137).unwrap();
        assert_eq!(
            info,
            RenderInfo {
                start_frame: -123,
                frame_count: 154,
                fps: 60,
                verified: true,
                padded_head: 14,
                padded_tail: 3,
            }
        );
        assert_eq!(info.padded_head + 137 + info.padded_tail, info.frame_count);
        // Four frames short at the end is still what R1 saw.
        assert!(check(&log(-110, 30), 30, 136).unwrap().verified);
    }

    #[test]
    fn suspicious_dumps_are_not_verified() {
        // A skipped frame.
        let mut l = log(-110, 0);
        l.push(2);
        for f in 3..=30 {
            l.push(f);
        }
        assert!(!check(&l, 30, 137).unwrap().verified);
        // Didn't start where asked.
        assert!(!check(&log(-123, 30), 30, 137).unwrap().verified);
        // Stopped before the game's end.
        assert!(!check(&log(-110, 20), 30, 137).unwrap().verified);
        // Too many frames: cut to the game's length, not verified.
        let info = check(&log(-110, 30), 30, 200).unwrap();
        assert_eq!(
            (info.verified, info.frame_count, info.padded_tail),
            (false, 154, 0)
        );
        // A few frames short at the end is normal; ten isn't.
        assert!(check(&log(-110, 30), 30, 140).unwrap().verified);
        let info = check(&log(-110, 30), 30, 130).unwrap();
        assert_eq!((info.verified, info.padded_tail), (false, 10));
    }

    #[test]
    fn broken_dumps_fail() {
        assert!(check(&log(-110, 30), 30, 0).is_err());
        assert!(check(&log(-110, 30), 30, 50).is_err(), "90 frames missing");
        assert!(check(&FrameLog::default(), -200, 10).is_err());
    }
}
