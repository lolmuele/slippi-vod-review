//! ffmpeg: counting a dump's frames and making the final video (R1's settings: H.264, a key
//! frame every 30 frames so seeking stays quick, AAC audio). Progress comes from
//! `-progress pipe:1` (`frame=<n>` lines).

use std::ffi::OsString;
use std::io::{self, BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(windows)]
const EXE: &str = "ffmpeg.exe";
#[cfg(not(windows))]
const EXE: &str = "ffmpeg";

/// ffmpeg next to our own program (Windows ships one with the app, 8.1), else on `PATH`.
pub fn find() -> Option<PathBuf> {
    let own = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join(EXE)));
    let path = std::env::var_os("PATH").unwrap_or_default();
    own.into_iter()
        .chain(std::env::split_paths(&path).map(|d| d.join(EXE)))
        .find(|p| p.is_file())
}

/// Arguments that decode the video stream to nowhere, counting its frames (`-c copy` would be
/// quicker, but ffmpeg 6 then reports no frame count; decoding a dump runs at ~1,000 frames/s).
pub fn count_args(video: &Path) -> Vec<OsString> {
    let mut a: Vec<OsString> = ["-nostdin", "-hide_banner", "-loglevel", "error", "-i"]
        .map(OsString::from)
        .to_vec();
    a.push(video.into());
    a.extend(
        [
            "-map",
            "0:v:0",
            "-fps_mode",
            "passthrough",
            "-f",
            "null",
            "-progress",
            "pipe:1",
            "-nostats",
            "-",
        ]
        .map(OsString::from),
    );
    a
}

/// What goes into the final video.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Encode {
    pub video: PathBuf,
    pub audio: Option<PathBuf>,
    pub out: PathBuf,
    /// Copies of the first frame put in front.
    pub head: u32,
    /// Copies of the last frame put at the end.
    pub tail: u32,
    /// The final video's length in frames (cuts a dump that is too long).
    pub frames: u32,
    pub fps: u32,
}

impl Encode {
    pub fn args(&self) -> Vec<OsString> {
        let mut a: Vec<OsString> = ["-nostdin", "-hide_banner", "-loglevel", "error", "-y", "-i"]
            .map(OsString::from)
            .to_vec();
        a.push(self.video.clone().into());
        if let Some(audio) = &self.audio {
            a.push("-i".into());
            a.push(audio.clone().into());
        }
        let seconds = f64::from(self.frames) / f64::from(self.fps);
        // Frames are placed by their position, not the dump's timestamps: Dolphin's AVI leaves a
        // one-frame gap after its first frame, which a constant frame rate would fill with a
        // copy, shifting the rest of the video by a frame (found in 6.2).
        let mut filter = format!(
            "[0:v]setpts=N/({fps}*TB),tpad=start={}:start_mode=clone:stop={}:stop_mode=clone,trim=end_frame={},setpts=PTS-STARTPTS[v]",
            self.head,
            self.tail,
            self.frames,
            fps = self.fps
        );
        if self.audio.is_some() {
            // Exactly as long as the video.
            filter += &format!(";[1:a]apad,atrim=end={seconds:.6},asetpts=PTS-STARTPTS[a]");
        }
        a.push("-filter_complex".into());
        a.push(filter.into());
        a.extend(["-map", "[v]"].map(OsString::from));
        if self.audio.is_some() {
            a.extend(["-map", "[a]", "-c:a", "aac", "-b:a", "128k"].map(OsString::from));
        }
        a.extend(
            [
                "-c:v", "libx264", "-preset", "veryfast", "-crf", "23", "-g", "30", "-pix_fmt", "yuv420p",
            ]
            .map(OsString::from),
        );
        a.extend(["-r".into(), self.fps.to_string().into()]);
        a.extend(
            [
                "-movflags",
                "+faststart",
                "-f",
                "mp4",
                "-progress",
                "pipe:1",
                "-nostats",
            ]
            .map(OsString::from),
        );
        a.push(self.out.clone().into());
        a
    }
}

/// The frame number in a `-progress` line (`frame=123`).
pub fn progress_frame(line: &str) -> Option<u32> {
    line.trim().strip_prefix("frame=")?.trim().parse().ok()
}

