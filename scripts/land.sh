#!/bin/sh
set -eu
USAGE="usage: scripts/land.sh [--dry-run] [--body-dir <dir>] <pull request number>...
       works out the files the pull requests merge to, runs the gate on those exact files in a scratch worktree unless it already passed on them, and squashes each one in;
       then cancels their unfinished hosted runs and removes their worktrees, unless something in one could be lost or is in use
       --dry-run   stop after the gate; its stamp stays, so landing the same files later skips the gate
       --body-dir  take each squash message from <dir>/<number>.txt instead of the pull request's first section
       exits 75 when the Mac slept through a failing gate: run the same command again with the lid open"
die() { echo "land: $*" >&2; exit 1; }
say() { echo "land: $*"; }
pr() { gh pr view "$1" --json "$2" --jq "$(printf ".%s" "$2" | sed 's/,/, ./g')"; }
tree() { git rev-parse "$1^{tree}"; }

DRY_RUN=""
BODIES=""
PRS=""
while [ $# -gt 0 ]; do
  case "$1" in
    --dry-run) DRY_RUN=1 ;;
    --body-dir) shift; BODIES=$(cd "${1:?--body-dir needs a folder}" && pwd) ;;
    -h|--help) echo "$USAGE"; exit 0 ;;
    *[!0-9]*|"") echo "$USAGE" >&2; exit 64 ;;
    *) PRS="$PRS $1" ;;
  esac
  shift
done
[ -n "$PRS" ] || { echo "$USAGE" >&2; exit 64; }

HERE=$(cd "$(dirname "$0")" && pwd)
STARTED=$(pwd -P)
cd "$HERE/.."
TARGET=$(cat scripts/working-branch)
COMMON=$(git rev-parse --path-format=absolute --git-common-dir)
WORK="$COMMON/magnesium-landing"
mkdir "$WORK" 2>/dev/null || die "another land is under way; if it was killed, remove $WORK"
trap 'rm -rf "$WORK"' EXIT
trap 'exit 130' INT TERM

git fetch --quiet origin
BASE=$(git rev-parse "origin/$TARGET")
for n in $PRS; do
  pr "$n" state,baseRefName,isCrossRepository,headRefOid,headRefName >"$WORK/$n.pr" || die "GitHub did not describe #$n"
  { read -r state; read -r onto; read -r forked; read -r head; read -r ref; } <"$WORK/$n.pr"
  [ "$state" = OPEN ] || die "#$n is not open"
  [ "$onto" = "$TARGET" ] || die "#$n is not based on $TARGET, so retarget it first"
  [ "$forked" = false ] || die "#$n comes from a fork, whose branch cannot be pushed to"
  [ -z "$BODIES" ] || [ -f "$BODIES/$n.txt" ] || die "there is no $BODIES/$n.txt"
  echo "$head" >"$WORK/$n.head"
  echo "$ref" >"$WORK/$n.ref"
  git cat-file -e "$head^{commit}" || die "the head of #$n is not on origin"
done

merged=$BASE
for n in $PRS; do
  head=$(cat "$WORK/$n.head")
  code=0
  git merge-tree --write-tree --name-only --no-messages "$merged" "$head" >"$WORK/merged" || code=$?
  [ "$code" -le 1 ] || die "git could not merge #$n"
  if [ "$code" = 1 ]; then
    sed 1d "$WORK/merged" >&2
    die "#$n conflicts with $TARGET or with a pull request named before it, in the files above; merge that into its branch, push, and land it again"
  fi
  cp "$WORK/merged" "$WORK/$n.tree"
  merged=$(git commit-tree "$(cat "$WORK/$n.tree")" -p "$merged" -p "$head" -m "land: merge #$n")
done

TESTED=$(cat "$WORK/$n.tree")
STAMP="$COMMON/magnesium-gate/$TESTED"
stamped() { [ -f "$STAMP" ] && [ "$(cat "$STAMP")" = "$BASE" ]; }
if stamped; then
  say "the gate already passed on these exact files"
else
  BRANCH="land/$(date +%Y%m%d-%H%M%S)-$$"
  SCRATCH=$(sh scripts/worktree-new.sh "$BRANCH" "$merged" | tail -n 1)
  [ -d "$SCRATCH" ] || die "the scratch worktree could not be made"
  code=0
  (cd "$SCRATCH" && sh "$HERE/gate.sh" "$BASE") || code=$?
  if [ "$code" != 0 ] || ! stamped; then
    echo "land: nothing was pushed or merged; the merged files are in $SCRATCH, and to remove them: git worktree remove --force $SCRATCH" >&2
    [ "$code" = 75 ] && exit 75
    die "the gate did not pass on tree $TESTED"
  fi
  git worktree remove --force "$SCRATCH"
  git branch --quiet -D "$BRANCH"
fi
if [ -n "$DRY_RUN" ]; then
  say "dry run: nothing was pushed or merged"
  exit 0
fi

git fetch --quiet origin
[ "$(git rev-parse "origin/$TARGET")" = "$BASE" ] || die "$TARGET moved since the gate; land again so the gate sees what will land"
for n in $PRS; do
  [ "$(pr "$n" headRefOid)" = "$(cat "$WORK/$n.head")" ] || die "the head of #$n moved since the gate; land again so the gate sees it"
