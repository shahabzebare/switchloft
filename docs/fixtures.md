# Recorded fixtures

Real payloads from WEBJS, NOWEB and GOWS servers, scrubbed of personal data, in `tools/fixtures/<engine>/` (spec M3-01, [#64](https://github.com/shahabzebare/switchloft/issues/64)). The read path (#67, #70, #79) is built against them.

**Status: nothing is captured yet.** The recorder and the checks are ready. The captures need the owner's servers and phones.

## What a capture holds

`just record-fixtures` writes these files. `<engine>` is `webjs`, `noweb` or `gows`.

| File | What |
|---|---|
| `<engine>/manifest.json` | Engine, WAHA version, tier and capture date. The date is moved back like the times (see below): it is not the day you recorded |
| `<engine>/events/<event>/<NNN>.json` | Whole event envelopes from `/ws`, at most 5 per event and message kind |
| `<engine>/rest/*.json` | With `--rest`: the chats overview, the messages of the newest direct chat and the newest group, that group and its members, contacts and LIDs, 20 items each |

Every file is scrubbed before it is written, and scrubbing is the default: a value stays only if the recorder knows both its field and its form. The rest becomes a placeholder:

| Placeholder | What it stands for |
|---|---|
| `00000000012@c.us`, `@000000000000003` | A phone number or LID. The same number is the same fake everywhere in one capture, so `@lid`/`@c.us` pairs and mentions still match |
| `textA lorem ipsum` | Text: a message, a name, a subject. Equal texts have equal placeholders. `*`, `_`, `~`, backticks, quotes, lists and mentions stay |
| `AAAAAAAAAAAAAAA00007` | A message id, as long as the real one |
| `textB.pdf` | A file name |
| `https://example.invalid/file` | A link |
| `AAAA`, `/9j/AAAA`, `00000000` | Base64, a JPEG in base64, hex |
| `0`, `0.0`, `"0.0"` | Any other number, coordinates included |
| `key-A` | An object key that the recorder doesn't take for a field name. The same key has the same placeholder everywhere in one capture |

**What stays as it was:**

- field names (see "Review before you commit" for what can pass for one), `true`, `false`, `null` and empty texts;
- WAHA's own words: event, engine, tier, ack, status and role names, the kind of a timelock or quota (any word in capitals there), the version and the platform;
- MIME types, which the sender's app sets, the extension of a file name, and engine `type` values with the numbers that go with them (up to 99,999);
- the form of an id (its suffix, its device number and how many digits it has) and of a text (its lines, formatting and number of words).

**What stays, but moved back:** times. The read path orders messages by them, so a capture keeps the numbers in these fields, in seconds or milliseconds: `timestamp`, `timestampMs`, `messageTimestamp`, `conversationTimestamp`, `lastSeen` (when a contact was last online) and `timeEnforcementEnds` (when a timelock ends). A time under any other name becomes `0`, for example WEBJS's `_data.t` or a group's `creation`. But the captures are public, and exact times next to a public group's activity could hint at who sent what. So:

- each run moves every time back by one random amount: from 400 days to just under 4,000 days (a little over a year to almost 11 years), in whole seconds. It is the same for every time in every file of the run, so the order of the messages and the gaps between them stay as they were. The date and the time of day don't;
- the recorder draws the amount from the operating system when it starts, and keeps it only in memory. No file, log line or message holds it. But it is one amount for the whole run, so whoever knows the real time of any one captured event (you, your helper, a member of the group) can work it out, and with it every real time;
- the capture date in `manifest.json` is moved the same way, so it is always more than a year before the day you recorded;
- a time that the move would put before 2009 becomes `0`. With the longest move, that is any time before mid-December 2019;
- the field names count in any case: GOWS's `Timestamp` is a time like `timestamp`;
- a time with more than 6 decimals is rounded to 6;
- a capping cycle's `cycleStart` and `cycleEnd` become `0`. A cycle starts and ends on calendar boundaries, such as midnight on the 1st of a month, so the gaps to it would give away the day and the time of every event;
- times written as text, such as `2026-12-16T23:17:05+03:00`, are not kept: they all become `2026-01-01T00:00:00Z`. That is later than every moved time, so don't compare the two kinds.

The gaps are real. Whoever knows when the messages of a chat were sent, for example in a public group, could still match a run of gaps against it.

Media is never downloaded.

## Before you start

- [ ] The server runs WAHA **2026.3.1 or newer**, and a real phone is paired.
- [ ] **WEBJS:** the session has `config.webjs.tagsEventsOn: true`. Without it there are no acks and no presence events.
- [ ] **NOWEB:** the session has `config.noweb.store.enabled: true`. Without it the REST calls return nothing.
  - **Set it before you scan the QR code, and don't change it afterwards.** A later change can lose chat history ([research](research/engines-config-infra.md), §2.5 and §9, item 20). The same goes for `store.fullSync`.
  - If the session you have was paired without the store, leave it as it is: create a new test session with the store on, and scan the QR code there.
- [ ] You have a second phone, or a helper, and a small test group with that phone in it. At least one member must show up as `@lid`.
- [ ] Optional but recommended: a **block list**, a text file with the phone numbers that must never appear, one per line. Put in your own number, the helper's and your family's. A file that contains one is not written.
  - Write each number **with its country code**: `+964 750 123 4567`, not `0750 123 4567`. It is then also found as it is dialled at home, if it has at least 7 digits without the country code, and with or without a digit that only some forms have, such as Brazil's mobile 9. A number written without its area code (`555-0143` for `+1 202 555 0143`) may not be found.
  - Keep it **outside this and every other Git repository**, for example in `~/switchloft-numbers.txt`. The recorder refuses a list inside one.

Use a session with as few private chats as you can: the recorder sees everything that arrives while it runs.

## Record

Run this once per engine, from the repository's root. The API key goes in an environment variable. Never put it in the command: the shell keeps commands in its history.

macOS and Linux:

```sh
read -rs WAHA_API_KEY && export WAHA_API_KEY    # paste the key, then press Enter; nothing is shown
just record-fixtures --server https://YOUR-SERVER --engine GOWS --session YOUR-SESSION --rest --block-list ~/switchloft-numbers.txt
unset WAHA_API_KEY                              # when all captures are done
```

Windows (Git Bash, the shell `just` needs): the same commands.

1. Wait for `connected`.
2. Do everything in the checklist below. Each saved file is listed as it is written.
3. Press Enter. With `--rest`, the recorder now fetches the REST responses.

`--session` keeps other sessions on the same server out of the capture. Leave it out to record every session.

A folder is recorded in one go, because only one run maps every number the same way. To record again, delete `tools/fixtures/<engine>/` first.

### Capture checklist

Do all of this while the recorder is connected. "Both chats" means the direct chat with the second phone and the test group.

From the second phone, in both chats:
- [ ] formatted text: `*bold* _italic_ ~strike~`, a code block, a quote and a list
- [ ] a message that mentions you, and in the group one that mentions an `@lid` member
- [ ] a reply to a message of yours
- [ ] an image with a caption
- [ ] a video
- [ ] a voice note
- [ ] a document
- [ ] a sticker
- [ ] a location
- [ ] a contact card (vCard)
- [ ] a link with a preview
- [ ] a poll with two or more options, with a vote from each phone; change one vote
- [ ] a reaction, then remove it
- [ ] edit a message
- [ ] delete a message for everyone

In the group:
- [ ] a member joins, or is added
- [ ] a member leaves, or is removed
- [ ] a member is made admin

From your own phone:
- [ ] send one text to each chat
- [ ] open the chat and read a message, so that acks arrive

## Review before you commit

The scrubber and the checks can't know what a person would recognise. Read every file before it is committed.

1. Run the check. CI runs it too. Its last line must say `OK` and count your recorder folders. It fails on a number of 6 or more digits that isn't a fake, on 7 or more digits with spaces, dashes or the like between them, on an `x-api-key` value, on `\u` escapes and on anything but ASCII and 👍, in every recorded file and in its name, and on any link. It can't tell a name in Latin letters from a word:

   ```sh
   just check-fixtures
   ```

   With `--out`, the recorder prints the command that checks that folder instead.
2. Look at all of it:

   ```sh
   git add --intent-to-add tools/fixtures/gows
   git diff tools/fixtures/gows
   ```
3. Read for:
   - names, words or numbers you recognise;
   - **object keys.** Field names are kept on purpose, and a person's name can look like one. Two kinds can stay: a name that is also a technical word (`Page`), and a name among mostly known fields that starts as they do, with a capital or without (`{"id": …, "name": …, "alice": …}`). In a map of its own, such as `{"Alice": 1}`, a name is replaced;
   - `type`, `mediaType`, `subtype` and `messageStubType`, in any case (`Type`): a value that looks like an enum name, such as `poll_creation`, is kept there;
   - `mimetype`: the sender's app sets it, so `application/x-alice` would stay;
   - `enforcementType`, `cappingStatus`, `mvStatus` and `oteStatus`: any word in capitals is kept there;
   - the **capture date** in `manifest.json`: it must be more than a year before the day you recorded. If it is that day, or close to it, the times were not moved: don't commit;
   - `lastSeen` and the other times: they are moved, but the gaps between them are real. Decide whether a contact's last time online, and the rhythm of a chat that others can see, may be public.
4. If you find something, don't commit the file. Open an issue that says **which field** it was, never the value.
5. Fill in the table below, and commit the folder.

## Where each engine keeps it

What the adapters need and no document describes. Fill in the path inside `payload._data` and the file that shows it, for example "`_data.…`, in `events/message.any/012.json`". If the field you need is called `key-A` there, the recorder doesn't know its name: add the words of the real name to `WORDS` in `core/crates/waha-ws/src/recorder/scrub/field_names.rs` (never a first name) and record again. In JSON inside a string only names made of known words stay, and in `metadata`, which you write yourself, no key stays. The captured values are placeholders; the table of placeholders above says what each one stands for. For `selectedOptions`, `textA` means the option's name, `00000000` a hex hash and `AAAA` a base64 hash.

| What | WEBJS | NOWEB | GOWS |
|---|---|---|---|
| Mentioned ids | not captured yet | not captured yet | not captured yet |
| Poll question | not captured yet | not captured yet | not captured yet |
| Poll options | not captured yet | not captured yet | not captured yet |
| Format of `selectedOptions` in `poll.vote` | not captured yet | not captured yet | not captured yet |
| What marks a sticker | not captured yet | not captured yet | not captured yet |
| What marks a system message | not captured yet | not captured yet | not captured yet |
| Video thumbnail | not captured yet | not captured yet | not captured yet |
