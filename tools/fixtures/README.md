# Test fixtures

Shared test data for decode tests, the Phase 0 spikes and perf runs (spec P0-08, #9).

| Folder | What | How it's made |
|---|---|---|
| `events/` | WAHA event envelopes per engine: `<engine>/<event>/<case>.json` | `python3 tools/fixtures/events/make_synthetic.py`. Synthetic for now; sources in `events/MANIFEST.md` |
| `webjs/`, `noweb/`, `gows/` | Real payloads, scrubbed. **Not captured yet** | `just record-fixtures`, by the owner: see [`docs/fixtures.md`](../../docs/fixtures.md). `just check-fixtures` checks them |
| `voice/` | Ogg/Opus tones (1 s, 5 s, 30 s, 150 s) used as voice notes | `tools/fixtures/voice/make-tones.sh` (needs ffmpeg) |
| `generated/` | The 10k-message Arabic/English group chat: `tenk/messages.jsonl`, `chat.json`, `manifest.json`, `media/*.jpg`. **Git-ignored** | `just fixtures` |

The 10k chat is the same on every machine: the generator uses its own PRNG
(SplitMix64) and a fixed seed, and a test pins the sha256 of `messages.jsonl`.
Its voice notes point at the committed tones in `voice/`; images are drawn at
run time and reused on later runs.

To serve the chat from the mock: `just dev-mock --seed tenk`. It's chat
`120363000000000002@g.us` in session `default`.

Media URLs in the chat are paths on the mock. They name these files:

| URL | File |
|---|---|
| `/api/files/default/tenk/<name>.jpg` | `generated/tenk/media/<name>.jpg` |
| `/api/files/default/tenk/voice/tone-<n>s.ogg` | `voice/tone-<n>s.ogg` |

The mock serves `/api/files/…` like WAHA (spec M3-02, #65): a listing or
message fetch with `downloadMedia=true` (the default) creates the file, and it
returns 404 once `--files-lifetime` (180 s by default, `0` = never) has passed
on the mock clock. It needs the API key, in the `X-Api-Key` header or the
`x-api-key` query param. The bytes are stand-ins, not the files above: a small
rendered JPEG for `image/jpeg`, and a short text for every other type, so
voice notes fetched from the mock don't decode. The generated files are not
served from disk.

`just check-fixtures` treats every file and folder here as recorded, at any
depth, except `generated/` and `.DS_Store`, which Git ignores, and this file:
no real number in it or in its name, nothing but ASCII, and no links.
`events/` and `voice/` are checked more loosely, for numbers and keys, and may
hold only the made-up numbers that `make_synthetic.py` writes. A new folder of
synthetic data, or new made-up numbers, have to be named in
`tools/checks/check-fixtures.sh`.

Everything committed under `tools/fixtures/` stays under 1 MB.
