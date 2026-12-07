# R0 — Electron vs Tauri: measured on the target machine

**Date:** 2026-12-07 · **Result:** stay with **Electron** (see the recommendation at the end).

## Why this test

The HQ mode (steps 6.3/6.4) relies on frame-exact `<video>` seeking, `requestVideoFrameCallback`,
playback-rate changes, and a canvas overlay animating on top. Electron always uses its bundled
Chromium. Tauri uses the operating system's webview: WebView2 (Chromium) on Windows, but
**WebKitGTK + GStreamer on Linux**, which is the main development and usage platform here.

## Setup

- Ubuntu 24.04, KDE on **X11**, NVIDIA GTX 1080 Ti (driver 580), 144 Hz display.
- Chromium baseline: Google Chrome 154 (same engine as Electron).
- Tauri 2.13, WebKitGTK 2.52.6, GStreamer 1.24 with `gstreamer1.0-libav` installed.
- Test video: 1440×1080, 60 fps, H.264, keyframe every 30 frames, with a binary frame-number
  barcode burned into the top-left corner so the page can check **which frame is actually shown**.
- Harness: [`R0-framework-test/`](R0-framework-test/). Regenerate the video with:

```sh
ffmpeg -f lavfi -i "testsrc2=s=1440x1080:r=60:d=60" \
  -f lavfi -i "color=black:s=640x40:r=60:d=60,format=gray,geq=lum='255*bitand(floor(N/pow(2\,floor(X/40)))\,1)'" \
  -f lavfi -i "sine=f=440:d=60" \
  -filter_complex "[0][1]overlay=0:0:format=auto,format=yuv420p[v]" -map "[v]" -map 2 \
  -c:v libx264 -preset veryfast -crf 20 -g 30 -c:a aac -movflags +faststart media/g30.mp4
```

## Results

| Check | Chromium (= Electron) | Tauri / WebKitGTK (default) | Tauri / WebKitGTK + `WEBKIT_DISABLE_DMABUF_RENDERER=1` |
|---|---|---|---|
| Play video from local file (Tauri `asset://` protocol) | n/a | ❌ **media error 4** (`fetch` on the same URL works) | ❌ same |
| Play video over a localhost HTTP server | ✅ | ✅ | ✅ |
| Random seeks: lands on the exact frame | 40/40, p50 85 ms | 40/40, **p50 33 ms** | 40/40, but ~1000 ms (frame callbacks never fire) |
| ±1 frame steps exact | 180/180 | 180/180 | 180/180 (1 s each) |
| `requestVideoFrameCallback` | ✅ | ✅ | ❌ never fires |
| 1× playback: frames presented | 463/480 (96 %) | 435/480 (91 %) | 0 reported |
| 1× playback + heavy canvas overlay | 97 % presented, rAF at 144 Hz | ~88 % presented, rAF capped at 60 Hz, 133 hitches > 25 ms | — |
| `setTimeout(8000)` while overlay animates | 8.0 s | ❌ **58 s** (timers starved; 4 s at 2× took 29 s) | ❌ same |
| 0.25× / 2× playback rate | ✅ / ✅ | ✅ / ✅ | ✅ / ✅ |
| Long-GOP video (keyframe every 600 frames) | seeks ~1 s → **use short GOP** | not re-tested | — |

### What the Tauri failures mean in practice

1. **`asset://` video doesn't play on Linux.** Workaround: run an HTTP server on 127.0.0.1 inside the
   Rust backend (random port + token, since any local process could reach it). Solvable, but it's extra code and extra attack surface.
2. **Timer starvation.** While the page renders continuously, WebKitGTK delayed `setTimeout`
   about 7× here. Anything time-based (marker "auto-resume after N s", debouncing, progress
   polling) would have to be driven by `requestAnimationFrame` + `performance.now()`. Doable,
   but it's a whole class of bugs that never happens in Chromium.
3. **Less smooth playback**: 88–91 % of frames presented versus 96–97 %, and no high-refresh-rate rAF.
   Frame *accuracy* when paused (the important part for coaching) is perfect, though.
4. **The common NVIDIA workaround breaks frame sync.** On NVIDIA + Wayland setups WebKitGTK often
   needs `WEBKIT_DISABLE_DMABUF_RENDERER=1` to show anything at all. With it, `requestVideoFrameCallback`
   never fires, which breaks the planned frame-sync design. The default mode works on this
   machine **only because it runs X11**; KDE is moving towards Wayland-only sessions, so this is a
   live risk for the main user's own machine, not just for hypothetical other users.

None of this applies to Tauri on **Windows** (WebView2 is Chromium).

## Is Rust the problem? (No.)

| | Electron (all TypeScript) | Tauri (Rust backend + TS UI) |
|---|---|---|
| UI code | TS/React | TS/React (the same; the UI is a web page either way) |
| Backend share of the code | — | ~15–25 %: indexer, file watching, Dolphin/ffmpeg processes, session I/O, localhost video server |
| Replay parsing / stats | slippi-js in a worker | slippi-js in a web worker (same), optionally `peppi` (Rust) for faster indexing |
| Native module pain | `better-sqlite3` needs rebuilding for Electron | none (`rusqlite` bundled) |
| Agent productivity | very high, one language | high; Rust's compiler catches mistakes early, which suits agents. Builds are slower: 2.5 min clean, seconds incremental |
| App size / RAM | ~100–150 MB installer, few hundred MB RAM | ~10 MB installer, less RAM |
| Video / canvas behaviour | identical on Linux and Windows | Chromium on Windows, WebKitGTK on Linux: two engines to test |

Rust itself would be fine. It's a small, well-contained part of the app and agents handle it well.
The deciding factor is the **Linux webview**, not the language. Electron's costs (size, RAM)
don't matter for a desktop coaching tool running on a gaming PC; Tauri's costs fall exactly on
the core feature (frame-exact video with overlays) on the main user's platform.

If Rust is wanted for speed later (e.g. indexing 50k replays with `peppi`), it can be added to
Electron as a native addon via `napi-rs`, without changing the webview.

## Recommendation

**Electron.** Keep the framework decision; Tauri isn't added as a plan step because this test has
already answered the question. Lessons that apply regardless of framework:

- Encode HQ renders with a **short GOP** (`-g 30`); long GOPs make every seek about 1 s.
- Drive all playback timing from `requestAnimationFrame` + `performance.now()`, not `setTimeout`.
- Seeks cost ~85 ms in Chromium, so holding the frame-step key gives ~12 steps/s. If that
  feels slow, 6.3 can cache decoded frames around the playhead.

Re-run this test if the decision is ever revisited. `run-tauri.sh` builds and runs the Tauri side;
for Chromium, serve the folder with `server.py` and open `page/index.html?engine=chrome` in Chrome.
