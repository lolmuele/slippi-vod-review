# R1 — Driving Slippi playback Dolphin + frame dumping

**Date:** 2026-12-08 · **Machine:** CachyOS, KDE Plasma (Wayland), AMD Radeon 880M · **Tested on Linux only** (no
Windows machine was available; Windows items are marked *unverified*) · **Result:** an isolated playback Dolphin can be
driven by a comm file, seeks in ~1 s, and dumps frame-exact video **in real time**, with a fixed, measured frame mapping.

## Setup

- Slippi Launcher's playback Dolphin: `~/.config/Slippi Launcher/playback/Slippi_Playback-x86_64.AppImage`, next to a
  `Sys/` folder. `--version` → **3.7.0**. Its CLI is the **Ishiiruka**-based one (wx flags: `--cout`, `--output-directory`,
  `-o`, `--hide-seekbar`, `-i/--slippi-input`), not mainline Dolphin's.
- Each run used its own user folder (`-u <dir>`) and ran inside a nested, invisible KWin session
  (`kwin_wayland --virtual --xwayland`), so nothing showed on the desktop.
- Replays: the anonymized fixtures `lras-fod-fox-puff-v3.19.0.slp` and `ko-ps-roy-puff-v3.19.1.slp`. ISO: the owner's
  NTSC 1.02 image.
- Scripts: [`R1-test/`](R1-test/). `dump_watch.py` runs Dolphin, reads `--cout`, stops it at the end frame and logs
  timings; `comm_rewrite.py` rewrites the comm file mid-playback; `run_nested.sh` is the nested-KWin wrapper.

## Answers

### Where things are
| | Linux (verified) | Windows (*unverified*) |
|---|---|---|
| Playback Dolphin | `~/.config/Slippi Launcher/playback/Slippi_Playback-x86_64.AppImage` (+ `Sys/`) | `%APPDATA%\Slippi Launcher\playback\Slippi Dolphin.exe` (believed) |
| Launcher settings | `~/.config/Slippi Launcher/Settings`, JSON, `settings.isoPath` / `settings.rootSlpPath` (0.2 already parses this) | `%APPDATA%\Slippi Launcher\Settings` |

On 2026-12-08 the owner's `Settings` file held **only `accounts`**, with no `settings` section and no `isoPath`, while the Launcher
was running. **6.1 must handle a missing ISO path**: ask the user and remember it in our own settings.

### Comm file (`-i <file>`)
```json
{"mode": "normal", "replay": "/abs/path.slp", "startFrame": 0, "endFrame": 600,
 "isRealTimeMode": false, "commandId": "<unique per command>"}
```
- With `--cout`, Dolphin prints `[FILE_PATH] …`, `[LRAS]` (if the game ended by LRAS), `[PLAYBACK_START_FRAME] n`,
  `[GAME_END_FRAME] n`, `[PLAYBACK_END_FRAME] n`, then **one `[CURRENT_FRAME] n` per frame**. Lines can carry NUL bytes:
  read them as bytes and strip.
- **Rewriting the file while Dolphin runs** (atomic replace, new `commandId`): picked up after **0.05 s**. Dolphin restarts
  the replay at −123 and fast-forwards at **~1,200 frames/s**, so frame 1000 was on screen **1.1 s** after the rewrite, and
  playback then ran in real time. Extrapolated, a seek to the end of an 8-minute game takes ~24 s. Good enough for
  "Open in Dolphin at this frame"; too slow to scrub with.
- `mode: "queue"` and `outputOverlayFiles` were not tested (not needed for 6.1/6.2).

### Isolated config
`-u <dir>` works: Dolphin creates a full user tree there (`Config/Dolphin.ini`, `Dump/`, `Logs/`, …) and leaves the user's own
config alone (no file in `~/.config/Slippi Launcher` or `~/.config/dolphin` changed). 6.1 can own one such folder and write
the few keys it needs into `Config/Dolphin.ini` and `Config/GFX.ini` before each launch.