/// Run ffmpeg with `args`, calling `progress` with each frame count it reports. Returns the
/// last count. Stops (and fails) when `cancel` is set.
pub fn run(
    ffmpeg: &Path,
    args: &[OsString],
    cancel: &AtomicBool,
    mut progress: impl FnMut(u32),
) -> io::Result<u32> {
    let mut child = Command::new(ffmpeg)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stderr = child.stderr.take();
    // Read stderr on the side so a chatty ffmpeg never blocks on a full pipe.
    let errors = std::thread::spawn(move || {
        let mut text = Vec::new();
        if let Some(mut e) = stderr {
            let _ = io::Read::read_to_end(&mut e, &mut text);
        }
        // It can name a file whose name isn't UTF-8.
        String::from_utf8_lossy(&text).into_owned()
    });
    let mut last = 0;
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).lines() {
            let Ok(line) = line else { break };
            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                break;
            }
            if let Some(n) = progress_frame(&line) {
                last = n;
                progress(n);
            }
        }
    }
    let status = child.wait()?;
    let errors = errors.join().unwrap_or_default();
    if cancel.load(Ordering::Relaxed) {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
    }
    if !status.success() {
        let detail = errors.lines().last().unwrap_or("").trim().to_string();
        return Err(io::Error::other(format!("ffmpeg failed ({status}): {detail}")));
    }
    Ok(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(a: &[OsString]) -> Vec<String> {
        a.iter().map(|x| x.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn progress_lines() {
        assert_eq!(progress_frame("frame=239"), Some(239));
        assert_eq!(progress_frame("frame= 12\n"), Some(12));
        assert_eq!(progress_frame("fps=60.0"), None);
        assert_eq!(progress_frame("progress=end"), None);
    }

    #[test]
    fn encode_pads_cuts_and_matches_audio() {
        let e = Encode {
            video: "d.avi".into(),
            audio: Some("d.wav".into()),
            out: "x.mp4".into(),
            head: 2,
            tail: 3,
            frames: 244,
            fps: 60,
        };
        let a = s(&e.args());
        let filter = &a[a.iter().position(|x| x == "-filter_complex").unwrap() + 1];
        assert!(filter.starts_with("[0:v]setpts=N/(60*TB),"), "{filter}");
        assert!(
            filter.contains("tpad=start=2:start_mode=clone:stop=3:stop_mode=clone"),
            "{filter}"
        );
        assert!(filter.contains("trim=end_frame=244"), "{filter}");
        assert!(filter.contains("atrim=end=4.066667"), "{filter}");
        assert!(a.windows(2).any(|w| w == ["-g", "30"]));
        assert!(a.windows(2).any(|w| w == ["-c:v", "libx264"]));
        assert_eq!(a.last().map(String::as_str), Some("x.mp4"));

        let silent = Encode { audio: None, ..e };
        let a = s(&silent.args());
        assert!(!a.iter().any(|x| x.contains("[a]") || x == "aac"));
    }

    /// With ffmpeg installed: make a 20-frame clip, count it, pad it to 25 frames and count again.
    #[test]
    fn real_ffmpeg_counts_and_pads() {
        let Some(ffmpeg) = find() else {
            eprintln!("no ffmpeg; skipped");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src.avi");
        let cancel = AtomicBool::new(false);
        let make: Vec<OsString> = [
            "-nostdin",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=size=64x48:rate=60",
            "-frames:v",
            "20",
            "-c:v",
            "mpeg4",
        ]
        .map(OsString::from)
        .into_iter()
        .chain([src.clone().into_os_string()])
        .collect();
        run(&ffmpeg, &make, &cancel, |_| {}).unwrap();
        assert_eq!(run(&ffmpeg, &count_args(&src), &cancel, |_| {}).unwrap(), 20);

        let out = dir.path().join("out.mp4");
        let e = Encode {
            video: src,
            audio: None,
            out: out.clone(),
            head: 2,
            tail: 3,
            frames: 25,
            fps: 60,
        };
        let mut seen = Vec::new();
        run(&ffmpeg, &e.args(), &cancel, |n| seen.push(n)).unwrap();
        assert_eq!(seen.last(), Some(&25));
        assert_eq!(run(&ffmpeg, &count_args(&out), &cancel, |_| {}).unwrap(), 25);
    }
}
