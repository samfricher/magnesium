#!/bin/sh
set -eu
USAGE="usage: scripts/worktree-new.sh <branch> [base]
       makes a worktree for a new branch in .worktrees, ready to build, and prints its folder"
case "${1:-}" in
  -h|--help) echo "$USAGE"; exit 0 ;;
  ""|-*) echo "$USAGE" >&2; exit 64 ;;
esac
BRANCH=$1
cd "$(dirname "$0")/.."
BASE=${2:-origin/$(cat scripts/working-branch)}
DEST=$PWD/.worktrees/$(printf '%s' "$BRANCH" | tr '/' '-')
MAIN=$(git worktree list --porcelain | sed -n '1s/^worktree //p')
git worktree add -b "$BRANCH" "$DEST" "$BASE" >&2

for name in CLAUDE.md AGENTS.md; do
  if [ -f "$MAIN/$name" ]; then
    cp "$MAIN/$name" "$DEST/$name"
    cp "$MAIN/$name" "$(git -C "$DEST" rev-parse --absolute-git-dir)/$name"
  fi
done
clone() {
  python3 -c 'import ctypes, os, sys; sys.exit(ctypes.CDLL(None).clonefile(os.fsencode(sys.argv[1]), os.fsencode(sys.argv[2]), 0) != 0)' "$1" "$2" 2>/dev/null && return
  rm -rf "$2"
  cp -cR "$1" "$2" 2>/dev/null && return
  rm -rf "$2"
  return 1
}
latest_build() {
  latest="" found=""
  git worktree list --porcelain | sed -n 's/^worktree //p' | {
    while IFS= read -r tree; do
      built_at=$tree/$1/debug/deps
      if [ -d "$built_at" ] && { [ -z "$latest" ] || [ "$built_at" -nt "$latest" ]; } && lockf -ks -t 0 "$tree/$1/debug/.cargo-lock" true; then
        latest=$built_at
        found=$tree/$1
      fi
    done
    echo "$found"
  }
}
for built in target app/target; do
  source=$(latest_build "$built")
  if [ -n "$source" ] && [ -d "$(dirname "$DEST/$built")" ]; then
    clone "$source" "$DEST/$built" || echo "worktree-new: $built was not copied, so the first build is a full one" >&2
  fi
done
git -C "$DEST" ls-files -z | (cd "$DEST" && xargs -0 touch -ch)
if [ -f "$DEST/app/package-lock.json" ]; then
  CACHE=${MAGNESIUM_DEV_CACHE:-$HOME/Library/Caches/magnesium-dev}
  NPM=$(dirname "$(realpath "$(command -v npm)" 2>/dev/null)")/../package.json
  KEPT=$CACHE/node_modules-$({ node -v; cat "$NPM" 2>/dev/null || npm -v; uname -m; cat "$DEST/app/package.json" "$DEST/app/package-lock.json"; } | git hash-object --stdin)
  if [ ! -d "$KEPT" ] || ! clone "$KEPT" "$DEST/app/node_modules"; then
    if (cd "$DEST/app" && npm ci --cache "$CACHE/npm" --prefer-offline --no-audit --no-fund >&2); then
      find "$CACHE" -maxdepth 1 -name 'node_modules-*' -mtime +7 -exec rm -rf {} +
      clone "$DEST/app/node_modules" "$KEPT.$$" && python3 -c 'import os, sys; os.rename(sys.argv[1], sys.argv[2])' "$KEPT.$$" "$KEPT" 2>/dev/null || rm -rf "$KEPT.$$"
    else
      rm -rf "$DEST/app/node_modules"
      echo "worktree-new: npm ci failed, so there is no app/node_modules yet" >&2
    fi
  fi
fi
echo "$DEST"
