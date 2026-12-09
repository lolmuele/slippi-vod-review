# Instructions for agents

This repo is built step by step from [plan.md](plan.md). Before doing anything:

1. Read `plan.md` §0 ("How to work on this plan") and the status table.
2. Work on **one** step. Other agents work on this repo at the same time: before picking, fetch and check
   `origin/main`'s status table, open PRs and unmerged `step/*` branches (plan.md §0 step 2). Claim it by
   setting its status to `in progress` in your branch's first commit, then **push and open a draft PR
   at once**, before writing code. Delete your branch after it is merged.
3. Branch name: `step/<id>-<short-name>`. Open a PR to `main` when done.
4. Stay inside the step's `Touches` paths. Changes to `crates/core/` must be minimal and backwards compatible.
5. Tests are required for pure logic (`crates/analysis`, `crates/core`, `crates/replay`, playback controller, session schema).
   Run `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test` before opening the PR (once step 0.1 exists).
6. When finished: tick the step's checkboxes, set its status to `done`, and add anything the next agent
   needs under "Notes from implementers" at the bottom of `plan.md`.
7. Record architecture decisions in plan.md §3 (Decision log).

Conventions:
- Rust (stable), one Cargo workspace. `#![forbid(unsafe_code)]` everywhere except the libmpv glue module.
  No `unwrap()`/`expect()` on data from files or the network outside tests.
- Time is always an integer Slippi frame index (`-123` = first frame). Never store seconds.
- The UI thread never blocks on I/O or heavy work: it sends `Command`s to background services and
  receives `Event`s (`crates/core/src/msg.rs`).
- Read replays only through `crates/replay` (it catches peppi panics and handles broken files), never peppi directly.
- Must work on Linux and Windows: use `Path`/`PathBuf`, no shell-specific commands in build scripts or CI steps that run on both.
- Don't commit `.slp` files, ISOs, or Dolphin builds that the repo owner didn't supply for `test/fixtures/`.
