# R4 — Mistake taxonomy, signals and ground truth

**Date:** 2026-12-11 · **Result:** a taxonomy of 5 classes and 22 subcategories, each with the replay signals
that tell it apart and the module that already computes them; a frame data recommendation for 9.3 (read the
user's own ISO at runtime with the readers `crates/render3d` already has; check it against libmelee's LGPL table
in tests); and a labelling sheet of every conversion and lost stock in the four 1v1 fixtures
([`test/fixtures/R4-labels.csv`](../../test/fixtures/R4-labels.csv), 33 rows) with a machine pre-guess and empty
columns for the coach. **The owner has since reviewed six games in the app instead: §7, Results.** The
reliability column in §6 is the prediction made before that.

## 1. What gets labelled

9.2 attributes one **opening** at a time: every conversion (5.0, slippi-js's definition: hits on one player
until they've been actionable for 45 frames, or die) and every stock lost without one (5.1's self-destructs and
stocks lost to a shield break). Each gets one verdict **about the punished player** (the defender): what did
*they* do wrong in the frames before the first hit (default window 30 frames, a setting in 9.2)?

The question that decides the class, for the coach and for the rules alike:

> If the punished player had performed what they chose **perfectly**, would they still have been hit?
> - **No** → *execution*: the choice was fine, the inputs weren't.
> - **Yes**, and a different choice would have avoided it → *decision*.
> - **Yes**, and nothing reasonable would have → *outplayed*.

Two mistakes in one opening (an unsafe aerial that also missed its L-cancel) get the class this question gives:
if the L-cancelled landing would still have been hit, it's a decision; if the L-cancel would have made it
safe, it's execution. §4 has the rule for each case.

## 2. Taxonomy

Classes and subcategory ids are strings with a registry in 9.2, like 5.1's event types. The ids below are the
ones the labelling sheet uses; a coach may add one (write it in `notes`), and 9.2 adds it to the registry.

`mistake_frame` is the first frame of the mistake: the frame the action that went wrong started (the aerial's
landing for an L-cancel, the jumpsquat for a failed wavedash, the first frame of the roll or of the whiffed move,
the frame the shield came up for `held-shield`). It's empty for *outplayed*, *trade* and *unclear*.

