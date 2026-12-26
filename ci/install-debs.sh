#!/bin/sh
set -eu
KEPT=$1
shift
sudo rm -f /var/lib/man-db/auto-update
if ls "$KEPT"/*.deb >/dev/null 2>&1 && sudo dpkg --force-unsafe-io -i "$KEPT"/*.deb; then exit 0; fi
mkdir -p "$KEPT/partial"
for attempt in 1 2 3; do
  if sudo timeout 420 apt-get -o Acquire::Retries=3 -o Acquire::http::Timeout=30 update \
    && sudo timeout 600 apt-get -o Acquire::Retries=3 -o Acquire::http::Timeout=30 -o Dpkg::Use-Pty=0 \
      -o "Dir::Cache::archives=$KEPT" -o APT::Keep-Downloaded-Packages=true install -y --no-install-recommends "$@"; then
    sudo rm -rf "$KEPT/partial" "$KEPT/lock"
    sudo chown -R "$(id -u)" "$KEPT"
    exit 0
  fi
  echo "apt attempt $attempt failed; retrying"
done
exit 1
