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
  printf '{\n  "captured": "2026-12-19",\n  "engine": "GOWS",\n  "version": "2026.11.1"\n}\n' \
    > "$tmp/$1/gows/manifest.json"
  cat > "$tmp/$1/gows/events/message.any/001.json" <<'JSON'
{
  "id": "evt_00000000000000000000000001",
  "payload": {
    "body": "textA @000000000000001 +00000000001 lorem\\n1. ipsum *dolor* 👍",
    "caption": "textB 00000000001 00000000002 00000000003",
    "edited": "2026-01-01T00:00:00Z",
    "location": { "latitude": 0.0, "longitude": "0.0" },
    "media": { "mimetype": "video/3gpp", "url": "https://example.invalid/file" },
    "messageId": "AAAAAAAAAAAAAAA12345",
    "params": "[0.0,0.0,0.0,0.0,{\\"id\\":\\"00000000001@c.us\\",\\"n\\":0},\\"x\\"]",
    "list": "textC\\n1. \\n2. \\n3. \\n4. \\n5. \\n6. \\n7. \\n8. ",
    "next": "https://example.invalid/?x-api-key=***&page=2",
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
plant "a time field in capitals with a number that is no time" '  "Timestamp": 1202555014,' 1202555014
plant "a capping cycle's time, which would give away the calendar" '  "cycleStart": 1782874800,' 1782874800
plant "a time field with a long fraction" '  "timestamp": 1767225643.2025550143' 2025550143
plant "a time field written as text" '  "timestamp": "1767225643"' 1767225643
plant "a spelled-out number" '  "body": "call +1 202 555 0143"' "555 0143"
plant "a number without its area code" '  "body": "textA 555-0143"' "555-0143"
plant "Arabic digits" '  "body": "١٢٠٢٥٥٥٠١٤٣"' "١٢٠٢"
plant "a name in Arabic" '  "name": "ليلى"' "ليلى"
plant "an accented name" '  "name": "Zoë"' "Zoë"
plant "a no-break space" '  "body": "textA lorem"' ""
plant "a key behind stars" '  "url": "https://example.invalid/?x-api-key=***s3cr3t"' s3cr3t
plant "a name in \\u escapes" '  "pushName": "\u0644\u064a\u0644\u0649",' '\u0644'
plant "Arabic digits in \\u escapes" '  "body": "\u0661\u0662\u0660\u0662\u0665\u0665\u0665\u0660\u0661\u0664\u0663"' '\u0661'
plant "a key name in \\u escapes" '  "url": "https://example.invalid/?x\u002dapi\u002dkey=s3cr3t"' s3cr3t
plant "a number with commas" '  "body": "textA 202,555,0143"' "202,555"
plant "a number with underscores" '  "body": "textA 202_555_0143"' "202_555"
plant "a number over three lines" '  "body": "textA 202\n555\n0143"' "0143"
plant "a number between formatting marks" '  "body": "textA *202* ~555~ 0143"' "0143"
plant "a backslash behind the stars" '  "note": "x-api-key=***\\s3cr3t"' s3cr3t
plant "a number as the version" '  "version": "1-202-555-0143"' 555-0143
plant "a number as the date" '  "captured": "1202-555-0143"' 555-0143
plant "a number behind 000" "  \"from\": \"000$phone@c.us\"" "$phone"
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
folder name-arabic
: > "$tmp/name-arabic/gows/ليلى.json"
expect_fail name-arabic "a name in another script" "ليلى"
folder name-commas
: > "$tmp/name-commas/gows/+1,202,555,0143.vcf"
expect_fail name-commas "a number with commas in a file name" 555
folder name-newline
nl=$(printf '\n_')
nl=${nl%_}
: > "$tmp/name-newline/gows/a${nl}b.json"
expect_fail name-newline "a line break in a file name"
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
folder binary
printf '\377\330\377\340\000\020JFIF\000' > "$tmp/binary/gows/photo.jpg"
expect_fail binary "a binary file in a capture"
# The synthetic folders hold their own made-up numbers only.
leak in-events/events/gows/message.any/real.json
expect_fail in-events "a real payload among the synthetic fixtures" "$phone"
leak in-voice/voice/notes.json
expect_fail in-voice "a real payload among the voice notes" "$phone"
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
mkdir -p "$tmp/link-generated" "$tmp/elsewhere-generated"
link link-generated/generated "$tmp/elsewhere-generated" "a link called generated"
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
# Time fields count in any case, as in the scrubber: GOWS writes `Timestamp`.
folder clean-case
printf '{\n  "Timestamp": 1767225643,\n  "TIMESTAMP": 1767225643000,\n  "LastSeen": 1767225643.5,\n  "MessageTimestamp": 1767225643\n}\n' \
  > "$tmp/clean-case/gows/events/message.any/002.json"
expect_pass clean-case "times under field names in another case"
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
