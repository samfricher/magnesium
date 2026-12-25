#!/bin/sh
set -eu
USAGE="usage: scripts/install-gate.sh [--no-hosted] [--no-window] [--again]
       says whether the working branch is safe to install: reads the hosted checks, then runs every check that has not passed on these files, and the real window, here
       --no-hosted  go on without the hosted checks
       --no-window  stop before the real window, so nothing is proven
       --again      repeat the checks that already passed here
       exits 75 when hosted checks are not finished, or the Mac slept through a failure: run it again"
die() { echo "install-gate: $*" >&2; exit 1; }
HOSTED=1
WINDOW=1
AGAIN=""
for given in "$@"; do
  case "$given" in
    --no-hosted) HOSTED="" ;;
    --no-window) WINDOW="" ;;
    --again) AGAIN=" --again" ;;
    -h|--help) echo "$USAGE"; exit 0 ;;
    *) echo "$USAGE" >&2; exit 64 ;;
  esac
done
PROVE="unset MAGNESIUM_TEST_BINARY; sh scripts/gate.sh --all$AGAIN && sh app/scripts/check.sh --window"
cd "$(dirname "$0")/.."
FROM=origin/$(cat scripts/working-branch)
git fetch --quiet origin
[ -z "$(git status --porcelain)" ] || die "the checkout has changes that are not committed"
SHA=$(git rev-parse HEAD)
[ "$SHA" = "$(git rev-parse "$FROM")" ] || die "HEAD is not $FROM; run: git checkout --detach $FROM"

if [ -n "$HOSTED" ]; then
  CHECKS=$(gh api "repos/{owner}/{repo}/commits/$SHA/check-runs?per_page=100" --jq '.check_runs[] | (.conclusion // .status) + "  " + .name')
  echo "$CHECKS"
  LINUX=$(printf '%s\n' "$CHECKS" | grep -iv macos || true)
  if printf '%s\n' "$CHECKS" | grep -Eq '^(failure|timed_out|action_required|startup_failure|stale) ' || printf '%s\n' "$LINUX" | grep -q '^cancelled '; then
    die "a hosted check failed for $SHA, so do not install; see: gh run list --commit $SHA"
  fi
  if [ -z "$LINUX" ] || printf '%s\n' "$LINUX" | grep -Eqv '^(success|skipped|neutral) '; then
    echo "install-gate: the hosted Linux checks of $SHA have not all finished; run this again when they have, or pass --no-hosted" >&2
    exit 75
  fi
fi
[ -n "$WINDOW" ] || { echo "install-gate: the real window did not run, so $SHA is not proven safe to install"; exit 0; }

STAMPS=$(git rev-parse --path-format=absolute --git-common-dir)/magnesium-install-gate
mkdir -p "$STAMPS"
if command -v caffeinate >/dev/null 2>&1; then caffeinate -i -w $$ & fi
echo "install-gate: the real window is about to take the screen for about five minutes; leave the Mac alone until it finishes"
SINCE=$(date '+%Y-%m-%d %H:%M:%S')
if ! sh -c "$PROVE"; then
  if slept=$(sh scripts/slept-since.sh "$SINCE"); then
    echo "install-gate: the Mac went to sleep $slept, so this result means nothing; run this again with the lid open" >&2
    exit 75
  fi
  good=$(ls -t "$STAMPS" | head -n 1)
  die "$SHA failed, so do not install; to find the commit that broke it: scripts/find-break.sh ${good:-<good commit>} -- sh -c '$PROVE'"
fi
date >"$STAMPS/$SHA"
echo "install-gate: $SHA is safe to install"
