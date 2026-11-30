#!/bin/sh
# Reports what cargo rebuilt for the bridge in the CI app job (spec P0-06c).
# Usage: cargokit-cache-report.sh <cargo build dir> <marker file> [exact hit]
#
# Cargokit hides cargo's output, so this lists the units cargo compiled in
# this run: their fingerprints are newer than the marker, which the job makes
# just before the build. It fails if cargo didn't build in the cached folder,
# so a change in Flutter, cargokit or Cargo can't quietly turn the cache off:
# - cold run: the folder doesn't exist;
# - warm run: the restored folder exists, but switchloft-bridge wasn't rebuilt
#   in it. The job touches every workspace source before the build, so a
#   build that used the folder always writes a new bridge fingerprint.
# POSIX sh; needs rustc, find and du.
set -u
dir=$1
marker=$2
exact_hit=${3:-unknown}
if command -v cygpath >/dev/null 2>&1; then
  dir=$(cygpath -u "$dir")
  marker=$(cygpath -u "$marker")
fi
triple=$(rustc -vV | tr -d '\r' | sed -n 's/^host: //p')
if [ -z "$triple" ]; then
  echo "::error title=cargokit cache::Could not read the host triple from rustc -vV."
  exit 1
fi
if [ ! -d "$dir/$triple/debug" ]; then
  echo "::error title=cargokit cache::Cargo did not build the bridge in $dir, so the cargokit cache can't work. Check that CARGO_BUILD_BUILD_DIR reaches cargokit's cargo."
  exit 1
fi
cd "$dir" || exit 1
units=$(find . -path '*fingerprint*' -name '*.json' | sort)
rebuilt=$(find . -path '*fingerprint*' -name '*.json' -newer "$marker" | sort)
total=$(printf '%s' "$units" | grep -c . || true)
count=$(printf '%s' "$rebuilt" | grep -c . || true)
size=$(du -sm . | cut -f1)
echo "::notice title=cargokit cache::Cargo reused $((total - count)) and rebuilt $count of $total units for the bridge (exact cache hit: $exact_hit; folder $size MB)."
echo "Rebuilt units:"
printf '%s\n' "$rebuilt"
if ! printf '%s\n' "$rebuilt" | grep -q '/lib-switchloft_bridge\.json$'; then
  echo "::error title=cargokit cache::Cargo didn't rebuild switchloft-bridge in $dir in this run, so it built somewhere else and the restored cache did nothing. Check that CARGO_BUILD_BUILD_DIR reaches cargokit's cargo."
  exit 1
fi
