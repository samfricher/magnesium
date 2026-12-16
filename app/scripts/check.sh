#!/bin/sh
set -eu
cd "$(dirname "$0")/.."

PART=${1:-}
case "$PART" in
  ""|--window|--pages|--rust) ;;
  *) echo "check.sh: unknown argument $PART" >&2; exit 64 ;;
esac

if [ "$PART" != "--rust" ]; then
  [ -d node_modules ] || npm ci
  LOGDIR=$(mktemp -d "${TMPDIR:-/tmp}/mg-pages-check.XXXXXX")
  trap 'rm -rf "$LOGDIR"' EXIT
  npx tsc --noEmit >"$LOGDIR/tsc.log" 2>&1 &
  P_TSC=$!
  npx vite build >"$LOGDIR/vite.log" 2>&1 &
  P_VITE=$!
  node scripts/run-tests.mjs \
    scripts/test-task-line.mjs \
    scripts/test-setup.mjs \
    scripts/test-next.mjs \
    scripts/test-record-sign.mjs \
    scripts/test-paper-time.mjs \
    scripts/test-prefs.mjs \
    scripts/test-formats.mjs \
    scripts/test-visual.mjs \
    scripts/test-visual-engine.mjs \
    scripts/test-visual-store.mjs \
    scripts/test-earlier.mjs \
    scripts/test-work-lines.mjs \
    scripts/test-not-tried.mjs \
    scripts/test-noticed.mjs \
    scripts/test-step-head.mjs \
    scripts/test-words-batch.mjs \
    scripts/test-reveal.mjs \
    scripts/test-quote.mjs \
    scripts/test-dispute.mjs \
    scripts/test-docs.mjs \
    scripts/test-reading.mjs \
    scripts/test-answer.mjs \
    scripts/test-open-task.mjs \
    scripts/test-held-answer.mjs \
    scripts/test-draft.mjs \
    scripts/test-blocks.mjs \
    scripts/test-cite.mjs \
    scripts/test-prove.mjs \
    scripts/test-maths.mjs \
    scripts/test-pages.mjs >"$LOGDIR/tests.log" 2>&1 &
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
  if command -v cargo-nextest >/dev/null 2>&1; then
    cargo nextest run --locked -p mg-core -p magnesium-window --status-level=fail
  else
    cargo test --locked -p mg-core
    cargo test --locked -p magnesium-window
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
