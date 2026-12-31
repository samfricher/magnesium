#!/bin/sh
set -eu
USAGE="usage: app/scripts/check.sh [--pages | --rust | --headless | --window]
       checks the study window: with no part named, everything but the real window
       --window opens the real window and takes the screen for about a minute"
PART=${1:-}
case "$PART" in
  ""|--pages|--rust|--headless|--window) ;;
  -h|--help) echo "$USAGE"; exit 0 ;;
  *) echo "$USAGE" >&2; exit 64 ;;
esac
[ "$(uname)" = Darwin ] && CRATES=--workspace || CRATES="--workspace --exclude magnesium-window"
wants() { [ -z "$PART" ] || [ "$PART" = "$1" ]; }
cd "$(dirname "$0")/.."
APP=$PWD
PROGRAM=""
program_built() { if [ -n "$PROGRAM" ]; then wait "$PROGRAM"; PROGRAM=""; fi; }
if [ "$PART" != --pages ] && [ -z "${MAGNESIUM_TEST_BINARY:-}" ]; then
  (cd .. && cargo build --locked --bin magnesium) & PROGRAM=$!
  export MAGNESIUM_TEST_BINARY="$APP/../target/debug/magnesium"
fi
[ -d node_modules ] || { [ "$PART" = --rust ] && [ -d dist ]; } || npm ci

if wants --pages; then
  npx tsc --noEmit & TYPES=$!
  npx vite build --logLevel warn & BUILD=$!
  node --test --test-reporter=spec scripts/test-*.mjs
  wait "$TYPES"
  wait "$BUILD"
  MAGNESIUM_HEADLESS_DIST="$APP/dist"
fi
if wants --rust; then
  [ -d dist ] || npx vite build --logLevel warn
  cargo fmt --all --check
  cargo clippy --locked $CRATES --all-targets -- -D warnings
  program_built
  if command -v cargo-nextest >/dev/null 2>&1; then
    cargo nextest run --locked $CRATES --status-level=fail
  else
    cargo test --locked $CRATES
  fi
fi
if wants --headless; then
  [ -n "${MAGNESIUM_HEADLESS_DIST:-}" ] || npx vite build --logLevel warn
  cargo build --locked --workspace --bin mg-headless
  program_built
  export MAGNESIUM_HEADLESS_HOST="$APP/target/debug/mg-headless" MAGNESIUM_HEADLESS_DIST="${MAGNESIUM_HEADLESS_DIST:-$APP/dist}"
  node scripts/pictures.mjs & PICTURES=$!
  FAILED=0
  node scripts/headless.mjs || FAILED=1
  wait "$PICTURES" || FAILED=1
  [ "$FAILED" = 0 ] || exit 1
fi
if [ "$PART" = --window ]; then
  npx tauri build --debug --no-bundle
  program_built
  MAGNESIUM_WINDOW="$APP/target/debug/magnesium-window" node scripts/window-check.mjs
fi
echo "check: ${PART:-everything but the real window} passed"
