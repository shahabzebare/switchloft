#!/bin/sh
# Tests for ci-ok.sh, the check behind the single required CI check (spec
# P0-06; M1-18, R8). Each case runs it with the environment ci.yml gives it
# and checks its exit code and output. POSIX sh.
set -u
here=$(cd "$(dirname "$0")" && pwd)
check="$here/ci-ok.sh"
failed=0

# check_with <update_goldens> <results>: runs the check; sets $out and $code.
# On pull requests and pushes ci.yml has no inputs, so UPDATE_GOLDENS is
# empty; a manual run gives true or false.
check_with() {
  out=$(UPDATE_GOLDENS=$1 RESULTS=$2 sh "$check" 2>&1)
  code=$?
}

# expect <name> <exit code> [text the output must hold]
expect() {
  if [ "$code" -ne "$2" ]; then
    echo "FAIL  $1: exit $code, expected $2. Output:"
    printf '%s\n' "$out"
    failed=1
    return
  fi
  if [ $# -ge 3 ]; then
    case "$out" in
      *"$3"*) ;;
      *)
        echo "FAIL  $1: output lacks \"$3\". Output:"
        printf '%s\n' "$out"
        failed=1
        return
        ;;
    esac
  fi
  echo "ok    $1"
}

check_with "" "success success success"
expect passes_when_every_job_succeeded 0

check_with false "success success success"
expect passes_on_a_manual_run_of_every_job 0

check_with "" "success failure success"
expect fails_when_a_job_failed 1 "did not succeed (failure)"

check_with "" "success cancelled success"
expect fails_when_a_job_was_cancelled 1 "did not succeed (cancelled)"

# A job skipped by its `if` counts as success for a required check, so the
# check must not let one through.
check_with "" "success skipped success"
expect fails_when_a_job_was_skipped 1 "did not succeed (skipped)"

check_with "" ""
expect fails_without_job_results 1 "::error::"

# A manual run with update_goldens checks nothing, and its ci-ok sits on the
# same commit as the pull request's: it must never pass.
check_with true "skipped skipped skipped"
expect fails_on_a_run_that_only_makes_goldens 1 "only makes the golden images"

check_with true "success success success"
expect fails_on_a_goldens_run_whatever_the_results 1 "only makes the golden images"

exit $failed
