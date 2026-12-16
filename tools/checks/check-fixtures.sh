#!/bin/sh
# Recorded fixtures hold no real phone number, LID or API key (spec M3-01, R5).
# Checks every file in every recorder folder: a folder right under
# tools/fixtures/ with a manifest.json, such as tools/fixtures/gows/. The
# synthetic fixtures (events/) and the generated chat (generated/tenk/) are
# not recordings.
#
# It doesn't trust the recorder's scrubber, and it is stricter than an id
# with an `@`: engines also write a number on its own ("user": "1202…").
# So any run of 6 or more digits that doesn't start with 000 fails, except a
# field whose JSON number is a Unix time (10 digits in seconds or 13 in ms,
# starting with 1). Any `x-api-key` with a value other than *** fails too.
#
# Usage: check-fixtures.sh [DIR]   (default: tools/fixtures)
# POSIX sh; needs find, sed, grep and cut. It prints the file and the line,
# never the value. Fails closed if a folder or file can't be read.
set -u
# Bytes, not characters: a file with broken UTF-8 is still checked.
LC_ALL=C
export LC_ALL
root=$(cd "$(dirname "$0")/../.." && pwd)
dir=${1:-"$root/tools/fixtures"}

if [ ! -d "$dir" ]; then
  echo "FAIL  $dir is not a folder"
  exit 1
fi

time_field='s/^( *"[A-Za-z]+": )1[0-9]{9}([0-9]{3})?(\.[0-9]+)?(,?)$/\1time\4/'
key='[Xx]-[Aa][Pp][Ii]-[Kk][Ee][Yy]'
masked_key="s/\"$key\": (\"\*\*\*\"|\"\"|null)//g; s/$key=\*\*\*//g"

# Prints one line per problem in the file $1, called $2.
scan() {
  if ! text=$(sed -E -e "$time_field" -e "$masked_key" "$1"); then
    echo "FAIL  $2: can't be read"
    return
  fi
  for line in $(printf '%s\n' "$text" | grep -noE '[0-9]{6,}' | grep -v ':000' | cut -d: -f1 | uniq); do
    echo "FAIL  $2:$line: a number of 6 or more digits that doesn't start with 000"
  done
  for line in $(printf '%s\n' "$text" | grep -nE "$key" | cut -d: -f1); do
    echo "FAIL  $2:$line: an x-api-key value"
  done
}

failed=0
# Without its manifest a recording would not be checked at all.
for engine in webjs noweb gows wpp; do
  if [ -d "$dir/$engine" ] && [ ! -f "$dir/$engine/manifest.json" ]; then
    echo "FAIL  $engine/ has no manifest.json: is this recording complete?"
    failed=1
  fi
done

folders=0
for manifest in "$dir"/*/manifest.json; do
  [ -f "$manifest" ] || continue
  folders=$((folders + 1))
  folder=${manifest%/manifest.json}
  if ! files=$(find "$folder" -type f); then
    echo "FAIL  ${folder#"$dir"/}/ can't be listed"
    failed=1
    continue
  fi
  problems=$(printf '%s\n' "$files" | sort | while IFS= read -r file; do
    scan "$file" "${file#"$dir"/}"
  done)
  if [ -n "$problems" ]; then
    printf '%s\n' "$problems"
    failed=1
  fi
done

if [ "$failed" -ne 0 ]; then
  echo "FAIL  recorded fixtures must be scrubbed: don't commit these files (docs/fixtures.md)"
  exit 1
fi
echo "OK    $folders recorder folder(s) under ${dir#"$root"/}, no real number or key"
