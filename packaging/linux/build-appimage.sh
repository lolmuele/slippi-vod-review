#!/usr/bin/env bash
# Builds dist/slippi-vod-review-<version>-x86_64.AppImage from an already built release binary.
#
#   cargo build --release --locked -p app
#   packaging/linux/build-appimage.sh
#
# Run it on the OLDEST distro the AppImage should support (CI uses debian:12): the AppImage needs a
# glibc at least as new as the build machine's, and it bundles that machine's libmpv and ffmpeg.
# Needs: curl, file, sha256sum, the libmpv the binary was linked against, and ffmpeg (bundled as a
# fallback for HQ renders; a system ffmpeg is preferred at run time, see AppRun).
#
# Environment: BIN (the binary, default target/release/slippi-vod-review), OUT_DIR (default dist),
# TOOLS_DIR (where the pinned tools are downloaded, default target/packaging-tools),
# BUNDLE_FFMPEG=0 to leave ffmpeg out.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$ROOT"

BIN="${BIN:-target/release/slippi-vod-review}"
OUT_DIR="${OUT_DIR:-dist}"
TOOLS_DIR="${TOOLS_DIR:-target/packaging-tools}"
BUNDLE_FFMPEG="${BUNDLE_FFMPEG:-1}"
APPDIR="target/AppDir"

# Pinned tools (bump the version and the hash together).
LINUXDEPLOY_URL="https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-x86_64.AppImage"
LINUXDEPLOY_SHA256="c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d"
# appimagetool 1.9.x embeds the static type-2 runtime, which doesn't need libfuse2 on the host.
APPIMAGETOOL_URL="https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage"
APPIMAGETOOL_SHA256="ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0"

# The tools are AppImages themselves; containers have no FUSE.
export APPIMAGE_EXTRACT_AND_RUN=1
export ARCH=x86_64

fetch() { # url sha256 file
    if [ ! -f "$3" ] || ! echo "$2  $3" | sha256sum -c --status; then
        echo "downloading $1"
        curl -fsSL --retry 4 -o "$3.part" "$1"
        echo "$2  $3.part" | sha256sum -c --quiet
        mv "$3.part" "$3"
    fi
    chmod +x "$3"
}

mkdir -p "$TOOLS_DIR" "$OUT_DIR"
LINUXDEPLOY="$TOOLS_DIR/linuxdeploy-x86_64.AppImage"
APPIMAGETOOL="$TOOLS_DIR/appimagetool-x86_64.AppImage"
fetch "$LINUXDEPLOY_URL" "$LINUXDEPLOY_SHA256" "$LINUXDEPLOY"
fetch "$APPIMAGETOOL_URL" "$APPIMAGETOOL_SHA256" "$APPIMAGETOOL"

[ -x "$BIN" ] || { echo "no binary at $BIN: run cargo build --release --locked -p app first" >&2; exit 1; }
VERSION="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version *= *"\(.*\)"/\1/p' Cargo.toml)"
[ -n "$VERSION" ] || { echo "no version in Cargo.toml" >&2; exit 1; }

rm -rf "$APPDIR"
args=(
    --appdir "$APPDIR"
    --executable "$BIN"
    --desktop-file packaging/linux/slippi-vod-review.desktop
    --icon-file packaging/icons/slippi-vod-review.png
    --icon-filename slippi-vod-review
    --custom-apprun packaging/linux/AppRun
    # Always the host's (a bundled one is older than the host's Mesa/NVIDIA libraries need).
    --exclude-library 'libstdc++.so*'
    --exclude-library 'libgcc_s.so*'
    # The host's Mesa/NVIDIA libraries are loaded into this process too (linuxdeploy's excludelist
    # has GL/EGL and X11): libraries they share with libmpv must be the host's, or an older bundled
    # copy shadows the one they were built against. The loaders (libva, libvdpau, libvulkan) are
    # bundled: they are ABI-stable, and libmpv falls back to software decoding without a driver.
    --exclude-library 'libdrm.so*'
    --exclude-library 'libdrm_*.so*'
    --exclude-library 'libgbm.so*'
    --exclude-library 'libwayland-*.so*'
)
# winit loads these with dlopen, so linuxdeploy can't see them; bundled because minimal installs
# lack the X11 one (the app's RUNPATH also applies to its dlopen calls).
# libjack is on linuxdeploy's excludelist (it must match a running JACK server), but libmpv and
# ffmpeg link it and many desktops don't install it; the app never uses JACK, so it is bundled.
for lib in libxkbcommon.so.0 libxkbcommon-x11.so.0 libjack.so.0; do
    path="$(ldconfig -p | awk -v l="$lib" '$1 == l && /x86-64/ { print $NF; exit }')"
    [ -n "$path" ] || { echo "$lib not found (libxkbcommon-x11-0, libjack-jackd2-0)" >&2; exit 1; }
    args+=(--library "$path")
done
FFMPEG=""
if [ "$BUNDLE_FFMPEG" = 1 ]; then
    FFMPEG="$(command -v ffmpeg)" || { echo "ffmpeg not found (BUNDLE_FFMPEG=0 to leave it out)" >&2; exit 1; }
    args+=(--executable "$FFMPEG")
fi
"$LINUXDEPLOY" "${args[@]}"

if [ -n "$FFMPEG" ]; then
    # Out of usr/bin, so the app's "ffmpeg next to our exe" lookup doesn't prefer it over the system
    # one; AppRun adds usr/libexec to the end of PATH. Its RPATH ($ORIGIN/../lib) still points at usr/lib.
    mkdir -p "$APPDIR/usr/libexec"
    mv "$APPDIR/usr/bin/ffmpeg" "$APPDIR/usr/libexec/ffmpeg"
fi

# Licences of what we ship (libmpv and ffmpeg builds are GPL; their sources are the distro's packages).
mkdir -p "$APPDIR/usr/share/doc/slippi-vod-review"
cp LICENSE "$APPDIR/usr/share/doc/slippi-vod-review/LICENSE"
cp packaging/THIRD-PARTY.md "$APPDIR/usr/share/doc/slippi-vod-review/THIRD-PARTY.md"

OUT="$OUT_DIR/slippi-vod-review-$VERSION-x86_64.AppImage"
"$APPIMAGETOOL" --no-appstream "$APPDIR" "$OUT"
echo "built $OUT"
