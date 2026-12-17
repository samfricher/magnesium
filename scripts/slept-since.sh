#!/bin/sh
set -u
USAGE="usage: scripts/slept-since.sh 'YYYY-MM-DD HH:MM:SS'
       prints the reason and time of the first sleep the Mac entered at or after that local time and exits 0; exits 1 if it did not sleep
       reads pmset -g log for at most \${MAGNESIUM_SLEEP_SECONDS:-15} s, or the file of log lines named by MAGNESIUM_SLEEP_LOG"
case "${1:-}" in
  [0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]\ [0-9][0-9]:[0-9][0-9]:[0-9][0-9]) SINCE=$1 ;;
  *) echo "$USAGE" >&2; exit 64 ;;
esac

pick() {
  awk -v since="$SINCE" -v q="'" '
    $4 == "Sleep" && index($0, "Entering Sleep state") && ($1 " " $2) >= since {
      reason = "Sleep"
      i = index($0, "due to " q)
      if (i) {
        reason = substr($0, i + 8)
        j = index(reason, q)
        if (j) reason = substr(reason, 1, j - 1)
      }
      print reason " at " $2
      found = 1
      exit
    }
    END { exit found ? 0 : 1 }
  '
}

if [ -n "${MAGNESIUM_SLEEP_LOG:-}" ]; then
  [ -f "$MAGNESIUM_SLEEP_LOG" ] || exit 1
  grep -F 'Entering Sleep state' "$MAGNESIUM_SLEEP_LOG" | pick
  exit
fi
command -v pmset >/dev/null 2>&1 || exit 1

RAW=$(mktemp "${TMPDIR:-/tmp}/mg-sleep.XXXXXX") || exit 1
trap 'rm -f "$RAW"' EXIT
pmset -g log >"$RAW" 2>/dev/null &
reader=$!
(
  trap 'kill "$timer" 2>/dev/null; exit 0' TERM
  sleep "${MAGNESIUM_SLEEP_SECONDS:-15}" &
  timer=$!
  wait "$timer"
  kill "$reader" 2>/dev/null
) >/dev/null 2>&1 &
guard=$!
code=0
wait "$reader" 2>/dev/null || code=$?
kill "$guard" 2>/dev/null
wait "$guard" 2>/dev/null
[ "$code" = 0 ] || exit 1
grep -F 'Entering Sleep state' "$RAW" | pick
