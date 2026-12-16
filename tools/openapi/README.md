# Pinned WAHA OpenAPI document

`2026.10.1.json` is the OpenAPI 3.1 document of WAHA 2026.10.1, the version the research and the plan are based on. It is WAHA's own file, byte for byte. Never edit it.

| | |
|---|---|
| `info.version` | `2026.10.1` |
| Source | <https://raw.githubusercontent.com/devlikeapro/waha-docs/9b9300445eb1943dcf63cdd7b5ab055f59aae009/static/swagger/openapi.json> |
| Downloaded | 2026-12-15, with a plain unauthenticated request |
| Git blob in that repository | `918c504b71260ea430f9f858000b743bf6b69064` |
| License | Apache-2.0: WAHA's server generates the document, and [WAHA 2026.10.1](https://github.com/devlikeapro/waha/blob/2026.10.1/LICENSE) has that license. The docs repository's own `LICENSE` is the MIT text of its site template. See `NOTICE` |

SHA-256, as `shasum -a 256 2026.10.1.json` prints it:

```
bde2b018c5f6f388234105d8bae6bcb1be3dca4b52ad17599836fd52879b2517  2026.10.1.json
```

WAHA publishes the document at <https://waha.devlike.pro/swagger/openapi.json>, but only for its newest version: on 2026-12-15 that was 2026.11.1. [`devlikeapro/waha-docs`](https://github.com/devlikeapro/waha-docs) is the source of that site and keeps the older ones. The commit in the link, `10.1` of 2026-10-28, held the published file until 2026-12-02, which covers the research date (2026-11-26).

## The contract test

`cargo test -p switchloft-core --test contract` runs with every `cargo test`, without a network. It fails when:

- `waha-api` uses a path, method or query param that the document doesn't have, or sends a field that the request schema lacks;
- a request can leave out a field that the schema requires;
- a response, event payload or envelope model has a field that isn't an `Option` and that the schema lacks;
- the schema of an answer has fields, but the endpoint lists no model for it.

It compares the lists in the code: `waha_api::ENDPOINTS`, which every request is built from, and `waha_ws::EVENT_MODELS`. `cargo test -p waha-api --test endpoints` checks that `ENDPOINTS` is what the endpoint functions really send and decode.

When it fails, check the research first. If the code is wrong, fix it. If it is right, add the gap to `contract-exceptions.toml` with a reason and the research section. An entry that no longer matches a gap fails the test too, so remove it.

## When WAHA changes

`just contract-diff <old.json> <new.json>` shows which endpoints and events we use changed between two documents, and what changed for them. It exits with 1 when there are any. Descriptions and examples don't count. `--full <file>` also writes every change to a file.

[`nightly-contract.yml`](../../.github/workflows/nightly-contract.yml) runs it every night against the document on WAHA's site, and fails when something we use changed. Run it by hand from *Actions → Nightly contract* to compare another URL.

To move to a newer version:

1. Download the document as WAHA publishes it. Don't edit it.
2. Put it here as `<version>.json` instead of the old one, and update the table and the SHA-256 above, its row in `NOTICE`, `PINNED_VERSION` in `core/crates/switchloft-core/tests/contract.rs`, and `PINNED` in `nightly-contract.yml`.
3. Run the contract test, then fix the code or the exceptions.