done

message() {
  if [ -n "$BODIES" ]; then cat "$BODIES/$1.txt"; else pr "$1" body | awk '/^```/ { code = !code } !code && /^#+ / { if (++h == 2) exit } { print }'; fi
}
ready() { [ "$(pr "$1" headRefOid,mergeable)" = "$(printf '%s\n' "$2" MERGEABLE)" ]; }

now=$BASE
for n in $PRS; do
  tip=$(cat "$WORK/$n.head")
  want=$(cat "$WORK/$n.tree")
  if [ "$(git merge-tree --write-tree --no-messages "$now" "$tip" 2>/dev/null | head -n 1)" != "$want" ]; then
    ref=$(cat "$WORK/$n.ref")
    tip=$(git commit-tree "$want" -p "$tip" -p "$now" -m "merge: $TARGET into $ref, as tested by land.sh")
    git push --quiet origin "$tip:refs/heads/$ref"
    say "pushed $tip to $ref, so that #$n squashes to the tested files"
  fi
  tries=0
  until ready "$n" "$tip"; do
    tries=$((tries + 1))
    [ "$tries" -lt 30 ] || die "GitHub does not call #$n mergeable at $tip; look at it, then land it again"
    sleep 3
  done
  message "$n" >"$WORK/message"
  echo "$tip" >"$WORK/$n.tip"
  gh pr merge "$n" --squash --subject "$(pr "$n" title) (#$n)" --body-file "$WORK/message" --match-head-commit "$tip"
  git fetch --quiet origin
  now=$(git rev-parse "origin/$TARGET")
  [ "$(tree "$now")" = "$want" ] || die "STOP: after #$n, $TARGET is $now, whose files are not the tested ones ($want); nothing more will land"
  say "#$n landed: $TARGET is $now, with the files as tested"
done

unlanded_files() {
  printf '%s\n' "$2" | while IFS= read -r line; do
    name=${line#???}
    case "$line" in
      ""|"!! target/"|"!! app/target/"|"!! app/node_modules/"|"!! app/dist/"|"!! app/src-tauri/gen/"|"!! "*__pycache__/|"!! "*.DS_Store) ;;
      "!! .impeccable/"|"!! app/.impeccable/") find "$1/$name" -type f ! -name hook.cache.json ;;
      "!! "*) cmp -s "$1/$name" "$MAIN/$name" || cmp -s "$1/$name" "$3/$name" || echo "$name" ;;
      *) echo "$name" ;;
    esac
  done | head -n 1
}
verdict() {
  real=$(cd "$1" && pwd -P) || { echo "it could not be opened"; return; }
  [ "$1" != "$MAIN" ] || { echo "it is the main checkout"; return; }
  for used in "$STARTED" "$(pwd -P)"; do
    case "$used/" in "$real"/*) echo "this land was started from it"; return ;; esac
  done
  git merge-base --is-ancestor "$(git -C "$1" rev-parse HEAD)" "$2" || { echo "it has commits that did not land"; return; }
  files=$(git -C "$1" status --porcelain --ignored --untracked-files=normal) && own=$(git -C "$1" rev-parse --absolute-git-dir) || { echo "git could not read it"; return; }
  left=$(unlanded_files "$1" "$files" "$own") || { echo "its files could not be checked"; return; }
  [ -z "$left" ] || { echo "$left did not land"; return; }
  open=$(lsof -nPw -u "$(id -u)" -Fn 2>/dev/null) || true
  [ -n "$open" ] || { echo "lsof could not tell whether it is in use"; return; }
  if printf '%s\n' "$open" | sed 's|$|/|' | grep -F "n$real/" >/dev/null; then echo "a process is working in it"; return; fi
  echo safe
}
clean_up() {
  ref=$(cat "$WORK/$1.ref")
  tip=$(cat "$WORK/$1.tip")
  ids=$(gh run list --branch "$ref" --commit "$tip" --event pull_request --json databaseId,status --jq '.[] | select(.status != "completed") | .databaseId') || say "the hosted runs of #$1 could not be read, so none was cancelled"
  for id in $ids; do
    if gh run cancel "$id" >/dev/null 2>&1; then say "cancelled hosted run $id of #$1"; else say "hosted run $id of #$1 was not cancelled"; fi
  done
  at=$(git worktree list --porcelain | awk -v branch="branch refs/heads/$ref" '/^worktree /{ at = substr($0, 10) } $0 == branch { print at; exit }')
  [ -n "$at" ] || return 0
  why=$(verdict "$at" "$tip")
  if [ "$why" = safe ]; then
    if why=$(git worktree remove "$at" 2>&1); then say "removed $at"; return; fi
    why=$(printf '%s\n' "$why" | head -n 1)
  fi
  say "kept $at: $why"
}
MAIN=$(git worktree list --porcelain | sed -n '1s/^worktree //p')
for n in $PRS; do
  (clean_up "$n") || say "the clean-up after #$n stopped early; #$n landed all the same"
done
