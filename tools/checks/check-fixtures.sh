#!/bin/sh
# Recorded fixtures hold no real phone number, LID or API key (spec M3-01, R5).
# Everything under tools/fixtures/ counts as recorded, at any depth, except:
# - generated/, a folder that Git ignores;
# - events/ and voice/, which are synthetic: they may hold the made-up numbers
#   of make_synthetic.py and nothing else. A folder in them that has a
#   manifest.json is a recording all the same;
# - README.md, and .DS_Store, which Git ignores.
#
# It doesn't trust the recorder's scrubber, and it is stricter than an id
# with an `@`: engines also write a number on its own ("user": "1202…").
# A recorded file fails on
# - a run of 6 or more digits that isn't a fake: 000 or more zeros and at most
#   5 other digits. The one exception is a Unix time between 2009 and 2033: a
#   JSON number, alone on its line, in a field that holds times, whatever the
#   case of its name (`Timestamp`);
# - 7 or more digits with only spaces, dots, dashes, brackets, `/`, `+`, `,`,
#   `_`, formatting marks or line breaks between them ("+1 202 555 0143"),
#   once fakes, zeros, list numbers, the version and the dates that the
#   recorder writes are left out;
# - any character but printable ASCII and 👍, which is all the scrubber writes:
#   a name in another script, other digits, a no-break space, binary data;
# - a `\u` escape, which the recorder never writes either;
# - an `x-api-key` with a value other than ***.
#
# Names count as well: a file or folder may have no number in its name, not
# even a spelled-out one, only ASCII, and no link may stand for either,
# because nobody would look at what it points to.
#
# Usage: check-fixtures.sh [DIR]   (default: tools/fixtures)
# POSIX sh; needs find, sed, grep, awk, tr, cut, sort, uniq and dirname. It prints
# the file and the line, never the value. Fails closed if anything can't be
# read.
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
# The same in any case, as the scrubber reads them: `[Tt][Ii]…`. POSIX sed has
# no flag for that.
any_case_time_fields=$(printf '%s\n' "$time_fields" | awk '{
  out = ""
  for (i = 1; i <= length($0); i++) {
    c = substr($0, i, 1)
    if (c ~ /[A-Za-z]/) out = out "[" toupper(c) tolower(c) "]"; else out = out c
  }
  print out
}')
seconds='1(2[3-9]|[3-9][0-9])[0-9]{7}'
time_field="s/^( *\"($any_case_time_fields)\": )$seconds([0-9]{3})?(\.[0-9]{1,6})?(,?)\$/\1time\6/"
key='[Xx]-[Aa][Pp][Ii]-[Kk][Ee][Yy]'
# `#`, not `/`: GNU and BSD sed read `\/` in brackets differently.
masked_key='s#"'"$key"'": ("\*\*\*"|""|null)##g; s#'"$key"'=\*\*\*([^A-Za-z0-9*%._~+/=\\-]|$)#\1#g'
# How the recorder writes a fake number, a message id's counter or hex: 000
# or more zeros, then a counter of up to 5 digits.
fake='0{3,}[0-9]{0,5}'
no_fakes="s/(^|[^0-9])$fake([^0-9]|\$)/\1\2/g"
# The version and dates in the manifest and the environment, and the date
# that stands for every other one.
no_dates='s/^( *"version": )"20[0-9]{2}\.[0-9]{1,2}\.[0-9]{1,3}"(,?)$/\1""\2/'
no_dates="$no_dates; "'s/^( *"captured": )"20[0-9]{2}-[0-9]{2}-[0-9]{2}"(,?)$/\1""\2/; s/2026-01-01T00:00:00Z//g'
# Zeros and `0.0` stand for any other number, and a list is numbered again.
no_zeros='s/(^|[^0-9.])0(\.0)?([^0-9.]|$)/\1\3/g'
no_list_numbers='s/(^|"|\\n)[0-9]{1,2}\. /\1/g'
thumbs_up=$(printf '\360\237\221\215')
# The made-up numbers of tools/fixtures/events/make_synthetic.py.
made_up='11111111111|22222222222|100000000000001|100000000000099|120363000000000001|86400000000000|1782874800|1784477333|1785553199'
no_made_up="s/(^|[^0-9])($made_up)([^0-9]|\$)/\1\3/g; s/0123456789abcdefghjkmnpqrstvwxyz//g"

