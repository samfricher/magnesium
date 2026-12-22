#!/bin/sh
set -eu
USAGE="usage: scripts/gate.sh [--list] [base]
       holds off idle sleep with caffeinate -i while it runs; a closed lid still sleeps the Mac, and a failure the Mac slept through exits 75: run it again"
LIST=0
case "${1:-}" in
  --list) LIST=1; shift ;;
  -*) echo "$USAGE" >&2; exit 64 ;;
esac
[ $# -le 1 ] || { echo "$USAGE" >&2; exit 64; }
HERE=$(cd "$(dirname "$0")" && pwd)
BASE=${1:-origin/$(cat "$HERE/working-branch")}
ROOT=$(git rev-parse --show-toplevel 2>/dev/null) || { echo "gate: run me inside a checkout of this repository" >&2; exit 1; }
cd "$ROOT"

BASE_COMMIT=$(git rev-parse -q --verify "$BASE^{commit}") || { echo "gate: no commit named $BASE (try: git fetch origin)" >&2; exit 1; }
FROM=$(git merge-base HEAD "$BASE_COMMIT") || { echo "gate: HEAD shares no history with $BASE" >&2; exit 1; }
DIFFER=$(git diff --name-only --no-renames "$BASE_COMMIT")
CHANGED=$( (git diff --name-only --no-renames "$FROM" | grep -Fx -e "$DIFFER" || true; git ls-files -o --exclude-standard) | sort -u)
has() { printf '%s\n' "$CHANGED" | grep -Eq "$1"; }

WANT=" "
want() { for part in "$@"; do case "$WANT" in *" $part "*) ;; *) WANT="$WANT$part " ;; esac; done; }

PAGES_RULE='^app/src/|^app/scripts/|^app/package|^app/index\.html$|^app/vite'
APP_RUST_RULE='^app/(crates/|src-tauri/|Cargo\.)'
CORE_RULE='^src/|^tests/|^Cargo\.|^build\.rs$|^claude-plugin/'
WORDS_RULE='^ci/|^scripts/|^yardstick/|^workers/|^docs/|\.md$|^\.github/'
if has "$PAGES_RULE"; then want pages smoke headless; fi
if has "$APP_RUST_RULE"; then want rust headless; fi
if has "$CORE_RULE"; then want core rust headless; fi
if has "$WORDS_RULE"; then want words; fi
UNRULED=$(printf '%s\n' "$CHANGED" | grep -v '^$' | grep -Ev "$PAGES_RULE|$APP_RUST_RULE|$CORE_RULE|$WORDS_RULE" || true)
UNRULED_LINE=""
if [ -n "$UNRULED" ]; then
  want words pages smoke rust core headless
  UNRULED_LINE="gate: every part runs because no rule covers $(printf '%s\n' "$UNRULED" | grep -c .) changed file(s), such as: $(printf '%s\n' "$UNRULED" | head -n 5 | tr '\n' ' ')"
fi
case "$WANT" in
  *" pages "*|*" smoke "*|*" rust "*|*" headless "*)
    if [ ! -d app/node_modules ] || has '^app/package'; then want npm-ci; fi ;;
esac

ORDER="npm-ci words pages smoke rust core headless"
PARTS=""
for part in $ORDER; do
  case "$WANT" in *" $part "*) PARTS="$PARTS $part" ;; esac
done
PARTS=${PARTS# }

command_of() {
  case "$1" in
    npm-ci) echo 'cd app && npm ci --cache "${MAGNESIUM_DEV_CACHE:-$HOME/Library/Caches/magnesium-dev}/npm" --prefer-offline --no-audit --no-fund' ;;
    words) echo "python3 ci/check.py --fast python docs" ;;
    pages) echo "sh app/scripts/check.sh --pages" ;;
    smoke) echo "node app/scripts/webkit-check.mjs --smoke" ;;
    rust) echo "sh app/scripts/check.sh --rust" ;;
    core) echo "python3 ci/check.py core" ;;
    headless) echo "sh app/scripts/check.sh --headless" ;;
  esac
}

NEVER="gate: never runs the real window (check.sh --window, prove.sh, selftest.sh) or the hosted checks; those gate the install, not the merge"
COUNT=$(printf '%s\n' "$CHANGED" | grep -c . || true)

