# R2 — 2D renderer assets (animations, stages)

**Date:** 2026-12-08 · **Machine:** CachyOS, AMD Radeon 880M (RADV/radeonsi) · **Result:** keep 2.2's shapes as the
always-available view; add **character outlines from Slippi Lab's animation data** (downloaded at first use, never
committed) as 2D v2 (F.3); and add an optional **"HQ 3D" render backend** that turns a replay into a frame-exact video
with [melee-3d-viewer](https://github.com/briandle00/melee-3d-viewer) running in a hidden browser, using the user's own ISO.

## What exists (survey)

| Project | What it draws | Where its data comes from | Licence |
|---|---|---|---|
| [Slippi Lab](https://github.com/frankborden/slippilab) (frankborden) | 2D: filled character **outlines** per animation frame, stage lines, HUD | `public/zips/<character>.zip`: one JSON per animation name (`Wait.json`, …), each an array of per-frame SVG path strings. Made from the game's models, so the data is Nintendo's, not covered by the code licence | MIT (code) |
| [@gcpreston/slippi-viewer](https://www.npmjs.com/package/@gcpreston/slippi-viewer) | Slippi Lab's renderer as a package (what the owner's SchluepfigerBot-Server site uses) | Same zips, fetched from Slippi Lab at a pinned commit | MIT |
| [melee-3d-viewer](https://github.com/briandle00/melee-3d-viewer) (briandle00, a Slippi Lab fork) | **Full 3D**: real stages, fighters, effects, items, HUD, from the user's game files | The user's own extracted NTSC 1.02 ISO (a flat folder of `.dat` files + `main.dol`). Nothing game-made in the repo except one small table (below) | MIT, with caveats below |
| react-slp-viewer, 0xburn's Slippi Lab fork | 2D, Slippi Lab style | Slippi Lab's data | MIT |
| [HSDLib](https://github.com/Ploaj/HSDLib) | Melee `.dat` reader/editor (C#), not a renderer | — | MIT |
| slippi-visualiser, meleeDat2Json, FinModelUtility | 2D/3D viewers and converters | ISO extraction | **no licence** (can't use) |
| doldecomp/melee, melee-sim-light | The game's decompiled C; a simulator built from it | — | **no licence** (can't use) |

Our repo is GPL-3.0, so it may include MIT code (with its notice). It must not include game data, extracted or
derived, in any form.

## Options, measured

### 1. Shapes only — what 2.2 shipped
Port-coloured ellipses sized per character, measured stage geometry (main stage, platforms, ledges, blast zones for
the 6 legal stages + fallback), HUD. No assets, instant seeks, pure function of the frame. Stays the default view.

### 2. Slippi Lab's outline animations (the look of the owner's website)
- Fox's zip: 185 animations, e.g. `WalkFast.json` = 201 frames of SVG path strings. All characters: ~88 MB at
  Slippi Lab commit `7ec0a2fe8ffb764f11d79b5acb1af1666798f957`; that repo's `frontend/scripts/zips.json` lists sha256 hashes.
- The data is Nintendo's (traced from the game's models), so it **can't be committed or bundled**. It can be
  downloaded at first use from the pinned commit, checked against the hashes, and cached in the app data dir. The
  user's website already does the same.
- In egui: parse each path once (`lyon` for tessellation), cache meshes per (character, animation, frame), pick the
  animation from action state + `state_age` the way Slippi Lab does (action state id → animation name table, which
  is code, MIT). Colour by port as now.
- Cost: a few days. It is still 2D: flat silhouettes with no stage art.

### 3. Extract from the user's ISO
- Reading the ISO is easy: a GameCube disc's file table (FST) + `main.dol` extracted in **31 lines** of Python
  ([`R2-test/gcm_extract.py`](R2-test/gcm_extract.py)), giving 1001 files. A Rust version is the same size.
- Turning `.dat` files into animation outlines or 3D in Rust means an HSD scene graph reader, joint animation,
  skinning and a GX material model: that is what melee-3d-viewer's `src/render3d/` is (**~41,500 lines of TS**).
  Porting it is not worth it. Using it as-is is option 4.

### 4. melee-3d-viewer as an offline render backend (new; tested)
Tested at commit `d58321cd` (2026-11-28), served by its Vite dev server on `127.0.0.1`, driven by Playwright's
Chromium headless, with three fixtures and the owner's own NTSC 1.02 ISO extracted as above.

| Check | Result |
|---|---|
| Picture | Real Fountain of Dreams stage, Fox and Jigglypuff models with animations, effects, timer, stocks and percents |
| Load a replay | **~1 s** with hardware GL (`--use-gl=angle --use-angle=gl-egl --ignore-gpu-blocklist`; Vulkan also works). Chromium's default software GL (SwiftShader): 125 s, unusable |
| Seek +1 frame | 10–20 ms; +30 frames 156 ms |
| Playback | 60.4 fps |
| Jump vs. play | Frames 330/345/360 reached by a jump vs. played up to: fighters, HUD, timer and camera identical; ~0.5 % of pixels differ (only the stage's ambient particles and reflections) |
| Capture via browser screenshots | 1.3–2 fps (Playwright overhead, not the renderer) |
| **Capture inside the page** (seek → wait for its `frame` message → 2 rAF → `drawImage` + `getImageData`) | **26 fps at 836×687**, 120 frames; a 3-minute game ≈ 7 min. Needs `preserveDrawingBuffer: true` at `src/render3d/renderer.ts:744`, or a capture hook after the draw |
| Sound | **None** in the 3D player; only the GX player (below) has sound |

How it is driven: `embed.html?replayUrl=…&frame=…&controllers=off` in an iframe; it takes `postMessage`
commands (`load`, `seek`, `play`, `pause`, `range`, …) and posts `frame`, `loaded`, `failed`, `renderer`, `track`, `warming`
to its **parent only** (so it must be framed, e.g. a tiny host page).

Caveats:
- **Its "GX player" (`gx.html`) and "Export Video" must not be used.** They run `public/gx/gx-core.wasm`, built from
  melee-sim-light, which compiles the unlicensed decompilation. A production build copies `public/gx/` into `dist/`, so
  our build must delete it.
- The 3D renderer's behaviour is **written from the decompilation** (its README says so; 21 of 141 files cite decomp
  function names), and `item-animations.generated.ts` (13 KB) is generated from the decomp's item tables. The bundled
  noclip notice says parts were "reverse-engineered, and not in a clean-room manner". The project is MIT on its face,
  but this is the same grey zone most Melee tooling lives in. Fine to **use**, risky to **vendor into our repo**.
- One maintainer, 0 stars, fast-moving: pin a commit.
- Needs a Chromium-family browser on the machine (Chrome/Chromium/Edge; Windows always has Edge) driven headless over
  the DevTools protocol. This doesn't conflict with R0b's "no browser in the app": nothing user-facing runs in it.

Compared with frame dumping through Dolphin (6.2 / R1): no Dolphin config, window or real-time limit, and each video
frame maps exactly to the replay frame we seeked to, so 6.3's sync check is trivial. Dolphin has sound and
is the real game; it is still needed for "Open in Dolphin" and take-over (R3/7.1).

## Recommendation

1. **2.2 v1 (shipped) stays** as the default, instant, asset-free view.
2. **F.3 = 2D v2 with Slippi Lab's outline animations**, downloaded at first use (pinned commit + sha256, cached in the
   app data dir, never in the repo or installer); fall back to v1 shapes when not downloaded. This is what the owner's
   website shows.
3. **New step 6.5: "HQ 3D" render backend** for 6.2's queue, as an alternative to Dolphin frame dumping:
   - extract the ISO's files once into the app data dir (Rust FST reader; validate NTSC 1.02);
   - fetch melee-3d-viewer's build at a pinned commit, built **without `public/gx/`** (how it gets to the user — built in
     our CI as a release asset, or built on first use — is the owner's call; it should not live in this repo);
   - serve it on `127.0.0.1`, drive a system Chromium/Edge headless over CDP with hardware GL flags;
   - per frame: seek, wait for `frame`, read pixels in the page, stream raw frames to ffmpeg (H.264, short GOP);
     write the same sidecar JSON as 6.2 (`startFrame`, `frameCount`, `verified: true`);
   - silent video (no sound from the 3D player).
4. **Don't port the 3D renderer to Rust**, and don't use its GX player or Export Video.
5. Later (not scheduled): a live 3D view would need an embedded browser in the app, against R0b; revisit only if the owner wants it.

## Reproduce

All in a scratch dir, nothing committed:

```sh
git clone https://github.com/briandle00/melee-3d-viewer m3d && git -C m3d checkout d58321c
npm --prefix m3d install --ignore-scripts      # 171 packages, all registry.npmjs.org with integrity hashes;
                                               # the only install script is esbuild's, not needed
python3 R2-test/gcm_extract.py <your Melee 1.02 ISO> m3d/game   # flat folder + main.dol
# patch m3d/src/render3d/renderer.ts:744 → preserveDrawingBuffer: true   (for in-page capture)
npx --prefix m3d vite --host 127.0.0.1 --port 5173      # dev server, loopback only
```

Copy [`R2-test/host.html`](R2-test/host.html) to `m3d/public/` (it frames `embed.html` and relays its messages) and a
fixture to `m3d/public/replays/`. With `playwright-core` + its Chromium installed:
[`R2-test/glprobe.mjs`](R2-test/glprobe.mjs) prints which GL backend each flag set gets;
`node R2-test/inpage.mjs 400 120` measures in-page capture over 120 frames from frame 400 and saves one frame as
`inpage-sample.png`. Game files and fixture copies stay outside the repo.
