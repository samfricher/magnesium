#!/bin/sh
set -eu
BRANCH=${1:?usage: scripts/worktree-new.sh <branch> [base]}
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
latest_build() {
  latest="" found=""
  git worktree list --porcelain | sed -n 's/^worktree //p' | {
    while IFS= read -r tree; do
      built_at=$(ls -t "$tree/$1"/debug/.fingerprint/*/invoked.timestamp 2>/dev/null | head -n 1)
      if [ -n "$built_at" ] && { [ -z "$latest" ] || [ "$built_at" -nt "$latest" ]; } && lockf -ks -t 0 "$tree/$1/debug/.cargo-lock" true; then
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
    cp -cR "$source" "$DEST/$built" 2>/dev/null || { rm -rf "${DEST:?}/$built"; echo "worktree-new: $built was not copied, so the first build is a full one" >&2; }
  fi
done
git -C "$DEST" ls-files -z | (cd "$DEST" && xargs -0 touch -ch)
if [ -f "$DEST/app/package-lock.json" ]; then
  (cd "$DEST/app" && npm ci --cache "${MAGNESIUM_DEV_CACHE:-$HOME/Library/Caches/magnesium-dev}/npm" --prefer-offline --no-audit --no-fund >&2) || {
    rm -rf "$DEST/app/node_modules"
    echo "worktree-new: npm ci failed, so there is no app/node_modules yet" >&2
  }
fi
echo "$DEST"
