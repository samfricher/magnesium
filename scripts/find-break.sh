#!/bin/sh
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
USAGE="usage: scripts/find-break.sh <good commit> -- <command...>"
[ $# -ge 3 ] && [ "$2" = "--" ] || { echo "$USAGE" >&2; exit 64; }
GOOD_ARG=$1
shift 2

cd "$ROOT"
GOOD=$(git rev-parse --verify -q "$GOOD_ARG^{commit}") || { echo "find-break: no commit named $GOOD_ARG (try: git fetch origin)" >&2; exit 1; }
BAD=$(git rev-parse HEAD)
if [ "$GOOD" = "$BAD" ]; then
  echo "find-break: $GOOD_ARG is HEAD itself; give a good commit older than HEAD" >&2
  exit 1
fi
git merge-base --is-ancestor "$GOOD" "$BAD" || { echo "find-break: $GOOD is not an ancestor of HEAD $BAD; give a commit on this branch's history" >&2; exit 1; }

TMP=$(mktemp -d "${TMPDIR:-/tmp}/mg-find-break.XXXXXX")
TREE="$TMP/tree"
LOG="$TMP/command.log"
cleanup() {
  if [ -d "$TREE" ]; then
    git -C "$ROOT" worktree remove --force "$TREE" >/dev/null 2>&1 || true
  fi
  rm -rf "$TMP"
  git -C "$ROOT" worktree prune >/dev/null 2>&1 || true
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

git worktree add -q --detach "$TREE" "$GOOD"
for rel in target app/target app/node_modules; do
  if [ -d "$ROOT/$rel" ]; then
    mkdir -p "$(dirname "$TREE/$rel")"
    cp -cR "$ROOT/$rel" "$TREE/$rel" 2>/dev/null || { rm -rf "$TREE/$rel"; echo "find-break: $rel was not copied, so each step starts without it"; }
  fi
done

show_log() {
  echo "---- the end of the command's output ----"
  tail -30 "$LOG"
}

COUNT=$(git rev-list --first-parent --count "$GOOD..$BAD")
echo "find-break: $COUNT commit(s) on the first-parent line from $GOOD to $BAD"
echo "find-break: checking that the command passes at the good commit $GOOD"
code=0
(git -C "$TREE" checkout -q --detach "$GOOD" && cd "$TREE" && "$@") >"$LOG" 2>&1 || code=$?
if [ "$code" != 0 ]; then
  show_log
  echo "find-break: the command already fails at the good commit $GOOD (exit $code), so it cannot be what broke it; give an older good commit" >&2
  exit 1
fi
echo "find-break: checking that the command fails at HEAD $BAD"
code=0
(git -C "$TREE" checkout -q --detach "$BAD" && cd "$TREE" && "$@") >"$LOG" 2>&1 || code=$?
if [ "$code" = 0 ]; then
  echo "find-break: the command passes at HEAD $BAD, so there is no break to find; check that it is the command that failed" >&2
  exit 1
fi
if [ "$code" = 125 ]; then
  show_log
  echo "find-break: the command exits 125 (skip) at HEAD $BAD, so HEAD cannot be tested; fix the command first" >&2
  exit 1
fi

: >"$LOG"
STEP='printf "  testing %s ... " "$(git log -1 --format="%h %s")" >&3; c=0; "$@" >>"$0" 2>&1 || c=$?; case $c in 0) echo good >&3 ;; 125) echo skipped >&3 ;; *) echo "bad (exit $c)" >&3 ;; esac; exit $c'
exec 3>&1
(
  cd "$TREE"
  git bisect start --first-parent "$BAD" "$GOOD" >/dev/null
  git bisect run sh -c "$STEP" "$LOG" "$@"
) >"$TMP/bisect.out" 2>&1 || true
grep -E '^There are only' "$TMP/bisect.out" || true

FIRST=$(git -C "$TREE" rev-parse --verify -q refs/bisect/bad) || FIRST=
LEFT=0
if [ -n "$FIRST" ]; then
  LEFT=$(git -C "$TREE" for-each-ref --format='^%(objectname)' 'refs/bisect/good-*' | git -C "$TREE" rev-list --first-parent --count --stdin "$FIRST")
fi
if [ -z "$FIRST" ] || [ "$LEFT" != 1 ]; then
  echo
  tail -20 "$TMP/bisect.out"
  show_log
  echo "find-break: the search did not name one first bad commit; if only skipped commits are left, the break is among those listed above" >&2
  exit 1
fi
SUBJECT=$(git log -1 --format=%s "$FIRST")
PR=$(printf '%s\n' "$SUBJECT" | sed -n 's/.*(#\([0-9][0-9]*\))$/\1/p')
echo
echo "find-break: the first bad commit is $FIRST"
echo "  $SUBJECT"
if [ -n "$PR" ]; then
  echo "  pull request #$PR"
fi
