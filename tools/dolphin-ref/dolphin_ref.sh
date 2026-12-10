#!/usr/bin/env bash
export LC_ALL=C
# dolphin_ref.sh <replay.slp> <frame> <out.png>
# Writes a PNG of Slippi playback Dolphin showing <replay> at Slippi frame index <frame> (-123 = first frame).
# Headless (nested KWin, own D-Bus), isolated Dolphin user dir, no audio. See README.txt next to this file.
set -uo pipefail

HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DOLPHIN="${REF_DOLPHIN:-$HOME/.config/Slippi Launcher/playback/Slippi_Playback-x86_64.AppImage}"
ISO="${REF_ISO:-$HOME/Downloads/Super Smash Bros. Melee (USA) (En,Ja) (v1.02).iso}"
TIMEOUT="${REF_TIMEOUT:-120}"   # seconds for Dolphin to reach the frame
LOCK_WAIT="${REF_LOCK_WAIT:-900}"

die() { echo "dolphin_ref: error: $*" >&2; exit 1; }

[ $# -eq 3 ] || die "usage: dolphin_ref.sh <replay.slp> <frame> <out.png>"
REPLAY="$(realpath -e -- "$1" 2>/dev/null)" || die "replay not found: $1"
FRAME="$2"
OUT="$(realpath -m -- "$3")"
[[ "$FRAME" =~ ^-?[0-9]+$ ]] || die "frame must be an integer Slippi frame index, got '$FRAME'"
[ "$FRAME" -ge -122 ] || die "frame must be >= -122 (frame -123 can't be dumped: the dump starts one frame after startFrame)"
[ -x "$DOLPHIN" ] || die "playback Dolphin not found/executable: $DOLPHIN (set REF_DOLPHIN)"
[ -f "$ISO" ] || die "Melee ISO not found: $ISO (set REF_ISO)"
NEED="python3 ffmpeg ffprobe flock setsid"
[ -n "${REF_X_DISPLAY:-}" ] || NEED="$NEED dbus-run-session kwin_wayland"
for t in $NEED; do
  command -v "$t" >/dev/null || die "missing tool: $t"
done
mkdir -p "$(dirname "$OUT")" || die "can't create output folder for $OUT"
LAST="$(python3 "$HERE/lastframe.py" "$REPLAY")" || die "can't read the replay's frames: $REPLAY"
[ "$FRAME" -le "$LAST" ] || die "frame $FRAME is past the replay's last frame ($LAST)"

# One Dolphin at a time (shared user dir; also keeps real-time playback from being starved).
exec 9>"$HERE/.lock"
flock -w "$LOCK_WAIT" 9 || die "another dolphin_ref.sh run held the lock for over ${LOCK_WAIT}s"

T0=$(date +%s.%N)
RUN="$(mktemp -d "$HERE/run.XXXXXX")" || die "mktemp failed"
USERDIR="$HERE/userdir"
KWIN_PGID=""

cleanup() {
  # Kill only processes this script started, by PID / process group.
  if [ -s "$RUN/dolphin.pid" ]; then
    local dp; dp=$(cat "$RUN/dolphin.pid")
    if [ -r "/proc/$dp/cmdline" ] && tr '\0' ' ' < "/proc/$dp/cmdline" | grep -qF -- "$RUN/comm.json"; then
      kill -INT -- "-$dp" 2>/dev/null; sleep 1; kill -KILL -- "-$dp" 2>/dev/null
    fi
  fi
  if [ -n "$KWIN_PGID" ] && kill -0 "$KWIN_PGID" 2>/dev/null; then
    kill -TERM -- "-$KWIN_PGID" 2>/dev/null; sleep 1; kill -KILL -- "-$KWIN_PGID" 2>/dev/null
  fi
  # The AppImage's FUSE runtime runs in its own session and exits shortly after Dolphin; wait for it
  # (and anything else whose command line names this run's comm file), then kill by PID.
  local i p
  for i in $(seq 1 30); do
    ours=()
    for p in /proc/[0-9]*; do
      [ "${p#/proc/}" = "$$" ] && continue
      { tr "\\0" " " < "$p/cmdline"; } 2>/dev/null | grep -qF -- "$RUN/comm.json" && ours+=("${p#/proc/}")
    done
    [ ${#ours[@]} -eq 0 ] && break
    [ "$i" -eq 30 ] && kill -KILL "${ours[@]}" 2>/dev/null
    sleep 0.1
  done
  [ -n "${REF_KEEP:-}" ] || rm -rf "$RUN"
}
trap cleanup EXIT
trap 'exit 130' INT TERM

# Isolated Dolphin config: frame dump on (lossless FFV1 AVI, native res), no audio, no seekbar.
mkdir -p "$USERDIR/Config"
cat > "$USERDIR/Config/Dolphin.ini" <<'EOF'
[Interface]
ShowSeekbar = False
ConfirmStop = False
[Movie]
DumpFrames = True
DumpFramesSilent = True
[DSP]
DumpAudio = False
Backend = No audio output
Volume = 0
EOF
cat > "$USERDIR/Config/GFX.ini" <<'EOF'
[Settings]
UseFFV1 = True
InternalResolutionFrameDumps = False
ShowFPS = False
EOF

# Video frame k = replay frame startFrame + 1 + k (measured in R1). Ask from FRAME-1, stop a few frames
# later (the last 3-4 frames before the stop are never dumped). Near the game's end, start earlier.
SPAN="${REF_SPAN:-8}"
case "$SPAN" in ''|*[!0-9]*) die "REF_SPAN must be a whole number of frames" ;; esac
START=$((FRAME - 1)); END=$((FRAME + SPAN))
[ "$END" -le "$LAST" ] || END=$LAST
[ "$START" -le $((LAST - 12)) ] || START=$((LAST - 12))
[ "$START" -ge -123 ] || START=-123
CMDID="$(python3 -c 'import uuid; print(uuid.uuid4().hex)')"
python3 - "$RUN/comm.json" "$REPLAY" "$START" "$END" "$CMDID" <<'EOF'
import json, sys
p, r, s, e, c = sys.argv[1:]
json.dump({"mode": "normal", "replay": r, "startFrame": int(s), "endFrame": int(e),
           "isRealTimeMode": False, "commandId": c}, open(p, "w"))
EOF

INNER="$RUN/inner.sh"
{
  printf '#!/bin/sh\nexec'
  for a in python3 "$HERE/driver.py" "$RUN/status.json" "$RUN/dolphin.pid" "$END" "$TIMEOUT" \
           "$DOLPHIN" -u "$USERDIR" -b -e "$ISO" -i "$RUN/comm.json" \
           --cout --output-directory "$RUN/dump" -o ref; do
    printf " '%s'" "$(printf %s "$a" | sed "s/'/'\\\\''/g")"
  done
  printf '\n'
} > "$INNER"
chmod +x "$INNER"
mkdir -p "$RUN/dump"

if [ -n "${REF_X_DISPLAY:-}" ]; then
  # An X server that is already running (e.g. Xvfb), for when the nested compositor fails.
  setsid env DISPLAY="$REF_X_DISPLAY" WAYLAND_DISPLAY= QT_QPA_PLATFORM=xcb "$INNER" >"$RUN/kwin.log" 2>&1 9>&- &
else
  setsid dbus-run-session -- kwin_wayland --virtual --xwayland --width 1280 --height 1024 \
    --socket "ref-$$" --exit-with-session "$INNER" >"$RUN/kwin.log" 2>&1 9>&- &
fi
KWIN_PGID=$!
# Watchdog: the driver has its own timeout; this catches a hung compositor. It must not hold the lock
# fd or stdout, and it ends by itself within 1 s of the compositor exiting.
( exec 9>&- >/dev/null 2>&1; s=$((TIMEOUT + 40))
  while [ $s -gt 0 ] && kill -0 "$KWIN_PGID"; do sleep 1; s=$((s - 1)); done
  [ $s -gt 0 ] || kill -TERM -- "-$KWIN_PGID" ) &
wait "$KWIN_PGID"

[ -s "$RUN/status.json" ] || { tail -5 "$RUN/kwin.log" >&2; die "Dolphin driver produced no status (compositor failed?)"; }
read -r ERR LAST GAME_END GAPS < <(python3 -c '
import json,sys; s=json.load(open(sys.argv[1]))
print(json.dumps(s["error"]).replace(" ","_"), s["last_frame"], s["game_end"], len(s["non_consecutive"]))' "$RUN/status.json")
[ "$ERR" = "null" ] || die "$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["error"])' "$RUN/status.json")"
python3 -c "import json,sys; w=json.load(open(sys.argv[1])).get(\"warning\"); w and print(\"dolphin_ref: warning:\", w, file=sys.stderr)" "$RUN/status.json"
[ "$GAPS" = "0" ] || echo "dolphin_ref: warning: [CURRENT_FRAME] was not consecutive" >&2
if [ "$GAME_END" != "None" ] && [ "$FRAME" -gt "$GAME_END" ]; then die "frame $FRAME is past the game's last frame ($GAME_END)"; fi

AVI="$(ls "$RUN"/dump/*.avi 2>/dev/null | head -1)"
[ -n "$AVI" ] || die "no frame dump was written (see $RUN; set REF_KEEP=1 to keep it)"
N=$(ffprobe -v error -count_frames -select_streams v:0 -show_entries stream=nb_read_frames -of csv=p=0 "$AVI")
[[ "$N" =~ ^[0-9]+$ ]] && [ "$N" -gt 0 ] || die "frame dump is empty or unreadable"
K=$((FRAME - START - 1))
if [ "$K" -ge "$N" ]; then
  # Only near the game's end: the frozen "GAME!" tail frames are never dumped.
  K=$((N - 1)); echo "dolphin_ref: warning: frame $FRAME is in the game's last few frames, which Dolphin never dumps; using the last dumped frame, $((START + 1 + K))" >&2
fi
VF="select=eq(n\\,$K)"
[ -n "${REF_RAW:-}" ] || VF="$VF,scale=640:480:flags=lanczos"
ffmpeg -v error -y -i "$AVI" -vf "$VF" -frames:v 1 -update 1 "$OUT" || die "ffmpeg could not extract the frame"
[ -s "$OUT" ] || die "no PNG written"
python3 -c "import sys,time; print(\"dolphin_ref: wrote %s (replay frame %s, %.1f s)\" % (sys.argv[1], sys.argv[2], time.time()-float(sys.argv[3])))" "$OUT" "$FRAME" "$T0"
