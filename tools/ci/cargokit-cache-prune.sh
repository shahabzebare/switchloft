#!/bin/sh
# Drops the workspace crates from the cargokit build folder before the CI app
# job saves it (spec P0-06c). The job touches every workspace source before
# the build, so these crates recompile on every run, and saving them, the
# bridge's own libraries among them, would only make the entry bigger.
# Usage: cargokit-cache-prune.sh <cargo build dir>
# POSIX sh; needs du.
set -u
dir=$1
if command -v cygpath >/dev/null 2>&1; then dir=$(cygpath -u "$dir"); fi
rm -rf "$dir"/*/debug/build/switchloft-* "$dir"/*/debug/build/waha-*
echo "Saving $(du -sm "$dir" | cut -f1) MB on disk."
