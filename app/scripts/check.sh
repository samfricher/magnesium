#!/bin/sh
set -eu
cd "$(dirname "$0")/.."

PART=${1:-}
if [ "$PART" = "--headless" ]; then
  [ -d node_modules ] || npm ci
  node scripts/headless.mjs all --copies "${2:-2}"
  echo "the window's headless checks passed"
  exit 0
fi
case "$PART" in
  ""|--window|--pages|--rust) ;;
  *) echo "check.sh: unknown argument $PART" >&2; exit 64 ;;
esac
unset MAGNESIUM_TEST_CLOCK

if [ "$PART" != "--rust" ]; then
  [ -d node_modules ] || npm ci
  LOGDIR=$(mktemp -d "${TMPDIR:-/tmp}/mg-pages-check.XXXXXX")
  trap 'rm -rf "$LOGDIR"' EXIT
  npx tsc --noEmit >"$LOGDIR/tsc.log" 2>&1 &
  P_TSC=$!
  npx vite build >"$LOGDIR/vite.log" 2>&1 &
  P_VITE=$!
  node scripts/run-tests.mjs >"$LOGDIR/tests.log" 2>&1 &
  P_TESTS=$!
  FAIL=0
  wait "$P_TSC" || { cat "$LOGDIR/tsc.log" >&2; FAIL=1; }
  wait "$P_VITE" || { cat "$LOGDIR/vite.log" >&2; FAIL=1; }
  wait "$P_TESTS" || { cat "$LOGDIR/tests.log" >&2; FAIL=1; }
  if [ "$FAIL" != 0 ]; then exit 1; fi
  cat "$LOGDIR/tests.log"
fi
if [ "$PART" != "--pages" ]; then
  [ -d dist ] || npm run build
  cargo fmt --all --check
  cargo clippy --locked --workspace --all-targets -- -D warnings
  RUNTIME=$(sh scripts/window-build.sh --debug-runtime)
  if command -v cargo-nextest >/dev/null 2>&1; then
    MAGNESIUM_TEST_BINARY="$RUNTIME" cargo nextest run --locked -p mg-core -p magnesium-window -p mg-headless --status-level=fail
  else
    MAGNESIUM_TEST_BINARY="$RUNTIME" cargo test --locked -p mg-core
    MAGNESIUM_TEST_BINARY="$RUNTIME" cargo test --locked -p magnesium-window
    MAGNESIUM_TEST_BINARY="$RUNTIME" cargo test --locked -p mg-headless
  fi
fi

if [ "$PART" = "--window" ]; then
  scripts/selftest.sh
fi
case "$PART" in
  --pages) echo "the pages' checks passed" ;;
  --rust) echo "the window's Rust checks passed" ;;
  *) echo "the window's checks passed" ;;
esac
