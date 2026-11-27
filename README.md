<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="brand/logo/switchloft-logo-dark.svg">
    <img src="brand/logo/switchloft-logo.svg" width="380" alt="Switchloft">
  </picture>
</p>

<p align="center"><b>All your sessions under one roof.</b><br>
A fast, open-source desktop client for <a href="https://waha.devlike.pro/">WAHA</a>, the WhatsApp HTTP API.</p>

---

> **Status: pre-alpha.** The plan is done and Phase 0 (spike and foundations) has started. Nothing is ready to install yet.

## What it is

Switchloft connects to one or more WAHA servers and gives you:

- **A real messenger:** one unified inbox across every session and server, with fast history, search and media.
- **A better session manager:** every session state explained, with QR, phone-code and passkey pairing.
- **An ops console:** webhooks, API keys, live events, server health and capability awareness.

Switchloft is built to be light and fast. It paints your inbox from a local cache, then syncs in the background, and it never polls.

## How it's built

| Part | Technology |
|---|---|
| Interface | Flutter (one renderer on Windows, macOS and Linux; no webview) |
| Core | Rust: networking, sync, SQLite storage, full-text search, media and voice |
| Bridge | flutter_rust_bridge |

API keys live in your OS keychain and never leave the Rust core.

## Roadmap

| Milestone | Release |
|---|---|
| Phase 0: spike and foundations | go/no-go gate |
| M1: core foundations | internal |
| M2: sessions and pairing | **v0.1** "Manage" preview |
| M3: inbox read path | |
| M4: send path | **v0.2** |
| M5: desktop polish | **v0.3** = MVP |
| M6–M9: people, updates, rich messaging, ops | **v1.0** |

Every task is a spec issue. See the [milestones](../../milestones) for progress.

## Documentation

- [Implementation plan](docs/IMPLEMENTATION_PLAN.md): architecture, decisions, milestones and risks
- [Research notes](docs/research/): what WAHA offers and its limits, per area
- [Brand guide](brand/README.md): logo, colors, type and usage rules

## Contributing

Work is spec-driven:
- Each GitHub issue labelled `spec` is the specification for one pull request.
- A pull request closes its issue and ticks off the issue's acceptance criteria with evidence.
- Reviewers check pull requests against the spec.
- To change scope, update the spec first.

Setup instructions will be in `CONTRIBUTING.md`.

## License

[Apache-2.0](LICENSE)

## Disclaimer

Switchloft is an independent open-source project. It is not affiliated with, endorsed by or sponsored by WhatsApp, Meta or devlike.pro. WhatsApp is a trademark of Meta Platforms, Inc. WAHA is an unofficial API, and WhatsApp may restrict accounts that use it.
