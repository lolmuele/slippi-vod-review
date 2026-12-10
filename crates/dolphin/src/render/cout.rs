//! The lines playback Dolphin prints with `--cout` (R1): `[PLAYBACK_START_FRAME] n`,
//! `[GAME_END_FRAME] n`, then one `[CURRENT_FRAME] n` per frame shown. Lines can carry NUL
//! bytes, so they're read as bytes.

use svr_core::Frame;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CoutLine {
    CurrentFrame(Frame),
    GameEndFrame(Frame),
    PlaybackStartFrame(Frame),
    PlaybackEndFrame(Frame),
    /// Anything else (the file path, `[LRAS]`, ffmpeg's warnings).
    Other,
}

pub fn parse(raw: &[u8]) -> CoutLine {
    let text = String::from_utf8_lossy(raw);
    let line = text.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    let Some((tag, rest)) = line.split_once(']') else {
        return CoutLine::Other;
    };
    let Ok(n) = rest.trim().parse::<Frame>() else {
        return CoutLine::Other;
    };
    match tag {
        "[CURRENT_FRAME" => CoutLine::CurrentFrame(n),
        "[GAME_END_FRAME" => CoutLine::GameEndFrame(n),
        "[PLAYBACK_START_FRAME" => CoutLine::PlaybackStartFrame(n),
        "[PLAYBACK_END_FRAME" => CoutLine::PlaybackEndFrame(n),
        _ => CoutLine::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines() {
        assert_eq!(parse(b"[CURRENT_FRAME] -123\n"), CoutLine::CurrentFrame(-123));
        assert_eq!(
            parse(b"\0\0[CURRENT_FRAME] 1200\0\r\n"),
            CoutLine::CurrentFrame(1200)
        );
        assert_eq!(parse(b"[GAME_END_FRAME] 1365"), CoutLine::GameEndFrame(1365));
        assert_eq!(
            parse(b"[PLAYBACK_START_FRAME] -124"),
            CoutLine::PlaybackStartFrame(-124)
        );
        assert_eq!(
            parse(b"[PLAYBACK_END_FRAME] 200"),
            CoutLine::PlaybackEndFrame(200)
        );
        assert_eq!(parse(b"[FILE_PATH] /a/b.slp"), CoutLine::Other);
        assert_eq!(parse(b"[LRAS]"), CoutLine::Other);
        assert_eq!(
            parse(b"[swscaler @ 0x7e] Warning: data is not aligned!"),
            CoutLine::Other
        );
        assert_eq!(parse(&[0xff, 0xfe]), CoutLine::Other);
    }
}
