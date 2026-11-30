#!/bin/sh
# Tests for cargokit-cache-report.sh (spec P0-06c). Each case fakes a Cargo
# build folder in a temp dir (fingerprint files only), runs the report the way
# ci.yml does, and checks its exit code and output. Restored files get a time
# before the marker and files built in this run get the current time, so no
# case waits on the clock. POSIX sh; needs rustc (for the host triple), find,
# touch and du.
set -u
here=$(cd "$(dirname "$0")" && pwd)
report="$here/cargokit-cache-report.sh"
triple=$(rustc -vV | tr -d '\r' | sed -n 's/^host: //p')
if [ -z "$triple" ]; then echo "FAIL  could not read the host triple from rustc -vV"; exit 1; fi
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0

# new_case <name>: an empty case folder whose marker is older than "now".
new_case() {
  case_dir="$tmp/$1"
  mkdir -p "$case_dir/build"
  touch -t 202401010000 "$case_dir/marker"
}

# unit <relative fingerprint path> <restored|built>: one unit's fingerprint.
unit() {
  file="$case_dir/build/$triple/debug/$1"
  mkdir -p "$(dirname "$file")"
  echo '{}' > "$file"
  if [ "$2" = restored ]; then touch -t 202001010000 "$file"; fi
}

# run_report: runs the report on the current case; sets $out and $code.
run_report() {
  out=$(sh "$report" "$case_dir/build" "$case_dir/marker" true 2>&1)
  code=$?
}

# expect <name> <exit code: 0 or nonzero> <text the output must contain>
expect() {
  if [ "$2" = 0 ] && [ "$code" -ne 0 ]; then
    echo "FAIL  $1: exit $code, expected 0. Output:"; printf '%s\n' "$out"; failed=1; return
  fi
  if [ "$2" = nonzero ] && [ "$code" -eq 0 ]; then
    echo "FAIL  $1: exit 0, expected a failure. Output:"; printf '%s\n' "$out"; failed=1; return
  fi
  case "$out" in
    *"$3"*) echo "ok    $1" ;;
    *) echo "FAIL  $1: output lacks \"$3\". Output:"; printf '%s\n' "$out"; failed=1 ;;
  esac
}

# Cold run in which cargo built somewhere else: the folder doesn't exist.
new_case fails_when_cargo_did_not_build_in_the_folder
rm -rf "$case_dir/build"
run_report
expect fails_when_cargo_did_not_build_in_the_folder nonzero "::error title=cargokit cache::Cargo did not build the bridge in"

# Warm run in which cargo built somewhere else: the restored folder is there,
# but nothing in it is newer than the marker, not even switchloft-bridge,
# which the touch step makes recompile on every run that uses the folder.
new_case fails_when_a_restored_folder_got_no_new_bridge_unit
unit build/tokio/1111/fingerprint/lib-tokio.json restored
unit build/switchloft-core/2222/fingerprint/lib-switchloft_core.json restored
unit build/switchloft-bridge/3333/fingerprint/lib-switchloft_bridge.json restored
run_report
expect fails_when_a_restored_folder_got_no_new_bridge_unit nonzero "::error title=cargokit cache::Cargo didn't rebuild switchloft-bridge"

# Warm run that used the folder: third-party units restored, workspace
# crates rebuilt.
new_case passes_and_counts_units_when_the_bridge_was_rebuilt
unit build/tokio/1111/fingerprint/lib-tokio.json restored
unit build/serde/4444/fingerprint/lib-serde.json restored
unit build/switchloft-core/2222/fingerprint/lib-switchloft_core.json built
unit build/switchloft-bridge/3333/fingerprint/lib-switchloft_bridge.json built
run_report
expect passes_and_counts_units_when_the_bridge_was_rebuilt 0 "Cargo reused 2 and rebuilt 2 of 4 units"

# Cold run that used the folder: every unit is new.
new_case passes_on_a_cold_run_that_built_in_the_folder
unit build/tokio/1111/fingerprint/lib-tokio.json built
unit build/switchloft-bridge/3333/fingerprint/lib-switchloft_bridge.json built
run_report
expect passes_on_a_cold_run_that_built_in_the_folder 0 "Cargo reused 0 and rebuilt 2 of 2 units"

# Cargo's older build folder layout: .fingerprint/<crate>-<hash>/.
new_case passes_with_the_older_fingerprint_layout
unit .fingerprint/tokio-1111/lib-tokio.json restored
unit .fingerprint/switchloft-bridge-3333/lib-switchloft_bridge.json built
run_report
expect passes_with_the_older_fingerprint_layout 0 "Cargo reused 1 and rebuilt 1 of 2 units"

# rustc fails, so there is no host triple: the report must say that, not
# blame the build folder. A fake rustc comes first on PATH.
new_case fails_clearly_when_rustc_gives_no_host_triple
fake_bin="$tmp/fake-bin"
mkdir -p "$fake_bin"
printf '#!/bin/sh\necho "error: no default toolchain" >&2\nexit 1\n' > "$fake_bin/rustc"
chmod +x "$fake_bin/rustc"
out=$(PATH="$fake_bin:$PATH" sh "$report" "$case_dir/build" "$case_dir/marker" true 2>&1)
code=$?
expect fails_clearly_when_rustc_gives_no_host_triple nonzero "::error title=cargokit cache::Could not read the host triple from rustc -vV"

exit $failed
