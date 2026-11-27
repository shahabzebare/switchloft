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
  deps=$(cargo tree -p "$crate" -e normal,build,dev --depth 1 --prefix none --quiet 2>/dev/null | tail -n +2 | cut -d' ' -f1 | sort -u)
  for dep in $deps; do
    case " $internal " in *" $dep "*) ;; *) continue ;; esac   # external crate: ignore
    case " $ok_list " in
      *" $dep "*) ;;
      *) echo "FAIL  $crate -> $dep is not allowed (Plan §2)"; failed=1 ;;
    esac
  done
done
if [ "$failed" -ne 0 ]; then exit 1; fi
echo "OK    crate dependency direction matches Plan §2"
