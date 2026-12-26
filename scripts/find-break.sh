#!/bin/sh
set -eu
[ $# -ge 3 ] && [ "$2" = "--" ] || { echo "usage: scripts/find-break.sh <good commit> -- <command...>
       names the first commit since then on this branch where the command fails, in a scratch worktree" >&2; exit 64; }
cd "$(dirname "$0")/.."
ROOT=$PWD
GOOD=$(git rev-parse --verify "$1^{commit}")
BAD=$(git rev-parse HEAD)
shift 2

TREE=$(mktemp -d "${TMPDIR:-/tmp}/mg-find-break.XXXXXX")/tree
trap 'git -C "$ROOT" worktree remove --force "$TREE"; rm -rf "${TREE%/tree}"' EXIT
trap 'exit 130' INT TERM
git worktree add --quiet --detach "$TREE" "$BAD"
for kept in target app/target app/node_modules; do
  if [ -d "$kept" ]; then cp -cR "$kept" "$TREE/$kept"; fi
done
CHECK=${TREE%/tree}/check
cat >"$CHECK" <<'SH'
root=$1
shift
since=$(date '+%Y-%m-%d %H:%M:%S')
"$@" && exit 0
code=$?
if [ "$code" = 75 ] || sh "$root/scripts/slept-since.sh" "$since" >/dev/null; then
  echo "find-break: this check gave no verdict, most likely because the Mac slept; run find-break again with the lid open" >&2
  exit 255
fi
exit "$code"
SH
fails() {
  code=0
  sh "$CHECK" "$ROOT" "$@" || code=$?
  [ "$code" != 255 ] || exit 75
  [ "$code" != 0 ]
}
cd "$TREE"
if ! fails "$@"; then
  echo "find-break: the command passes at HEAD, so there is no break to find" >&2
  exit 1
fi
git checkout --quiet "$GOOD"
if fails "$@"; then
  echo "find-break: the command already fails at $GOOD; give an older good commit" >&2
  exit 1
fi
git bisect start --first-parent "$BAD" "$GOOD"
git bisect run sh "$CHECK" "$ROOT" "$@"