| Class | Subcategory id | What happened |
|---|---|---|
| **execution** | `missed-l-cancel` | Aerial landing without an L-cancel; hit in the landing lag the L-cancel would have removed. |
| | `missed-tech` | Hit the ground in tumble without teching (no press or a late one); hit in the missed-tech/down states. |
| | `tech-lockout` | Pressed too early (> 20 frames before the ground) or again within the 40-frame lockout: no tech came out. |
| | `failed-wavedash` | The air dodge came too late (a jump came out) or didn't reach the ground; hit in the jump or the air dodge's lag. |
| | `failed-ledgedash` | Regrabbed, fell or got up instead, or landed with no invincibility left (GALINT ≤ 0) and was hit. |
| | `accidental-roll` | A roll or spot dodge from shielding out of a dash/run with the stick still held; hit at its end. |
| | `sd-input-error` | Self-destruct from an air dodge or special offstage, or a missed ledge snap. |
| | `failed-technique` | Another 9.1 technique failed: up-smash instead of a JC grab, spot dodge instead of a shield drop, slow turn instead of a dash back, full hop instead of a short hop, landing lag finished on stage instead of an edge cancel. |
| | `wrong-input` | Another action came out than the one meant (a tilt for an aerial, a drop through a platform). No detector yet; coach only. |
| **decision** | `whiffed-move` | A move that hit nothing (attack, aerial, special, grab, Rest), punished in its end lag or landing lag. |
| | `unsafe-on-shield` | A move that hit the shield, punished out of shield before the attacker could act. |
| | `committal-option-read` | A committal option (roll, spot dodge, air dodge, get-up option, ledge option, tech direction, landing option) that the opponent waited for or reacted to. |
| | `ran-into-hitbox` | Dashed, jumped or drifted into a hitbox that was already out. |
| | `held-shield` | Stayed in shield until grabbed, shield-poked or broken. |
| | `predictable-recovery` | Offstage: burned the double jump early, or took the route the opponent covered. |
| | `other-decision` | A decision mistake the list doesn't have (describe it in `notes`). |
| **outplayed** | `beaten-in-neutral` | Doing something safe (standing, walking, dashing, a jump with no commitment) and the opponent's approach or poke simply won. |
| | `covered-mixup` | The opponent covered every option, or the option chosen was reasonable and the opponent guessed right. |
| | `projectile` | Hit by a projectile while doing something reasonable. |
| | `counter-hit` | Hit back while punishing (5.0's counter-attack): the punish continuation was beaten. |
| **trade** | `trade` | Both players hit each other on the same frame (5.0). |
| **unclear** | `intentional` | Not a real attempt: quitting before an LRAS, a handwarmer, a deliberate SD. |
| | (empty) | Not enough to tell: a scramble, lag, or the replay doesn't show why. |

Not openings, so not in this taxonomy: DI (9.6 reports it on every hit), dropped punishes and missed kill
confirms (9.6), habits (9.4 — they're evidence for `committal-option-read`, not a class).

## 3. What the replay records

Every signal below comes from `svr_analysis::stats::Game` (`crates/analysis/src/stats/game.rs`), read through
`svr_replay`; the version a field needs is in brackets.

- **Post-frame**, per player: action state and its frame counter (`state_age`, the age), position, facing,
  percent, stocks, shield health (60 = full), `last_attack_landed`, `last_hit_by` (port), the L-cancel flag
  (1 = success, 2 = miss, on the landing frame) [2.0], airborne and jumps left [2.0], hurtbox state
  (vulnerable / invulnerable / intangible) [2.1], knockback velocity after DI [3.5], hitlag frames left [3.8].
- **Pre-frame**, per player: physical buttons, both sticks, both analog triggers — every input.
- **Not recorded:** hitboxes (when a move's hitbox is out, its damage, angle, knockback), IASA frames, total
  move length, auto-cancel windows. These need frame data (9.3, §5). Some of it can still be *seen* in a
  replay: hitlag on the attacker means the move connected; the shielder's shieldstun (state `0xb5`,
  GuardSetOff) and the drop in shield health measure a shield hit directly; the age at which a move's state
  ends, when the player acts at once, is its length.

## 4. Signals per subcategory

"9.x" is the module that already computes the signal (`crates/analysis/src/`): `stats` (5.0), `events` (5.1),
`execution` (9.1), `habits` (9.4), `neutral` (9.5, its opening classes: trade / projectile / out-of-shield /
whiff-punish / approach / ran-into / other), `punish_quality` (9.6). *h* = the first hit's frame.

| Subcategory | Signals (punished player = D, opponent = A) | Computed today | Missing for 9.2 |
|---|---|---|---|
| `missed-l-cancel` | D's aerial landing (`0x46`–`0x4a`) with L-cancel flag 2; the L/R/Z press timing; landing lag full vs L-cancelled; *h* (or the start of A's hitting move) falls in [landing + L-cancelled lag, landing + full lag) | 9.1 `l-cancel` (timing, `early`/`late`/`no-input`); `stats::framedata::landing_lag` (slippi-js table, already in the repo) | Only the causal check (the interval). Fixture: `ko-fd` 3851 — Puff's fair lands at 3825 with no press, full lag ends 3844, L-cancelled it would end 3835: Falcon's dair starts at 3835. Execution. |
| `missed-tech`, `tech-lockout` | Tumble → ground: down/missed-tech states (`0xb7`–`0xc6`) vs tech (`0xc7`–`0xcc`); L/R press timing and the 40-frame lockout; hit while down or in a get-up | 9.1 `tech` (`early`/`lockout`/`late`/`no-input`); 5.1 `missed-tech`, `tech-chase` | Nothing (join). |
| `failed-wavedash` | Jumpsquat (`0x18`) → jump instead of air dodge (`0xec`), or an air dodge in the air; hit in the jump, the air dodge or special landing (`0x2b`) | 9.1 `wavedash` (`jumpsquat`/`air`) | Nothing (join). |
| `failed-ledgedash` | Ledge release → regrab / fall / get-up; hurtbox state on landing (GALINT) | 9.1 `ledgedash` (`regrab`/`fell`/`got-up`, `galint`) | No fixture has one. |
| `accidental-roll` | New L/R press out of a dash or run with the stick still tilted, roll/spot dodge within 3 frames; hit at the roll's end | 9.1 `accidental` (`roll`/`spot-dodge`, never confident); 9.5 whiff-punish (`roll`) | Intent (coach). |
| `sd-input-error` | Death with no hit since last grounded/ledge; the last committing action was an air dodge or a special offstage; helpless in the ledge-catch area facing away | 5.1 `self-destruct`; 9.1 `accidental` (`self-destruct`/`ledge-snap`) | Intent: the `lras-fod` fixture's three SDs at 0 % are players quitting (§7). Game end method (LRAS) and percent are signals. |
| `failed-technique` | The intended technique vs what came out (inputs + states) | 9.1 `jc-grab`, `shield-drop`, `dash-back`, `hop`, `edge-cancel` | The causal check: hit during the unintended action. |
| `wrong-input` | Pre-frame inputs vs the state that came out | — | A detector per case; coach only for now. |
| `whiffed-move` | D in an attack / aerial / special / grab or its landing lag when A's move started; **D's move connected with nothing**: no hitlag on D during it [3.8], A not in a damage or shieldstun state | 9.5 whiff-punish (with what was whiffed) | The "hit nothing" check (hitlag); for "could it have been safe" (spacing, an earlier IASA), 9.3's IASA and total length. |
| `unsafe-on-shield` | D's move hit A's shield: A in shieldstun (`0xb5`), A's shield health drops, D in hitlag; A's first action out of shield (9.4) hits D **while D is still in the same move or its landing lag** | 9.5 out-of-shield; 9.4 `out-of-shield` situation; 5.1 `shield-pressure` | The sequence check needs no frame data. 9.3 adds the number (frame advantage = shieldstun − D's remaining lag) and "would an L-cancel / a later hit have made it safe". |
| `committal-option-read` | D's option (roll, spot dodge, air dodge, get-up, ledge option, tech direction, landing option) started **before** A's hitting move; how long before (reaction ≥ ~15 frames vs read); how often D picks it (streak, share) | 9.4 choices with `punished_by`, `punished-habit` event; 5.1 `tech-chase`, `ledge-option`; 9.5 whiff-punish (`roll`, `spot dodge`, `air dodge`) | Read vs reaction vs covered (all options covered = `covered-mixup`): coach. |
| `ran-into-hitbox` | D moved towards A (≥ 8 units in 20 frames) more than A moved in; A's move started early enough that its hitbox was **already out** when D reached it (*h* − A's move start > first active frame) | 9.5 `ran-into` (movement only) | 9.3's first active frame. Without it the movement heuristic can't tell "ran into it" from "A's well-timed move". |
| `held-shield` | D in guard states (`0xb2`–`0xb6`) on the frame before *h*; grabbed (A's first move a grab), poked (damage while in guard) or broken (5.1 `shield-break`); shield health; time in shield; 5.1 `shield-pressure` | 5.1 `shield-break`, `shield-pressure`; 9.4 `out-of-shield` (holding shield) | Nothing (join); how long counts as "too long" is a setting. |
| `predictable-recovery` | Offstage after a hit: jumps left (`jumps_left`) when hit, route (high / low / ledge), the recovery move, edgeguard result | 5.1 `recovery`, `edgeguard`; 9.4 `recovery`, `recovery-move` tables | Judgement (coach). |
| `beaten-in-neutral` | A approached (dash-in or aerial) while D was in an actionable, non-committal state (stand, walk, dash, crouch, a jump with no attack) | 9.5 approach / other; `neutral::Side` (position, airborne) | Whether D's choice was bad (coach). |
| `covered-mixup` | A's move started before D's option was visible; several of D's options would have been hit | 9.4, 5.1 tech chase / ledge | Coach. |
| `projectile` | A's first move a special far away or after A stopped the special | 9.5 projectile | — |
| `counter-hit` | 5.0 opening type `counter-attack`: D was punishing A | 5.0 | Coach (dropped punish vs unsafe continuation vs outplayed). |
| `trade` | 5.0 opening type `trade` (both conversions start on the same frame) | 5.0, 9.5 | Nothing. Hits one or two frames apart aren't trades in 5.0; the coach may call them one. |
| `intentional` | Game end method (LRAS), SDs at 0 % right before a quit, no inputs | 5.1, `svr_replay` summary | Coach. |

### Rule order proposed for 9.2

1. **trade** if 5.0 says so.
2. **Execution** if a 9.1 miss of D's (confident, or not confident with the class `unclear` fallback) lies in the
   window **and passes its causal check**: the hit (or the start of A's hitting move) falls in the lag the miss
   caused and the clean version wouldn't have had (L-cancel: the interval above; tech: hit in the down/get-up
   states; wavedash: hit in the jump/air dodge; accidental roll: hit in the roll). A miss that fails the causal
   check is evidence for the decision rules, not a verdict.
3. **Decision** by the subcategory rules above, in the order `unsafe-on-shield`, `whiffed-move`,
   `held-shield`, `committal-option-read`, `ran-into-hitbox`.
4. **Outplayed** when D was in a non-committal, actionable state for the whole window and none of the above fits.
5. Otherwise **unclear**. Self-destructs at 0 % in a game that ended by LRAS → `unclear` / `intentional`.

## 5. Frame data source for 9.3

What 9.3 needs per character and move: startup (first active frame), active frames, total length / IASA,
landing lag (normal and L-cancelled), auto-cancel windows; for 9.6, each hitbox's damage, angle and knockback.

### What `crates/render3d` already reads from the user's ISO

| Module | What it reads | Useful for frame data |
|---|---|---|
| `iso.rs` | Disc header (checks `GALE01` revision 2), the file table, `main.dol` | The files below, from the image or a folder |
| `hsd/archive.rs` | HSD `.dat` archives: relocations, symbols, bounds-checked reads | Everything below |
| `motion.rs` | `main.dol`'s motion-state tables: action state → action-table index (341 common states + each fighter's own) | Which move a replay's action state is |
| `actions.rs` | `PlXx.dat` action table (`SBM_FighterAction`): the animation in `PlXxAJ.dat`, flags | The animation of each move |
| `anim.rs` | `FigaTree` with its `frame_count` | Total length |
| `script.rs` | Each action's script ("subaction"): runs synchronous and asynchronous timers, loops, subroutines and go-tos as HSDLib does; knows every command's size; **keeps only the visual commands** (graphic effects, sword trails, colour animations, footsteps) | Hitboxes, IASA, auto-cancel are in the same scripts |
| `fighter.rs` | `SBM_CommonFighterAttributes` (model scale `+0x8C`, shield size `+0x90`) | The same block holds the landing lags |

So 9.3 needs three additions, all in code that already exists: keep more commands in the script runner,
read five more attribute floats, and walk the script frame by frame. From HSDLib's command list
(`HSDRawViewer/Scripts/command_fighter.yml`, MIT; checked for this report):

- **11 Create Hitbox** (20 bytes): id, bone, damage, size, offsets, **angle, knockback growth, weight-set
  knockback, base knockback, element, shield damage**, hits grounded/aerial. **12/13** adjust damage/size,
  **15** remove one, **16** clear all → startup = first frame a hitbox exists, active = frames with one.
- **19 Set Flag**: on aerials, toggles auto-cancel (pfirsich's extractor treats it so) → auto-cancel windows.
- **23 Allow Interrupt** → IASA.
- **26–28** body collision states → invincible/intangible frames (rolls, spot dodges, get-ups).
- **34 Throw** → throw damage, angle, knockback (9.6's DI for throws).
- Landing lag: `SBM_CommonFighterAttributes` `+0xE4` normal, `+0xE8` nair, `+0xEC` fair, `+0xF0` bair,
  `+0xF4` uair, `+0xF8` dair (HSDLib, checked); L-cancelled = half, rounded down.
- Total length: the animation's frame count (pfirsich's extractor uses `numFrames − 1`; 9.3 should check
  this against replays: the age at which a move's state ends when the player doesn't act).

Known limits of the script route: moves whose timing the game's code drives (charged smashes, some specials,
multi-part specials whose state changes mid-move) aren't fully described by one script; 9.3 should spot-check
them against replays and mark them.

### Published sources

| Source | What it has | Licence | Checked here |
|---|---|---|---|
| slippi-js `framedata.json` | Aerial landing lag, normal and L-cancelled, per character | LGPL-3.0-or-later | Already in the repo (`crates/analysis/src/stats/framedata.rs`) |
| [libmelee](https://github.com/altf4/libmelee) `melee/framedata.csv`, `characterdata.csv` | Per character, action and frame: up to 4 hitboxes active (size, position), IASA flag, locomotion, facing change, projectile; frame count. 64,717 rows, all 27 internal character ids, 43–69 actions each (specials included). Recorded from the running game. **No damage, angle, knockback, shield damage, landing lag, auto-cancel or invincibility.** | LGPL-3.0 (`LICENSE.txt`; `setup.py` `license="LGPLv3"`) | Downloaded and read (raw.githubusercontent.com). Spot check of 20 aerials (Falcon, Puff, Fox, Marth): active windows look plausible against commonly quoted values (from memory) except Falcon's fair (listed 14–30; commonly quoted 14–18); 7 of the 20 have no IASA frame, which can't be confirmed without a second source. Usable for tests, not as the only source. |
| [meleeFrameDataExtractor](https://github.com/pfirsich/meleeFrameDataExtractor) (pfirsich) | The ISO route done in Python: hitboxes with all fields, IASA, auto-cancel window, landing lag, total frames, throws; normals only by default | **No licence file** (LICENSE, LICENSE.md, LICENSE.txt, COPYING all absent) → all rights reserved: don't copy code or its dumps | README and `generateFrameData.py` read; confirms the attribute index of the landing lags (`0x3a` + aerial = `+0xE8`…) and the auto-cancel / IASA commands. Its dumps (melee.theshoemaker.de) not reachable. |
| [HSDLib](https://github.com/Ploaj/HSDLib) (Ploaj) | Command definitions, `SBM_CommonFighterAttributes` | MIT | Read (already credited by render3d) |
| ikneedata.com, meleeframedata.com, SmashWiki, the SSBM data sheets (Google Sheets) | Startup / active / IASA / landing lag, hitbox visualisations | **Not verified**: the network here blocks these hosts. To my knowledge none publishes an open data licence for its tables (SmashWiki's text is believed to be CC BY-SA). | No |

### Recommendation

**Read the frame data from the user's own ISO at runtime**, with render3d's readers, never committed:

- It's the only source with everything 9.2, 9.3 and 9.6 need (damage, angle and knockback per hitbox, shield
  damage, auto-cancel, IASA, landing lag, invincibility) for every character and move, specials included.
- It's exactly the game the replays come from (NTSC 1.02), and it raises no licence question: like 6.6's
  models, it's read on the user's machine and kept in memory or the user's cache (keyed by the ISO), never in
  the repo or the installer.
- The app already asks for the ISO (6.1, 6.6), and 80 % of the reading code exists.
- **Without an ISO** analysis still works: the replay alone decides `unsafe-on-shield` (the sequence in §4),
  `missed-l-cancel` (slippi-js's landing lag table), `whiffed-move` (hitlag); the subcategories that need frame
  data (`ran-into-hitbox`, the "how unsafe" numbers, knockback angles for 9.6) come out `unclear` or without
  the number.

**Tests and 9.3's acceptance check** ("agree with a published table for ≥ 20 moves across 5 characters"):
commit a small extract of libmelee's `framedata.csv` (startup, active frames, frame count for those moves; LGPL,
with its notice, like the slippi-js table) and slippi-js's landing lags, and compare the ISO-read data with them
in a test that runs only when `SVR_MELEE_ISO` is set (as render3d's ISO tests do). CI runs the pure frame-data
logic on hand-built scripts (render3d's `Builder`). Where libmelee and the ISO disagree (e.g. Falcon's fair),
the ISO wins and the test lists the move as a known difference.

**Where the code goes:** `svr-render3d` depends only on `glam` ("No GL here"), so `svr-analysis` can depend on
it for `iso`, `hsd`, `motion`, `actions`, `anim` and `script`; the extraction runs in a background service when
an ISO is configured, and the analysis functions take an `Option<&FrameData>` (pure, testable with hand-built
data). If pulling render3d into analysis feels wrong, 9.3 may move those modules to a small shared crate; either
way, no second `.dat` reader.

## 6. Which subcategories rules can tell apart

Target from the plan: ≥ 80 % agreement with the coach's labels. **These are predictions; the numbers wait on the
labels** (§7). The reasoning is how much of the decision is in the replay versus in the coach's judgement.

| Expected | Subcategories | Why |
|---|---|---|
| **Reliable by rules** (aim ≥ 80 %) | `trade`; `missed-l-cancel`, `missed-tech`, `tech-lockout`, `failed-wavedash`, `failed-technique`; `whiffed-move`, `unsafe-on-shield`, `held-shield` | The game records the outcome (L-cancel flag, tech states, hitlag, shieldstun, guard states) and 9.1 the inputs; the causal checks are frame arithmetic. Errors will come from the window (a miss long before the hit) and from overlaps (an unsafe aerial that also missed its L-cancel), which the counterfactual rule settles. |
| **Rules with frame data** (reliable once 9.3 exists) | `ran-into-hitbox`; the "how unsafe" part of `unsafe-on-shield` | Needs the first active frame; without it 9.5's movement heuristic is a guess. |
| **Rules find it, coach confirms** (rules output it with low confidence) | `failed-ledgedash` (no fixture to check), `accidental-roll` and `sd-input-error` (the inputs are certain, the intent isn't: the fixtures' LRAS quits look like accidental SDs), `committal-option-read` (the option and its timing are certain; read vs reaction vs a covered mix-up is not) | The replay shows *what* happened, not *what was meant* or what the opponent was covering. |
| **Coach only** (9.2 says `unclear` unless the coach labels it) | `beaten-in-neutral` vs a neutral decision, `covered-mixup`, `predictable-recovery`, `counter-hit`, `wrong-input`, `intentional`, `other-decision` | Judgement about what else the player could have done. |

**Do rules suffice?** Yes for a first version. Every verdict must carry its evidence (plan §12), which a rule
gives for free; ~100 labels are far too few to train a model on 22 subcategories; and the hard cases
(outplayed vs decision in neutral) are the coach's call by design. Revisit only if the "reliable" row
misses 80 % on the labels, and then fix the rule that fails first.

## 7. The labelling sheet

[`test/fixtures/R4-labels.csv`](../../test/fixtures/R4-labels.csv), written by
`crates/analysis/examples/r4_labels.rs` from the four 1v1 fixtures. It reads the replays only through
`svr_replay` and the analysis APIs.

```sh
cargo run -p svr-analysis --example r4_labels -- --out test/fixtures/R4-labels.csv \
  test/fixtures/ko-fd-puff-falcon-v3.20.slp test/fixtures/ko-ps-roy-puff-v3.19.1.slp \
  test/fixtures/lras-fod-fox-puff-v3.19.0.slp test/fixtures/timeout-dl-puff-ditto-v3.19.1.slp
```

**Rows:** 33 — 28 conversions (25 neutral wins, 3 counter-hits), 4 self-destructs and 1 stock lost to a shield
break; 18 from `ko-fd`, 8 from `timeout-dl`, 4 from `ko-ps`, 3 from `lras-fod`.

**Columns** (ports as in the app: `P1` = port index 0):

| Column | Meaning |
|---|---|
| `id` | `<replay>@<frame>#P<defender>`; stable, used to keep labels when the sheet is regenerated |
| `file`, `frame` | The replay and the first hit (for a stock lost: the shield break or the death) |
| `kind` | 5.0's opening type (`neutral-win`, `counter-attack`, `trade`), or `self-destruct` / `stock-lost` |
| `attacker`, `defender` | Port and character; the **defender** is the player whose mistake is labelled |
| `first_move`, `hits`, `damage`, `kill`, `start_percent` | The conversion |
| `defender_states`, `attacker_states` | The last three action states in the 30 frames before the hit, with the last one's age |
| `neutral_class` | 9.5's opening class (detail) |
| `execution_misses` | 9.1 misses of the defender in the 30 frames before: `check:miss@frame` (`?` = not confident) |
| `defender_choice` | 9.4's choice the hit punished (`situation: option@frame`, `(habit)` for a punished habit) |
| `guess_class`, `guess_subcategory`, `guess_basis` | A machine pre-guess joining 5.0, 5.1, 9.1, 9.4 and 9.5 (not 9.2: just a head start) |
| **`class`, `subcategory`, `mistake_frame`, `notes`** | **Empty: the coach fills these** |

The pre-guesses today: 15 `outplayed/beaten-in-neutral` (every 9.5 approach), 6 `decision/whiffed-move`, 2
`decision/held-shield`, 1 `decision/committal-option-read`, 1 `execution/missed-l-cancel` (`ko-fd` 3851, §4),
3 `execution/sd-input-error`, 5 `unclear`. Two are already known to be wrong: the `lras-fod` SDs at 0 % are the
players quitting (`unclear/intentional`), which is exactly the intent problem of §6.

### How to label (for the owner)

1. Open the CSV in a spreadsheet. **Hide the `guess_*` columns first** and label without looking at them:
   otherwise the labels lean towards the guesses and the agreement 9.2 measures is inflated.
2. For each row, open the replay in the app at `frame` and step back through the 30 frames before (or more if
   the mistake started earlier). Judge the **defender** only.
3. Ask §1's question. Fill `class` (`execution`, `decision`, `outplayed`, `trade`, `unclear`) and
   `subcategory` (an id from §2; a new id is fine, explained in `notes`).
4. `mistake_frame`: the first frame of the mistake (§2). Empty for outplayed, trade and unclear.
5. `notes`: anything that helps (what they should have done, "reaction, not a read", "lag").
6. When in doubt, `unclear` with a note beats a guess: 9.2 is meant to say `unclear` in those cases too.
7. Optional but valuable: a week later, relabel ~20 rows without looking. Your agreement with yourself is the
   ceiling for 9.2.

### Labelling in the app instead (the owner's choice, 2026-12-23)

Quicker than the sheet, on games you know, and nothing leaves your computer:

1. Open 4–6 whole 1v1 games in tabs, ideally of different matchups. About 100 punishes in all is enough.
2. In the side panel's "Mistakes" section, choose **"Every punish"** instead of "Mistakes": the ones the app calls
   outplayed or unclear are where it may have missed something.
3. Go through **every** entry of a game with Next. **Confirm** it, or pick what it was under "It was something else…".
   "Dismiss" says it isn't worth mentioning, not that it's wrong, so it isn't counted. If you can't say, choose unclear.
   To be swayed less, decide what you think before reading the app's reason.
4. Save the session, then run (with the disc the app uses):

```sh
SVR_MELEE_ISO=<melee.iso> cargo run --release -p svr-analysis --example agreement -- "<your session>.svrsession"
```

It prints how often class and subcategory agree, by what the app said and by how sure it was, what it mistook for what,
and how much of each class you looked at. The app's answer was on screen, so expect the numbers to flatter it. The sheet
stays the stricter test.

### Results (step 9.10, 2026-12-23)

The owner reviewed 106 punishes in six of their own games (six matchups, eleven characters) in the app. In one game they went through
every punish, in the others through the mistakes the app listed. The rules were then changed, so there are two columns. **The
second one is measured on the games the rules were tuned on: expect less on others.** A check on fresh games is still to come.

| | Before | After (same games) |
|---|---|---|
| Verdicts that count (the app decided, the coach could say) | 87 | 86 |
| Right class | 72 % (63) | 90 % (77) |
| Right class and subcategory | 61 % (53) | 85 % (73) |
| `whiffed-move`, right class | 73 % (24 of 33) | 92 % (22 of 24) |
| `committal-option-read`, right class | 46 % (6 of 13) | 67 % (2 of 3) |
| `ran-into-hitbox`, right class | 33 % (1 of 3) | 100 % (1 of 1) |
| `held-shield`, right class | 88 % (7 of 8) | 100 % (11 of 11) |
| `unsafe-on-shield`, right class | 100 % (8 of 8) | 100 % (8 of 8) |
| `missed-l-cancel`, right class | 83 % (10 of 12) | 83 % (10 of 12) |
| `failed-wavedash`, right class | 80 % (4 of 5) | 100 % (8 of 8) |

What was wrong, and what the rules say now:

- **A move whiffed only if the opponent went for it after it could have hit.** When their attack had started before, both swung
  and one won: `beaten-in-neutral`. This needs the disc's frame data.
- **A projectile** hits whoever is in the way: also somebody in a move that couldn't have hit yet.
- **A wavedash that worked is movement**, no option the opponent read. One that failed counts for as long as it leaves the player
  stuck (that can be 60 frames, more than the window), but not when they were hit so soon that a clean one would have been hit too.
- **A roll or jump out of shield just before the hit** is a shield held too long; a roll that started after the
  opponent's move was not read.
- **Ran into a hitbox** only when the player chose to go there after it was out.

What the labels can't say: the app's answer was on screen; `outplayed` and `unclear` were reviewed in one game only, so what the rules
miss is hardly measured. In that game the coach could name a reason for 15 of the 17 `unclear` ones, mostly hits in the middle of
the player's own punish, for many different reasons: no rule fits those yet. Over 870 games the new rules turn a quarter of the
`whiffed-move` verdicts into `beaten-in-neutral` and leave as many `unclear` as before.

### Getting to ~100 rows

The fixtures give 33, Jigglypuff-heavy, with almost no tech chases, shield pressure or trades. Add 4–6
complete games (≈ 20–35 openings each), ideally other matchups (Fox, Falco, Marth, Sheik), with tech chases and
shield pressure:

```sh
python3 test/fixtures/tools/anonymize_slp.py <your replay.slp> test/fixtures/<descriptive-name>.slp
cargo run -p svr-analysis --example r4_labels -- --out test/fixtures/R4-labels.csv test/fixtures/<new>.slp
```

With `--out`, labels already in the file are kept (matched by `id`), and rows of replays not passed again stay
as they are, so new replays can be added at any time. Add each new replay to `test/fixtures/README.md` as the
section "Adding a fixture" says; only replays the owner supplies (AGENTS.md).

### How 9.2 measures against it

A test in 9.2 reads the CSV, runs the attribution on each listed replay and prints a confusion table of class
(and of subcategory within each class). Rows the coach marked `unclear` are reported but left out of the
agreement. Per class: agreement = matching verdicts / labelled rows; 9.2's `unclear` on a labelled row counts
as "not decided", apart from "wrong", since the plan wants unreliable classes to come out `unclear` rather than
wrong. `mistake_frame` agrees when it's within ±5 frames or in the same action state.

## 8. What I could not verify

- **No Melee ISO** in this environment: the script route (§5) is checked against HSDLib's definitions and
  pfirsich's extractor, not run. The `numFrames − 1` total length and the auto-cancel reading of command 19
  come from that extractor.
- **ikneedata.com, meleeframedata.com, SmashWiki** and the SSBM data sheets were blocked: their data and
  licences are unchecked; the "commonly quoted" values above are from memory.
- libmelee's Falcon fair window and its missing IASA frames could not be checked against a second source.
- The reliability column (§6) is a prediction until the labels exist.
