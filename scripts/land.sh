#!/bin/sh
set -eu
USAGE="usage: scripts/land.sh [--dry-run] [--body-dir <dir>] <pr number>...
       scripts/land.sh --continue
       exits 75 when the Mac slept through a failing gate; the land is kept, so scripts/land.sh --continue gates again"
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/.." && pwd)
cd "$ROOT"
COMMON=$(cd "$(git rev-parse --git-common-dir)" && pwd)
STATE_DIR="$COMMON/magnesium-land"
STATE="$STATE_DIR/state"
TARGET=$(cat "$HERE/working-branch")

die() { echo "land: $*" >&2; exit 1; }
say() { echo "land: $*"; }
getv() { eval "printf '%s' \"\${$1:-}\""; }
setv() { eval "$1=\$2"; }
quote() { printf "'%s'" "$(printf '%s' "$1" | sed "s/'/'\\\\''/g")"; }
pf() { gh pr view "$1" --json "$2" --jq ".$2"; }
tree() { git rev-parse "$1^{tree}"; }

save() {
  mkdir -p "$STATE_DIR"
  {
    for name in PHASE SCRATCH BRANCH BASE PRS DRY_RUN BODY_DIR; do
      printf '%s=%s\n' "$name" "$(quote "$(getv "$name")")"
    done
    for n in $PRS; do
      for key in REF HEAD MERGED PUSHED LANDED; do
        printf '%s=%s\n' "${key}_$n" "$(quote "$(getv "${key}_$n")")"
      done
    done
  } >"$STATE.tmp"
  mv "$STATE.tmp" "$STATE"
}

give_up_hint() {
  echo "land: to give up on this land instead: git worktree remove --force '$SCRATCH' && rm -rf '$STATE_DIR'" >&2
}

CONTINUE=0
DRY_RUN=0
BODY_DIR=""
PRS=""
while [ $# -gt 0 ]; do
  case "$1" in
    --continue) CONTINUE=1 ;;
    --dry-run) DRY_RUN=1 ;;
    --body-dir)
      [ $# -ge 2 ] || die "--body-dir needs a folder"
      BODY_DIR=$(cd "$2" 2>/dev/null && pwd) || die "no folder named $2"
      shift ;;
    -h|--help) echo "$USAGE"; exit 0 ;;
    *[!0-9]*|"") echo "$USAGE" >&2; exit 64 ;;
    *)
      case " $PRS " in *" $1 "*) die "#$1 is named twice" ;; esac
      PRS="${PRS:+$PRS }$1" ;;
  esac
  shift
done

if [ "$CONTINUE" = 1 ]; then
  [ -z "$PRS" ] && [ "$DRY_RUN" = 0 ] && [ -z "$BODY_DIR" ] || die "--continue takes no other arguments; it reuses the ones the land started with"
  [ -f "$STATE" ] || die "no land is in progress, so there is nothing to continue; start one with scripts/land.sh <pr number>..."
  . "$STATE"
  [ -d "$SCRATCH" ] || die "the scratch worktree $SCRATCH is gone; remove $STATE_DIR and start the land again"
else
  [ -n "$PRS" ] || { echo "$USAGE" >&2; exit 64; }
  [ ! -f "$STATE" ] || die "a land is already in progress (see $STATE); finish it with scripts/land.sh --continue, or give it up by removing that worktree and $STATE_DIR"
  if [ -n "$BODY_DIR" ]; then
    for n in $PRS; do [ -f "$BODY_DIR/$n.txt" ] || die "no body for #$n: write $BODY_DIR/$n.txt or leave out --body-dir"; done
  fi
  git fetch --quiet origin
  BASE=$(git rev-parse "origin/$TARGET")
  for n in $PRS; do
    [ "$(pf "$n" state)" = OPEN ] || die "#$n is not open"
    base=$(pf "$n" baseRefName)
    [ "$base" = "$TARGET" ] || die "#$n is based on $base; land.sh only merges into $TARGET, so retarget it first"
    [ "$(pf "$n" isCrossRepository)" = false ] || die "#$n comes from a fork; land.sh can only push to branches of this repository"
    ref=$(pf "$n" headRefName)
    head=$(pf "$n" headRefOid)
    git fetch --quiet origin "refs/heads/$ref"
    git cat-file -e "$head^{commit}" 2>/dev/null || die "#$n's head $head is not on origin/$ref; push it, then run land again"
    setv "REF_$n" "$ref"
    setv "HEAD_$n" "$head"
  done
  BRANCH="land/$(date +%Y%m%d-%H%M%S)-$(printf '%s' "$PRS" | tr ' ' '-')"
  MADE=$(sh "$HERE/worktree-new.sh" "$BRANCH" "$BASE") || die "the scratch worktree could not be made; see the lines above"
  SCRATCH=$(printf '%s\n' "$MADE" | tail -n 1)
  PHASE=merge
  save
  say "scratch worktree $SCRATCH on $TARGET at $BASE"
