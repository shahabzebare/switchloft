#!/bin/sh
# Self-test for check-fixtures.sh (spec M3-01, AC3): it must fail on every
# planted number and key, pass on scrubbed files and on folders that are not
# recordings, and fail closed. The folders are made in a temporary place:
# nothing that looks like a capture is committed. The numbers are US numbers
# from the 555-01xx range kept for fiction, and the docs' example ids.
# POSIX sh.
set -u
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d) || exit 1
trap 'rm -rf "$tmp"' EXIT
failed=0

# Makes a recorder folder with one clean event in $tmp/$1/gows.
folder() {
  mkdir -p "$tmp/$1/gows/events/message.any"
  printf '{\n  "captured": "2026-01-01",\n  "engine": "GOWS"\n}\n' > "$tmp/$1/gows/manifest.json"
  cat > "$tmp/$1/gows/events/message.any/001.json" <<'JSON'
{
  "id": "evt_00000000000000000000000001",
  "payload": {
    "body": "textA @000000000000001 +00000000001 lorem",
    "from": "00000000001@c.us",
    "id": "false_000000000000000001@g.us_AAAAAAAAAAAAAAA00001_000000000000001@lid",
    "jid": "00000000001:12@s.whatsapp.net",
    "oldGroup": "00000000001-0000000001@g.us",
    "timestamp": 1767225643
  },
  "reaction": {
    "timestamp": 1710481111.853123
  },
  "timestamp": 1767225643000,
  "X-Api-Key": "***",
  "url": "https://example.invalid/?x-api-key=***"
}
JSON
}

# Expects the check to fail on the folder $1, described as $2, and to say
# why without printing the planted text $3.
expect_fail() {
  out=$(sh "$here/check-fixtures.sh" "$tmp/$1" 2>&1)
  status=$?
  if [ "$status" -ne 1 ]; then
    echo "FAIL  check-fixtures exits $status on $2, expected 1"; failed=1
  elif [ -n "${3:-}" ] && printf '%s\n' "$out" | grep -qF -e "$3"; then
    echo "FAIL  check-fixtures prints the value it found ($2)"; failed=1
  else
    echo "OK    check-fixtures rejects $2"
  fi
}

expect_pass() {
  if out=$(sh "$here/check-fixtures.sh" "$tmp/$1" 2>&1); then
    echo "OK    check-fixtures passes $2"
  else
    echo "FAIL  check-fixtures rejects $2: $out"; failed=1
  fi
}

n=0
# Plants the line $2 in an otherwise clean folder and expects a failure that
# doesn't repeat $3.
plant() {
  n=$((n + 1))
  folder "plant-$n"
  printf '{\n%s\n}\n' "$2" > "$tmp/plant-$n/gows/events/message.any/002.json"
  expect_fail "plant-$n" "$1" "$3"
}

phone=12025550143
plant "a phone id" "  \"from\": \"$phone@c.us\"" "$phone"
plant "a device id" "  \"jid\": \"$phone:12@s.whatsapp.net\"," "$phone"
plant "a LID" '  "lid": "100000000000099@lid"' 100000000000099
plant "a group id" '  "chat": "120363000000000001@g.us"' 120363000000000001
plant "the second half of an old group id" '  "chat": "00000000001-1466943582@g.us"' 1466943582
plant "an id inside a message id" "  \"id\": \"false_$phone@c.us_AAAA\"" "$phone"
plant "an id with an unknown suffix" "  \"id\": \"$phone@hosted\"" "$phone"
plant "an id as an object key" "  \"$phone@c.us\": {}" "$phone"
plant "a mention" "  \"body\": \"textA @$phone lorem\"" "$phone"
plant "a mention of 6 digits" '  "body": "@123456"' 123456
plant "a number in text" "  \"body\": \"textA +$phone\"" "$phone"
plant "a number without a suffix" "  \"pn\": \"$phone\"" "$phone"
plant "a JSON number" "  \"user\": $phone," "$phone"
plant "a JSON number in a list" "    $phone" "$phone"
plant "a number of 10 digits like a time, in another field" '  "user": 1712345678,' 1712345678
plant "a number of 13 digits like a time, in another field" '  "phone": 1712345678901' 1712345678901
plant "a time field with a number that is no time" '  "timestamp": 1202555014,' 1202555014
plant "a time field with a long fraction" '  "timestamp": 1767225643.2025550143' 2025550143
plant "a time field written as text" '  "timestamp": "1767225643"' 1767225643
plant "a number after two zeros" "  \"from\": \"00$phone@c.us\"" "$phone"
plant "two numbers, the first one fake" "  \"body\": \"@00000000001 @$phone\"" "$phone"
plant "an API key field" '  "x-api-key": "s3cr3t"' s3cr3t
plant "an API key header" '  "headers": "X-Api-Key: s3cr3t"' s3cr3t
plant "an API key in a URL" '  "url": "https://example.invalid/?x-api-key=s3cr3t"' s3cr3t
plant "an encoded API key" '  "url": "https://example.invalid/?x-api-key%3Ds3cr3t"' s3cr3t

