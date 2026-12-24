#!/bin/sh
set -eu
USAGE="usage: app/scripts/prove.sh --all
       every check of the repository, and then the real window, which takes the screen (scripts/install-gate.sh runs it)"
[ "${1:-}" = --all ] || { echo "$USAGE" >&2; exit 64; }
cd "$(dirname "$0")/../.."
python3 ci/check.py python docs core
for part in --pages --rust --headless --window; do sh app/scripts/check.sh "$part"; done
