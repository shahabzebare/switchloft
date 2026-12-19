#!/bin/sh
# The check behind ci.yml's `ci-ok` job, the single required CI check
# (spec P0-06): it passes only if every job it needs succeeded.
# Usage: RESULTS="<result> ..." ci-ok.sh
# RESULTS holds the needed jobs' results, as ci.yml's join(needs.*.result, ' ')
# gives them: success, failure, cancelled or skipped.
# POSIX sh.
set -u
results=${RESULTS-}
echo "Job results: $results"
for result in $results; do
  if [ "$result" != "success" ]; then
    echo "::error::A required job did not succeed ($result)."
    exit 1
  fi
done