folder manifest
printf '{\n  "engine": "%s"\n}\n' "$phone" > "$tmp/manifest/gows/manifest.json"
expect_fail manifest "a number in the manifest" "$phone"
folder other-file
printf 'call %s\n' "$phone" > "$tmp/other-file/gows/my notes.txt"
expect_fail other-file "a number in a file that isn't JSON" "$phone"

# Names are public too.
folder name-file
: > "$tmp/name-file/gows/rest $phone.json"
expect_fail name-file "a number in a file name" "$phone"
folder name-spelled
: > "$tmp/name-spelled/gows/+1 (202) 555-0143.vcf"
expect_fail name-spelled "a spelled-out number in a file name" 555
folder name-folder
mkdir "$tmp/name-folder/gows/events/$phone"
expect_fail name-folder "a number in a folder name" "$phone"
folder name-and-content
printf '{ "from": "%s@c.us" }\n' "$phone" > "$tmp/name-and-content/gows/$phone.json"
expect_fail name-and-content "a number in a file and in its name" "$phone"
folder name-key
: > "$tmp/name-key/gows/x-api-key=s3cr3t.json"
expect_fail name-key "an API key in a file name" s3cr3t

# A recording is found wherever it is. Writes one with a number to $tmp/$1.
leak() {
  mkdir -p "$(dirname "$tmp/$1")"
  printf '{ "from": "%s@c.us" }\n' "$phone" > "$tmp/$1"
}
folder deep/old
leak deep/old/gows/events/message.any/002.json
expect_fail deep "a capture in a deeper folder" "$phone"
mkdir -p "$tmp/deep-no-manifest/old/gows/events"
expect_fail deep-no-manifest "a deeper engine folder without a manifest"
folder in-synthetic/events
mv "$tmp/in-synthetic/events/gows" "$tmp/in-synthetic/events/today"
leak in-synthetic/events/today/002.json
expect_fail in-synthetic "a capture among the synthetic fixtures" "$phone"
leak loose/copy/message.any/001.json
expect_fail loose "a folder copied out of a capture" "$phone"
leak hidden/.old/001.json
expect_fail hidden "a number in a hidden folder" "$phone"

# Links: nobody looks at what they point to, so there may be none. Expects a
# failure because $tmp/$1 links to $2.
link() {
  ln -s "$2" "$tmp/$1" 2>/dev/null
  if [ -L "$tmp/$1" ]; then
    expect_fail "${1%%/*}" "$3"
  else
    echo "SKIP  $3: no symbolic links here"
  fi
}
leak elsewhere.json
folder elsewhere
folder link-file
link link-file/gows/linked.json "$tmp/elsewhere.json" "a linked file"
folder link-folder
link link-folder/gows/rest "$tmp/elsewhere" "a linked folder"
mkdir "$tmp/link-engine"
link link-engine/gows "$tmp/elsewhere/gows" "a linked engine folder"
folder link-dangling
link link-dangling/gows/rest.json /does/not/exist "a link to nothing"

# Expects a failure because $tmp/$1 has the mode $2, then puts it back.
unreadable() {
  chmod "$2" "$tmp/$1"
  if ls "$tmp/$1/" > /dev/null 2>&1 || cat "$tmp/$1" > /dev/null 2>&1; then
    echo "SKIP  $3: this user can read everything"
  else
    expect_fail "${1%%/*}" "$3"
  fi
  chmod 755 "$tmp/$1"
}
folder closed
unreadable closed 000 "a fixtures folder that can't be opened"
folder closed-list
unreadable closed-list 311 "a fixtures folder that can't be listed"
folder closed-engine
unreadable closed-engine/gows 000 "an engine folder that can't be opened"
folder closed-events
unreadable closed-events/gows/events 000 "a folder of a capture that can't be opened"
folder closed-file
unreadable closed-file/gows/manifest.json 000 "a file that can't be read"

folder no-manifest
rm "$tmp/no-manifest/gows/manifest.json"
expect_fail no-manifest "an engine folder without a manifest"
expect_fail does-not-exist "a missing folder"

folder clean
expect_pass clean "a scrubbed folder"
# Not recordings: the synthetic fixtures and the generated 10k chat.
mkdir -p "$tmp/clean/events/gows" "$tmp/clean/generated/tenk"
printf '{ "from": "11111111111@c.us" }\n' > "$tmp/clean/events/gows/text.json"
printf '{ "chat": "120363000000000002@g.us" }\n' > "$tmp/clean/generated/tenk/manifest.json"
expect_pass clean "folders that are not recordings"
folder clean-deep/old
expect_pass clean-deep "a scrubbed capture in a deeper folder"
mkdir "$tmp/empty"
expect_pass empty "a folder with no recording"

exit "$failed"
