#!/bin/sh
set -eu
USAGE="usage: scripts/gate.sh [--list | --fast] [base]
       runs the checks that the files changed since base need, and stamps the exact tree when they pass
       --list  only show them
       --fast  leave out clippy, tests/it and the headless window, and stamp nothing
       exits 75 when the Mac slept through a failure: run it again with the lid open"
MODE=gate
while :; do
  case "${1:-}" in
    --list) MODE=list; shift ;;
    --fast) MODE=fast; shift ;;
    -h|--help) echo "$USAGE"; exit 0 ;;
    -*) echo "$USAGE" >&2; exit 64 ;;
    *) break ;;
  esac
done
HERE=$(cd "$(dirname "$0")" && pwd)
cd "$(git rev-parse --show-toplevel)"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}" RUST_TEST_THREADS="${RUST_TEST_THREADS:-4}" NEXTEST_TEST_THREADS="${NEXTEST_TEST_THREADS:-4}"
NAMED=${1:-origin/$(cat "$HERE/working-branch")}
BASE=$(git rev-parse -q --verify "$NAMED^{commit}") || { echo "gate: no commit named $NAMED (try: git fetch origin)" >&2; exit 1; }
CHANGED=$(git diff --name-only --no-renames "$(git merge-base HEAD "$BASE")"; git ls-files -o --exclude-standard)

PAGES='^app/(src/|scripts/|package|index\.html$|vite)'
APP_RUST='^app/(crates/|src-tauri/|Cargo\.)'
CORE='^(src/|tests/|Cargo\.|build\.rs$|claude-plugin/)'
WORDS='^(ci/|scripts/|yardstick/|docs/|\.github/)|\.md$'
PARTS=" "
want() { PARTS="$PARTS$* "; }
wanted() { case "$PARTS" in *" $1 "*) return 0 ;; esac; return 1; }
touched() { printf '%s\n' "$CHANGED" | grep -Eq "$1"; }
if touched "$WORDS"; then want words; fi
if touched "$PAGES"; then want pages smoke headless; fi
if touched "$APP_RUST"; then want rust headless; fi
if touched "$CORE"; then
  want core
  [ "$MODE" = fast ] || want rust headless
fi
OTHER=$(printf '%s\n' "$CHANGED" | grep -Ev "^$|$WORDS|$PAGES|$APP_RUST|$CORE" | head -n 5 || true)
if [ -n "$OTHER" ] && [ "$MODE" != fast ]; then
  echo "gate: every part runs, because no rule covers" $OTHER
  want words pages smoke rust core headless
fi
if wanted headless && { [ ! -d app/node_modules ] || touched '^app/package'; }; then want npm-ci; fi

command_of() {
  case "$MODE $1" in
    *" npm-ci") echo 'cd app && npm ci --cache "${MAGNESIUM_DEV_CACHE:-$HOME/Library/Caches/magnesium-dev}/npm" --prefer-offline --no-audit --no-fund' ;;
    *" words") echo "python3 ci/check.py python docs" ;;
    *" pages") echo "sh app/scripts/check.sh --pages" ;;
    *" smoke") echo "node app/scripts/webkit-check.mjs --smoke" ;;
    *" rust") echo "sh app/scripts/check.sh --rust" ;;
    "fast core") echo "cargo fmt --all --check && PROPTEST_CASES=16 cargo test --locked --lib" ;;
    *" core") echo "python3 ci/check.py core$(command -v cargo-nextest >/dev/null 2>&1 && echo ' --nextest')" ;;
    *" headless") echo "sh app/scripts/check.sh --headless" ;;
  esac
}

if [ "$MODE" = list ]; then
  for part in npm-ci words pages smoke rust core headless; do
    if wanted "$part"; then echo "$part: $(command_of "$part")"; fi
  done
  exit 0
fi

if command -v caffeinate >/dev/null 2>&1; then caffeinate -i -w $$ & fi
for name in $(env | grep -E '^(CLAUDE|ANTHROPIC)[A-Za-z0-9_]*=' | cut -d= -f1); do unset "$name"; done
clean_tree() { [ -z "$(git status --porcelain)" ] && git rev-parse 'HEAD^{tree}'; }
TREE=$(clean_tree) || TREE=""
SINCE=$(date '+%Y-%m-%d %H:%M:%S')
LOGS=$(mktemp -d "${TMPDIR:-/tmp}/mg-gate.XXXXXX")

run() {
  wanted "$1" || return 0
  if [ -e "$LOGS/failed" ]; then echo "gate: $1 skipped after a failure"; return 0; fi
  began=$(date +%s)
  if sh -c "$(command_of "$1")" >"$LOGS/$1.log" 2>&1 </dev/null; then
    echo "gate: $1 passed in $(($(date +%s) - began)) s"
  else
    : >"$LOGS/failed"
    { echo "gate: $1 FAILED; the end of $LOGS/$1.log:"; tail -n 35 "$LOGS/$1.log"; } >&2
  fi
}
run npm-ci
run words & words=$!
run pages
run smoke
wait "$words"
run rust
run core
[ "$MODE" = fast ] || run headless

if [ -e "$LOGS/failed" ]; then
  if slept=$(sh "$HERE/slept-since.sh" "$SINCE"); then
    echo "gate: the Mac went to sleep $slept, so this result means nothing; run it again with the lid open" >&2
    exit 75
  fi
  exit 1
fi
rm -rf "$LOGS"
if [ "$MODE" = fast ]; then
  echo "gate: the quick checks passed; clippy, tests/it and the headless window did not run"
elif [ -n "$TREE" ] && [ "$(clean_tree)" = "$TREE" ]; then
  STAMPS=$(git rev-parse --path-format=absolute --git-common-dir)/magnesium-gate
  mkdir -p "$STAMPS"
  echo "$BASE" >"$STAMPS/$TREE"
  echo "gate: passed; stamped $STAMPS/$TREE"
else
  echo "gate: passed, with no stamp, because the worktree is not clean"
fi
