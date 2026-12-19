#!/bin/sh
# The check behind ci.yml's `ci-ok` job, the single required CI check
# (spec P0-06): it passes only if every job it needs succeeded.
# Usage: RESULTS="<result> ..." UPDATE_GOLDENS=<true|false|empty> ci-ok.sh
# RESULTS holds the needed jobs' results, as ci.yml's join(needs.*.result, ' ')
# gives them: success, failure, cancelled or skipped. UPDATE_GOLDENS is the
# manual run's update_goldens input, empty on pull requests and pushes.
#
# A run with update_goldens only makes the golden images (spec M1-18, R8)
# and checks nothing, so it always fails. Its ci-ok lands on the same commit
# as the pull request's, and a ci-ok that passed, or was skipped (GitHub
# counts a skipped job as success for a required check), could turn the
# required check green while the pull request's CI is red.
# POSIX sh.
set -u
results=${RESULTS-}
echo "Job results: $results"
if [ "${UPDATE_GOLDENS-}" = true ]; then
  echo "::error::This run only makes the golden images and checks nothing, so ci-ok fails on purpose. Commit the images, or re-run the pull request's CI, for a ci-ok that counts."
  exit 1
fi
if [ -z "$results" ]; then
  echo "::error::No job results to check."
  exit 1
fi
for result in $results; do
  if [ "$result" != "success" ]; then
    echo "::error::A required job did not succeed ($result)."
    exit 1
  fi
done
