//! Game and playback constants. Time is always an integer Slippi frame index ([`crate::Frame`]).

use crate::Frame;

/// Melee runs at 60 frames per second.
pub const FPS: i32 = 60;

/// The first frame of every replay (Slippi frame indices start at −123).
pub const FIRST_FRAME: Frame = -123;

/// The first frame where players can act (the "GO!" ends here).
pub const FIRST_PLAYABLE_FRAME: Frame = -39;

/// Skip sizes for the transport controls and keybinds (plan 2.3 / 2.4).
pub const SKIP_SMALL: Frame = FPS; // 1 s
pub const SKIP_LARGE: Frame = 10 * FPS; // 10 s

/// Playback speed presets (plan 2.1).
pub const SPEED_PRESETS: [f32; 7] = [0.1, 0.25, 0.5, 0.75, 1.0, 1.5, 2.0];

/// Convert a frame index to seconds since the first playable frame, for display only.
/// Never store the result (AGENTS.md).
pub fn frame_to_display_seconds(frame: Frame) -> f64 {
    f64::from(frame.saturating_sub(FIRST_PLAYABLE_FRAME)) / f64::from(FPS)
}

/// Format a frame as the in-game clock style `m:ss.ff` (ff = frame within the second, 0–59),
/// counted from the first playable frame. Frames before it are shown as `-m:ss.ff`.
pub fn format_frame_time(frame: Frame) -> String {
    let rel = frame.saturating_sub(FIRST_PLAYABLE_FRAME);
    let sign = if rel < 0 { "-" } else { "" };
    let rel = rel.unsigned_abs();
    let fps = FPS.unsigned_abs();
    let secs = rel / fps;
    format!("{sign}{}:{:02}.{:02}", secs / 60, secs % 60, rel % fps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_frame_time_counts_from_first_playable_frame() {
        assert_eq!(format_frame_time(FIRST_PLAYABLE_FRAME), "0:00.00");
        assert_eq!(format_frame_time(FIRST_PLAYABLE_FRAME + 59), "0:00.59");
        assert_eq!(format_frame_time(FIRST_PLAYABLE_FRAME + 60), "0:01.00");
        assert_eq!(format_frame_time(FIRST_PLAYABLE_FRAME + 8 * 60 * 60), "8:00.00");
        assert_eq!(format_frame_time(FIRST_FRAME), "-0:01.24");
        // A number somebody typed, not a crash.
        assert!(!format_frame_time(Frame::MAX).starts_with('-'));
        assert!(format_frame_time(Frame::MIN).starts_with('-'));
    }

    #[test]
    fn display_seconds() {
        assert_eq!(frame_to_display_seconds(FIRST_PLAYABLE_FRAME + 90), 1.5);
    }

    #[test]
    fn speed_presets_are_sorted_and_include_1x() {
        assert!(SPEED_PRESETS.windows(2).all(|w| w[0] < w[1]));
        assert!(SPEED_PRESETS.contains(&1.0));
    }
}