fi

merge_phase() {
  prev=$BASE
  for n in $PRS; do
    merged=$(getv "MERGED_$n")
    if [ -n "$merged" ]; then prev=$merged; continue; fi
    head=$(getv "HEAD_$n")
    if git -C "$SCRATCH" rev-parse -q --verify MERGE_HEAD >/dev/null; then
      [ "$(git -C "$SCRATCH" rev-parse MERGE_HEAD)" = "$head" ] || die "$SCRATCH is in the middle of a merge that is not #$n's; conclude or abort it, then run land --continue"
      echo "land: the merge of #$n in $SCRATCH is not concluded; these files are still unmerged:" >&2
      git -C "$SCRATCH" diff --name-only --diff-filter=U >&2
      die "resolve them, git add them and git commit in $SCRATCH, then run scripts/land.sh --continue"
    fi
    now=$(git -C "$SCRATCH" rev-parse HEAD)
    if [ "$now" != "$prev" ]; then
      [ "$(git -C "$SCRATCH" rev-parse -q --verify "HEAD^2" || true)" = "$head" ] && [ "$(git -C "$SCRATCH" rev-parse HEAD^1)" = "$prev" ] ||
        die "$SCRATCH's HEAD $now is neither $prev nor a merge of #$n's head onto it; reset it to $prev and run land --continue"
    elif ! git -C "$SCRATCH" merge --quiet --no-ff --no-edit -m "land: merge #$n ($(getv "REF_$n"))" "$head"; then
      save
      if git -C "$SCRATCH" rev-parse -q --verify MERGE_HEAD >/dev/null; then
        echo "land: #$n conflicts with what is merged before it; the conflicted files are:" >&2
        git -C "$SCRATCH" diff --name-only --diff-filter=U >&2
        echo "land: resolve them in $SCRATCH, git add them and git commit, then run scripts/land.sh --continue" >&2
        give_up_hint
        exit 1
      fi
      die "git merge of #$n failed in $SCRATCH without a conflict; see the lines above, fix it, then run land --continue"
    fi
    prev=$(git -C "$SCRATCH" rev-parse HEAD)
    setv "MERGED_$n" "$prev"
    save
    say "merged #$n in the scratch worktree"
  done
  [ -z "$(git -C "$SCRATCH" status --porcelain)" ] || die "$SCRATCH has uncommitted changes; commit or remove them, then run land --continue"
  PHASE=gate
  save
}

stamp_field() { sed -n "s/^$2 //p" "$1"; }

gate_phase() {
  gated=$(git -C "$SCRATCH" rev-parse 'HEAD^{tree}')
  stamp="$COMMON/magnesium-gate/$gated"
  if [ -f "$stamp" ] && [ "$(stamp_field "$stamp" base)" = "$BASE" ]; then
    say "the gate already passed on tree $gated at $BASE, so it is not run again"
  else
    say "gate on tree $gated against $BASE"
    code=0
    if [ -n "${MAGNESIUM_LAND_GATE:-}" ]; then
      (cd "$SCRATCH" && sh -c "$MAGNESIUM_LAND_GATE \"\$1\"" land-gate "$BASE") || code=$?
    else
      (cd "$SCRATCH" && sh "$HERE/gate.sh" "$BASE") || code=$?
    fi
    [ "$code" != 75 ] || gate_slept
    [ "$code" = 0 ] || gate_failed
  fi
  [ -f "$stamp" ] || die "the gate left no stamp for tree $gated; it stamps only a clean worktree, so check $SCRATCH"
  [ "$(stamp_field "$stamp" tree)" = "$gated" ] || die "the stamp $stamp is not for tree $gated; run land --continue to gate again"
  [ "$(stamp_field "$stamp" base)" = "$BASE" ] || die "the stamp $stamp was made against $(stamp_field "$stamp" base), not $BASE; remove it and run land --continue"
  PHASE=land
  save
}

gate_slept() {
  echo "land: the Mac went to sleep during the gate, so its result means nothing; nothing was pushed or merged" >&2
  echo "land: the land is kept; with the lid open, run scripts/land.sh --continue to gate again" >&2
  exit 75
}

gate_failed() {
  echo "land: the gate failed, and nothing was pushed or merged" >&2
  echo "land: the merged tree is in $SCRATCH; fix the pull requests and start the land again, or rerun the gate with scripts/land.sh --continue" >&2
  give_up_hint
  exit 1
}

