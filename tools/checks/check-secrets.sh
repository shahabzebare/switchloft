#!/bin/sh
# Secrets never cross the bridge (Plan §2, principle 2; spec M1-12, R9).
# Fails if the bridge crate's source mentions `Secret`, `SecretStore` or
# `expose(`. The match is a case-sensitive substring, so `Secret` also covers
# `SecretStore`, `SecretError` and doc comments that say "Secrets".
#
# Usage: check-secrets.sh [DIR]   (default: core/crates/switchloft-bridge/src)
# POSIX sh; needs only grep. Fails closed if the folder is missing or grep
# itself fails.
set -u
root=$(cd "$(dirname "$0")/../.." && pwd)
dir=${1:-"$root/core/crates/switchloft-bridge/src"}

if [ ! -d "$dir" ]; then
  echo "FAIL  $dir is not a folder"
  exit 1
fi

matches=$(grep -rnF -e 'Secret' -e 'expose(' -- "$dir")
status=$?
case $status in
  0)
    printf '%s\n' "$matches" | sed 's/^/FAIL  /'
    echo "FAIL  the bridge must not mention Secret, SecretStore or expose( (Plan §2, principle 2)"
    exit 1
    ;;
  1)
    echo "OK    no Secret, SecretStore or expose( in ${dir#"$root"/}"
    ;;
  *)
    echo "FAIL  grep failed (exit $status) on $dir"
    exit 1
    ;;
esac
