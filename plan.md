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
2. **Check nobody else has it, then claim it where others can see it.** Several agents work on this
   repo at the same time, and a claim that only exists on your machine protects nothing.
   - Before picking, `git fetch origin --prune` and read the status table on **`origin/main`** (not
     your local copy). A step is taken if it is `in progress` there, **or** an open PR names it
     (`gh pr list`), **or** a `step/<id>-*` branch is not yet merged into main
     (`git branch -r --no-merged origin/main`).
   - Claim it: on your branch, make a first commit that sets its status to `in progress`, **push it
     and open a draft PR right away**, before writing any code. The draft PR is the claim; mark it
     ready when the step is done. One agent per step.
   - If two draft PRs claim the same step, the newer one closes its PR and picks another step.
   - After your PR is merged, delete its branch so unmerged branches keep meaning "in progress".
3. **Branch** `step/<id>-<short-name>` (e.g. `step/2.1-playback-clock`).
4. **Stay inside the step's `Touches` paths.** If you must change something outside them —
   especially `crates/core/` — keep the change minimal and backwards compatible, and say so in the PR.
5. **Meet every acceptance criterion.** Add tests for all pure logic (`crates/analysis`, `crates/core`, `crates/replay`,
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
| 0.1 | Project scaffold (Rust workspace, eframe/egui + libmpv, clippy, tests, CI) | — | done |
| 0.2 | Core types, UI ⇄ service message contract, settings store | 0.1 | done |
| 0.3 | Test fixtures (sample replays) | 0.1 | done |
| 0.4 | Replay reader: peppi + lenient fallback for truncated/corrupt replays | 0.1, 0.3 | done |
| R0  | Research: Electron vs Tauri, measured ([report](docs/research/R0-desktop-framework.md)); superseded by R0b | — | done |
| R0b | Research: Rust native (egui + libmpv) video vs Chromium, peppi on a real library, on the main machine ([report](docs/research/R0b-rust-native-desktop.md)) | — | done |
| R1  | Research: driving Slippi playback Dolphin + frame dumping ([report](docs/research/R1-dolphin-playback.md)) | — | done |
| R2  | Research: 2D renderer assets (animations, stages) ([report](docs/research/R2-2d-renderer-assets.md)) | — | done |
| R3  | Research: player take-over approaches ([report](docs/research/R3-takeover.md)) | — | done |
| 1.1 | Replay directories settings UI | 0.2 | done |
| 1.2 | Replay indexer (thread pool + cache + file watching) | 0.2, 0.4 | done |
| 1.3 | Replay browser list (players, result, stock diff, filters) | 1.1, 1.2 | done |
| 1.4 | Replay details panel (full stats) | 1.3, 5.0, 5.1 (soft) | done |
| 2.1 | Playback controller (frame clock, speed, commands) | 0.2 | done |
| 2.2 | 2D renderer v1 (shapes-based) | 0.2, 0.4, R2 (soft) | done |
| 2.3 | Viewer tab shell + transport controls | 2.1, 2.2 | done |
| 2.4 | Keybinding system | 2.1 | done |
| 2.5 | Timeline (scrubber, zoom, tracks framework) | 2.1 | done |
| 2.6 | Multiple viewer tabs | 2.3 | done |
| 2.7 | Open replays and sessions by dragging them onto the window | 2.6, 4.1 | done |
| 3.1 | Drawing layer (tools, undo) | 2.3 | done |
| 3.2 | Annotation layers + show/hide | 3.1 | done |
| 3.3 | Markers (create, edit, jump) | 2.5 | done |
| 3.4 | Marker actions & bindings (pause, show/hide layers, …) | 3.2, 3.3 | done |
| 3.5 | Presentation mode | 3.4 | done |
| 4.1 | Session file format + save/load/autosave | 3.4, 2.6 | done |
| 4.2 | Missing-replay relinking + portability hooks | 4.1 | done |
| 5.0 | Stats library (port of slippi-js stats: conversions, combos, actions, overall) | 0.4 | done |
| 5.1 | Game event detection library | 5.0 | done |
| 5.2 | Event tracks in the timeline + toggles | 5.1, 2.5 | done |
| 5.3 | Event navigation + "event → marker" | 5.2, 3.3 | done |
| 6.1 | Dolphin + ISO locator and isolated Dolphin config | R1, 0.2 | done |
| 6.2 | HQ render jobs (frame dump → video) | 6.1 | done (Linux; Windows untested) |
| 6.3 | Video playback source with frame sync | 6.2, 2.3 | done (Linux, Xvfb; GPU window and Windows untested) |
| 6.4 | Source switching (2D ⇄ video) | 6.3 | done |
| 6.5 | HQ 3D render backend (melee-3d-viewer in a headless browser → video) | R2, 6.2 | dropped (owner, 2026-12-23) |
| 6.6 | Live 3D view (Rust port of melee-3d-viewer's renderer) | R2, 2.3 | done (first version; open work in 6.7) |
| 6.7 | 3D view polish and missing pieces (follow-ups to 6.6) | 6.6 | done (parts 1–2 merged: replay reading, shield draw order, status tints, stage backgrounds; part 3: particles, hit sparks, dust, sword trails, Fox/Falco shine and Firebird, game-like follow camera; part 4: the game's camera ported from the decompilation; part 5: Pokémon Stadium's screen, stage and hit quakes, script effects and launch smoke from the decompilation; part 6: element hit effects and the special moves' own effects from the decompilation, Firefox's body turn; part 7: the game's colour animations, shields, shield hits and breaks, the KO blast's colours, Illusion/Phantasm afterimages and more fighters' move effects, all from the decompilation; part 8: every remaining effect, items, held items, props, poses, hair and capes, stages' own logic, lighting, Kirby's copies and the game's HUD, cross-checked with the decompilation; what is left is listed in the step) |
| 6.8 | 3D view: the game's sound (owner's wish) | 6.7 | done (Linux; not yet heard on Windows; no music) |
| 7.1 | Take-over (Gecko codes in our own playback Dolphin folder; what R3 called stage B) | R3, 6.1 | done |
| 7.2 | Take-over UX in the viewer | 7.1, 2.3 | done |
| 7.3 | Take-over stage B: patched playback Dolphin (optional) | 7.2 | not needed (7.1 does it without a fork) |
| 7.4 | Take-over: Dolphin's window borderless over the view (owner's wish) | 7.2 | done |
| 7.5 | Take-over: an opponent that reacts once hit: random DI, tech, recovery (owner's wish) | 7.2 | done |
| 8.1 | Packaging: Linux AppImage + Windows installer | 0.1 | done (X11 + Mesa tested in CI; Wayland and NVIDIA untested) |
| 8.2 | Release workflow + first-run setup wizard | 8.1, 6.1 | done (publishing runs on the first `v*` tag; dry run tested) |
| R4  | Research: mistake taxonomy, signals and labelled ground truth (execution vs decision) ([report](docs/research/R4-mistakes.md)) | 5.1 | in progress (report done, 106 punishes reviewed by the owner: report §7; a check on fresh games is to come) |
| 9.1 | Execution checks (L-cancel, tech, wavedash, ledgedash timing …) | 5.1 | done |
| 9.2 | Why was this punished? (execution / decision / outplayed) | R4, 9.1, 9.3, 9.4 (soft) | done (tuned in 9.10) |
| 9.3 | Frame data (startup, IASA, landing lag; safety on shield) | R4 (its data source part) | done |
| 9.4 | Habits and predictability (+ "punished habit" events) | 5.1 | done |
| 9.5 | Neutral and stage control | 5.1 | done |
| 9.6 | Punish quality and DI | 5.1, 9.3 (soft) | done |
| 9.7 | Analysis tracks in the viewer + coach confirm/override | 9.2, 5.2, 5.3 | done |
| 9.8 | Student report across replays | 9.2, 9.4, 9.6 | done |
| 9.9 | Measure the verdicts against the coach's reviews | 9.7 | done (numbers: R4 §7) |
| 9.10 | Tune the verdicts on the coach's reviews | 9.9, R4 | done (72 % → 90 % right class on the games it was tuned on; a check on fresh games waits for the owner) |
| 10.1 | Shareable sessions (was F.1) | 4.2, 9.7 | done (Windows by tests only) |
| 10.2 | Student profiles (was F.5) | 9.8, 4.1 | done |
| 11.1 | Easier start: top bar, first-run window, library, one disc for everything | 8.2, 10.2 | done |
| 11.2 | Viewer for newcomers: side panel pages, visible view switch, first tips | 11.1 | done |
| 11.3 | User guide for brand-new users, on GitHub and in the app | 11.2 | done |
| I.1 | Fix the issues the owner recorded in `issues.txt` (the last step) | every step above | done (until the owner adds new issues) |
| F.x | Future work (see §11) | — | later |

**Parallel lanes once 0.x is done** (each lane can have its own agent):

```
Lane A  Library   : 0.4 → 1.1 → 1.2 → 1.3 → 1.4
Lane B  Viewer    : 2.1 → 2.3 → 2.6 → 2.7  (2.2, 2.4 and 2.5 in parallel with 2.3)
Lane C  Analysis  : 5.0 → 5.1 → 5.2 → 5.3
Lane G  Deeper    : R4 → 9.3 → 9.2 → 9.7 → 9.8   (9.1, 9.4, 9.5, 9.6 in parallel after 5.1)
Lane D  Dolphin   : R1 → 6.1 → 6.2 → 6.3 → 6.4   (6.5 after 6.2)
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
| 7 | (after v1) **Why** a player got punished: execution vs decision mistakes, habits, punish quality, DI; the coach confirms each verdict | R4, 9.x |
| — | Single user for now, but **don't block portable session files** later (sharing with students) | 4.1, 4.2, F.1 |

**Non-goals for v1:** online/multi-user collaboration, macOS builds (nothing should prevent them,
but they aren't tested), live spectating of games in progress.

---

## 3. Decision log

| Date | Decision | Why |
|------|----------|-----|
| 2026-12-07 | **Hybrid rendering**: a built-in 2D renderer (instant, fully controllable) plus optional "HQ" video pre-rendered through Slippi playback Dolphin, both driven by the same frame clock | Slippi Dolphin is hard to control from outside (frame step, overlays, binding markers); pure 2D doesn't look like the real game |
| 2026-12-07 | ~~Electron + TypeScript + React + Vite~~ (Tauri measured and rejected, see [R0](docs/research/R0-desktop-framework.md)) | **Superseded the same day by the next row.** R0 only compared two ways of shipping a web page, and was measured on a different machine |
| 2026-12-07 | **Rust native: eframe/egui (glow) + libmpv (render API) + peppi**, one Cargo workspace (see [R0b](docs/research/R0b-rust-native-desktop.md)) | Measured on the main machine (Hyprland/Wayland, NVIDIA): frame-exact seeks 20/20 (~20 ms), ±1 frame steps 60/60, playback with a heavy overlay showed every frame; Chromium also passed, so video was a tie. Native wins on: no browser in the app, files played straight from disk, no timer quirks, small app, one language. Costs accepted: port slippi-js stats to Rust (5.0), a lenient replay reader because peppi rejects ~2.8 % of real replays that slippi-js reads (0.4), hand-built UI widgets |
| 2026-12-07 | Lenient replay reading **without forking peppi**: `crates/replay` pre-scans the event stream with peppi's own rules (event sizes, frame-id and port checks), cuts damaged replays after the last complete frame, and gives peppi a repaired copy | Same result as a fork (every replay readable, no panics) with stock peppi 2.1.2; nothing to maintain or upstream. On the owner's 25,941 replays: 0 unreadable (was 730) |
| 2026-12-07 | Library index reads only each replay's **start and last ~16 KB** (Game Start, Game End, metadata, last frame's post-frame updates); damaged files get the full lenient read. Content hashes are computed lazily (4.1) | Winner and stock difference need the final stocks, which header-only reads lack; reading whole files means 68 GB for the owner's library. 32k replays index in 2.3 s warm, cached start 0.14 s |
| 2026-12-07 | Dates and times in the UI use **`jiff`** (system time zone on Linux and Windows) | Needed for local dates in the list and the date filter; `std` has no time zones. Smaller API surface than `chrono`, tz database handled on both OSes |
| 2026-12-08 | Viewer widgets only emit **`TransportAction`s**, applied in one place (`viewer::tab::transport::apply`) | Buttons, viewport clicks and keys already share it; 2.4's command registry maps its commands onto the same actions instead of calling the controller from each widget |
| 2026-12-08 | Shortcut keys are taken out of egui's **raw input** (`eframe::App::raw_input_hook`), before egui runs the frame; keys are blocked only while a text field has focus or a popup is open | egui counts *any* focused widget (even a button) as wanting the keyboard, moves focus on arrow keys and Tab, and clicks the focused widget on Space, all from the raw input. Reading keys inside the frame meant shortcuts either did nothing after a click or fired twice |
| 2026-12-08 | The viewport shows the source in a **16:9 box** (letterboxed); drawings are stored relative to that box | With the 2D view filling any window shape, its camera (and so where a player is drawn) changed with the window's aspect ratio, and drawings would drift off what they point at. A fixed box makes the picture, and the drawings on it, the same at every window size |
| 2026-12-08 | Drawing undo/redo **by snapshots** of the drawings (`overlay::history::History<T>`, 200 steps per tab) | Drawings are small; copies are simpler than inverse operations and carry over unchanged when 3.2 makes the state a list of layers |
| 2026-12-08 | Viewer tabs: opening a replay that is already open **shows its tab**; a second tab on the same replay comes from "Duplicate". Tab order is Library first, Ctrl+Tab cycles through it | Double-clicking in the library twice shouldn't pile up copies; preparing two moments of one game is still possible |
| 2026-12-08 | A layer made by drawing shows for **3 s from its frame** (`Range`), and drawing goes into the active layer only **while it shows** | Each paused moment gets its own layer that clears itself during playback; "always" and marker rules are one click away in the panel. 3.1 showed every drawing on every frame, which piles up over a session |
| 2026-12-08 | `AnnotationLayer.hidden` (new, `#[serde(default)]`, omitted when false): the panel's eye, on top of the rule | Switching a layer off mustn't lose its rule; `Visibility::Manual { visible: false }` alone couldn't express "range rule, but off" |
| 2026-12-08 | Playback Dolphin always runs with **our own user folder (`-u`)** and is stopped with **SIGINT** after `[CURRENT_FRAME]` reaches the end (see [R1](docs/research/R1-dolphin-playback.md)) | The user's Dolphin config is never touched; `-b` doesn't exit at `endFrame`, and killing anything else leaves a broken AVI |
| 2026-12-08 | "Open in Dolphin" **reuses the Dolphin it started**: later jumps only rewrite the comm file, at least 1.1 s after the last write | A jump takes ~1 s instead of a 2–5 s boot; Dolphin ignores a rewrite within the same second (Slippi Launcher waits for the same reason) |
| 2026-12-08 | ISO check = **disc header first** (`GALE01` revision 2: required), **MD5 second** (unmodified dump: a warning only, hashed off the UI and service threads) | The header is instant and catches the wrong game or region; a modified 1.02 ISO still plays most replays, as in Slippi Launcher |
| 2026-12-08 | HQ dump frame mapping: **video frame k = replay frame `startFrame + 1 + k`**; request one frame early and ≥ 4 late, trim, pad ≤ 4 frames at game end | Measured on three ranges by HUD percent and game timer; the last 3–4 frames before a stop are never dumped |
| 2026-12-08 | Stats (5.0) are a **line-by-line port of slippi-js 9.1.3** over a small owned input (`stats::Game`: the pre/post fields the stats use, extracted once from `svr_replay::Replay`), and serialize to slippi-js's JSON | Same numbers as Slippi Launcher and other tools, checked field by field against slippi-js on every fixture; computers are plain functions, testable with hand-built frames |
| 2026-12-08 | Replays without a Game End: stats use **every complete frame**, where slippi-js stops at its last "finalized" frame (~8 frames before the end) | Those frames were played; slippi-js's cut-off is a side effect of its live-streaming parser, not a rule about the game |
| 2026-12-08 | Details panel: the killing move of a lost stock is **the last move of the opponent's punish that ended on that frame, else a self-destruct** (a punish with no moves is a "Grab Release"), as Slippi Launcher's kill table decides it | Same answer users see in Launcher; slippi-js has no kill-move field |
| 2026-12-08 | Session files get each replay's **SHA-256 from the session worker when it writes**, cached in a `hashes` table of the library cache (path + size + mtime; kept across cache version bumps). A replay that can't be read keeps the hash the tab was opened with | Hashing reads the whole file, so only replays a session references are hashed, never on the UI thread, and once per file version; a missing replay never loses the hash 4.2 relinks with |
| 2026-12-08 | **Unsaved changes** = a tab's name, markers, layers, display options, source or event toggles differ from what was saved, or a saved tab was closed. **Frame and speed are saved but don't count**; a tab never saved counts only once it has a name, markers or drawings | Playing or scrubbing a prepared tab, or browsing replays, must not make the app ask "save changes?" on every close |
| 2026-12-08 | **Opening a session replaces the open tabs** (asking first if anything is unsaved); "Save tab as session…" writes a copy and leaves the open session as it is | One session = one set of tabs and one file, so Save always knows where to write |
| 2026-12-08 | A tab's display options and switches (2D camera, HUD, side panel, marker actions, binding, captions) are saved in **`ViewState.display`, a JSON map the core doesn't interpret**; unknown keys are kept on save | The app's options change more often than the core model; a file from a newer version keeps its extra keys when an older one saves it |
| 2026-12-08 | **One recovery file** (`recovery.json` in the app's data folder): written every 30 s while something is unsaved and when the window is asked to close, deleted once nothing is unsaved or the user chose "Don't save". Finding it at start offers the tabs back | A plain "did we exit cleanly" check: the file only exists while there is unsaved work |
| 2026-12-09 | Session files store a replay **relative to the session's folder (with `/`) only when it is in that folder or under it**; anything else stays absolute. Relative paths are resolved when the file is read, so the app always works with full paths | A lesson folder with its replays can be moved or copied to another computer (or OS) as a whole; no `../` paths that break when only the session file is moved. F.1 bundles by copying replays under the session's folder |
| 2026-12-09 | **Relinking order**: the saved path if its hash matches → the same file name next to the session file → the library's replays of the same size and files once hashed with that hash (first whose SHA-256 matches). A reference without a hash is only matched by name next to the session. A relinked tab **counts as unsaved** (the file isn't rewritten until the user saves) | Only same-size files are hashed, so the search costs a few reads, not the library; a hash match can't pick the wrong game. Writing the user's file behind their back would surprise them; the dot and the message say a save keeps the new place |
| 2026-12-09 | Replays still missing are listed in a **non-modal "Missing replays" window** (Locate… / Search the library again; "Keep this file" when another replay is at the path). Locating one also finds the others in the picked folder, and replays the library indexes later are checked by themselves | The tabs stay usable (markers, drawings) while the user looks. A whole folder moved is one pick, and a session opened at start, before the library's first scan has finished, still finds its replays |
| 2026-12-07 | Step backwards with an **exact seek to frame N−1**, never mpv's `frame-back-step` | `frame-back-step` stalled on 6/30 back-steps in R0b; exact seeks were 100 % exact and fast |
| 2026-12-08 | Take-over stage A = **TM-CE Lab savestate from `tm_replay`** (MIT; what rwing uses); stage B = **spike a Gecko code + `shouldResync: false`** in our playback user folder before any fork (see [R3](docs/research/R3-takeover.md)) | The exporter exists and works on our fixtures; Dolphin savestates can't move between playback and TM-CE. Playback's overwrites are inputs, plus position/RNG only when resync is on, which the comm file can turn off |
| 2026-12-22 | **Take-over runs in Slippi's own playback Dolphin** with two Gecko codes in our user folder (R3's stage B, as a spike first, then the main path); the TM-CE savestate route, `tm_replay` and a Dolphin fork are dropped | The spike worked at once: the game is exact up to frame N (same inputs and state as the recorded replay), needs no other ISO, no menus and no game-derived files, works in doubles and with items and stage state, and goes on after the replay's end. 5 s to the lead-in, 24 s at the end of an 8-minute game (software graphics) |
| 2026-12-22 | The codes are **the installed Slippi codes with ours in front**, read from the user's `Sys/GameSettings/GALE01r2.ini` at launch; a Dolphin whose codes don't look as expected is refused | Dolphin allows one code per address and the last one wins, so ours must contain Slippi's. Reading them keeps working when offsets in them move, and nothing of Slippi's is copied into this repo |
| 2026-12-22 | **Controllers come from the user's netplay Dolphin settings**, and the game itself gives the first one plugged in to the taken-over player (the next to a freed one); a keyboard layout is added when only the adapter is set up | No controller setup in this app, and no need to plug into the port the player had |
| 2026-12-22 | **Going back = a Dolphin save state** made by the app at the start of the lead-in (a hotkey bound to a named pipe), loaded with F1; Dolphin's other hotkeys are off in this folder | A retry takes 0.4 s instead of a restart. Playback Dolphin seeks with the arrow keys and pauses with Space, which collides with playing on the keyboard |
| 2026-12-22 | **Dolphin's window is put over the view from outside, through the X11 window manager** (`x11rb`, pure Rust): no borders, transient for our window, moved after ours; its main window is withdrawn. Elsewhere only Dolphin's own position settings are used | Dolphin has settings for the window's place but none for its borders. Embedding (reparenting) would break its keyboard focus, and Windows would need `unsafe` |
| 2026-12-22 | **An opponent that reacts is part of the *restore* code** (`crates/takeover/src/react.rs`): we write its inputs while it is hit, and switch the game's own CPU player on for recovery and "fights back". Its dice are thrown with everything the controllers did | Real inputs go through the game's own DI and tech rules, and the game can already recover with every character. A save state brings back the game's dice, so every try would go the same way with those |
| 2026-12-23 | **The 3D view's sounds are worked out from the replay** and mixed by our own port of the game's sound engine (`crates/render3d/src/sound/`): sound programs, voices, pan, reverb and delay at the game's 32 kHz and 5 ms ticks | A replay holds no sounds. The same rules as the game's (state scripts, hits, surfaces, items) give 97% of the game's own sounds, nearly all on the exact frame, at any place and speed, without Dolphin. Nothing of the game is shipped: samples, scripts and tables are read from the user's disc |
| 2026-12-23 | **`cpal` plays them** (Apache-2.0; ALSA on Linux, WASAPI on Windows), on a thread of its own that opens the device when something plays and closes it after 8 s of silence | Pure Rust for us and small. libmpv can't take sounds that are made as we go. Building on Linux now needs ALSA's headers; the library itself is part of every desktop, so the AppImage doesn't carry it |
| 2026-12-23 | **Frame data counts in the replay's own `state_age`**, and `Move::nth` turns it into the frame players speak of | Analysis can look up a replay's frame directly. The two differ for follow-up jabs, grabs and pummels, whose count begins at 0 |
| 2026-12-23 | **`svr-analysis` depends on `svr-render3d`** for reading the disc, instead of a shared crate for the readers | It only needs `glam` and has no GL; moving the readers would touch every file of the 3D view for nothing |
| 2026-12-23 | 9.2 **gives a verdict only when a rule's cause fits, else `unclear`** (about 40 % of all punishes), each with its confidence and the frames that show it | A wrong verdict costs the coach's trust; seven in ten of the unclear ones are hits in the middle of a punish, which R4 leaves to the coach anyway |
| 2026-12-23 | 9.10 **a move counts as whiffed only if the opponent's attack started after it could have hit**; before that both swung and one won (`beaten-in-neutral`) | The most common wrong verdict in the owner's reviews, and one that blames a player for nothing. It needs the disc; without it the old rule stays |
| 2026-12-23 | 9.10 **rules are changed only for a reason the replay shows** in several reviews, not to fit single ones; hits in the middle of a player's own punish stay `unclear` | 87 counted reviews are few: rules that fit each of them would be wrong on the next game. The owner gave those hits many different reasons |
| 2026-12-07 | **Take-over is staged**: research first, then the simplest working approach (savestate / TM CE), then optionally a patched playback Dolphin | Smooth take-over probably needs C++/ASM changes to Slippi; it shouldn't block the rest of the app |
| 2026-12-07 | Session files reference replays by **path + content hash**, never by path alone | Lets missing replays be relinked, and keeps portable sessions possible later |
| 2026-12-07 | Internal time unit is the **Slippi frame index** (integer, starts at −123) everywhere: markers, events, drawings, video sync | One unit, no float drift; matches peppi and slippi-js |
| 2026-12-07 | 2D renderer v1 draws **shapes only** (port-coloured bodies, measured stage geometry), and its camera and picture are a **pure function of the frame** (follow camera = players' box averaged over the last 20 frames) | No assets or licences needed before R2; seeking is as cheap as playing and gives exactly the picture playback would |
| 2026-12-08 | **No game data in the repo or installer, ever**: 2D v2 outlines are downloaded at first use (pinned Slippi Lab commit + sha256), 3D renders read the user's own ISO (see [R2](docs/research/R2-2d-renderer-assets.md)) | Melee's models/animations are Nintendo's; Slippi Lab's MIT licence covers its code, not the traced outlines |
| 2026-12-08 | **HQ video can also come from melee-3d-viewer** (MIT, pinned commit) driven headless, as a second backend to Dolphin frame dumping (step 6.5); its GX player / Export Video (`public/gx`, built from the unlicensed decompilation) are stripped and never used | Measured: real 3D stage and fighters, ~1 s load, 26 fps frame-exact in-page capture; no Dolphin config or real-time limit. Not a live in-app view, so R0b's "no browser in the app" stands |
| 2026-12-08 | ~~**Don't port the 3D renderer to Rust**~~ | **Reversed 2026-12-08 (next row).** ~41.5k lines of TS (HSD scene graph, skinning, GX materials) for a picture we can already capture |
| 2026-12-08 | Marker **show / hide layer actions are playback state, not edits**: they override the layer's rule (not its eye or its view) until the next jump (seek, step, skip, scrub) or until actions are switched off; the layer's saved rule never changes | A prepared tab looks the same every time it's opened or scrubbed; playing across the marker again redoes it (3.4) |
| 2026-12-08 | Take-over 7.1 ships **none of `tm_replay`'s game-derived blobs** (R3 §4 option b): the function tables are generated from the user's ISO at first use (the crate's `extract_fn_table`), and the 54 KB match-init savestate has to come from the user's machine too, or 7.1 waits. Provisional: the owner was asked on PR #23 and may choose (a), using the crate as it is | Follows the R2 row above (no game data in the repo or installer). Switching to (a) later only removes work; shipping the blobs first couldn't be undone for copies already given out |
| 2026-12-08 | **Port melee-3d-viewer's 3D renderer to Rust** (step 6.6, `crates/render3d/`), reversing "Don't port the 3D renderer" | The owner wants a live, scrubbable 3D view inside the app, which neither a browser (against R0b) nor offline rendering (6.5) gives. Port only from melee-3d-viewer (MIT, incl. code under noclip's MIT notice) and HSDLib (MIT); never from the decompilation or decomp-generated tables (`item-animations.generated.ts`, `public/gx/`); no game data in the repo, files are read from the user's ISO at run time. R2 found that melee-3d-viewer's behaviour was itself written from the decompilation, so the port carries that grey zone into the repo; the owner accepted this |
| 2026-12-08 | 3D: file parsing and animation in **`svr-render3d`** (`#![forbid(unsafe_code)]`, no GL); the GL drawing in a second package **`svr-render3d-gl`** at `crates/render3d/gl/` (listed in the workspace members), the only place with `unsafe` (glow's API is all `unsafe fn`) | Everything that reads untrusted file data stays unsafe-free, as AGENTS.md asks; a crate-level `forbid` can't be relaxed for one module |
| 2026-12-08 | 3D **camera is our own**: a simple camera that frames the stage's models; melee-3d-viewer's `camera.ts` and its math helpers (`gxmath.ts`, `fx/gamemath.ts`) are not ported | Those files describe themselves as written from the decompilation; a framing camera needs none of it |
| 2026-12-08 | 3D **maths in plain `f32`** (`glam`), not GameCube bit-exact floating point (no fused multiply-add emulation, Gekko estimate tables or the game's `sinf`) | A viewer needs the right picture, not the game's last bits; the bit-exact helpers are decomp-derived |
| 2026-12-08 | 3D **fighter mesh visibility from HSDLib's description** (MIT, Ploaj) of the data file's model lookup tables (`SBM_PlayerModelLookupTables`: each high-detail group shows its first option, low-detail meshes hidden, as its viewer's `ResetModelState` does); melee-3d-viewer's code for it is not ported | Owner's decision. HSDLib documents the structure and its default state; if it hadn't, every mesh would have stayed drawn and the gap written up |
| 2026-12-08 | 3D **action state → animation by name**: the public action-state names (the sheet the Slippi spec links, as Slippi Lab's MIT `actionNameById` transcribes it) matched to the animation names in the fighter's own `PlXxAJ.dat` (`..._ACTION_<Name>_figatree`); character-specific or unmatched states stay unmapped (bind pose / wait) and are listed in the notes. melee-3d-viewer's action tables, `item-animations.generated.ts` and anything decomp-derived are not used | Owner's decision. Names are public; the animations come from the user's disc |
| 2026-12-08 | 3D **animation playback written from the file format**: figatree tracks decoded and interpolated (constant, linear, Hermite spline, slope, key) with our own `f32` code from HSDLib's description (`HSD_FigaTree`, `HSD_Track`, `FOBJ_Decoder`, `FOBJ_Player`), applied to the skeleton every frame | Owner's decision. Keeps the animation code clear of the decomp; plain `f32` as for the rest of the 3D maths |
| 2026-12-08 | The app's **3D view is a switch on the tab** ("3D view" in the side panel, `--3d` on the command line), drawing the frame the tab's 2D source was given from the same extracted frames; the disc image is the settings' `iso_path` (the one "Open in Dolphin" uses, chosen under "Dolphin"), else `SVR_MELEE_ISO` | Playback, markers, speed and presentation mode stay one code path; no second replay read; one ISO setting for both features. Without a disc, or with one that can't be read, the 2D view is drawn and the side panel says why |
| 2026-12-09 | 3D **action state → animation from the game's own tables**, read at run time: the motion-state tables in the user's `main.dol` give each state an index into the fighter's action table in `PlXx.dat` (HSDLib `SBM_FighterAction`: animation offset in `PlXxAJ.dat`, flags); name matching stays as the fallback when the executable can't be read | Name matching can't get there: the action table isn't state-ordered (Fox's `KneeBend` plays `Landing`, `Wait1` appears twice) and the specials (341+) have no public names that match the files. The DOL addresses and state counts are offsets from melee-3d-viewer's `dol.ts` (`DOL_TABLES`), **possibly decompilation-informed** (open provenance question for the owner); they are kept in one place (`crates/render3d/src/motion.rs`) and nothing read from the DOL is stored or shipped |
| 2026-12-09 | 3D **animation frame = Slippi's `state_age`**, clamped to the animation's length (hold the last frame, never wrap); a stand-in animation (Wait/Fall) keeps looping | The game scales the counter by the animation rate and restarts it itself when a looping animation loops (checked on the FoD fixture: `LandingAirLw` counts 0, 3.34, 6.69…); melee-3d-viewer `animtime.ts` does the same. The old `state_age − 1` with wrap-around was off by one and restarted one-shot animations |
| 2026-12-09 | 3D **root motion**: when the action-table entry has flag `0x80000000`, `TransN` (joint 1; 2 for Mewtwo and Game & Watch) gets no translation (melee-3d-viewer `fighter.ts` `applyAnim`) | Rolls, dashes, ledge getups and the like move the fighter in the animation and in the replay's position; without this they move twice. The `0x04000000` second-root flag isn't handled |
| 2026-12-09 | 3D **starting mesh parts per fighter** (`fighter::starting_parts`, from melee-3d-viewer's `DEFAULT_PART`/`PEACH_PARTS`/`PICHU_PARTS`) on top of HSDLib's default visibility | HSDLib's default shows each high-detail group's first option, which shows Ganondorf's sword and other parts the game hides until a move brings them out; subaction scripts that show them again aren't interpreted |
| 2026-12-09 | 3D **thrown/held states use our own stand-in**: `Thrown*`, `Shouldered*` and the character-specific `Capture*` states without an animation show `CaptureWaitHi` (the held pose) | The game plays the thrower's animation retargeted onto the victim by named parts (needs `PlCo.dat`'s part table and more of melee-3d-viewer's `parts.ts`); the held pose is much closer than standing |
| 2026-12-09 | 3D **item type → model is our own matching**: the common items (ids 0x00–0x2A) are their index in `ItCo.dat`'s `itPublicData` item list (HSDLib's script editor loads items by that index); fighters' projectiles are an index into the fighter's article list (`ftData` +0x48). The indices agree with melee-3d-viewer's (MIT) article table and were checked by dumping every article (joints, meshes, states) and by screenshots of replays with lasers, blasters, missiles, Samus's charge shot, Sheik's needles, Dr. Mario's pill, Mario's fireball, Peach's parasol and Mr. Game & Watch's turtle and parachute | Item ids are the Slippi spec's public list; HSDLib (MIT) describes `SBM_Article` / `SBM_ItemState` / `SBM_ItemModel`. Kirby's copy items (0x82–0x99), Fox/Falco's illusion shadows, the capes, Disable and Toad's spores have no mapping (not drawn, logged) |
| 2026-12-09 | 3D **item state → animation is the identity**: the replay's item state indexes the article's own `SBM_ItemState` list (its `HSD_AnimJoint` plays from the state's first frame, looping when its AOBJ says so); a state past the list or without an animation is the rest pose. melee-3d-viewer's `item-animations.generated.ts` (from the decompilation) is never read | Our own matching from the file's data. The game maps some states to other list entries; where that differs the wrong (or no) animation shows. The state's age isn't in the replay: it is counted by spawn id |
| 2026-12-09 | 3D **item joint visibility from HSDLib**: joints with `JOBJ_HIDDEN` start hidden and the state's `HSD_A_J_BRANCH` track (HSDLib's `JointTrackType`) shows or hides them (value ≥ 0.5 shown); a joint's own flag decides for its meshes | Mr. Game & Watch's props switch their pictures this way; without it most of them drew nothing |
| 2026-12-09 | 3D **costume = the replay's costume index, no team table**: the model file is that index in the fighter's costume list (melee-3d-viewer `fighter.ts` `FIGHTERS`, names checked against the disc); Nana pairs with Popo by position | In team battles the replay's index already is the team costume (doubles fixture: red team costume 0, blue team costume 2 = `Bu`), so the game's team → costume table (game data) isn't needed. The team shade (light/dark, for same-character teammates) is our own white/black tint |
| 2026-12-09 | 3D **a costume without visibility tables takes the first costume's**, per table (melee-3d-viewer `fighter.ts`); the metal model's tables (HSDLib `MetalMainModel`) start hidden | Most fighters fill in only costume 0's tables: with empty ones every mesh showed in other costumes (Ganondorf's sword and the low-detail model in his blue costume) |
| 2026-12-09 | 3D **shield = our own sphere** at the centre of the posed body's bounding box, radius `ShieldSize / 2` (HSDLib `ScriptRenderer`) × our own health factor (`0.3 + 0.7 × shield / 60`) × model scale, in the port colour, from the spec's shield flag or the guard states 178–182 | HSDLib's `ShieldBone` doesn't index our preorder joint list (Falcon's lands at his feet); the game's shield effect and shrinking rule are game logic. Yoshi gets the sphere, not his egg |
| 2026-12-09 | 3D **status visuals are our own drawing from recorded state only**: red flash while in hitlag (spec flags), white / pale-blue blinking every other two frames while invulnerable / intangible (hurtbox state), ±0.8 sideways shake in hitlag, a flat disc for the respawn platform (states 12–13) | The game's colour animations, shake and the angel platform model are game logic or effects; these are simple, deterministic functions of the frame |
| 2026-12-09 | 3D **Mr. Game & Watch: outline shells hidden, costume colour on every material** (melee-3d-viewer `fighter.ts`: article slot 10's lookups; special attributes +0x4, four bytes a costume) | Without it every outline shell of every prop drew over him. melee-3d-viewer draws the shells as a coloured outline behind him; we don't draw an outline. The two offsets' comments in melee-3d-viewer name game functions: **possibly decompilation-informed** (open provenance question). His thinness factor (attributes +0x0) isn't applied |
| 2026-12-09 | 3D **Kirby's copy hats: not drawn** | They are separate files (`PlKbCp*.dat`); which ability Kirby holds isn't in the replay, and gaining/losing one and attaching the hat is game logic (melee-3d-viewer's `kirby.ts` follows decompilation functions) |
| 2026-12-09 | 3D **stage materials from HSDLib's viewer shaders** (MIT; `HSDRawViewer/Shader/gx*.frag`, `RenderJObj.cs` `SetupMObj`): ambient/diffuse/specular passes, per-TObj colour/alpha maps, lightmap flags and TEV, PE blending, alpha test and depth, opaque before translucent; lights and fog per stage part from the part's own light list and fog (`SBM_Map_GOBJ` +0x18/+0x1c); fighters and items use a default light | melee-3d-viewer's `texp.ts` (written from the decompilation) and its bit-exact `gx.ts`/`gxlights.ts`/`fog.ts` stay unported; HSDLib describes the same rendering model as a viewer, which is what we need |
| 2026-12-09 | 3D **stage animation: every part plays its first AnimJoint / MatAnimJoint set, looped from the match's first frame (`-123`)** | Which set a match plays is the stage's own code (not ported). Set 0 is what the file offers first; it gives FD's colours, Battlefield's and Dream Land's backgrounds, FoD's and Yoshi's Story's motion. Exceptions only where the replay says more (FoD platforms, Whispy) |
| 2026-12-09 | 3D **placeholder colour**: a material whose diffuse/ambient is exactly magenta `(1, 0, 1)` is drawn pale violet `(0.82, 0.78, 1.0)` | Final Destination's trims are magenta in the file and coloured by the stage's code at run time (melee-3d-viewer's `skeleton.ts` notes it); the real colour is game logic, so we pick one that fits the stage |
| 2026-12-09 | 3D **Fountain of Dreams' platforms** are the joints right under a part's root at `x = ±47, y = -1.5`; the replay's heights (event `0x3F`, read by `svr_replay::stage_events`) set their `y`, the 2D view's start heights before the first event | Found by looking at the file; matches the 2D view's measured platform positions |
| 2026-12-09 | 3D **Whispy**: while a replay's latest non-zero Whispy event (`0x40`) is recent, Dream Land's face and flower parts play their set of 321 frames (direction 1, left) or 319 frames (direction 2, right) once from the event's frame; the flower part rests between blows; replays without Whispy events play set 0 | The file's face part has sets of 35, 319, 33, 33, 35 and 321 frames and the flower part 319 and 321; a blow event is followed by a stop 274 frames later, close to those lengths. Which length is which direction: from screenshots (the 319 set bends the right-hand flowers and turns the mouth right on a direction-2 event) |
| 2026-12-09 | 3D **camera limits and follow box**: the stage's camera limits and blast zones come from its general points (`map_head` +0x00, HSDLib `SBM_GeneralPoints`, point types 149–152); the follow box clamps fighters into the camera limits, ignores dead/respawning fighters (states 0–10, as the 2D follow camera) and is at least the 2D view's smallest follow view (140 × 80) | Fighters far off-stage pulled the camera to the backdrop (FoD) or far out (Pokémon Stadium); the camera itself stays our own |
| 2026-12-09 | 3D **GL objects of a closed tab** are queued in a process-wide list on `Drop` and deleted by the next 3D paint callback (`threed/cleanup.rs`) | GL calls need the context, which only a paint callback has; anything still queued at exit goes with the context |
| 2026-12-09 | 3D **effects: melee-3d-viewer's effect code is not ported** | Every one of its effect files (`effects3d.ts`, `hitlag.ts`, `shadow.ts`, `illusion.ts`, and in `fx/`: `appsrt`, `bgflash`, `charges`, `colanim`, `contact`, `dispatch`, `drawn`, `draw`, `gamemath`, `invincible`, `launchsmoke`, `native-callbacks`, `particles`, `script`, `swordtrail`, `world`) says in its header that it was written from the decompilation or names game functions as its source; `bank.ts` and `checkpoints.ts` don't, but they only serve those. Effect files are read from HSDLib's layouts (`SBM_EffectTable`, `SBM_EffectModel`) |
| 2026-12-09 | 3D **blast-zone explosion** = `EfCoData.dat` effect model 25, from the first frame of `DeadDown`/`DeadLeft`/`DeadRight`/`DeadUp` (states 0-3), for its table's 50.1 frames, at the fighter's position on that frame, its +y turned towards the stage (down 0, right +90°, up 180°, left −90° about z). Star and screen KOs (states 4-10) have none | Watched in Dolphin on the FD fixture's three blast deaths (2055 right, 3296 bottom, 5260 bottom): the model's dome, column and green flames are there from the death's first frame, where the replay puts the fighter, and match the model's own animation over ages 0-7. The game's red/blue port-coloured column, star, sparkles and smoke after it are particles, not drawn (see the 6.6 effects notes) |
| 2026-12-09 | 3D **effect blending**: an effect mesh without a PE description of its own is blended additively (`SRCALPHA`, `ONE`, depth-tested, no depth write) | The blast's materials have no PE; drawn with ordinary alpha blending, its dark texels grey out the stage behind it, which the game never does (Dolphin, FD frame 3300). Done in `svr_render3d::effects` by giving those materials a PE, so the GL crate is unchanged |
| 2026-12-09 | 3D **thrown fighters** play the thrower's victim animation (`PlyTaro_Share_ACTION_T<Thrower>Throw…`, one node per named part) laid on the victim's joints through `PlCo.dat`'s per-fighter part tables, minus the parts a model leaves out (`svr_render3d::thrown`). The replay doesn't name the thrower: of the other shown fighters with an animation for that state, one in a grab/throw state (212–222) first, then the nearest (our own rule; only matters with more than two fighters) | HSDLib (MIT) `SBM_BoneLookupTable`, `BoneTables`, `SBM_PlCoFighterBoneExt`, `ScriptRenderer`'s throw dummy. melee-3d-viewer's `parts.ts` says it comes from the decompilation and isn't used. Checked against Dolphin (Falcon's down throw on Puff) |
| 2026-12-09 | 3D **states without an animation** (motion index `-1`): `DeadDown/Left/Right/Up`, `Sleep` and `Entry` hide the fighter; any other (e.g. `EntryEnd`) keeps the pose of the latest earlier frame that had an animation, up to 600 frames back (`svr_render3d::still`) | Observed in the playback Dolphin (`ko-fd-puff-falcon-v3.20.slp` frames -120, -70, 2080). Replaces the Wait/Fall fallback for those states |
| 2026-12-09 | 3D **not ported, decompilation-derived in melee-3d-viewer**: Rollout's spin (`rollout.ts`), the `0x04000000` second root (`fighter.ts applyAnim`, cites game functions), the hand's hold pose and item attachment (`itemhold.ts`, `parts.ts`) | Provenance rules; left for the owner (see the 6.6 anim gaps notes) |
| 2026-12-09 | 3D **placeholder colour dropped** (replaces the pale-violet row): magenta materials are drawn as the file has them | The playback Dolphin shows FD's trims pure magenta at every frame checked (-60 to 5400, all background phases), so the file's colour is the game's |
| 2026-12-09 | 3D **GX colour channel**: lit colour = material colour x clamp(ambient register x ambient + lights, 0, 1); a vertex-coloured material uses the vertex colour as its material colour, not the diffuse | GX's channel rules (public GX docs); the unclamped sum washed out bright stages |
| 2026-12-09 | 3D **Pokémon Stadium transformations**: the fields are `GrPs1.dat` fire (type 3), `GrPs2.dat` grass (4), `GrPs3.dat` water (9), `GrPs4.dat` rock (6, by elimination: no replay here has one); the normal field is `GrPs.dat` part 2 joint 2 + part 5. A field moves as a whole: height `h` drawn at `scale × h + lift`; lowering (event 4) scale 1 → 0.05 over 120 frames; rising (event 5) scale 0.05 → 1 over 120 frames and lift -10 → 0 over the first 60; the lowered old field shows until event 6 | Fields by looking at the files and the game in Dolphin (slippi-js' `stadiumTransformations.slp`, used in place). Motion measured from that replay: fighters standing still ride the fields' ground, and their recorded heights fit this to 1e-3 for every transformation in it (grass, fire, water, back to normal). When the game drops the old field can't be seen (it's under the new ground by then) |
| 2026-12-09 | 3D **follow camera's smallest box 112 × 64** (was 140 × 80) | Our own camera (not ported); with fighters close together the game in Dolphin shows them about 1.25× bigger (FD, Yoshi's Story, Battlefield, FoD compared at the same frames) |
| 2026-12-09 | 3D **merged into main with five decompilation-cited facts kept**: DOL offsets (`dol.ts`), starting parts + root motion, item article indices/drawing, G&W offsets, Kirby hats groundwork | The owner chose to keep them for the merge rather than drop the features; they are facts restated in our own code, no decompilation code or game data in the repo. Step 6.7 tracks re-deriving them by observation |
| 2026-12-09 | **Claims are made on GitHub, not locally**: a step is taken if `origin/main` marks it `in progress`, an open PR names it, or a `step/<id>-*` branch is unmerged; the claim is a pushed branch with a draft PR opened before any code; merged branches are deleted | Several agents work in parallel. A claim commit kept on one machine until the PR (as 4.2 and 6.6 did on the same day) is invisible to the others, so two of them could build the same step |
| 2026-12-09 | **Game events**: `GameEvent.kind` is a registry id string (`"edgeguard"`, kebab-case, the same ids as `ViewState.enabled_event_types`); ports are port indexes; `label` is built by the detector; type-specific details go in a free `data` map. JSON keys are snake_case like the rest of the session file | The core doesn't need to know the detectors; new types need no schema change; 5.2's tooltips and 5.3's marker labels use `label` as is |
| 2026-12-09 | **Punish vs long punish are exclusive**: each conversion (from 5.0, so 1v1 only) is either a `long-punish` (≥ N moves or ≥ X %), a `punish` (≥ 2 moves or a kill) or neither; every conversion also gives one opening event (`neutral-win` / `counter-hit` / one `trade` per pair) | A conversion shows up once on the timeline; single pokes would drown the punish track but are exactly what openings count |
| 2026-12-09 | **Who took a stock**: the opponent who last damaged the player, unless the player was *safe* after that hit (standing, on the ledge or the respawn platform, not in hitstun, teching or lying after a missed tech): then it's a self-destruct, except when an opponent hung on the ledge in the last second (ledgehog → that opponent). A shield break counts as the breaker's hit | Matches slippi-js's conversions on the checked case (a missed tech at the edge, slide off, die = the hitter's kill); intentional run-offs and Rollouts off the stage come out as self-destructs |
| 2026-12-09 | **Edgeguard** = an offstage span (in the air past a ledge or > 10 units below the stage, until standing, holding the ledge or dying) in which the target used their double jump or a recovery move (special fall or a character-specific state) and an opponent hit them, or held the ledge as they died; success = died. Ledge x of the 6 legal stages is duplicated in `svr-analysis` (`events/geometry.rs`) from the 2D renderer's measurements; other stages get no edgeguards or recoveries | The spec's conditions with a concrete "offstage"; a hit that only launched them (onstage) isn't an edgeguard. The analysis crate can't depend on the app |
| 2026-12-09 | **Deeper analysis (milestone 9) is explainable and coach-confirmed**: every verdict (execution / decision / outplayed / trade / unclear) carries its frames, inputs and a sentence of evidence; rules before any learned model; the coach confirms or overrides and that is saved in the session. R4 labels real openings with the owner first | A wrong verdict shown as fact in a live lesson does more harm than none; the ground truth tells us which classes the replay data can really separate |
| 2026-12-09 | **A tab's event types are saved only once the user picks them**: an empty `enabled_event_types` means "the settings' defaults" (which is also what tabs saved before 5.2 have); `display.no_event_types` marks a tab with every type switched off; ids this version doesn't know are kept. Failed attempts (`result: fail`) are drawn fainter on the timeline | Changing the defaults reaches every tab that never chose; old sessions open with the defaults and don't show as unsaved; round trips stay exact |
| 2026-12-09 | **One event-detection worker for the whole app** (`viewer/events/service.rs`), started on first use, results kept by replay path; a timeline click on an event seeks `event_lead_in_frames` before it | Tabs of the same replay share the cache; detection never runs on the UI thread; the lead-in shows what led to the event |
| 2026-12-09 | **A marker made from an event sits on the event's first frame** (not the lead-in frame), with the event's text as label and its type's colour; a frame that already has a marker gets no second one. `E` / `Shift+E` and the list's rows go to the lead-in frame, like timeline clicks | The marker marks the moment; playing into it from the lead-in (or a pause action) shows what led to it. One marker per frame keeps bulk runs safe to repeat (a punish and its neutral win start on the same frame) |
| 2026-12-10 | **HQ renders are whole games, padded so video frame k = replay frame −123 + k** (sidecar `startFrame: -123`). Dolphin is asked to start at **−110**: it fast-forwards there and dumps from −109 on (R1's rule; the game timer in six dumps). ffmpeg places the dumped frames by position, not the AVI's timestamps (they leave a gap after the first frame that a constant frame rate filled with a copy). The 14 frames before are filled with copies of the first dumped one, the 3–4 undumped tail frames with the last | One mapping for every render, so 6.3 seeks with no per-video offsets. Asked to start before the game (−124), the dump starts whenever Dolphin has booted (2, 4 and up to ~16 frames late in three runs), so that isn't used |
| 2026-12-10 | Renders run in a **Dolphin user folder of their own** (`render-user`), with audio output off (the audio dump still works), and Dolphin is given the game's last frame as its end frame | A Watch Dolphin can be open meanwhile without its keys being overwritten; no game sound during a render; with no end frame Dolphin plays on (into the dump) while it's being stopped |
| 2026-12-10 | HQ video is **copied into the view with a framebuffer blit** inside an `egui::PaintCallback`, not registered with egui as a native texture | Registering needs eframe's `Frame`, which only the app's `ui` has; with the blit a viewer tab makes its own mpv player from the GL context the app hands it (`VideoGl`). Overlays painted after the callback still show on top |
| 2026-12-10 | **Video sync: mpv is the clock while playing, the controller when paused.** The controller asks the source every tick (`FrameSource::clock`, default: its own real time) and follows `SourceClock::At(frame)` forward; paused, every difference (steps both ways, seeks, marker pauses) is fixed with an exact seek. A picture rendered while mpv says it's seeking is never trusted; a seek with no picture after it within 50 ms is sent again (twice, then `time-pos` is believed) | Measured with a barcode render (`--video-check`): mpv sometimes renders a redraw of the old picture during the seek and then ends it without rendering the target. With the retries: seeks 20/20, ±1 steps 60/60, marker pause at 2× exact, in three runs. `time-pos` is the frame mpv has queued, so while playing the controller leads the picture by 1–3 frames; no mpv property gives the shown picture's timestamp |
| 2026-12-10 | **Renders from earlier runs are found by a cache lookup** (`DolphinCommand::FindRender` → `DolphinEvent::RenderLookup`), once per replay shown in a tab; the Dolphin service hashes the replay and checks the cache | "Only offered when a render exists" has to hold after a restart too. The lookup is the same hash the render job uses for a cache hit, so there is one cache rule. A few ms of hashing on the Dolphin service thread, never on the UI thread |
| 2026-12-10 | **Hiding Dolphin while rendering is an option (Xvfb, Linux), off by default** | Xvfb draws in software (~10–14 frames/s instead of 60); R1's nested KWin fails on NVIDIA (`wl_drm: invalid format`); a visible window keeps renders real time |
| 2026-12-10 | Replays: **events shorter than their version says are retried zero-padded; stage events before v3.18 are read by claiming v3.18 in the repaired copy** | peppi reads every field its version gates and fails at the end of a short event; slippi-js's v3.17 test replay has 64-byte pre-frame updates and stage events. peppi gates nothing else on 3.18 (checked in its source), the real version is put back on the result, and both happen only in the repaired copy, after peppi refused the file |
| 2026-12-10 | 3D **status tints from frame dumps**: none for dodges, ledge, throws, Rest or hits; white during `EntryStart`/`EntryEnd`; a white pulse every 11 frames for the 120 frames after the respawn platform | The playback Dolphin shows no tint in those states (frames 300, 686, 962, 1610 of `ko-fd-puff-falcon-v3.20.slp`); the entry and respawn looks were measured from Jigglypuff's body colour frame by frame. Being invulnerable alone (a throw) shows nothing, so the pulse is tied to the respawn, not the hurtbox state |
| 2026-12-10 | 3D **a stage shows the background phase every match starts in** (`later_phase_parts`: Battlefield parts 1–4, FD part 9 left out) | The game shows one background phase at a time and switches by its own stage code at times that differ between replays (Battlefield in one replay: dark until ~2400, warp at 3000, grid tunnel at 3600, sunset 4200–5400, dark at 6000). Drawing every phase at once was further from the game than drawing the first one |
| 2026-12-10 | 3D **stage joints flagged hidden are kept and shown or hidden by their animation's `NODE`/`BRANCH` tracks** (HSD's rule) | FD's galaxy (parts 4–8) is flagged hidden in the file and shown by its animation; we dropped hidden joints when loading. The other four legal stages render pixel-identical with the change |
| 2026-12-10 | 3D **sword trails re-derived by observation and HSDLib** (the fighter's `SBM_AfterImageDesc`, HSDLib's `AfterImageRenderer`), not melee-3d-viewer's `swordtrail.ts` | Owner's decision on the 6.7 open item; HSDLib is MIT and the result was matched to Dolphin |
| 2026-12-10 | 3D **follow camera made game-like**: per-stage FOV, sideways turn, framing margin and smoothness from the stage's grGroundParam (HSDLib layout), the rest fitted by eye to Dolphin; supersedes the simple framing camera. Still no decompilation | The old camera framed every fighter tightly and looked off; the stage file holds the game's own per-stage values |
| 2026-12-10 | 3D **effects matched by observation**: script effect ids ≥ 1000 through a hand-matched table, hit sparks on percent rises, character effects keyed by fighter code + animation name; particles drawn before the fighters | No decompilation tables allowed; animation names are stable across states and readable from the game files the user supplies; the game's fighters cover sparks |
| 2026-12-11 | 9.1 **input timing counts only frames the player's logic ran** (a frame whose action state and frame counter didn't change is frozen in hitlag and doesn't count), and **a press is the first frame of a hold**: L-cancel = analog L/R ≥ 0.3 or a click or Z, whichever starts the hold; tech = the same without Z; air dodge = a new digital click only | Fitted to every L-cancel and air dodge in the fixtures: with these rules each L-cancel success has its press 0–6 frames before landing and each miss 7+ (an analog press at 7 then a click at 5 still misses), and all ~100 air dodges start on a click frame while earlier analog presses start none |
| 2026-12-11 | 9.1 **the game's own verdicts where the replay has them** (L-cancel status, tech vs missed-tech state, the special landing), the input model only adds the timing; intent read only from inputs is marked `confident: false` | Keeps the checks from contradicting the game; an `unclear` miss is reported if the model ever disagrees. Coaches see which verdicts are inferences |
| 2026-12-11 | 9.4 **a habit is the same option 3 times in a row, or more than 60 % of the time once the situation came up 5 times; only earlier choices count** (`STREAK`, `SHARE`, `MIN_SAMPLES`) | The opponent can only have read what they already saw. Both rules, because a player can be predictable without streaks (4 of 5) and a streak can matter before 5 samples. First guesses for 9.2/R4 to tune |
| 2026-12-11 | 9.4 **`punished-habit` lives in 5.1's event registry (off by default), computed in `events::detect` after the other detectors** | It is an event on the timeline like the others and 9.2 reads events; computing it inside `detect` keeps one cache and one worker. Off by default because it repeats a punish already shown |
| 2026-12-11 | 9.5 **an opening is classified by the first rule that fits, in a fixed order** (trade, projectile, out of shield, whiff punish, approach, ran into, other), and **a whiff punish is judged at the start of the attacker's move**, not at the hit | One label per exchange, and the order puts what the attacker reacted to before how they moved. Judging at the hit misses the common case where the punish lands just after the lag ended (3 of 15 openings in the FD fixture) |
| 2026-12-11 | 9.5 **stage control is counted only on neutral frames** (both on the stage, neither hit, grabbed, down, teching, dead or on the ledge); "cornered" = in the outer third next to a ledge with the opponent between you and the centre | Time in a punish or on the ledge isn't a fight for the stage; thirds of the stage's half-width work on every legal stage without per-stage tuning |
| 2026-12-11 | 9.6 **DI is read from the replay's own knockback velocity** (peppi's post-frame `knockback_x/y`, v3.5+) and the stick on the last hitlag frame (`hitlag`, v3.8+); the launch without DI is solved from Melee's rule (up to 18° times the stick's part perpendicular to the base launch) | No per-move angle table is needed (9.3 has none yet): the estimate matches the moves' known angles within 2° on the fixtures (Falcon's down throw 65°, up-air 130°, dair 270°), and no-DI hits come out exactly at them |
| 2026-12-11 | R4 **frame data (9.3) is read from the user's own ISO at runtime** with `svr-render3d`'s existing readers (move scripts in `PlXx.dat`: hitbox, IASA and auto-cancel commands; animation length; landing lag from the common attributes), kept in memory or the user's cache, never committed; tests compare it with a small committed extract of libmelee's LGPL `framedata.csv` and slippi-js's landing lags, the ISO part only when `SVR_MELEE_ISO` is set | The only source with damage, angle, knockback and shield damage for every move (9.2, 9.6 need them); exactly the game the replays come from; no licence question. libmelee lacks damage, landing lag and auto-cancel, pfirsich's extractor has no licence, and the frame data sites' licences couldn't be checked |
| 2026-12-11 | 9.6 **"could have saved the stock" uses a knockback-only model** (decay 0.051 units/frame², no gravity, the stage's blast zones): plausible when the held launch ends past a blast zone and the best DI angle wouldn't | A real trajectory needs per-character gravity and fall speed (9.3). The model is conservative for upward kills (no gravity: it overestimates how far they go), so it flags only clear cases |
| 2026-12-11 | 8.1 **The AppImage is built in a `debian:12` container**, not on `ubuntu-22.04` | Ubuntu 22.04's libmpv is 0.34 (client API 1) and the `libmpv2` crate needs API 2, so a 22.04 build would need libmpv from source. Debian 12 (glibc 2.36, mpv 0.35) is the oldest base with a usable libmpv; the AppImage then runs on Debian 12, Ubuntu 23.04+, Fedora 37+ |
| 2026-12-11 | 8.1 **AppImage: libstdc++/libgcc_s, libdrm and libgbm come from the host; libjack and libxkbcommon(-x11) are bundled although linuxdeploy excludes or can't see them; ffmpeg sits in `usr/libexec` at the end of `PATH`; no `LD_LIBRARY_PATH`** | The host's GPU driver loads into the process and needs its own (newer) copies of the first group. libmpv links libjack (many desktops lack it; JACK is never used), and winit `dlopen`s xkbcommon-x11 (missing on minimal installs). A system ffmpeg should win (plan), and Dolphin/ffmpeg launched by the app must keep the host's libraries |
| 2026-12-11 | 8.1 **Windows: an Inno Setup installer that installs per user by default** (`PrivilegesRequired=lowest`, all users on request), with libmpv-2.dll and Gyan's ffmpeg essentials build next to the exe | No admin prompt for coaches on a school or work PC; ffmpeg next to the exe is where 6.2's lookup looks first; Inno Setup is on the GitHub runners |
| 2026-12-11 | 8.2 **Releases come from the `Package` workflow on a `v*` tag** that must equal Cargo.toml's version (a `-` suffix = pre-release of that version), after the packages passed their install tests; notes generated from merged PRs; `SHA256SUMS.txt` attached | One workflow builds, tests and publishes the same files; no separate release build that could differ. A PR touching packaging runs the job as a dry run (all but publishing) |
| 2026-12-11 | 8.2 **The first-run setup is one window, not a paged wizard**, shown until finished or closed (`Settings::setup_done`, so existing installs see it once): the replay folder list (reused from 1.1), Dolphin/ISO status (6.1, optional: warnings, not errors), the essential keys, then "Open the newest replay" | Everything needed fits on one screen; each part stays reachable from the top bar; started with `--replay`/`--session`/`--video`/`--smoke-test` it isn't shown (tests and dev screenshots) |
| 2026-12-11 | 3D **the game's camera is ported from the Melee decompilation** (`doldecomp/melee` `src/melee/cm/camera.c` and the fighter/stage code that feeds it): our own Rust written from it, with its tuning constants restated in our code; the per-stage and per-fighter values are read from the user's files at run time. Supersedes the "camera is our own" and the fitted-by-eye follow-camera rows. The rest of the 3D view keeps the no-decompilation rule | Owner's decision (2026-12-11): the camera should be exactly like the game's, and the decompilation may be used for camera behaviour. No decompilation code is copied, no game data is committed |
| 2026-12-13 | 3D **the Melee decompilation may be used for all of the 3D view's logic** (`doldecomp/melee`): which effects, tints, stage phases and attachments the game uses, and when. Our own Rust written from it, constants restated in our code; still no game data in the repo, values that live in the user's files are read from them at run time, and no decompilation code is copied. Supersedes the no-decompilation rule of the 6.6/6.7 rows above (incl. "effects matched by observation") and settles the "decompilation-informed" provenance questions (DOL offsets, starting parts, item articles, G&W offsets, Kirby hats) | Owner's decision (2026-12-13): matching the game by observation alone was too slow and inexact; the owner found the use legal in the EU |
| 2026-12-11 | Timeline event rows have three layouts (**By type** / **One row** / **By player**), chosen in the Events panel and saved per tab (`combined_events` + new `events_by_player`). By player puts each player's stock losses and every shown event they started (actor, else target) on that player's row, replacing the `stocks.pN` rows; events with no player go to an "Other events" row. Middle-drag pans the zoomed timeline; only the left button seeks or drags items | Owner's issues in `issues.txt`. Reusing the stock rows' ids/labels keeps the player colours; the two saved flags stay readable by older builds |
| 2026-12-13 | 3D **an accessory's metal meshes are in the third visibility table, a fighter's in the fourth**; an accessory that can't be read is left out instead of failing the fighter | A fighter's third table is about the metal model all fighters share. With the fourth table the grey metal headband was drawn over the green one. Modded costume files may have no accessory |
| 2026-12-14 | 3D **hit effects come from the attacker's script hitboxes against the victim's hurtboxes**, and **the special moves' effects from a table of the fighters' code** (`effects/moves.rs`: trigger state or script flag, joints, the states an effect lasts through) | The replay doesn't record which hitbox hit or what the fighters' code spawned; the scripts and the fighter files have the hitboxes and hurtboxes, and the code's triggers are all state changes or script flags the replay shows. A table keeps each move's facts in one place, checked against the decompilation |
| 2026-12-17 | 3D **the decompilation may be used for all of the 3D renderer**, drawing and timing included (how effects are drawn, blended and aged), not only its logic. Same limits: our own code, no decompilation code copied, no game data or generated tables in the repo | Owner's decision (2026-12-17): matching how things look by trial and error took too long |
| 2026-12-18 | HQ renders **have no music**: the render user folder turns on the playback Dolphin's own optional code `$Optional: Game Music OFF` (`GameSettings/GALE01.ini`, `[Gecko_Enabled]`, cheats on). The watch window keeps the music. Renders also run with **no speed limit and VSync off** | Owner's issues. The playback Dolphin ships the code for this; turning it on is one line in our own user folder, and the sound effects stay. VSync is the likeliest cap on the dump speed that R1 couldn't explain; both are unmeasured until someone runs a render with Dolphin |
| 2026-12-18 | The **HQ video's volume and mute** are app-wide settings (`video_volume`, `video_muted`, additive in `crates/core`), not per tab or per session | One machine's speakers; a session opened elsewhere shouldn't change them |
| 2026-12-22 | 3D **the game's own HUD is drawn from the disc** (`svr_render3d::hud`: percents, stocks, emblems, clock, Ready/GO!, name tags, lenses, edge arrows). The app's text HUD, with the frame number, stays for the 2D view and when the files can't be read | Owner's request: the textures come from the ISO anyway |
| 2026-12-22 | 3D **the game's dice are our own, seeded by frame and player**: what the game picks at random (spark kinds, dust directions, Battlefield's changes, the big screen) looks right but isn't the same pick as in the match; the same frame always looks the same | The replay records the random seed per frame, but the calls between two frames can't be replayed without running the game |
| 2026-12-22 | 3D **what the replay leaves out is worked out from the frames before**, in passes over the whole game when it loads (`wear::Cues`) or by looking back a bounded number of frames: charge levels, Kirby's ability, faces and hands, effects still running, hair and capes (90 frames back) | Any frame can be shown without playing up to it; seeking stays immediate |
| 2026-12-23 | 9.7 **a coach's review is keyed by the punish (its frame and the punished player's port), not by the verdict**, stores the class and subcategory that hold, and is kept in the tab's `reviews` in the session file even when that punish isn't found | The rules and thresholds will change; what the coach said about a punish must not. Older files have no `reviews` and load as before, so the schema version stays |
| 2026-12-23 | 9.7 **the analysis is not a set of 5.1 events** but has its own rows, section and service | A verdict can be corrected and has a class, evidence and a frame other than the hit's; events are facts and have none of these |
| 2026-12-23 | 9.8 **a report's games are the library's list as filtered** (player, dates, characters, …), not a picker of its own; games of two only, the newest 500 | The filters already pick by student and date. In doubles nobody can say whose mistake a punish was |
| 2026-12-23 | 9.8 **"usual" punish damage comes from the other games in the library of the same matchups** (the newest 200), never from the student's own | Compared with themselves everybody is average. With few such games the row is left out |
| 2026-12-23 | 9.8 **the export is one HTML file**, not a PDF writer or part of a session bundle (F.1 isn't built) | Opens anywhere, needs no dependency, and the browser prints it to PDF. It has no scripts to load and no paths of the coach's computer |
| 2026-12-23 | **6.5 is dropped; F.1 and F.5 become steps 10.1 and 10.2** (the owner) | Dolphin renders and the live 3D view already cover what 6.5 was for |
| 2026-12-23 | **9.2's accuracy is measured from reviews made in the app** (9.7), not from the R4 sheet (the owner); new step 9.9 | Much quicker for the coach, on games they know. The cost: they see the app's answer first, which may sway them a little |
| 2026-12-23 | **The first published version is the pre-release `v0.1.0-rc.1`** (the owner) | To be tried on Windows before a normal release |
| 2026-12-23 | 10.1 **a `.svrpack` is unpacked to a folder of its own in the app's data folder, named by the pack's hash**; the same pack again opens that copy | The person who got it can save their own changes and doesn't lose them by opening the file again. Next to the pack would litter (or fail in) a downloads folder |
| 2026-12-23 | 10.1 **nothing in a pack is believed**: only entries named exactly as we name them, limited sizes, and replay paths that aren't in the pack are cut to a file name | A pack comes from somebody else. On Windows even looking for `\\\\server\\share` sends the user's login there |
| 2026-12-23 | 10.1 new dependency **`zip`** (MIT), deflate only, in pure Rust | A format anybody can look into; every other method is switched off |
| 2026-12-23 | 10.2 **students are in a file of their own** (`students.json` in the data folder), not in the settings; a damaged one is put aside, never overwritten | Notes can't be made again. The settings are reset when they can't be read |
| 2026-12-23 | 10.2 **a student is a player filter** (their codes with a vertical bar between), so their games, sessions and report all come from the browser's own matching | One rule for whose game it is; two would disagree sooner or later |
| 2026-12-23 | One disc for every part of the app: `app::disc::path` (settings, then `SVR_MELEE_ISO`, then Slippi Launcher's) | The 3D view and the frame data ignored a disc that only Slippi Launcher knew, while the Dolphin window said it was found |
| 2026-12-23 | The top bar has the menus Session, Settings and Help, and beside them only what can be done with the replay shown | Ten buttons in a row said nothing to somebody new; settings are looked for under "Settings" |
| 2026-12-23 | A tab *wants* a view and shows the best one it can (`tab/views.rs`): 3D without a disc is 2D, until there is a disc | New tabs can start in 3D for everybody, and nothing has to be asked first |
| 2026-12-23 | Session format 2: a tab's view and a drawing's view can be `threeD` | Drawings over 3D were saved as 2D and pointed at the wrong place there. Older files open as before; `v0.1.0-rc.1` says that the file is from a newer version |
| 2026-12-23 | The user guide is markdown in `docs/guide/`, built into the app as it is and drawn by a small reader of our own (`app/help/md.rs`) | One text for GitHub and the app, which always fits the version and needs no network; no new dependency |

---

## 4. Architecture overview

One native process. The UI thread (egui) never blocks on I/O: slow work runs on background
service threads that talk to the UI through typed message enums over channels.

```
┌──────────────────────── Background services (threads) ─────────────────────────┐
│ settings store │ replay indexer (rayon pool + SQLite cache + notify watcher)    │
│ session files  │ Dolphin manager (locate, launch, comm file, frame dump, ffmpeg)│
│ take-over launcher │ analysis jobs (stats, event detection)                     │
└───────────────▲─────────────────────────────────────────────────────────────────┘
                │ typed messages (crates/core/src/msg.rs): Command → service, Event → UI
┌───────────────┴──────────────── UI thread (eframe/egui) ────────────────────────┐
│ Library view: directory list, replay table, details panel                      │
│ Viewer tabs: ┌───────────────────────────────────────────────┐                  │
│              │ PlaybackController (frame clock, single truth) │                  │
│              └──────┬──────────────┬───────────────┬──────────┘                  │
│        Source: 2D renderer | HQ video   Overlay (drawings)   Timeline           │
│                (egui painter) (libmpv → GL texture)          (scrubber, markers, │
│                                         Markers + actions     event tracks)      │
└──────────────────────────────────────────────────────────────────────────────────┘
crates/analysis (pure Rust, no UI): stats, event detection — unit-tested
```

### Proposed source layout

```
Cargo.toml              workspace
crates/
  core/                 pure, no UI, no I/O threads: types, constants, msg.rs (UI ⇄ service
                        messages), settings schema, session schema + migrations (serde)
  replay/               peppi wrapper + lenient fallback reader → ReplaySummary / frame arrays (0.4)
  analysis/             pure: stats (5.0), event detectors (5.1)
  indexer/              scanning, rayon parsing, rusqlite cache, notify watcher
  dolphin/              locate Dolphin + ISO, comm file, launch, frame dump, ffmpeg
  takeover/
  app/                  the eframe binary
    src/main.rs
    src/services/       spawns background services, routes messages
    src/app/            tab bar, layout, global keybinds
    src/library/        browser list + details
    src/viewer/
      playback/         PlaybackController (pure logic, unit-tested)
      sources/twod/     2D renderer
      sources/video/    libmpv render-API source (see R0b spike)
      overlay/          drawing layer + tools
      timeline/
      markers/
    src/session/        session state, undo/redo
docs/research/          research reports
test/fixtures/          sample .slp files
```

### Core data model (lives in `crates/core/`, finalised in 0.2 / 3.4 / 4.1)

```rust
pub type Frame = i32;                       // Slippi frame index, -123 = first frame

#[derive(Serialize, Deserialize)] pub struct ReplayRef { pub path: PathBuf, pub sha256: String, pub size: u64 }

pub struct Marker {
    pub id: Uuid, pub frame: Frame, pub label: String, pub color: Rgba, pub note: Option<String>,
    pub actions: Vec<MarkerAction>,         // run when playback reaches the frame
}
pub enum MarkerAction {
    Pause { auto_resume_after_ms: Option<u32> },
    ShowLayer { layer_id: Uuid },
    HideLayer { layer_id: Uuid },
    SetSpeed { speed: f32 },
}

pub struct AnnotationLayer {
    pub id: Uuid, pub name: String, pub source: LayerSource,   // Any | TwoD | Video: drawn over which view
    pub visibility: Visibility,             // Manual { visible } | Range { from, to } | Marker { marker_id, until: Resume | NextMarker | Frame(Frame) }
    pub shapes: Vec<Shape>,                 // coordinates normalised 0..1 to the viewport
}

pub struct ViewerTabState {
    pub id: Uuid, pub title: String, pub replay: ReplayRef,
    pub markers: Vec<Marker>, pub layers: Vec<AnnotationLayer>,
    pub view: ViewState,                    // frame, speed, source (TwoD | Video), enabled_event_types
}

pub struct SessionFile { pub schema_version: u32, pub name: String, pub tabs: Vec<ViewerTabState>, pub created_at: String, pub updated_at: String }
```

All of these derive `Serialize, Deserialize` (serde, `#[serde(tag = "kind")]` for enums).

---

## 5. Milestone 0 — Foundations

### 0.1 Project scaffold
- **Goal:** an empty app that starts on Linux and Windows, with tooling that every later step relies on.
- **Touches:** repo root (`Cargo.toml` workspace, `rust-toolchain.toml`, `.cargo/`), `crates/*/` skeletons, `crates/app/src/main.rs`, `.github/workflows/`
- **Do:**
  - [x] Cargo workspace with the crates from §4 (empty libs). `eframe` with the **glow** backend
        (libmpv's render API needs OpenGL), `libmpv2` in `app`.
  - [x] Show a test video through libmpv in the window, reusing the R0b spike's FBO → egui texture code,
        so the hardest integration is proven in CI-built code from day one.
  - [x] `rustfmt`, `clippy` (`-D warnings`), `cargo test`; `#![forbid(unsafe_code)]` in every crate
        except the libmpv glue module.
  - [x] GitHub Actions CI: fmt + clippy + test on `ubuntu-latest` (install `libmpv-dev`) and
        `windows-latest` (download a pinned libmpv dev build, e.g. shinchiro's `mpv-dev-x86_64`, for
        `mpv.lib` + `libmpv-2.dll`).
  - [x] Pick and add a LICENSE. Note: distributed libmpv/ffmpeg builds are usually GPL, and R2 may
        reuse GPL data, so GPL-3.0 is the likely choice.
- **Done when:** `cargo run -p app` opens a window showing "slippi-vod-review" and a test video on both OSes; CI is green.

### 0.2 Core types, UI ⇄ service message contract, settings store
- **Goal:** the contracts other lanes code against.
- **Touches:** `crates/core/`, `crates/app/src/services/`
- **Do:**
  - [x] `crates/core/src/types.rs` with the data model from §4 (it can grow later).
  - [x] `crates/core/src/msg.rs`: `Command` enums (UI → service) and `Event` enums (service → UI),
        one per service, sent over `crossbeam-channel`. Services wake the UI with `egui::Context::request_repaint`.
  - [x] Settings store (replay directories, Dolphin path, ISO path, keybind overrides, render cache
        dir, event thresholds) with serde defaults, validation, and atomic writes to the platform config
        dir (`directories` crate). Prefill replay dirs and ISO from Slippi Launcher's `Settings` file
        (`rootSlpPath`, `isoPath`) when present.
  - [x] Constants: `FPS = 60`, `FIRST_FRAME = -123`, `FIRST_PLAYABLE_FRAME = -39`, skip sizes.
- **Done when:** a dummy `settings` round trip (UI sends `Command::GetSettings`, receives `Event::Settings`)
  works; there are unit tests for settings defaults, validation and migration.

### 0.3 Test fixtures
- **Goal:** realistic replays for tests.
- **Touches:** `test/fixtures/`, `test/fixtures/README.md`
- **Do:**
  - [x] Collect about 6–10 `.slp` files covering: a normal stocked game, an LRAS quit, a timeout,
        doubles (to make sure it doesn't crash, even if unsupported), an old replay version (< 3.0),
        a new replay version, and various stages and characters. **Ask the repo owner to supply
        them**; don't download random people's replays.
  - [x] README listing each file and what it's good for (e.g. "edgeguard at frame 5310").
  - [x] Keep the total size small (< 20 MB); large personal sets go in a gitignored `test/fixtures/local/`.
  - [x] Include at least one replay of each failure class from R0b (truncated / unfinished,
        corrupt bytes mid-file, unknown game-end method), so 0.4 has test cases.
- **Done when:** fixtures are committed and documented.

### 0.4 Replay reader (peppi + lenient fallback)
- **Goal:** every replay slippi-js can read, we can read too.
- **Touches:** `crates/replay/`
- **Why:** in R0b, peppi 2.1.2 fully parsed 25,211 of 25,941 real replays. The other 730 (2.8 %)
  failed: 461 truncated (unfinished recordings, ~2 min of gameplay each on average), ~240 with corrupt
  bytes mid-file, 23 that **panic** inside peppi, 5 with game-end methods 4/9 that peppi rejects.
  slippi-js read all 730 (up to the damage).
- **Do:**
  - [x] Wrap peppi: `read_summary(path)` (header-only, `skip_frames`) and `read_frames(path)` (full).
  - [x] Every call under `std::panic::catch_unwind`; a panic becomes an error, never a crash.
  - [x] Lenient mode: on EOF or an unknown event, stop and return the frames parsed so far, flagged
        `truncated: true`; accept unknown game-end methods as `Unknown(u8)`. ~~Implement as a small
        patch to peppi (MIT) via `[patch.crates-io]` to a fork, and offer it upstream.~~ Done without a
        fork: a pre-scan repairs the bytes before peppi sees them (see the decision log).
  - [x] Expose frame data as column arrays (peppi's arrow layout) for the 2D renderer and analysis.
  - [x] Regression test: on the fixtures, frame counts match slippi-js (`getFrames()`), including the broken ones.
- **Done when:** all fixtures parse, none panic, and the counts match slippi-js. Optional dev check:
  `docs/research/R0b-rust-native-test/peppi-check` over a real replay folder reports ≈ 0 unreadable files.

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
  for fast seeking in mpv; size per minute of gameplay; whether to bundle an ffmpeg binary or use the system one on Linux.
- **Recommendation:** an exact launch recipe per OS, which 6.1 and 6.2 implement.
- **Done on Linux** ([report](docs/research/R1-dolphin-playback.md)); Windows items stay open for 6.1/6.2 (no Windows machine):
  - [x] Paths and Launcher settings (Linux verified; `isoPath` can be missing).
  - [x] Comm file fields, `--cout` messages, rewrite while running (picked up in 0.05 s, ~1 s to reach frame 1000).
  - [x] Isolated config with `-u` (Ishiiruka-based playback Dolphin 3.7.0).
  - [x] Frame + audio dump settings, output, clean stop (SIGINT; `-b` doesn't exit at `endFrame`), speed (real time only).
  - [x] Sync: video frame k = `startFrame + 1 + k`, no drops inside a dump, last 3–4 frames missing; verification recipe.
  - [x] Re-encode command and size (~27 MB/min at CRF 23, 584×480).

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
- **Done** ([report](docs/research/R2-2d-renderer-assets.md)):
  - [x] Survey with licences (Slippi Lab, slippi-viewer, melee-3d-viewer, HSDLib, unlicensed ones to avoid).
  - [x] Options 1–3 assessed; option 4 found and measured: melee-3d-viewer rendering the owner's ISO headless.
  - [x] Stage geometry: already measured and shipped in 2.2.
  - [x] Recommendation: v1 shapes stay; F.3 = Slippi Lab outlines downloaded at first use; new step 6.5.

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
- **Done** (2026-12-08, [report](docs/research/R3-takeover.md)): exists (rwing / Melee Improover via the MIT crate
  `tm_replay`, which works on our 1v1 fixtures); stage A = export a TM-CE Lab savestate with it (owner to accept its
  embedded game-derived data); stage B looks doable with a Gecko code in our own playback user folder plus
  `shouldResync: false`, to be proven by a spike. The owner's own workflow (item 2) is still an open question.

---

## 7. Milestone 1 — Replay library (requirement 1)

### 1.1 Replay directories settings UI
- **Touches:** `crates/app/src/library/settings/`, settings messages
- **Do:**
  - [x] Add/remove directories (native folder picker via `rfd`), a "recursive" toggle per directory, and
        a sensible default suggestion (the Slippi default `~/Slippi` / `Documents\Slippi`).
  - [x] Show each directory's file count and an error state if it's missing.
- **Done when:** directories persist across restarts and changes trigger a re-index (1.2).

### 1.2 Replay indexer
- **Touches:** `crates/indexer/`, `crates/core/src/types.rs` (`ReplaySummary`)
- **Do:**
  - [x] Scan the configured directories for `*.slp`; parse header-only with `crates/replay` on a `rayon` pool so the UI never blocks (R0b: ~26k replays in under 1 s warm).
  - [x] `ReplaySummary`: path, size, mtime, date played, stage, duration, players (port,
        character, color, display name, connect code, tag), **winner**, **stock difference**,
        end method (KO/time/LRAS + who quit), replay version, ranked/unranked/direct if available.
        Winner: use `gameEnd` placements when present; otherwise the LRAS initiator loses; otherwise
        compare last-frame stocks and percent.
  - [x] Cache in SQLite (`rusqlite` with the `bundled` feature) keyed by path + size + mtime;
        only re-parse changed files. ~~Store the slp content hash for session references.~~ Moved to
        4.1: hashing needs the whole file (68 GB for the owner's library), so it's computed when a
        session first references a replay.
  - [x] Watch directories (`notify`) for new or removed files; push `Event`s to the UI.
  - [x] Truncated files show up as playable but flagged "incomplete"; truly unreadable files as "unreadable", never as crashes.
- **Done when:** first-time indexing of 25,000 replays doesn't freeze the UI and progress is
  shown; a second launch loads in under 2 s from cache; unit tests run on the fixtures.

### 1.3 Replay browser list
- **Touches:** `crates/app/src/library/`
- **Do:**
  - [x] Virtualised table (`egui_extras::TableBuilder`, only visible rows are laid out): date, stage, P1 (character icon, name/code) vs P2,
        result (winner highlighted), stock difference (e.g. "+2"), duration, directory.
        _Character icons wait for R2 (assets); the list shows a port-coloured dot and the character's short name._
  - [x] Sort by any column; filter by player name/code, character, stage, and date range; free-text search.
  - [x] "Pinned players": quick filter for a student's connect code.
  - [x] Double-click or Enter opens the replay in a new viewer tab (2.6); single click selects and shows details (1.4).
        _The browser emits `BrowserAction::Open(path)`; until 2.3/2.6 the app only shows a status message. The status bar
        shows a one-line summary of the selected replay until 1.4._
- **Done when:** browsing and filtering 25,000 replays stays smooth.

### 1.4 Replay details panel
- **Touches:** `crates/app/src/library/details/`
- **Do:**
  - [x] Computed on demand on a background thread with `crates/analysis` stats (5.0), cached.
  - [x] Per player: kills, damage done, openings per kill, damage per opening, neutral wins,
        counter-hits, trades, inputs per minute, L-cancel %, techs/missed techs, grabs,
        ledge-grabs, wavedashes and dashdances (action counts from 5.0).
        _"Trades" is slippi-js's beneficial-trade ratio. Only inputs per minute for games that aren't 1v1:
        slippi-js computes the rest for 1v1 only._
  - [x] Stock timeline: when each stock was lost, with the killing move (links into the viewer at that frame).
        _The link opens 2 s before the killing hit, so the lead-up shows._
  - [ ] Event summary from 5.1 once it exists (counts of edgeguards, long punishes, …).
        _Not done: 5.1 didn't exist then (soft dependency). It does now (`svr_analysis::events`); see 5.1's notes._
- **Done when:** clicking a replay shows stats within ~1 s and every number matches slippi-js output on the fixtures (5.0 provides the reference files).

---

## 8. Milestone 2 — Viewer core (requirement 2)

### 2.1 Playback controller
- **Touches:** `crates/app/src/viewer/playback/` (pure logic, no egui types in the core)
- **Do:**
  - [x] A single source of truth per tab: `frame`, `playing`, `speed`, `firstFrame`, `lastFrame`.
  - [x] Clock driven by the UI frame (`Instant` deltas) accumulating real time × speed → integer frame
        steps (no float frames are exposed). Call `request_repaint()` while playing.
  - [x] Time is injected (a `Clock` trait) so tests can drive it deterministically; marker auto-resume (3.4) uses the same clock.
  - [x] Commands: `play`, `pause`, `toggle`, `seek(frame)`, `step(±n)`, `skipSeconds(±s)`,
        `setSpeed(x)` (presets 0.1, 0.25, 0.5, 0.75, 1, 1.5, 2).
  - [x] Emits `frameChanged`, plus `crossedFrames(from, to)` so marker actions (3.4) can fire even
        when playback skips past a frame at high speed. Seeking does **not** fire marker actions.
  - [x] A source adapter trait: `render_frame(frame)`, `on_seek(frame)`, `is_ready(frame)`. The
        clock waits (buffering state) when a source isn't ready, which the video source needs.
- **Done when:** unit tests cover speed math, clamping at both ends, step/skip, and crossed-frame reporting.

### 2.2 2D renderer v1
- **Touches:** `crates/app/src/viewer/sources/twod/`
- **Do:**
  - [x] egui `Painter` (meshes for anything heavy). Draw the stage geometry, both players (ECB
        diamond or the approach R2 recommends, colored by port/costume), facing direction, shield
        bubble, invincibility/intangibility tint, and projectiles/items if cheap.
        _Replays carry no ECB, so players are port-coloured ellipses sized per character (R2 hadn't run);
        items are dots in the owner's colour._
  - [x] HUD: percent, stocks, current action-state name (toggle), frame counter.
  - [x] Fixed camera that frames the whole stage, plus an optional "follow" camera.
  - [x] Implements the source adapter from 2.1. Frame data is loaded once per replay on a
        background thread (`crates/replay::read_frames`, column arrays).
- **Done when:** every fixture plays at 60 fps at 1×, and seeking anywhere is instant.

### 2.3 Viewer tab shell + transport controls
- **Touches:** `crates/app/src/viewer/` (layout, controls)
- **Do:**
  - [x] Layout: a large viewport (source + overlay stacked), transport bar, timeline (2.5) below,
        and a collapsible side panel (markers, layers, events).
        _A plain seek slider holds the timeline's place; the side panel also has replay info and the 2D display options._
  - [x] Buttons: ⏮ −10 s, ◀ −1 frame, ▶/⏸, ▶ +1 frame, ⏭ +10 s, speed dropdown, frame/time display
        (`m:ss.ff` and the raw frame), fullscreen viewport.
- **Done when:** a fixture replay opens from the library and every control works with the mouse.

### 2.4 Keybinding system
- **Touches:** `crates/app/src/app/keybinds/`, settings
- **Do:**
  - [x] A central command registry (`viewer.togglePlay`, `draw.toggleMode`, …), so keys,
        buttons and menus all call the same commands.
  - [x] Context-aware: draw-mode keys only apply in draw mode; nothing fires while a text field has focus.
  - [x] A rebinding UI in settings, plus a cheat sheet overlay on `?`.
        _The "Shortcuts" button in the top bar opens it (there is no general settings window yet)._
  - [x] **Defaults:**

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
| `B` | Bind new drawings to the marker paused on (3.4) |
| `E` / `Shift+E` | Jump to next / previous enabled event |
| `V` | Switch source 2D ⇄ HQ video |
| `T` | Take over… (opens the port picker) |
| `F` | Fullscreen viewport |
| `P` | Presentation mode |
| `Ctrl+S` | Save session |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` / `Ctrl+W` | Next tab / previous tab / close tab |
| `Esc` | Leave draw mode / presentation mode |

- **Done when:** every default works, rebinding persists, and conflicts are detected and shown.
  _Keys for features that don't exist yet (drawing, markers, events, source switch, take-over, presentation,
  save) are registered, listed and rebindable but do nothing until their step lands (see the 2.4 notes)._

### 2.5 Timeline
- **Touches:** `crates/app/src/viewer/timeline/`
- **Do:**
  - [x] Scrubber with a playhead; click or drag to seek; zoom (Ctrl+scroll) and pan.
        _Also − / + / Fit buttons, an overview strip to drag the visible part, and the view follows the playhead._
  - [x] A **track framework**: a list of horizontal tracks, each rendering items `{frame | range,
        color, label, tooltip}`. The markers track (3.3) and event tracks (5.2) plug into this.
  - [x] Stock-loss ticks per player always shown (cheap, from replay data).
  - [x] Hover shows the frame and time.
- **Done when:** the scrubber is smooth on an 8-minute replay at full zoom out, and tracks can be added from outside the widget.

### 2.6 Multiple viewer tabs
- **Touches:** `crates/app/src/app/` (tab bar, `egui_dock` or a custom bar), `crates/app/src/session/` (tab state store)
- **Do:**
  - [x] Tab bar: Library tab (fixed) + N viewer tabs; each tab keeps its own playback controller and annotation state.
        _A custom bar: close cross, middle-click, right-click menu (rename, duplicate, move left/right, close, close others);
        tabs shrink to share the width, then the bar scrolls._
  - [x] Only the active tab renders; background tabs pause.
  - [x] Tab title = "P1 char vs P2 char – stage", renamable.
        _Double-click to rename; an empty name goes back to the automatic one._
- **Done when:** 5 tabs open at once, and switching keeps each tab's frame, markers and drawings.

### 2.7 Drag and drop to open
- **Touches:** `crates/app/src/app/` (a small `drop` module: sort the dropped paths, the overlay), `crates/app/src/main.rs`
  (hook it into the frame, next to the keyboard commands)
- **Do:**
  - [x] Dropping one or more `.slp` files anywhere on the window opens each in a viewer tab, through the same path as
        the library's Open (`OpenTabs::open`: a replay that is already open shows its tab instead of a second one);
        the last one dropped is the tab shown. Works whichever tab is active (the library or a viewer).
  - [x] Dropping a session file (`.svrsession`) opens it like "Open session…" (the same unsaved-changes question
        first). A session dropped together with replays: open the session, then the replays as new tabs.
  - [x] Dropping a folder offers "Add as a replay folder" (1.1's list) instead of opening every replay inside it.
  - [x] While files are dragged over the window, a dimmed overlay says what a drop will do ("Drop to open 3 replays",
        "Drop to open the session"). Where the platform doesn't name the files until the drop (some Wayland
        compositors), it just says "Drop replays or a session to open them".
  - [x] Anything else that was dropped (other file types, files that no longer exist) is named in one message, not
        ignored silently. An unreadable `.slp` opens a tab with the usual error, like any other broken replay.
- **Notes:** egui gives the files in `RawInput::hovered_files` / `dropped_files` (paths from winit on Windows, X11
  and Wayland); match extensions without regard to case (`.SLP` on Windows). Nothing is read on the UI thread: tabs
  and sessions load through their services as they already do.
- **Done when:** dragging replays from the file manager (Linux) and from Explorer (Windows) opens them, a session
  file opens the session, and a test feeds `dropped_files` to the app's input handling (replays, a session, a folder
  and an unknown file).

---

## 9. Milestone 3 — Annotation (requirement 2, continued)

### 3.1 Drawing layer
- **Touches:** `crates/app/src/viewer/overlay/`
- **Do:**
  - [x] An egui layer painted over the source viewport. Coordinates are stored normalised
        (0..1) to the viewport's aspect-ratio box, so resizing the window doesn't move drawings.
  - [x] Tools: pen (smoothed), arrow, line, rectangle, ellipse, text, eraser (stroke-level).
        Color palette with port colors, and stroke width.
  - [x] Undo/redo per tab.
  - [x] Draw mode is a clear visual state (cursor + border), and pointer events only go to the overlay while it's on.
- **Done when:** drawing with a mouse or pen tablet (as a pointer; pressure is optional) is lag-free, and drawings survive window resizes.

### 3.2 Annotation layers + show/hide
- **Touches:** `crates/app/src/viewer/overlay/layers/`, side panel
- **Do:**
  - [x] Every drawing belongs to a layer; a new layer is created automatically when you start
        drawing on a frame with no active layer ("Drawing @ 1:23.14").
  - [x] Layer panel: rename, reorder, delete, visibility toggle, the `source` tag (drawn on 2D or
        video, see §4), and its visibility rule (manual / frame range / bound to marker).
  - [x] `H` hides all layers globally, overriding the rules, without changing them.
- **Done when:** layers can be toggled individually and globally, and each visibility rule type works.

### 3.3 Markers
- **Touches:** `crates/app/src/viewer/markers/`, timeline track
- **Do:**
  - [x] `M` adds a marker at the current frame; click a marker on the timeline to jump to it;
        drag it to move; double-click to edit the label, color and note.
        _A second `M` on a frame that has a marker adds nothing. Dragging also seeks, so the view
        shows the frame the marker is dropped on._
  - [x] Markers list in the side panel (sorted by frame), with jump/delete.
        _Plus an Edit button; the editor is a small window (label, colour, note, jump, delete)._
- **Done when:** markers render on the timeline track and `N`/`Shift+N` navigation works.

### 3.4 Marker actions & bindings
- **Touches:** `crates/app/src/viewer/markers/actions/`, `crates/core/src/types.rs`
- **Do:**
  - [x] Marker editor: add actions — **pause** (optionally auto-resume after N s), **show layer X**,
        **hide layer X**, **set speed**.
  - [x] A "bind drawing to marker" shortcut: while paused on a marker, newly drawn layers are
        bound to it with `until: 'resume'` (shown when playback reaches the marker, hidden on resume).
        This is the main coaching flow: *pause here → show the arrows → resume*.
        _`B` (or the side panel's "Bind drawings to markers") turns binding on for the tab; the marker gets a pause action
        with its first bound drawing, if it has none._
  - [x] Actions fire from `crossedFrames` during playback (2.1), never from seeks or scrubbing.
        A per-tab "markers armed" toggle turns them off entirely while preparing.
        _"Run marker actions" in the side panel._
  - [x] Re-running playback across a marker fires its actions again.
- **Done when:** a prepared sequence (marker A: pause + show arrows; resume hides them; marker B:
  slow to 0.25×) plays back correctly at 1× and 2×; actions are unit-tested against the controller.

### 3.5 Presentation mode
- **Touches:** `crates/app/src/viewer/` (mode flag)
- **Do:**
  - [x] Hides editing chrome (side panel, layer handles); a bigger viewport; markers armed.
        _`P` or the transport bar's screen button. The side panel, the app's title and tab bars and its windows are
        hidden, and the timeline keeps only the markers' row. Entering leaves draw mode (`D` still works) and turns
        "Run marker actions" on; leaving restores it. `Esc` leaves (after draw mode, before fullscreen)._
  - [x] `Space` on a pause-marker continues to the next marker; markers optionally show their note as a caption.
        _Space just plays on, up to the next marker that pauses. `←` / `→` (and `N` / `Shift+N`) go to the
        previous / next marker as if playback had reached it; `←` before the first one goes to the start. The caption
        (the note of the marker paused on, top of the view) is on by default ("Notes as captions when presenting")._
- **Done when:** a prepared tab can be walked through with only `Space` and `←`/`→`.

---

## 10. Milestones 4–8

### 4.1 Session file format + save/load/autosave (requirement 3)
- **Touches:** `crates/core/src/session/` (schema, migrations, I/O), `crates/app/src/session/`
- **Do:**
  - [x] `SessionFile` (see §4) via serde; `schema_version` plus migrations on `serde_json::Value` from day one.
  - [x] Compute a replay's SHA-256 for `ReplayRef` when a session first references it (moved here from 1.2),
        on a background thread; cache it (e.g. a `sha256` column in the indexer's cache, keyed by path + size + mtime).
  - [x] Extension `.svrsession` (JSON); Save / Save As / Open; recent sessions list on the Library tab.
  - [x] A session holds 1..N tabs; "save just this tab as a session" is also possible.
  - [x] Autosave to an app-data recovery file every 30 s and on close; offer recovery after a crash.
  - [x] Dirty-state indicator in the tab bar; prompt on close with unsaved changes.
- **Done when:** save → restart → open restores every tab exactly (frame, speed, source, markers,
  layers, event toggles); schema round-trip tests pass.

### 4.2 Missing-replay relinking + portability hooks
- **Touches:** `crates/core/src/session/`, `crates/app/src/session/`
- **Do:**
  - [x] When opening a session, check each `ReplayRef`: path exists and hash matches → OK; otherwise
        search the indexed library by hash and relink automatically; otherwise ask the user to locate it.
  - [x] Store paths relative to the session file when the replay is next to or under it.
  - [x] Keep the hooks for F.1 (bundling replays into a session archive) in mind; no UI needed yet.
- **Done when:** moving a replay to another indexed directory doesn't break a session.

### 5.0 Stats library (port of slippi-js stats)
- **Goal:** the numbers slippi-js `getStats()` gives, in Rust, so 1.4 and 5.1 have them.
- **Touches:** `crates/analysis/src/stats/`, `tools/slippi-js-reference/` (dev-only Node script)
- **Do:**
  - [x] Port slippi-js's stats computers: stocks, conversions (openings, `openingType`), combos,
        actions (wavedash, dashdance, L-cancel, techs, ledge grabs, grabs …), inputs, overall.
        Keep slippi-js's names and thresholds so results are comparable. slippi-js is **LGPL-3.0-or-later**: the
        port is a derivative work, so keep its notice in the file headers (fine under the GPL-3.0 planned in 0.1).
  - [x] `tools/slippi-js-reference/`: a dev-only Node script that writes slippi-js stats for each
        fixture to JSON; the Rust tests compare against those files (Node isn't needed to build or run the app).
- **Done when:** every stat matches slippi-js on every fixture (document any deliberate difference).

### 5.1 Game event detection library (requirement 5)
- **Touches:** `crates/analysis/src/events/` (pure, no UI), `crates/core/src/types.rs` (`GameEvent`)
- **Do:**
  - [x] `GameEvent { type, frameStart, frameEnd?, actorPort, targetPort, label, data }`.
        _`svr_core::types::GameEvent`; JSON keys are snake_case like the session file (`type`, `frame_start`, …)._
  - [x] Detectors (each a separate module with tunable thresholds in settings):
        _Modules group detectors that share a scan (`edge.rs`: edgeguard + recovery). New thresholds:
        `tech_chase_frames` (60), `shield_pressure_min_hits` (3); the rest are constants, see the notes._
    - `stockTaken`: frame of death, killer, killing move (from the last conversion).
    - `punish` / `longPunish`: conversions from 5.0; "long" = ≥ N moves or ≥ X % (defaults 4 hits / 40 %).
    - `edgeguard`: target is offstage (beyond ledge x, or below the stage) with no double jump or in
      a recovery move, and the actor hits them or they die without touching the stage; result
      `success | fail`.
    - `neutralWin` / `counterHit` / `trade` (`openingType` from 5.0).
    - `techChase` (a tech or missed tech followed by a punish within N frames), `missedTech`.
    - `ledgeOption` (the getup option chosen from ledge: roll, getup attack, jump, drop, …).
    - `shieldPressure` (a sequence of hits on shield), `shieldBreak`.
    - `recovery` (back onstage after being offstage), `selfDestruct`.
  - [x] Event type registry with display name, default color, and default enabled state.
  - [x] Runs on a background thread; results are cached by replay hash.
        _`svr_analysis::events::Worker` (in memory, 32 replays); nothing in the app calls it yet (5.2)._
- **Done when:** every detector has unit tests on fixtures with hand-verified frames
  (document them in `test/fixtures/README.md`).
  _Done for every detector whose situation is in a fixture. The fixtures have no tech chase, shield
  pressure or trade: those have hand-built-game tests and were checked by hand on the owner's library
  (not committed). See the implementer notes._

### 5.2 Event tracks + toggles
- **Touches:** `crates/app/src/viewer/timeline/tracks/events/`, side panel "Events" section
  _(Built as `crates/app/src/viewer/events/`, next to `viewer/markers/`, since it holds the side-panel section too.)_
- **Do:**
  - [x] One timeline track per enabled event type (or one combined track with per-type colors, user choice).
  - [x] Checkbox per event type (with counts); the defaults come from settings; per-tab state is saved in the session.
        _"Save as default" stores the shown types in the settings (`default_event_types`)._
  - [x] Hover tooltip: "Fox edgeguards Marth — success, 2 hits, 38 %"; click seeks to `frameStart − lead-in` (default 1 s).
- **Done when:** toggling types updates the timeline instantly; state persists in sessions.

### 5.3 Event navigation + "event → marker"
- **Touches:** events side panel, markers
- **Do:**
  - [x] `E` / `Shift+E` jump between enabled events.
        _Like a timeline click, they land a lead-in (`event_lead_in_frames`) before the event._
  - [x] An events list in the side panel (filterable); right-click → "create marker here"
        (pre-filled label, optional pause action).
  - [x] "Create markers for all X" bulk action (e.g. every stock taken).
        _Two ways: right-click a type's checkbox, or "Create markers for these N" under the (filtered) list._
- **Done when:** a session can be prepared almost entirely from detected events.

### 6.1 Dolphin + ISO locator and isolated config
- **Touches:** `crates/dolphin/`
- **Do (following R1's recipe):**
  - [x] Auto-detect Slippi playback Dolphin and the ISO path from Slippi Launcher's install (its `Settings` file has `isoPath`)
        (Linux + Windows), with manual override in settings and validation (file exists, ISO hash is NTSC 1.02).
        _R1: `isoPath` can be missing from the Launcher's `Settings` (the owner's file had only `accounts`): ask then._
  - [x] An app-owned Dolphin user directory (copied/initialised from defaults) so rendering and
        take-over settings never change the user's own Dolphin config.
  - [x] `launch_playback(replay, start_frame, end_frame, mode)` writing the comm file.
- **Done when:** "Open in Dolphin at this frame" works from the viewer on both OSes.

### 6.2 HQ render jobs
- **Touches:** `crates/dolphin/src/render/`, a render queue UI
- **Do:**
  - [x] A render queue (one job at a time): frame dump through playback Dolphin → ffmpeg re-encode
        to H.264 MP4 (short GOP) with audio, into a cache dir keyed by replay hash.
        _R1: dumps run in **real time**; stop Dolphin with SIGINT at the end frame (it doesn't exit by itself);
        request `startFrame − 1 … endFrame + 8` and trim, since video frame k = `startFrame + 1 + k` and the last 3–4 frames are never dumped._
  - [x] Progress (current frame / total), cancel, retry, and a disk usage view with "clear cache".
  - [x] Store a sidecar JSON `{ startFrame, frameCount, fps, verified }` from R1's sync check.
  - [x] "Render HQ" button per tab, plus "render all tabs in session".
- **Done when:** a 3-minute replay renders unattended on both OSes and the sync check passes.

### 6.3 Video playback source with frame sync
- **Touches:** `crates/app/src/viewer/sources/video/`
- **Do (build on the R0b spike, `docs/research/R0b-rust-native-test/spike/`):**
  - [x] libmpv (`vo=libmpv`, `hwdec=auto-safe`, `hr-seek=yes`, `keep-open=yes`) rendering through the
        render API into an FBO; implements the adapter from 2.1. *(Changed: the FBO is copied into the view with
        a framebuffer blit in a paint callback instead of being registered with egui as a texture, so a viewer
        tab can make its player without eframe's `Frame`; see the decision log.)*
  - [x] Seek with `seek <(frame − startFrame)/60 + ε> absolute+exact`. **Step back with an exact seek
        to N−1, not `frame-back-step`** (it stalled in R0b); step forward with `frame-step` or an exact seek.
        *(Every step, both ways, is an exact seek.)*
  - [x] Confirm the shown frame from mpv (`estimated-frame-number` / `time-pos` after the render
        update); ignore redraws of the previous frame (R0b harness bug). `speed` = playback speed; the clock waits while seeking.
        *(A render made while mpv seeks is never trusted; a seek with no picture after it is sent again.)*
  - [x] During playback the controller follows mpv's presented frames (mpv is the master clock); when paused, the controller is the master.
        *(It follows `time-pos`, which leads the picture by 1–3 frames while playing; see the notes.)*
  - [x] Frame stepping is exact (verified by burning a debug frame number into a test render, as in R0b).
- **Done when:** markers fire on the exact same frame in 2D and video modes; ±1 frame steps never skip or repeat.

### 6.4 Source switching
- **Touches:** viewer source selection
- **Do:**
  - [x] `V` toggles 2D ⇄ video at the same frame. Video is only offered when a render exists;
        otherwise show "Render HQ" with progress. *(Renders from earlier runs are found through a cache
        lookup; `V` without a render shows a note over the view.)*
  - [x] Layers whose `source` tag doesn't match the current source are dimmed or hidden (camera
        framing differs between 2D and video), with a warning icon on the layer. *(Hidden, as 3.2's rule
        already did; the row gets an orange "video" / "2D" tag instead of an icon glyph, which the default
        fonts may lack.)*
- **Done when:** switching mid-review keeps frame, playback state and markers.

### 6.5 HQ 3D render backend (dropped)
- _Dropped by the owner on 2026-12-23: Dolphin renders (6.2) cover HQ video and the 3D view (6.6, 6.7) covers live viewing. Kept for the record._
- **Touches:** `crates/dolphin/src/render/` (a second backend for 6.2's queue), ISO extraction helper
- **Do (following [R2](docs/research/R2-2d-renderer-assets.md) option 4):**
  - [ ] Extract the ISO's files (GameCube FST + `main.dol`) once into the app data dir; validate NTSC 1.02.
  - [ ] Obtain melee-3d-viewer's build at a pinned commit **without `public/gx/`** (how it reaches the user is the
        owner's call; not in this repo), serve it plus the replay on `127.0.0.1`.
  - [ ] Find a system Chromium/Chrome/Edge, launch it headless with hardware GL flags, drive it over CDP.
  - [ ] Per frame: seek, wait for the player's `frame` message, read pixels in the page, stream to ffmpeg; same
        sidecar JSON as 6.2 (`verified: true` when every frame was captured once).
  - [ ] Clear message when no browser or no GPU (software GL is ~100× slower).
- **Done when:** a 3-minute replay renders to a silent MP4 unattended on both OSes and plays frame-exact in 6.3.

### 6.6 Live 3D view (Rust port of melee-3d-viewer's renderer)
- **Touches:** `crates/render3d/` (new: `svr-render3d` + `svr-render3d-gl`), later a minimal viewer source hookup in `crates/app/src/viewer/sources/`
- **Do (port from melee-3d-viewer at `d58321c`, MIT; HSDLib, MIT; never the decomp; see the decision log):**
  - [x] ISO reader: disc header + FST, validate NTSC 1.02 (`GALE01` rev 2), list/extract files or read them straight from the ISO.
  - [x] HSD archive (`.dat`) reader: header, relocations, root/reference nodes; JObj/DObj/MObj/TObj/PObj; GX display lists → triangles.
  - [x] Static stage render in bind pose with glow inside an `egui::PaintCallback` (dev example), stage camera.
  - [x] Textures: I4, I8, IA4, IA8, RGB565, RGB5A3, RGBA8, CMPR, C4/C8/C14X2 with palettes.
  - [x] Fighter model in bind pose (envelope / single-bind skinning at rest).
  - [x] Joint animation (figatree tracks) posed by action state + frame from a replay read through `crates/replay`.
  - [x] Materials / TEV-like stage shader, lighting, fog, stage animation and events (FoD, Whispy, Pokémon Stadium
        transformations), HUD. Effects: blast-zone explosion only; the rest moved to 6.7.
  - [x] Items and projectiles from the replay's item frames, models from `ItCo.dat` / the fighters' article lists,
        animated by state where the article has animations (first version: see "6.6 items" in the notes).
  - [x] Fighter extras: replay costumes (and team costumes), shield bubbles, hit flash / invulnerability blinking /
        hitlag shake, respawn platform, Zelda ↔ Sheik switch, Game & Watch, HUD over the 3D view (see "6.6 fighter
        extras" in the notes; Kirby's copy hats not done).
  - [x] Viewer source "3D" in the app, driven by the playback controller (first version: see the notes; not yet
        checked on Windows, and the branch still needs `main` merged in).
- **Rules:** no game data (ISO, `.dat`, anything derived: meshes, textures, tables, screenshots) in the repo; tests needing game files
  read `SVR_MELEE_ISO` and skip when it is unset. Parsers never panic on malformed files (fuzz-style tests).
- **Done when:** a replay plays and scrubs in a live 3D view in the app, frame-exact with the playback controller, on Linux and Windows.
  Done on Linux; the Windows check and everything still missing or off is listed in 6.7.

### 6.7 3D view polish and missing pieces (follow-ups to 6.6)
- **Touches:** `crates/render3d/`, `crates/render3d/gl/`, `crates/app/src/viewer/sources/threed/`, `crates/replay/` (only for
  the replay-reading bug below).
- **Read first:** step 6.6, its decision-log rows and the "6.6 …" implementer notes at the bottom (each lists its own open items in
  more detail). Same rules as 6.6: no game data in the repo, never TM-CE source. The Melee decompilation (`doldecomp/melee`) may be used for all logic, and for how
  things are drawn and timed (owner's decisions of 2026-12-11, 2026-12-13 and 2026-12-17); write our own code from it and commit no game data or tables generated from it. Game behaviour must match the real game exactly; colours must be close to it. Check every change against the playback
  Dolphin showing the same replay frame (frame-dump the replay and compare; keep reference images local, never commit them).
- **Quick start for the next agent:**
  - Game files: set `SVR_MELEE_ISO` to an NTSC 1.02 Melee ISO (empty counts as unset; tests that need it skip without it). The app
    uses the ISO from its settings (the one "Open in Dolphin" uses), else `SVR_MELEE_ISO`.
  - Our view: `cargo run --release -p app -- --replay <file.slp> --frame <n> --3d` (add `--screenshot <out.ppm>` to write the
    window after the 3D scene has loaded, then exit). Dev examples: `cargo run -p svr-render3d-gl --example replay_view -- <slp>`,
    `stage_view` (`--stadium <type>[:<scale>]`), `effect_view`.
  - The real game: `tools/dolphin-ref/dolphin_ref.sh <replay.slp> <frame> <out.png>` (Linux/KDE; see its README.txt) renders the
    same replay frame in the Slippi playback Dolphin, headless. Compare the two side by side; never commit the images.
  - Headless runs on KDE: always `dbus-run-session -- kwin_wayland --virtual --xwayland --exit-with-session <script>`
    (a bare nested KWin once broke the desktop's Alt+Tab). Kill only the processes you started, by PID.
  - Code map: `crates/render3d/src/` (`iso` disc reader, `hsd/` `.dat` reader, `gx/` display lists and textures, `model`,
    `material`, `fighter` + `fighter/`, `costume`, `actions`/`motion`/`anim`/`animjoint`/`pose`, `thrown`, `still`, `status`,
    `item`, `stage`/`stage_scene`/`stadium`, `camera`, `effects/`), `crates/render3d/gl/` (renderer, `shader.rs`), the app side in
    `crates/app/src/viewer/sources/threed/` (`mod.rs`, `fighters.rs`, `items.rs`, `effects.rs`, `cleanup.rs`), replay data in
    `crates/replay/src/{items,stage_events}.rs`. Sources used are listed in `crates/render3d/THIRD_PARTY_NOTICES`.
  - The 6.6 work branches (`step/6.6-3d-*`) are all merged into `main` through `step/6.6-3d-port`; start new work from `main`.
- **Do (no owner decision needed; work them out by observation in Dolphin, the replay data, HSDLib or public facts):**
  - [x] Status tints: match the game. Some of ours are invented (e.g. Puff tinted pale blue in Rest and other intangible frames, where
        the game shows no tint). Add the white glow on both fighters during the match entry (`EntryStart`/`EntryEnd`).
        _Done (fitted to frame dumps): no tint for dodges, ledge, throws, Rest or hits; white in `EntryStart`/`EntryEnd`; a white pulse
        every 11 frames for the 120 invulnerable frames after a respawn. Still open: the smash-charge flash, element hit flashes
        (electric, fire; the replay doesn't record the element), the pulse pausing during hitlag._
        _Part 7: the fitted tints are replaced by the game's colour animations from `PlCo.dat` (`colanim.rs`): hit
        flashes by the attacker's hitbox element, the respawn pulse, dodges, the moves' own glows._
  - [x] Camera: during a KO ours zooms into the blast zone while the game stays wide on the stage; FoD's angle differs. The game's
        camera code isn't ported (melee-3d-viewer's `camera.ts` is excluded); fit the behaviour by observation. _(Owner, 2026-12-11:
        port it from the decompilation instead, exactly like the game; see the decision log.)_
        _Part 4: the game's match camera ported from the decompilation (`svr_render3d::gamecam`, run by
        `threed/follow.rs`): fighters' camera boxes, framing, turn, smoothing, the view kept inside the camera limits, KO
        and bounce screen shakes. Matches Dolphin to the pixel through FD's 3296 KO (every frame 3286–3320) and at the FD,
        DL, PS and FoD reference frames. Still open: character moves' shakes (Jigglypuff's Rollout bounce, Yoshi's down-B,
        Pikachu's down-B, Bowser), the stage's looping quake, items with a camera box (Poké Ball Pokémon)._
        _Part 5: the stage's looping quake (Pokémon Stadium while its fields change), the big screen's camera subject
        during a transformation announcement, hit quakes by hitstun (flying hits, hits while lying down, ground bounces,
        shield breaks), quakes ordered by strength as the game runs them. Still open: character moves' shakes._
  - [x] Stage backgrounds: FD's galaxy and grid backgrounds are dark in ours; Battlefield's background is a bright swirl where the game
        is dark. What decides FD's galaxy → grid switch (around frames 1900–2100 in some replays, not in others) is unknown.
        _Part 2: FD's galaxy shows (its joints are flagged hidden and shown by their animation's visibility tracks, which we
        dropped); each stage shows the background phase a match starts in (FD's galaxy, Battlefield's dark swirl) instead of
        every phase at once. Still open: Battlefield's swirl is too bright (its alpha is right, about 0.17, so overlapping
        layers add up: unexplained); the phase switches (FD's grid, Battlefield's warp, grid tunnel and sunset) need the
        stage's timing._ _Part 8: the stages run their own logic (`stage_play.rs`): FD's steps counted from "GO!", Battlefield's
        changes at random moments of our own (the game's dice aren't recorded)._
  - [x] FoD leaves; FoD's pond (the game uses a reflection; a flat colour would be invented); Pokémon Stadium's big screen (what it shows
        when is unknown; its layers and `OV*` images are in the file). _Part 5 (decompilation, `grpstadium.c`): the screen
        shows the coming type's picture for the 601 frames of a transformation announcement and is black otherwise (the
        game's other pictures are random and its text isn't drawn), one layer at a time: no more flicker._ Rock field (`GrPs4.dat`) is by elimination only: check it once a
        replay with a rock transformation is at hand. _Part 8: FoD's mirror, jets and splashes; the big screen shows the clock, the
        leader, close-ups and the match, with its text (`big_screen.rs`, `sis.rs`)._
  - [x] Particle effects: hit sparks, dust, landing/dash smoke, launch smoke, shield hit and shield break, the port-coloured KO column
        and star after the blast explosion. HSDLib (MIT) has a portable particle system (`ParticleSystem.cs`, `ParticleGenerator.cs`,
        `Particle.cs`, `ParticleEncoding.cs`). Which effect the game spawns when, where and turned how must come from observation, not
        from melee-3d-viewer's `fx/` (decompilation-derived). The blast dome is a bit brighter than the game's.
        _Part 3: HSDLib's particle system ported (`render3d/src/particles/`); action-script graphic effects; hit sparks on the
        frame the percent rises; dash dust, wavedash/aerial-landing dust and the landing spikes; Fox/Falco shine (start flash and
        hexagon) and the Firebird fire trail, keyed by animation name (`effects/states.rs`). Still open: element hit sparks (fire,
        electric), shield hits and breaks, launch smoke, the landing smoke ring, the KO column and star, the Firebird charge and
        the flame around the fighter, other characters' recoveries, Illusion/Phantasm afterimages._
        _Part 5 (decompilation): every effect id the scripts start goes through a port of the game's dispatch
        (`effects/dispatch.rs`): model or generator, placed at the script's point or on the joint following it, turned and
        sized as the game does; effect models start the particles their animations name (the landing's smoke ring shows);
        launch smoke timed as the game (`effects/launch.rs`). Still open: element hit effects (the fire and sparks of fire
        and electric hits: the replay doesn't record the element, the attacker's script hitboxes do), shield hits and
        breaks, the KO column and star, footstep dust (it depends on the floor's material), the floor's slope under turned
        effects (taken as flat), and the move effects the fighters' code starts (Firebird, shine, …) still matched by eye
        in `effects/states.rs`: port them from each fighter's special-move code._
        _Part 6 (decompilation): hits take their effect from the attacker's script hitbox that touches the victim's
        hurtboxes (`effects/hits.rs`: the element's sparks, fire, electricity, slash, ice and darkness; normal hits'
        spark sized by damage, the knockback burst and the rare streak as `ftColl` picks them); the special moves' own
        effects come from a port of the fighters' code (`effects/moves.rs`, replacing `states.rs`): Fox's and Falco's
        reflector, Firefox charge, flame along the path (and the fighter turned along it) and wall/floor flash, Illusion's
        dash; Captain Falcon's and Ganondorf's Punch fire (on and off by the script's flag), Kick fire and Raptor Boost;
        Mario's Tornado, Samus's Screw Attack, Link's Spin Attack, DK's Spinning Kong, Jigglypuff's Sing, Bowser's
        Whirling Fortress, Marth's and Roy's Counter and Shield Breaker, Zelda's Nayru's Love and Farore's Wind, Zelda's
        and Sheik's change. Effect meshes on joints drawn hidden now show when their visibility tracks show them (the
        Punch's fire was never drawn). Still open: the hit element's colour flash on the victim (`ftCo_800BFFD0`), the
        Illusion/Phantasm afterimages (item 0x38/0x39), the other fighters' move effects (Pikachu, Ness, Ice Climbers,
        Peach, Yoshi, Kirby's copies, Mewtwo, Luigi, Sheik's Vanish, DK's Hand Slap and Giant Punch), shield hits and
        breaks, effects whiter than the game's on bright backgrounds (the reflector, the Firefox flame: same additive
        blend as the game's own description; cause unknown), throws' hit effects._
        _Part 7 (decompilation): the fighters' colour animations run from `PlCo.dat` (`svr_render3d::colanim`: hit
        flashes by element and strength, the reflector's flicker, Firefox's yellow, invincibility, dodges, moves'
        glows); effect meshes without a PE of their own drawn as HSD's default, and effects whose length has tenths
        drawn over everything (`efLib_Create`); Illusion/Phantasm
        afterimages (items 0x38/0x39); the game's shield models, sized and tinted from `PlCo.dat`, shield hits,
        powershields and shield breaks; the KO blast in the player's colours with its star and sparkles; more
        fighters' move effects (Pikachu, Sheik's Vanish, Luigi, Ness, Donkey Kong's Headbutt, Giant Punch and Hand
        Slap, Mewtwo's Teleport, Peach's turnip pull, the Ice Climbers' Blizzard, Bowser Bomb, Din's Fire). Still
        open: Samus's charge shot and missile flashes (they sit where the projectile is made), Yoshi's egg shell
        pieces, Jigglypuff's Rollout dust and wall hit, Kirby's copy abilities, throws' hit effects, the strong
        hits' background flash (`lbBgFlash`), the bright flash on a hit's first frame (the game shows one, ours
        starts a frame later; the normal spark is particles only), our shield-break lightning weaker than the
        game's, the KO column flat red where the game's is red to white._
        _Part 8: all of these; see "6.7 part 8" in the notes for how, and for the few things still open._
  - [x] Items: ~~item 0x38 is unidentified~~ _(part 7: 0x38/0x39 are Fox's and Falco's Illusion afterimages, drawn
        now)_ (6 frames under the stage in `lras-fod-fox-puff-v3.19.0.slp` from frame 1092); ~~items are drawn
        after see-through shields (draw order)~~ _fixed: shields are drawn after the items now._
  - [x] Replay reading: `stadiumTransformations.slp` (slippi-js test replay, v3.17) fails with "failed to fill whole buffer"; a v0.1.0
        replay screenshots at frame -123 instead of the asked frame. _Fixed in `crates/replay`: the scan lost the open frame before
        v2.2; events shorter than their version says are retried zero-padded; stage events before v3.18 are kept (see the notes)._
  - [x] Not yet checked for lack of a replay on the dev machine: the charge shot's size per charge (misc byte 4 is the charge power),
        turnip faces and item material animations, Kirby's copy items (0x82–0x99), capes, Disable, Toad's spores, Pokémon and stage
        items, whether inhaled (`CaptureWaitKirby`) or barrelled (`BarrelWait`) fighters are hidden. _Part 8: done from the
        decompilation (`look.rs`, `props.rs`); Pokémon and stage items other than Shy Guys and Dream Land's fliers aren't used in
        the replays the app is for and stay undrawn or plain._
  - [ ] Windows: run the app with the 3D view on Windows (CI builds and tests it there; nobody has looked at the picture yet).
  - [x] Costume accessories: Jigglypuff's (flower, cap, headband, crown) are drawn (`svr_render3d::accessory`: a second joint tree in
        the costume's file, its root on the fighter's joint 6); Pichu's colours each show their own and Peach's second costume is
        Daisy's dress (`fighter::starting_parts` takes the costume). Rules from the decompilation; every colour checked against
        Dolphin. _Still open: the cloth physics (the headband's ends hang stiffly; in the game they swing)._ _Part 8: they swing (`sway.rs`)._
- **Kept for now, re-derive later by observation** (owner's decision 2026-12-09, see the decision log): DOL data offsets (`dol.ts`),
  a fighter's starting parts and the root-motion rule, item article indices and article drawing, Game & Watch's offsets, the Kirby
  hats groundwork. They came from melee-3d-viewer files that cite the decompilation.
  _(2026-12-17: the owner allows the decompilation for all of the renderer, so re-deriving isn't needed any more.)_
  - [x] Re-derive each from Dolphin observation (RAM reads at public addresses, frame dumps) or public facts, and replace it.
- **Needs the owner's decision first** (the only written source is melee-3d-viewer code that its own headers say came from the
  decompilation; options per item: re-derive by observation, accept that source, or leave it out):
  - [x] Sword trails (Marth, Roy, Link): `fx/swordtrail.ts`. _Owner: re-derive by observation and HSDLib. Done in part 3
        (`render3d/src/trail.rs`): the fighter's own `SBM_AfterImageDesc`, the ribbon built like HSDLib's `AfterImageRenderer`,
        on/off from the action script's sword-trail events; matched to Roy's Blazer in Dolphin._
  - [x] Jigglypuff/Kirby Rollout spin: `rollout.ts`. _Part 8, from the decompilation._
  - [x] The `0x04000000` second model root: `fighter.ts applyAnim`. _Part 8, from the decompilation._
  - [x] Items held in the hand (hold pose, attachment): `itemhold.ts`, `parts.ts`. Items are drawn at the replay's item position for now. _Part 8, from the decompilation._
  - [x] Puff's costume accessory (`PlyPurin<Col>Hat_TopN_joint`, e.g. the red flower): which joint it follows. Could be fitted by
        observation.
  - [x] Kirby's copy-ability hats. _Part 8, from the decompilation._
- **Done when:** each item above is matched against the game in Dolphin or listed with the owner's decision.

### 6.8 3D view: the game's sound
- **Touches:** `crates/render3d/` (new `sound/`), `crates/app/src/viewer/sources/threed/`, the viewer tab's sound controls, the audio
  output (new `crates/app/src/audio.rs`), `Cargo.toml`/CI/packaging for its library.
- **Do** (the owner, 2026-12-20: "is it hard to add sounds to the 3d player? that'd be nice too", 2026-12-22: "sure, add sound"):
  - [x] Read the sounds and their scripts from the user's disc and mix them as the game does.
  - [x] What a match sounds like, worked out from the replay: the moves' own sounds, hits, shields, voices, jumps, landings, KOs,
        items, the announcer.
  - [x] It follows the player: silent when paused, no burst of old sounds after a jump; the volume and mute already there for the
        HQ video work for it.
  - [x] Works without a sound device, on Linux and Windows.
- **Same rules as 6.7:** the decompilation may be used for the logic, no game data in the repo, never TM-CE's source.
- **Music is left out** for now (it would be off by default).
- **Done when:** a replay in the 3D view sounds like the same replay in Dolphin.

### 7.1 Take-over
- **Touches:** `crates/takeover/`
- **Do:** implement the approach R3 recommends as "simplest that works". Expected shape:
  - [x] Given `(replay, frame, port)`, prepare whatever state is needed (Dolphin savestate, TM CE
        Lab state, …) and launch the right Dolphin + ISO with as few manual steps as possible.
  - [x] Clear step-by-step instructions shown in-app for any steps that stay manual.
- **Done when:** the coach can go from "paused at a frame" to "controlling port X in that
  situation" in under ~30 s, on Linux and Windows.
- _Done with R3's stage B instead: see the decision log (2026-12-22) and the notes. The texts for the user come with
  `TakeOverEvent::Starting`; 7.2 shows them. What follows was the plan before that:_
- _R3: export a TM-CE Lab savestate (`.gci`) with the `tm_replay` crate (MIT) into the netplay Dolphin's
  `User/GC/USA/Card A` GCI folder, launch the user's TM-CE ISO, then Lab → Import is manual. Check the frame range
  and catch panics (it indexes out of bounds); show the frame really exported (it moves back to a "safe" frame,
  often ~1 s in combos); refuse doubles/special states with a message. **Don't ship the crate's game-derived
  blobs** (decision log, 2026-12-08): generate the function tables from the user's ISO, and find a way to get the
  match-init savestate on the user's machine first; check PR #23 for the owner's answer, which may allow them.
  Don't read or copy TM-CE's source (its README forbids it)._

### 7.2 Take-over UX
- **Touches:** viewer UI
- **Do:**
  - [x] `T` / the "Take over" button opens a picker: which port, start N frames earlier (lead-in, so the
        coach can get ready), and what the other player does (if R3's approach allows: keep replaying
        their inputs / stand still / second controller).
  - [x] Optionally save a marker "take-over point" with this config, so it's one keypress during the session.
- **Done when:** a take-over point prepared in a session can be launched with one key during a review.

### 7.3 Take-over stage B: patched playback Dolphin (optional)
- _R3: first a 1–2 day spike of a fork-free version: `shouldResync: false` in the comm file plus a Gecko code in
  our own playback user folder (`GameSettings/GALE01.ini`) that, from frame N, copies port X's real pad status
  over the inputs `RestoreGameFrame` wrote. Only if that fails, the fork below. If it works, consider making it the
  main take-over path (exact state, no menus, no ISO patch)._
- **Touches:** a separate fork repo (Dolphin and/or slippi-ssbm-asm) + `crates/takeover/`
- **Do:** only if R3 judged it feasible: a playback build where, from frame N, port X's inputs come
  from a real controller. Build it in CI for Linux and Windows; the app downloads or locates it.
- **Done when:** take-over happens in a single Dolphin launch with no manual steps.

### 7.4 Take-over: Dolphin over the view
- **Touches:** `crates/takeover/`, viewer UI, `TakeOver*` messages
- **Do** (the owner, 2026-12-22: "it'd be nice if the take over opened the dolphin window borderless over the main view"):
  - [x] Dolphin's game window without borders, exactly over the view, following it when our window moves or changes size;
        Dolphin's main window (menu, toolbar) out of sight.
  - [x] Where that can't be done (Windows without `unsafe`, Wayland), a normal window at the view's place.
  - [x] A way to end the take-over without a title bar.
- **Done when:** taking over on Linux/X11 looks as if the game ran in the view.

### 7.5 Take-over: an opponent that reacts
- **Touches:** `crates/takeover/`, viewer UI, `TakeOver*` messages, `TakeOverPoint`
- **Do** (the owner, 2026-12-22: "after getting hit (by the player's input) the opponent went into random di/recovery mode
  (configurable) like in unclepunch combo training"):
  - [x] A third choice for the other players besides "keeps replaying" and "is free": replays until the person taking over
        hits it, then reacts.
  - [x] Configurable: DI, tech, recovery, and what it does once it can act again.
  - [x] Another try can go another way (F1 must not give the same "random" DI each time).
- **Not from TM-CE's source** (its README forbids that for LLMs): the game's own CPU does the recovering.
- **Done when:** a combo started in a take-over can be practised against changing DI, and the opponent recovers when sent
  off stage.

### 8.1 Packaging
- **Touches:** packaging config (`packaging/`), CI
- **Do:**
  - [x] Linux AppImage (and optionally .deb); Windows installer (Inno Setup or `cargo-wix`); app icon.
  - [x] Bundle libmpv: on Windows ship `libmpv-2.dll` next to the exe; in the AppImage bundle libmpv
        and its ffmpeg libs (`linuxdeploy`), with the `.deb` depending on the distro's `libmpv2`.
        Bundle an `ffmpeg` binary for 6.2 on Windows; on Linux prefer the system one, falling back to a bundled one.
  - [x] **Build Linux packages on an older base** (e.g. the `ubuntu-22.04` runner or an older container),
        never on the newest Ubuntu. The AppImage only runs on distros whose glibc is at least as new as
        the build machine's. This applies to the Rust binary and to every bundled library.
  - [x] **GL/EGL:** don't bundle `libGL`/`libEGL`/GPU driver libraries; they must come from the host
        (NVIDIA especially). Test on Wayland (Hyprland/KDE) and X11, NVIDIA and Mesa.
  - [x] **FUSE dependency:** older AppImage runtimes need `libfuse2`, which newer distros don't install by
        default (Ubuntu 24.04 calls the package `libfuse2t64`). Use the static type-2 runtime that doesn't
        need `libfuse2`; otherwise document the package and the `--appimage-extract-and-run` fallback in the README.
  - [x] (The AppArmor / `chrome-sandbox` problem that the previous Electron plan had to handle doesn't apply
        to a native binary.)
  - [x] Flatpak is **out of scope** for now: launching the host's Slippi Dolphin needs `flatpak-spawn --host`,
        and watching arbitrary replay folders needs broad filesystem access, both of which work against the sandbox.
        Revisit only if someone asks for it.
- _Done (see "8.1" in the notes): AppImage built on Debian 12 (not ubuntu-22.04: its libmpv is too old) and an
  Inno Setup installer; CI installs each on a clean machine (stock Ubuntu 24.04 without libfuse2, a Debian 12
  container, Windows Server) and plays a video, opens a replay and indexes three. No .deb yet; tested on X11 with
  Mesa only (Wayland and NVIDIA need a person with that hardware)._
- **Done when:** installers built in CI start, play a test video and index replays on a clean machine or VM
  for each OS, including a stock Ubuntu 24.04 VM (no `libfuse2`) and one older distro (e.g. Ubuntu 22.04
  or Debian 12).

### 8.2 Release workflow + first-run setup
- **Do:**
  - [x] Tag `v*` → GitHub Release with both installers.
  - [x] First-run wizard: replay directories (auto-suggest), Dolphin + ISO detection (6.1), keybind cheat sheet.
- _Done (see "8.2" in the notes): the `release` job in `package.yml`, and a "Welcome" window on first start; a fresh
  install with Slippi Launcher's settings reached a playing replay in 14 s (one click), without them in two._
- **Done when:** a fresh install reaches a playable replay in under 2 minutes.

---

## 11. Future work (not scheduled)

- **F.1 Portable sessions:** now step 10.1.
- **F.2 Video export:** render a tab to MP4 with drawings, pauses (as freeze-frames), and captions
  burned in, to send to students after a lesson.
- **F.3 2D renderer v2:** character outline animations from Slippi Lab's per-animation SVG paths, downloaded at
  first use from a pinned commit (sha256-checked, cached in the app data dir, never committed), tessellated with
  `lyon` and cached per frame; falls back to v1 shapes. See [R2](docs/research/R2-2d-renderer-assets.md) option 2.
- **F.4 Doubles support** in the renderer and event detectors.
- **F.5 Student profiles:** now step 10.2.
- **F.6 Stats across many replays** for one student: now step 9.8 (with 9.4's habits).
- **F.7 macOS build.**

---

## 12. Milestone 9 — Deeper analysis (after v1)

5.1 says *what* happened. This milestone says **why**, so a coach can go straight to the moments that matter:
for every time a player got punished, was it an **execution mistake** (they chose a fine option and failed to
perform it), a **decision mistake** (they performed a bad option cleanly), or were they simply **outplayed**?
On top of that: habits the opponent exploited, punish quality, and DI.

Ground rules for every step here:
- **Explainable, not magic.** Every verdict carries its evidence: the frames, the inputs, and one sentence
  ("Missed L-cancel on fair: L pressed 9 frames before landing (window is 7) → shield-grabbed"). Rules first; a learned
  model only if R4 shows the rules can't get there, and then still with evidence.
- **The coach has the last word.** Verdicts are suggestions: the coach confirms or overrides each one (9.7), and the
  override is saved in the session.
- **Confidence, not certainty.** A verdict without enough evidence is `unclear`, never a guess dressed up as a fact.
- Pure logic in `crates/analysis` (tested like 5.0/5.1); the UI only shows results. Time stays in frames.

### R4 Research: mistake taxonomy, signals and ground truth
- **Touches:** `docs/research/R4-mistakes.md`, a labelled set under `test/fixtures/` (only replays the owner supplies, anonymized)
- **Do:**
  - [ ] With the owner (the coach), label ~100 openings from real games: *execution* / *decision* / *outplayed* /
        *trade* / *unclear*, with a subcategory and the frame where the mistake happened. This is the ground truth
        9.2 is measured against.
  - [x] For each subcategory, list the signals in the replay that tell it apart: action states and their ages,
        pre-frame inputs (buttons, triggers, sticks), L-cancel flag, hitlag, positions, shield health, the opponent's
        state on the same frames.
  - [x] Frame data source for 9.3 (startup, active frames, IASA, landing lag, auto-cancel windows): read from the
        user's own ISO at runtime (the move scripts in `Pl*.dat`, as 6.6 reads models), or a published table. Check licences;
        never commit data taken from the ISO.
  - [x] Recommend which subcategories 9.2 can tell apart reliably (target: ≥ 80 % agreement with the labels), which
        need the coach, and whether rules suffice.
- _Report: [docs/research/R4-mistakes.md](docs/research/R4-mistakes.md). The labelling sheet
  `test/fixtures/R4-labels.csv` (33 rows from the four 1v1 fixtures, written by `examples/r4_labels.rs`) is committed
  with the label columns empty: the first box waits on the owner (report §7 says how to label and how to reach ~100
  rows). The agreement targets in §6 are predictions until then._
- **Done when:** the report gives a taxonomy with measurable signals for each class and the labelled set is committed.

### 9.1 Execution checks (input-level technique analysis)
- **Touches:** `crates/analysis/src/execution/`
- **Do:** per player, every attempt at a technique with **how far it was from working**, in frames:
  - [x] **L-cancel:** trigger press relative to landing (early / late by N frames), or no attempt.
  - [x] **Tech:** missed techs split into *no input*, *too early* (pressed > 20 frames before landing: the 40-frame
        lockout), *too late*; successful techs with the timing.
  - [x] **Wavedash / waveland:** jumpsquat frames before the air dodge, angle, distance; a mistimed one (air dodge
        in the air, or a jump) counted as a miss.
  - [x] **Ledgedash:** frames from letting go to the jump and the air dodge; GALINT (invincible frames left on landing);
        failures (regrab, fall, got up instead).
  - [x] **Shield drop, JC grab, dash back, edge cancel, short hop vs full hop:** the attempt and whether the
        intended outcome came out (e.g. up-smash out of jumpsquat when the inputs show a grab press = failed JC grab).
  - [x] **Accidental actions:** a roll or spot-dodge right after shield is pressed with the stick tilted, a side-B or
        air dodge offstage that leads to a self-destruct, a missed ledge snap.
  - [x] Each check is its own module with a doc comment saying exactly what counts as an attempt and a miss.
- _Done (see "9.1" in the notes): every check has hand-built tests and hand-checked fixture frames except the
  ledgedash (no fixture has one); success counts match slippi-js's action counts on all four 1v1 fixtures._
- **Done when:** each check has hand-built tests plus fixture frames checked by hand, and per-player success rates for
  a game match a manual count on two fixtures.

### 9.2 Why was this punished? (opening attribution)
- **Touches:** `crates/analysis/src/attribution/`, `crates/core/src/types.rs` (additive)
- **Do:**
  - [x] For every conversion (and every stock lost), look back from its first hit over a window (default 30 frames,
        a setting) at the punished player: what were they doing, and did they do it cleanly?
  - [x] **Execution:** punished in the lag of a failed technique from 9.1 (missed L-cancel landing lag, tech lockout,
        failed wavedash, failed ledgedash, accidental roll), or a self-destruct caused by an input error.
  - [x] **Decision:** the action was executed cleanly but was the wrong one:
        a **whiffed** move punished in its end lag; a move **unsafe on shield** (hit shield, then punished before
        they could act, from 9.3's frame data); a **committal option read** (roll, spot dodge, get-up attack,
        ledge option, tech direction) that the opponent waited for; **ran into** an active hitbox
        (dashing/jumping into it); **held shield** until it was poked or broken; **burned the double jump** or
        recovered on a predictable route offstage.
  - [x] **Outplayed:** no mistake found on their side (e.g. hit during a safe action by a well-timed move, or a
        mix-up they had covered at the time). **Trade:** both hit.
  - [x] Output: `Attribution { event, class, subcategory, mistake_frame, evidence_frames, confidence, text }`, linked to the 5.1 event.
        Class and subcategory are strings with a registry, like 5.1's types.
  - [ ] Measured against R4's labelled set: agreement per class in a test that prints a confusion table. _The test
        is there (`agreement_with_the_labels`) and holds both classes to 80 % once 20 rows of one are labelled; the sheet is still empty._
- **Done when:** agreement with the labels meets R4's target for the classes R4 called reliable, and the others come out as `unclear` rather than wrong.

### 9.3 Frame data
- **Touches:** `crates/analysis/src/framedata/`; reads the ISO with `svr-render3d`'s readers (`iso`, `hsd`, `motion`,
  `actions`, `anim`, `script`: R4 §5), extended to keep hitbox, IASA and auto-cancel commands
- **Do:**
  - [x] Per character and move: startup, active frames, total length / IASA, landing lag (normal and L-cancelled),
        auto-cancel windows, from R4's source.
  - [x] Derived checks: frame advantage on shield for a hit (shieldstun from the damage vs the attacker's remaining
        lag), "could the defender have punished this?" given their fastest out-of-shield option.
- **Done when:** spot checks against a published frame data table agree for ≥ 20 moves across 5 characters.

### 9.4 Habits and predictability
- **Touches:** `crates/analysis/src/habits/`
- **Do:**
  - [x] Distributions per player of their options in repeated situations: ledge option (5.1), tech and missed-tech
        option and direction, get-up option, out-of-shield option, first action after landing, recovery route
        (high / low / ledge / stage, which move), response to shield pressure.
  - [x] A predictability score per situation (how often the most common option is chosen; entropy).
  - [x] **"Punished habit"**: an option chosen ≥ N times in a row (or > X % of the time) that the opponent then
        punished, as an event type, which 9.2 uses as evidence for "committal option read".
  - [x] Works on one game and on a set of replays (input to 9.8).
- **Done when:** the habit tables for two fixtures match a manual count.

### 9.5 Neutral and stage control
- **Touches:** `crates/analysis/src/neutral/`
- **Do:**
  - [x] Classify each neutral exchange's opening: whiff punish, approach hit (dash-in, aerial approach), projectile,
        ran into a move, shield-grab / out-of-shield, trade.
  - [x] Neutral win rate by situation: stage position (centre / near the ledge / on a platform), who was in the
        air, after which reset.
  - [x] Stage control: time each player spends with centre stage vs pushed towards the ledge; how often they get
        cornered and how they get out.
- **Done when:** the classification of every opening in two fixtures matches a manual one.

### 9.6 Punish quality and DI
- **Touches:** `crates/analysis/src/punish_quality/`
- **Do:**
  - [x] Damage per opening compared with what the same matchup, character and starting percent usually get
        (a benchmark built from the user's library, not shipped).
  - [x] **Dropped punishes:** the conversion ended while the opponent was still in a bad spot (missed tech they
        didn't follow, offstage without a jump and not edgeguarded, regrab missed).
  - [x] **Missed kill confirms:** the opponent was at kill percent in a situation the punisher usually kills from,
        and they didn't.
  - [x] **DI:** for each hit with knockback, the DI the defender held at the end of hitlag (in / out / survival /
        none), and whether a different DI would plausibly have saved a stock or escaped a combo (needs the
        knockback angle: from 9.3's data, or measured from the trajectory). Mechanical (no DI) vs knowledge (wrong DI) is reported apart.
- **Done when:** dropped punishes and DI on two fixtures match a manual review.

### 9.7 Analysis in the viewer and the coach's review
- **Touches:** `crates/app/src/viewer/timeline/tracks/analysis/`, side panel, session schema (additive)
- **Do:**
  - [x] Timeline tracks for execution and decision mistakes (colour by class), with the evidence in the tooltip and
        a jump to `mistake_frame` (not only to the hit).
  - [x] Show the evidence in the 2D view at the mistake frame: the input display (sticks, buttons, triggers) and
        a note like "L pressed 9 frames early".
  - [x] Confirm / reclassify / dismiss each verdict; overrides are saved in the session file and used before the
        detector's verdict next time.
  - [x] "Create markers for all execution mistakes of P1" and similar (like 5.3's bulk action).
  - [x] Per-game summary card in the side panel and the details panel (1.4): counts by class and subcategory, top
        habits, punish quality.
- **Done when:** a coach can go through a game's mistakes from the side panel, correct the verdicts, and the corrections survive save and reopen.

### 9.8 Student report across replays
- **Touches:** a report view (new), `crates/analysis` aggregation
- **Do:**
  - [x] Pick replays (a student's connect code, a date range, a set from the browser) → aggregate 9.1–9.6: technique
        success rates, mistakes per game by class, habit tables, punish quality, trends over time.
  - [x] Every number links back to the moments it counts (opens the replay at that frame).
  - [x] Export with the session (F.1) or as a standalone page/PDF to send to the student. (A page; its print view is the PDF.)
- **Done when:** a report over 20 replays builds in the background in under 30 s and every row opens its examples.

---

### 9.9 Measure the verdicts against the coach's reviews
- **Touches:** `crates/analysis/src/attribution/` (comparison only, no new rules), an example or test tool in `crates/app`,
  `docs/research/R4-mistakes.md`
- **Do** (the owner, 2026-12-23: labels are given in the app, by reviewing real games, not in the sheet):
  - [x] Read session files the owner names, run the analysis on their replays, and compare every reviewed punish with what the
        app found: agreement per class and subcategory, which class was mistaken for which, and how sure the app was.
  - [x] Say what the numbers can't: how many were reviewed, and that the coach saw the app's answer first.
  - [x] R4 §7 explains how to label this way. Nothing from the owner's games (names, replays) goes into the repo, only totals.
- **Done when:** one command prints the agreement for a saved session. The numbers themselves wait for the owner's reviews (R4).

### 9.10 Tune the verdicts on the coach's reviews
- **Touches:** `crates/analysis/src/attribution/`, `docs/research/R4-mistakes.md`, `docs/guide/mistakes.md`
- **Do:**
  - [x] Measure the owner's reviewed games (9.9) and write the totals into R4: no names, no replays.
  - [x] Fix the rules that agree least, each for a reason the replay shows, not to fit single labels.
  - [x] Tests for every changed rule; the numbers before and after, and how the verdicts shift over many other games.
- **Done when:** the rules agree more with the reviews than before and R4 says by how much, and on what the rules were tuned.

---

## 12b. Milestone 10 — Working with students (chosen by the owner, 2026-12-23)

### 10.1 Shareable sessions
- **Touches:** `crates/core/src/session/`, `crates/app/src/session/`
- **Do:**
  - [x] "Export session…": one `.svrpack` file (a zip) with the session and its replays, optionally the HQ renders; made on a
        background thread. No paths of the coach's computer in it.
  - [x] Opening a `.svrpack` (the button, a dropped file, the command line) unpacks it to a folder of its own and opens the session, replays linked.
  - [x] A pack comes from somebody else: no file leaves its folder, sizes are limited, damaged packs give a message.
  - [ ] Optional (not built): a read-only "student mode".
- **Done when:** a session exported on one computer opens on another that has none of the replays, with every drawing, marker and
  review in place.

### 10.2 Student profiles
- **Touches:** `crates/core/src/` (a students file), `crates/app/src/library/`
- **Do:**
  - [x] A list of students: a name, one or more connect codes, notes. Kept apart from the settings file.
  - [x] A student's page: their replays (the library filtered by their codes), the sessions they appear in, the notes, and their report (9.8).
- **Done when:** from a student's page, one click each opens their replays, a past session and their report.

---

## 12c. Milestone 11 — For people who haven't seen the app before (owner's wish, 2026-12-23)

What a walk through the app with an empty profile showed: the top bar is a row of buttons whose names only make sense
to somebody who knows them ("Render HQ", "Renders", "Dolphin"); the 3D view is a checkbox in a side panel three screens long
with the mistakes and events at its end; the disc is asked for under "Dolphin" and said to be for Dolphin only; nothing explains
the words the app uses; there is no help.

### 11.1 Easier start
- **Touches:** `crates/app/src/main.rs`, `crates/app/src/app/`, `crates/app/src/library/`
- **Do:**
  - [x] Top bar: "Session", "Settings" and "Help" menus, and beside them only what can be done with the replay shown.
  - [x] First-run window: what each thing is for, the disc and Dolphin apart and each chosen there, nothing optional in warning colours.
  - [x] Every part of the app uses the same disc, also one that only Slippi Launcher knows.
  - [x] Windows open in the middle, and Esc closes them.
  - [x] Library: every column fits a 1280 px window, headings and results explain themselves, a button opens the selected replay.
- **Done when:** with an empty profile, somebody gets from the first window to a playing replay without needing a word explained.

### 11.2 Viewer for newcomers
- **Touches:** `crates/app/src/viewer/tab/`, `crates/app/src/viewer/{analysis,events,markers}/ui.rs`, `crates/core/src/settings.rs`, `crates/core/src/session.rs`
- **Do:**
  - [x] The side panel in pages instead of one long scroll.
  - [x] 2D / 3D / HQ video as a switch that is always in view; new tabs open in the view used last (3D when there is a disc).
  - [x] A line of first tips until it's dismissed; notes that say what happened (a marker was added) and what's missing.
  - [x] Verdict classes, event types and results explained where they are shown.
- **Done when:** mistakes, events, markers and the 3D view are each one click away, and a click that can't work says why.

### 11.3 User guide
- **Touches:** `docs/guide/`, `README.md`, `crates/app/src/app/help/`
- **Do:**
  - [x] A guide for somebody who has never seen the app: first steps, then a page per task, every setting, the words used, and what to do when something doesn't work.
  - [x] The same pages in the app (F1, the Help menu, and a "?" where a page is about what is shown), without a network.
  - [x] Tests keep it true: keys named in it are the default keys, links lead somewhere, every command and event type is in it.
- **Done when:** a reader who knows Melee but not the app can follow it from the download to a saved session.

---

## 13. Last step — the owner's issues

The owner writes down problems they notice while using the app in [`issues.txt`](issues.txt) (repo root, plain
text, one entry per `- ` line). This step comes after everything else in the plan.

### I.1 Fix the issues in `issues.txt`
- **Depends on:** every other step in the status table (not `F.x`).
- **Touches:** whatever each issue needs, plus `issues.txt` (status marks only).
- **Do:**
  - [x] Take one issue, or a few that share a cause, per branch: `step/I.1-<short-name>`. Claim them like a step
        (plan.md §0 step 2): in the first commit add `[taken: step/I.1-<short-name>]` at the end of each issue's first
        line, push, and open a draft PR. An issue another open PR or unmerged branch has taken is not yours.
  - [x] Reproduce the issue first (a test, or the real app if it can't be tested). If it can't be reproduced or is
        unclear, add an indented `? …` question under it for the owner and leave it open.
  - [x] Fix it with a test that fails without the fix, wherever the fix is in tested code.
  - [x] On merge, change the mark to `[fixed in #<PR>]`. Never reword or delete the owner's text.
- **Status:** this row stays `todo` while `issues.txt` has issues without `[fixed in …]`, and is `done` when none
  are left. New issues put it back to `todo`. Don't set it to `in progress`: the `[taken: …]` marks and draft PRs
  are the claims, so several agents can fix different issues at once.
- **Done when:** every issue in `issues.txt` is marked `[fixed in #<PR>]`, or answered by the owner as "won't fix".

## Notes from implementers

_(Append here: gotchas, deviations from the plan, things the next agent must know. Date + step ID.)_

- **2026-12-07 · R0b** — Framework switched to Rust native; see the decision log and
  [R0b](docs/research/R0b-rust-native-desktop.md). Working code to start from:
  `docs/research/R0b-rust-native-test/spike/` (eframe 0.38 + libmpv2 7.0.1: render API → FBO → egui native texture).
  - eframe 0.38: `App::ui(&mut self, ui, frame)` replaced `update`; panels use `.show(ui, …)`; there is no
    `NativeOptions::vsync`. `CreationContext::get_proc_address` gives libmpv its GL loader.
  - `libmpv2::RenderContext` borrows `Mpv`; the spike leaks the `Mpv` (`Box::leak`) to store both. Do it properly in 6.3.
  - mpv's render-update callback fires for redraws too; compare the frame number before treating it as new.
  - peppi panics on some corrupt replays: always go through `crates/replay` (0.4), never call peppi directly.
  - Hyprland 0.57 uses a Lua config: `hyprctl dispatch exec "[workspace 2 silent] …"` no longer parses,
    so placing test windows on a given monitor needs the new syntax.
- **2026-12-07 · 0.1** — Scaffold done.
  - Package names are `svr-core`, `svr-replay`, `svr-analysis`, `svr-indexer`, `svr-dolphin`, `svr-takeover`
    (directories as in §4; a package called `core` would shadow Rust's `core`). The app package is `app`,
    its binary `slippi-vod-review`.
  - `unsafe` is forbidden in every library crate; `app` has `#![deny(unsafe_code)]` and only
    `viewer/sources/video/mpv_gl.rs` allows it (a crate-level `forbid` can't be relaxed per module).
  - The video glue (`MpvGl`) owns `Mpv` through a raw pointer and drops the render context first, so
    nothing is leaked. Its texture is registered with egui once; when the video size changes only the
    texture storage is reallocated. It must be dropped with the GL context current (`App::on_exit`).
  - Clippy warns on `unwrap`/`expect` outside tests (workspace lints), enforcing the AGENTS.md rule.
  - `cargo run -p app -- --smoke-test` checks the libmpv → GL → egui path on real pixels (passes on
    the main machine: nvdec, Hyprland, NVIDIA). Without a GPU/display it can't run in CI.
  - **CI runs and passes** on `ubuntu-latest` and `windows-latest` (fmt, clippy `-D warnings`, tests),
    on every step PR and on `main` after each merge (e.g. run 47904857949 for 596ed42). Actions only
    started picking up runs some time after the first pushes; before that the repo showed no runs.
    The Windows job's `mpv.lib` generation from `libmpv-2.dll`'s exports (shinchiro's archive has no
    `.def`) works, and peppi's C dependencies (`lz4-sys`/`zstd-sys`) build with MSVC there.
  - Open a test window on another monitor without stealing focus (Hyprland 0.57):
    `hyprctl dispatch "hl.dsp.exec_cmd('<cmd>', { workspace = '2 silent', no_initial_focus = true })"`.
- **2026-12-07 · 0.3** — 9 fixtures (16 MB) from the owner's folder, **anonymized** because the repo is
  public (owner's choice): `test/fixtures/tools/anonymize_slp.py` replaces names, connect codes, user IDs
  and nametags in the Game Start event and the metadata and verifies nothing is left. Use it for every
  new fixture. There is **no replay older than 3.0** (the owner's library is 3.19–3.20 only); listed as a gap.
  - `test/fixtures/expected/slippi-js-summary.json` holds what slippi-js reads per fixture (generator:
    `test/fixtures/tools/slippi_js_summary.mjs`); step 0.4 compares against it.
  - **For 0.4:** peppi's frame arrays include **rollback re-sends** on netplay replays (timeout fixture:
    peppi 29,278 frames vs slippi-js 28,924 = frames −123…28800). slippi-js keeps the last version of
    each frame index. `crates/replay` must do the same (dedupe by frame index, last one wins) before
    the counts can match, and every consumer must see one frame per index.
- **2026-12-07 · 0.2** — Contracts in `crates/core`: `types.rs` (§4 model; enums serialise as `{"kind": "camelCase", …}`),
  `consts.rs` (incl. `format_frame_time` → `m:ss.ff` from the first playable frame), `msg.rs`, `settings.rs`.
  - Messages are nested per service: `Command::Settings(SettingsCommand::Get)` → `Event::Settings(SettingsEvent::Loaded { settings, warnings })`.
    A new service adds one variant to `Command` and `Event`, its own `*Command`/`*Event` enums, a thread in
    `crates/app/src/services/`, and a match arm in the router (`services/mod.rs`). Services send through
    `EventSink`, which also wakes egui.
  - Settings: `~/.config/slippi-vod-review/settings.json` (Linux), `%APPDATA%\slippi-vod-review\config\settings.json`
    (Windows). Loaded on the first command, migrated (`svr_core::settings::migrate`, on `serde_json::Value`),
    sanitized, saved atomically (temp file + fsync + rename). A corrupt file is renamed to
    `settings.json.corrupt-<unix time>` and defaults are used; a file from a newer schema is never overwritten.
  - First run prefills replay folders (`rootSlpPath` + `extraSlpPaths`) and the ISO from Slippi Launcher's
    `Settings` file; it never reads the Launcher's `accounts` section.
  - The UI shows the replay folder count and any service warning in the top bar (placeholder until 1.1).
- **2026-12-07 · 0.4** — `crates/replay` (`svr-replay`): `read_summary(path)`, `read_frames(path)`,
  `read_frames_from_bytes`. Re-exports `peppi` so consumers use the same version.
  - `scan.rs` walks the raw stream before peppi does and checks what peppi `assert`s on (frame ids vs the
    open frame, used ports, ICs follower flag, splitter size, version-gated events). A damaged replay is cut
    after its last complete frame (Frame Bookend) and parsed from a repaired copy; `report.damage` says
    `Truncated` or `Corrupt { at_byte, reason }`. Unknown game-end methods become `EndMethod::Unknown(n)`.
    `catch_unwind` remains around every peppi call as a last resort.
  - **Rollbacks:** `Replay::frames` keeps peppi's rows (including rolled-back ones); always go through
    `Replay::row(frame)`, which maps each frame index to its last row like slippi-js. `frame_count()`,
    `first_frame()`, `last_frame()` count distinct frames.
  - Frames match slippi-js's *complete* frames on every fixture (`completeFrames` / `lastCompleteFrame` in
    `test/fixtures/expected/slippi-js-summary.json`). Deliberate difference: slippi-js also lists the partial
    frame at a damage point and garbage frame numbers; we drop both.
  - `read_summary` reads only the start and end of a sound file (`report.frames_checked == false`). If a
    replay's middle is corrupt but its Game End is intact, the summary has the real result while
    `read_frames` (like slippi-js) has `end: None`. 1.2 can use the summary's result for the list.
  - Dev check: `cargo run --release -p svr-replay --example check_dir -- <folder>`. Owner's library
    (25,941 replays): summaries in 0.9 s, full reads in 15.2 s, **0 unreadable** (462 truncated and 264
    corrupt ones are read up to the damage).
  - peppi pulls in `lz4-sys`/`zstd-sys` (C, via arrow2); they need a C compiler (MSVC on Windows) and can't be
    cross-checked from Linux.
- **2026-12-07 · 1.1** — "Replay folders" window (`crates/app/src/library/settings/`), opened from the top
  bar button (which shows the replay total) and by itself on a start with no folders.
  - Add by native picker (`rfd` 0.18, xdg-portal on Linux, no GTK), by typed path (`~` expanded, quotes
    stripped), or from the suggested Slippi default folders that exist. Remove, and toggle "subfolders"
    per folder. `Settings::add_replay_dir` (core, tested) refuses relative paths and folders already
    covered (same folder, or inside a recursive one: `ReplayDir::covers`).
  - Counting: new `SettingsCommand::CheckReplayDirs` / `SettingsEvent::ReplayDirChecked { dir, status }`
    (additive core change). The settings service checks every folder on a short-lived thread after each
    `Loaded` and on request. Status: count, missing, not a folder, unreadable, unreadable subfolders.
  - **For 1.2:** the walk lives in `svr_indexer::walk` (`walk_replays`, `is_replay_file`,
    `check_replay_dir`); reuse it so the count and the index agree. `*.slp` any case, symlinked folders
    followed, each real folder once. Owner's library: 25,941 replays counted in 20 ms warm
    (`cargo run --release -p svr-indexer --example count_dir -- <folder>`).
  - **Re-index on change (for 1.2):** there is no indexer yet. Every settings change is echoed as
    `SettingsEvent::Loaded`; the indexer should take the folder list from there (the router can forward
    it to the indexer's channel). Folders can overlap through symlinks (`covers` compares paths, not real
    paths), so the indexer must dedupe files by canonical path.
  - Verified in the app with a scratch `HOME`: first run opens the window with the suggestion; counts,
    "folder not found" and "not a folder" show correctly. The native picker itself was not clicked in
    testing (it would take focus); it runs on its own thread so it can't block the UI.
- **2026-12-07 · 1.2** — `crates/indexer` (`svr-indexer`), run by the app on the `svc-index` thread.
  - `svr_replay::read_overview(path)` (new): summary plus last complete frame and each player's stocks and
    percent. Sound files: peppi's start/end read plus the last 16 KB (`… post-frame updates, Frame Bookend,
    Game End`, every step checked). Damaged, unfinished or pre-3.0 files: the full lenient scan, which now
    records the end state at each bookend.
  - `summary.rs`: `ReplaySummary` (core `types.rs`: `LibraryEntry`, `ReplaySummary`, `PlayerSummary`,
    `GameEndKind`, `MatchMode`, `DamageKind`). Winners follow slippi-js 9.1.3 `getWinners` exactly (tested
    against it), plus two extensions where slippi-js gives none: KO without placements (< 3.13) and files
    without a Game End use the last frame (an unfinished game shows who was ahead). Stock difference =
    winning side's stocks − best other side's (negative after an LRAS while behind).
  - **Mid-file corruption isn't detected by the index**: the fast path doesn't walk the frames, so such
    a replay shows its real result and length and is flagged `Corrupt` only when opened (`read_frames`).
    Truncated/unfinished files are flagged in the list (`damaged: Truncated`).
  - Cache: `<cache dir>/slippi-vod-review/library.sqlite3` (`~/.cache` on Linux), JSON per row, `PRAGMA
    user_version` = `cache::CACHE_VERSION`. **Bump `CACHE_VERSION` whenever `ReplaySummary` or the summary
    logic changes**; the cache is then rebuilt. Rows of folders that are no longer configured are kept
    (re-adding is instant); files of a folder that is missing right now (unplugged drive) are not dropped.
  - Messages: `IndexCommand::{SetDirs, Rescan}`, `IndexEvent::{Reset, Upserted, Removed, Progress, Warning}`.
    The settings service sends `SetDirs` itself when the folder list changes. `Reset` comes at the start of
    each scan with all cached entries, then `Upserted` batches of 256 with `Progress`; a new command
    interrupts a scan between batches.
  - Watching (`notify` 9): a file is read once it has been quiet for 1.5 s (Slippi writes during the whole
    game). Created/removed/renamed folders trigger a rescan that only sends what changed.
  - The app keeps the library in `library::Library` (`entries`, `progress`, `generation` for 1.3's cached
    sorting); the top bar shows the count, incomplete/unreadable counts and progress.
  - Measured: owner's library + friends' replays (32,152 files): first index 2.3 s (warm OS cache; cold disk
    takes longer but the UI stays live), cached start 0.14 s, 0 unreadable. In the app the video kept
    playing while indexing.
  - Dev tools: `cargo run --release -p svr-indexer --example index_dir -- <cache> <folder>...`,
    `cargo run --release -p svr-replay --example overview_dir -- <folder>`.
  - The app can no longer be cross-checked for Windows from Linux (`rusqlite`'s bundled SQLite and peppi's
    C deps need MSVC); CI's Windows job covers it.
- **2026-12-07 · 1.3** — Replay browser (`crates/app/src/library/browser/`): the library is now the app's main view.
  - `model.rs` is the pure, tested part: `Row` (every column pre-formatted once per entry, when it arrives from the
    indexer; `Library` stores rows instead of raw entries, `Library::get(path)` finds one), `Filter` → `CompiledFilter`,
    `build_view` (filter + sort, ties by date then path; rows without a value in the sorted column go last).
  - **Player perspective:** when the player filter matches exactly one player of a game, the result reads Win/Loss/Tie and
    the stock difference is signed from their side (red when negative); that player's side is listed first. A filter
    containing `#` is a connect code and matches exactly; other text matches part of a name, code or name tag. With
    a character also picked, the same player must be on it.
  - Free-text search: every word must appear in names, codes, tags, character names, stage names, the result text
    ("lras", "time", "unfinished", "tie", "incomplete" for damaged files), the file name, folder or Slippi version.
  - Date filter takes `YYYY`, `YYYY-MM` or `YYYY-MM-DD` (both ends inclusive, local time zone); "Hide < 30 s" drops
    handwarmers and quick quits.
  - Pinned players live in `Settings::pinned_players` (additive core change, `#[serde(default)]`, trimmed and
    deduplicated by `sanitize`). Pin from the player field; click a pin to filter, right-click to unpin.
  - Keyboard (when no text field has focus): ↑/↓, Page Up/Down, Home/End move the selection, Enter opens.
  - New core module `svr_core::melee`: character and stage names (from slippi-js 9.1.3), for 1.4, 2.2 and later steps.
  - The default egui fonts have **no emoji or arrow glyphs** (🔍, 📌, ⚠, ▼ render as boxes): use text or paint shapes.
  - Measured (release): 32k synthetic rows, worst filter+sort 9 ms (sort by players), typical 1 ms; building the rows
    once on start 56 ms. While indexing, the list is rebuilt at most every 300 ms. Checked in the app on the owner's
    library (25,941 replays, with filters preset for the test): list, player perspective, search and the live
    rebuild during a full re-index. Scrolling and typing weren't driven by hand (that would take focus from the
    owner's desktop); only the visible rows are laid out, so scrolling costs the same at any size.
  - Fixed in 1.2's summary: Game End method 3 ("resolved", written for team games won by elimination) was shown as
    "ended (3)"; it is now `GameEndKind::Ko`. `CACHE_VERSION` is 2, so caches rebuild once.
  - Without `--video` the test clip no longer plays; `--video <file>` shows it in a "Video test" window and
    `--smoke-test` still uses `test/media/test-pattern.mp4`.
- **2026-12-07 · 2.1** — `crates/app/src/viewer/playback/` (`PlaybackController<C: Clock>`), pure and unit-tested
  (14 tests); not used by the UI until 2.3 (the module is `allow(dead_code)` until then).
  - Use: send commands (`play`, `pause`, `toggle`, `seek`, `step(n)`, `skip_seconds(s)`, `set_speed`, `faster`,
    `slower`), call `tick(&mut source)` once per UI frame, then `take_events()`. Request a repaint while
    `is_animating()`. Events: `FrameChanged`, `Crossed { from, to }` (frames `from+1..=to` reached by playing),
    `PlayingChanged`, `SpeedChanged`, `Buffering`, `ReachedEnd`.
  - **Only playback crosses frames**: `seek`, `step` and `skip_seconds` never emit `Crossed`, so markers (3.4) fire
    only while playing. Pausing on a marker's frame and playing again doesn't fire it again (crossing starts at
    the next frame).
  - `step` pauses first (the `,` / `.` keys); `seek` and `skip_seconds` keep playing. Playing at the last frame
    starts over from the first. Speed is clamped to the preset range (0.1–2×).
  - Real time per tick is capped at 250 ms (`MAX_TICK`): after a stall playback goes on instead of jumping. While
    the source isn't ready for the next frame (`FrameSource::is_ready`), playback holds (`Buffering(true)`) and the
    waiting time is dropped, not caught up.
  - `FrameSource::render_frame` is called on every tick with the current frame (sources skip repeated frames);
    `on_seek` once after any jump, on the next tick. `set_last_frame` handles replays that grow while recorded.
- **2026-12-07 · 2.2** — 2D renderer in `crates/app/src/viewer/sources/twod/` (`TwoDSource`, implements 2.1's `FrameSource`).
  - `frames.rs`: `GameFrames::from_replay` copies what's drawn into one `PlayerState` per character per frame (Nana is
    her own track, `follower: true`), items per frame, and FoD platform heights per frame. Gaps in damaged files
    repeat the previous frame. `TwoDSource::open` runs `svr_replay::read_frames` + this on a `twod-load` thread and
    wakes egui; `poll()` picks the result up. (A plain thread + channel, not a `msg.rs` service: the result is an
    app-only type that `svr-core` can't name.) Release: the 8-minute fixture loads in 69 ms; the slowest frame
    paints in 3 ms.
  - peppi doesn't re-export arrow2, so columns are read with the `at!`/`opt_at!` macros in `frames.rs` (types
    inferred) instead of adding an `arrow2` dependency.
  - `stages.rs`: geometry of the 6 legal stages, **measured from replays** (where grounded players stand, ledge-hang
    x) on the fixtures plus the owner's library; anything else gets a fallback without geometry (players only).
    **Fountain of Dreams:** platform event `0` = right, `1` = left; the standing surface is exactly
    `0.75 × event height + 1.125` (151 games), and every game starts at event heights 20 (left) and 28 (right).
    Newer replays carry an empty FoD column on every stage, so FoD is detected by stage id. Not drawn yet:
    Stadium transformations, Yoshi's sloped edges, Randall, Whispy.
  - `camera.rs`: `Transform` (world → screen, uniform scale, letterboxed). `CameraMode::Follow` is computed from
    the frame alone (no state), so seeking can't change the picture.
  - `paint.rs`: players are ellipses sized per character (`body_height`, rough), with a facing nose. Crouch and
    lying poses squash them, shield states draw a bubble scaled by shield health, intangible/invulnerable is a
    pale tint, hitlag a white outline, and off-screen players an edge arrow. The HUD band at the bottom is
    excluded from the world area, so it never covers a player. Action names live in core:
    `svr_core::melee::action_state_name` (0–340, checked against libmelee's list; ≥ 341 are character
    specials, shown as "special N"), and `external_character` maps the post-frame internal id (changes on
    Zelda ⇄ Sheik) to the external one.
  - **Until 2.3:** `twod/preview.rs` is a stand-in replay window (transport buttons, speed, slider, option checkboxes,
    Space / `,` / `.`) driving a real `PlaybackController`. The library's Open action and `--replay <file>`
    open it. 2.3 should replace it with the viewer tab and can delete it.
  - Dev check without a display: `xvfb-run -a cargo run -p app -- --replay <slp> --frame <n> --screenshot out.ppm`
    (with a scratch `HOME` so the settings and index cache aren't touched). Checked this way on FD, FoD, DL, BF and
    PS fixtures, both cameras. Playback at 1× wasn't watched by eye on a real display (paint and tick costs are
    far below a frame).
  - Building on a machine with only the runtime `libmpv.so.2` (no `libmpv-dev`): `LIBRARY_PATH=<dir with a libmpv.so
    symlink to libmpv.so.2>` makes the app link without installing anything.
- **2026-12-08 · 2.3** — Viewer tab in `crates/app/src/viewer/tab/` (`ViewerTab`); the 2.2 preview window is gone.
  - `ViewerTab::show(ui)` fills the given `Ui`: right side panel (`Panel::show_collapsible`: replay info, display
    options, placeholders for markers/layers/events), bottom panel (damage warning, transport bar, then the seek
    slider standing in for the timeline), and the viewport as the central panel. The 3.1 overlay paints right after
    `source.paint` in the viewport closure; 2.5's timeline replaces `transport::scrubber`.
  - Every control produces a `TransportAction`; `transport::apply` runs the playback ones and returns `false` for
    window ones (side panel, fullscreen), which the tab handles. Actions from the panels are applied **before** the
    tick and the viewport paint, so a seek is drawn in the same frame. ±10 s uses `seek(frame ± SKIP_LARGE)` (whole
    frames). Keys until 2.4: Space, `,` / `.`, Esc (leave fullscreen), only when no text field has focus.
  - Mouse: click the view = play/pause; double-click = fullscreen, and it re-toggles playback so the first click of
    the pair doesn't change it. Fullscreen is the OS window's (`ViewportCommand::Fullscreen`), read back from
    `viewport().fullscreen`, so leaving it through the window manager also works; the app hides its top bar then.
  - Transport icons are painted shapes (`transport::Icon`): the default fonts have no media glyphs. Each button has a
    stable id (`transport::button_id(tab_id, action)`), which the tests use to click it; the 2.4 cheat sheet can too.
  - egui's `Slider` ignores a press and release that arrive in the same pass (a quick tap, also what `xdotool click`
    produces); `scrubber` handles that case itself.
  - **For 2.6:** `main.rs` holds one `Option<ViewerTab>` and a `MainView` (Library / Viewer) switch in the top bar with a
    close button; opening another replay replaces it. A hidden tab is paused. `title()` already gives
    "Roy vs Puff – Pokémon Stadium" (more than two players: characters listed). `PlayerTrack::first_state` (new) gives
    each port's starting character.
  - Tests (headless egui): every transport button clicked through real pointer events, viewport click/double-click,
    Esc, keys, scrubber tap, start frame, unreadable file. Headless gotchas: egui detects double clicks by
    `RawInput::time`, not the wall clock, and advances animations by at most one `stable_dt` per pass (let ~30 passes
    run after toggling the side panel before reading widget rects); clear `textures_delta` before dropping output.
  - Checked in the real app on Xvfb with `xdotool` (scratch `HOME`): folder added through the folders window, a fixture
    opened from the library by double-click, then every button, the speed dropdown, typing a frame, scrubber tap and
    drag, side panel, fullscreen in and out (double-click, Esc, button), Library switch and close. Keys need
    `xdotool windowfocus` first (no window manager). Not checked on Windows or by hand on the owner's desktop.
- **2026-12-08 · 2.4** — Keybindings in `crates/app/src/app/keybinds/`.
  - `commands.rs` is the registry: `CommandId` plus one `CommandDef` per command in `COMMANDS` (stable settings id,
    label, cheat-sheet group, `Scope`, default `KeyChord`, `repeats`, `available`). **Never rename an id**: they
    are the keys of `Settings::keybind_overrides`. A test fails if a `CommandId` variant is missing from `COMMANDS`.
  - **For the steps that build a reserved feature:** set its row's `available` (drop `later(...)`), then handle
    the command: viewer commands map to a `TransportAction` in `transport::for_command`, and app commands are
    handled in `SvrApp::shortcuts` in `main.rs`. Reserved now: draw mode, show/hide drawings, tools 1–7,
    undo/redo, clear layer (3.1/3.2), M / N / Shift+N (3.3), E / Shift+E (5.3), V (6.4), T (7.2), P (3.5),
    Ctrl+S (4.1). 3.1 sets `KeyContext::draw_mode`, which makes the `Scope::Draw` keys (tools) live; `Back` (Esc)
    should also leave draw and presentation mode. Ctrl+Tab / Ctrl+W switch Library ⇄ replay and close the replay
    until 2.6 has real tabs.
  - `Keymap::from_overrides` applies the stored overrides to the defaults: `"none"` (`UNBOUND`) unbinds; a value
    that can't be parsed keeps the default and becomes an `issues()` line (shown in the shortcuts window). Ids it
    doesn't know are ignored and kept in the file. `set_override` stores only changes from the default.
  - Resolution: modifiers must match exactly (Ctrl = the platform command key). The exception is keys some layouts
    type with Shift (`?`, `[`, digits on AZERTY): their binding also fires with Shift held. Held-down repeats
    fire only for `repeats` commands (stepping, skipping, marker jumps); other keys swallow them. In a conflict,
    the more specific scope wins (draw > viewer > global), then the first in the registry. The shortcuts window
    outlines conflicting keys in red and names the other command.
  - **Keys are taken from the raw input** in `SvrApp::raw_input_hook` (decision log), so a shortcut never also
    reaches a focused widget, and arrow keys don't move focus. Keys not bound to anything reach widgets as
    usual. While rebinding, the window takes every key press (`ShortcutsWindow::capture`). Tests call
    `keybinds::take_commands` on the `RawInput` before `run_ui`, as the app does.
  - `ViewerTab::show(ui, keys, commands)` takes the frame's viewer commands; its own key handling from 2.3 is
    gone. Transport tooltips show the current key (`Pause (Space)`). New actions: `NudgeBack` / `NudgeForward`
    (±1 s), `Slower` / `Faster`; `\` is `SetSpeed(1.0)`.
  - Outside the step's `Touches`: `viewer/tab/` (commands in, tooltips) and `main.rs` (routing, window, hook).
    `crates/core` is unchanged.
  - The default egui fonts have `←` `→` but not `⇄`; a test checks every key label and command name for glyphs.
  - egui's `Button` takes no id, so the shortcuts window draws its buttons with `ui.interact` and stable ids
    (`ui::button_id(cmd, RowButton::…)`), as the transport bar does. `add_space` inside a `Grid` is a debug panic.
  - Checked in the real app on Xvfb (scratch `HOME`): `,` `.` → Shift+← `[` `[` (frame and speed right), `?` sheet
    over the viewer and over fullscreen (first Esc closes the sheet, the second leaves fullscreen), F, Ctrl+Tab
    both ways, Ctrl+W. Play/pause was rebound to K in the window: saved as `"viewer.togglePlay": "K"`, Space then did
    nothing, K played, and K still worked after a restart. Not checked on Windows or by hand on the owner's desktop.
- **2026-12-08 · 2.5** — Timeline in `crates/app/src/viewer/timeline/`; it replaces 2.3's seek slider
  (`transport::scrubber` is gone).
  - `view.rs` (pure): `View { start, end }` is the visible stretch in whole frames, with zoom around an anchor,
    pan, clamping to the replay, `follow` (pages the view when the playhead leaves it), frame ⇄ x mapping and
    ruler ticks aligned to the game clock (0:00 = frame −39; labels count down before it).
  - `track.rs`: `Track { id, label, label_color, items }` and `TrackItem { start, end: Option, color, label,
    tooltip }` (builders `TrackItem::at` / `range` / `.label()` / `.tooltip()`). **For 3.3 / 5.2:** build a `Track`
    and call `ViewerTab::set_track` (replaces the track with the same id) or `remove_track`. Clicking an item seeks
    to its start and reports `TimelineAction::ItemClicked { track, index }`; the tab ignores it for now (see the
    match in `ViewerTab::show`). Tracks are drawn in order, after the stock tracks.
  - Stock-loss tracks (`stock_tracks`, ids `stocks.p1`…): one row per port (Nana left out), a tick in the port
    colour on the frame the stock count went down, tooltip "P2 Puff lost stock 3 of 4".
  - `Timeline` (the tab owns one) keeps only the view (`None` = zoomed out). Seeks are emitted only when the frame
    changes, so holding the button still costs nothing. Ctrl+scroll uses egui's `zoom_delta()` and plain scroll
    the smoothed `smooth_scroll_delta` (both are spread over a few passes; tests run idle passes after the wheel).
    A press and release in the same pass (a quick tap) is handled like the 2.3 slider fix.
  - Speed: a full egui pass with the timeline, 7 tracks and 6,000 items on the 8-minute fixture takes 0.66 ms in
    release (2.9 ms in debug); `many_items_paint_quickly` guards it. Items outside the view are skipped.
  - Outside `Touches`: `viewer/tab/` (owns the timeline and tracks, maps seeks; the slider and its tests removed).
  - Checked in the real app on Xvfb (release, 8-minute fixture): stock ticks and their tooltips, hover time,
    Ctrl+wheel zoom (overview and Fit appear, ruler goes to 5 s ticks), Fit, drag-scrubbing across the whole
    timeline while paused. Not checked on Windows or by hand.
- **2026-12-08 · 2.6** — Viewer tabs.
  - `session/tabs.rs`: `Tabs<T>` is the pure tab store (generic, unit-tested): the viewer tabs in order plus `Active`
    (`Library` | `Viewer(i)`). Closing the shown tab shows its right neighbour, else the left one, else the Library;
    `next` / `previous` cycle Library → tabs → Library; `move_tab` and `insert_after` keep the shown tab shown.
  - `app/tabs/` (`OpenTabs`): owns `Tabs<ViewerTab>` and the bar; `open` (shows an already-open replay's tab instead of
    opening it twice), `command` (NextTab / PreviousTab / CloseTab), `update` (polls every tab so hidden ones get
    their titles once loaded, and pauses every tab that isn't shown), `show_bar`. Only the shown tab's `show` runs.
    `main.rs` lost `MainView`, `viewer` and `view_switch`; the bar is its own row under the top bar (hidden in fullscreen).
  - `app/tabs/bar.rs`: painted tabs with stable ids (`bar::tab_id(tab.id())`, `close_id`, `rename_id`, `library_id`)
    for tests. The shown tab is scrolled into view whenever it or any title changes (a replay finishing loading
    widens its tab).
  - New command `app.previousTab` (Ctrl+Shift+Tab); NextTab / PreviousTab repeat when held.
  - `ViewerTab` (outside `Touches`, small): ids are now numbered per tab (`Id::unique(("viewer-tab", n))`), because
    egui's `Id::unique` is a plain hash and two tabs of one replay shared panel state before. New: `poll`,
    `duplicate` (re-reads the file, same frame, display options and name), `custom_title` / `set_custom_title`,
    `auto_title`, `is_loading`. **For 3.x:** markers and drawings live in `ViewerTab`, so they are per tab without
    more work; `duplicate` should copy them. **For 4.1:** `Tabs` is the list a session saves; closing a tab doesn't
    ask anything yet (nothing to lose before 3.1), 4.1 should ask when a tab has unsaved changes.
  - `--replay` can be given several times (one tab each; the last is shown, `--frame` applies to it).
  - Checked in the real app: five fixtures opened with `--replay` in a nested headless compositor
    (`kwin_wayland --virtual --socket <name>`, then `WAYLAND_DISPLAY=<name>`; this machine now runs KDE and has no
    Xvfb/xdotool), `--screenshot` shows all five tabs and the Library in 1280 px with the hidden tabs' titles loaded.
    Clicking, renaming and keys were driven only by the headless egui tests (real pointer and key events), not by hand.
- **2026-12-08 · 3.1** — Drawing overlay in `crates/app/src/viewer/overlay/`; each `ViewerTab` owns an `Overlay`.
  - Shapes are `svr_core::types::Shape` (core unchanged), in coordinates normalised to the viewport box: `geom::fit_box`
    with `VIEW_ASPECT` (16:9, see decision log) and `geom::ViewBox` (`to_norm` / `to_screen` / `px`); widths and text
    sizes are fractions of the box height. The tab now fills the viewport with a letterbox colour and paints the
    2D source into the box (outside `Touches`, small).
  - Until 3.2 a tab's drawings are one `Vec<Shape>`, shown on every frame. **For 3.2:** swap it for the layers (the
    undo history is generic: `History<Vec<AnnotationLayer>>`); `H` already flips `visible`, which should become the
    global override. `ClearLayer` (Delete) is still `later(...)` in the registry.
  - Keys made available: `D` (draw mode; entering pauses), `H`, tools `1`–`7` (`Scope::Draw`), Ctrl+Z / Ctrl+Shift+Z
    (`Scope::Viewer`: undo works outside draw mode too). `KeyContext::draw_mode` comes from `OpenTabs::draw_mode`.
    Esc leaves draw mode before fullscreen. A **Draw** button sits next to the side-panel button
    (`TransportAction::ToggleDrawMode`, `BarState::draw_mode`).
  - Draw mode: 3 px accent border round the box, toolbar (`egui::Area` at the box's top: tools, six colours = the
    four port colours + white + black, three widths, undo, redo, Done), crosshair / text / eraser-ring cursor. The
    viewport's click-to-play `interact` isn't created in draw mode, so the pointer only reaches the overlay.
  - Pen: every `PointerMoved` event of the pass is used (fast tablets send several per frame); the live stroke is
    drawn Chaikin-smoothed, the stored one is `geom::smooth_stroke` (Chaikin ×2, then RDP 0.3 px). A click is a dot.
    Shift snaps lines/arrows to 45° and makes squares/circles. Eraser: removes whole shapes whose stroke (or text
    box) it touches, sampled along fast swipes; one undo step per swipe. Text: click, type, Enter or click
    elsewhere keeps it, Esc drops it.
  - egui gotchas: the text field is put straight into the viewport's `Ui`, one pass **after** the click (in the
    click's own pass egui takes the focus away again: "clicked elsewhere"); a brand-new `Area` takes an invisible
    sizing pass first, which also loses a focus request. The harness sets Shift with `Event::ModifiersChanged`
    (`RawInput` has no modifiers field in 0.38).
  - Speed: a pass with 100 strokes × 300 points and the eraser testing them all: 0.48 ms release, 3.6 ms debug
    (`many_drawings_paint_quickly`).
  - `ViewerTab::duplicate` copies the drawings and tool settings (not the undo history). **For 4.1:** a tab now has
    something to lose; closing one doesn't ask yet. The shapes to save are `Overlay::shapes()` (`cfg(test)` for now).
  - Checked in the real app (nested `kwin_wayland --virtual`, `--screenshot`, with a temporary uncommitted patch that
    pre-filled one shape of each kind and turned draw mode on): border, toolbar, letterbox, Draw button, every
    shape. Drawing itself was driven only by the headless egui tests (real pointer and key events), not by hand or
    with a pen tablet.
- **2026-12-08 · 3.3** — Markers live in `viewer::markers::Markers` (pure, tested), one per tab; `ViewerTab::duplicate` copies them.
  - Built on the 3.1 branch (PR #16), so it merges after #15 and #16.
  - Timeline items can be `.draggable()`: the timeline then reports `ItemMoved { track, index, to }` while
    dragging and `ItemDoubleClicked`. The index is the item's position in the track, so the markers track lists
    markers **in creation order** (not by frame); an item keeps its index while it is dragged past others.
  - The markers track is always shown (after the stock tracks), even when empty, as the place markers appear.
  - The side panel's list stores each row button's rect in egui temp data (`markers::ui::row_id`) so tests can click it.
  - Not saved yet: markers live in memory until sessions (4.1). Actions on markers are 3.4.
- **2026-12-08 · 3.2** — Annotation layers in `crates/app/src/viewer/overlay/layers/` (stacked on 3.3, which is on 3.1).
  - `layers/mod.rs` (pure): `Scene { frame, playing, markers, source }` and `shown(layer, scene)`: `hidden` and a
    `source` other than `Any` and the view on screen hide it, then the rule: `Manual`, `Range` (inclusive, either
    order), `Marker` (from the marker's frame; `until: Resume` = while paused exactly on it, `NextMarker`,
    `Frame`). A deleted marker hides its layers. **For 3.4:** `Resume` here is an approximation (paused on the
    marker frame); 3.4 should track "reached during playback, hidden on resume" from `crossedFrames`.
  - The overlay keeps `layers` (bottom first) and `active`. A new shape goes into the active layer if its rule
    shows it now (`H` aside), otherwise into `auto_layer(frame, source)` ("Drawing @ 0:21.13", `Range` frame …
    frame + 180), which becomes active. Undo/redo snapshot all layers (drawing, erasing, deleting a layer);
    renaming, order, eye and rules aren't undo steps. The eraser only touches layers on screen.
  - Side panel "Layers" (`layers/ui.rs`): top layer first; eye checkbox, name (click = draw into it,
    double-click = rename, weak when not shown now), Up / Down / ×; under the active layer its rule ("always",
    "for frames" with from/to and "now" buttons, "with a marker" + until) and "Over" (any view / 2D / video).
    The default fonts have no ↑ ↓, hence "Up" / "Down". Row controls store their rects (`ui::row_id`) for tests.
  - `ViewerTab` builds the `Scene` from the playback controller and markers; the source is always `TwoD` until
    6.3/6.4. Outside `Touches`: `overlay/mod.rs`, `viewer/tab/`, `crates/core/src/types.rs` (`hidden`).
  - Checked in the real app (nested KWin, `--screenshot`, a temporary seeding patch, reverted): rows, the active
    layer's rule editor, a hidden layer greyed, long names cut short. Not checked on Windows or by hand.
- **2026-12-08 · R1** — [Report](docs/research/R1-dolphin-playback.md); scripts in `docs/research/R1-test/`. Linux only.
  - Playback Dolphin is Ishiiruka-based (3.7.0): `--cout`, `--output-directory`, `-o`, `-i`, `-u`, `-b`.
  - `--cout` lines can contain NUL bytes: read stdout as bytes.
  - Send SIGINT to Dolphin's **process group** (start it in its own session); the AppImage wraps the real binary.
  - Dumps are 584×480 (native); higher resolution needs `InternalResolutionFrameDumps = True` plus a higher internal resolution (not tested).
  - To keep test windows off the desktop on KDE: `kwin_wayland --virtual --xwayland --exit-with-session <script>`.
- **2026-12-08 · 6.1** — Dolphin locator, ISO check, own user folder and "Open in Dolphin" (`crates/dolphin/`, stacked on R1).
  - `locate.rs` follows Slippi Launcher's `findDolphinExecutable`: `<config dir>/Slippi Launcher/playback/`, a
    `Slippi_Playback*AppImage` (or `*dolphin-emu`) on Linux, `*Dolphin.exe` on Windows, `Slippi Dolphin.app` on macOS.
    The Launcher's own playback user folder (`~/.config/SlippiPlayback`, `…\playback\User` on Windows) seeds ours
    once (`Dolphin.ini`, `GFX.ini`), so the user's graphics choices carry over; the owner's machine has none.
  - The ISO comes from `Settings::iso_path`, else from the Launcher's `Settings` (`isoPath`), **read again on every
    check**. `iso.rs`: header (plain ISO/GCM, CISO; GCZ accepted unchecked; RVZ/WIA refused: Ishiiruka can't read
    them), then MD5 against `0e63d4223b01d9aba596259dc155a174` (the owner's ISO matches). Hashes are cached per
    (path, size, mtime) for the service's lifetime; checks only run while the Dolphin window is open or on Open.
  - `userdir.rs` keeps `<data dir>/dolphin/user` and writes per-profile keys with `ini.rs` (keeps everything else):
    `Profile::Watch` (6.1) and `Profile::Dump` (R1's keys, for 6.2). `comm.rs` writes comm files atomically
    (falls back to a plain write if Windows refuses the rename). `launch.rs` builds `-u <dir> -b -e <iso> -i <comm>`
    (+ `--cout --output-directory -o` for dumps), starts Dolphin in its own process group, and strips our own
    AppImage's variables from its environment (Launcher's `sanitizeAppImageEnv`, needed once 8.1 ships an AppImage).
  - `service.rs` (`svr_dolphin::run`, thread `svc-dolphin`): `DolphinCommand::{Check, Open}` →
    `DolphinEvent::{Status, Opened, OpenFailed}` (new in `crates/core/src/msg.rs`, additive). Queued Opens collapse to
    the last one. **For 6.2:** stdout is piped only for dumps; reuse `LaunchSpec` with `dump: Some(..)` and
    `Profile::Dump`, and keep render Dolphins separate from the watch one.
  - App: top bar "Dolphin" button → `app/dolphin.rs` window (status of both, Choose… / Use Slippi Launcher's), and
    "Open in Dolphin" while a replay tab is shown (pauses that tab, opens at its frame on screen; adapted to 2.6's
    `OpenTabs` when main was merged in). A missing or wrong
    ISO opens the window with a note; once the chosen ISO checks out, the open is retried. Outside `Touches`:
    `main.rs`, `services/`, `app/`, `library/settings` (`background` made `pub(crate)`), `crates/core/src/msg.rs`.
  - Checked on Linux with the real playback Dolphin 3.7.0 and the owner's ISO through
    `cargo run -p svr-dolphin --example open -- <slp> 1000 300 <iso>` in a nested KWin: Dolphin started at frame 1000
    (in-game timer 7:38 ten seconds later) and the rewrite jumped it back (7:48). The app's button itself was only
    tested headless (no Xvfb/xdotool on this machine). **Windows not tested** (paths from the Launcher's source).
  - Screenshots of a nested session: the rootless Xwayland root window is black; grab each window with
    `ffmpeg -f x11grab -window_id <id>` (ids from `xprop -root _NET_CLIENT_LIST`). ImageMagick here has no X11.
- **2026-12-08 · 5.0** — Stats library: `svr_analysis::stats` (`crates/analysis/src/stats/`).
  - Use: `stats::compute(&stats::Game::from_replay(&replay))` → `Stats` (stocks, conversions with `opening_type`,
    combos, action counts, overall with ratios). Serde gives slippi-js's JSON names (camelCase, `"neutral-win"`, …),
    so it can be cached as JSON (5.1 caches by replay hash). An 8-minute game takes ~10 ms in release (5 ms
    extracting frames, 4 ms computing): fine on the background thread 1.4/5.1 will use, too slow for the UI thread.
  - It's a faithful port, quirks included, so numbers match Slippi Launcher: e.g. `conversionCount` counts conversions
    on *every* other player; `isInControl` excludes jab 1; an end frame of 0 isn't a counter-attack (JS falsiness);
    a hit is a new move when the attacker's state differs from the one on the frame *before* the last hit; a boost
    grab takes a dash attack back (`attackCount.dash` can drop); stick thresholds compare the f32 stick values in f64
    (0.2875f32 < 0.2875). Don't "fix" these without a decision-log row; 5.1 may build its own, saner measures.
  - 1v1 only for stocks/conversions/combos/actions (slippi-js's `getSinglesPlayerPermutationsFromSettings`);
    `overall` has every player. Nana is ignored (leader only), as in slippi-js. Target-test/home-run stats
    (`getStadiumStats`) aren't ported: nothing in the plan needs them.
  - Tests: `every_stat_matches_slippi_js` compares every field with `test/fixtures/expected/stats/*.json` on the 8
    fixtures slippi-js reads frame numbers from correctly (all of them except `broken-peppi-panic`, where it reads
    garbage frame numbers). On replays without a Game End the test cuts the game where slippi-js stopped
    (`_lastProcessedFrame`, recorded by the script) and uses slippi-js's `lastFrame`; deliberate differences:
    we use every complete frame (decision log), and our `lastFrame` is the last *complete* frame (slippi-js counts a
    half-written frame on `broken-corrupt-unknown-event`: 429 vs our 428). Hand-built games cover what the fixtures
    don't (wavedash/waveland, edge cancels, Game & Watch/Peach ids, trades, kills and stocks).
  - Regenerate the reference: `cd tools/slippi-js-reference && npm install`, then from the repo root
    `node tools/slippi-js-reference/stats.mjs test/fixtures/expected/stats test/fixtures/*.slp`.
  - The fixtures are mostly Jigglypuff and have few techs, edge cancels or command grabs. A larger check against
    slippi-js on a real library is worth doing on the main machine (no replays on this one): run the script on a
    folder and compare like the test does.
  - Outside Touches: `test/fixtures/expected/stats/` (reference output, next to the existing
    `slippi-js-summary.json`) and a line in `test/fixtures/README.md`. `crates/analysis` now depends on
    `svr-replay` (for `Game::from_replay`), `svr-core` and `serde`.
- **2026-12-08 · R2** — [Report](docs/research/R2-2d-renderer-assets.md); test scripts in `docs/research/R2-test/`.
  - Never commit anything from the ISO or Slippi Lab's zips; fixtures stay anonymized `.slp` only.
  - melee-3d-viewer's `embed.html` only posts messages to a **parent** window: frame it from a host page.
  - Headless Chromium defaults to SwiftShader (125 s per load); pass `--use-gl=angle --use-angle=gl-egl --ignore-gpu-blocklist`.
  - In-page capture needs `preserveDrawingBuffer: true` (`src/render3d/renderer.ts:744` at `d58321c`) or a hook after the draw.
  - Ambient stage particles differ by ~0.5 % of pixels between jumping and playing to a frame; everything else is identical.
- **2026-12-08 · R3** — [Report](docs/research/R3-takeover.md); export check in `docs/research/R3-test/` (standalone
  crate: `cargo run -- <replay.slp>` exports every 37 frames and measures how far `tm_replay` moves back).
  - No TM-CE source was read (its README forbids LLM use); only its README and release list.
  - `tm_replay` / `slp_parser` revisions used: `fe4063c` / `f18c533`. Both are git-only (not on crates.io).
  - Not done: importing the `.gci` in TM-CE (needs the TM-CE ISO and menu input; no input tool on this machine), and
    any stage B experiment.
  - Asked the owner on PR #23 (2026-12-08): may we ship `tm_replay`'s blobs (default until answered: no, see the
    decision log), and what is their current take-over workflow (R3 §2)?
- **2026-12-08 · 3.4** — Marker actions in `crates/app/src/viewer/markers/actions/` (`MarkerRuntime`, pure, tested against
  the real `PlaybackController` with a hand-moved clock) and its editor section (`actions/ui.rs`, in the marker editor).
  - The tab calls `poll` (auto-resume) before `tick`, then `handle(pb, events, markers)` with all of the tick's events.
    Only `Crossed` fires actions; a `FrameChanged` not right after a `Crossed` is a jump and drops what actions did to
    layers and a pending auto-resume (so does the user playing or pausing themselves, for the auto-resume).
  - A tick that crosses several markers runs them in frame order and stops at the first pause; the later ones fire
    on the next crossing. A pause **seeks back to the marker's exact frame** (at 2× playback overshoots by a frame
    or two), and the tab ticks once more so the source shows that frame. Playing on from a marker never re-fires it
    (`Crossed` excludes `from`); a marker on the very first frame never fires.
  - Show / hide layer: `Scene::forced` (id, on), last entry wins, checked after the eye and the view, before the rule
    (see the decision log). `Scene::bind_to` is the marker paused on when binding is on; the overlay then draws into a
    layer bound to it `until: Resume` (the active one, else the top one shown, else a new "Drawing @ <label>").
    `VisibleUntil::Resume` is still "paused exactly on the marker" (3.2), which a pause action makes exact.
  - Outside `Touches`: `overlay/layers/mod.rs` (`Scene` fields, `marker_layer`, `bound_until_resume`), `overlay/mod.rs`
    (bound drawing, toolbar hint; `Overlay::layers()` is no longer test-only), `markers/ui.rs` (editor section, action
    summary in the list's hover), `viewer/tab/` (wiring, switches), `keybinds/commands.rs` (`marker.bindDrawings`, `B`).
    No change to `crates/core`: `MarkerAction` already had everything.
  - **For 3.5:** `MarkerRuntime::armed`/`set_armed` is the presentation mode's "markers armed"; `resume_in` gives the
    time until an auto-resume (the tab repaints after it). **For 4.1:** armed and binding are per-tab switches that
    could be saved with the tab; the runtime state (`forced`, auto-resume) must not be.
  - Checked in the real app (nested `kwin_wayland --virtual`, `--screenshot`, a temporary seeding patch, reverted): the
    editor's action rows, the side-panel switches and the draw toolbar's binding hint. Playing through markers was
    driven only by the tests (headless egui tab tests with the real clock, and the runtime tests).
- **2026-12-08 · 3.5** — Presentation mode: `viewer/tab/present.rs` (pure `caption` and `target`, caption painting) and
  `ViewerTab::presenting` / `set_presenting` (`presenting: Option<bool>` remembers whether actions were on before).
  - `←` / `→` in presentation call `MarkerRuntime::arrive` (3.4's runtime): drop what actions did, seek, pause, run the
    marker's show / hide / speed actions and its auto-resume. So going back to a marker shows what playing to it
    showed. This is a deliberate exception to "seeks never fire actions": it only happens on these keys.
  - Outside `Touches`: `main.rs` (the bars and the app's windows hide while the shown tab presents, like fullscreen),
    `keybinds/commands.rs` (`viewer.presentation` is available now), `markers/actions/` (`arrive`).
  - The headless tab tests send key presses without releases (`key()`); egui ignores clicks while a key is held, so
    a test that clicks after keys must release them (see `presentation_walks_through_markers_with_space_and_arrows`).
  - **For 4.1:** "Notes as captions" is per tab (`captions`) and could be saved with it.
  - Checked in the real app (nested `kwin_wayland --virtual`, `--screenshot`, a temporary seeding patch, reverted): bars,
    side panel and windows gone, markers-only timeline, "Presenting · Esc to leave", the caption. Walking through
    was driven only by the headless tab test (real keys, real clock).
- **2026-12-08 · 6.6 (in progress)** — Rust port of melee-3d-viewer's renderer started; branch `step/6.6-3d-port`, not merged.
  - **Done:** `crates/render3d` (`svr-render3d`, `forbid(unsafe_code)`). `iso.rs`: disc header + FST, NTSC 1.02 check,
    `Disc::read_path` (case-insensitive) straight from the image, `extract_all` (streamed; `MvOmake15.mth` is ~490 MB, so
    don't read files whole for extraction), `GameFiles` (ISO or extracted folder; `GameFiles::from_env()` reads
    `SVR_MELEE_ISO`). Checked on the owner's ISO: 1,209 files (the R2 Python script reported 1,001 because it flattens
    folders); every root file byte-identical to the Python extraction. `examples/extract_iso.rs` lists/extracts.
  - **Milestone 2 (done, see the next entry):**
    `hsd/archive.rs` (header, relocations, publics/externs, bounds-checked reads, `ptr` = pointer only if relocated),
    `hsd/scene.rs` (JObj tree with instance copies and splines, DObj, MObj, TObj, Image, Tlut, TEV/PE descs, PObj with
    vertex descriptors and envelopes; loop and depth guards), `gx/dlist.rs` (`decode_pobj`: GX display list → triangles,
    ported from `hsd.ts` `decodePObj`). No fuzz test over `load_joint` yet.
  - **Next:** run `load_joint` + `decode_pobj` over `GrIz.dat` (`map_head` +0x08 = parts array, 0x34 bytes each, first
    word = root JObj; `grGroundParam` +0 = stage scale) and log counts; add a garbage/truncation test for `load_joint`;
    then the GL side. Port `decodeImage` (hsd.ts, right after `decodePObj`) for milestone 4; skinning is
    `skeleton.ts` (`setupNode`, `matrices`, `envelopeNodeMtx`); keyframes are `decodeKeys`/`sample`/`loadFigaTree` in `hsd.ts`.
  - **GL plan:** glow's API is all `unsafe fn`, so drawing goes in a second package `svr-render3d-gl` at
    `crates/render3d/gl/` (add it to the workspace `members`, as the decision log says); the parsers stay unsafe-free.
    GPU skinning: up to 10 `mat4` per drawable, per-vertex matrix slot = `Mesh::mtx`.
  - **Gotchas:** melee-3d-viewer's math emulates the GameCube bit for bit (fused multiply-adds, Gekko estimate tables,
    the game's own `sinf`); the port uses plain `f32` and `mul_add`, so results can differ in the last bits. GX `Mtx` is
    3x4 row-major (`m[r*4+c]`, translation in column 3). Don't port `item-animations.generated.ts`, `public/gx/`, or
    anything from the decomp; `fx/gamemath.ts` and `camera.ts` describe themselves as written from the decomp, so keep
    the camera our own (a static fit of the stage's camera range is enough for now).
  - `THIRD_PARTY_NOTICES` in `crates/render3d/` holds melee-3d-viewer's, noclip's and HSDLib's MIT notices.
- **2026-12-08 · 6.6 milestone 2 (done)** — the readers run on real stage files.
  - `stage.rs`: `StageFile::parse` reads `grGroundParam` +0 (scale) and every `map_head` part (+0x08 array, +0x0c
    count, 0x34 bytes an entry, +0 root JObj). Which parts a match shows is the stage's code (melee-3d-viewer's
    `STAGES` table is written from the decomp), so it is **not** ported: all parts are loaded and the caller picks.
  - Real files: `stage::tests::real_stages_when_available` loads GrIz, GrPs, GrSt, GrOp, GrNBa, GrNLa and decodes every
    mesh (0 errors; GrIz 197 meshes / 9.8k triangles; GrOp is genuinely low-poly, 362). It passes with a skip note when
    `SVR_MELEE_ISO` is unset. `examples/dump_dat.rs` prints per-part counts for any stage file.
  - Every struct start taken from the file is checked to have the struct's size after it (`*_SIZE` in `scene.rs`), so
    offset arithmetic can't overflow. Fuzz-style tests: `hsd::scene::tests::{truncated_models_never_panic,
    damaged_models_never_panic, random_bytes_never_panic, loops_and_bad_offsets_are_errors}`.
  - **Modified disc images** (e.g. "Diet Melee", files removed or replaced): the GALE01 rev 2 check stays as it is.
    Every game file goes through `StageFile::load`-style loaders that return `svr_render3d::LoadError` naming the
    file: `Missing` (not on the disc/in the folder), `Read`, or `Damaged` (not the file expected). Nothing assumes a
    file exists. New loaders (fighters, effects) should follow the same pattern.
- **2026-12-08 · 6.6 milestone 3 (done)** — untextured stages drawn with glow in an eframe window.
  - `svr-render3d`: `pose.rs` (bind-pose joint matrices, instance copies), `model.rs` (`world_meshes`: PObjs in world
    space; rigid, shared-vertex second joint, envelopes with the node matrix, as `skeleton.ts` does; `Cull` from PObj
    flags; `Material` colours), `camera.rs` (our own: `Bounds::focus` picks the meshes no bigger than 4x the median mesh,
    so sky domes and tunnels don't shrink the stage; `Camera::framing`, orbit/zoom; own `look_at`/`perspective`, as
    glam 0.34 moved its camera functions), `StageFile::bind_meshes`.
  - `svr-render3d-gl` (`crates/render3d/gl/`, in the workspace members): `StageRenderer` (one VAO per mesh, opaque then
    see-through without depth writes, GX culling with clockwise front faces, two-sided Lambert light). Unsafe only
    around glow calls, each with a SAFETY note. `examples/stage_view.rs`: `egui_glow::CallbackFn` in a `PaintCallback`,
    `--parts`, `--yaw`, `--screenshot <out.ppm>`; drag turns, scroll zooms.
  - Checked under `kwin_wayland --virtual` on FoD, Battlefield, FD, Stadium, Yoshi's, Dream Land (screenshots kept
    outside the repo). Yoshi's and Dream Land are mostly flat textured cards, so they read as grey boxes until
    textures land; their backdrop parts (GrSt 1, GrOp 3) cover the view without `--parts`.
  - Gotchas: eframe draws a window nobody looks at only once; the example sends `RequestPaintWhileHidden` while taking a
    screenshot. Needs `depth_buffer: 24` in `NativeOptions` (the app will need it too). egui_glow restores its own
    state after a callback, but not `depth_mask`/`front_face`, which `paint` resets.
  - Not yet: billboards (need the view), HSD's parent-scale compensation, which parts a match shows (game logic; the
    caller picks), textures, TEV, lights, fog.
- **2026-12-08 · 6.6 milestone 4 (done)** — textured stages.
  - `gx/texture.rs` `decode_image` (port of `decodeImage`, bounds-checked: the image's whole block data and palette
    must fit, sides ≤ 1024). Every texture of the six stages decodes (`real_stages_when_available`).
  - `model.rs`: `Textures` (each image + palette decoded once), `TexUse` on `WorldMesh` (the first colour-map TObj on
    TEX0/TEX1), UVs baked through the TObj's transform. That transform follows **HSDLib's `LiveTObj.MakeMatrix`**
    (MIT): `(uv - translate) * repeat / scale`, plus one repeat on T when T mirrors; rotation left out (no stage TObj
    has one). melee-3d-viewer's version is in `gxmath.ts` (decomp-derived), so it was not used.
  - `svr-render3d-gl`: one GL texture per (image, wraps, filter), mipmapped; the shader does colour maps 3 (blend by
    the TObj's factor), 5 (replace), else modulate, and the alpha map multiplies alpha; opaque meshes drop fragments
    with alpha < 0.5 (cut-outs like leaves and clouds).
  - Checked on all six stages under `kwin_wayland --virtual` (screenshots kept outside the repo). Still missing:
    TEV / multi-texture, the stages' own lights and fog, render-mode details (Final Destination's edge lines show
    magenta), which parts a match shows (Yoshi's backdrop part 1 sits in front without `--parts 2,3`).
- **2026-12-08 · 6.6 milestone 5 (done, with one gap)** — fighter models in the bind pose.
  - `fighter.rs`: `FighterModel::load` (root = the public ending `_Share_joint`), `bind_meshes`. Envelope skinning
    (`model.rs`) gives correct T-poses for Fox, Mario, Popo (checked visually); `real_fighters_when_available` loads
    PlFx/PlMr/PlPp/PlKb Nr and poses every mesh (all finite). `stage_view --model PlFxNr.dat` shows one.
  - **Gap:** every DObj is drawn. Which meshes the game shows (high/low detail, Kirby's copy hats, Popo's hammer,
    hand variants) is in the fighter's `PlXx.dat` data (its model-part tables), whose meaning comes from the game's
    code; not read yet. Ask the owner before porting melee-3d-viewer's `fighter.ts` handling of it.
  - Next (milestone 6): `decodeKeys`/`sample`/`loadFigaTree` in `hsd.ts` (noclip-derived, MIT) for figatree tracks,
    then posing from a replay's action state + frame through `crates/replay`. The action-state → animation mapping
    is the open provenance question (the fighter data's action table is file data; its use is game logic).
- **2026-12-08 · 6.6 milestone 5 gap closed** — fighter mesh visibility.
  - `FighterData` (`fighter.rs`) reads `PlXx.dat`'s `ftData*` root +0x08 (model lookup tables) as HSDLib describes it;
    `Visibility::hidden()` gives the DObjs hidden by default (HSDLib's `ResetModelState`). DObj indices are preorder over
    joints, each joint's DObj list in order (= `JointTree::dobjs`). Kirby's 7 hat options: only the first shows now.
    Popo's hammer stays: the Ice Climbers always hold it. `stage_view --model` applies it (`--all-meshes` to compare).
  - `Archive::extent(at)`: a structure's size up to the next pointer target, as HSDLib sizes unsized arrays.
  - `hsd::archive::tests::fuzz(builder, read)`: shared truncate/damage/random-bytes test harness for new readers.
  - `model.rs`: `PreparedModel` decodes the visible meshes once; `pose(tree, world)` re-skins them (for animation).
- **2026-12-08 · 6.6 milestone 6, playback part (done)** — figatree animations play.
  - `anim.rs` (from HSDLib's description, not melee-3d-viewer): `decode_keys` (packed runs: op in the low 4 bits, count-1
    above; values **little-endian** in float/s16/u16/s8/u8 over 2^n), `sample` (constant, linear, Hermite with per-frame
    slopes, slope-only and value-only keys; the key that starts a segment picks its interpolation), `FigaTree::parse`
    (+8 frame count, +0xC per-joint track counts ended by 0xFF, +0x10 tracks of 0xC: length, start frame, type, value
    and slope formats, data), `FigaTree::pose` → `Srt` per joint, `AnimationFile::parse` (`PlXxAJ.dat` = archives one
    after another on 32-byte boundaries, names `..._ACTION_<Name>_figatree`).
  - A track's start frame moves its clock forward (`sample(frame + start)`); checked by `real_animations_when_available`:
    looping animations (Wait1, Run, Dash, …) of Fox, Mario, Kirby, Popo meet at the loop point only with that sign.
  - `pose::pose(tree, srt, root)` (bind pose = rest values), `FighterModel::{prepare, posed}`,
    `StageRenderer::update_vertices` (CPU skinning; vertex buffers re-filled each frame).
  - `stage_view PlFxNr.dat --anim Wait1` (or `Dash`) loops it; `--delay <ms>` times the screenshot. Checked on Wait1 and
    Dash (screenshots outside the repo).
- **2026-12-08 · 6.6 milestone 6/7 stepping stone (done)** — a replay in 3D, dev example.
  - `actions.rs`: `ACTION_NAMES` (0–340, the Slippi spec's sheet as Slippi Lab's MIT `actionNameById` has them;
    credited in `THIRD_PARTY_NOTICES`), `animation_for(anims, state)` = same name, or name + `1` (`Wait` → `Wait1`).
    Nothing else: no aliases, no decomp tables.
  - **Unmapped common states** (Fox, Falco, Marth, Puff, Falcon, Sheik checked by `unmapped_states_when_available`,
    173–187 of 341 each): the deaths/respawn (0–13), `KneeBend` (jumpsquat), `LandingFallSpecial`, `RunDirect`,
    `Attack13`, the `AttackS4*` angles (the files have `AttackS4` only) and for some `AttackS3*`/`Attack100*`,
    `GuardSetOff` (shield stun), `GuardReflect`, `Escape` (spot dodge), `DownSpot{U,D}`, `CatchPull`, `CatchDashPull`,
    `CaptureNeck/Foot`, `ReboundStop`, `Thrown*` (the throws' victims: those animations are in the thrower's file),
    `AppealR/L`, all item-specific states, and every character-specific state (341+). They fall back to the Wait
    state's animation (the Fall state's in the air). Each would need a game-logic rule, so they wait for the owner.
  - `fighter.rs`: `character_code(external id)`, `NANA` (`PlNn*`; her own AJ file only has specials, so Popo's
    animations are appended), `FighterAssets::load(files, code)` (model, data, AJ, prepared meshes, model scale from
    the common attributes +0x8C as HSDLib names it), `FighterAssets::pose(state, frame, airborne, place)`.
  - `stage::stage_file(id)` for the six legal stages; `camera::follow(frames)` (fighters' box, averaged over the last
    20 frames, so the camera is a pure function of the frame); `Frame::clear_depth` so several renderers share a picture.
  - `examples/replay_view.rs` (svr-render3d-gl): reads the `.slp` through `svr-replay`, draws stage + every character
    (Nana too), pose per frame from position, facing, action state, state age − 1 (looping past the end); play/pause,
    frame slider, drag/scroll. `SVR_MELEE_ISO=… cargo run -p svr-render3d-gl --example replay_view -- <replay.slp>`.
    Checked on `test/fixtures/lras-fod-fox-puff-v3.19.0.slp` (screenshots outside the repo).
  - Rough edges: Puff's jumps are character-specific states (bind-pose-ish Wait); no root motion handling (TransN);
    the camera's pitch shows a lot of FoD's floor; stage parts all drawn (FoD trees in front); no items, effects,
    stage animation, colours (costume 0 only), shield bubble, hitlag shake.
- **2026-12-08 · 6.6 in-app 3D view (first version)** — `crates/app/src/viewer/sources/threed/`.
  - `ThreeDSource::open(iso, &GameFrames, wake)` reads the disc and builds the scene (stage meshes, `FighterAssets` per
    character, Nana included) on a `threed-load` thread; `paint(ui, rect, game, frame)` poses each character on the UI
    thread (CPU skinning) and hands the meshes to an `egui_glow::CallbackFn`, which makes the renderers on its first
    run (GL uploads only there) and then only refills vertex buffers. Camera: `camera::follow` over the last 20 frames
    (a pure function of the frame), right-drag turns, the wheel zooms.
  - `ViewerTab`: `show_3d`, `three`, `iso` (set by the app from the settings each frame), `paint_3d` falls back to the
    2D view when off, without a disc, or when the disc fails (`three_d_switch` says why in the side panel).
    `--3d` turns it on from the command line; `--screenshot` waits for the 3D load. `NativeOptions::depth_buffer: 24`.
  - Checked in the real app (nested `kwin_wayland --virtual`, scratch HOME, `SVR_MELEE_ISO`) on the FoD, FD, Stadium,
    Dream Land and doubles fixtures; screenshots kept outside the repo.
  - `main` (PRs #19–#26) was merged into the branch on the owner's request (merge commit, no rebase).
  - Missing / wrong: GL objects of a closed tab aren't freed (no GL context in `Drop`); costume colours (always `Nr`);
    shields, items, projectiles, effects, stage animations, TEV and the stage's lights and fog; FD's edge lines magenta;
    unmapped action states (above) show the Wait/Fall animation; no root-motion handling; Ganondorf shows his sword
    (default visibility); not tested on Windows.
- **2026-12-08 · 1.4** — Details panel in `crates/app/src/library/details/`: a right-hand panel in the library for the
  selected replay.
  - `model.rs` is the pure, tested part: `Details::new(&Stats, ports)` formats every number once (sections of
    `StatRow`s, one value per player) and builds the `StockLoss` list (who, when, percent, `Kill::By { move_name, … }`
    or `Kill::SelfDestruct`, blast-zone `Direction`, `jump_to`). `every_number_matches_slippi_js` builds `Details`
    from our stats and from slippi-js's reference JSON (`test/fixtures/expected/stats/`) on the 8 fixtures and
    compares them, so the panel shows exactly what slippi-js's numbers would.
  - `mod.rs`: one `details` thread, started on first use, that works only on the **latest** request (arrowing
    through the list doesn't queue every replay passed); stats panics are caught. Results are cached in memory by
    path + size + mtime (64 entries). The 8-minute fixture takes 93 ms from reading the file to the finished numbers
    in a release build ("Computed in … ms" under the table).
  - Stock rows are links: `DetailsAction::Open { path, frame }` → `OpenTabs::open(ctx, path, Some(frame))`, which now
    also **moves an already open tab** to that frame (paused, `ViewerTab::seek`); `open(…, None)` still leaves it
    where it was.
  - **For 5.1:** the event summary isn't there yet. Add it as another `Section` (or its own list) in `Details::new`
    from 5.1's output, and compute it in the same worker (`compute` in `mod.rs`). 5.1's results could share this
    cache or replace it with its hash-keyed one.
  - The default proportional font has no arrow glyphs (the monospace one does): the blast-zone arrow is drawn in
    monospace (`fonts_have_the_glyphs` checks it).
  - Outside `Touches`: `svr_core::melee::move_name` (additive: slippi-js 9.1.3 `moves.json`), `svr-analysis` added
    to the app's dependencies, `main.rs` (the panel), `app/tabs/mod.rs` (`open` seeks an open tab),
    `viewer/tab/mod.rs` (`seek`).
  - Checked in the real app (Xvfb, release build, the fixtures as the library): stats and stock list for 1v1,
    doubles (inputs only, with the 1v1 note), unfinished replays (note on where the stats stop), the hover text, and a
    click on a stock opening the viewer paused 2 s before the kill; clicking and double-clicking in the list.
  - The panel is **always shown in the library** (a hint when nothing is selected): when it only appeared on the
    first selection, the filter bar wrapped and the list moved down a row under the pointer, so the second click of
    a double-click could open a different replay.
- **2026-12-09 · 6.6 animation coverage** — branch `step/6.6-3d-anim` (from `step/6.6-3d-port`).
  - `motion.rs`: `MotionTables::{from_dol, load}` reads the common motion-state table (341 states) and the 27
    per-fighter tables (Nana's `Nn` is her own) from `main.dol` (`GameFiles::read_dol`): DOL sections from the header,
    0x20-byte entries (HSDLib `MEX_MoveLogic`, first word = action-table index, `-1` = none). Addresses and counts
    (`COMMON_TABLE`, `FIGHTER_TABLES`) are melee-3d-viewer `dol.ts`'s (possibly decomp-informed; see the decision log).
    A disc whose state 0/1 aren't `-1` is "not 1.02" and falls back to name matching.
  - `actions.rs`: `ActionTable::parse(archive, ftData root)` (+0x0C, 0x18-byte `SBM_FighterAction` entries, the
    count from `Archive::extent`), `ActionMap::build(code, motion, anims, sources)` → per state `StateAnimation
    { animation, flags }` (`AnimationFile::index_at`/`Animation::offset` joins the entry's AJ offset to the parsed
    animation). Nana: her own table first, then Popo's at the same index with Popo's animations. The victim side of
    a throw (`PlyTaro_Share_ACTION_T<Fighter>Throw…`) counts as unmapped. `stand_in(state)` = `CaptureWaitHi` for
    `Thrown*`/`Shouldered*`/`Capture*`. Name matching (`animation_for`) remains when the map is empty.
  - `FighterAssets::load` reads the DOL once per fighter; `load_with(files, code, Some(&motion))` reuses tables.
    `pose` clamps the frame (no wrap), zeroes `TransN` for `ROOT_MOTION` entries. Callers (app `threed/mod.rs`,
    `replay_view.rs`) pass `state_age` (no `− 1`).
  - Coverage (`coverage_when_available` prints it per fighter): before, by name, 4318 of 9207 common states
    (27 fighters × 341, ~160 each) and 0 specials; now 6942 of 9207 common (252–264 each) and 861 of 882 specials.
    Unmapped with an index (the entry has no animation): angles/jabs the fighter doesn't have (`AttackS4Hi`,
    `Attack13`, `Attack100*`; never entered), one of `DownSpotU/D`, `CaptureNeck/Foot`, the throw victims and
    character captures (stand-in), Kirby/Puff `JumpAerialF/B` (they use their own states). States with index `-1`
    (deaths, `Sleep`, `Rebirth`, …) fall back to Wait/Fall; melee-3d-viewer keeps the previous pose there.
  - Ganondorf's sword was a bug: his data file's second high-detail group (the sword) has one option, so HSDLib's
    default shows it, but the game starts him without it (only his taunt shows it). `fighter::starting_parts(code)`
    (melee-3d-viewer `DEFAULT_PART`/`PEACH_PARTS`/`PICHU_PARTS`, costume 0) + `Visibility::hidden_from(start)` fix
    it for Ganondorf, Sheik, Roy, Game & Watch, Peach and Pichu; other costumes are the costume work's. `dump_actions` (svr-render3d example) prints a data file's
    action table.
  - Not done: the victim's retargeted throw animation (`parts.ts`, `PlCo.dat`), Kirby's copy hats (more tracks than
    joints), the `0x04000000` second root, keeping the previous pose for `-1` states.
- **2026-12-09 · 6.6 items** — Items and projectiles in the 3D view (branch `step/6.6-3d-items`).
  - `svr_replay::items` (`crates/replay/src/items.rs`): every 0x3B field as a plain `Item` (`misc` and the
    missile / turnip face / charge helpers, `owner`, `instance_id` as `Option`s for older replays),
    `items_in_row` and `Replay::items(frame)`. `examples/item_kinds.rs` lists the item types of replays
    (`ITEM_FRAME=n` prints one frame's items).
  - `svr_render3d::animjoint`: `HSD_AnimJoint` → `AOBJ` → `FOBJDesc` trees as a `FigaTree` (node i = joint i in
    preorder), with looping or clamping. `svr_render3d::item`: `Article` (HSDLib's `SBM_Article`), `source(kind)`
    (item id → `ItCo.dat` index or fighter article), `ItemModel::{srt, visible, pose}` and
    `ItemLibrary::load(files, kinds) -> (lib, skipped)`: a missing file or model is skipped and reported, never an
    error. `cargo test -p svr-render3d real_items -- --nocapture` with `SVR_MELEE_ISO` dumps every mapped article.
  - App: `twod/frames.rs` `ItemState` gained `state, state_age, facing, vel, spawn_id, misc` (read through
    `svr_replay::items`; the age counts frames in the same state by spawn id). `threed/items.rs` loads the models
    on the loader thread (opening the disc a second time, to keep `threed::load` unchanged), poses each frame's
    items (position, facing turn when the article's attributes say it turns, the article's scale, tilt along the
    velocity for arrows, thrown needles and the missile) and draws them with a pool of `StageRenderer`s per item
    type. `ThreeDSource::set_show_items` follows the side panel's switch (called in `tab/mod.rs` `paint_3d`).
  - Checked in screenshots: Falco's laser and blaster, Samus's missile and charge shot, Sheik's needles, Dr.
    Mario's pill, Mario's fireball, Peach's parasol, Game & Watch's turtle and parachute. Not checked (no replay):
    Link's and Young Link's items, Ness, Pikachu, Peach's turnip, Ice Climbers, Luigi, Mewtwo, Yoshi's egg, the
    common items. Game & Watch's other props draw but sit inside his own model, which shows all its props at
    once (fighter area), so they weren't judged.
  - Open: the state → animation identity is our own guess (see the decision log); the charge shot is drawn at
    full size whatever its charge (no public rule for the scale); the turnip's face and material animations
    (`HSD_MatAnimJoint`, texture swaps, colour flashes) aren't read; held items are drawn at the replay's item
    position, not attached to the hand joint (`SBM_ItemModel` +8 is read as `held_by` but unused); Kirby's copy
    items (0x82–0x99, in `PlKbCp*.dat`), Fox/Falco's illusion shadows, the capes, Disable, Toad's spores and
    the stage / Pokémon items have no model mapping and are logged as not drawn. Each new item instance compiles
    a `StageRenderer` (its own shader program); fine for a handful, could share one program later.
- **2026-12-09 · 6.6 fighter extras** — Costumes, shields, status visuals, transforms and the HUD in the 3D view
  (branch `step/6.6-3d-fighters`, merged with `step/6.6-3d-port` at 5774e3c).
  - `svr_render3d::costume` (index → `PlXx<Col>.dat`), `FighterAssets::load_costume[_with]`, `FighterData::{shield_size,
    shield_joint}` (joint unused, see the decision log), `Posed::joints`. `svr_render3d::status` (pure, tested: shield
    active and radius, tint, shake, respawn platform, team shade, port colours) and `svr_render3d::shapes` (own sphere and
    disc meshes). `src/fighter/gamewatch.rs`: G&W's outline shells and colour. `iso::env_iso()`: an empty
    `SVR_MELEE_ISO` counts as unset everywhere (tests and the app's disc fallback).
  - App: `twod/frames.rs` `PlayerTrack` gained `costume` and `shade`, `PlayerState` `flags`. `threed/fighters.rs`: the
    cast (every track's model in its costume; Zelda and Sheik both loaded when either starts, the one matching the
    frame's character drawn), posing, and `FighterGpu` (platforms and bodies with a tint uniform, then see-through
    shields). The HUD (2D `paint_hud`) is painted over the 3D view when its checkbox is on (`tab/mod.rs` `paint_3d`).
    `StageRenderer::paint_tinted` (`u_tint`, zero = no-op).
  - Checked in screenshots (`--3d --screenshot`): costumes (Fox lavender, Falcon white, the doubles fixture's team
    costumes), HUD, Game & Watch and Nana (`stage_view PlGwNr.dat --anim Wait1 --yaw 1.57`, `stage_view PlNnYe.dat`;
    `stage_view` now applies the starting parts and G&W's outline hiding like the app). Not checked visually (no
    replay): a Zelda ↔ Sheik transform (unit-tested model choice only), Ice Climbers in a replay, team shades.
  - Open: Kirby's copy hats (decision log); G&W's outline colour and thinness; the shield sits at the body's
    bounding-box centre, not a joint; the respawn platform is a disc, not the game's model; `cargo check --target
    x86_64-pc-windows-gnu` passes for `svr-render3d` (all targets) and `svr-render3d-gl` (lib); the crates that pull
    peppi (`lz4-sys`, `zstd-sys`) need a MinGW C toolchain, which this machine lacks, so the app wasn't checked for
    Windows. No `std::os::unix` outside `#[cfg(unix)]` tests; the GL shaders pick GLSL 330 core or 300 es.
- **2026-12-09 · 6.6 stages** — Stage materials, lighting, animation, camera framing (branch `step/6.6-3d-stage`, has
  `step/6.6-3d-port` with the anim and items work merged in).
  - `svr_render3d::hsd::{aobj, light}`: AnimJoint / MatAnimJoint / TexAnim sets (`load_anim_joint`,
    `load_mat_anim_joint`, `AObj::clock/values`), lights and fog; `stage.rs` reads each part's anim sets (GOBJ +0x04),
    mat anim sets (+0x08), lights (+0x18), fog (+0x1c) and the general points (`camera_limits()`, `blast_zones()`).
    `examples/dump_dat.rs --materials` prints every DObj's material, TObjs and TEV.
  - `model.rs` `Material` carries everything the shader needs (colours, render mode, joint flags, PE, up to four
    `TexUse` with transform and TEV); `material.rs` applies MatAnims and builds a part's `Lighting`; the GL crate's
    `shader.rs` is HSDLib's viewer shaders in one program (`update_materials`, `set_groups`, `set_lighting`,
    `set_visible` on `StageRenderer`; a renderer without lighting uses `Frame::light`).
  - `stage_scene.rs`: `StageScene::new(file)` / `pose(frame, &StageEvents) -> StagePose` (meshes, visibility, lighting
    group per mesh). Joint tracks incl. PATH (our own spline formulas), NODE / BRANCH; FoD platform heights and Whispy
    blows from the replay (`svr_replay::stage_events`: events 0x3F–0x41 with `fod_height`, `whispy_at`,
    `stadium_at`); FD's magenta placeholder trims drawn pale violet. Decisions in the log (2026-12-09 rows).
  - App: `threed/mod.rs` poses the stage each shown frame on the UI thread (cheap) and hands it to the paint callback;
    `threed/cleanup.rs` frees a closed tab's GL objects at the next paint. `stage_view --frame <n>` shows a stage as
    `StageScene` poses it (used for Battlefield and Yoshi's Story, which have no fixture replay).
  - Checked in screenshots (not in git): all six stages in `stage_view --frame 600`; FD, FoD, Pokémon Stadium and
    Dream Land (incl. Whispy blowing both ways) in the app with the fixtures. FD's magenta is gone, FoD and Stadium
    frame the playable area.
  - Open: Pokémon Stadium's transformations aren't drawn (the events are read; the transformation models and which
    parts each shows are stage code, and no fixture reaches one); Stadium's big screen and FoD's pond reflection are
    images the game renders at run time and show as plain surfaces; FD's white corner triangles (GrNLa part 3,
    DObj 12, constant white, coplanar with the floor) are probably also coloured or hidden by stage code; FoD's
    foreground leaves still cover part of the view at some angles; Randall moves along its PATH spline, but its
    position wasn't compared with the game (no Yoshi's Story replay); every part plays its first animation set,
    so phases the game switches between (FD's and Dream Land's backgrounds) don't change.
- **2026-12-08 · 4.1** — Sessions: save, open, autosave and recovery.
  - Core: `svr_core::session` (`SCHEMA_VERSION` 1, `migrate` on a `serde_json::Value`, `read`/`write`, atomic
    `write_atomic`, `with_extension`, `name_from_path`). Additive fields (all `#[serde(default)]`):
    `ViewerTabState::custom_title`, `ViewState::display` (app-owned map), `SessionFile::active_tab`. A file from a
    newer schema is refused (`SessionError::TooNew`), never half-read. `the_written_json_is_stable` lists the v1
    keys: renaming one needs a migration block in `migrate`.
  - Hashes: `svr_indexer::hash` (`sha256_hex`, `Hasher::replay_ref`), cached in memory and in the library cache's
    new `hashes` table (`Cache::open_shared` opens it next to the indexer without the indexer's delete-and-recreate
    fallback; both connections have a 5 s busy timeout).
  - App: `session/state.rs` (pure: `TabDisplay` ⇄ the `display` map, `unsaved`, `tabs_closed`),
    `session/worker.rs` (the `sessions` thread: save with hashes, load, recovery file, recent list in
    `recent-sessions.json`, both in the data folder), `session/manager.rs` (`Sessions`: the Session menu in the top
    bar, Ctrl+S / Ctrl+Shift+S / Ctrl+O, the Library's "Sessions" section, the Save / Don't save / Cancel prompt,
    the recovery prompt, autosave, window title "• name – slippi-vod-review"), `session/tests.rs` (end to end with
    the real worker and files: save → restart → open restores every tab exactly; recovery; prompts).
  - `ViewerTab` (outside `Touches`, `viewer/tab/saved.rs`): `state()` / `from_state()`, `uuid()` (the tab's id in
    session files; a duplicate gets a new one), `is_unsaved()`, `mark_saved()`, `forget_saved()`. The saved speed is
    applied when the replay finishes loading. `Overlay::set_layers` and `Markers::from_list` (new markers are
    numbered after the highest "Marker N") are the only changes there.
  - `OpenTabs` (outside `Touches`): `session_tabs`, `replace`, `mark_saved`, `any_unsaved`; the tab bar shows a dot
    instead of the cross on unsaved tabs, closing one (or "Close other tabs" over unsaved ones) asks first, and its
    menu has "Save tab as session…" (`show_bar` now returns `TabRequest`s for the app).
  - `--session <file>` opens a session at start. `--screenshot` runs use a throwaway data folder, so they never show
    or touch the real recovery file.
  - **For 4.2:** check `ReplayRef`s in `Sessions::on_reply` (`Reply::Loaded`) before `OpenTabs::replace`, or in the
    worker's `Request::Load`. The worker's `fill_hashes` is where paths could be made relative to the session file
    when writing (and `session::read`'s caller where they're resolved). A tab whose replay is missing already keeps
    its hash and size (`TabSession::replay`) and shows the reader's error.
  - **For 5.2 / 6.4:** `enabled_event_types` is kept per tab (`TabSession::event_types`) and saved as it was read;
    5.2 should read and write it there. The source is always saved as `TwoD`; 6.4 should save the real one. Both
    already count as unsaved changes when they differ from the saved tab.
  - Known limit: two copies of the app running at once share one recovery file and recent list.
  - Test gotcha: egui can run a frame's closure twice (a discarded sizing pass, e.g. after a tab closes). Commands
    handed to a test frame must be taken once, as the app does with `pending_keys` (see `session/tests.rs`);
    otherwise Ctrl+W closes two tabs.
  - Checked in the real app (Xvfb, release build, a hand-written session of two fixtures): `--session` restores the
    name, frame, speed, follow camera, marker and drawing layer; M adds "Marker 2" and shows the dot and "•" in the
    menu and window title; Ctrl+S writes hashes and sizes and clears the dot; after a change, 30 s and `kill -9`, the
    next start offers the tabs back and Recover restores them (unsaved, in the same session); "New session" with
    unsaved changes asks, Save writes and clears the recovery file; a Recent entry in the Library opens it; a
    WM_DELETE_WINDOW close with unsaved changes is held back with the prompt and "Don't save" quits and leaves no
    recovery file. The file dialogs (Save As, Open, Save tab as session) weren't tried: Xvfb has no portal; the
    tests save and open without them.
- **2026-12-09 · 6.6 effects** — The game's effects in the 3D view (branch `step/6.6-3d-effects`, from
  `step/6.6-3d-port` at a3a74fe).
  - `svr_render3d::effects`: `EffectFile` reads an effect file (`EfCoData.dat`, the fighters' `Ef*Data.dat`) as
    HSDLib's `SBM_EffectTable` (particle bank, texture bank, models); `PreparedEffect::pose(age, place)` poses a model
    with its AnimJoint, MatAnimJoint and joint visibility tracks and gives meshes without a PE of their own the
    additive `ADDITIVE` PE. `effects::events`: `DeathKind` (by death state), `last_death`, `blast_place`,
    `DEATH_BLAST_MODEL`. Fuzz-style tests for the reader.
  - App: `threed/effects.rs` (`load` on the loader thread, `pose(lib, game, frame)`, `EffectGpu` pool of renderers
    per model, like the items); `threed/mod.rs` has a small hook (scene field, pending slot, paint after items).
  - Dev tools: `svr-render3d-gl --example effect_view [file] [--from i] [--count n] [--age a] [--materials] [--ages]`
    (contact sheet of an effect file's models; `--ages` prints each mesh's visibility and size per age without a
    window); `svr-replay --example fighter_events <slp> [from] [to]` (deaths, damage, hitlag, stock changes).
  - Effect models in `EfCoData.dat` by look (contact sheet, not yet tied to an occasion except 25): 1-3, 16-24
    dust/impact sprays, 7 crossed orange arcs, 11-14 shield-like spheres, 15 red/white swirl, 25/26 the blast (26 a
    half-size copy with frame count 0), 27-31 rock/shell debris, 33 green ring, 34 a yellow ring, 35 an electric
    bar, 36 a blue glow, 37 an ice block, 38 a white V spray, 43 a bubble, 44 a fire column, 45 a blue electric
    ring, 46 white streaks.
  - Checked against Dolphin (`dolphin_ref.sh`, FD fixture frames 2055-2085, 3297-3306, 5260-5267; side by side in
    the scratchpad, not in git): the blast's model, start frame, place and direction match; its dome is somewhat
    brighter than the game's. The camera differs (not this area).
  - **Not done, needs the owner's decision:** almost everything else the game shows as an effect is a particle
    generator (hit sparks, smoke and dust, the blast's port-coloured column, star, sparkles and smoke, launch smoke,
    shield hit sparks). HSDLib (MIT) has a particle system (`HSDRawViewer/Rendering/Renderers/ParticleSystem.cs`,
    `ParticleGenerator.cs`, `Particle.cs`, `HSDRaw/Tools/ParticleEncoding.cs`) that could be ported to run
    `EfCoData`'s generators. What no allowed source gives is which generator or model the game starts on which
    occasion (hit element and size, dash, landing, shield hit and break), where and turned how: that is the game's
    effect dispatch, which only melee-3d-viewer's decompilation-derived `fx/dispatch.ts`, `fx/contact.ts` and
    `fx/script.ts` contain. Options: identify each one by eye in Dolphin (slow, and the choice by element/size
    stays guesswork), accept those tables, or leave particles out. Sword trails (Marth, Roy, Link) likewise: their
    shape and colours are game code (melee-3d-viewer `fx/swordtrail.ts`, decompilation-derived).
- **2026-12-09 · 6.6 anim and item gaps** — branch `step/6.6-3d-anim2` (from `step/6.6-3d-port`).
  - `svr_render3d::thrown`: `PartMap` (PlCo.dat's named-part → joint table per internal character id, minus the
    parts a model leaves out), `Throws` (per state, the animation this fighter's throw plays on a victim) and
    `FighterAssets::pose_thrown(state, age, place, &thrower)`. App `threed/fighters.rs` `thrower()` picks the thrower
    (decision log). Checked against Dolphin: Falcon's down throw on Puff (`ko-fd-puff-falcon-v3.20.slp` 1432, 1440).
  - `svr_render3d::still`: states without an animation hide the fighter (`DeadDown/Left/Right/Up`, `Sleep`, `Entry`)
    or keep the pose of the latest animated frame (`EntryEnd`, `Bury`, the boss/Koopa captures, …); `FallF`/`FallB`
    keep the Fall fallback. Checked in Dolphin at frames -120, -70, 2080.
  - Compared with Dolphin (`ko-fd-puff-falcon-v3.20.slp` 702, 752, 808, 1055, 1110, 1620, 2500, 3940, 4540; pictures
    not in git): poses match. Differences outside animation: Puff's costume hat (her `Re`/`Bu`/`Gr`/`Ye` files have a
    second root, `PlyPurin<Col>Hat_TopN_joint`, the flower/bow/…, which we don't draw; the joint it follows is only
    known from a decompilation-citing melee-3d-viewer comment, so it needs the owner or an observation-based fit);
    the status tints (`status.rs`) tint Puff pale blue in Rest and other intangible frames, where the game shows no
    tint.
  - `CaptureWaitKirby` (inhaled) and `BarrelWait` keep the held pose; the game likely hides the fighter there, not
    checked (no replay).
  - Not done, needs the owner: Rollout's spin, the `0x04000000` second root and the held item's hand pose are only
    known from melee-3d-viewer files that cite the decompilation (`rollout.ts`, `fighter.ts applyAnim`,
    `itemhold.ts`, `parts.ts`). The charge shot's size per charge (replay misc byte 4 is the power; the scale rule
    isn't public), the turnip face and item MatAnims, Kirby's copy items and hats and item 0x38 (6 frames under FoD
    in `lras-fod-fox-puff-v3.19.0.slp`, off camera in Dolphin) have no replay on this machine to check against.
  - Entry: the game draws both fighters as a white glow while `EntryStart`/`EntryEnd` play; ours draws them plain
    (an effect, not an animation).
- **2026-12-09 · 6.6 stage polish** — branch `step/6.6-3d-stage2` (from `step/6.6-3d-port`).
  - Checked against the playback Dolphin (`dolphin_ref.sh`) at the same replay frames: FD, FoD, PS, DL (fixtures),
    Yoshi's Story and Battlefield (slippi-js test replays, used in place). Screenshots stay local.
  - FD's trims: the game shows them pure magenta in every background phase, so the file's colour is drawn as is
    (the pale-violet placeholder is gone). FD's white corner triangles are white in the game too.
  - `gl/src/shader.rs`: a GX colour channel's lit colour is clamped to 1 before it's multiplied in, and a
    vertex-coloured material takes the vertex colour as its material colour (Yoshi's Story no longer washed out).
  - `svr_render3d::stadium`: Pokémon Stadium's transformation fields (`GrPs1-4.dat`, loaded by
    `StageScene::stadium`, the app does it for stage 3) shown and moved from the replay's `0x41` events
    (`fields_at`; motion measured from recorded fighter heights, see the decision log). `stage_view --stadium
    <type>[:<scale>]` shows a field.
  - Follow camera's smallest box is 112 × 64 (close fighters about as big as in the game).
  - `--screenshot` waits for the clamped frame when `--frame` is past the replay's end (the doubles fixture ends
    at frame 53, so `--frame 600` timed out).
  - Open / needs the owner: FD's (and Battlefield's) background phases: FD switches from the galaxy to the grid
    around frame 1900–2100 in two replays but not by 2400 in a third (`finalizedFrame.slp`), so the switch isn't
    tied to the frame; what decides it can't be read from the replay. Stadium's big screen (what it shows is game
    code) and FoD's pond (a reflection the game renders at run time) are unchanged. Our app can't open slippi-js'
    `stadiumTransformations.slp` (v3.17; peppi: "failed to fill whole buffer"), so the transformations were
    checked in `stage_view` and by the recorded heights, not in the app. Rock (type 6) is `GrPs4.dat` by
    elimination (no replay here has one). The game's camera isn't ported: framing is close, not the same.
- **2026-12-09 · 4.2** — Missing-replay relinking and relative paths.
  - `crates/core/src/session/` (additive): `base_dir`, `portable_path` / `portable` (replays in or under the session's
    folder written relative, `/` on every OS), `resolve_path` / `resolve` (relative paths, either separator, against the
    file's folder). Tests for both directions and for moving a folder with its replays.
  - `crates/app/src/session/relink.rs` (new, worker thread): `check` (each tab of an opened or recovered session; relinks
    in place, returns `Check { relinked, unfound }`), `search` (again, plus replays the library just found), `locate`
    (the user's pick, and the other missing replays in its folder: same name first, then same-size files). Unfound
    replays say why: `Missing` or `Changed` (another file at the path).
  - Worker: `Save` writes `session::portable(file, path)` but replies with full paths; `Load` makes the path absolute,
    resolves, checks, and replies `Loaded { path, file, check }`; the recovery file is checked too
    (`Reply::Recovery { recovery, check }`). New `Request::Locate` / `Request::Search` → `Reply::Located` /
    `Reply::Searched`. Recovery files keep absolute paths.
  - `Sessions`: relinked tabs keep the file's replay as their saved state (`OpenTabs::saved_with_replay`), so they show
    the dot until saved; the "Missing replays" window (`missing_id()`, also under Session ▸ "Missing replays (N)…");
    `library_found(entries)` is called from `main.rs` for every `IndexEvent::Upserted` / `Reset` and searches quietly
    when an entry has the size of a missing replay.
  - The unsaved rule (`state::unsaved`) now also compares the replay's path (`TabContent::replay`).
  - Outside `Touches`, all small: `svr_indexer` `Cache::paths_with_size` / `paths_with_sha256` and
    `Hasher::candidates`; `ViewerTab::relinked` / `saved_with_replay` (`viewer/tab/saved.rs`); `OpenTabs::relink` /
    `saved_with_replay`; the `library_found` call in `main.rs`.
  - **For F.1:** an archive is the session file plus its replays under the same folder: copy them there and
    `session::portable` writes them relative; after extracting, `session::resolve` (done by `Request::Load`) finds them.
    No archive format or UI yet.
  - Known limits: a replay that is changed in place (same path, other contents) is only relinked if the original is
    found elsewhere; otherwise the user chooses "Keep this file" or Locate…. Files in folders the library doesn't index
    are only found next to the session file or with Locate….
  - Checked in the real app (Xvfb, debug build, a hand-written session of three replays with hashes): one replay
    renamed into the library folder, the session folder moved with a replay under it (relative path), one replay moved
    to a folder nothing knows. On start with `--session`: the relative one opened, the library one was relinked (when
    the session opened before the library's first scan had finished, "Search the library again" found it; the
    `library_found` hook now does that by itself), the third was listed in "Missing replays"; Ctrl+S wrote the new
    absolute path, `replays/b.slp` and kept the missing one's hash. Moving the missing replay into the library folder
    while the app ran relinked it within seconds (message, dot). The Locate… file dialog wasn't tried (no portal on
    Xvfb); `locate` is tested end to end without it.
- **2026-12-09 · 5.1** — Event detection: `svr_analysis::events` (`crates/analysis/src/events/`).
  - Use: `events::detect_replay(&replay, &settings.events)` → `Vec<GameEvent>` sorted by start frame, or
    `events::detect(&game, &stats, &thresholds)` when the stats are already computed. `EVENT_TYPES` is the registry
    (id, name, description, colour, enabled by default); `event_type(id)`, `default_enabled()` (stock taken, long
    punish, edgeguard, tech chase, shield break, self-destruct) for a new tab's `enabled_event_types`.
  - `events::Worker::start(notify)` runs detection on its own thread: `request(path, thresholds)`, results from
    `try_recv()` as `Done { path, thresholds, result: Ok((sha256, Arc<Vec<GameEvent>>)) }`. It hashes the file's bytes
    (same lower-case hex as the indexer) and keeps the last 32 results by hash + thresholds, so a renamed or moved
    replay isn't analysed again; panics in detection come back as errors. Not used by the app yet: 5.2 should start
    one (or share 1.4's details worker) and call `request` when a tab opens or the thresholds change.
  - What each type counts is in each module's doc and in the registry's descriptions. Constants that aren't settings:
    ledgehog window 60 frames, recovery needs a jump/recovery move or 30 frames offstage, shield-pressure gap 30
    frames, ledgedash within 20 frames of letting go, "below the stage" = 10 units under the surface.
  - Data added to `stats::Game` / `stats::Post` (additive, outside `events/`): `stage`, `airborne`, `jumps_left`,
    `shield`, `last_hit_by`. `crates/core`: `GameEvent` in `types.rs`; `EventThresholds` gains `tech_chase_frames`
    (60) and `shield_pressure_min_hits` (3), validated and sanitized like the others (old settings files keep loading).
    There is no settings UI for the thresholds yet.
  - Doubles: conversions (so punishes and openings) are 1v1 only, as in slippi-js; the other detectors work for any
    player count (the actor of a shield hit or grab is the closest opponent). Needs Slippi ≥ 2.0 for airborne/jumps:
    older replays get no edgeguards/recoveries, and their self-destructs are only judged from ledge holds.
  - Tests: hand-checked fixture frames (listed in `test/fixtures/README.md`) for stocks, self-destructs, edgeguards,
    recoveries, missed techs, ledge options, punishes, openings and the shield break; hand-built games for every
    detector, including tech chases, shield pressure, trades and ledgedashes, which no fixture has. Also checked by hand
    on 200 replays of the owner's library (not committed): no failures, ~58 ms per replay in release including reading;
    a tech chase (missed tech, dash attack 4 frames later), a Fox drill + shine shield pressure, a drop jump and a
    platform missed tech that slid off matched the frames. The 8-minute fixture takes 0.14 s from file to events.
  - `cargo run -p svr-analysis --example events -- <file.slp>…` prints every event of replays (handy for checking a
    detector on a new replay).
  - **For 1.4:** its event summary can now count `detect` results; compute them in the details worker next to the stats.
- **2026-12-09 · 5.2** — Event tracks: `crates/app/src/viewer/events/` (the plan said `timeline/tracks/events/`; it sits
  next to `viewer/markers/` because it also holds the side-panel section).
  - `TabEvents` (pure, tested): the user's choice (`None` = the settings' defaults), `combined`, and `Detection`
    (`Idle` / `Waiting` / `Ready(thresholds, events)` / `Failed`). `tracks(prefs, lead_in, first)` builds one track per
    shown type (`events.<id>`, label in the type's colour, rows kept even when empty) or one `events` track; items
    are ranges for events with an end, ticks otherwise, and seek `event_lead_in_frames` before the start (never
    before the first frame). Failed edgeguards are fainter.
  - `service.rs`: one `svr_analysis::events::Worker` for all tabs, started on first use; results kept by path for
    tabs to collect (`request` / `result`). The tab asks when its replay is loaded and again when the thresholds
    change, and rebuilds its event tracks only when the shown types, layout, events or lead-in change.
  - `ui.rs`: the side panel's "Events" section (replaces 2.3's placeholder): colour swatch + checkbox + count per
    type, "One track for all types", All / None / Defaults, "Save as default" (`EventsAction::SaveAsDefault`, taken
    by the app through `ViewerTab::take_default_events_request` and written to `Settings::default_event_types`).
  - The app hands each shown tab `EventPrefs::from_settings` (thresholds + defaults) every frame, like the ISO path.
  - Outside `Touches`, all small: `TrackItem::seek` / `seek_to` (a click can seek somewhere other than the start);
    `Settings::default_event_types` (core, `None` = the registry's defaults); `TabDisplay` gains `combined_events`
    and `no_event_types`; `viewer/tab/saved.rs` (the tab's event state in sessions); `main.rs` (prefs in, default
    request out); the registry's descriptions in `svr-analysis` reworded for the tooltips.
  - The tab test harness now waits for the events too, so the timeline's rows are final before it clicks.
  - The service keeps answers by path *and* thresholds (a few per replay): with one per path, an answer for other
    thresholds (a second tab, or a parallel test) hid the one a tab was waiting for, and it waited forever.
  - `SettingsCommand` allows `clippy::large_enum_variant`: `Settings` passed 200 bytes on Windows (bigger paths)
    with `default_event_types`; boxing `Update` would have changed core's API.
  - Checked in the real app (Xvfb, release, the FD fixture): the default rows with the 5.1 events, the tooltip
    "Falcon edgeguards Puff — success, 1 hit, 16%", clicking it went to frame 2872 (60 before 2932), ticking Punish
    added its row at once, the combined track, and "Save as default" wrote `default_event_types` to settings.json.
    Saving and reopening a session is covered by tests (not done by hand: no file dialog on Xvfb).
  - **For 5.3:** `TimelineAction::ItemClicked { track, index }` for an event track: `events::is_event_track(track)`,
    and the item's event is the `index`-th event of that type (per-type tracks) or of the shown types (combined) in
    `TabEvents::events()` order; a helper returning the shown events in track order would make that direct.
- **2026-12-09 · 5.3** — Event navigation and markers from events.
  - `TabEvents::shown` (the shown types' events by start frame), `next_after` / `previous_before` (`E` / `Shift+E`, on
    the lead-in frames: a moment into an event, `Shift+E` goes back to its start), `events::watch_from`,
    `events::matches` (the list's filter: every word in the label or type name, ignoring case) and
    `events::marker_for` (a marker on `frame_start`, label = the event's text, the type's colour, optional pause).
  - `Markers::insert` adds a ready-made marker unless its frame has one; `Markers::has_frame`.
  - The Events section's list (`events/ui.rs`): rows of the shown types, filter field, "you are here" highlight (the last
    event whose lead-in frame is at or before the playhead), click = watch, right-click = watch / "Create marker
    here…" (opens the marker editor to rename it). Under it: "Markers made here pause playback" and "Create markers
    for these N" (the filtered list); a type's checkbox has "Create markers for all N (type)" on right-click. The
    result ("Made 3 markers (1 already had one on their frame)") shows under the list. The filter and the pause
    switch aren't saved.
  - The list sits inside the side panel's scroll area: a nested `ScrollArea` takes only the height left on screen,
    so it sets `min_scrolled_height` (up to ten rows) to stay usable.
  - The markers list now cuts long labels short (`Button::truncate`) so Edit / × stay visible; the full label is in
    the tooltip. Event labels are long.
  - Keybindings: `E` / `Shift+E` (`event.next` / `event.previous`) are no longer marked "later".
  - The tab test harness now lays out five passes after loading: when detection finished last, one pass left the
    timeline rows unsettled and a test clicking a row failed when run alone (it passed in the full suite).
  - Checked in the real app (Xvfb, release, FD fixture): `E` twice went to 0:33.54 then 0:38.25 (a second before the
    first stock and the first long punish); right-click → "Create marker here…" made a marker at 0:55.35 and opened
    the editor; typing "stock" in Find left the 5 stock events (the typed letters didn't trigger shortcuts); with
    "pause" ticked, "Create markers for these 5" made 5 pausing markers on the Markers row.
  - Not done: right-clicking an event on the timeline itself (the timeline has no context menus yet).
- **2026-12-10 · 2.7** — Drag and drop to open.
  - `app/file_drop.rs`: `named` (by extension, any case), `sort` (pure: replays in drop order without repeats, the
    first session, folders, and what's skipped: not found, unknown, a second session), `hover_text` (the overlay) and
    `FileDrop::update`, called from `SvrApp::ui` after the shortcut keys. Which paths are folders / still exist is
    asked on a thread (`background`), so a drop's tabs open a frame or two after it.
  - Folders and skipped files are listed in one "Dropped files" window; each folder has "Add as a replay folder"
    (or "Already listed" when a replay folder covers it). Adding goes through `Settings::add_replay_dir` like the
    Replay folders window.
  - Outside the Touches: `session/manager.rs` gained `Sessions::open_then(path, replays)` (`After::Open` now carries
    the replays): the replays open after the session's reply, also when the session can't be read, not when the
    unsaved-changes question is cancelled. Test: `session::tests::a_session_dropped_with_replays_opens_them_after_its_tabs`.
  - Checked in the real app on X11 (Xvfb, a GTK drag source driven by xdotool): the overlay read "Drop to open 2
    replays" and "Drop to open the session and 1 replay"; both drops opened their tabs (the last one shown), and a
    folder and a `.txt` dropped with the replays were listed. Not checked: Windows Explorer and Wayland (no way to
    drive them here); egui-winit fills `hovered_files` / `dropped_files` the same way on both.
- **2026-12-10 · 6.2** — HQ renders: `svr_dolphin::render` and the app's Renders window.
  - `render/sync.rs` (pure): the comm file asks for `startFrame = -110` and `endFrame` = the replay's last frame
    (`svr_replay::read_overview`); `FrameLog` sums up Dolphin's `[CURRENT_FRAME]` lines; `check` says how to pad the
    dump (14 head frames; 3–4 tail frames) and whether it's `verified` (every frame shown once, in order, from −110 to
    the end, and the tail within what Dolphin normally drops). Sidecar `<sha256>.json` =
    `{startFrame: -123, frameCount, fps: 60, verified, paddedHead, paddedTail}` (`svr_core::msg::RenderInfo`).
  - `render/job.rs`: one render (hash → cache hit, or Dolphin dump → `ffmpeg` frame count → `check` → encode with
    `tpad`/`trim`, audio `apad`/`atrim` to the same length → move into the cache). `render/mod.rs` `Renderer`: the queue
    and its thread (`svc-dolphin-render`), cancel for queued and running jobs. `render/ffmpeg.rs`: ffmpeg next to our
    exe or on `PATH` (ffmpeg 6 reports no frame count with `-c copy`, so counting decodes; ~1,000 frames/s).
    `render/display.rs`: the optional Xvfb display (SIGTERM on drop so it removes its lock file).
  - `launch::interrupt` stops Dolphin cleanly: SIGINT to its process group through `rustix` (safe API; no `unsafe`).
    On Windows it runs `taskkill /PID <pid> /T` (no `/F`), which asks the window to close: **untested**.
  - Messages (additive, `crates/core/src/msg.rs`): `DolphinCommand::{Render, CancelRender, RenderCacheUsage,
    ClearRenderCache}`, `DolphinEvent::{Render, RenderCache}`, `RenderState`, `RenderInfo`, `RenderCacheUsage`.
    `DolphinConfig` gained `render_cache` (the app uses `<cache dir>/renders`).
  - App (`app/render.rs`): top bar "Render HQ" for the shown tab (then "Rendering 45 %", "HQ video ready") and "Renders"
    (the window: progress bars, Cancel / Retry / ×, "Render all open tabs", "Hide Dolphin while rendering" where Xvfb
    exists, cache size and "Clear cache…"). Outside the Touches: `main.rs`, `app/dolphin.rs` (ignores render events),
    `app/tabs` (`replay_paths`), `services/` (the cache path), `crates/core/src/msg.rs`.
  - **The one-frame shift (fixed on 2026-12-10, second PR):** the dump's start was right all along (frame 0 at dump
    frame 109 in six dumps: short and whole-game end frames, `:97` and a fresh Xvfb, a second Dolphin running). The
    AVI's timestamps leave a gap after its first frame, and the encode's constant frame rate filled it with a copy,
    moving the rest of the video one frame late. `Encode` now places frames by position (`setpts=N/(60*TB)`), and
    counting uses `-fps_mode passthrough`. How many end frames are missing varies (0–5 seen), so the check accepts
    0–8. A 2-minute library game with the old −124 start was 17 frames short at the end (its start drifted).
    Checked: `ko-ps-roy-puff-v3.19.1.slp` rendered hidden, 2607 frames, verified; the timer's first change (frame 0)
    is video frame 123 and the first hit's 5 % (frame 89) video frame 212, as `FIRST_FRAME + k` says.
  - Still open: Windows (install path, the `taskkill` stop, the same check) and a real-time render in a visible window
    on the GPU (only Xvfb, ~12 frames/s, was used here).
  - **For 6.3:** `Renders::video(replay)` only knows renders finished in this run. To find an earlier one, hash the
    replay and call `RenderCache::lookup(hash)` (on a thread), or add a `DolphinCommand` that does.
  - Tests: pure sync/cout/ffmpeg-args/cache tests, a real-ffmpeg test (skipped without ffmpeg), and
    `service::tests::render_queue_with_a_stand_in_dolphin` (a shell script that prints Dolphin's lines and makes a
    dump with ffmpeg: queue, progress, the padded 184-frame video, cache hit, cancel running/queued, clear).
- **2026-12-10 · 6.3** — HQ video in the viewer: `viewer/sources/video/`.
  - `sync.rs` (pure, tested): `Mapping` (video frame k = `startFrame + k` from the render's sidecar; seek time
    `k/60 + 0.0005`), `VideoSync` (what the controller wants + what mpv reported → mpv commands and the shown frame).
    `mod.rs`: `VideoSource` (implements `FrameSource`; makes its mpv player on first use; pauses mpv when its tab is
    hidden) and `WithVideo` (ticks the 2D source along, so the tab's other uses of its frame keep working).
    `mpv_gl.rs`: no `Frame` needed any more (`VideoPlayer::new(gl, gpa, ctx)`), starts paused, OSD off, `paint` blits
    the picture into a rect, `read_row` for checks. Players must be dropped with the GL context current:
    `OpenTabs::release_video` runs in `App::on_exit`.
  - Controller (outside the Touches, additive): `FrameSource::clock(playing, speed) -> SourceClock` with a default
    (`Real`), `PlaybackController::resync_source` (a new source hears `on_seek` on the next tick). Tab (outside the
    Touches): an "HQ video" switch under "3D view", enabled when `ViewerTab::hq_video` is set (the app sets it from
    `Renders::video`); video wins over 3D. Switching keeps the frame (checked: 7 steps in 2D, switch on, picture at
    the same frame). `main.rs`: `VideoGl` from the `CreationContext`; `--hq-video <render.mp4>` and `--video-check`.
  - **Checking it:** burn the video frame number into a copy of a render (16 boxes of 32 px from x = 8, top 24 rows,
    white = 1, bit 0 first) and run the check:
    `F="drawbox=x=0:y=0:w=528:h=24:color=black:t=fill"; for b in $(seq 0 15); do F="$F,drawbox=x=$((8+32*b)):y=0:w=32:h=24:color=white:t=fill:enable='eq(mod(floor(n/$((1<<b))),2),1)'"; done`
    `ffmpeg -i <hash>.mp4 -vf "$F" -c:v libx264 -preset veryfast -crf 23 -g 30 -pix_fmt yuv420p -fps_mode passthrough -c:a copy barcode.mp4`,
    copy `<hash>.json` to `barcode.json`, then
    `slippi-vod-review --replay <any replay at least as long> --hq-video barcode.mp4 --video-check` (exit 0 = exact;
    `SVR_VIDEO_DEBUG=1` logs every picture). On Xvfb (software GL), three runs: seeks 20/20, steps 60/60, a pause
    marker reached at 2× stopped on its frame with the picture on it; playing, `time-pos` led the picture by 2 frames
    (~86 %), 3 (~11 %) or less. Seeks took ~300 ms there (R0b: ~20 ms on the GPU).
  - **Not checked:** a GPU-backed window (the owner's Hyprland/NVIDIA; run the check there), Windows, and how much
    `time-pos` leads at 60+ UI frames/s (expected less than on Xvfb).
  - **For 6.4:** `V`, "Render HQ" in place of the switch when there's no render, layer dimming. `Renders::video` still
    only knows renders finished (or found in the cache by "Render HQ") in this run; a finished render is found again
    instantly by pressing "Render HQ". The video has sound (Dolphin's audio dump); there is no mute switch yet.
  - `--smoke-test` fails most runs on the Xvfb display here (frames render, but the centre pixel is black), on main
    too: not from this step.
- **2026-12-10 · 6.4** — Switching 2D ⇄ HQ video.
  - `V` (`viewer.switchSource`, no longer "later") flips the tab's "HQ video" switch when the replay has a render;
    without one a note shows over the view for 2.5 s. The switch keeps frame, playback (playing goes on) and markers:
    the controller isn't touched, the new source is resynced (6.3). Checked in the real app (Xvfb, a barcode render):
    V at frame 300 → picture 300; playing, V → 2D still playing, V → video, pause → frame 573 with picture 573;
    the marker added on the way stayed.
  - Side panel: "HQ video (V)" when there's a render; else "Render HQ" (or "Render HQ again" with the failure),
    and a progress bar while it renders (the tab gets `hq_state`, and `take_render_request` tells the app to send
    the render). The top bar's button says "HQ video ready" for found renders too.
  - Earlier runs' renders: `Renders::find` asks the Dolphin service once per replay shown in a tab (`FindRender`,
    answered with `RenderLookup { replay, video }`, found or not); `Renders::video` prefers a render made in this
    run, and "Clear cache" forgets the lookups. Additive in `crates/core/src/msg.rs`; the service test covers it.
  - Layers: the scene's source is `Video` while the video shows, so new layers are tagged with it and layers drawn
    over the other view are hidden (3.2's rule), their panel row tagged in orange. The 3D view counts as `TwoD`
    (its camera differs from 2D's too; a `ThreeD` tag would need a core change).
  - Dev check without touching the real settings: `XDG_CACHE_HOME=… XDG_CONFIG_HOME=… XDG_DATA_HOME=…`, with a render
    copied into `<cache>/slippi-vod-review/renders/<sha256 of the replay>.{mp4,json}`.
- **2026-12-10 · 6.7 part 1** — branch `step/6.7-3d-polish`.
  - `crates/replay`: the scan never opened the first frame of a replay older than v2.2 (no Frame Start), so a v0.1.0
    replay kept only frame -123. `Scan::padded` and `Scan::early_stage_events` (see the decision log);
    `tests/synthetic.rs` builds replays byte by byte (v0.1.0, a short v1.2 event, v3.17 stage events): use it for
    odd versions instead of committing downloaded replays. slippi-js' `stadiumTransformations.slp` now opens (28,924
    frames, grass at 3731) and the v0.1.0 `test.slp` reads all 3,818 frames; neither is in git.
  - 3D: shields are drawn after the items (`FighterGpu::paint_shields`), so a laser inside a bubble is covered by its
    front half. Status tints: `svr_render3d::status::look_back` gives frames in the current state and since the
    respawn platform; `Status::tint` has the measured entry and respawn values. Not done: the smash-charge flash,
    element hit flashes (the replay doesn't record the element), the respawn pulse pausing in hitlag.
  - `tools/dolphin-ref` (outside the step's Touches, dev tool only): the nested KWin's Xwayland fails on the dev
    machine now ("wl_drm@12: error 1: invalid format"); `REF_X_DISPLAY=:97` runs Dolphin on a running Xvfb instead.
    `REF_SPAN=n` with `REF_KEEP=1` dumps n frames in one run (dump frame k = replay frame <frame>+k): far faster than
    one run per frame for rhythms such as the respawn pulse.
  - FD's background (next): parts 4–8 of `GrNLa.dat` have 11 animation sets each (phases and transitions); playing
    sets 0–10 in `stage_view --frame 0` looks the same from its camera, so the dark galaxy is more likely a
    material/blend problem than the set choice. The app's test runs used an isolated config with an empty replay
    folder (otherwise the "Replay folders" dialog covers part of the view in screenshots).
- **2026-12-10 · 6.7 part 2** — branch `step/6.7-3d-polish-2`: stage backgrounds.
  - `PreparedModel::with_hidden` keeps hidden joints' meshes; `stage_scene::hidden_joints` applies the HIDDEN flag and
    the visibility tracks (`BRANCH` for a subtree, `NODE` for the joint, a joint's own track over its parent's).
    `StageScene::without_parts` + `later_phase_parts` leave out the later background phases (app and `stage_view`).
  - Checked against the playback Dolphin: FD at -60 and 300 (galaxy and stars match), Battlefield sampled every 600
    frames of a library replay (phases listed in the decision log). `GrIz`, `GrPs`, `GrSt` and `GrOp` render
    pixel-identical in `stage_view --frame 600` before and after.
  - Battlefield's swirl (part 5, dobj 1): its TEV alpha stage multiplies the texture alpha by KONST_A (animated
    0.168–0.183; the colour stage is inactive, `active` bit 30 clear), and our alpha comes out at 0.1–0.2 (checked by
    drawing alpha as grey), yet the swirl is much brighter than the game's. Likely many overlapping translucent
    layers (the mesh is skinned to 12 animated bones, no depth writes); not solved. FD's grid phase and Battlefield's
    other phases need the stage's timing (see the decision log).
  - `app::tabs::tests::five_tabs_keep_their_own_frame_and_only_the_shown_one_plays` failed once in a full
    `cargo test` under load and passed 5 times alone: timing-dependent, unrelated to this change.
- **2026-12-10 · 6.7 part 3** — branch `step/6.7-3d-effects`: particles, hit sparks, dust, sword trails, camera.
  - Particles: `svr_render3d::particles` is a port of HSDLib's particle system (banks, generators, the byte-code
    interpreter, sprites); `gl/src/particles.rs` draws them. They are drawn after the stage and before the fighters (the
    game's fighters cover sparks). Effect banks: `EfCoData.dat` for everyone, plus the fighters' own effect files from
    `effects::states::files_for` (`EfFxData.dat` for Fox and Falco); `EffectLibrary.image_base` offsets each bank's images.
  - Effect ids from action scripts: below 1000 an `EfCoData` particle id; 1000+ go through `effects::ids::TABLE`, matched
    by eye (1023 dash dust = particle 63, 1028 landing = model 24, 1031 wavedash/aerial landing = particle 60). Dev aids:
    `SVR_FX_DEBUG=1` prints each script effect event as it fires; `SVR_FX_PARTS="1031=p60;1028=m24"` overrides the table
    (`pN` particle, `mN` model, `+` for both) without rebuilding.
  - Hit sparks (`effects::events`): the replay has no hit events, so a spark spawns on each frame the percent rises,
    between the victim's joint centroid and the nearest other fighter's, at most 7 units from the victim; generator 183
    (yellow flash, first frame only: it goes on to make white smoke the game doesn't show) and generator 2 (star and
    bursts), scale 0.8. Fire/electric hits look different in the game; the replay doesn't record the element.
  - Action effects (`effects::states::ACTION_EFFECTS`) are keyed by fighter code and animation name (from the fighter's AJ
    file), not state numbers: shine start = `EfFxData` model 1, the hexagon = model 0 (loops by itself, so its age runs
    from the first frame of the run and the end check is skipped), Firebird = particle 3004 spawned every 3 frames.
  - Sword trails: `SBM_AfterImageDesc` sits at the special attributes +0x78 (Marth, Roy) and +0x64 (Link, Young Link),
    found by searching the attribute block for the layout. `TrailDesc::read` checks the values before using them.
  - Camera: `Camera::following` + `FollowTuning::for_stage(StageView)`; `stage::camera_view` reads FOV (+0x08, i16),
    hrot (+0x1C), bubble (+0x24) and smoothness (+0x28) from grGroundParam. Fitted at FD 300/1500/2700/3900/4500, PS
    774–1800 and DL 600/3000.
  - Replay frame ids are not row − 123 in replays with rollback frames; probes must print `frames.id`.
  - Not done: see the step's items. Pokémon Stadium's screen garbage (seen in comparisons) is untouched.
- **2026-12-11 · 9.1** — Execution checks: `svr_analysis::execution` (`crates/analysis/src/execution/`).
  - Use: `execution::analyze(&game)` (or `analyze_replay(&replay)`) → `Vec<Attempt>` sorted by frame; `rates(&attempts)`
    → per player and check, attempts / successes / misses by reason. `CHECKS` is the registry (id, name, description).
    An `Attempt` has `check`, `port`, `frame` (each module's doc says which moment), `frame_end`, `success`, `miss`
    (a reason id per check: `early`, `late`, `no-input`, `lockout`, `jumpsquat`, `air`, `regrab`, `fell`, `got-up`,
    `spot-dodge`, `up-smash`, `turn`, `stayed`, `full-hop`, `roll`, `self-destruct`, `ledge-snap`, `unclear`),
    `off_by` (frames from working; `None` when it can't be said in frames), `input_frame`, `confident`, `text` (one
    sentence) and `data` (per-check measurements, camelCase). Serde (camelCase) for caching like 5.1's events.
    `cargo run -p svr-analysis --example execution -- <file.slp>…` prints every attempt and the rates.
  - **What the game reacts to** (measured on the fixtures; decision log 2026-12-11): frames frozen in hitlag don't
    count towards input windows (`View::active`); the L-cancel window is the hold's first press (analog ≥ 0.3, click or
    Z) at most 6 frames before landing; an air dodge needs a new digital click (an analog press during the
    jumpsquat followed by the click 3 frames later gives an air dodge 2 frames into the jump, not a wavedash); a click
    on the jumpsquat's last frame gives only a jump; the jump button held on the jumpsquat's last frame gives a full
    hop. An air dodge that lands on its first frame never shows the air dodge state (jumpsquat → special landing).
  - **Matches slippi-js**: L-cancel successes and misses (a miss whose landing slid off the edge isn't counted, like
    slippi-js), wavedashes, wavelands, ground techs and missed techs and edge cancels equal slippi-js's `actionCounts`
    on all four 1v1 fixtures (`counts_match_slippi_js_action_counts`). That's the "manual count" the step asked for;
    the hand-checked frames per check are in `test/fixtures/README.md`.
  - **Inferred intent (`confident: false`)**: full hop released on the first airborne frame (likely short hop), spot
    dodge on a platform after the stick was held sideways (likely shield drop; `SIDEWAYS` 0.4), ledge get-up with a
    click, rolls out of 6+ frames of movement with the stick still tilted, self-destructs after an air dodge / special
    move offstage, helpless in the ledge-catch area without catching it (a rough box, `SNAP_X` 12, `SNAP_BELOW` 25;
    the real one is per character). These rules are first guesses; 9.2/R4's labelled set should tune them.
  - **Not covered / gaps**: no fixture has a ledgedash, a shield-drop miss that is clearly one, a slow dash back or a JC
    grab miss: hand-built tests only. The tech input (analog vs click) isn't settled by the fixtures (one tech, two
    missed techs); the earlier of the two is used. Wall/ceiling techs aren't judged; platform edges aren't edge
    cancels; tap-jump hops aren't judged; side-B can't be told from other specials (no per-character move table), so
    `accidental` says "special move" with the state id.
  - Outside Touches (additive): `stats::Post::hurtbox` (peppi's hurtbox state, for GALINT; ledge intangibility shows as
    2 and carries over after the drop), `stats::framedata` made `pub(crate)` (landing lag for edge cancels),
    `lib.rs`, the crate description, `examples/execution.rs`, `test/fixtures/README.md`.
  - ~45 ms in release for the 8-minute fixture, reading and process start included (it also runs 5.1's detection for self-destructs).
    The app doesn't use it yet: 9.7 shows it; 9.2 reads `Attempt`s as evidence.
- **2026-12-11 · 9.4** — Habits: `svr_analysis::habits` (`crates/analysis/src/habits/`).
  - Use: `habits::analyze(&game, &events)` (5.1's events; or `analyze_replay(&replay)`) → `Vec<Choice>` sorted by
    frame: `situation`, `port`, `frame`, `option`, `punished_by`, `punished_at` (serde camelCase). `tables(&choices)`
    → per port and situation: options with counts and how many were punished, `top_share` (predictability) and
    `entropy` (bits). For 9.8: `tables_by(items)` takes `(key, &Choice)` pairs, e.g. a connect code across replays.
    `SITUATIONS` is the registry (id, name, description). `cargo run -p svr-analysis --example habits -- <file.slp>…`.
  - Situations (each module's doc says exactly what counts): `ledge` (5.1's ledge options), `tech` (in place / toward
    / away / missed), `getup` (after a missed tech), `out-of-shield` (first action after shieldstun, or `held shield`),
    `shield-pressure` (the same, after a 5.1 shield pressure's last hit), `landing` (first action after landing from a
    jump/fall/aerial/air dodge with the opponent within 50 units), `recovery` (ledge / high / low onto the stage) and
    `recovery-move` (the last special, air dodge or double jump offstage, else drift). "Toward/away" is against the
    opponent's side at the choice. Options for out of shield and landing come from `action::name`.
  - Punished = hit (percent rises, last hit by an opponent) or grabbed within a per-situation window after the choice
    (ledge 50, tech/getup 45, others 30; recovery: from the first actionable frame offstage to 30 after getting back).
  - **`punished-habit` event** (decision log 2026-12-11): actor = punisher, target = the player; data `situation`,
    `option`, `streak`, `times`, `samples`, `share`. No fixture has one (few repeated punished options); the
    hand-built tests cover it.
  - Checked: the DL ditto's P2 ledge table and the FD game's P1 landing table match counts made on the raw frames;
    single choices of every situation hand-checked (`test/fixtures/README.md`). The fixtures have few techs and shield
    hits, so tech, getup and out-of-shield are mostly covered by hand-built tests.
  - Not done: wall/ceiling techs, platform-specific situations, "stage" recoveries split by side; the landing options
    don't tell a short hop from a full hop. Options are only as good as `action::name` (no per-character specials).
  - Kirby's and Jigglypuff's mid-air jumps are character states (0x155–0x159): `events::states::multi_jump` tells
    them from specials (used by the recovery move and `action::name`; 9.5 needs it too).
  - Outside Touches (additive): `events/mod.rs` (the `punished-habit` registry entry, the call in `detect`, `multi_jump`),
    `lib.rs`, `examples/habits.rs`, `test/fixtures/README.md`.
- **2026-12-11 · 9.5** — Neutral and stage control: `svr_analysis::neutral` (`crates/analysis/src/neutral/`).
  - Use: `neutral::analyze(&game, &stats, &events)` (5.0's stats, 5.1's events; or `analyze_replay(&replay)`) →
    `Neutral { openings, control, corners }`. An `Opening` is a conversion that started in neutral (5.0's
    `neutral-win`, or one per `trade`; counter-hits aren't neutral): `frame`, `attacker`, `defender`, `trade`,
    `class` (`CLASSES`: trade, projectile, out-of-shield, whiff-punish, approach, ran-into, other), `detail`
    (dash-in / aerial, grab / attack, what was whiffed), `first_move`, `hits`, `damage`, `kill`, each side's
    `position` (centre / middle / ledge / platform / offstage / unknown) and `airborne`, and `reset` (game start,
    respawn, ledge, recovery, tech, punish ended). `win_rates(&openings)` → wins / losses / trades per player by
    `all`, `class`, `position`, `opponent position`, `air`, `reset`; `win_rates_by` takes any key (9.8).
    `Control` per player: neutral frames, centre frames, cornered frames, corners, escapes; `Corner`: start, end,
    `exit` (escaped / hit / won / offstage / died / game end) and `how` (jumped over / rolled / ran past / walked
    out / opponent backed off). `cargo run -p svr-analysis --example neutral -- <file.slp>…` prints it all.
  - The rules are in each module's doc (`opening.rs`, `situation.rs`, `control.rs`) with their constants
    (`PROJECTILE_RANGE` 30, `OOS_WITHIN` 15, `LOOK_BACK` 20, `APPROACH_MIN` 8, thirds of the stage, `CORNER_MIN` 15).
  - Checked: every opening of the FD, DL and PS fixtures (25) matches a hand classification
    (`test/fixtures/README.md`). The fixtures have no projectile, out-of-shield or trade opening: hand-built tests.
  - Not done / limits: projectiles are told only by distance or by the attacker no longer being in the special (no
    per-character move table; 9.3 may give one); "approach" vs "ran into" compares how far each moved in the 20
    frames before the hit; positions are by x only (no per-platform split); stage control only in 1v1 on the six
    legal stages. Uses `events::states::multi_jump` (9.4) so Puff's and Kirby's jumps aren't commitments.
  - Outside Touches (additive): `lib.rs`, `examples/neutral.rs`, `test/fixtures/README.md`.
- **2026-12-11 · 9.6** — Punish quality and DI: `svr_analysis::punish_quality` (`crates/analysis/src/punish_quality/`).
  - Use: `punish_quality::analyze(&game, &stats, &bench)` (or `analyze_replay(&replay, &bench)`) → `Report {
    conversions, dropped, missed_kills, hits }`. `Benchmark` is built from the user's replays with `bench.add(&game,
    &stats)` (serde, so 9.8 can keep and update one per library); `Benchmark::default()` means no comparison.
    `ConversionQuality`: damage next to the benchmark's average for the same characters from the same 20 %
    starting-percent bucket (5+ samples). `Dropped`: `missed tech` / `offstage` / `regrab missed`, when (`at`) and
    until when (`until`). `MissedKill`: a hit at or past the matchup's median kill percent (3+ kills) with a move
    that killed or set up a kill 2+ times, in a conversion that didn't kill. `HitDi`: stick, knockback, launch and
    estimated base angle, `di` (none / in / out / survival), `away` (from the attacker), `outcome` (died / combo /
    escaped), `could_have_helped` (stock / combo) and `mistake` (mechanical: no DI / knowledge: DI held).
    `cargo run -p svr-analysis --example punish_quality -- <file.slp>…` builds a benchmark from the files given and
    prints every report.
  - The rules and constants are in each module's doc (`dropped.rs`, `di.rs`, `benchmark.rs`).
  - Checked: the FD game's dropped punishes (2) and DI on all 28 hits with knockback, the DL ditto (no dropped
    punish, 5 hits) and the PS game (4 deaths, no DI) reviewed by hand (`test/fixtures/README.md`).
  - Not done / limits: SDI and ASDI aren't read; crouch-cancelled and grounded flinches (no knockback) aren't hits;
    "survival" is only judged for launches of 3+ units/frame; "combo" help only asks whether the DI turned away
    from the attacker (which isn't right against every follow-up); "helpless" offstage = no jump left or special
    fall (Puff with Pound left still counts); the fixtures have no missed kill confirm or missed regrab: hand-built
    tests only. 9.3's frame data could replace the knockback model with real trajectories.
  - Outside Touches (additive): `stats::Post::hitlag` and `stats::Post::knockback` (peppi post-frame fields; `None`
    on replays too old to have them, and then no DI is reported), `lib.rs`, `examples/punish_quality.rs`,
    `test/fixtures/README.md`.
- **2026-12-11 · R4** — Mistake taxonomy, signals, frame data source and the labelling sheet
  ([report](docs/research/R4-mistakes.md)). **Not done: the owner's labels** (status stays `in progress`).
  - Taxonomy (report §2): classes `execution` / `decision` / `outplayed` / `trade` / `unclear` with 22 subcategory
    ids (`missed-l-cancel`, `tech-lockout`, `whiffed-move`, `unsafe-on-shield`, `committal-option-read`, …). The
    class is decided by one question: had the punished player performed their choice perfectly, would they still
    have been hit? §4 lists, per subcategory, the replay signals, the module that already computes them and what's
    missing, and proposes 9.2's rule order (trade → execution with a causal check → decision → outplayed → unclear).
  - For 9.2: most of the evidence already exists (9.1 misses, 9.4 choices and `punished-habit`, 9.5 opening
    classes, 5.1 tech chases / shield breaks / self-destructs); what's new is the causal check per execution miss
    (e.g. a missed L-cancel only counts if the hit lands in the lag the L-cancel would have removed: `ko-fd` 3851)
    and "the move hit nothing" for `whiffed-move` (no hitlag on the mover). `unsafe-on-shield` can be decided from
    the replay's sequence without frame data. Expected reliable (≥ 80 %): trade, the 9.1-backed execution
    subcategories, whiffed-move, unsafe-on-shield, held-shield; the neutral "outplayed vs decision" calls,
    mix-ups, recoveries and intent need the coach (§6). All of it is a prediction until the labels exist.
  - For 9.3: read the ISO with render3d's readers; `script.rs` already runs scripts with every command's size and
    only needs to keep commands 11–16 (hitboxes), 19 (auto-cancel), 23 (IASA), 26–28 (invincibility), 34 (throws);
    landing lags are at `SBM_CommonFighterAttributes` `+0xE4`…`+0xF8` (HSDLib). Not run here (no ISO).
  - Labelling sheet: `test/fixtures/R4-labels.csv` (33 rows), regenerate with
    `cargo run -p svr-analysis --example r4_labels -- --out test/fixtures/R4-labels.csv <file.slp>…` (keeps filled
    labels by `id`). ~67 more rows need 4–6 more anonymized games from the owner (report §7).
  - Outside Touches (additive, no library code): `crates/analysis/examples/r4_labels.rs`, a section in
    `test/fixtures/README.md`, 9.3's Touches line.
- **2026-12-11 · 8.1** — Packaging: `packaging/` and `.github/workflows/package.yml` (see `packaging/README.md`).
  - The `Package` workflow builds `slippi-vod-review-<version>-x86_64.AppImage` in a `debian:12` container and
    `slippi-vod-review-<version>-windows-x64-setup.exe` (Inno Setup, ~67 MB) as run artifacts, then tests each on
    a clean machine: stock Ubuntu 24.04 (no libfuse2; runs through FUSE 3), a minimal Debian 12 container
    (`APPIMAGE_EXTRACT_AND_RUN`), Windows Server (silent per-user install with a clean `PATH`, then uninstall).
    The tests are: no library missing (`ldd` over the AppImage), `--smoke-test` on a video, a `--replay
    --screenshot`, and three fixtures indexed from a settings file (rows counted in `library.sqlite3`).
    It runs on main, `v*` tags, PRs touching `packaging/` or the workflow, and by hand: 8.2 can take its artifacts.
  - Pinned downloads with SHA-256: linuxdeploy `1-alpha-20251107-1`, appimagetool `1.9.1` (it fetches the static
    type-2 runtime itself, unpinned), Gyan's ffmpeg `8.0.1` essentials (Windows), Mesa `26.3.1` (Windows test only).
  - Linux: what is and isn't bundled and why is in `packaging/README.md` and the decision log. Bundled ffmpeg in
    `usr/libexec` (a system one wins). ~100 MB.
  - Outside Touches: `crates/app/src/main.rs` (release builds on Windows use the GUI subsystem: no console
    window), `README.md` (an Installing section).
  - Not done: a `.deb`; an icon embedded in the Windows exe and a window icon (eframe shows its default; the
    shortcuts use the `.ico`); code signing; testing on Wayland (Hyprland/KDE) and NVIDIA, which needs real
    hardware. A local check on Ubuntu 24.04 under Xvfb showed the library, a replay and the indexer working too.
- **2026-12-11 · 8.2** — Release workflow and first-run setup.
  - Release: the `release` job in `.github/workflows/package.yml` (how-to in `packaging/README.md`, "Releasing").
    It has not published anything yet: the first `v*` tag is the owner's call. The PR ran it as a dry run.
  - First-run setup: `crates/app/src/app/setup.rs` (`SetupWindow`, `newest_playable`, `essential_keys`, tests),
    wired in `main.rs`; `ReplayDirsWindow::show_inline` draws the folder list inside it; `DolphinWindow::status`
    is public; the window asks the Dolphin service for its own `Check`. `svr_core::settings::Settings::setup_done`
    (additive, serde default `false`).
  - Checked by hand under Xvfb with a fresh home: with Slippi Launcher's settings (folder prefilled) → "Open the
    newest replay" → the replay plays (14 s from start); without them, `~/Slippi` is offered → Add → Open; after
    that the window stays closed. (Under Xvfb without a window manager, keys need `xdotool windowfocus` first.)
  - Not done: Dolphin and ISO can't be set from inside the window (its button opens the Dolphin window).
- **2026-12-11 · 6.7 part 4** — branch `step/6.7-game-camera`: the game's camera, ported from the decompilation (owner's
  decision, see the decision log; sources: `doldecomp/melee` `src/melee/cm/camera.c`, `ft/ftcamera.c`, `gr/stage.c`,
  `gr/ground.c`, `gr/grlib.c`, `lb/lbvector.c`).
  - `svr_render3d::gamecam::GameCamera::step` is the game's standard-mode update: each fighter's subject (point = position
    + the box's height; box from `ftData` +0x3C, front × the stage's fixed zoom, eased 0.5 a frame per side), the framed
    box (× 1.5/1.32/1.16/1 for 1–4 subjects × track ratio, clamped into the camera limits, bottom lowered with distance),
    the aim (`Camera_80029CF8`), the corners kept inside the limits (`Camera_8002A768`), then the look-at point and eye
    move a share of the way. The tuning constants are restated in `gamecam::k`; stage values come from `grGroundParam`
    (`StageFile::game_camera`), the centre from point 148 (without it the game uses its fallback limits ±170/120/−60:
    Pokémon Stadium's file has none).
  - The game's polynomial sine (`lbvector_sin`) is used for the corner rays: with the exact sine the view sat 13 px (of
    480) higher whenever the bottom limit was pushing it (fighters below the stage). Measured with a magenta-edge
    alignment script against frame-by-frame Dolphin dumps; after the change every frame 3286–3320 lines up at (0, 0).
  - KO states: 0–3 freeze the subject, 4–10 lift it to the top blast zone, Sleep (11) switches it off, Rebirth (12)
    respawns it with its point where the platform stops (the first non-Rebirth frame's position). Kirby's up throw
    freezes both fighters' points. `threed/follow.rs` runs the camera over the 600 frames before the shown one (from
    the match's first frame when nearer), settling it on the first.
  - Quakes: `quake_model_set` in the stage file, animations 1–3 (small/medium/large); the root joint's x/y × 10 × a pixel's
    size at the framed distance, × 1 → 0.6 with distance. Large on the first frame of a blast KO and of a screen KO's hit
    (states 7/8/10) and again `PlCo.dat` common +0x52C + +0x530 frames later (43); small on a `DownReflect` bounce. A quake
    asked for on frame N shakes from N+1.
  - The 3D view shows the game's 4:3 picture as big as the tab allows (projection aspect = viewport × 1.2173/1.3333) and
    more of the scene around it. Compare with `crop=<4:3 part of the 3D rect>` against Dolphin's 640×480 dumps.
  - Removed: `camera::{StageView, FollowTuning, follow_smooth, Camera::following}` and `StageFile::camera_view`;
    `Camera::looking(eye, target, fov, scene)` builds the view; `Camera::framing`/`follow` stay for the dev examples.
- **2026-12-13 · 6.7 part 5** — branch `step/6.7-3d-part5`: logic from the decompilation (owner's decision of
  2026-12-13, see the decision log).
  - Reference frames: _(corrected in part 7)_ a dump started at frame s repeats its second image (s+1 and s+2 are
    the same picture); from s+2 on, the image labelled f is our frame f. Compare only from there.
  - Pokémon Stadium's big screen (`stadium.rs`, `stage_scene.rs`): display joints 2–9 sit on top of each other; joint 2
    is the run-time layer (drawn black). The announcement picture by type is 5→6, 3→3, 4→4, 9→9, 6→7, for 601 frames
    from stage event 3. The stage requests the looping quake while its state is 4 or 5 (the frame after event 4
    through event 6); during the announcement a camera subject at (0, 30) with box −25/25/10/−10 is on.
  - Quakes (`gamecam.rs`, `follow.rs`): kinds run in the order Loop < Small < Medium < Large and the last one run wins;
    a loop request keeps it going for 10 frames. Hits: entering a flying hit (87–91) airborne, or a hit while lying
    (185/193), shakes by hitstun (`misc`): ≥ 70 large, ≥ 50 medium, else small; ground bounces (183/191) and shield
    breaks (207/208) large.
  - Script effects (`effects/dispatch.rs`, app `effects.rs`): the ids are those `ftCo_8009F834` handles; an id names
    `file * 1000 + index` of the game's effect file list (`efAsync_DatEntries`; each fighter's own file is read).
    `Effect_SetFacingDir` turns a model a quarter turn about y (not a mirror); generators turned by facing flip their
    textures when facing left. Script bone 0 is `TopN` (`fp->parts[0]`); common bone ids go through `PlCo.dat`'s part
    table. The sound-effect command's id is its low 16 bits. Effect models start generators from their joints'
    particle tracks (type 0x28, `Key` keys: value bits = id << 6 | bank); `Key` keys are followed by a wait like the
    others (the decoder used to skip it). An attached generator follows its joint's position and takes its turn.
  - Launch smoke (`effects/launch.rs`): `PlCo.dat` common data +0x568 (speeds 4, 6, 7, 8, 10; countdowns 4, 3, 2, 1);
    the knockback velocity comes from the replay (Slippi ≥ 3.5). Grounded flying hits use the replay's knockback too
    (the game uses its ground knockback speed, which the replay doesn't have).
- **2026-12-14 · 6.7 part 6** — branch `step/6.7-3d-part6`: element hit effects and the special moves' effects.
  - Hits (`effects/hits.rs`, app `effects.rs` `hits`/`landing`): the script's hitbox command (code 11) gives bone,
    offset, size, damage, element and sfx severity; hurtboxes are `ftData` +0x30 (count, then 0x28-byte entries:
    bone, two ends, radius). The landing point is where the swept hitbox touches a hurtbox, as `lbColl_80006E58`;
    misses within 3 units count (our poses are a little off the game's). Unexplained hits (throws, items) fall back to
    a normal spark between the fighters. The burst/streak limits are `PlCo.dat` common data +0x3F0.
  - Move effects (`effects/moves.rs`): `efSync_Spawn` ids ≥ 0x479 go to `efAlt_Spawn` (< 0x4BA) or `efSync_Spawn`'s own
    cases; `fp->parts[n]` is the fighter's joint n, `ftParts_GetBoneIndex` goes through the part table. Effects the code
    marks live (`x2219_b0`) end on the next state change unless it keeps effects (`Ft_MF_KeepGfx`: a move's ground/air
    switch), so each entry lists the states it lasts through; the others last their own length. An effect's length is
    the whole frames of its model's count (`efLib_Create`); under one frame (the reflector's 0.1) means until ended.
    Effects stand still during hitlag (`Fighter_SetEffectHitlagCallbacks`). Script flag commands: 20 sets
    `throw_flags` bit 3 or 4 (by its value), 21 bit 1, 22 bit 2, 24 bit 0; Falcon Punch and Kick toggle their fire on
    bit 1. Firefox's angle (`rotateModel`, `mv` +4) isn't in the replay: it is the angle of the fighter's path.
  - HSD visibility (`effects/mod.rs` `joint_values`): a joint starts hidden when flagged `JOBJ_HIDDEN`; a branch track
    sets it for the joint and everything under it, a node track only for the joint, parents first. Effect meshes of
    hidden joints are kept (`PreparedModel::with_hidden`). Joints flagged `JOBJ_PTCL` hold particle references
    started when first drawn (read, none seen yet in the files checked).
  - Checked against Dolphin: Falcon Punch (FD fixture 1960–2006), Fox's reflector and Illusion (FoD fixture 328–400,
    1091), Firefox charge and flight (a local replay). The reference images and the owner's replays stay local.
- **2026-12-17 · 6.7 part 7** — branch `step/6.7-3d-part7`: the open effect items, from the decompilation (owner's
  decisions of 2026-12-13 and 2026-12-17: the decompilation may be used for all of the 3D view).
  - Colour animations (`colanim.rs`, app `colors.rs`): `PlCo.dat` holds the scripts (`lb_013B.c`,
    `ftcolanimlist.c`, `ftmaterial.c`); the app runs them per fighter from the replay (script commands 46/47, body
    state changes, hits by element, invincibility) in the game's frame order. A powershield is a `GuardSetOff` entered
    with the shield dropping less than 0.5 (colanim 118); entering `ShieldBreakFly` (205) sets the body intangible,
    whose colanim 2 replaces the script's 39.
  - Drawing: effect meshes without their own PE are drawn as HSD's default (opaque unless XLU); effects whose
    length has tenths are drawn over everything, as `efLib_Create` does.
  - Effect timing: an effect model the fighters' code makes is animated once as it is made (`efLib_AnimQueue`), so it
    shows one step along on its first frame (`EFFECT_FIRST_AGE` in app `effects.rs`); its generators run once too.
    Checked on the shield, the KO blast and Luigi's Cyclone. Hit sparks don't take the step (checked on a 15% and a
    laser hit: the game's sequence matches ours from the second frame).
  - Afterimages (`items.rs`): items 0x38/0x39 are PlFx article 2 / PlFc article 3, drawn where the fighter was two
    frames before, plus a copy where it was four frames before that keeps following it after the item stops.
  - Shields (`shield.rs`): GuardOn/GuardReflect → model 0xB, Guard → 0xC (looping), GuardSetOff → 0xD (7 tinted
    joints), none in GuardOff; a GuardReflect entered from GuardOn keeps 0xB. Size
    `((1−x264)·(health/x260·(pressure·(x2D8−x2D4)+x2D4))+x264)·size` (`ftCo_80091D58`); tint: TEV 0 = the player's
    colour, konst white (0x808080 when the colour is 0x606060), konst alpha `x2F4+pressure·(255−x2F4)`. Colours
    `PlCo` common data +0x48, KO colours +0x4C. Colour index: teams 0→0, 1→1, 2→3, 3→2; else CPU 4, the port. The
    replay has no trigger pressure: drawn at full press. `PlayerTrack.team` was added in `twod/frames.rs` (outside
    Touches, one field) for the team colour.
  - Parts (`thrown.rs` `PartMap::gaps`): the game's parts list skips the parts a model leaves out (`PlCo.dat` root
    +0x14: Kirby's 13, Link's 68, Young Link's 72), so a part number above them is that many joints earlier. Script
    bones, raw `fp->parts[n]` joints, hurtbox bones and the shield joint go through `PartMap::joint_of_part`.
  - KO blast: effect 0x42B = model 25, turned by the blast's angle, × `x4F4` (0.8), TEV konst the player's colour,
    TEV 0 the KO colour, on the root's first child; its animation starts the star and sparkles.
  - Move effects (`moves.rs`): `Start::Raised` starts an effect at each raise of a script flag or each script
    `cmd_vars` set (code 19: 2 bits index, 24 bits value; flag number `VAR` + index). `Piece::ahead` for effects
    the code animates once more as it makes them (`HSD_JObjAnimAll`: Giant Punch).
  - Shield hits: a normal one sparks (0x41C) where the hitbox met the shield ball; a powershield shows effect 27.
    Shield breaks burst (0x41B) at the shield joint.
  - Checked against Dolphin (images local): shield hit in a doubles game frame by frame, Kirby's shield after the
    part fix, Jigglypuff's shield break (FD fixture 8389), the KO (FD fixture 3296), Luigi's Cyclone, a laser and a
    15% hit on Peach. Seen and left open: the camera sits a little lower than the game's in one Battlefield replay
    (Luigi, frames 12016–12027), and Battlefield's background phase differs there (galaxy against sunset).
- **2026-12-22 · 6.7 part 8** — branch `step/6.7-3d-part8`: everything the 3D view still lacked, then a cross-check with the
  decompilation (owner's decision of 2026-12-17). Modules are in `crates/render3d/src/` unless "app" is said
  (`crates/app/src/viewer/sources/threed/`).
  - **Order of a frame in the game**, which most timing questions come down to: fighters' hitlag, animation and script, input,
    physics, map collision, accessories, attack collisions; then hair, HUD, camera; then effects and particles. An action the
    *collision* phase starts (landing, bouncing) hasn't stepped yet when the frame is drawn; one the *input* phase starts has.
    The last script step of an action runs on the frame another replaces it. Script clocks start a step early (`script.rs`).
  - **Action changes** (`script.rs`, `wardrobe.rs` `same_move`, `colanim.rs` `kept_from`): an action starts anew, partway or carried
    on. The game's change flags decide whether effects, colours, model parts and trails go on; the tables are from each
    fighter's code. Colour animations step once more for every change, also for those the replay hides because two happen
    within one frame (standing, falling or jumping in between: `stood_between`, `fell_between`, `jumped_between`).
  - **Hits** (app `effects.rs`, `effects/hits.rs`): the hitbox is picked by where it touches and by the damage dealt; trades use the
    attacker's last action one frame on; throws' hits without damage spark too (`taps`); a spark uses the way the victim
    faced *before* the hit. `effects/knock.rs` has the knockback formula, for what a hit did to someone on the ground: driven into
    the floor (0x406), buried, frozen (`Cues::struck`). The hurt pose of those comes from it as well.
  - **Hitlag**: only the special moves' effects stand still in it (`MoveEffect::stops`); effects shared by all fighters, sparks and
    particles run on. Sword trails and hanging joints stand still.
  - **Move effects** (`effects/moves.rs`): one table for the fighters' code; `Start` has the ways one begins, `keep` the states it lasts
    through. Effects started by code don't start again when an action is carried on.
  - **Particles** (`particles/`): one list for the whole scene, newest first, ties by generator order. Generators stop with their
    effect, their particles live on. Mirrored textures and pieces per joint are handled in `place.rs`/`draw.rs`.
  - **Items** (`item.rs`, `look.rs`, `held.rs`, app `items.rs`, `item_effects.rs`): state tables are read from the DOL; `look.rs` is what
    each item's code does to its model (spin, growth, fuse, charge size, hidden parts). Held items sit on the holder's hand and
    stand still with it. Lasers that hit on the frame they appear aren't in the replay and are worked out.
  - **Bodies** (`puppet.rs`, `facing.rs`, `stand.rs`, `rollout.rs`, `thrown.rs`): blending, shield tilt, lean, half turns, feet and bodies on
    slopes, Rollout and Egg Roll, captives held, swallowed or in an egg. A thrown fighter's animation is in the *thrower's* file.
  - **Hanging joints** (`sway.rs`, `chain.rs`, `gusts.rs`): hair, capes, tails, ropes and chains. They depend on what came before, so
    they run in from 90 frames earlier; the floor under them is the stage's (`ground.rs`), flat on moving platforms.
  - **Looks and faces** (`wardrobe.rs`, `shapes.rs`, app `wear.rs`): model parts, faces and hands from the scripts; Kirby's hats and copied
    moves (`copies.rs`); full-charge glows counted from the frames (`charged.rs`); props such as trophy stands, the respawn
    platform, Yoshi's egg and Kirby's star (`props.rs`).
  - **Shields** (`shield.rs`): a light shield's size and transparency come from the recorded triggers (`Look::pressure`,
    `PlayerState::trigger` in `twod/frames.rs`). This replaces part 7's "drawn at full press".
  - **Stages** (`stage_play.rs`, `stage_scene.rs`, `stage_scene/particles.rs`, `stadium.rs`, `big_screen.rs`, `sis.rs`): their own logic, lights,
    fog, shadows, FoD's mirror and jets, Whispy, Shy Guys, the big screen and its text. Files ending in `.usd` win over `.dat`.
  - **HUD** (`hud.rs`): marks, lenses and digits run one frame behind the fighters, as in the game. "GAME!" never shows: replays stop
    on the last hit's frame. Not done: the +1/−1 at a KO in time matches.
  - **Camera** (`gamecam.rs`, app `follow.rs`): items it follows, quakes by scripts, items, stage and Whispy, screen KOs, two steps before
    the first frame.
  - **Ids**: `PlayerState.character` is the *external* id (Samus 16, Zelda 18, Sheik 19); replays' post-frame events use the internal one.
  - **Comparing with Dolphin**: `tools/dolphin-ref/` still does it. A frame dump repeats its second picture, and long dumps slip by one
    frame now and then: compare the clocks before believing a difference of one frame. To measure a tint, draw ours without
    and with half of it and solve for the game's. `SVR_FX_DEBUG=1` prints the effects, hits, colours and items of a frame.
  - **Correction** to part 7: its shield break is state 205 in `timeout-dl-puff-ditto-v3.19.1.slp`, not frame 8389 of the FD fixture.
  - **Differs from the match on purpose**, because the replay doesn't record it: everything the game rolls dice for (decision log,
    2026-12-22), e.g. which of two hit sparks shows, dust directions, Battlefield's backgrounds, how fast a frozen fighter spins,
    Dr. Mario's pill colours.
  - **Still open, all small**: attacks of two items meeting make no spark; gusts of Bob-ombs and G&W's manhole; Ness turning in
    PSI Magnet; quakes of Yoshi's and Jigglypuff's rolls off walls; a frozen fighter bouncing off walls or KO'd toward the screen;
    the smoke ring of Samus's bomb; Zelda drifting toward the camera in one tumble (cause unknown); Mewtwo's tail settles a little
    differently; stages without a model in `stage.rs` (e.g. Hyrule Temple) stay 2D.
  - **Never compared with Dolphin** (written from the decompilation only): Samus's forward throw, wall and air grapples, Young
    Link's hookshot, Ness's yo-yo charges, Kirby's copies of DK, Mewtwo and G&W, Toad's spores, Kirby's copy of
    Bowser's breath, Falcon Kick and the tornadoes on slopes, Quick Attack along the ground.
- **2026-12-11 · I.1 (timeline issues)** — `viewer::events::EventLayout` replaces the `combined` bool. By-player rows are
  built in `TabEvents::tracks` from the `stocks.p*` tracks passed in; `viewer::tab::shown_rows` then hides those stock
  rows and orders player rows → markers → other event rows. Rows sort ranges before points so a point marker isn't
  painted under a long punish bar. An event's row is `actor_port`, falling back to `target_port`, so "Stock taken" sits
  on the taker's row while the stock-loss marks stay on the loser's row, as before. Timeline buttons: left
  seeks/drags, middle drag pans when zoomed, right does nothing on the timeline itself.
- **2026-12-11 · 6.1 (fix)** — `LaunchSpec::spawn` retries for up to ~0.5 s while starting fails with "Text file
  busy" (`ETXTBSY`). The `svr-dolphin` tests that write a fake Dolphin script and then start it failed now and then on
  Linux CI: another test thread forking at that moment keeps the script's write handle open until it `exec`s. Tests
  that start a freshly written executable outside `LaunchSpec` need the same `retry_while_busy`.
- **2026-12-12 · QA fixes** (an agent's hands-on pass under Xvfb, not owner issues; branch `step/I.1-qa-fixes`):
  - Library rows: the table's labels aren't selectable, so a click on a row's text selects it and a double-click opens
    it (selectable text took the clicks; only blank parts of a row worked).
  - Viewer at small widths: the transport bar puts its right-hand buttons on a second row (and wraps the rest) when
    the two groups don't fit, using their widths from the last frame; the timeline is capped to the bottom panel's
    width. Before, the overflowing row widened the panel's content and the timeline's end ran on under the side panel.
  - Welcome window: status lines wrap (`dolphin::tone_label`), and the window is at most the screen's width.
  - Timeline: overlapping ranges on one row (By player / One row) are stacked in up to 3 lanes
    (`timeline::range_lanes`); a click prefers the lane under the pointer; range labels only show with one lane.
  - 2D view: the HUD band is a share of the view's height (`HUD_SHARE`), not 66 px, and the HUD scales with the view.
    Drawings are stored relative to the view; with a fixed band the stage moved inside the view when it was resized or
    presented, so arrows drawn on a ledge ended up beside it.
  - Seen but not fixed: Save/Open do nothing without an xdg portal (rfd).
- **2026-12-12 · damaged replays in the library** (QA follow-up, `step/I.1-damage-feedback`): scans read only a
  replay's start and end, so one damaged in the middle (`broken-peppi-panic.slp`) was listed with its full length and a
  winner. When the shown viewer tab finds damage that its library row doesn't have, the app sends the new
  `IndexCommand::ReadWhole(path)` (additive, `crates/core/src/msg.rs`) once; the indexer reads that file whole
  (`svr_replay::read_whole_overview`), stores the corrected entry in its cache (kept across restarts) and sends it as
  `Upserted`. Only for files in the library and unchanged since they were read.
- **2026-12-12 · QA polish** (`step/I.1-qa-polish`): a session message in the top bar is at most 360 px wide (cut with
  "…", the whole text in its tooltip) so a long "Couldn't open …" no longer pushes the bar's buttons off the window.
  `--screenshot` reports a failure once (the job ends with it) and, with no tab open, gives the session's error
  (`Sessions::error`) instead of "the replay wasn't shown". Not changed on purpose: event types with no events keep
  their empty timeline row (an earlier step's test says so; the empty row means "none in this game").
- **2026-12-16 · I.1 event pop-ups** (`step/I.1-event-popups`, the owner's issue): per event type a "Timeline" and a
  "Pop-up" switch (side panel grid). `viewer::events::popup::active` is a pure function of the frame: events of the
  pop-up types shown from their first frame for `SHOW_FRAMES` (150), fading over the last `FADE_FRAMES`, newest
  `MAX_SHOWN` (3) first; painted in the view's top-right corner under the drawings, sized with the view. Defaults:
  `events::DEFAULT_POPUPS` (neutral win, missed tech, ledge option, punished habit), overridable with the new
  `Settings::default_popup_event_types` (additive, `crates/core`). A tab's choice is saved under its own key
  `popup_event_types` in `ViewState.display` (missing = defaults) and counts as unsaved when changed. The events list
  and E / Shift+E cover timeline and pop-up types.
- **2026-12-18 · I.1 HQ video sound and render speed** (`step/I.1-hq-audio`, the owner's issues): the transport bar shows
  a speaker button (mute, Shift+M, `viewer.toggleMute`) and a volume slider while the HQ video is shown
  (`BarState::sound`); `video::Sound::after` applies the actions; the tab passes the sound to `VideoSource::set_sound`
  (mpv `volume` / `mute`, set again only when it changes) and hands changes to the app (`take_sound_request`), which
  keeps them in its settings at once and writes the file when the pointer is up (`SvrApp::save_sound`). Renders:
  `userdir::Profile::Dump` adds `EmulationSpeed = 0`, `GFX.ini [Hardware] VSync = False`, `EnableCheats = True` and
  turns on `userdir::GAME_MUSIC_OFF` in `GameSettings/GALE01.ini` (`ini::ensure_line`). **Not run with Dolphin** (no
  ISO here): whether renders now dump faster than real time, keep every frame (the tail check allows 30 missing end
  frames), and have no music needs a render on a machine with Dolphin. Renders made before keep their music; the
  slider and mute work for them too.
- **2026-12-22 · 7.1 take-over** (`crates/takeover`; `TakeOverCommand` / `TakeOverEvent` in `crates/core/src/msg.rs`, the
  service runs in the app, no UI yet):
  - `code.rs` builds the codes, `ppc.rs` encodes the instructions, `setup.rs` writes the user folder
    (`<data>/dolphin/takeover/user`, separate from Watch and renders), `remote.rs` presses the save / load state hotkeys,
    `service.rs` runs it. The codes are tested on a small PowerPC interpreter in `code.rs`; it can't tell whether an
    address in the game is right, so changes there need a run with Dolphin.
  - Try it: `cargo run -p svr-takeover --example takeover -- <replay> <frame> <port>`; `--record DIR` saves the take-over
    as a replay (Dolphin's `SlippiRegenerateReplays`), which is how it was checked: inputs and state equal to the
    original up to N (but for the last digit of `y` on one frame of the entry), the taken port follows the controller
    from N on, the others keep the recorded inputs until the replay's end. `TakeOverConfig::record_to` could become
    "save this take-over as a replay".
  - Facts: at `0x8006b0dc` (once per fighter) `0x618(r31)` is the controller port the fighter reads and `0xc(r31)` its
    player; the pads are at `0x804c21cc`, 0x44 bytes per port, `+0x41` = 0xff when nothing is plugged in. The section
    in `Hotkeys.ini` is `[Hotkeys1]`. Dolphin's MemoryWatcher (Linux) shows game memory live; its socket path must be
    shorter than 108 characters.
  - `shouldResync` (position corrections) stays on before N and is switched off from N on inside the game.
  - **Checked:** Linux, on Xvfb, keyboard and simulated controllers, 1v1, doubles, Ice Climbers, quit and finished
    replays, going back after the end and after quitting. **Not checked:** a real GameCube adapter, Windows (there
    Dolphin makes the pipe itself, `\\.\pipe\slippibot1`; if that fails, `Running { again: false }` and F2 then F1 still
    work), replays older than 3.19 (none here), sound.
  - For 7.2: show the `notes` of `Starting`; when `again` is false say to press F2 first; a take-over closes with the
    app. Dolphin reads the controllers in the background too (`BackgroundInput`), so F1 / F2 also count while another
    window is in front.
- **2026-12-22 · 7.2 take-over in the viewer** (`crates/app/src/app/takeover.rs`): `T` or "Take over…" in the top bar pauses
  the tab and asks who to take over, what each other player does (keeps replaying / is free) and the lead-in; Enter starts.
  "Save on a marker" stores a `TakeOverPoint` in the new optional `Marker::take_over` (older session files load as before;
  an older app drops it when it saves). On such a marker `T` starts at once and the button says "Take over P2"; the
  marker editor can forget it again. The window then shows the service's notes, "Again" and "Close Dolphin".
  - `Here` is what the window knows of the frame on screen; it is read from the shown tab on every pass, so seeking while
    the window is open changes where the take-over starts.
  - Dolphin closes with the app when it is quit normally, not when the app is killed.
  - Not done: choosing the controller port in the window (`TakeOver::controller` exists), taking over with two people on
    the same side, "save this take-over as a replay" (`TakeOverConfig::record_to` exists).
- **2026-12-22 · 7.4 Dolphin over the view** (`crates/takeover/src/window.rs`, `ViewSpot` in `msg.rs`):
  - The app sends where the view is with `Start` and again (`Place`) when that changes inside our window; the service follows our
    window's own moves by itself, every 30 ms. The place is read after the layout: the app doesn't draw while idle.
  - Dolphin's windows are found by `_NET_WM_PID`. The game's is called "Dolphin" until the game runs, then "… | JIT64 SC | …"; the
    main window has the version alone, and is only put away once there is a game window.
  - Esc in Dolphin's window ends the take-over (a key grab on that window, not a Dolphin hotkey).
  - Tried with KWin (X11) on a hidden display: start, move, resize, Esc. Not tried: other window managers, scaled screens, Windows and
    Wayland (there a normal window should open at the view's place; on Wayland the place isn't known, only the size).
  - With the side panel hidden, or in fullscreen, Dolphin covers the app's take-over window; F1, F2 and Esc still work.
  - Testing on a hidden display with the GPU: Xvfb with Mesa's zink on the NVIDIA Vulkan driver
    (`__GLX_VENDOR_LIBRARY_NAME=mesa MESA_LOADER_DRIVER_OVERRIDE=zink LIBGL_KOPPER_DRI2=1`).
- **2026-12-22 · 7.5 an opponent that reacts** (`crates/takeover/src/react.rs`; `TakeOverRole::Reacts` and `Reaction` in `types.rs`):
  - It replays until it is in hitlag from a hit of the person taking over, or grabbed or thrown (by anybody: in doubles a
    partner's grab counts too). A hit from before the take-over doesn't count.
  - **DI** is the stick held through hitlag and 3 frames more (random: 8 directions or none), also as the *previous* stick, so it isn't
    smash DI. During a throw "away" and "toward" are worked out anew each frame, since throws swing it round.
  - **Techs**: no timing needed. The game asks for "L pressed less than 20 frames ago and not in the 40 before" (`0x680`, `0x684` in
    the fighter), and we write those two. The stick picks in place, left or right.
  - **CPU**: the slot's type becomes CPU at the first hit; the behaviour type (`0x1A94`) switches per frame between 4 (plays) and 5
    (reads the controller, so our inputs count). `0x800A101C` resets it before each use. Recovery starts past the ledge in the air
    and out of hitstun, until it lands. The ledge distances are there for the six tournament stages; on others it doesn't recover
    by itself.
  - Our memory sits in front of the code itself (`bl` over it), so save states cover it. Same inputs from the same save state give the
    same DI: nobody manages that by hand, a bot does.
  - Nana goes on by herself once Popo reacts.
  - Tried in Dolphin with a bot that reads the game's memory and attacks: Puff on FD (all DI and tech choices, throws, recovery,
    respawn, F1), Ice Climbers on Battlefield. Not tried: other characters' recoveries, doubles, a person at a controller.
- **2026-12-23 · 6.8 the 3D view's sound** (`crates/render3d/src/sound/`, `threed/sounds.rs` and `threed/sounds/`, `crates/app/src/audio.rs`):
  - In `render3d`: `library.rs` and `bank.rs` read the disc, `program.rs` and `mixer.rs` play the sound programs, `reverb.rs` the
    effects, `cues.rs`, `crowd.rs` and `floors.rs` the tables that pick a sound. In the app: `sounds.rs` lists all sounds of a match once
    (`own.rs` = characters' own, `around.rs` = stages, items, crowd, announcer), `follow.rs` hands them to `audio.rs` as the player goes.
  - A sound's id is group × 10000 + index. 540000 is "none", 540001 stops the one on its track.
  - **Checked against Dolphin** with a log of every sound the game starts, 19 matches: 30239 the same, 1073 missing, 608 too many. Many of
    those are only another pick of a random voice. Our mix of the game's own list has the level (+5%) and the tone (within 1 dB from band to
    band) of Dolphin's audio dump.
  - **Checked in the app** on a hidden display with a sound server of its own: play, pause, step, jump, slower, mute, no sound server.
    Not heard on Windows (it builds there in CI).
  - Known gaps: music; the burning crackle when nothing visible set it off; a landing and a hit on one frame; clanks and phantom hits; PK
    Thunder's loop; which voice of several is picked; when the crowd starts chanting. The mixer has no 64-voice limit and leaves out the
    tiny delay between the ears.
  - `cargo run --release -p svr-render3d --example mix -- <iso> <list> <out.wav>` mixes a list of `frame id volume pan track` lines.
  - Volume and mute are the HQ video's (Shift+M). At other speeds sounds keep their pitch and only start sooner or later.
  - Testing sound without making any: a private PipeWire (`XDG_RUNTIME_DIR` of its own, a null sink) with WirePlumber and its hardware
    monitors taken out, on a D-Bus of its own. Without WirePlumber streams get no ports.
- **2026-12-23 · 9.3 frame data** (`crates/analysis/src/framedata/`):
  - `FrameData::load(&mut GameFiles)` reads all 27 characters in about a second (release build): not on the UI thread. **Nothing in the app
    calls it yet**; 9.2 should take an `Option<&FrameData>` and the app load it once when a disc is set.
  - `data.get(internal id)?.state(action state)?` is a `Move`: `hit_at(age)`, `active()`, `startup()`, `free()` (IASA or the end),
    `lands_with_lag(age)`, `invulnerable`, `charge`. `framedata::shield` has `advantage`, `best`, `from_shield`, `punish`.
  - Print a character's: `cargo run --release -p svr-analysis --example framedata -- <iso> <internal id>`.
  - **Checked against the owner's replays** (60 to 150 games): 952 of 952 hits on a frame with a hitbox; moves nobody cut short end on
    `total`; 24274 of 24588 jumpsquats, 4910 of 4921 landing lags and 11727 of 11728 "lands with lag or not"; 480 of 497 blocked hits free
    the defender on the computed frame. **And against libmelee's table:** 415 of 466 normals and grabs are the same; in the others its
    recording stopped early or counts from another frame, but for tether grabs, whose reach the game ends sooner than the script.
  - Landing lag counts by the frame the move *would* have been at next, not its last one in the air.
  - Not in it: reach and pushback, light shields, stale moves, projectiles, throws' damage, and how long the parts of a multi-part special take
    together (each state is a move of its own; `from_shield` only knows up and down specials whose first part hits).
- **2026-12-23 · 9.2 why was this punished?** (`crates/analysis/src/attribution/`; `EventThresholds::attribution_frames` in core's settings,
  30 frames, no UI yet):
  - `analyze_replay(&replay, &thresholds, Option<&FrameData>)`, or `analyze(&Inputs, …)` with what the app has already worked out. One
    `Attribution` per conversion and per stock lost without one, 1v1 only. `event` + `frame` + `port` name the 5.1 event it belongs to
    (for a self-destruct `frame` is the death). `CLASSES` and `SUBCATEGORIES` are the registry; `automatic: false` ones only a coach can give.
  - `cargo run -p svr-analysis --example attribution -- <replays>` prints them, `--count` how often each comes up. Over 300 of the owner's
    games: 42 % unclear, 30 % a decision (whiffed moves alone 18 %), 14 % beaten in neutral, 8 % execution (missed L-cancels 6 %).
  - **Not known: how often it is right.** The labelling sheet is still empty; the sentences were only read through and a handful of
    fixture frames checked by hand.
  - `missed-tech` almost never comes up: whoever is hit after a missed tech is still in the same conversion for 5.0, so there's no new
    opening to explain. 5.1's `tech-chase` and 9.1's tech check show those.
  - Without a disc: no `ran-into-hitbox`, no "how many frames earlier", and a move that was hit before it came out counts as whiffed
    (medium confidence).
- **2026-12-23 · 9.7 the analysis in the viewer** (`crates/app/src/viewer/analysis/`, beside `viewer/events/`, not in `timeline/tracks/`;
  `ViewerTabState::reviews` in core; the summary is also in `library/details/`):
  - `model::compute` works out everything for one game (9.2's verdicts, 9.4's habits, 9.6's punishes and DI); `model::judge` lays the coach's
    reviews over the verdicts. **Show and count `Judged`, never `Attribution` itself**, or the coach's word is lost.
  - `service::analyse_replay(&replay, &Prefs)` is for background threads: it reads the frame data of the characters in the game from
    the disc once and keeps it for the app's life. Without a readable disc the analysis runs without, and the section says why.
  - The details panel shows what was found, without reviews: those are in session files, which the library doesn't read. For 9.8: to count
    reviews in a report, read them from the sessions the user picks.
  - Not compared with "what the matchup usually gets" (9.6's `Benchmark`): that needs the whole library, so 9.8 should build it. Missed kill
    confirms need it too and aren't in the summary for the same reason.
  - `PlayerState` (2D view) now has the C-stick, the held buttons and both triggers.
  - The two rows are there before the analysis is, so the buttons above the timeline do not move when it arrives. **Test harnesses must
    hand a frame's key commands to the first pass only** (egui runs a frame twice when a new `Grid` appears), as the app does.
  - A habit is listed from 9.4's own limits: the situation came up 5 times or more and one option was over 60 % of them.
- **2026-12-24 · I.1 whole-app bug hunt** (`step/I.1-bug-hunt`, asked for by the owner; not from `issues.txt`). What later work should keep:
  - **Sessions:** numbers out of range in a session file are clamped when it is read (`session::MAX_FRAME` is the last frame a marker or
    layer can be on); tabs with the same id get their own. What the user does while a session loads counts as a change. Quitting while a
    pack is being exported waits for it; a second close doesn't.
  - **Library:** a scan that a command interrupts starts again instead of ending, and so does one after the watcher lost events.
  - **Text fields for one of several things** (a student, a marker) need that thing's id in their widget id: egui keeps the undo history by
    id, and `Ctrl+Z` brought in another student's notes, which were then saved.
  - **Undo** brings back shapes and deleted layers only; a layer's name, rule, view, eye and place stay as they are now
    (`layers::keep_settings`). An eraser drag that is cut short is an undo step.
  - **Questions** (`egui::Modal`) get the keys: `take_commands` takes none while one is open, except the cheat sheet. In fullscreen and
    while presenting, Esc closes only windows that are on screen, and switching to the library leaves fullscreen.
  - **Games of 3 or 4:** players out of stocks have no frames any more; `Game::from_replay` goes on with `None` for them.
  - **Peach's float** (`states::floating`) isn't a special move. Hits before 3.8 have no DI verdict (no hitlag recorded).
  - **Data from the disc** can be anything: `f32::clamp` panics when its limits are NaN or the wrong way round, also in release builds.
  - Known and left alone: Jigglypuff's and Kirby's jumps from the ledge are still the option "drop", not "drop jump" (the owner's call: 22 of
    P2's 44 "drop"s in the DL ditto fixture would change, and its test says 44). A second running app shares the first one's recovery file.
- **9.8 (student report, 2026-12-23):**
  - `svr_analysis::report`: `facts()` for one game (run it in parallel), then `build()` for the whole. A `Report` is sections of rows, and
    **every row carries the moments it counts** (game and frame); a new number should too, or it can't be opened.
  - "Earlier to later" is the older half of the games against the newer half, and needs 6 games. The charts show every game and an
    average of the last five.
  - A coach's reviews count only from tabs that are open (`OpenTabs::reviews`): session files aren't searched. The report says so.
  - 71 games with 11 to compare with took 1.7 s on the development PC, on all cores. Replays that can't be read are counted and named.
  - To look at the page: `SVR_REPORT_PAGE=/tmp/x.html cargo test -p app the_page_stands_alone`. As text:
    `cargo run --release -p svr-analysis --example report -- <code or P1> <replays>`.
  - The proportional font has no arrows (they draw as boxes); `the_fonts_have_every_character_of_it` catches that.
  - `svr-dolphin`'s stand-in Dolphin is stopped with SIGINT, which a job started with `&` in a script ignores: run the tests in the
    foreground, or `render_queue_with_a_stand_in_dolphin` fails after 30 s.
- **9.9 (agreement with the coach, 2026-12-23):**
  - `svr_analysis::attribution::agreement::Agreement::add(verdicts, reviews)` per game, then print it. The command is
    `examples/agreement.rs`; R4 §7 has the instructions for the owner.
  - Verdicts are worked out again with today's rules, so after changing a rule the same session shows whether it got better.
    Reviews whose punish is no longer found are counted apart. It uses the default event thresholds, not the user's.
  - Dismissed reviews and those the coach left unclear are neither right nor wrong; the app's own `unclear` is "undecided".
- **10.1 (shareable sessions, 2026-12-23):**
  - `crates/app/src/session/pack.rs`: `export` and `import`, on threads of their own (`Sessions::export_to`, `unpack`), so that a big pack
    doesn't hold up saving. "Export to share…" is in the Session menu. Packs open like sessions: Open…, a drop, `--session`.
  - HQ renders are optional; they go into the student's render cache unless that has its own of the same replay.
  - A replay that wasn't found, or changed since, isn't in the pack; the message names it. Its tab still goes along.
  - Unpacked packs stay in `<data folder>/packs` until somebody deletes them; there is no button for it yet.
  - A plain `.svrsession` from somebody else still has its paths believed (4.2), so share packs.
  - File dialogs go through the desktop portal: on a private Xvfb they'd open on the user's real desktop. Don't click them in tests.
- **First pre-release (2026-12-23):** `v0.1.0-rc.1`. In its first run the AppImage crashed once with "Bus error" at the start on the Ubuntu
  24.04 runner (mounted through FUSE); the job passed when run again, and the same file started 60 of 60 times on the
  development PC. Not explained. If it comes back, get a core dump before running it again.
- **10.2 (student profiles, 2026-12-23):**
  - `svr_core::students` (the file), `crates/app/src/library/students/` (`store`: I/O thread, `sessions`: the search, `mod`: list and page).
  - The browser's player filter takes several players with `|` between; a name with a `|` in it can't be searched whole any more.
  - Sessions are looked for among those the app has opened or saved: the recent list now remembers 300 and still shows 10. Replays that were
    moved since aren't recognised there until the session is opened and saved again.
  - The report button uses all their games of two, not the filter that was set in the list.
  - `app/fonts.rs`: the normal font falls back to the monospace one, so arrows in tooltips are no longer boxes. Tests with a plain
    `egui::Context` still have egui's own fonts.
- **11.1 (easier start, 2026-12-23):**
  - Ask `app::disc::path` for the disc, never `settings.iso_path` directly. New windows go through `app::windows::centred`; add them to
    `close_window` in `main.rs` so that Esc closes them.
  - Texts name things by what they do for the reader: "Make HQ video", not "Render HQ"; "Melee disc and Dolphin", not "Dolphin".
  - A window's top edge stays where it is when it grows. Centred by its middle, the button under the pointer moved away.
  - Not tried by hand: Windows, and the file dialogs.
- **11.2 (viewer for newcomers, 2026-12-23):**
  - `viewer/tab/side.rs`: the panel's pages. Tests open one with `Harness::page` before they click in it.
  - `viewer/tab/views.rs`: `ViewerTab::view()` is what's on screen, `set_view` sets it, `view_problem` says why one can't be shown.
    `ViewerPrefs` (view, page, tips) is kept in the settings; the app hands it to the tab shown and stores changes.
  - `ViewerTab::say` shows a note over the view for 3.5 s. Use it whenever a key or button can't do anything.
  - `Delete` removes the drawing shown; with that, no command is reserved for later any more, and `CommandDef::available` is gone.
  - Drawings made over 3D before this step say "2D" and don't show over 3D: set "Over" to 3D.
  - The event thresholds still have no window: only the settings file changes them.
- **11.3 (user guide, 2026-12-23):**
  - **Whoever changes what the user sees also changes `docs/guide/`.** Tests in `app/help/tests.rs` fail when a default key, an event type or a
    kind of mistake is missing there, when a link leads nowhere, or when a page uses markdown the app can't draw. Button names aren't checked.
  - `app::help::button(ui, Page::…)` is the "?" beside something; `help::open` opens a page from anywhere.
  - Pictures are for GitHub only (the app leaves them out). They show the 2D view and the fixtures: no game graphics, no real players.
  - The guide was read by somebody who didn't know the app (a fresh agent) and checked against the code by another. Not yet by a real new user.
- **9.10 (tuning the verdicts, 2026-12-23):**
  - Results and reasons: R4 §7. The 90 % is on the games the rules were tuned on. Fresh reviews go through `examples/agreement.rs`; keep them apart
    from the first six games, or the check is worth nothing.
  - `Case::out_at` says from when a move can hit, `None` without the disc: tests with made-up frame data use `FrameData::made_up`.
  - Known and left alone: a missed L-cancel after a hit on shield that would have been unsafe anyway still says `missed-l-cancel`;
    self-destructs on purpose are only recognised in a game that was quit.
