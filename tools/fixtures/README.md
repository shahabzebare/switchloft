# Test fixtures

Shared test data for decode tests, the Phase 0 spikes and perf runs (spec P0-08, #9).

| Folder | What | How it's made |
|---|---|---|
| `events/` | WAHA event envelopes per engine: `<engine>/<event>/<case>.json` | `python3 tools/fixtures/events/make_synthetic.py`. Synthetic for now; sources in `events/MANIFEST.md` |
| `voice/` | Ogg/Opus tones (1 s, 5 s, 30 s, 150 s) used as voice notes | `tools/fixtures/voice/make-tones.sh` (needs ffmpeg) |
| `generated/` | The 10k-message Arabic/English group chat: `tenk/messages.jsonl`, `chat.json`, `manifest.json`, `media/*.jpg`. **Git-ignored** | `just fixtures` |

The 10k chat is the same on every machine: the generator uses its own PRNG
(SplitMix64) and a fixed seed, and a test pins the sha256 of `messages.jsonl`.
Its voice notes point at the committed tones in `voice/`; images are drawn at
run time and reused on later runs.

To serve the chat from the mock: `just dev-mock --seed tenk`. It's chat
`120363000000000002@g.us` in session `default`.

Media URLs in the chat are paths on the mock, mapped to files like this:

| URL | File |
|---|---|
| `/api/files/default/tenk/<name>.jpg` | `generated/tenk/media/<name>.jpg` |
| `/api/files/default/tenk/voice/tone-<n>s.ogg` | `voice/tone-<n>s.ogg` |

The mock doesn't serve `/api/files` yet; that arrives with media serving (#75).

Everything committed under `tools/fixtures/` stays under 1 MB.