wait_mergeable() {
  tries=0
  while :; do
    if [ "$(pf "$1" headRefOid)" = "$2" ] && [ "$(pf "$1" mergeable)" = MERGEABLE ]; then return 0; fi
    tries=$((tries + 1))
    [ "$tries" -lt 30 ] || die "GitHub did not report #$1 mergeable at $2 after 30 tries; look at the pull request, then run land --continue"
    sleep 3
  done
}

body_file() {
  out="$STATE_DIR/body-$1.txt"
  if [ -n "$BODY_DIR" ]; then
    cp "$BODY_DIR/$1.txt" "$out"
  else
    pf "$1" body | awk '/^#/ { if (++h == 2) exit } { print }' >"$out"
  fi
  printf '%s' "$out"
}

check_head() {
  now=$(pf "$1" headRefOid)
  [ "$now" = "$(getv "HEAD_$1")" ] || [ "$now" = "$(getv "PUSHED_$1")" ] ||
    die "#$1's head moved since the gate (gated $(getv "HEAD_$1"), now $now); nothing more was pushed or merged; start the land again so the gate sees it"
}

land_phase() {
  git fetch --quiet origin
  live=$(git rev-parse "origin/$TARGET")
  cur=$BASE
  for n in $PRS; do
    landed=$(getv "LANDED_$n")
    [ -z "$landed" ] || cur=$landed
  done
  [ "$live" = "$cur" ] || die "$TARGET moved since the gate (expected $cur, found $live); start the land again so the gate sees what will land"
  for n in $PRS; do
    if [ -n "$(getv "LANDED_$n")" ]; then continue; fi
    [ "$(pf "$n" baseRefName)" = "$TARGET" ] || die "#$n is no longer based on $TARGET; nothing more was merged"
    check_head "$n"
  done
  for n in $PRS; do
    if [ -n "$(getv "LANDED_$n")" ]; then continue; fi
    ref=$(getv "REF_$n")
    head=$(getv "HEAD_$n")
    expect=$(tree "$(getv "MERGED_$n")")
    check_head "$n"
    tip=$(getv "PUSHED_$n")
    if [ -z "$tip" ]; then
      own=""
      if out=$(git merge-tree --write-tree --no-messages "$cur" "$head" 2>/dev/null); then own=$(printf '%s\n' "$out" | sed -n 1p); fi
      if [ "$own" = "$expect" ]; then
        tip=$head
      else
        tip=$(git commit-tree "$expect" -p "$head" -p "$cur" -m "merge: $TARGET into $ref, as tested by land.sh")
      fi
    fi
    subject="$(pf "$n" title) (#$n)"
    if [ "$DRY_RUN" = 1 ]; then
      if [ "$tip" = "$head" ]; then
        say "would squash #$n's own head $head as \"$subject\"; $TARGET's tree would be $expect"
      else
        say "would push $tip (tree $expect, parents $head and $cur) to $ref, then squash it as \"$subject\""
      fi
      cur=$(git commit-tree "$expect" -p "$cur" -m "dry run: $subject")
      continue
    fi
    if [ "$tip" != "$head" ]; then
      setv "PUSHED_$n" "$tip"
      save
      if [ "$(pf "$n" headRefOid)" != "$tip" ]; then
        git push --quiet origin "$tip:refs/heads/$ref" || die "the push of $tip to $ref was refused; nothing was merged for #$n; look at the branch, then run land --continue"
        say "pushed $tip to $ref so #$n squashes to the tested tree"
      fi
    fi
    wait_mergeable "$n" "$tip"
    body=$(body_file "$n")
    gh pr merge "$n" --squash --subject "$subject" --body-file "$body" --match-head-commit "$tip" ||
      die "gh pr merge #$n failed; see the lines above, then run land --continue"
    rm -f "$body"
    git fetch --quiet origin
    now=$(git rev-parse "origin/$TARGET")
    if [ "$(tree "$now")" != "$expect" ]; then
      echo "land: STOP. After #$n, $TARGET is $now with tree $(tree "$now"), but the tested tree is $expect." >&2
      echo "land: nothing more will land. Compare with: git diff $now $(getv "MERGED_$n")" >&2
      exit 1
    fi
    setv "LANDED_$n" "$now"
    save
    cur=$now
    say "#$n landed: $TARGET is $now, tree as tested"
  done
}

[ "$PHASE" != merge ] || merge_phase
[ "$PHASE" != gate ] || gate_phase
land_phase

git worktree remove --force "$SCRATCH"
git branch -D "$BRANCH" >/dev/null
rm -rf "$STATE_DIR"
if [ "$DRY_RUN" = 1 ]; then
  say "dry run: nothing was pushed or merged; the gate's stamp stays, so a real land of the same pull requests skips the gate"
else
  say "landed $PRS: $TARGET is $(git rev-parse --short=8 "origin/$TARGET")"
fi
