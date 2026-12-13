# Packaging

The `Package` workflow (`.github/workflows/package.yml`) builds both packages, then installs and
starts each on a clean machine. It plays a test video, opens a replay and indexes three. It runs on
pushes to `main`, on `v*` tags, on pull requests that touch this folder, and by hand.

| File | What |
|---|---|
| `icons/slippi-vod-review.svg` | The app icon (source). `.png` (256 px, Linux) and `.ico` (16–256 px, Windows) are made from it: `rsvg-convert -w N -h N` per size, then ImageMagick `convert` for the `.ico` |
| `linux/build-appimage.sh` | Builds `dist/slippi-vod-review-<version>-x86_64.AppImage` from `target/release/slippi-vod-review` with linuxdeploy and appimagetool (pinned versions with SHA-256 hashes, downloaded into `target/packaging-tools/`) |
| `linux/AppRun`, `linux/slippi-vod-review.desktop` | The AppImage's entry point and desktop entry |
| `windows/slippi-vod-review.iss` | The Inno Setup installer script |
| `THIRD-PARTY.md` | What the packages bundle and under which licences (shipped in both) |

## Releasing

1. Set the version in the root `Cargo.toml` (`[workspace.package] version`), run `cargo check` so
   `Cargo.lock` follows, and merge that to `main`.
2. Tag that commit `v<version>` and push the tag: `git tag v0.2.0 && git push origin v0.2.0`.
   A tag with a pre-release part (`v0.2.0-rc.1`) makes a pre-release of the same version.
3. The `Package` workflow builds and tests both packages. Its `release` job then checks that the tag
   matches the version and creates the GitHub Release with the AppImage, the Windows installer and
   `SHA256SUMS.txt`. Notes are generated from the merged pull requests. Pull requests that touch
   packaging run the same job as a dry run, without publishing.

## Linux AppImage

```sh
cargo build --release --locked -p app
packaging/linux/build-appimage.sh
```

- **Built on Debian 12** (CI runs this in a `debian:12` container). An AppImage needs a glibc at least as
  new as the build machine's, so it runs on Debian 12, Ubuntu 23.04+, Fedora 37+ and anything newer.
  Ubuntu 22.04 is too old: its glibc is 2.35 and its libmpv 0.34 has client API 1, while the
  `libmpv2` crate needs API 2. A build on 22.04 would need libmpv built from source.
- **No libfuse2:** appimagetool 1.9 embeds the static type-2 runtime, which mounts with FUSE 3 or
  falls back to `--appimage-extract-and-run`.
- **Bundled:** libmpv, the libraries it links (ffmpeg's libav*, libplacebo, …), and the VA-API, VDPAU
  and Vulkan loaders. libxkbcommon and libxkbcommon-x11 are bundled because winit `dlopen`s them,
  so linuxdeploy can't see them; the binary's RUNPATH also applies to `dlopen`. libjack is bundled
  too: it is on the excludelist, but libmpv links it and many desktops lack it.
- **Not bundled (from the host):**
  - libc, libstdc++ and libgcc_s: a bundled libstdc++ is older than the one the host's Mesa/NVIDIA
    driver needs.
  - GL/EGL/GLX, libdrm and libgbm: the host's GPU driver loads into the process and must find its
    own versions.
  - X11/xcb, Wayland client, ALSA, PipeWire, fontconfig, freetype, harfbuzz, fribidi, libusb:
    linuxdeploy's excludelist; every desktop has them.
- **ffmpeg** sits at `usr/libexec/ffmpeg`, not next to the binary. The app looks next to its own exe
  before `PATH`, and AppRun appends `usr/libexec` to the end of `PATH`, so a system ffmpeg wins.
  AppRun does not set `LD_LIBRARY_PATH` (RUNPATH is used), so the host's Slippi Dolphin and ffmpeg,
  which the app launches, keep the host's libraries.
- **`.deb`:** not made yet (optional in plan step 8.1). It would depend on the distro's `libmpv2`
  instead of bundling it.

## Windows installer

CI does this. By hand, in a "x64 Native Tools" prompt:

1. Put libmpv on `LIB` (see the README's Building section) and run `cargo build --release --locked -p app`.
2. Make a stage folder with:
   - `slippi-vod-review.exe`
   - `libmpv-2.dll` (shinchiro's mpv-dev build, pinned in the workflows)
   - `ffmpeg.exe` (Gyan's essentials build, pinned)
   - that build's `LICENSE`, renamed to `ffmpeg-LICENSE.txt`
3. Run `iscc /DAppVersion=<version> /DStage=<stage> /DOutDir=dist packaging\windows\slippi-vod-review.iss`.

What the installer does:
- It installs per user into `%LOCALAPPDATA%\Programs\Slippi VOD Review`. Choosing "all users" in the
  dialog installs into Program Files and asks for administrator rights.
- It adds a Start menu shortcut, and a desktop shortcut if you tick it, both with the `.ico`.
- It installs an uninstaller.
- The `AppId` GUID must never change: upgrades and uninstalls find the app by it.
- The exe has no embedded icon resource yet. Its shortcuts use the `.ico`, and the window shows
  egui's default icon. The installer and the exe aren't code-signed.
- Release builds use the Windows GUI subsystem, so no console window opens behind the app.

The test step on the runner:
- It installs silently with a clean `PATH`.
- It runs `--smoke-test` (video through libmpv) and a replay screenshot, then indexes replays from a
  settings file and counts them in the index database.
- It then uninstalls.
- The runners have no OpenGL driver, so the test copies Mesa's software `opengl32.dll` (pinned) next
  to the installed exe. It is never shipped.
