#!/usr/bin/env bash
# Offline startup and process-tree memory sample for the packaged app.
# Requires a display; Xvfb is accepted. Results are fixture-only.
set -euo pipefail

DIR="${1:-$PWD/dist/oxicord-native-linux-x64}"
LOG="$(mktemp -t oxicord-bench.XXXXXX.log)"
START_NS="$(date +%s%N)"
"$DIR/run-oxcord.sh" >"$LOG" 2>&1 &
PID=$!

collect() {
  printf '%s\n' "$1"
  local child
  for child in $(pgrep -P "$1" 2>/dev/null || true); do collect "$child"; done
}

READY=0
for _ in $(seq 1 150); do
  if grep -q '\[oxicord\] timeline ready' "$LOG"; then READY=1; break; fi
  if ! kill -0 "$PID" 2>/dev/null; then break; fi
  sleep 0.1
done
END_NS="$(date +%s%N)"
if [ "$READY" -ne 1 ]; then
  echo "startup failed; log follows" >&2
  cat "$LOG" >&2
  pkill -P "$PID" 2>/dev/null || true
  kill "$PID" 2>/dev/null || true
  exit 1
fi

sleep 6
mapfile -t ALL < <(collect "$PID")
RSS_KB=0
PSS_KB=0
for process in "${ALL[@]}"; do
  value="$(ps -o rss= -p "$process" 2>/dev/null | tr -d ' ' || true)"
  [ -n "$value" ] && RSS_KB=$((RSS_KB + value))
  if [ -r "/proc/$process/smaps_rollup" ]; then
    pss="$(awk '/^Pss:/{print $2}' "/proc/$process/smaps_rollup" 2>/dev/null | head -1 || true)"
    [ -n "$pss" ] && PSS_KB=$((PSS_KB + pss))
  fi
done

STARTUP_MS=$(( (END_NS - START_NS) / 1000000 ))
echo "startup_ms=$STARTUP_MS"
echo "tree_rss_mb=$((RSS_KB / 1024))"
echo "tree_pss_mb=$((PSS_KB / 1024))"
echo "pids=${ALL[*]}"
for process in "${ALL[@]}"; do kill "$process" 2>/dev/null || true; done
wait "$PID" 2>/dev/null || true
rm -f "$LOG"
