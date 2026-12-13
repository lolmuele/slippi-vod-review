# Test fixtures

Real replays from the repo owner's own Slippi folder, **anonymized** with
[`tools/anonymize_slp.py`](tools/anonymize_slp.py). Every display name, connect code, Slippi user ID
and in-game nametag is replaced (`Player 1`, `TEST#001`, `anonymous-player-1`, …), both in the Game
Start event and in the metadata. Everything else is byte-identical to the original. The script
checks that no original string is left anywhere in the file. Offline games had no names to replace;
they get the same placeholders.

Total size is about 16 MB. Put larger personal sets in `test/fixtures/local/` (gitignored).

What slippi-js 9.1.3 reads from each file (frame counts, game end, final stocks) is in
[`expected/slippi-js-summary.json`](expected/slippi-js-summary.json), written by
[`tools/slippi_js_summary.mjs`](tools/slippi_js_summary.mjs). Step 0.4 tests against it.
slippi-js's `getStats()` for each fixture is in [`expected/stats/`](expected/stats/), written by
[`tools/slippi-js-reference/stats.mjs`](../../tools/slippi-js-reference/stats.mjs); step 5.0 tests against it.

Character and stage IDs below are Slippi's external IDs (as in slippi-js `getSettings()`).

## Complete games

| File | Version | What it is | Good for |
|---|---|---|---|
| `ko-fd-puff-falcon-v3.20.slp` | 3.20.0 | Netplay (direct), Final Destination (32). Jigglypuff (P1) vs Captain Falcon (P2). Ends by KO: P2 wins with 3 stocks left. Frames −123…5840. | Newest replay version; normal stocked game; winner/stock-difference logic |
| `ko-ps-roy-puff-v3.19.1.slp` | 3.19.1 | Netplay (direct), Pokémon Stadium (3). Roy (P1) vs Jigglypuff (P2). Ends by KO: P1 wins **4-stock**. Frames −123…2483. | Short complete game; stage transformations |
| `lras-fod-fox-puff-v3.19.0.slp` | 3.19.0 | Netplay (direct), Fountain of Dreams (2). Fox (P1) vs Jigglypuff (P2). **LRAS by P1** at frame 1365 with stocks 3–2. | LRAS winner rule (the quitter loses), end method 7 (no contest) |
| `timeout-dl-puff-ditto-v3.19.1.slp` | 3.19.1 | Netplay (direct), Dream Land (28). Jigglypuff ditto. **Timeout** (end method 1) at frame 28800, 3–3 stocks. | Timeout winner by percent; longest fixture (8 min) for timeline/performance tests |
| `doubles-lras-v3.19.1.slp` | 3.19.1 | Netplay teams, Final Destination. Samus, Mario, Dr. Mario, Ganondorf. LRAS by P4 after 177 frames. | Doubles must not crash anything (unsupported in v1) |

## Broken replays (the failure classes from R0b)

| File | Version | What's wrong | peppi 2.1.2 | slippi-js 9.1.3 |
|---|---|---|---|---|
| `broken-truncated.slp` | 3.19.1 | Unfinished recording: the file ends mid-frame, no Game End, no metadata. Battlefield, Jigglypuff vs CPU Falco. | `failed to fill whole buffer` | reads frames −123…864 |
| `broken-corrupt-unknown-event.slp` | 3.19.0 | Bytes overwritten mid-file (event code `0x00`). FD, CPU Fox vs Jigglypuff, offline. | `unknown event: 0x0` | reads frames −123…429 |
| `broken-peppi-panic.slp` | 3.19.0 | Corrupt mid-file in a way that makes peppi **panic** (assertion), not return an error. Battlefield, CPU Marth vs Jigglypuff, offline. | panics | reads 1148 frames, some with garbage frame numbers |
| `broken-end-method-9.slp` | 3.19.0 | Stage 84 vs CPU Sandbag (looks like a Home-Run Contest), game-end method 9, which peppi doesn't know. | `invalid game end method: 9` | reads it fully, end method 9 |

## Gaps

- **No replay older than 3.0:** the owner's folder only has 3.19.0–3.20.0. Add one if an old replay
  turns up (anonymize it first).
