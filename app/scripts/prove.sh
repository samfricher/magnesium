#!/bin/sh
set -eu
APP=$(cd "$(dirname "$0")/.." && pwd)
ROOT=$(cd "$APP/.." && pwd)
BASE=origin/main
ALL=""
LIST=""
WEBKIT=""
RELEASE=""
while [ $# -gt 0 ]; do
  case "$1" in
    --base) BASE=${2:?--base needs a commit}; shift 2 ;;
    --all) ALL=1; shift ;;
    --list) LIST=1; shift ;;
    --webkit) WEBKIT=1; shift ;;
    --release) RELEASE=1; shift ;;
    *) echo "prove.sh: unknown argument $1" >&2; exit 64 ;;
  esac
done

cd "$ROOT"
if [ -n "${PROVE_CHANGED+set}" ]; then
  CHANGED=$PROVE_CHANGED
else
  FROM=$(git merge-base HEAD "$BASE" 2>/dev/null) || { echo "prove.sh: no commit named $BASE (try: git fetch origin)" >&2; exit 1; }
  CHANGED=$( (git diff --name-only --no-renames "$FROM"; git ls-files -o --exclude-standard) | sort -u)
fi
has() { printf '%s\n' "$CHANGED" | grep -Eq "$1"; }
RUNTIME=""; WINDOW=""; WINDOW_RUST=""
if [ -n "$ALL" ] || printf '%s\n' "$CHANGED" | grep -Ev '^app/|^scripts/|^[^/]*\.md$|^ci/|^\.github/|^LICENSE' | grep -q .; then RUNTIME=1; fi
if [ -n "$RUNTIME" ] || has '^app/'; then WINDOW=1; fi
if [ -n "$RUNTIME" ] || has '^app/(crates/|src-tauri/|Cargo\.)'; then WINDOW_RUST=1; fi

if [ -n "$LIST" ]; then
  echo words
  if [ -n "$WINDOW" ] && [ -n "$WEBKIT" ]; then printf 'pages\nwebkit\n'; elif [ -n "$WINDOW" ]; then printf 'pages\nbuild\nwindow\n'; fi
  if [ -n "$WINDOW_RUST" ]; then echo rust; elif [ -n "$WINDOW" ]; then echo unit; fi
  [ -z "$RUNTIME" ] || echo runtime
  exit 0
fi

mkdir -p "$APP/target/prove"
find "$APP/target/prove" -mindepth 1 -maxdepth 1 -mtime +1 -exec rm -rf {} + 2>/dev/null || true
LOGS="$APP/target/prove/$(date +%H%M%S)-$$"
mkdir -p "$LOGS"
STARTED=$(date +%s)
echo "prove: $(printf '%s\n' "$CHANGED" | grep -c . || true) file(s) differ from $BASE"

run() {
  part=$1; shift
  s=$(date +%s); code=0
  "$@" > "$LOGS/$part.log" 2>&1 || code=$?
  echo "$code $(( $(date +%s) - s ))" > "$LOGS/$part.code"
  [ "$code" = 0 ]
}

[ -n "$RUNTIME" ] || echo "prove: no file of the runtime differs, so its Rust checks are left out"
[ -n "$WINDOW" ] || echo "prove: no file under app/ differs, so the window's checks are left out"
[ -z "$WINDOW" ] || [ -n "$WINDOW_RUST" ] || echo "prove: no Rust under app/ differs, so of the window's Rust checks only the core's unit tests run"

run words python3 ci/check.py --fast python docs &
P_WORDS=$!

P_RUNTIME=""
if [ -n "$RUNTIME" ]; then
  run runtime python3 ci/check.py --fast core &
  P_RUNTIME=$!
fi

P_WIN=""
if [ -n "$WINDOW" ]; then
  (
    cd "$APP"
    if run pages sh scripts/check.sh --pages; then
      if [ -n "$WEBKIT" ]; then
        run webkit node scripts/webkit-check.mjs --smoke || true
      else
        s=$(date +%s); code=0
        RT_FLAG="--debug-runtime"
        [ -z "$RELEASE" ] || RT_FLAG="--runtime"
        MAGNESIUM=$(sh scripts/window-build.sh "$RT_FLAG" 2> "$LOGS/build.log") || code=$?
        [ "$code" != 0 ] || BIN=$(WINDOW_PAGES_BUILT=1 sh scripts/window-build.sh 2>> "$LOGS/build.log") || code=$?
        echo "$code $(( $(date +%s) - s ))" > "$LOGS/build.code"
        if [ "$code" = 0 ]; then
          echo "prove: the real window runs on the runtime built here, $MAGNESIUM"
          NAME="magnesium-window-prove-$$"
          OWN="$(dirname "$BIN")/$NAME"
          cp -c "$BIN" "$OWN" 2>/dev/null || cp "$BIN" "$OWN"
          mkdir -p "$LOGS/drive"
          run window env MAGNESIUM_TEST_BINARY="$MAGNESIUM" MAGNESIUM_APP_BIN="$OWN" MAGNESIUM_APP_DRIVE="$LOGS/drive" sh scripts/selftest.sh --quick || true
          rm -rf "$OWN" "$HOME/Library/WebKit/$NAME" "$HOME/Library/Caches/$NAME"
        fi
      fi
      if [ -n "$WINDOW_RUST" ]; then
        run rust sh scripts/check.sh --rust || true
      else
        if command -v cargo-nextest >/dev/null 2>&1; then
          run unit env MACOSX_DEPLOYMENT_TARGET=10.13 cargo nextest run --locked -p mg-core --lib --status-level=fail || true
        else
          run unit env MACOSX_DEPLOYMENT_TARGET=10.13 cargo test --locked -p mg-core --lib || true
        fi
      fi
    fi
  ) &
  P_WIN=$!
fi

wait "$P_WORDS" || true
[ -z "$P_WIN" ] || wait "$P_WIN" || true
[ -z "$P_RUNTIME" ] || wait "$P_RUNTIME" || true

FAILED=""
PASSED=""
for part in words pages webkit build window unit rust runtime; do
  [ -f "$LOGS/$part.code" ] || continue
  read -r code took < "$LOGS/$part.code"
  if [ "$code" = 0 ]; then
    echo "  passed  $part (${took}s)"
    PASSED="$PASSED $part"
  else
    echo "  FAILED  $part (${took}s): $LOGS/$part.log"
    FAILED="$FAILED $part"
  fi
done
for part in $FAILED; do
  echo
  echo "---- the end of $part.log ----"
  tail -40 "$LOGS/$part.log"
done
echo
NOTE=""
[ -z "$WEBKIT" ] || NOTE="; the real window did not run"
if [ -n "$FAILED" ]; then
  echo "prove: failed:$FAILED, after $(( $(date +%s) - STARTED ))s$NOTE"
  exit 1
fi
echo "prove: passed:$PASSED, in $(( $(date +%s) - STARTED ))s$NOTE"
