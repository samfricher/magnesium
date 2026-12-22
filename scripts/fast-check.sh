#!/bin/sh
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
BASE=${1:-origin/$(cat "$ROOT/scripts/working-branch")}
cd "$ROOT"

FROM=$(git merge-base HEAD "$BASE" 2>/dev/null) || { echo "fast-check: no commit named $BASE (try: git fetch origin)" >&2; exit 1; }
CHANGED=$( (git diff --name-only --no-renames "$FROM"; git ls-files -o --exclude-standard) | sort -u)
has() { printf '%s\n' "$CHANGED" | grep -Eq "$1"; }

NOTE="fast-check: the runtime's clippy and tests/it were not run; the full check is: python3 ci/check.py"
STARTED=$(date +%s)
PIDS=""
LOGS=$(mktemp -d "${TMPDIR:-/tmp}/mg-fast-check.XXXXXX")
trap 'rm -rf "$LOGS"' EXIT

launch() {
  name=$1; shift
  (
    s=$(date +%s)
    code=0
    "$@" >"$LOGS/$name.log" 2>&1 || code=$?
    echo "$code $(( $(date +%s) - s ))" >"$LOGS/$name.code"
    exit "$code"
  ) &
  PIDS="$PIDS $!:$name"
}

if has '^src/|^tests/|^Cargo\.|^build\.rs$|^claude-plugin/'; then
  launch rust-fmt cargo fmt --all --check
  if command -v cargo-nextest >/dev/null 2>&1; then
    launch rust-lib env PROPTEST_CASES=16 cargo nextest run --locked --lib --status-level=fail
  else
    launch rust-lib env PROPTEST_CASES=16 cargo test --locked --lib -- -q
  fi
fi

if has '^app/src/|^app/scripts/|^app/package'; then
  launch pages sh app/scripts/check.sh --pages
  if has '^app/src/'; then
    launch webkit node app/scripts/webkit-check.mjs --smoke
  fi
fi

if has '^app/(crates/|src-tauri/|Cargo\.)'; then
  launch app-rust sh app/scripts/check.sh --rust
fi

if has '^ci/|^yardstick/|^workers/|\.md$|^docs/'; then
  launch words python3 ci/check.py --fast python docs
fi

if [ -z "$PIDS" ]; then
  COUNT=$(printf '%s\n' "$CHANGED" | grep -c . || true)
  if [ "$COUNT" = 0 ]; then
    echo "fast-check: no file differs from $BASE, so nothing ran"
  else
    echo "fast-check: $COUNT file(s) differ from $BASE and none has a quick check, so nothing ran"
    echo "$NOTE"
  fi
  exit 0
fi

FAIL=0
for entry in $PIDS; do
  pid=${entry%%:*}
  name=${entry#*:}
  wait "$pid" || FAIL=1
  read -r code took <"$LOGS/$name.code"
  if [ "$code" = 0 ]; then
    echo "  passed  $name (${took}s)"
  else
    echo "  FAILED  $name (${took}s)"
    tail -35 "$LOGS/$name.log" >&2
  fi
done

ELAPSED=$(( $(date +%s) - STARTED ))
if [ "$FAIL" != 0 ]; then
  echo "fast-check: failed in ${ELAPSED}s" >&2
  echo "$NOTE" >&2
  exit 1
fi
echo "fast-check: the quick checks passed in ${ELAPSED}s"
echo "$NOTE"
