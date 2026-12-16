#!/bin/sh
# Recorded fixtures hold no real phone number, LID or API key (spec M3-01, R5).
# Everything under tools/fixtures/ counts as recorded, at any depth, except:
# - generated/, which Git ignores;
# - events/ and voice/, which are synthetic. A folder in them that has a
#   manifest.json is a recording all the same;
# - README.md.
#
# It doesn't trust the recorder's scrubber, and it is stricter than an id
# with an `@`: engines also write a number on its own ("user": "1202…").
# So any run of 6 or more digits that doesn't start with 000 fails. The one
# exception is a Unix time between 2009 and 2033: a JSON number, alone on its
# line, in a field that holds times. Any `x-api-key` with a value other than
# *** fails too.
#
# Names count as well: a file or folder may have no number in its name, not
# even a spelled-out one, and no link may stand for either, because nobody
# would look at what it points to.
#
# Usage: check-fixtures.sh [DIR]   (default: tools/fixtures)
# POSIX sh; needs find, sed, grep, tr and cut. It prints the file and the
# line, never the value. Fails closed if anything can't be read.
set -u
# Bytes, not characters: a file with broken UTF-8 is still checked.
LC_ALL=C
export LC_ALL
unset CDPATH
root=$(cd "$(dirname "$0")/../.." && pwd)
dir=${1:-"$root/tools/fixtures"}

if [ ! -d "$dir" ]; then
  echo "FAIL  $dir is not a folder"
  exit 1
fi
if ! cd "$dir" 2>/dev/null; then
  echo "FAIL  $dir can't be opened"
  exit 1
fi

# The fields where the scrubber keeps a time: TIMES in
# core/crates/waha-ws/src/recorder/scrub/allowed.rs. A test compares them.
time_fields='timestamp|timestampMs|messageTimestamp|conversationTimestamp|lastSeen|timeEnforcementEnds|cycleStart|cycleEnd'
seconds='1(2[3-9]|[3-9][0-9])[0-9]{7}'
time_field="s/^( *\"($time_fields)\": )$seconds([0-9]{3})?(\.[0-9]{1,6})?(,?)\$/\1time\6/"
key='[Xx]-[Aa][Pp][Ii]-[Kk][Ee][Yy]'
masked_key="s/\"$key\": (\"\*\*\*\"|\"\"|null)//g; s/$key=\*\*\*//g"

# Reads lines, prints the numbers of those with a number that isn't fake.
numbers() {
  grep -noE '[0-9]{6,}' | grep -v ':000' | cut -d: -f1 | uniq
}

# The same for a list of paths, where a number can also be spelled out.
numbers_in_names() {
  tr -d ' +.()_-' | numbers
}

# Prints the path $1 without `./`, and without what may not be printed.
shown() {
  if printf '%s\n' "$1" | grep -qE "$key"; then
    echo "(a name with an x-api-key)"
  elif [ -n "$(printf '%s\n' "$1" | numbers_in_names)" ]; then
    printf '%s\n' "${1#./}" | sed 's/[0-9]/#/g'
  else
    printf '%s\n' "${1#./}"
  fi
}

# Whether the path $1 is in a folder with a manifest.json, at any height.
in_recording() {
  parent=${1%/*}
  while [ "$parent" != . ]; do
    if [ -f "$parent/manifest.json" ]; then
      return 0
    fi
    parent=${parent%/*}
  done
  return 1
}

# Prints one line per problem in the file $1.
scan() {
  if ! text=$(sed -E -e "$time_field" -e "$masked_key" "$1" 2>/dev/null); then
    echo "FAIL  $(shown "$1"): can't be read"
    return
  fi
  for line in $(printf '%s\n' "$text" | numbers); do
    echo "FAIL  $(shown "$1"):$line: a number of 6 or more digits that doesn't start with 000"
  done
  for line in $(printf '%s\n' "$text" | grep -nE "$key" | cut -d: -f1); do
    echo "FAIL  $(shown "$1"):$line: an x-api-key value"
  done
}

# Lists what `find` finds outside generated/. Its own messages would print
# names that nobody has checked yet.
list() {
  find . -path ./generated -prune -o "$@" -print 2>/dev/null
}

if ! all=$(list -name '*') || ! files=$(list -type f) || ! folders=$(list -type d) ||
  ! others=$(list ! -type f ! -type d); then
  echo "FAIL  a folder under $dir can't be listed"
  exit 1
fi

# Functions, because bash 3.2 can't parse a `case` inside `$(…)`.
check_names() {
  for line in $(printf '%s\n' "$all" | numbers_in_names); do
    echo "FAIL  $(shown "$(printf '%s\n' "$all" | sed -n "${line}p")"): a number in the name"
  done
  if printf '%s\n' "$all" | grep -qE "$key"; then
    echo "FAIL  a file or folder has an x-api-key in its name"
  fi
}

check_links() {
  [ -n "$others" ] || return 0
  printf '%s\n' "$others" | while IFS= read -r path; do
    echo "FAIL  $(shown "$path"): a link or a special file, which can't be checked"
  done
}

# Without its manifest a recording is not complete.
check_manifests() {
  printf '%s\n' "$folders" | while IFS= read -r path; do
    case $path in
      ./events/webjs | ./events/noweb | ./events/gows | ./events/wpp) ;;
      */webjs | */noweb | */gows | */wpp)
        if [ ! -f "$path/manifest.json" ]; then
          echo "FAIL  $(shown "$path")/ has no manifest.json: is this recording complete?"
        fi
        ;;
    esac
  done
}

check_files() {
  [ -n "$files" ] || return 0
  printf '%s\n' "$files" | sort | while IFS= read -r path; do
    case $path in
      ./README.md) ;;
      ./events/* | ./voice/*) if in_recording "$path"; then scan "$path"; fi ;;
      *) scan "$path" ;;
    esac
  done
}

problems=$(check_names; check_links; check_manifests; check_files)
if [ -n "$problems" ]; then
  printf '%s\n' "$problems"
  echo "FAIL  recorded fixtures must be scrubbed: don't commit these files (docs/fixtures.md)"
  exit 1
fi
recordings=$(printf '%s\n' "$files" | grep -c '/manifest\.json$')
echo "OK    $recordings recorder folder(s) under ${dir#"$root"/}, no real number or key"
