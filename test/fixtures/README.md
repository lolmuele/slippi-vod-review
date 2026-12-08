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
- Frame numbers of interesting moments (edgeguards, long punishes, …) are added by step 5.1 when its
  detectors get hand-verified tests.

## Adding a fixture

```sh
python3 test/fixtures/tools/anonymize_slp.py <your replay.slp> test/fixtures/<descriptive-name>.slp
node test/fixtures/tools/slippi_js_summary.mjs test/fixtures/*.slp > test/fixtures/expected/slippi-js-summary.json
```

Then add a row here. Only commit replays the repo owner supplied (AGENTS.md).
