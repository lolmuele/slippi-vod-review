# R3 — Player take-over approaches

**Date:** 2026-12-08 · **Machine:** CachyOS (Linux) · **Result:** a replay → Training Mode savestate exporter
already exists as a Rust crate (`tm_replay`, MIT) and works on our fixtures; it is the stage A route. A patched
playback (stage B) looks possible **without forking Dolphin**: one Gecko code in our own playback user folder
plus a comm-file flag. Stage B is untested and needs a spike.

The goal from the plan: at frame N of a replay, control port X with a real controller, with the game exactly as
in the replay.

## 1. Does it exist already?

Yes, in the Training Mode route:

| Tool | What it does | Source / licence |
|---|---|---|
| **rwing** (Alexander Harrison, TM-CE maintainer) | Replay viewer with an *Export* button that writes a Training Mode savestate (`.gci`) for the frame on screen. A [setup guide](https://github.com/AlexanderHarrison/HOW-TO-SETUP-RWING-REPLAY-TAKEOVER) walks through exporting and importing it. | Closed (the guide repo has no code) |
| **[Melee Improover](https://github.com/Fiction52s/Melee-Improover)** | Exports TM savestates for the moments you pressed a "clip" button during play (default D-pad down), from the `.slp` files. Its README: "work is still being done to get exported savestates fully functional". | GPL-3.0, C# app + a small Rust lib |
| **[`tm_replay`](https://github.com/AlexanderHarrison/tm_replay)** | The library both use: `construct_tm_replay_from_slp(game, human_port, frame, duration, name, flags) -> Vec<u8>` (a `.gci` file). Reads replays with `slp_parser` (Apache-2.0, same author). | **MIT** |
| [Slippi feedback #417](https://project-slippi.nolt.io/417) | "Replay take over", including a "return to script" idea | Feature request; not built into Slippi |

The guide's flow:
1. In Slippi's Dolphin, set memory card slot A to a **GCI folder** (`User/GC/USA/Card A`).
2. Export the `.gci` from rwing into that folder.
3. Start **Training Mode – Community Edition** (TM-CE, an ISO patch the user applies to their own Melee ISO).
4. In the Lab, open *Import* and pick the file.

TM-CE then has the situation as a Lab savestate. Its *Recording* features matter here:
- the CPU can play back the recorded inputs of the other player;
- "Takeover HMN or CPU playback at any point";
- re-saving and re-recording.

These cover "what the other player does" (plan 7.2) without our own work.

**TM-CE source licence:** its README forbids LLM use and reuse of its source ("NOT free for LLMs to use and copy
from"). No TM-CE source was read for this report. The app would only write files that TM-CE imports and launch the
user's own TM-CE ISO; it never contains TM-CE code. 7.1's implementer should keep it that way.

## 2. The owner's current workflow

The plan mentions a "savestate → TM CE" route the owner uses. Its exact steps weren't asked for: these steps
were done without questions. **Open question for the owner:** is it the rwing flow above, or another one (e.g.
Dolphin savestates)? The recommendation below assumes the rwing flow and automates its file steps.

## 3. Dolphin savestate route (save in playback, load elsewhere)

Not viable on its own; reasoned from the sources, not tested:
- **Builds don't match.** Dolphin savestates only load in the same Dolphin build. Playback is Ishiiruka 3.7.0, while
  Slippi's netplay Dolphin is now mainline-based (`mainline_installation.ts` in the Launcher).
- **The playback code stays in RAM.** It hooks the game's per-frame code (`Playback/Core/*.asm`, e.g.
  `RestoreGameFrame` at `8006b0dc` overwrites each port's inputs from the EXI device). Loaded anywhere else, those
  hooks still ask an EXI device for replay frames. Removing them is the same work as stage B.
- **TM-CE is a different game image.** A state from the vanilla ISO can't become a TM-CE Lab state.

## 4. Rebuilding the state from `.slp` data: `tm_replay`

What it writes, for both players (from its `CharacterState`):
- position (and previous position), airborne, ground index;
- action state, its frame, speed and blend, direction;
- percent, jumps, stale moves;
- the four velocity vectors, hitlag, hitstun/knockback timers, ledge/respawn intangibility;
- the state flags and character variables;
- stick, C-stick, trigger and held buttons, input timers, smash-charge state.

It also writes up to 3,600 frames of each player's inputs as TM recordings, so the CPU can replay the opponent.

**Measured here** ([`R3-test/`](R3-test/)): an export every 37 frames of each 1v1 fixture, read back with
`tm_replay::read_tm_replay` and matched to the replay by position.

| Fixture | Exports | At the requested frame | Moved back: median / max |
|---|---|---|---|
| `ko-ps-roy-puff-v3.19.1` | 65 | 25 | 66 / 462 frames |
| `lras-fod-fox-puff-v3.19.0` | 35 | 25 | 0 / 278 |
| `ko-fd-puff-falcon-v3.20` | 156 | 122 | 0 / 205 |
| `timeout-dl-puff-ditto-v3.19.1` | 777 | 759 | 0 / 250 |

- No export failed on these fixtures. `doubles-lras` is refused (`NotTwoPlayerGame`).
- **It moves the export back** to the nearest earlier "safe" frame for every character:
  - no hitlag;
  - not grabbed, thrown, dead or respawning;
  - no attack hitbox active.

  In combo-heavy games that is often ~1 s, and up to 7.7 s here. The app must show the frame it really used.
- **Known gaps** (its own doc comment):
  - no items or projectiles;
  - no animation blending;
  - special action states are refused;
  - Zelda can't be the CPU (a TM bug);
  - 2 players only;
  - replays from Slippi ≥ 3.16;
  - at most 3,600 frames of inputs.
- **Not reconstructed (not in the replay):** stage state (Stadium transformations, FoD platforms, Randall), RNG and
  the camera start from TM-CE's defaults. So the exported situation is close, not exact.
- **It panics** on an out-of-range frame (`index out of bounds: the len is 1489 but the index is 2000`). The app
  must check the range and catch panics, as `crates/replay` does for peppi.
- **Frame index:** `frame` counts from the first frame (index 0 = frame −123).
- **Not tested here:** importing the files in TM-CE. That needs the TM-CE ISO and pressing through its menus, and
  there is no input tool on this machine. rwing users do this daily, and the format is the one TM-CE reads.

**Licence and game data (owner's decision).** `tm_replay` is MIT, but it compiles in four binary files:
- `savestate_matchinit.raw` (54 KB): a Training Mode savestate "generated with two sheiks on FD";
- `fn_table.raw` and `special_fn_table.raw`: "computed from the Start.dol", the game's executable;
- `gci_header.raw`: a memory-card header.

Depending on the crate ships these in our binary. The first three come from the game. That touches the decision
"never commit or publish game data" (R2). Options:
- **(a)** Accept them as tiny functional data, as rwing and Melee Improover do.
- **(b)** Generate the function tables from the user's ISO at first use (the crate has an `extract_fn_table`
  example), and ask the author about the match-init state.
- **(c)** Skip stage A and go straight to stage B.

**Decided for now (2026-12-08): (b).** Nothing derived from the game ships with the app. The owner was asked on
PR #23 and may still choose (a); see the decision log in `plan.md`.

## 5. Patched playback (stage B)

What playback does each frame (slippi-ssbm-asm, GPL-3.0; Ishiiruka `EXI_DeviceSlippi.cpp`, GPL-2.0):
- `RestoreGameFrame` (`8006b0dc`) copies each port's recorded **inputs** (stick, C-stick, trigger, buttons, and
  UCF's raw stick byte) into the player block.
- Only when **resync** is on does it also overwrite the **RNG seed, x/y position, facing and action state**, and the
  percent.
- **Resync is a comm-file setting:** `"shouldResync"` (default `true`), read in `SlippiReplayComm.cpp` and passed to
  the game in the playback settings. We can turn it off without patching anything.
- Nana's inputs are computed by the game unless resync is on.
- The game ends when the replay's frames end, or past `endFrame`, as now.

A take-over therefore needs:
1. `shouldResync: false` in the comm file.
2. After frame N, port X's player-block inputs must come from the real controller instead of the replay. This is one
   **Gecko code** that runs after `RestoreGameFrame` in the same per-frame path. For port X, once the frame index ≥ N,
   it copies the game's own pad status for that port (which the game still polls every frame) over what the replay
   wrote, including UCF's raw byte.
3. A controller on port X in our playback user folder (`Config/Dolphin.ini` `SIDevice`, `GCPadNew.ini`).
4. The code in `GameSettings/GALE01.ini` of **our own user folder** (`-u`, from 6.1), enabled with cheats on and
   rewritten before each launch with N and X.

There is no Dolphin or ASM fork, and nothing changes in the user's Slippi install.

What it gives:
- **Exact state:** the real game reached frame N by playing the replay, with items, stage and RNG included.
- **No ISO patch and no menus.**
- **The other player keeps replaying their recorded inputs.** "Stand still" would need a second patch (zero their
  inputs); "second controller" is the same code for both ports.

Risks, to check in a spike:
- **Where to run the code:** the hook point after the overwrite and before the game reads the inputs (the
  player-think path).
- **Pads during playback:** whether pads are polled and connected in playback Dolphin.
- **Rollback and fast-forward:** `rollbackDisplayMethod`, and seeking, which uses playback's own savestates. A jump
  back before N must hand control back to the replay.
- **The end of the replay:** it ends the game early if the take-over lasts longer than the rest of the replay. The
  workaround is to start takeovers well before the end, or to patch the end check later.
- **Inputs on screen:** the playback HUD shows recorded inputs.

**Effort:** a spike of ~1–2 days (PowerPC Gecko code, keyboard-as-controller test in a nested session), then ~2–3
days to wire it into `crates/takeover` with the 6.1 launcher. That's less than the plan's "fork Dolphin" estimate
for 7.3.

## Recommendation

- **7.1 (stage A): export a TM-CE Lab savestate with `tm_replay`**, if the owner accepts its embedded data (§4,
  option a or b).
  - Given `(replay, frame, port)`: convert the frame to an index, check the range, catch panics.
  - Write the `.gci` into the GCI folder of Slippi's netplay Dolphin (`User/GC/USA/Card A`). Offer to switch slot A
    to "GCI Folder" there, with permission.
  - Launch the user's TM-CE ISO, and show the remaining menu steps (Lab → Import → the file, named after the replay
    and frame).
  - Show the frame actually exported, and refuse items-heavy, special-state or doubles situations with a clear
    message.
  - Needs: a TM-CE ISO path (a third file next to the 6.1 Dolphin and ISO settings), and the netplay Dolphin's
    location (the Launcher's `netplay` folder, found like 6.1's `locate.rs` does for playback).
  - Expected time from "paused" to "playing" is about 20–30 s, mostly TM-CE's menus.
- **Run the stage B spike before 7.3, and make it the main path if it works.** It is exact, has no menus, and needs
  no ISO patch. 7.3 changes from "fork repo + CI builds" to "Gecko code in our user folder". If the spike fails on a
  risk above, 7.3 falls back to the plan's fork.
- **7.2:** for the other player:
  - stage A: TM-CE's recording playback;
  - stage B: keep replaying their inputs, or a second controller;
  - "stand still" only in stage B, with a second patch.

## Sources

- rwing takeover guide: <https://github.com/AlexanderHarrison/HOW-TO-SETUP-RWING-REPLAY-TAKEOVER>
- Melee Improover: <https://github.com/Fiction52s/Melee-Improover> (`slippi_analyzer/src/lib.rs`)
- `tm_replay` at `fe4063c`: <https://github.com/AlexanderHarrison/tm_replay> (`src/lib.rs`, `Readme.md`)
- `slp_parser` at `f18c533`: <https://github.com/AlexanderHarrison/slp_parser>
- TM-CE releases and README (features only, no source read): <https://github.com/AlexanderHarrison/TrainingMode-CommunityEdition>
- slippi-ssbm-asm `Playback/Core/RestoreGameFrame.asm`, `FetchGameFrame.asm`: <https://github.com/project-slippi/slippi-ssbm-asm>
- Ishiiruka (branch `slippi`) `Source/Core/Core/HW/EXI_DeviceSlippi.cpp`, `Source/Core/Core/Slippi/SlippiReplayComm.cpp`
- Slippi Launcher `src/dolphin/install/*`: <https://github.com/project-slippi/slippi-launcher>
- Slippi feedback "Replay take over": <https://project-slippi.nolt.io/417>