- **No tech chase, shield pressure or trade** in any fixture (one tech in place, one shield hit in
  all of them): step 5.1 tests those detectors on hand-built games only. A short anonymized replay
  with these would close the gap.

## Hand-checked event frames (step 5.1)

Checked frame by frame in the post-frame data (action state, position, percent, last hit by);
`crates/analysis/src/events/tests.rs` asserts them. Ports: P1 = port 0. Print every event of a
replay with `cargo run -p svr-analysis --example events -- <file.slp>`.

| File | Frames | Event | What happens |
|---|---|---|---|
| `ko-fd-puff-falcon-v3.20.slp` | 190 | ledge option | Puff hangs until 189, ledge attack (`0x101`) from 190: get-up attack |
| | 977…1218 | recovery | Puff knocked off (23%), floats back with her jumps, ledge catch at 1218 |
| | 1255, 2326 | counter hit | First hits of conversions slippi-js calls counter-attacks |
| | 2055 | stock taken | Falcon Punch (state `0x15b`, move 18) launches Puff at 2010; right blast zone at 2055 |
| | 2326…2791 | long punish | Falcon: down throw, bair, down throw, uair (4 hits, 39%) |
| | 4506…4566 | missed tech | Puff misses (face up), rolls backward with the face-down roll |
| | 5170 / 5260 | missed tech / stock taken | Puff's bair hits Falcon at 5145; he misses the tech at the edge, slides off, air-dodges offstage, dies at 5260: Puff's kill, not a self-destruct |
| | 5690…5840 | edgeguard (success) | Puff knocked past the ledge; Falcon jumps out, dair at 5797 (44 → 60%); bottom blast zone at 5840 |
| `ko-ps-roy-puff-v3.19.1.slp` | 134, 833, 1495, 2352 | stock taken | Roy's up-B (move 20) star-KOs Puff at ~5%, four times |
| `lras-fod-fox-puff-v3.19.0.slp` | 932…974, 1147, 1344 | self-destruct | Quitting: Puff rolls out off the right side at 0%, then Fox and Puff again |
| `timeout-dl-puff-ditto-v3.19.1.slp` | 8389 / 8412 | shield break / stock taken | P1's shield breaks, Jigglypuff flies off the top: P2's stock ("Shield Break") |
| | 25315…25499 | self-destruct | P2 jumps off and Rollouts (`0x16c`, `0x172`) under the ledge |

`broken-peppi-panic.slp`'s frames are corrupt (states jump back and forth), so its events mean
nothing; the tests only check that it and the other broken files and the doubles game don't fail.

## Hand-checked execution checks (step 9.1)

Checked frame by frame in the pre- and post-frame data (buttons, triggers, stick, action state and its frame
counter); `crates/analysis/src/execution/tests.rs` asserts them. Print every attempt with
`cargo run -p svr-analysis --example execution -- <file.slp>`. The success counts also match slippi-js's
`actionCounts` in `expected/stats/` on all four 1v1 games.

| File | Frame | Check | What happens |
|---|---|---|---|
| `ko-fd-puff-falcon-v3.20.slp` | 2484 | L-cancel ✓ | Falcon's bair: R analog at 2477, clicked at 2478, inside 6 frames of hitlag (2476–2481): 3 frames for the game |
| | 2920 | L-cancel ✗ early 1 | Uair: R analog at 2913 (7 frames), clicked at 2914: the hold started at 7 |
| | 1159 | L-cancel ✗ late 1 | Dair: pressed one frame after landing |
| | 978 | edge cancel ✓ | Dair slides off after 3 frames: no L-cancel miss (as slippi-js) |
| | 762 | L-cancel ✗ no input | Puff's fair, nothing pressed |
| | 1284 | tech ✓ | Falcon techs in place, R 3 frames before the ground |
| | 5170 / 4506 | tech ✗ late 5 / no input | Falcon presses 5 frames after the ground; Puff presses nothing |
| | 72 / 921 | wavedash ✓ | Jumpsquat → special landing (click on the first airborne frame); analog at 915 in the jumpsquat, click at 918: air dodge 2 frames into the jump |
| | 387 | wavedash ✗ jumpsquat 1 | R clicked on the jumpsquat's last frame: only a jump |
| | 5602 / 5413 | JC grab ✓ / short hop | Z on the 1-frame jumpsquat's next frame; X held 2 of the 4 jumpsquat frames |
| `ko-ps-roy-puff-v3.19.1.slp` | 421 | wavedash ✗ jumpsquat 1 | Roy clicks R on the jumpsquat's last frame (420), stick down-forward |
| `timeout-dl-puff-ditto-v3.19.1.slp` | 1202 | shield drop ✓ | P2 rolls the stick from (−0.45, 0) down on the side platform |
| | 1590 | waveland ✓ | Onto a platform |
| | 25384…25499 | accidental: self-destruct | P2's Rollout (`0x172`) offstage, 5.1's self-destruct |

