#!/bin/sh
# Run a command inside a nested, invisible KWin Wayland session (with Xwayland), so Dolphin's
# window never shows on the desktop. Linux/KDE test helper only; the app won't do this.
# usage: run_nested.sh <timeout-seconds> <command> [args...]
T=$1; shift
INNER=$(mktemp)
printf '#!/bin/sh\nexec' > "$INNER"
for a in "$@"; do printf " '%s'" "$(printf %s "$a" | sed "s/'/'\\\\''/g")" >> "$INNER"; done
chmod +x "$INNER"
timeout -s INT "$T" kwin_wayland --virtual --xwayland --width 1280 --height 1024 \
  --socket "nested-$$" --exit-with-session "$INNER"
status=$?
rm -f "$INNER"
exit $status