if [ "$LIST" = 1 ]; then
  [ -z "$UNRULED_LINE" ] || echo "$UNRULED_LINE"
  for part in $PARTS; do echo "$part: $(command_of "$part")"; done
  [ -n "$PARTS" ] || echo "gate: $COUNT file(s) differ from $BASE and none needs a part, so nothing would run"
  exit 0
fi

if command -v caffeinate >/dev/null 2>&1; then caffeinate -i -w $$ >/dev/null 2>&1 & fi

for name in $(env | grep -E '^(CLAUDE|ANTHROPIC)[A-Za-z0-9_]*=' | cut -d= -f1); do unset "$name"; done

TREE=$(git rev-parse 'HEAD^{tree}')
CLEAN=1
[ -z "$(git status --porcelain)" ] || CLEAN=0
echo "gate: tree $TREE against $BASE ($BASE_COMMIT), $COUNT file(s) differ"
[ "$CLEAN" = 1 ] || echo "gate: the worktree has uncommitted changes, so a pass writes no stamp; commit them first to get one"
[ -z "$UNRULED_LINE" ] || echo "$UNRULED_LINE"
echo "$NEVER"

LOGS=$(mktemp -d "${TMPDIR:-/tmp}/mg-gate.XXXXXX")
STARTED=$(date +%s)
SINCE=$(date '+%Y-%m-%d %H:%M:%S')
FAIL=0
DONE=""

launch() {
  (
    s=$(date +%s)
    code=0
    sh -c "$(command_of "$1")" >"$LOGS/$1.log" 2>&1 </dev/null || code=$?
    echo "$code $(( $(date +%s) - s ))" >"$LOGS/$1.code"
    exit "$code"
  ) &
  PIDS="$PIDS $!:$1"
}

collect() {
  for entry in $PIDS; do
    wait "${entry%%:*}" || true
    name=${entry#*:}
    read -r code took <"$LOGS/$name.code"
    echo "gate: $name exit $code in $took s"
    DONE="$DONE $name:$took"
    if [ "$code" != 0 ]; then
      FAIL=1
      tail -35 "$LOGS/$name.log" >&2
      echo "gate: the whole log of $name is $LOGS/$name.log" >&2
    fi
  done
  PIDS=""
}

skip() { echo "gate: $1 skipped after an earlier failure"; }

PIDS=""
for wave in "npm-ci" "words pages smoke" "rust" "core" "headless"; do
  for part in $wave; do
    case " $PARTS " in *" $part "*) ;; *) continue ;; esac
    if [ "$FAIL" = 0 ]; then launch "$part"; else skip "$part"; fi
  done
  collect
done

ELAPSED=$(( $(date +%s) - STARTED ))
if [ -z "$PARTS" ]; then
  echo "gate: $COUNT file(s) differ from $BASE and none needs a part, so nothing ran"
fi
if [ "$FAIL" != 0 ]; then
  if SLEPT=$(sh "$HERE/slept-since.sh" "$SINCE"); then
    echo "gate: the Mac went to sleep during the run ($SLEPT), so this result means nothing and nothing was stamped; run the gate again with the lid open" >&2
    exit 75
  fi
  echo "gate: FAILED in $ELAPSED s; nothing was stamped" >&2
  exit 1
fi
rm -rf "$LOGS"

if [ "$CLEAN" = 1 ] && [ -z "$(git status --porcelain)" ] && [ "$(git rev-parse 'HEAD^{tree}')" = "$TREE" ]; then
  STAMPS="$(cd "$(git rev-parse --git-common-dir)" && pwd)/magnesium-gate"
  mkdir -p "$STAMPS"
  printf 'tree %s\nbase %s\nparts%s\nseconds %s\n' "$TREE" "$BASE_COMMIT" "$(for each in $DONE; do printf ' %s' "$each"; done)" "$ELAPSED" >"$STAMPS/$TREE.tmp"
  mv "$STAMPS/$TREE.tmp" "$STAMPS/$TREE"
  echo "gate: passed in $ELAPSED s; stamped $STAMPS/$TREE"
else
  echo "gate: passed in $ELAPSED s; no stamp, because the worktree was not clean or changed during the gate"
fi
