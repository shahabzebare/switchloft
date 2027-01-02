#!/bin/sh
# The first check of release.yml (spec M2-15, R2): the version being released
# must be the app's version. A tag push passes its tag (v1.2.3); a manual dry
# run passes its `version` input (1.2.3). Either must equal the `version` in
# app/pubspec.yaml without its +build part, so the packages, their file names
# and the app's About screen agree.
#
# Usage: release-version.sh <pubspec.yaml> <tag or version>
#
# On a match, prints two lines for $GITHUB_OUTPUT and exits 0:
#   version=<x.y.z[-pre]>        the version, as in the file names
#   deb_version=<x.y.z[~pre]>    Debian's spelling: dpkg sorts 1.0.0~rc.1
#                                before 1.0.0, as SemVer sorts 1.0.0-rc.1
# Otherwise prints an ::error:: to stderr, nothing to stdout, and exits 1.
# POSIX sh.
set -u

fail() {
  echo "::error title=Release version::$1" >&2
  exit 1
}

pubspec=${1-}
wanted=${2-}
# A tag is v1.2.3; a manual run's input may be written either way.
wanted=${wanted#v}
[ -n "$wanted" ] || fail "No version to check: pass the tag, or the manual run's version input."
[ -f "$pubspec" ] || fail "$pubspec not found."

# The top-level `version:` line only; dependencies indent theirs.
full=$(sed -n 's/^version:[[:space:]]*//p' "$pubspec" | head -n 1 | tr -d '\r' | sed 's/[[:space:]]*$//')
[ -n "$full" ] || fail "$pubspec has no version line."
version=${full%%+*}

if [ "$wanted" != "$version" ]; then
  fail "This run releases $wanted, but $pubspec has version $full ($version without the build part). Set the pubspec's version before tagging, or tag the commit that has it."
fi

echo "Releasing $version: it matches $pubspec ($full)." >&2
echo "version=$version"
# Only the first - starts the pre-release; later ones belong to it.
echo "deb_version=$(printf '%s' "$version" | sed 's/-/~/')"
