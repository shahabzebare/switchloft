#!/bin/sh
# Enforces the crate dependency direction from Plan §2 (spec P0-03, AC3).
# For each workspace crate, lists its direct internal dependencies and fails
# if one is not allowed: normal and build dependencies must be in `allowed`;
# dev-dependencies may also use `allowed_dev`, the edges only tests need.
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

# Edges allowed only as dev-dependencies: integration tests run against the
# mock (Plan §9). waha-ws needs it for spec M1-09 (AC4 and AC5), and
# switchloft-bridge for spec M1-16 (AC1 and AC3: adding a server through the
# functions Dart calls, and what comes back), and
# switchloft-core for specs M1-14 (AC1 to AC5: adding, editing and removing a
# server against a real socket), M3-03 (AC4 and AC5: the merge param and the
# LID lookups, read from the mock's request log) and M3-04 (R1: REST pages from
# the mock, and its events through a real socket into ingest, and AC3: group
# events from the mock's builders). None of them links the mock
# itself, so a normal edge to waha-mock still fails.
# waha-mock needs waha-api for spec M2-01 (AC5): the real client reads every
# session and pairing answer of the mock, so the two can't drift apart. The
# test sits in the mock because waha-api's own tests use wiremock; the mock
# itself never links the client.
allowed_dev() {
  case "$1" in
    waha-ws|switchloft-core|switchloft-bridge) echo "waha-mock" ;;
    waha-mock)               echo "waha-api" ;;
    *)                       echo "" ;;
  esac
}

internal="waha-types waha-api waha-ws switchloft-store switchloft-media switchloft-voice switchloft-sys switchloft-core switchloft-bridge waha-mock"
failed=0
# Checks the direct internal dependencies of one crate, of the given edge
# kinds, against a list. Fails closed: if cargo tree itself fails, so does
# the check.
check_edges() {
  edge_crate=$1; edge_kinds=$2; edge_ok=$3; edge_what=$4
  if ! tree=$(cargo tree -p "$edge_crate" -e "$edge_kinds" --depth 1 --prefix none --quiet 2>&1); then
    echo "FAIL  cargo tree -p $edge_crate failed: $tree"; failed=1; return
  fi
  deps=$(printf '%s\n' "$tree" | tail -n +2 | cut -d' ' -f1 | sort -u)
  for dep in $deps; do
    case " $internal " in *" $dep "*) ;; *) continue ;; esac   # external crate: ignore
    # A dev-dependency on the crate itself only turns on its own features for
    # its tests (switchloft-sys/test-util); it is not an edge between crates.
    [ "$dep" = "$edge_crate" ] && continue
    case " $edge_ok " in
      *" $dep "*) ;;
      *) echo "FAIL  $edge_crate -> $dep is not allowed $edge_what (Plan §2)"; failed=1 ;;
    esac
  done
}

for crate in $internal; do
  ok_list=$(allowed "$crate")
  if [ "$ok_list" = "UNKNOWN" ]; then echo "FAIL  $crate: not in the allowed table"; failed=1; continue; fi
  check_edges "$crate" normal,build "$ok_list" "as a normal or build dependency"
  check_edges "$crate" normal,build,dev "$ok_list $(allowed_dev "$crate")" "even as a dev-dependency"
done
# External crates a crate must never depend on, directly or transitively, on
# any target, tests included. Names match exactly, so `openssl-probe` (pure
# Rust; rustls-native-certs uses it to find CA files on Linux) is not `openssl`.
# - switchloft-core stays free of Flutter and FRB (Plan §2, principle 8; spec P0-05, R10).
# - waha-api uses rustls only, never native-tls or OpenSSL (Plan §4.1 and §8; spec M1-03, R1 and AC7).
forbidden_external() {
  case "$1" in
    switchloft-core) echo "flutter_rust_bridge" ;;
    waha-api)        echo "native-tls openssl openssl-sys hyper-tls tokio-native-tls" ;;
    *)               echo "" ;;
  esac
}
forbidden_reason() {
  case "$1" in
    switchloft-core) echo "Plan §2, principle 8" ;;
    waha-api)        echo "rustls only, Plan §4.1 and §8" ;;
    *)               echo "Plan §2" ;;
  esac
}
for crate in $internal; do
  ext_list=$(forbidden_external "$crate")
  [ -n "$ext_list" ] || continue
  if ! full=$(cargo tree -p "$crate" -e normal,build,dev --target all --prefix none --quiet 2>&1); then
    echo "FAIL  cargo tree -p $crate failed: $full"; failed=1; continue
  fi
  names=$(printf '%s\n' "$full" | cut -d' ' -f1 | sort -u)
  for ext in $ext_list; do
    if printf '%s\n' "$names" | grep -qx "$ext"; then
      echo "FAIL  $crate depends on $ext ($(forbidden_reason "$crate"))"; failed=1
    fi
  done
done

# waha-ws's `recorder` feature writes WhatsApp messages to files (spec M3-01):
# a developer tool that must never be built into the app. `--target all`
# covers every OS; dev-dependencies are left out, since waha-ws turns the
# feature on for its own tests.
if ! app=$(cargo tree -p switchloft-bridge -e normal,build --target all --prefix none --format '{p} features:{f}' --quiet 2>&1); then
  echo "FAIL  cargo tree -p switchloft-bridge failed: $app"; failed=1
else
  ws=$(printf '%s\n' "$app" | grep '^waha-ws ' | sort -u)
  case "$ws" in
    "") echo "FAIL  switchloft-bridge doesn't build waha-ws: this check looks at nothing"; failed=1 ;;
    *features:*recorder*) echo "FAIL  switchloft-bridge builds waha-ws with its recorder feature (spec M3-01)"; failed=1 ;;
  esac
fi

if [ "$failed" -ne 0 ]; then exit 1; fi
echo "OK    crate dependency direction matches Plan §2"