# Reads lines, prints the numbers of those with a number that isn't fake.
numbers() {
  grep -anoE '[0-9]{6,}' | grep -vE ":$fake\$" | cut -d: -f1 | uniq
}

# The same for a list of paths, where a number can also be spelled out.
numbers_in_names() {
  tr -cd '0-9/\n' | numbers
}

# Prints the path $1 without `./`, and without what may not be printed.
shown() {
  if printf '%s\n' "$1" | grep -qE "$key"; then
    echo "(a name with an x-api-key)"
    return
  fi
  name=${1#./}
  if [ -n "$(printf '%s\n' "$name" | numbers_in_names)" ]; then
    name=$(printf '%s\n' "$name" | sed 's/[0-9]/#/g')
  fi
  printf '%s\n' "$name" | sed 's/[^ -~]/?/g'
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

# Prints one line per problem in the file $1, which is `recorded` or
# `synthetic` ($2).
scan() {
  if [ "$2" = synthetic ]; then
    # Twice, because a match takes the character after it.
    rules="$no_made_up; $no_made_up"
  else
    rules="s/$thumbs_up//g"
  fi
  if ! text=$(sed -E -e "$time_field" -e "$masked_key" -e "$rules" "$1" 2>/dev/null); then
    echo "FAIL  $(shown "$1"): can't be read"
    return
  fi
  for line in $(printf '%s\n' "$text" | numbers); do
    echo "FAIL  $(shown "$1"):$line: a number of 6 or more digits that isn't a fake"
  done
  for line in $(printf '%s\n' "$text" | grep -anE "$key" | cut -d: -f1); do
    echo "FAIL  $(shown "$1"):$line: an x-api-key value"
  done
  [ "$2" = recorded ] || return 0
  for line in $(printf '%s\n' "$text" | grep -anE '[^ -~]' | cut -d: -f1); do
    echo "FAIL  $(shown "$1"):$line: a character the recorder never writes (a name, other digits or binary data)"
  done
  for line in $(printf '%s\n' "$text" | grep -anE '\\u[0-9A-Fa-f]{4}' | cut -d: -f1); do
    echo "FAIL  $(shown "$1"):$line: a \\u escape, which the recorder never writes"
  done
  spelled=$(printf '%s\n' "$text" | sed -E -e "$no_fakes" -e "$no_fakes" -e "$no_dates" \
    -e "$no_zeros" -e "$no_zeros" -e "$no_list_numbers")
  joined='[0-9](([ .()/+,_*~-]|\\[nt])*[0-9]){6,}'
  for line in $(printf '%s\n' "$spelled" | grep -anE "$joined" | cut -d: -f1); do
    echo "FAIL  $(shown "$1"):$line: 7 or more digits with spaces or dashes between them"
  done
}

# Lists what `find` finds outside generated/. Its own messages would print
# names that nobody has checked yet.
list() {
  find . -path ./generated -type d -prune -o "$@" -print 2>/dev/null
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
  for line in $(printf '%s\n' "$all" | grep -anE '[^ -~]' | cut -d: -f1); do
    echo "FAIL  $(shown "$(printf '%s\n' "$all" | sed -n "${line}p")"): a character in the name that isn't ASCII"
  done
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
      ./README.md | ./.DS_Store | */.DS_Store) ;;
      ./events/* | ./voice/*)
        if in_recording "$path"; then
          scan "$path" recorded
        else
          scan "$path" synthetic
        fi
        ;;
      *) scan "$path" recorded ;;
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
