#!/bin/sh
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
BRANCH=${1:?usage: scripts/worktree-new.sh <branch-name> [base-ref]}
BASE=${2:-origin/$(cat "$ROOT/scripts/working-branch")}
SLUG=$(printf '%s' "$BRANCH" | tr '/' '-' | tr -cd 'A-Za-z0-9._-')
DEST="$ROOT/.worktrees/$SLUG"

if [ -e "$DEST" ]; then
  echo "worktree-new: already exists: $DEST" >&2
  exit 1
fi

copy_cow() {
  if ! said=$(cp -cR "$1" "$2" 2>&1); then
    rm -rf "$2"
    echo "worktree-new: $1 was not copied, so the new worktree starts without it: $(printf '%s\n' "$said" | sed -n 1p)" >&2
  fi
}

seed_cow() {
  rel=$1
  if [ -d "$ROOT/$rel" ]; then
    copy_cow "$ROOT/$rel" "$DEST/$rel"
    return
  fi
  for candidate in "$ROOT"/.worktrees/*/"$rel"; do
    if [ -d "$candidate" ] && [ "$candidate" != "$DEST/$rel" ]; then
      copy_cow "$candidate" "$DEST/$rel"
      return
    fi
  done
}

git -C "$ROOT" worktree add -b "$BRANCH" "$DEST" "$BASE"
MAIN=$(git -C "$ROOT" worktree list --porcelain | sed -n '1s/^worktree //p')
for name in CLAUDE.md AGENTS.md; do
  if [ -f "$MAIN/$name" ] && [ ! -e "$DEST/$name" ]; then
    copy_cow "$MAIN/$name" "$DEST/$name"
  fi
done
if [ -f "$DEST/app/package-lock.json" ]; then
  (cd "$DEST/app" && npm ci --cache "${MAGNESIUM_DEV_CACHE:-$HOME/Library/Caches/magnesium-dev}/npm" --prefer-offline --no-audit --no-fund >&2) || {
    rm -rf "$DEST/app/node_modules"
    echo "worktree-new: npm ci failed, so the new worktree starts without app/node_modules" >&2
  }
fi
seed_cow target
seed_cow app/target
WORKING=origin/$(cat "$ROOT/scripts/working-branch" 2>/dev/null || true)
POINTER=$(git -C "$ROOT" symbolic-ref -q --short refs/remotes/origin/HEAD || true)
if [ -n "$POINTER" ] && [ "$WORKING" != origin/ ] && [ "$POINTER" != "$WORKING" ]; then
  echo "worktree-new: worktrees that Claude Code makes itself start from $POINTER, not $WORKING; to change that: git remote set-head origin ${WORKING#origin/}" >&2
fi
git -C "$DEST" ls-files -z | (cd "$DEST" && xargs -0 touch -ch)
echo "$DEST"
