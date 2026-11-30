#!/bin/sh
# Drops the workspace crates from the cargokit build folder before the CI app
# job saves it (spec P0-06c). The job touches every workspace source before
# the build, so these crates recompile on every run, and saving them, the
# bridge's own libraries among them, would only make the entry bigger.
# Usage: cargokit-cache-prune.sh <cargo build dir>
#
# Only Cargo's build-dir layout is pruned: target units in
# <triple>/debug/build/<package>/, host units (build scripts, proc-macros) in
# debug/build/<package>/. Workspace packages are named switchloft-* or waha-*.
# If nothing matches at all (for example Cargo's older .fingerprint/ layout),
# it warns, because the entry then keeps the workspace crates. A new or renamed
# workspace crate without one of those prefixes is not noticed: it is saved
# into the entry like a third-party crate, so add its prefix here.
# POSIX sh; needs du.
set -u
dir=$1
if command -v cygpath >/dev/null 2>&1; then dir=$(cygpath -u "$dir"); fi
dropped=0
for unit_dir in "$dir"/*/debug/build/switchloft-* "$dir"/*/debug/build/waha-* \
  "$dir"/debug/build/switchloft-* "$dir"/debug/build/waha-*; do
  # A pattern that matched nothing stays as it is; skip it.
  [ -e "$unit_dir" ] || continue
  rm -rf "$unit_dir"
  dropped=$((dropped + 1))
done
if [ "$dropped" -eq 0 ]; then
  echo "::warning title=cargokit cache::No workspace crate units found to drop in $dir, so the saved entry keeps them. Check Cargo's build folder layout and the crate names in tools/ci/cargokit-cache-prune.sh."
else
  echo "Dropped $dropped workspace crate folders."
fi
echo "Saving $(du -sm "$dir" | cut -f1) MB on disk."
