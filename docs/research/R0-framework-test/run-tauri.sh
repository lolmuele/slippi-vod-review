#!/usr/bin/env bash
# Builds the Tauri test app and runs the webview video/canvas test twice
# (default renderer, then with WEBKIT_DISABLE_DMABUF_RENDERER=1, the usual NVIDIA workaround).
set -e
S="$(cd "$(dirname "$0")" && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
pgrep -f "server.py" >/dev/null || (cd "$S" && python3 -I server.py >server.log 2>&1 &)
cd "$S/src-tauri" && cargo build 2>&1 | tail -3
BIN="$S/src-tauri/target/debug/webview-test"
run() {
  local name="$1"; shift
  rm -f "$S/results/$name.json"
  env "$@" TEST_ENGINE="$name" TEST_MEDIA="$S/media" "$BIN" >"$S/$name.stdout" 2>&1 &
  local pid=$!
  for i in $(seq 1 72); do [ -f "$S/results/$name.json" ] && break; sleep 5; done
  kill $pid 2>/dev/null || true
  [ -f "$S/results/$name.json" ] && echo "$name: done" || echo "$name: NO RESULT (see $S/$name.stdout and results/${name}_log.json)"
}
run tauri_default
run tauri_nodmabuf WEBKIT_DISABLE_DMABUF_RENDERER=1
