# R0b — Rust native (egui + libmpv) vs Chromium/Electron: video, measured on this machine

**Date:** 2026-12-07 · **Time box:** 30 min · **Result:** video works in **both**, so it doesn't decide. The repo owner chose **Rust native**; peppi needs a lenient wrapper (plan step 0.4).

## Setup

- CachyOS, **Hyprland 0.57 (Wayland)**, NVIDIA Titan X Pascal. Monitors: DP-2 2560×1440@200, DP-3 4K@144, HDMI-A-1 1080p@60.
- Same test video as R0 (`g30.mp4`, 1440×1080, 60 fps, short GOP, frame-number barcode). Both harnesses check
  the **frame that was actually rendered** by decoding the barcode from its pixels.
- Rust: `eframe 0.38` (glow) + `libmpv2 7.0.1` (mpv 0.41 render API into an FBO shown as an egui texture),
  `hwdec=auto-safe` → **nvdec**. Code: [`R0b-rust-native-test/spike/`](R0b-rust-native-test/spike/).
- Chromium: Google Chrome 158 running the unchanged R0 harness (`R0-framework-test/page`). Electron bundles the same engine.

## Results

| Check | Rust + libmpv (2 runs) | Chrome 158 (= Electron engine) |
|---|---|---|
| Random exact seeks | **20/20**, p50 20 ms, p95 25–35 ms | **40/40**, p50 24 ms, p95 40 ms |
| ±1 frame steps | **60/60** (fwd `frame-step`, back = exact seek), p50 25 ms | **180/180**, p50 25 ms |
| 1× playback | 240/240 frames, 0 skips | 477/480, 0 skips |
| 1× + heavy overlay | 300/300, 0 skips | 475/480, 5 skips |
| 2× + heavy overlay | 359/360, 0 skips | 473/480, 2 skips |
| Timers while rendering | thread sleep 4000 ms → 4000.2 ms | no starvation (8.0 s) |

Notes:
- mpv's built-in `frame-back-step` stalled on 6/30 back-steps (3 s timeouts). Use an exact seek to frame N−1 instead
  (60/60, fast). The first runs' other misses were harness bugs, fixed before the runs above.
- The Rust window ran at 60 Hz (it opened on the focused 60 Hz monitor); Chrome ran at 200 Hz (rAF 5 ms). The overlay
  workloads differ (egui: 3000 strokes + 300 circles; R0: canvas), so the overlay rows are indicative, not head-to-head.
- Chromium's seeks are much faster here (24 ms) than on the R0 machine (85 ms).

## Replay parsing: peppi on a real library

[`R0b-rust-native-test/peppi-check/`](R0b-rust-native-test/peppi-check/) parsed every replay in the owner's
Slippi folder (25,941 files, 73 GB, Slippi 3.19–3.20) on 28 threads. Results:
[`results/peppi_check.txt`](R0b-rust-native-test/results/peppi_check.txt).

| | peppi 2.1.2 | slippi-js 9.1.3 on the files peppi failed |
|---|---|---|
| Header only (`skip_frames`) | 25,473 / 25,941 in **0.6 s** warm (1.1 s cold) | — |
| Full parse with frames | 25,211 / 25,941 in **14 s** (≈ 202 M frames) | — |
| Truncated files (`failed to fill whole buffer`) | 461 fail | 461 read: settings ok, avg ~7,700 frames (≈ 2 min of play) |
| Corrupt bytes mid-file (`unknown event`) | ~241 fail | all read up to the damage (avg ~1,300 frames) |
| peppi **panics** (assertions in `de.rs`) | 23 | all read |
| Game-end method 4 / 9 | 5 fail | all read, complete games |

peppi is fast but strict: 2.8 % of real replays (mostly unfinished recordings) would not open, and
some corrupt files panic instead of returning an error. slippi-js (what Electron would use) reads all of
them. Fix: wrap peppi with `catch_unwind` and add a lenient mode (stop at EOF/unknown event, keep the
frames read so far; accept unknown end methods). That is plan step 0.4. Per-file comparison:
[`results/slippi_js_on_peppi_failures.txt`](R0b-rust-native-test/results/slippi_js_on_peppi_failures.txt).

No Rust port of slippi-js's stats exists; porting them is plan step 5.0 (slippi-js is LGPL-3.0-or-later).

## Conclusion

Frame-exact video with an overlay works on this machine in both stacks. Rust/mpv was marginally smoother
(no dropped frames) and plays files straight from disk without a protocol/server workaround, but the difference is
small. The framework choice was therefore made on the other factors: the owner prefers a native app with no
browser inside, and no major downside turned up. The known costs (stats port, lenient replay reader,
hand-built widgets) are scheduled as plan steps 5.0 and 0.4.
