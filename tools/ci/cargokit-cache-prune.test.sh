#!/bin/sh
# Tests for cargokit-cache-prune.sh (spec P0-06c). Each case fakes a Cargo
# build folder in a temp dir (fingerprint files only), runs the prune the way
# ci.yml does, and checks what is left and what it printed. POSIX sh; needs
# find and du.
set -u
here=$(cd "$(dirname "$0")" && pwd)
prune="$here/cargokit-cache-prune.sh"
# Cargo's build-dir layout with --target: target units in
# <triple>/debug/build/<package>/<hash>/, host units (build scripts and
# proc-macros) in debug/build/<package>/<hash>/.
target=x86_64-unknown-linux-gnu/debug/build
host=debug/build
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0

# new_case <name>: an empty build folder for one case.
new_case() {
  name=$1
  case_failed=0
  case_dir="$tmp/$1"
  mkdir -p "$case_dir"
}

# unit <relative fingerprint path>: one unit's fingerprint file.
unit() {
  mkdir -p "$(dirname "$case_dir/$1")"
  echo '{}' > "$case_dir/$1"
}

# run_prune: runs the prune on the current case; sets $out and $code.
run_prune() {
  out=$(sh "$prune" "$case_dir" 2>&1)
  code=$?
}

fail() {
  echo "FAIL  $name: $1. Output:"
  printf '%s\n' "$out"
  case_failed=1
  failed=1
}
gone() { if [ -e "$case_dir/$1" ]; then fail "$1 is still there"; fi; }
kept() { if [ ! -e "$case_dir/$1" ]; then fail "$1 was removed"; fi; }
says() { case "$out" in *"$1"*) ;; *) fail "output lacks \"$1\"" ;; esac; }
never_says() { case "$out" in *"$1"*) fail "output has \"$1\"" ;; esac; }
# end_case: the prune must exit 0 (pruning only saves space).
end_case() {
  if [ "$code" -ne 0 ]; then fail "exit $code, expected 0"; fi
  if [ "$case_failed" = 0 ]; then echo "ok    $name"; fi
}

new_case drops_target_side_workspace_units_and_keeps_third_party
unit "$target/switchloft-bridge/3333/fingerprint/lib-switchloft_bridge.json"
unit "$target/waha-types/2222/fingerprint/lib-waha_types.json"
unit "$target/tokio/1111/fingerprint/lib-tokio.json"
unit "$host/serde_derive/4444/fingerprint/lib-serde_derive.json"
run_prune
gone "$target/switchloft-bridge"
gone "$target/waha-types"
kept "$target/tokio/1111/fingerprint/lib-tokio.json"
kept "$host/serde_derive/4444/fingerprint/lib-serde_derive.json"
says "Saving "
never_says "::warning"
end_case

# A workspace crate with a build script or a proc-macro also has host units.
new_case drops_host_side_workspace_units_and_counts_them
unit "$target/switchloft-core/2222/fingerprint/lib-switchloft_core.json"
unit "$host/switchloft-macros/5555/fingerprint/lib-switchloft_macros.json"
unit "$host/waha-build/6666/fingerprint/run-build-script-build-script-build.json"
unit "$host/serde_derive/4444/fingerprint/lib-serde_derive.json"
run_prune
gone "$target/switchloft-core"
gone "$host/switchloft-macros"
gone "$host/waha-build"
kept "$host/serde_derive/4444/fingerprint/lib-serde_derive.json"
says "Dropped 3 workspace crate folders"
end_case

# Cargo's older layout keeps units in .fingerprint/ and deps/, which the
# prune doesn't cover. It must warn rather than quietly save the workspace
# crates.
new_case warns_when_no_workspace_units_were_found
unit "x86_64-unknown-linux-gnu/debug/.fingerprint/switchloft-bridge-3333/lib-switchloft_bridge.json"
unit "x86_64-unknown-linux-gnu/debug/.fingerprint/tokio-1111/lib-tokio.json"
run_prune
says "::warning title=cargokit cache::No workspace crate units found to drop"
end_case

exit $failed
