#!/bin/sh
# The release's checksums and size table (spec M2-15, R8), for release.yml's
# summary job.
#
# Usage: release-summary.sh <dist folder> <summary file>
#
# - Writes <dist>/SHA256SUMS.txt: one "<sha256>  <file>" line per file in
#   <dist>, sorted by name, in the format `sha256sum -c` reads. It leaves
#   itself out, and replaces an older copy.
# - Appends a Markdown table of every file and its size to <summary file>
#   ($GITHUB_STEP_SUMMARY in the workflow).
# - Prints a ::warning:: for each installer over plan §1's download budget:
#   40 MB, counted as 40,000,000 bytes, for the Windows installer
#   (*-Setup.exe, Velopack's name) and the macOS disk image (*.dmg). Linux
#   packages have no budget (Flathub is the primary Linux channel). A warning
#   doesn't fail the run.
#
# Exits 1 with an ::error:: if <dist> is missing, empty, or holds a folder.
# POSIX sh; needs sha256sum (Linux, Git for Windows) or shasum (macOS).
set -u
budget=40000000

fail() {
  echo "::error title=Release summary::$1"
  exit 1
}

dist=${1-}
summary=${2-}
[ -d "$dist" ] || fail "The release folder '$dist' does not exist."
[ -n "$summary" ] || fail "No summary file given."

if command -v sha256sum >/dev/null 2>&1; then
  sha() { sha256sum | cut -d ' ' -f 1; }
else
  sha() { shasum -a 256 | cut -d ' ' -f 1; }
fi

# mb <bytes>: the size in MB (10^6 bytes), one decimal.
mb() {
  awk -v b="$1" 'BEGIN { printf "%.1f", b / 1000000 }'
}

rm -f "$dist/SHA256SUMS.txt"
# The files, sorted the same way on every OS.
names=$(cd "$dist" && LC_ALL=C ls -A)
[ -n "$names" ] || fail "The release folder '$dist' is empty: no package was built."

sums=$(mktemp)
trap 'rm -f "$sums"' EXIT
# File names come from our own jobs and hold no spaces; no globbing on them.
set -f
for name in $names; do
  [ -f "$dist/$name" ] || fail "'$name' in the release folder is not a file; every package must be a single file."
  printf '%s  %s\n' "$(sha < "$dist/$name")" "$name" >> "$sums"
done
mv "$sums" "$dist/SHA256SUMS.txt"

{
  echo "### Release files"
  echo
  echo "| File | Size | Bytes | Note |"
  echo "|---|---:|---:|---|"
} >> "$summary"
for name in $names SHA256SUMS.txt; do
  bytes=$(wc -c < "$dist/$name" | tr -d ' ')
  note=
  case "$name" in
    *-Setup.exe) kind="Windows installer" ;;
    *.dmg) kind="macOS disk image" ;;
    *) kind= ;;
  esac
  if [ -n "$kind" ] && [ "$bytes" -gt "$budget" ]; then
    note="over the 40 MB budget"
    echo "::warning title=Download budget::$name is $(mb "$bytes") MB ($bytes bytes), over the 40 MB budget for the $kind (plan §1)."
  fi
  echo "| $name | $(mb "$bytes") MB | $bytes | $note |" >> "$summary"
done
echo "Wrote $dist/SHA256SUMS.txt and the size table for $(printf '%s\n' "$names" | grep -c .) files."