### Frame dumping
Settings (in the isolated user folder):
```ini
; Config/Dolphin.ini
[Movie]
DumpFrames = True
DumpFramesSilent = True
[DSP]
DumpAudio = True
DumpAudioSilent = True
[Interface]
ShowSeekbar = False
; Config/GFX.ini
[Settings]
InternalResolutionFrameDumps = False
UseFFV1 = False
```
Launch: `<playback dolphin> -u <dir> -b -i <comm.json> -e <iso> --cout --output-directory <out> -o <base>` →
`<out>/<base>.avi` (MPEG-4 Part 2, **584×480**, 60 fps constant) and `<out>/<base>.wav` (PCM s16, 32 kHz; its length matches the video's to 2 ms).

| Check | Result |
|---|---|
| Boot to first frame | 2.0–4.9 s |
| Dump speed | **Real time** (600 frames in 10.0 s). Unchanged with `EmulationSpeed = 0` and with audio output and audio dump off. The cause is not found; the seek fast-forward (~1,200 fps) proves the emulator itself is fast |
| End of range | **Dolphin does not exit at `endFrame`**, even with `-b`: it stops at `endFrame + 1` and waits |
| Stopping | **SIGINT to Dolphin's process group** → exit code 0 in 0.2–0.3 s, AVI properly finalized. Killing the session instead left an AVI with no duration and damaged frames |
| Hiding the window | Not solved for the app; the tests used a nested compositor. Options for 6.2: on Linux a nested headless compositor if one is installed (`kwin_wayland --virtual`, `cage`, `Xvfb`); on Windows, an off-screen or minimized window. Needs a test on Windows |

### Frame-accurate sync (the key question)
Measured three ways: the in-game timer in a 0–600 dump, and the frame where a hit's percent appears in the HUD in two
ranges (data: P2 0 → 5 % at frame 89 and 0 → 4 % at frame 776, read with slippi-js). The HUD changed exactly where the mapping below predicts.

| Range requested | `[CURRENT_FRAME]` seen | Video frames | Maps to |
|---|---|---|---|
| 0–600 | 0…600, consecutive | 596 / 597 (two runs) | 1…596/597 (timer 7:59.98 → 7:50.04) |
| 60–120 | 60…120 | 57 | 61…117 (5 % first at k = 28 ↔ frame 89) |
| 750–800 (+1 s wait before stopping) | 750…800 | 47 | 751…797 (4 % first at k = 25 ↔ frame 776) |
| 1300–1365 = game end (+2 s wait) | 1300…1365 | 62 | 1301…1362 |

- **Video frame k = replay frame `startFrame + 1 + k`.** No frame was dropped or repeated inside a dump.
- The **last 3–4 frames before the stop are never dumped**, even when waiting before stopping (playback is paused then).
- Not tested: replays with in-game lag frames (e.g. Ice Climbers-heavy stages), and other ISOs/codes.

**Verification for 6.2:** to get frames `a…b`, request `startFrame = a − 1`, `endFrame = min(b + 8, gameEnd)`;
require the `[CURRENT_FRAME]` sequence to be consecutive with no repeats and the video to have at least `b − a + 1` frames,
then keep video frames `0 … b − a`. At the game's end (where you can't ask for more), pad the missing ≤ 4 tail frames by
repeating the last one; they are the frozen "GAME!" frames. Record that in the sidecar
(`{ startFrame: a, frameCount, fps: 60, verified, paddedTail }`).

### Re-encode
```sh
ffmpeg -i dump.avi -i dump.wav -map 0:v -map 1:a -c:v libx264 -preset veryfast -crf 23 -g 30 \
  -pix_fmt yuv420p -c:a aac -b:a 128k -movflags +faststart review.mp4
```
10 s took 1.1 s to encode. Size at 584×480: **~27 MB per minute** at CRF 23, ~42 MB per minute at CRF 18 (the MPEG-4 source's
artefacts cost bits). An 8-minute game is ~215 MB in the render cache. The frame count is unchanged by the re-encode.
Linux: use the system `ffmpeg` (n9.1 here); Windows: bundle one (8.1).

## Recommendation (for 6.1 and 6.2)

1. **Locate:** Launcher paths as above. Read `settings.isoPath`, but expect it to be missing; validate that the ISO is NTSC 1.02.
2. **Own a user folder** (`<app data>/dolphin-user`), write the dump/seekbar keys before each launch, always pass `-u`.
3. **Open in Dolphin at frame N (6.1):** write the comm file atomically with a new `commandId`, start Dolphin once with
   `-i <comm> -e <iso>`, and only rewrite the file for later jumps (~1 s each mid-game).
4. **Render (6.2):** one job at a time, launched as above with `-b --cout --output-directory -o`. Read `[CURRENT_FRAME]`,
   send SIGINT to the process group at the end frame, wait for exit, then verify, trim or pad, and re-encode.
   **Budget real time**: an 8-minute game takes about 8 minutes. If that is too slow, try two Dolphin instances in parallel
   (untested), or use the 3D backend proposed by R2 (step 6.5), which isn't tied to real time.
5. **Still open, for 6.2 on Windows:** how to keep the Dolphin window out of the way, the install path, and the same sync check.
