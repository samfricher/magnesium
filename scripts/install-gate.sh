#!/bin/sh
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
HOSTED=1
WINDOW=1
while [ $# -gt 0 ]; do
  case "$1" in
    --no-hosted) HOSTED=""; shift ;;
    --no-window) WINDOW=""; shift ;;
    *) echo "install-gate: unknown argument $1 (usage: scripts/install-gate.sh [--no-hosted] [--no-window]; it holds off idle sleep with caffeinate -i, but a closed lid still sleeps the Mac, and a failure the Mac slept through exits 75: run it again)" >&2; exit 64 ;;
  esac
done
PROVE=${INSTALL_GATE_PROVE:-sh app/scripts/prove.sh --all}
TAB=$(printf '\t')
if command -v caffeinate >/dev/null 2>&1; then caffeinate -i -w $$ >/dev/null 2>&1 & fi

cd "$ROOT"
git fetch -q origin || { echo "install-gate: git fetch origin failed; check the network and try again" >&2; exit 1; }
DIRTY=$(git status --porcelain)
if [ -n "$DIRTY" ]; then
  printf '%s\n' "$DIRTY" | head -20
  echo "install-gate: the checkout is not clean; commit, stash or remove the files above, then run this again" >&2
  exit 1
fi
SHA=$(git rev-parse HEAD)
FROM=origin/$(cat scripts/working-branch)
TIP=$(git rev-parse --verify -q "$FROM") || { echo "install-gate: there is no $FROM to install from; scripts/working-branch names the branch" >&2; exit 1; }
if [ "$SHA" != "$TIP" ]; then
  echo "  HEAD            $SHA"
  echo "  $FROM  $TIP"
  echo "install-gate: HEAD is not $FROM; run: git checkout --detach $FROM, then run this again" >&2
  exit 1
fi
echo "install-gate: checking $SHA ($(git log -1 --format=%s "$SHA"))"

if [ -n "$HOSTED" ]; then
  REPO=$(gh repo view --json nameWithOwner -q .nameWithOwner) || { echo "install-gate: gh could not name the repository; run gh auth status" >&2; exit 1; }
  RUNS=$(gh api "repos/$REPO/commits/$SHA/check-runs?per_page=100" --jq '.check_runs[] | [.id, .status, (.conclusion // "-"), .name] | @tsv') || { echo "install-gate: gh could not read the hosted checks for $SHA" >&2; exit 1; }
  RED=""
  PENDING=""
  COUNTED=0
  while IFS="$TAB" read -r id status conclusion name; do
    [ -n "$id" ] || continue
    case "$name" in *macOS*|*macos*) MAC=1 ;; *) MAC=""; COUNTED=$((COUNTED + 1)) ;; esac
    if [ "$status" != completed ]; then
      if [ -n "$MAC" ]; then
        echo "  waiting   $name: $status on macOS, not waited for"
      else
        echo "  running   $name: $status"
        PENDING=1
      fi
      continue
    fi
    case "$conclusion" in
      success) echo "  passed    $name" ;;
      skipped|neutral) echo "  skipped   $name" ;;
      cancelled)
        if [ -n "$MAC" ]; then
          STARTED=$(gh api "repos/$REPO/actions/jobs/$id" --jq 'if ((.runner_name // "") == "" and ((.steps // []) | length) == 0) then "no" else "yes" end' 2>/dev/null || echo unknown)
          if [ "$STARTED" = no ]; then
            echo "  no runner $name: cancelled before a runner took it, which is not a fault in the code"
          else
            echo "  cancelled $name: cancelled after it started on macOS; the real window below covers macOS"
          fi
        else
          echo "  FAILED    $name: cancelled"
          RED=1
        fi
        ;;
      *) echo "  FAILED    $name: $conclusion"; RED=1 ;;
    esac
  done <<EOF
$RUNS
EOF
  if [ -n "$RED" ]; then
    echo "install-gate: a hosted check failed for $SHA; do not install. Open it with: gh run list --commit $SHA" >&2
    exit 1
  fi
  if [ -n "$PENDING" ] || [ "$COUNTED" = 0 ]; then
    if [ "$COUNTED" = 0 ]; then
      echo "install-gate: no hosted Linux check exists yet for $SHA (they run on pull requests and on pushes to main)" >&2
    else
      echo "install-gate: hosted Linux checks are still running for $SHA" >&2
    fi
    echo "install-gate: run this again when they finish, or pass --no-hosted to go on without them" >&2
    exit 75
  fi
  echo "install-gate: the hosted Linux checks passed"
else
  echo "install-gate: the hosted checks were not read (--no-hosted)"
fi

good_commit() {
  if command -v magnesium >/dev/null 2>&1; then
    c=$(magnesium --version 2>/dev/null | sed -n 's/.*+\([0-9a-f]\{7,40\}\).*/\1/p' | head -1)
    if [ -n "$c" ] && c=$(git rev-parse --verify -q "$c^{commit}") && [ "$c" != "$SHA" ] && git merge-base --is-ancestor "$c" "$SHA" 2>/dev/null; then
      echo "$c"
      return
    fi
  fi
  if [ -d "$STAMPS" ]; then
    for f in $(ls -t "$STAMPS"); do
      if [ "$f" != "$SHA" ] && git rev-parse --verify -q "$f^{commit}" >/dev/null && git merge-base --is-ancestor "$f" "$SHA" 2>/dev/null; then
        echo "$f"
        return
      fi
    done
  fi
  echo "<good commit>"
}

STAMPS="$(cd "$(git rev-parse --git-common-dir)" && pwd)/magnesium-install-gate"
if [ -z "$WINDOW" ]; then
  echo "install-gate: the real window did not run (--no-window), and neither did prove.sh; no stamp is written"
  echo "install-gate: $SHA passed what ran, but without the real window it is not proven safe to install"
  exit 0
fi

echo "install-gate: the real window is about to take the screen for about five minutes; leave the Mac alone until it finishes"
SINCE=$(date '+%Y-%m-%d %H:%M:%S')
code=0
sh -c "$PROVE" || code=$?
if [ "$code" != 0 ]; then
  if SLEPT=$(sh "$ROOT/scripts/slept-since.sh" "$SINCE"); then
    echo "install-gate: the Mac went to sleep during the real-window run ($SLEPT), so this result means nothing and nothing was stamped; run this again with the lid open" >&2
    exit 75
  fi
  echo "install-gate: $SHA failed the local gate; do not install" >&2
  echo "install-gate: to find the commit that broke it, run:" >&2
  echo "  scripts/find-break.sh $(good_commit) -- $PROVE" >&2
  exit 1
fi

mkdir -p "$STAMPS"
{
  echo "passed $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  [ -n "$HOSTED" ] && echo "hosted: read" || echo "hosted: not read"
  echo "local: $PROVE"
} >"$STAMPS/$SHA"
echo "install-gate: $SHA is safe to install"
