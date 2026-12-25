#!/bin/sh
set -eu
USAGE="usage: app/scripts/prove.sh --all [--again]
       every check of the repository that has not passed on these files, or with --again every one, and then the real window, which takes the screen (scripts/install-gate.sh runs it)"
[ "${1:-}" = --all ] || { echo "$USAGE" >&2; exit 64; }
cd "$(dirname "$0")/../.."
unset MAGNESIUM_TEST_BINARY
sh scripts/gate.sh "$@"
sh app/scripts/check.sh --window
