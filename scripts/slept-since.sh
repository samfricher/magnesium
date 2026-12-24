#!/bin/sh
set -eu
command -v pmset >/dev/null 2>&1 || exit 1
perl -e 'alarm 15; exec @ARGV' pmset -g log | awk -v since="${1:?usage: scripts/slept-since.sh 'YYYY-MM-DD HH:MM:SS'}" '
  $4 == "Sleep" && /Entering Sleep state/ && ($1 " " $2) >= since { print "at " $2; found = 1; exit }
  END { exit !found }'