## Hand-checked habits (step 9.4)

Checked frame by frame in the post-frame data (action state, position, direction, percent);
`crates/analysis/src/habits/tests.rs` asserts them. Print every choice and the tables with
`cargo run -p svr-analysis --example habits -- <file.slp>`.

| File | Frame | Situation: option | What happens |
|---|---|---|---|
| `ko-fd-puff-falcon-v3.20.slp` | 871 | P1 out of shield: roll toward | Puff's shieldstun ends at 869, forward roll from x −47.7 to −55, past Falcon at −55.1 |
| | 4506 / 4532 | P1 tech: missed / getup: roll toward | Puff misses the tech face down, then rolls back (`0xc5`) towards Falcon at −85.6 |
| | 874 | P2 landing: grab | Falcon's aerial landing at 862, standing 869–873, jumpsquat → grab (a JC grab) |
| | 2312 / 2590 | P1 landing: shield, punished | Puff lands and shields; Falcon dash-grabs her at 2326 / 2592 |
| | 1008 | P1 recovery: ledge, double jump | Puff tumbles past the ledge until 1008, then her first mid-air jump (`0x155`, a character state for Puff and Kirby) to the ledge |
| | 4275 | P2 recovery: low, drift | Falcon is hit at 4245 just past the ledge while in a fair and drifts back in tumble; not punished (the hit that sent him off doesn't count) |
| | all | P1 landing table (19) | Every jump/fall/aerial/air dodge → landing with Falcon within 50 units: 19 (P2: 45), and each of P1's 19 next actions checked: shield 4 (2 punished), walk toward 4, crouch 3, jump 3, walk away 2, dash away, dash toward, grab |
| `timeout-dl-puff-ditto-v3.19.1.slp` | all | P2 ledge table (45) | P2 leaves the ledge hang 45 times: 44 straight to a fall (drop, then regrab: planking), 1 get-up; P1 never hangs |

## Hand-classified neutral openings (step 9.5)

Every neutral opening (a conversion that started in neutral) of three games, classified by hand from the action
states and positions of both players in the 30 frames before the hit; `crates/analysis/src/neutral/tests.rs` asserts
them. Print them with `cargo run -p svr-analysis --example neutral -- <file.slp>`.

| File | Frame | Winner: class | What happens |
|---|---|---|---|
| `ko-fd-puff-falcon-v3.20.slp` | 131, 961, 2854, 3589, 5470 | P2: approach (aerial) | Falcon dashes or runs in, jumps and nairs / dairs / uairs (5470: anti-air under Puff's fair) |
| | 2211, 2273, 5141 | P1: approach (aerial) | Puff drifts or jumps in with a bair / fair |
| | 675 | P1: whiff punish (aerial landing) | Puff's grab starts at 669 while Falcon is still in his bair's landing lag (660–668); he jumps into it at 675 |
| | 1403 | P2: whiff punish (grab) | Puff shield-grabs at 1376 and misses; Falcon's JC grab catches her in the whiff |
| | 1694, 2001, 4780 | P2: whiff punish (special) | Puff's Rest (`0x173`) misses; Falcon dairs (1694) or Falcon Punches (2001, 4780; both kill) |
| | 3851 | P2: whiff punish (aerial landing) | Falcon's dair starts at 3835 during Puff's fair landing lag (3825–3844); it hits as she starts walking |
| | 4465 | P2: whiff punish (roll) | Falcon's fair starts during Puff's roll; it hits as she jumps out of it |
| `timeout-dl-puff-ditto-v3.19.1.slp` | 21019, 26043, 28159 | P2: approach (aerial) | Uair / nair onto P1 on the top platform; a dash, jump and dair |
| | 23808, 24250 | P1: approach (aerial) | Pound (side-B) in the air; at 23808 P2 was in a mid-air jump (`0x155`, not a special) |
| | 25865 | P2: whiff punish (special) | Nair on P1's Sing |
| `ko-ps-roy-puff-v3.19.1.slp` | 89, 776 | P1: other | Puff stands still; Roy up-Bs from right beside her |
| | 1438, 2295 | P1: approach (dash-in) | Roy runs in and up-Bs |

## Reviewed dropped punishes and DI (step 9.6)

Reviewed frame by frame (action states, positions, jumps left, the stick on the last hitlag frame and the knockback
velocity after it); `crates/analysis/src/punish_quality/tests.rs` asserts them. Print a report with
`cargo run -p svr-analysis --example punish_quality -- <file.slp>…`.

| File | Frame | Finding | What happens |
|---|---|---|---|
| `ko-fd-puff-falcon-v3.20.slp` | 961 → 1199…1218 | dropped: offstage | Falcon's dair sends Puff offstage; she uses all five mid-air jumps (the last at 1199) and grabs the ledge at 1218 untouched |
| | 4465 → 4506…4567 | dropped: missed tech | After Falcon's fair Puff misses the tech and rolls away; nobody follows (5.1's `missed-tech` without a `tech-chase`) |
| | — | no other dropped punish | Every other conversion ends in a kill or with the defender landing or recovering with jumps left; no throw is followed by a missed regrab |
| | 2001, 4780 | DI none / in, died | Falcon Punch at 80 % and 85 % (6.7 and 7.5 units/frame): no DI would have kept Puff in |
| | 2962, 5798 | DI in, died | Dair spikes offstage held towards the stage: the launch turns 17° towards it; dead anyway |
| | 1426, 2344, 2605 | DI none, combo (mechanical) | Down throws with the stick neutral (launch exactly 65° / 115°), then regrabbed or up-aired |
| | 5573 / 5627 | DI out (away) / in (combo, knowledge) | Down throw held right → 50°, held left → 79°: the base 65° estimated within 2° both times |
| | 2907 | DI survival | Up-air at 58 % held left: turned from 130° to 144°, towards the top-left corner of the blast zones |
| `timeout-dl-puff-ditto-v3.19.1.slp` | all | no dropped punish | Six conversions (five of one hit); every defender lands, shields or recovers with jumps left |
| | 23808 | DI out | Pound held right: 65° → 55° |
| `ko-ps-roy-puff-v3.19.1.slp` | 89, 776, 1438, 2295 | DI none, died | Roy's up-B at 4–5 % launches at 5.8 units/frame with no DI; no DI would have saved the stock |

## Labelled openings (research step R4)

[`R4-labels.csv`](R4-labels.csv) lists every conversion and every stock lost without one in the four 1v1
games above (33 rows), with what 5.0–9.6 say about the punished player and a machine pre-guess. The columns
`class`, `subcategory`, `mistake_frame` and `notes` are for the owner's labels: the ground truth step 9.2 is
measured against. How to label and how to add replays: [`docs/research/R4-mistakes.md`](../../docs/research/R4-mistakes.md) §7.
Regenerate (labels already filled in are kept) with
`cargo run -p svr-analysis --example r4_labels -- --out test/fixtures/R4-labels.csv <file.slp>…`.

## Adding a fixture

```sh
python3 test/fixtures/tools/anonymize_slp.py <your replay.slp> test/fixtures/<descriptive-name>.slp
node test/fixtures/tools/slippi_js_summary.mjs test/fixtures/*.slp > test/fixtures/expected/slippi-js-summary.json
```

Then add a row here. Only commit replays the repo owner supplied (AGENTS.md).
