#!/bin/sh
set -eu
USAGE="usage: scripts/gate.sh [--list | --fast] [--all] [--again] [base]
       runs the checks that the files changed since base need, and stamps the exact tree when they pass
       a check that already passed on the same committed files with the same tools is not repeated
       --all   every check, whatever changed
       --again repeat the checks that already passed
       --list  only show them
       --fast  leave out clippy, tests/it and the headless window, and give no stamp to merge on
       exits 75 when the Mac slept through a failure: run it again with the lid open"
MODE=gate
ALL=""
AGAIN=""
while :; do
  case "${1:-}" in
    --list) MODE=list; shift ;;
    --fast) MODE=fast; shift ;;
    --all) ALL=1; shift ;;
    --again) AGAIN=1; shift ;;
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

PAGES='^app/(src/|scripts/|public/|package|tsconfig\.json$|index\.html$|vite)'
APP_RUST='^app/(crates/|src-tauri/|Cargo\.)'
CORE='^(src/|tests/|Cargo\.|build\.rs$|claude-plugin/)'
WORDS='^(ci/|scripts/|yardstick/|docs/|\.github/)|\.md$'
EVERY="words scripts pages smoke rust core headless"
PARTS=" "
want() { PARTS="$PARTS$* "; }
wanted() { case "$PARTS" in *" $1 "*) return 0 ;; esac; return 1; }
touched() { printf '%s\n' "$CHANGED" | grep -Eq "$1"; }
if touched "$WORDS"; then want words; fi
if touched '^(ci/|scripts/|\.github/)'; then want scripts; fi
if touched "$PAGES"; then want pages smoke headless; fi
if touched "$APP_RUST"; then want rust headless; fi
if touched "$CORE"; then
  want core
  [ "$MODE" = fast ] || want rust headless
fi
OTHER=$(printf '%s\n' "$CHANGED" | grep -Ev "^$|$WORDS|$PAGES|$APP_RUST|$CORE" | head -n 5 || true)
if [ -n "$OTHER" ] && [ "$MODE" = fast ]; then
  echo "gate: every quick part runs, because no rule covers" $OTHER
  want words scripts pages smoke core
elif [ -n "$OTHER" ]; then
  echo "gate: every part runs, because no rule covers" $OTHER
  want $EVERY
fi
[ -z "$ALL" ] || want $EVERY
if { wanted pages || wanted headless; } && { [ ! -d app/node_modules ] || touched '^app/package'; }; then want npm-ci; fi

command_of() {
  case "$MODE $1" in
    *" npm-ci") echo 'cd app && npm ci --cache "${MAGNESIUM_DEV_CACHE:-$HOME/Library/Caches/magnesium-dev}/npm" --prefer-offline --no-audit --no-fund' ;;
    *" words") echo "python3 ci/check.py yardstick docs" ;;
    *" scripts") echo "python3 ci/check.py scripts" ;;
    *" pages") echo "sh app/scripts/check.sh --pages" ;;
    *" smoke") echo "node app/scripts/webkit-check.mjs --smoke" ;;
    *" rust") echo "sh app/scripts/check.sh --rust" ;;
    "fast core") echo "cargo fmt --all --check && PROPTEST_CASES=16 cargo test --locked --lib" ;;
    *" core") echo "python3 ci/check.py core$(command -v cargo-nextest >/dev/null 2>&1 && echo ' --nextest')" ;;
    *" headless") echo "sh app/scripts/check.sh --headless" ;;
  esac
}

if [ "$MODE" = list ]; then
  for part in npm-ci $EVERY; do
    if wanted "$part"; then echo "$part: $(command_of "$part")"; fi
  done
  exit 0
fi

