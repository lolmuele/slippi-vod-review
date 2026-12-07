# slippi-vod-review — Implementation Plan

A desktop app for **reviewing Slippi (Super Smash Bros. Melee) replays with students**:
browse replays, open one in a viewer, scrub frame-by-frame, draw on it, set markers that
pause and reveal drawings, auto-mark important game events, save prepared sessions, and
take over a player's position to show the options they had.

This file is the single source of truth for *what* gets built and in *which order*.
It is written so that independent agents can each pick up one step, finish it, and hand it off.

---

## 0. How to work on this plan (read first, every agent)

1. **Pick a step** from the [status table](#1-status-table) whose `Depends on` steps are all `done`
   and whose status is `todo`. Prefer the lowest milestone number.
2. **Claim it**: change its status to `in progress` in a tiny commit/PR of its own (or in the first
   commit of your branch). One agent per step.
3. **Branch** `step/<id>-<short-name>` (e.g. `step/2.1-playback-clock`).
4. **Stay inside the step's `Touches` paths.** If you must change something outside them —
   especially `src/shared/` — keep the change minimal and backwards compatible, and say so in the PR.
5. **Meet every acceptance criterion.** Add tests for all pure logic (`src/analysis`, `src/shared`,
   the playback controller, the session schema).
6. **Finish**: set the status to `done`, tick the step's checkboxes, and add notes under
   `Notes from implementers` if the next agent needs to know something. Open a PR to `main`.
7. **Research steps (`R*`)** produce a markdown report in `docs/research/` instead of code.
   They end with a clear recommendation and update the steps that depend on them if the findings
   change the plan.
8. If a step turns out to be wrong or too big, **split or edit it in this file** in your PR and
   explain why. The plan is meant to change; silent divergence isn't.
9. Record architecture decisions in [§3 Decision log](#3-decision-log), one line each.

---

## 1. Status table

| ID  | Step | Depends on | Status |
|-----|------|------------|--------|
| 0.1 | Project scaffold (Electron + Vite + React + TS, lint, tests, CI) | — | todo |
| 0.2 | Shared types, IPC contract, settings store | 0.1 | todo |
| 0.3 | Test fixtures (sample replays) | 0.1 | todo |
| R0  | Research: Electron vs Tauri, measured ([report](docs/research/R0-desktop-framework.md)) | — | done |
| R1  | Research: driving Slippi playback Dolphin + frame dumping | — | todo |
| R2  | Research: 2D renderer assets (animations, stages) | — | todo |
| R3  | Research: player take-over approaches | — | todo |
| 1.1 | Replay directories settings UI | 0.2 | todo |
| 1.2 | Replay indexer (worker + cache + file watching) | 0.2, 0.3 | todo |
| 1.3 | Replay browser list (players, result, stock diff, filters) | 1.1, 1.2 | todo |
| 1.4 | Replay details panel (full stats) | 1.3, 5.1 (soft) | todo |
| 2.1 | Playback controller (frame clock, speed, commands) | 0.2 | todo |
| 2.2 | 2D renderer v1 (shapes-based) | 0.2, R2 (soft) | todo |
| 2.3 | Viewer tab shell + transport controls | 2.1, 2.2 | todo |
| 2.4 | Keybinding system | 2.1 | todo |
| 2.5 | Timeline (scrubber, zoom, tracks framework) | 2.1 | todo |
| 2.6 | Multiple viewer tabs | 2.3 | todo |
| 3.1 | Drawing layer (tools, undo) | 2.3 | todo |
| 3.2 | Annotation layers + show/hide | 3.1 | todo |
| 3.3 | Markers (create, edit, jump) | 2.5 | todo |
| 3.4 | Marker actions & bindings (pause, show/hide layers, …) | 3.2, 3.3 | todo |
| 3.5 | Presentation mode | 3.4 | todo |
| 4.1 | Session file format + save/load/autosave | 3.4, 2.6 | todo |
| 4.2 | Missing-replay relinking + portability hooks | 4.1 | todo |
| 5.1 | Game event detection library | 0.2, 0.3 | todo |
| 5.2 | Event tracks in the timeline + toggles | 5.1, 2.5 | todo |
| 5.3 | Event navigation + "event → marker" | 5.2, 3.3 | todo |
| 6.1 | Dolphin + ISO locator and isolated Dolphin config | R1, 0.2 | todo |
| 6.2 | HQ render jobs (frame dump → video) | 6.1 | todo |
| 6.3 | Video playback source with frame sync | 6.2, 2.3 | todo |
| 6.4 | Source switching (2D ⇄ video) | 6.3 | todo |
| 7.1 | Take-over stage A (simplest working approach from R3) | R3, 6.1 | todo |
| 7.2 | Take-over UX in the viewer | 7.1, 2.3 | todo |
| 7.3 | Take-over stage B: patched playback Dolphin (optional) | 7.2 | todo |
| 8.1 | Packaging: Linux AppImage + Windows installer | 0.1 | todo |
| 8.2 | Release workflow + first-run setup wizard | 8.1, 6.1 | todo |
| F.x | Future work (see §11) | — | later |

**Parallel lanes once 0.x is done** (each lane can have its own agent):

```
Lane A  Library   : 1.1 → 1.2 → 1.3 → 1.4
Lane B  Viewer    : 2.1 → 2.3 → 2.6        (2.2, 2.4 and 2.5 in parallel with 2.3)
Lane C  Analysis  : 5.1 → 5.2 → 5.3
Lane D  Dolphin   : R1 → 6.1 → 6.2 → 6.3 → 6.4
Lane E  Take-over : R3 → 7.1 → 7.2 → 7.3
Lane F  Annotate  : 3.1 → 3.2 → 3.3 → 3.4 → 3.5 → 4.1 → 4.2   (starts once 2.3/2.5 land)
```

R1, R2 and R3 need no code and can start **right now**, in parallel with 0.1.

---

## 2. Goals and requirements

**Primary use:** live VOD reviews where the coach (the app's user) shares their screen with a
student. Speed and control during a live call matter more than anything else.

| # | Requirement | Where it's covered |
|---|-------------|--------------------|
| 1 | Browse replays from **multiple directories**; list shows players, result, stock difference; clicking shows more stats | 1.1–1.4 |
| 2 | Main viewer: play/pause, ±10 s, ±1 frame, playback speed, draw on the replay, show/hide drawings, timeline markers, drawings bound to markers, show/hide bound to markers, pause bound to markers; sensible keybinds | 2.x, 3.x |
| 3 | Viewer tabs are **saveable** to prepare sessions (markers, drawings, examples) | 4.1 |
| 4 | **Take over** any player's position to show other options | R3, 7.x |
| 5 | Toggleable **game events** in the timeline (stock taken, long punish, edgeguard, …) | 5.x |
| 6 | Runs on **Linux and Windows** | 0.1, 8.x |
| — | Single user for now, but **don't block portable session files** later (sharing with students) | 4.1, 4.2, F.1 |

**Non-goals for v1:** online/multi-user collaboration, macOS builds (nothing should prevent them,
but they aren't tested), live spectating of games in progress.

---

## 3. Decision log

| Date | Decision | Why |
|------|----------|-----|
| 2026-12-07 | **Hybrid rendering**: a built-in 2D renderer (instant, fully controllable) plus optional "HQ" video pre-rendered through Slippi playback Dolphin, both driven by the same frame clock | Slippi Dolphin is hard to control from outside (frame step, overlays, binding markers); pure 2D doesn't look like the real game |
| 2026-12-07 | **Electron + TypeScript + React + Vite** (Tauri measured and rejected, see [R0](docs/research/R0-desktop-framework.md)) | On the target Linux machine, Tauri's WebKitGTK couldn't play video through its asset protocol, starved `setTimeout` about 7× during rendering, presented fewer frames, and lost frame callbacks under the usual NVIDIA workaround. Chromium had none of these problems. Rust itself was not the issue |
| 2026-12-07 | **Take-over is staged**: research first, then the simplest working approach (savestate / TM CE), then optionally a patched playback Dolphin | Smooth take-over probably needs C++/ASM changes to Slippi; it shouldn't block the rest of the app |
| 2026-12-07 | Session files reference replays by **path + content hash**, never by path alone | Lets missing replays be relinked, and keeps portable sessions possible later |
| 2026-12-07 | Internal time unit is the **Slippi frame index** (integer, starts at −123) everywhere: markers, events, drawings, video sync | One unit, no float drift; matches slippi-js |

---

## 4. Architecture overview

```
┌──────────────────────────── Electron main process ─────────────────────────────┐
│ settings store │ replay indexer (worker threads + SQLite cache + fs watcher)    │
│ session files  │ Dolphin manager (locate, launch, comm file, frame dump, ffmpeg)│
│ take-over launcher                                                              │
└───────────────▲─────────────────────────────────────────────────────────────────┘
                │ typed IPC (src/shared/ipc.ts) via preload contextBridge
┌───────────────┴──────────────── Renderer (React) ───────────────────────────────┐
│ Library view: directory list, replay table, details panel                      │
│ Viewer tabs: ┌───────────────────────────────────────────────┐                  │
│              │ PlaybackController (frame clock, single truth) │                  │
│              └──────┬──────────────┬───────────────┬──────────┘                  │
│        Source: 2D renderer | HQ video   Overlay (drawings)   Timeline           │
│                                         Markers + actions    (scrubber, markers, │
│                                                               event tracks)      │
└──────────────────────────────────────────────────────────────────────────────────┘
src/analysis (pure TS, no Electron): stats, event detection — runs in a worker
```

### Proposed source layout

```
src/
  main/                 Electron main process
    index.ts
    settings/           persistent settings (electron-store or JSON)
    indexer/            replay scanning, parsing in worker_threads, SQLite cache
    sessions/           read/write/autosave session files
    dolphin/            locate Dolphin + ISO, comm file, launch, frame dump, ffmpeg
    takeover/
    ipc/                handlers implementing src/shared/ipc.ts
  preload/              contextBridge exposing a typed API
  renderer/
    app/                routing, layout, global keybinds
    library/            browser list + details
    viewer/
      playback/         PlaybackController + hooks
      sources/2d/       2D renderer
      sources/video/    HQ video source
      overlay/          drawing canvas + tools
      timeline/
      markers/
    session/            session state (zustand or similar), undo/redo
  analysis/             pure TS: stats wrappers, event detectors (unit-tested)
  shared/               types, IPC contract, session schema (zod), constants
docs/research/          research reports (R1–R3)
test/fixtures/          sample .slp files
```

### Core data model (lives in `src/shared/`, finalised in 0.2 / 3.4 / 4.1)

```ts
type Frame = number;                       // Slippi frame index, -123 = first frame

interface ReplayRef { path: string; sha256: string; size: number; }

interface Marker {
  id: string; frame: Frame; label: string; color: string; note?: string;
  actions: MarkerAction[];                 // run when playback reaches the frame
}
type MarkerAction =
  | { kind: 'pause'; autoResumeAfterMs?: number }
  | { kind: 'showLayer'; layerId: string }
  | { kind: 'hideLayer'; layerId: string }
  | { kind: 'setSpeed'; speed: number };

interface AnnotationLayer {
  id: string; name: string; source: 'any' | '2d' | 'video';  // drawn over which view
  visibility:
    | { kind: 'manual'; visible: boolean }
    | { kind: 'range'; from: Frame; to: Frame }
    | { kind: 'marker'; markerId: string; until: 'resume' | 'nextMarker' | Frame };
  shapes: Shape[];                         // coordinates normalised 0..1 to the viewport
}

interface ViewerTabState {
  id: string; title: string; replay: ReplayRef;
  markers: Marker[]; layers: AnnotationLayer[];
  view: { frame: Frame; speed: number; source: '2d' | 'video'; enabledEventTypes: string[] };
}

interface SessionFile { schemaVersion: number; name: string; tabs: ViewerTabState[]; createdAt: string; updatedAt: string; }
```

---

## 5. Milestone 0 — Foundations

### 0.1 Project scaffold
- **Goal:** an empty app that starts on Linux and Windows, with tooling that every later step relies on.
- **Touches:** repo root, `src/main/index.ts`, `src/preload/`, `src/renderer/app/`, `.github/workflows/`
- **Do:**
  - [ ] Electron + Vite + React + TypeScript (strict). `electron-vite` or an equivalent template.
  - [ ] ESLint + Prettier, Vitest for unit tests, Playwright (Electron mode) for one smoke test.
  - [ ] `contextIsolation: true`, `nodeIntegration: false`, preload exposes a typed API only.
  - [ ] Scripts: `dev`, `build`, `test`, `lint`, `typecheck`.
  - [ ] GitHub Actions CI: lint + typecheck + test on `ubuntu-latest` and `windows-latest`.
  - [ ] Pick and add a LICENSE (coordinate with R2: reusing GPL code/data forces GPL).
- **Done when:** `npm run dev` opens a window showing "slippi-vod-review" on both OSes; CI is green.

### 0.2 Shared types, IPC contract, settings store
- **Goal:** the contracts other lanes code against.
- **Touches:** `src/shared/`, `src/main/ipc/`, `src/main/settings/`, `src/preload/`
- **Do:**
  - [ ] `src/shared/types.ts` with the data model from §4 (it can grow later).
  - [ ] `src/shared/ipc.ts`: one typed map of channel → request/response, plus a helper so main
        handlers and renderer calls are type-checked from that single definition.
  - [ ] Settings store in main (replay directories, Dolphin path, ISO path, keybind overrides,
        render cache dir, event thresholds) with defaults and a schema (zod).
  - [ ] Constants: `FPS = 60`, `FIRST_FRAME = -123`, `FIRST_PLAYABLE_FRAME = -39`, skip sizes.
- **Done when:** a dummy IPC call (`settings:get`) round-trips with types enforced at compile time; there are unit tests for the settings schema.

### 0.3 Test fixtures
- **Goal:** realistic replays for tests.
- **Touches:** `test/fixtures/`, `test/fixtures/README.md`
- **Do:**
  - [ ] Collect about 6–10 `.slp` files covering: a normal stocked game, an LRAS quit, a timeout,
        doubles (to make sure it doesn't crash, even if unsupported), an old replay version (< 3.0),
        a new replay version, and various stages and characters. **Ask the repo owner to supply
        them**; don't download random people's replays.
  - [ ] README listing each file and what it's good for (e.g. "edgeguard at frame 5310").
  - [ ] Keep the total size small (< 20 MB); large personal sets go in a gitignored `test/fixtures/local/`.
- **Done when:** fixtures are committed and documented.

---

## 6. Research steps (start immediately, no code dependencies)

Each produces `docs/research/R<n>-<topic>.md` with findings, links, tested commands, and a recommendation.

### R1 Driving Slippi playback Dolphin + frame dumping
Questions to answer, **tested on Linux and Windows** where possible:
- Where does Slippi Launcher install playback Dolphin on each OS (believed to be
  `~/.config/Slippi Launcher/playback/` and `%APPDATA%\Slippi Launcher\playback\` — verify), and
  where does it store the ISO path? Can we read it from the Launcher's settings?
- The playback comm-file JSON (`mode`, `replay`, `startFrame`, `endFrame`, `commandId`,
  `isRealTimeMode`, `outputOverlayFiles`, queue mode): exact fields, behaviour when it is rewritten
  while Dolphin is running, and how fast seeking is.
- Can we launch with an **isolated user/config directory** so we never change the user's own Dolphin
  settings? (Flags differ between the Ishiiruka-based and the mainline-based Slippi Dolphin; check which one Launcher ships today.)
- **Frame dumping:** which settings enable video and audio dump, the output format and location,
  whether it can run faster than real time, how to stop at game end (`endFrame`), and how to
  hide the window. Look at how Project Clippi and `slp-to-video`-style tools do it.
- **Frame-accurate sync:** does dumped video frame *k* map exactly to Slippi frame `startFrame + k`?
  Check for dropped or duplicated frames and lag frames; propose a verification (e.g. compare the
  frame count to `lastFrame - startFrame + 1`).
- Re-encoding: an ffmpeg command for an H.264 MP4 with short keyframe intervals (e.g. `-g 30`)
  for fast seeking in Chromium; size per minute of gameplay; whether to bundle `ffmpeg-static`.
- **Recommendation:** an exact launch recipe per OS, which 6.1 and 6.2 implement.

### R2 2D renderer assets
- Survey existing open-source browser replay renderers (e.g. Slippi Lab and others): what they
  render (animated character outlines? hurtboxes?), where their animation data comes from, and **their license**.
- Options, from cheapest to best:
  1. Shapes only: ECB diamond / circle per player, facing arrow, action-state name, percent, shield
     bubble, stage geometry. No assets needed.
  2. Reuse an existing project's extracted animation data (only if the license is compatible;
     note the license consequences for this repo).
  3. Extract animation data from the user's own ISO at first run (no copyrighted data in the repo).
- Stage geometry (main platform, side platforms, ledges, blast zones) for the 6 legal stages plus
  a fallback for others.
- **Recommendation:** what 2.2 ships (v1) and what a later v2 might do.

### R3 Player take-over approaches
Goal: at frame N of a replay, hand control of port X to a real controller with the game state
**exactly** as in the replay. Investigate, in this order:
1. **Does this already exist?** Search Slippi Dolphin and Launcher features, Training Mode
   Community Edition (TM CE) changelogs, and community tools for replay → savestate/lab import.
2. **Document the user's current manual workflow** (the "savestate → TM CE" route the repo owner
   mentioned); ask them for the exact steps. Which parts can be automated?
3. **Dolphin savestate route:** can playback Dolphin save a state at frame N on command? Can that
   state be loaded in a Dolphin where inputs come from controllers instead of the replay?
   (Playback Gecko codes in RAM would still be active after loading, so check what they do.)
4. **Reconstruct from `.slp` data:** newer replays store position, velocity, action state, action
   frame, percent, shield, jumps, hitlag, etc. Could that be written into a TM CE Lab savestate?
   How exact would it be?
5. **Patched playback (stage B):** fork Slippi's playback code (the Dolphin EXI device and/or the
   playback ASM in `slippi-ssbm-asm`) so that after frame N the inputs for port X come from a real
   controller. Check whether playback also overwrites positions or state each frame (desync
   protection), which would need disabling. What happens to the *other* port: keep replaying its
   recorded inputs, stand still, or a second controller? Estimate the effort.
- **Recommendation:** which approach 7.1 implements (stage A) and whether 7.3 (stage B) is worth it.

---

## 7. Milestone 1 — Replay library (requirement 1)

### 1.1 Replay directories settings UI
- **Touches:** `src/renderer/library/settings/`, settings IPC
- **Do:**
  - [ ] Add/remove directories (native folder picker), a "recursive" toggle per directory, and
        a sensible default suggestion (the Slippi default `~/Slippi` / `Documents\Slippi`).
  - [ ] Show each directory's file count and an error state if it's missing.
- **Done when:** directories persist across restarts and changes trigger a re-index (1.2).

### 1.2 Replay indexer
- **Touches:** `src/main/indexer/`, `src/shared/types.ts` (`ReplaySummary`)
- **Do:**
  - [ ] Scan the configured directories for `*.slp`; parse in a `worker_threads` pool so the UI never blocks.
  - [ ] `ReplaySummary`: path, size, mtime, date played, stage, duration, players (port,
        character, color, display name, connect code, tag), **winner**, **stock difference**,
        end method (KO/time/LRAS + who quit), replay version, ranked/unranked/direct if available.
        Winner: use `gameEnd` placements when present; otherwise the LRAS initiator loses; otherwise
        compare last-frame stocks and percent.
  - [ ] Cache in SQLite (`better-sqlite3`, rebuilt for Electron) keyed by path + size + mtime;
        only re-parse changed files. Store the slp content hash for session references.
  - [ ] Watch directories (chokidar) for new or removed files; push updates to the renderer over IPC.
  - [ ] Corrupt or incomplete files show up as "unreadable", not as crashes.
- **Done when:** first-time indexing of 5,000 replays doesn't freeze the UI and progress is
  shown; a second launch loads in under 2 s from cache; unit tests run on the fixtures.

### 1.3 Replay browser list
- **Touches:** `src/renderer/library/`
- **Do:**
  - [ ] Virtualised table (thousands of rows): date, stage, P1 (character icon, name/code) vs P2,
        result (winner highlighted), stock difference (e.g. "+2"), duration, directory.
  - [ ] Sort by any column; filter by player name/code, character, stage, and date range; free-text search.
  - [ ] "Pinned players": quick filter for a student's connect code.
  - [ ] Double-click or Enter opens the replay in a new viewer tab (2.6); single click selects and shows details (1.4).
- **Done when:** browsing and filtering 5,000 replays stays smooth.

### 1.4 Replay details panel
- **Touches:** `src/renderer/library/details/`, `src/analysis/stats.ts`
- **Do:**
  - [ ] Computed on demand in a worker (slippi-js `getStats()`), cached.
  - [ ] Per player: kills, damage done, openings per kill, damage per opening, neutral wins,
        counter-hits, trades, inputs per minute, L-cancel %, techs/missed techs, grabs,
        ledge-grabs, wavedashes and dashdances (slippi-js action counts).
  - [ ] Stock timeline: when each stock was lost, with the killing move (links into the viewer at that frame).
  - [ ] Event summary from 5.1 once it exists (counts of edgeguards, long punishes, …).
- **Done when:** clicking a replay shows stats within ~1 s and every number matches slippi-js output on the fixtures.

---

## 8. Milestone 2 — Viewer core (requirement 2)

### 2.1 Playback controller
- **Touches:** `src/renderer/viewer/playback/` (pure TS core plus React hooks)
- **Do:**
  - [ ] A single source of truth per tab: `frame`, `playing`, `speed`, `firstFrame`, `lastFrame`.
  - [ ] Clock driven by `requestAnimationFrame` accumulating real time × speed → integer frame steps
        (no float frames are exposed).
  - [ ] All timing (including marker auto-resume in 3.4) uses `requestAnimationFrame` + `performance.now()`,
        never `setTimeout`: timers are delayed heavily while the page renders continuously (see R0).
  - [ ] Commands: `play`, `pause`, `toggle`, `seek(frame)`, `step(±n)`, `skipSeconds(±s)`,
        `setSpeed(x)` (presets 0.1, 0.25, 0.5, 0.75, 1, 1.5, 2).
  - [ ] Emits `frameChanged`, plus `crossedFrames(from, to)` so marker actions (3.4) can fire even
        when playback skips past a frame at high speed. Seeking does **not** fire marker actions.
  - [ ] A source adapter interface: `{ renderFrame(frame), onSeek(frame), isReady(frame) }`. The
        clock waits (buffering state) when a source isn't ready, which the video source needs.
- **Done when:** unit tests cover speed math, clamping at both ends, step/skip, and crossed-frame reporting.

### 2.2 2D renderer v1
- **Touches:** `src/renderer/viewer/sources/2d/`
- **Do:**
  - [ ] Canvas2D (or PixiJS if R2 recommends it). Draw the stage geometry, both players (ECB
        diamond or the approach R2 recommends, colored by port/costume), facing direction, shield
        bubble, invincibility/intangibility tint, and projectiles/items if cheap.
  - [ ] HUD: percent, stocks, current action-state name (toggle), frame counter.
  - [ ] Fixed camera that frames the whole stage, plus an optional "follow" camera.
  - [ ] Implements the source adapter from 2.1. Frame data is preloaded once per replay
        (`getFrames()` in a worker, transferred as typed arrays).
- **Done when:** every fixture plays at 60 fps at 1×, and seeking anywhere is instant.

### 2.3 Viewer tab shell + transport controls
- **Touches:** `src/renderer/viewer/` (layout, controls)
- **Do:**
  - [ ] Layout: a large viewport (source + overlay stacked), transport bar, timeline (2.5) below,
        and a collapsible side panel (markers, layers, events).
  - [ ] Buttons: ⏮ −10 s, ◀ −1 frame, ▶/⏸, ▶ +1 frame, ⏭ +10 s, speed dropdown, frame/time display
        (`m:ss.ff` and the raw frame), fullscreen viewport.
- **Done when:** a fixture replay opens from the library and every control works with the mouse.

### 2.4 Keybinding system
- **Touches:** `src/renderer/app/keybinds/`, settings
- **Do:**
  - [ ] A central command registry (`viewer.togglePlay`, `draw.toggleMode`, …), so keys,
        buttons and menus all call the same commands.
  - [ ] Context-aware: draw-mode keys only apply in draw mode; nothing fires while a text field has focus.
  - [ ] A rebinding UI in settings, plus a cheat sheet overlay on `?`.
  - [ ] **Defaults:**

| Key | Command |
|-----|---------|
| `Space` | Play / pause |
| `←` / `→` | −10 s / +10 s |
| `Shift+←` / `Shift+→` | −1 s / +1 s |
| `,` / `.` | −1 frame / +1 frame (pauses first) |
| `[` / `]` | Slower / faster speed preset; `\` resets to 1× |
| `D` | Toggle draw mode (entering it pauses) |
| `H` | Show / hide all drawings |
| `1`–`7` | Draw tools (pen, arrow, line, rectangle, ellipse, text, eraser), in draw mode |
| `Ctrl+Z` / `Ctrl+Shift+Z` | Undo / redo |
| `Delete` | Clear the active layer's shapes at this point (with confirm) |
| `M` | Add marker at current frame |
| `N` / `Shift+N` | Jump to next / previous marker |
| `E` / `Shift+E` | Jump to next / previous enabled event |
| `V` | Switch source 2D ⇄ HQ video |
| `T` | Take over… (opens the port picker) |
| `F` | Fullscreen viewport |
| `P` | Presentation mode |
| `Ctrl+S` | Save session |
| `Ctrl+Tab` / `Ctrl+W` | Next tab / close tab |
| `Esc` | Leave draw mode / presentation mode |

- **Done when:** every default works, rebinding persists, and conflicts are detected and shown.

### 2.5 Timeline
- **Touches:** `src/renderer/viewer/timeline/`
- **Do:**
  - [ ] Scrubber with a playhead; click or drag to seek; zoom (Ctrl+scroll) and pan.
  - [ ] A **track framework**: a list of horizontal tracks, each rendering items `{frame | range,
        color, label, tooltip}`. The markers track (3.3) and event tracks (5.2) plug into this.
  - [ ] Stock-loss ticks per player always shown (cheap, from replay data).
  - [ ] Hover shows the frame and time.
- **Done when:** the scrubber is smooth on an 8-minute replay at full zoom out, and tracks can be added from outside the component.

### 2.6 Multiple viewer tabs
- **Touches:** `src/renderer/app/` (tab bar), `src/renderer/session/` (tab state store)
- **Do:**
  - [ ] Tab bar: Library tab (fixed) + N viewer tabs; each tab keeps its own playback controller and annotation state.
  - [ ] Only the active tab renders; background tabs pause.
  - [ ] Tab title = "P1 char vs P2 char – stage", renamable.
- **Done when:** 5 tabs open at once, and switching keeps each tab's frame, markers and drawings.

---

## 9. Milestone 3 — Annotation (requirement 2, continued)

### 3.1 Drawing layer
- **Touches:** `src/renderer/viewer/overlay/`
- **Do:**
  - [ ] A transparent canvas (or SVG) over the source viewport. Coordinates are stored normalised
        (0..1) to the viewport's aspect-ratio box, so resizing the window doesn't move drawings.
  - [ ] Tools: pen (smoothed), arrow, line, rectangle, ellipse, text, eraser (stroke-level).
        Color palette with port colors, and stroke width.
  - [ ] Undo/redo per tab.
  - [ ] Draw mode is a clear visual state (cursor + border), and pointer events only go to the overlay while it's on.
- **Done when:** drawing with a mouse or pen tablet is lag-free, and drawings survive window resizes.

### 3.2 Annotation layers + show/hide
- **Touches:** `src/renderer/viewer/overlay/layers/`, side panel
- **Do:**
  - [ ] Every drawing belongs to a layer; a new layer is created automatically when you start
        drawing on a frame with no active layer ("Drawing @ 1:23.14").
  - [ ] Layer panel: rename, reorder, delete, visibility toggle, the `source` tag (drawn on 2D or
        video, see §4), and its visibility rule (manual / frame range / bound to marker).
  - [ ] `H` hides all layers globally, overriding the rules, without changing them.
- **Done when:** layers can be toggled individually and globally, and each visibility rule type works.

### 3.3 Markers
- **Touches:** `src/renderer/viewer/markers/`, timeline track
- **Do:**
  - [ ] `M` adds a marker at the current frame; click a marker on the timeline to jump to it;
        drag it to move; double-click to edit the label, color and note.
  - [ ] Markers list in the side panel (sorted by frame), with jump/delete.
- **Done when:** markers render on the timeline track and `N`/`Shift+N` navigation works.

### 3.4 Marker actions & bindings
- **Touches:** `src/renderer/viewer/markers/actions/`, `src/shared/types.ts`
- **Do:**
  - [ ] Marker editor: add actions — **pause** (optionally auto-resume after N s), **show layer X**,
        **hide layer X**, **set speed**.
  - [ ] A "bind drawing to marker" shortcut: while paused on a marker, newly drawn layers are
        bound to it with `until: 'resume'` (shown when playback reaches the marker, hidden on resume).
        This is the main coaching flow: *pause here → show the arrows → resume*.
  - [ ] Actions fire from `crossedFrames` during playback (2.1), never from seeks or scrubbing.
        A per-tab "markers armed" toggle turns them off entirely while preparing.
  - [ ] Re-running playback across a marker fires its actions again.
- **Done when:** a prepared sequence (marker A: pause + show arrows; resume hides them; marker B:
  slow to 0.25×) plays back correctly at 1× and 2×; actions are unit-tested against the controller.

### 3.5 Presentation mode
- **Touches:** `src/renderer/viewer/` (mode flag)
- **Do:**
  - [ ] Hides editing chrome (side panel, layer handles); a bigger viewport; markers armed.
  - [ ] `Space` on a pause-marker continues to the next marker; markers optionally show their note as a caption.
- **Done when:** a prepared tab can be walked through with only `Space` and `←`/`→`.

---

## 10. Milestones 4–8

### 4.1 Session file format + save/load/autosave (requirement 3)
- **Touches:** `src/shared/session-schema.ts`, `src/main/sessions/`, `src/renderer/session/`
- **Do:**
  - [ ] `SessionFile` (see §4) validated with zod; `schemaVersion` plus a migrations array from day one.
  - [ ] Extension `.svrsession` (JSON); Save / Save As / Open; recent sessions list on the Library tab.
  - [ ] A session holds 1..N tabs; "save just this tab as a session" is also possible.
  - [ ] Autosave to an app-data recovery file every 30 s and on close; offer recovery after a crash.
  - [ ] Dirty-state indicator in the tab bar; prompt on close with unsaved changes.
- **Done when:** save → restart → open restores every tab exactly (frame, speed, source, markers,
  layers, event toggles); schema round-trip tests pass.

### 4.2 Missing-replay relinking + portability hooks
- **Touches:** `src/main/sessions/`, `src/renderer/session/`
- **Do:**
  - [ ] When opening a session, check each `ReplayRef`: path exists and hash matches → OK; otherwise
        search the indexed library by hash and relink automatically; otherwise ask the user to locate it.
  - [ ] Store paths relative to the session file when the replay is next to or under it.
  - [ ] Keep the hooks for F.1 (bundling replays into a session archive) in mind; no UI needed yet.
- **Done when:** moving a replay to another indexed directory doesn't break a session.

### 5.1 Game event detection library (requirement 5)
- **Touches:** `src/analysis/events/` (pure TS, no DOM/Electron), `src/shared/types.ts` (`GameEvent`)
- **Do:**
  - [ ] `GameEvent { type, frameStart, frameEnd?, actorPort, targetPort, label, data }`.
  - [ ] Detectors (each a separate module with tunable thresholds in settings):
    - `stockTaken`: frame of death, killer, killing move (from the last conversion).
    - `punish` / `longPunish`: slippi-js conversions; "long" = ≥ N moves or ≥ X % (defaults 4 hits / 40 %).
    - `edgeguard`: target is offstage (beyond ledge x, or below the stage) with no double jump or in
      a recovery move, and the actor hits them or they die without touching the stage; result
      `success | fail`.
    - `neutralWin` / `counterHit` / `trade` (slippi-js `openingType`).
    - `techChase` (a tech or missed tech followed by a punish within N frames), `missedTech`.
    - `ledgeOption` (the getup option chosen from ledge: roll, getup attack, jump, drop, …).
    - `shieldPressure` (a sequence of hits on shield), `shieldBreak`.
    - `recovery` (back onstage after being offstage), `selfDestruct`.
  - [ ] Event type registry with display name, default color, and default enabled state.
  - [ ] Runs in a worker; results are cached by replay hash.
- **Done when:** every detector has unit tests on fixtures with hand-verified frames
  (document them in `test/fixtures/README.md`).

### 5.2 Event tracks + toggles
- **Touches:** `src/renderer/viewer/timeline/tracks/events/`, side panel "Events" section
- **Do:**
  - [ ] One timeline track per enabled event type (or one combined track with per-type colors, user choice).
  - [ ] Checkbox per event type (with counts); the defaults come from settings; per-tab state is saved in the session.
  - [ ] Hover tooltip: "Fox edgeguards Marth — success, 2 hits, 38 %"; click seeks to `frameStart − lead-in` (default 1 s).
- **Done when:** toggling types updates the timeline instantly; state persists in sessions.

### 5.3 Event navigation + "event → marker"
- **Touches:** events side panel, markers
- **Do:**
  - [ ] `E` / `Shift+E` jump between enabled events.
  - [ ] An events list in the side panel (filterable); right-click → "create marker here"
        (pre-filled label, optional pause action).
  - [ ] "Create markers for all X" bulk action (e.g. every stock taken).
- **Done when:** a session can be prepared almost entirely from detected events.

### 6.1 Dolphin + ISO locator and isolated config
- **Touches:** `src/main/dolphin/`
- **Do (following R1's recipe):**
  - [ ] Auto-detect Slippi playback Dolphin and the ISO path from Slippi Launcher's install
        (Linux + Windows), with manual override in settings and validation (file exists, ISO hash is NTSC 1.02).
  - [ ] An app-owned Dolphin user directory (copied/initialised from defaults) so rendering and
        take-over settings never change the user's own Dolphin config.
  - [ ] `launchPlayback({ replay, startFrame, endFrame, mode })` writing the comm file.
- **Done when:** "Open in Dolphin at this frame" works from the viewer on both OSes.

### 6.2 HQ render jobs
- **Touches:** `src/main/dolphin/render/`, a render queue UI
- **Do:**
  - [ ] A render queue (one job at a time): frame dump through playback Dolphin → ffmpeg re-encode
        to H.264 MP4 (short GOP) with audio, into a cache dir keyed by replay hash.
  - [ ] Progress (current frame / total), cancel, retry, and a disk usage view with "clear cache".
  - [ ] Store a sidecar JSON `{ startFrame, frameCount, fps, verified }` from R1's sync check.
  - [ ] "Render HQ" button per tab, plus "render all tabs in session".
- **Done when:** a 3-minute replay renders unattended on both OSes and the sync check passes.

### 6.3 Video playback source with frame sync
- **Touches:** `src/renderer/viewer/sources/video/`
- **Do:**
  - [ ] `<video>` source implementing the adapter from 2.1: seek with `currentTime = (frame −
        startFrame + 0.5) / 60`, use `requestVideoFrameCallback` to confirm which frame is
        shown, `playbackRate` = speed, and the clock waits while it's seeking.
  - [ ] During playback the controller follows the video's presented frames (the video is the master
        clock); when paused, the controller is the master.
  - [ ] Frame stepping is exact (verified by burning a debug frame number into a test render).
- **Done when:** markers fire on the exact same frame in 2D and video modes; ±1 frame steps never skip or repeat.

### 6.4 Source switching
- **Touches:** viewer source selection
- **Do:**
  - [ ] `V` toggles 2D ⇄ video at the same frame. Video is only offered when a render exists;
        otherwise show "Render HQ" with progress.
  - [ ] Layers whose `source` tag doesn't match the current source are dimmed or hidden (camera
        framing differs between 2D and video), with a warning icon on the layer.
- **Done when:** switching mid-review keeps frame, playback state and markers.

### 7.1 Take-over stage A
- **Touches:** `src/main/takeover/`
- **Do:** implement the approach R3 recommends as "simplest that works". Expected shape:
  - [ ] Given `(replay, frame, port)`, prepare whatever state is needed (Dolphin savestate, TM CE
        Lab state, …) and launch the right Dolphin + ISO with as few manual steps as possible.
  - [ ] Clear step-by-step instructions shown in-app for any steps that stay manual.
- **Done when:** the coach can go from "paused at a frame" to "controlling port X in that
  situation" in under ~30 s, on Linux and Windows.

### 7.2 Take-over UX
- **Touches:** viewer UI
- **Do:**
  - [ ] `T` / the "Take over" button opens a picker: which port, start N frames earlier (lead-in, so the
        coach can get ready), and what the other player does (if R3's approach allows: keep replaying
        their inputs / stand still / second controller).
  - [ ] Optionally save a marker "take-over point" with this config, so it's one keypress during the session.
- **Done when:** a take-over point prepared in a session can be launched with one key during a review.

### 7.3 Take-over stage B: patched playback Dolphin (optional)
- **Touches:** a separate fork repo (Dolphin and/or slippi-ssbm-asm) + `src/main/takeover/`
- **Do:** only if R3 judged it feasible: a playback build where, from frame N, port X's inputs come
  from a real controller. Build it in CI for Linux and Windows; the app downloads or locates it.
- **Done when:** take-over happens in a single Dolphin launch with no manual steps.

### 8.1 Packaging
- **Touches:** `electron-builder` config, CI
- **Do:**
  - [ ] Linux AppImage (and optionally .deb); Windows NSIS installer; app icon.
  - [ ] Native modules (`better-sqlite3`) rebuilt per platform; `ffmpeg-static` binaries included per platform.
  - [ ] **Build Linux packages on an older base** (e.g. the `ubuntu-22.04` runner or an older container),
        never on the newest Ubuntu. The AppImage only runs on distros whose glibc is at least as new as
        the build machine's.
  - [ ] **AppArmor and Electron's sandbox:** Ubuntu 23.10+ (including 24.04) restricts unprivileged user
        namespaces, so Electron apps can crash at startup with a sandbox / `chrome-sandbox` error.
        - `.deb`: install an AppArmor profile for the app binary (`userns` allowed) in a post-install script.
        - AppImage: detect the failure and show a clear message that names the fix (the AppArmor profile,
          or the `--no-sandbox` launch flag as a last resort). Don't silently ship `--no-sandbox` by default.
        - Test on a stock Ubuntu 24.04 VM.
  - [ ] **FUSE dependency:** older AppImage runtimes need `libfuse2`, which newer distros don't install by
        default (Ubuntu 24.04 calls the package `libfuse2t64`). Check which runtime `electron-builder`
        embeds. Prefer one that doesn't need `libfuse2`; otherwise document the package and the
        `--appimage-extract-and-run` fallback in the README.
  - [ ] Flatpak is **out of scope** for now: launching the host's Slippi Dolphin needs `flatpak-spawn --host`,
        and watching arbitrary replay folders needs broad filesystem access, both of which work against the sandbox.
        Revisit only if someone asks for it.
- **Done when:** installers built in CI start and index replays on a clean machine or VM for each OS,
  including a stock Ubuntu 24.04 VM (AppArmor on, no `libfuse2`) and one older distro (e.g. Ubuntu 22.04
  or Debian 12).

### 8.2 Release workflow + first-run setup
- **Do:**
  - [ ] Tag `v*` → GitHub Release with both installers.
  - [ ] First-run wizard: replay directories (auto-suggest), Dolphin + ISO detection (6.1), keybind cheat sheet.
- **Done when:** a fresh install reaches a playable replay in under 2 minutes.

---

## 11. Future work (not scheduled)

- **F.1 Portable sessions:** "Export session" → a `.svrpack` (zip of session JSON + the replays +
  optionally the HQ renders); "Import" unpacks and relinks. Optional read-only "student mode".
- **F.2 Video export:** render a tab to MP4 with drawings, pauses (as freeze-frames), and captions
  burned in, to send to students after a lesson.
- **F.3 2D renderer v2:** real character animations (see R2 option 2 or 3).
- **F.4 Doubles support** in the renderer and event detectors.
- **F.5 Student profiles:** connect code → saved filter, list of past sessions, recurring notes.
- **F.6 Stats across many replays** for one student (e.g. ledge option habits, tech direction tendencies).
- **F.7 macOS build.**

---

## Notes from implementers

_(Append here: gotchas, deviations from the plan, things the next agent must know. Date + step ID.)_
