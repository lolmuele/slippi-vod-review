# slippi-vod-review

A desktop app (Linux and Windows) for reviewing Slippi Melee replays with students: browse replays
from several folders, scrub frame by frame, draw on the replay, set markers that pause and reveal
drawings, auto-mark game events (stocks taken, long punishes, edgeguards, …), save prepared review
sessions, and take over a player's position to show the options they had.

![A replay in the viewer, with the mistakes the app found beside it](docs/guide/pictures/viewer.png)

**New here? Read the [guide](docs/guide/README.md).** It starts with the download and explains everything the app does. The same
pages are in the app: press `F1`.

**Status:** test versions. Contributors (human or AI): [plan.md](plan.md) is the step-by-step implementation plan, and
[AGENTS.md](AGENTS.md) says how to pick up work.

## Installing

Download a package from the [releases page](https://github.com/lolmuele/slippi-vod-review/releases). So far there are
test versions only (pre-releases):

- **Linux:** `slippi-vod-review-<version>-x86_64.AppImage`. Make it executable and run it
  (`chmod +x slippi-vod-review-*.AppImage && ./slippi-vod-review-*.AppImage`). It needs glibc 2.36 or
  newer (Debian 12, Ubuntu 23.04, Fedora 37 or later) and FUSE 3, which current desktops have;
  **`libfuse2` is not needed**. Without FUSE (some containers, minimal installs) run it with
  `--appimage-extract-and-run`, or `--appimage-extract` once and run `squashfs-root/AppRun`.
  libmpv and an ffmpeg are inside. A system `ffmpeg` on `PATH` is used first for HQ renders.
  OpenGL, X11/Wayland, audio and font libraries come from the system.
- **Windows 10/11 (x64):** `slippi-vod-review-<version>-windows-x64-setup.exe`. It installs for the
  current user by default (no administrator prompt) and adds a Start menu entry; libmpv and ffmpeg
  are included. Windows may warn that the installer is unsigned ("More info" → "Run anyway").

How the packages are made: [packaging/README.md](packaging/README.md).

## Building

Rust (the version in `rust-toolchain.toml`) and libmpv are needed:

- **Linux:** install the development packages of libmpv and ALSA (`libmpv-dev libasound2-dev` on Debian/Ubuntu, `mpv alsa-lib` on Arch).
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