if command -v caffeinate >/dev/null 2>&1; then caffeinate -i -w $$ & fi
for name in $(env | grep -E '^((CLAUDE|ANTHROPIC)[A-Za-z0-9_]*|MAGNESIUM_TEST_BINARY)=' | cut -d= -f1); do unset "$name"; done
clean_tree() { [ -z "$(git status --porcelain)" ] && git rev-parse 'HEAD^{tree}'; }
TREE=$(clean_tree) || TREE=""
SINCE=$(date '+%Y-%m-%d %H:%M:%S')
STAMPS=$(git rev-parse --path-format=absolute --git-common-dir)/magnesium-gate
PASSES=$STAMPS-passes
mkdir -p "$STAMPS" "$PASSES"
LOGS=$(mktemp -d "${TMPDIR:-/tmp}/mg-gate.XXXXXX")

conditions() {
  set +e
  NOTES=$LOGS/conditions
  mkdir "$NOTES"
  n=100
  note() { n=$((n + 1)); "$@" >"$NOTES/$n" 2>&1 & }
  note command -v python3
  note sw_vers
  note uname -mrs
  note rustc -vV
  note cargo nextest --version
  note cc --version
  note node -v
  note git --version
  note tectonic --version
  for python in $({ ls /usr/local/bin/python3 /opt/homebrew/bin/python3 /usr/bin/python3; which -a python3; } | sort -u); do
    note "$python" -E -c 'import sys, importlib.metadata as m; print(sys.version, sorted(str((d.metadata["Name"], d.version)) for d in m.distributions()))'
  done
  wait
  cat "$NOTES"/*
  rm -rf "$NOTES"
  cat "${CARGO_HOME:-$HOME/.cargo}/config.toml" app/node_modules/.package-lock.json
  env | grep -E '^((CARGO|RUST|PROPTEST|NEXTEST|NODE|NPM|npm|PYTHON|VITE|TAURI|PLAYWRIGHT|MAGNESIUM|MACOSX|LC)_?[A-Za-z0-9_]*|CC|CXX|[A-Z]*FLAGS|SDKROOT|LANG|TZ)=' | grep -Ev '^[A-Z_]*(JOBS|THREADS)=' | sort
}
CONDITIONS=""
pass_of() { echo "$PASSES/$(printf '%s\n' "$TREE" "$CONDITIONS" "$(command_of "$1")" | git hash-object --stdin)"; }

run() {
  wanted "$1" || return 0
  if [ -e "$LOGS/failed" ]; then echo "gate: $1 skipped after a failure"; return 0; fi
  PASS=""
  [ -z "$CONDITIONS" ] || PASS=$(pass_of "$1")
  if [ -z "$AGAIN" ] && [ -n "$PASS" ] && [ -f "$PASS" ]; then echo "gate: $1 already passed on these files"; return 0; fi
  began=$(date +%s)
  if sh -c "$(command_of "$1")" >"$LOGS/$1.log" 2>&1 </dev/null; then
    echo "gate: $1 passed in $(($(date +%s) - began)) s"
    if [ -n "$PASS" ] && [ "$(clean_tree)" = "$TREE" ]; then echo "$1 $TREE" >"$PASS"; fi
  else
    : >"$LOGS/failed"
    [ -z "$PASS" ] || rm -f "$PASS" "$STAMPS/$TREE"
    { echo "gate: $1 FAILED; the end of $LOGS/$1.log:"; tail -n 35 "$LOGS/$1.log"; } >&2
  fi
}
run npm-ci
[ -z "$TREE" ] || CONDITIONS=$(conditions 2>&1 | git hash-object --stdin)
{ run words; run scripts; } & words=$!
run pages
run smoke
wait "$words"
run rust
run core
if [ -e "$LOGS/pages.log" ]; then export MAGNESIUM_HEADLESS_DIST="$PWD/app/dist"; else unset MAGNESIUM_HEADLESS_DIST; fi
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
  echo "$BASE" >"$STAMPS/$TREE"
  echo "gate: passed; stamped $STAMPS/$TREE"
else
  echo "gate: passed, with no stamp, because the worktree is not clean"
fi
