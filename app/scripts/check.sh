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

if [ "$PART" != "--rust" ]; then
  [ -d node_modules ] || npm ci
  npm run build
  node scripts/test-task-line.mjs
  node scripts/test-setup.mjs
  node scripts/test-next.mjs
  node scripts/test-record-sign.mjs
  node scripts/test-paper-time.mjs
  node scripts/test-prefs.mjs
  node scripts/test-formats.mjs
  node scripts/test-visual.mjs
  node scripts/test-visual-engine.mjs
  node scripts/test-visual-store.mjs
  node scripts/test-earlier.mjs
  node scripts/test-work-lines.mjs
  node scripts/test-not-tried.mjs
  node scripts/test-noticed.mjs
  node scripts/test-step-head.mjs
  node scripts/test-words-batch.mjs
  node scripts/test-reveal.mjs
  node scripts/test-quote.mjs
  node scripts/test-dispute.mjs
  node scripts/test-docs.mjs
  node scripts/test-reading.mjs
  node scripts/test-answer.mjs
  node scripts/test-open-task.mjs
  node scripts/test-held-answer.mjs
  node scripts/test-draft.mjs
  node scripts/test-blocks.mjs
  node scripts/test-cite.mjs
  node scripts/test-prove.mjs
  node scripts/test-maths.mjs
  node scripts/test-pages.mjs
fi
if [ "$PART" != "--pages" ]; then
  [ -d dist ] || npm run build
  cargo fmt --all --check
  cargo clippy --locked --workspace --all-targets -- -D warnings
  cargo test --locked -p mg-core
  cargo test --locked -p magnesium-window
  cargo test --locked -p mg-headless
fi

if [ "$PART" = "--window" ]; then
  scripts/selftest.sh
fi
case "$PART" in
  --pages) echo "the pages' checks passed" ;;
  --rust) echo "the window's Rust checks passed" ;;
  *) echo "the window's checks passed" ;;
esac
