#!/bin/sh
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
BRANCH=${1:?usage: scripts/worktree-new.sh <branch-name> [base-ref]}
BASE=${2:-origin/rebuild}
SLUG=$(printf '%s' "$BRANCH" | tr '/' '-' | tr -cd 'A-Za-z0-9._-')
DEST="$ROOT/.worktrees/$SLUG"

if [ -e "$DEST" ]; then
  echo "worktree-new: already exists: $DEST" >&2
  exit 1
fi

seed_cow() {
  rel=$1
  if [ -d "$ROOT/$rel" ]; then
    cp -cR "$ROOT/$rel" "$DEST/$rel" 2>/dev/null || true
    return
  fi
  for candidate in "$ROOT"/.worktrees/*/"$rel"; do
    if [ -d "$candidate" ] && [ "$candidate" != "$DEST/$rel" ]; then
      cp -cR "$candidate" "$DEST/$rel" 2>/dev/null || true
      return
    fi
  done
}

git -C "$ROOT" worktree add -b "$BRANCH" "$DEST" "$BASE"
seed_cow app/node_modules
seed_cow target
seed_cow app/target
echo "$DEST"
