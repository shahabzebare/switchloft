#!/bin/sh
# Enforces the crate dependency direction from Plan §2 (spec P0-03, AC3).
# For each workspace crate, lists its direct internal dependencies (normal,
# build and dev) and fails if any is not in the allowed list below.
# POSIX sh; needs only cargo.
set -u
cd "$(dirname "$0")/../../core" || exit 1

allowed() {
  case "$1" in
    waha-types)        echo "" ;;
    waha-api|waha-ws)  echo "waha-types" ;;
    switchloft-store|switchloft-media|switchloft-voice|switchloft-sys) echo "waha-types" ;;
    switchloft-core)   echo "waha-types waha-api waha-ws switchloft-store switchloft-media switchloft-voice switchloft-sys" ;;
    switchloft-bridge) echo "waha-types switchloft-core" ;;
    waha-mock)         echo "waha-types" ;;
    *)                 echo "UNKNOWN" ;;
  esac
}

internal="waha-types waha-api waha-ws switchloft-store switchloft-media switchloft-voice switchloft-sys switchloft-core switchloft-bridge waha-mock"
failed=0
for crate in $internal; do
  ok_list=$(allowed "$crate")
  if [ "$ok_list" = "UNKNOWN" ]; then echo "FAIL  $crate: not in the allowed table"; failed=1; continue; fi
  # Fail closed: if cargo tree itself fails, the check fails.
  if ! tree=$(cargo tree -p "$crate" -e normal,build,dev --depth 1 --prefix none --quiet 2>&1); then
    echo "FAIL  cargo tree -p $crate failed: $tree"; failed=1; continue
  fi
  deps=$(printf '%s\n' "$tree" | tail -n +2 | cut -d' ' -f1 | sort -u)
  for dep in $deps; do
    case " $internal " in *" $dep "*) ;; *) continue ;; esac   # external crate: ignore
    # A dev-dependency on the crate itself only turns on its own features for
    # its tests (switchloft-sys/test-util); it is not an edge between crates.
    [ "$dep" = "$crate" ] && continue
    case " $ok_list " in
      *" $dep "*) ;;
      *) echo "FAIL  $crate -> $dep is not allowed (Plan §2)"; failed=1 ;;
    esac
  done
done
# External crates a crate must never depend on, directly or transitively.
# switchloft-core stays free of Flutter and FRB (Plan §2, principle 8; spec P0-05, R10).
forbidden_external() {
  case "$1" in
    switchloft-core) echo "flutter_rust_bridge" ;;
    *)               echo "" ;;
  esac
}
for crate in $internal; do
  for ext in $(forbidden_external "$crate"); do
    if ! full=$(cargo tree -p "$crate" -e normal,build --prefix none --quiet 2>&1); then
      echo "FAIL  cargo tree -p $crate failed: $full"; failed=1; continue
    fi
    if printf '%s\n' "$full" | cut -d' ' -f1 | grep -qx "$ext"; then
      echo "FAIL  $crate depends on $ext (Plan §2, principle 8)"; failed=1
    fi
  done
done

if [ "$failed" -ne 0 ]; then exit 1; fi
echo "OK    crate dependency direction matches Plan §2"
