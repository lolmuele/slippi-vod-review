# Third-party software in the slippi-vod-review packages

slippi-vod-review itself is under the licence in `LICENSE`. The packages also contain:

| Component | Where | Licence | Source |
|---|---|---|---|
| libmpv and the libraries it links (FFmpeg's libav*, libass, libplacebo, …) | Linux AppImage: `usr/lib/` (from Debian 12's packages); Windows: `libmpv-2.dll` (shinchiro's mpv-winbuild-cmake build) | GPL-2.0-or-later (these builds enable GPL parts), with LGPL/MIT/BSD parts | Debian: `apt-get source mpv ffmpeg` on Debian 12 (bookworm), or https://sources.debian.org/; Windows: https://github.com/shinchiro/mpv-winbuild-cmake (build scripts) and https://github.com/mpv-player/mpv |
| `ffmpeg` (a fallback for HQ renders; a system ffmpeg is used first on Linux) | Linux AppImage: `usr/libexec/ffmpeg`; Windows: `ffmpeg.exe` | GPL-3.0-or-later (GPL build) | Debian 12's `ffmpeg` package; Windows: the same mpv-winbuild-cmake release, https://ffmpeg.org/ |
| Rust crates compiled into the binary | the executable | MIT / Apache-2.0 / BSD / Zlib and similar (see `Cargo.lock`) | https://crates.io/ |
| AppImage type-2 runtime | the first part of the `.AppImage` file | MIT | https://github.com/AppImage/type2-runtime |

The exact versions are those of the build: see the release notes, or `ffmpeg -version` and the app's About text.
