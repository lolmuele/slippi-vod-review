# slippi-vod-review

A desktop app (Linux and Windows) for reviewing Slippi Melee replays with students: browse replays
from several folders, scrub frame by frame, draw on the replay, set markers that pause and reveal
drawings, auto-mark game events (stocks taken, long punishes, edgeguards, …), save prepared review
sessions, and take over a player's position to show the options they had.

**Status:** early development. See [plan.md](plan.md) for the step-by-step implementation plan, and
[AGENTS.md](AGENTS.md) for how contributors (human or AI) pick up work.

## Building

Rust (the version in `rust-toolchain.toml`) and libmpv are needed:

- **Linux:** install libmpv's development package (`libmpv-dev` on Debian/Ubuntu, `mpv` on Arch).
- **Windows (MSVC):** download a libmpv dev build (e.g. shinchiro's `mpv-dev-x86_64-*.7z`), create
  `mpv.lib` from `libmpv-2.dll` (see `.github/workflows/ci.yml`), add its folder to `LIB` and `PATH`.

```sh
cargo run -p app                    # opens the app (replay library; double-click a replay to view it)
cargo run -p app -- --replay test/fixtures/ko-fd-puff-falcon-v3.20.slp   # opens a replay in the 2D viewer
cargo run -p app -- --replay <file.slp> --frame 1200 --screenshot out.ppm  # saves the window at that frame, exits
cargo run -p app -- --smoke-test    # renders 30 video frames, checks the pixels, exits 0/1
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

Licensed under the GNU GPL v3 or later (see [LICENSE](LICENSE)).

Requires a Melee NTSC 1.02 ISO and Slippi (Launcher / playback Dolphin) for the HQ video and
take-over features. Neither is included.
