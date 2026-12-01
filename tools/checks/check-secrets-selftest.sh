#!/bin/sh
# Self-test for check-secrets.sh (spec M1-12, AC5): it must fail on every
# fixture that breaks the rule, pass on the clean one, and fail closed when
# the folder is missing. POSIX sh.
set -u
here=$(cd "$(dirname "$0")" && pwd)
fixtures="$here/fixtures/check-secrets"
failed=0

# Only a fixture's code may trip the check. A comment that names a token
# would make a bad fixture fail even if the check never matched its code.
if comments=$(grep -rnE '//.*(Secret|expose\()' -- "$fixtures"); then
  printf '%s\n' "$comments" | sed "s|^$fixtures/|FAIL  |"
  echo "FAIL  a fixture comment names Secret or expose(; reword it so only code trips the check"; failed=1
else
  echo "OK    no fixture comment names Secret or expose("
fi

expect_fail() {
  if sh "$here/check-secrets.sh" "$1" >/dev/null 2>&1; then
    echo "FAIL  check-secrets passed on $2, which breaks the rule"; failed=1
  else
    echo "OK    check-secrets rejects $2"
  fi
}

expect_fail "$fixtures/uses-secret" "fixture uses-secret (Secret)"
expect_fail "$fixtures/uses-secret-store" "fixture uses-secret-store (SecretStore)"
expect_fail "$fixtures/calls-expose" "fixture calls-expose (expose()"
expect_fail "$fixtures/does-not-exist" "a missing folder"

if sh "$here/check-secrets.sh" "$fixtures/clean" >/dev/null 2>&1; then
  echo "OK    check-secrets passes fixture clean"
else
  echo "FAIL  check-secrets rejects fixture clean"; failed=1
fi

exit "$failed"
