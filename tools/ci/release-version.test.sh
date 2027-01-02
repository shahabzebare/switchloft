#!/bin/sh
# Tests for release-version.sh, the version check at the start of release.yml
# (spec M2-15, R2). Each case writes a pubspec.yaml into a temp dir, runs the
# check with a tag or a manual run's version, and checks its exit code and
# output. POSIX sh.
set -u
here=$(cd "$(dirname "$0")" && pwd)
check="$here/release-version.sh"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
failed=0

# pubspec <version line>: a pubspec.yaml shaped like app/pubspec.yaml, with a
# nested `version:` that the check must not read.
pubspec() {
  cat > "$tmp/pubspec.yaml" <<EOF
name: switchloft
publish_to: none

$1

dependencies:
  switchloft_bridge:
    path: rust_builder
    version: 9.9.9
EOF
}

# run_check <tag or version>: runs the check; sets $out (stdout), $all
# (stdout and stderr) and $code.
run_check() {
  out=$(sh "$check" "$tmp/pubspec.yaml" "$1" 2>/dev/null)
  all=$(sh "$check" "$tmp/pubspec.yaml" "$1" 2>&1)
  code=$?
}

# expect <name> <exit code> [text] [where: out or all]: checks the exit code
# and that stdout (out, the default) or stdout and stderr (all) hold the text.
expect() {
  if [ "$code" -ne "$2" ]; then
    echo "FAIL  $1: exit $code, expected $2. Output:"
    printf '%s\n' "$all"
    failed=1
    return
  fi
  if [ $# -ge 3 ]; then
    if [ "${4-out}" = all ]; then text=$all; else text=$out; fi
    case "$text" in
      *"$3"*) ;;
      *)
        echo "FAIL  $1: output lacks \"$3\". Output:"
        printf '%s\n' "$all"
        failed=1
        return
        ;;
    esac
  fi
  echo "ok    $1"
}

# A tag push passes the tag, v and all.
pubspec "version: 1.2.3+4"
run_check v1.2.3
expect matches_a_tag_without_its_v 0 "version=1.2.3"

# A manual run passes its version input.
run_check 1.2.3
expect matches_a_manual_runs_version 0 "version=1.2.3"

# The pubspec's +build part is ignored.
pubspec "version: 1.2.3+77"
run_check v1.2.3
expect ignores_the_pubspecs_build_part 0 "version=1.2.3"

# stdout is only key=value lines, so the workflow can append it to
# $GITHUB_OUTPUT; the human message goes to stderr.
run_check v1.2.3
if printf '%s\n' "$out" | grep -qv '^[a-z_]*='; then code=99; fi
expect writes_only_outputs_to_stdout 0 "version=1.2.3"

pubspec "version: 1.2.3+4"
run_check v1.2.4
expect fails_when_the_tag_differs 1 "::error" all
expect names_the_wanted_version 1 "1.2.4" all
expect names_the_pubspec_version 1 "1.2.3+4" all
if [ -n "$out" ]; then code=99; fi
expect writes_no_outputs_when_it_fails 1

# A pre-release tag, like the test tag v0.0.1-rc.1 (spec M2-15, AC1).
pubspec "version: 0.0.1-rc.1+7"
run_check v0.0.1-rc.1
expect matches_a_pre_release 0 "version=0.0.1-rc.1"

# Debian sorts a version with ~ before the same version without it, so
# 0.0.1~rc.1 comes before 0.0.1, as 0.0.1-rc.1 does in SemVer. Only the
# first - separates the pre-release; the rest are part of it.
expect gives_debian_a_tilde_for_the_pre_release 0 "deb_version=0.0.1~rc.1"
pubspec "version: 1.0.0-alpha-2+1"
run_check v1.0.0-alpha-2
expect changes_only_the_first_hyphen 0 "deb_version=1.0.0~alpha-2"
pubspec "version: 1.2.3+4"
run_check v1.2.3
expect leaves_a_release_version_alone_for_debian 0 "deb_version=1.2.3"

# A release is x.y.z, so 1.2.3-rc.1 is not 1.2.3.
run_check v1.2.3-rc.1
expect fails_when_only_the_tag_is_a_pre_release 1 "::error" all

run_check ""
expect fails_without_a_tag_or_version 1 "::error" all

run_check v
expect fails_on_a_bare_v 1 "::error" all

pubspec "name_only: true"
run_check v1.2.3
expect fails_when_the_pubspec_has_no_version 1 "::error" all

rm -f "$tmp/pubspec.yaml"
run_check v1.2.3
expect fails_when_the_pubspec_is_missing 1 "::error" all

exit $failed
