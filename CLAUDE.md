# CLAUDE.md

Guidance for Claude Code and other AI agents working in this repository. Humans: see [CONTRIBUTING.md](CONTRIBUTING.md).

**Switchloft** is a fast, open-source desktop client for [WAHA](https://waha.devlike.pro/) (WhatsApp HTTP API): a Flutter UI on a Rust core, connected by flutter_rust_bridge.

| Source | Use it for |
|---|---|
| [`docs/IMPLEMENTATION_PLAN.md`](docs/IMPLEMENTATION_PLAN.md) ("the plan") | Architecture, decisions, pinned versions, milestones |
| [`docs/research/`](docs/research/) | What WAHA actually does: endpoints, payloads, engine differences, limits |
| [`brand/README.md`](brand/README.md) | Name, colors, fonts, icon rules |
| GitHub issues labelled `spec` | The specification for each task |

## Golden rules

1. **Spec first.** Every change implements a GitHub issue labelled `spec`, and one issue is one pull request.
   - Read the whole issue (requirements, acceptance criteria, design notes, out of scope) and its dependencies before writing code.
   - Build what the spec says, no more.
   - If the spec is wrong or incomplete, comment on the issue and record the deviation in the PR. Don't silently widen or narrow scope.
2. **Never guess WAHA behaviour.** Check endpoints, fields, event names, status codes and version gates in `docs/research/` or the plan. If they don't settle it, ask the owner or list it as an open question.
3. **Never merge pull requests, and never push to `main`.** The owner and the reviewer merge.
4. **Keep the queue small.** Stop starting new tasks while three or more of your PRs are waiting for review, unless the owner says otherwise.
5. **Report honestly.** Tick an acceptance criterion only with real evidence: a test name, CI job, command output or screenshot. Mark anything unverified as pending.

## Architecture rules (plan §2, enforced in review)

1. Rust and SQLite are the source of truth. Dart holds view state only.
2. Secrets never cross the bridge. API keys live in the OS keychain and are used only in Rust. Dart refers to servers by ID.
3. The UI never calls WAHA directly. Every request goes through the core.
4. Offline first: paint from SQLite, then sync in the background.
5. Capability-gated UI: ask the core `can(action)` first. Hide or explain unsupported actions; never let them fail.
6. Media by file path: Rust downloads into the cache, and Flutter shows local files. No keys in URLs.
7. No polling. Live state comes from the WebSocket. REST is for paging, gap-fill and actions.
8. `switchloft-core` has no UI dependency.

**Crate direction:**
- `bridge → core → {api, ws, store, media, voice, sys} → waha-types`;
- `waha-mock → waha-types`;
- nothing depends on `switchloft-bridge`.

`just check-deps` enforces this. To add an edge, change the table in `tools/checks/check-deps.sh` first, and say why in the PR.

## Repository map

```
core/                 Cargo workspace (Rust)
  crates/waha-*       WAHA protocol: types, REST client, WebSocket, mock server
  crates/switchloft-* the app: store, media, voice, sys, core, bridge
app/                  Flutter desktop app (macOS, Windows, Linux)
  lib/src/rust/       generated bindings: never edit by hand
tools/                toolchain checks, fixtures, perf scripts, OpenAPI pin
docs/                 plan and research
brand/                logo, icons, brand rules
```

## Commands

```sh
just setup       # check tools and versions (installs nothing)
just fmt         # format Rust and Dart
just lint        # cargo fmt --check, clippy -D warnings, dart format check, flutter analyze
just test        # cargo test + flutter test + the CI script tests (just test-ci)
just check-deps  # crate dependency direction
just codegen     # regenerate flutter_rust_bridge bindings after changing the bridge API
just dev-mock    # mock WAHA server for UI work (`just dev-mock --seed tenk` adds the 10k chat)
just fixtures    # generate the 10k-message test chat into tools/fixtures/generated/
just run         # run the app on this OS
```

Before every commit: run `just fmt`, `just lint`, `just test` and `just check-deps`. All must pass with zero warnings.

**Pull request CI has no macOS job.** It runs Linux and Windows; pushes to `main` and manual runs add macOS. This dev machine is a Mac, so run `just lint` and `just test` here before every push, and say so in the pull request under "How it was tested". For a change that could break only on macOS, also start a manual run of the full matrix: `gh workflow run ci.yml --ref <branch>`, or *Actions → CI → Run workflow*.

### This dev machine (macOS arm64)
- Load the toolchains in each shell: `. ~/.cargo/env`, plus `~/development/flutter/bin` on `PATH`.
- crates.io and static.rust-lang.org are blocked on this network. Rust and crates come from the USTC mirror, configured in `~/.cargo/config.toml` and `~/.zshenv`.
  - Never copy the mirror into the repo.
  - CI uses the official crates.io and verifies `Cargo.lock` checksums.
- **Xcode builds** (`flutter build macos`, `flutter test integration_test -d macos`, `flutter drive -d macos`) can fail with `build.db: disk I/O error`. It hasn't been seen in CI.
  - In Claude Code's sandbox they fail at the very end, even though the app was built. Run them with the sandbox disabled.
  - With the sandbox disabled, they still sometimes fail the same way, at the start or at the end of a build. The likely cause: the repo is under `~/Desktop`, which this Mac syncs to iCloud Drive (every file there has a second hard link), and SQLite databases don't cope with that. While P0-10 was built it happened four times. Deleting `app/build/macos/Build/Intermediates.noindex/XCBuildData` (only Xcode's build database) and building again fixed it three times; a long profile build failed again even so. Building from a git worktree outside `~/Desktop` (for example in `/tmp`, with any git-ignored inputs such as generated fixtures copied in) worked both times it was tried. The lasting fix is to keep the repo outside iCloud-synced folders.

## Workflow for a task

1. Read the issue: `mcp__github__issue_read`, or `gh issue view N`.
2. Branch from `main`, named `<task-key>/<slug>`, for example `p0-07/waha-mock`.
   - If a dependency's PR isn't merged yet, branch from that PR's branch instead (a stacked PR).
   - Set the PR base to that branch, and say so at the top of the PR.
3. Work test-first (see "Test-driven development" below), following the spec's test plan.
4. Run the four `just` checks above. For Rust changes, also run the review below.
5. Commit with Conventional Commits, scoped by area:
   - format: `feat(core): …`, `fix(app): …`, `chore(ci): …`;
   - include `Refs #N` in the body.
6. Open the PR from the template:
   - title `<type>(<scope>): <summary> (<TASK-KEY>)`;
   - `Closes #N` in the body;
   - every acceptance criterion copied and ticked, with its evidence;
   - a "Deviations from the spec" section;
   - a "Screenshots" section:
     - for a UI change, the app window only (`screencapture -o -l <window id>`, never the whole desktop), with mock data, light and dark, plus RTL where text or layout changed;
     - for a change with no UI, a screenshot of something visible, or a labelled real-output example;
     - the repo is private and the API can't upload attachments, so commit the images to the `pr-assets` branch (never merged) and link them by commit SHA: `https://github.com/shahabzebare/switchloft/blob/<sha>/<path>.png?raw=true`.
7. Set the issue's label to `status:in-review`. Add `blocked` and say why if you're waiting on the owner.
8. Wait for the Claude review in CI, then follow "The review loop" below until it passes.

## Test-driven development

Work in red, green, refactor cycles, one requirement or acceptance criterion at a time:

1. **Red:** write a test for the next requirement, run it, and watch it fail for the right reason (not a compile error or a typo).
2. **Green:** write the least code that makes it pass.
3. **Refactor:** clean up with all tests still green. Then take the next requirement.

Rules:
- **Every requirement gets at least one test** that would fail without the change. Name tests after the behaviour, for example `ack_never_moves_backwards`.
- **Bugs and review findings start with a failing test** that reproduces them, then the fix.
- **Commit the tests first.** Commit the failing test (`test(scope): …`) before the change that makes it pass, or show the red run in the PR under "How it was tested".
- **Pick the right level of test:**
  - Rust: unit tests next to the code, then integration tests against `waha-mock`.
  - Payload decoding: `insta` snapshots on real fixtures.
  - Parsers and IDs: `proptest`.
  - Flutter: widget tests for behaviour, golden tests for looks.
- **Exceptions** are only for files with no behaviour (docs, config, generated code) and Phase 0 spikes, which may prototype first. Say so in the PR and add the tests before the task closes.

## The review loop

Every non-draft PR is reviewed by Claude in CI (`.github/workflows/claude-pr-review.yml`).
- The review posts one comment with a verdict: ✅ safe, ⚠️ fixes or ⛔ blocked.
- It sets the required **`Claude review`** status check, and moves the labels `ready for review` → `changes requested` or `ready for owner`.

**A PR is never merged unless the `Claude review` check is green and the owner approves.** You never merge, even when the check is green.

When the verdict is ⚠️ or ⛔:
1. Read the review comment: `gh pr view N --comments`.
2. Fix every 🔴, 🟠 and 🟡 item test-first: a failing test that shows the problem, then the fix.
3. Answer every ❓ question, in the PR or by updating the spec.
4. Push to the same branch. The review runs again on the new commit.
5. Reply in the PR with what you fixed, one line per finding with the commit.
6. Repeat until ✅. Leave the 💡 Low items for the owner unless they're trivial.

If you disagree with a finding, don't ignore it. Reply with the evidence (code, spec, plan or research) and let the owner decide.

For stacked PRs, rebase onto the updated base branch with `--force-with-lease`, and only on your own branches.

## Review before committing Rust changes

This follows the setup in Anthropic's own Rust project, [anthropics/buffa](https://github.com/anthropics/buffa).

Before committing any change under `core/`, run the **`rust-code-reviewer`** subagent ([`.claude/agents/rust-code-reviewer.md`](.claude/agents/rust-code-reviewer.md)) on the branch diff. Give it the issue number, so it also checks the change against the spec.
- Fix every **Critical**, **High** and **Medium** finding before committing.
- List the **Low** findings in the PR under "Reviewer notes" for the owner to decide.
- In the PR, say that the review ran and how many findings were fixed.

## Rust practices

**Style and safety**
- Edition 2024, stable toolchain.
- `rustfmt` defaults; `clippy -D warnings` must be clean.
- `unsafe` is forbidden workspace-wide. An exception needs a crate-level `#[allow]`, a `// SAFETY:` comment, and a reason in the PR.
- Make items `pub(crate)` by default. Every `pub` item gets a doc comment.

**Errors**
- Library crates define `thiserror` enums, one per crate or per module. No `anyhow` in libraries.
- No `unwrap()` or `expect()` outside tests. The only exception is a proven invariant, with an `expect("why this can't fail")`.
- Never panic across the bridge. Map errors to a typed error DTO.

**Types**
- Make invalid states unrepresentable. Use newtypes for IDs (`ServerId`, `SessionKey`, `ChatId`, `MessageId`), and parse at the boundary, not deeper in.
- WAHA payloads:
  - `serde` with `rename_all = "camelCase"` as WAHA uses it;
  - `#[serde(default)]` and `Option` for fields that may be missing;
  - an `Unknown(serde_json::Value)` fallback on event and status enums;
  - engine-specific blobs (`_data`) kept as `serde_json::Value`.
- Decoding must never fail on new or extra WAHA fields.

**Async (Tokio)**
- Never block the runtime. Use the store's writer task or `spawn_blocking` for blocking or CPU-heavy work.
- Never hold a `std::sync::Mutex` guard across `.await`.
- Prefer bounded channels, and use message passing over shared locks.
- Every network call has a timeout. Retry only idempotent requests, with backoff and jitter (`backon`).
- Make work inside `select!` cancellation-safe.

**Secrets**
- Wrap API keys in a type whose `Debug` and `Display` print `***`.
- Scrub `X-Api-Key` and `x-api-key=` from every log line and error.
- Keys never go into the DB, DTOs, URLs shown to users, or panics.

**Logging**
- `tracing` with structured fields and spans per server and session.
- No message content or phone numbers at `info` or above.

**Dependencies**
- Add crates only when the spec needs them.
- Pin the exact version in `[workspace.dependencies]`, matching plan §4.1, and update that table.
- Use `default-features = false` with only the features you need. Use rustls, never native-tls.
- Add a row to `NOTICE`.

**Tests**
- Unit tests sit next to the code.
- Integration tests run against `waha-mock`: no real network, no real phones.
- `insta` snapshots for payload decoding; `proptest` for parsers and ID canonicalization.
- No `sleep` in tests. Use `tokio::time::pause` and a deterministic clock.

**Performance**
- Batch DB writes (≤ 16 ms or 500 rows), cache prepared statements, and index every query path.
- Don't clone big payloads.
- Coalesce UI events per key: 16 ms visible, 250 ms hidden.
- Measure before optimizing. The budgets are in plan §1.

## Flutter and Dart practices

**Structure**
- Dart 3.14, Flutter 3.50.1, strict analysis options, `dart format`.
- Feature-first folders: `lib/features/<name>/{data,state,ui}`.
  - `data` wraps bridge calls;
  - `state` holds Riverpod 3 notifiers (with codegen, `family` by session or chat);
  - `ui` holds widgets.
- Shared code goes in `lib/core/` (theme, tokens, l10n, routing, widgets) and `lib/platform/` (tray, window, notifications, hotkeys).

**State**
- Dart never stores history or secrets: lists hold IDs plus an LRU of DTOs.
- One `UiEventDispatcher` routes bridge events to notifiers by key.
- Handle loading and error states explicitly (`AsyncValue`). Cancel subscriptions in `dispose`.
- Never use a `BuildContext` after an `await` without checking `mounted`.

**Widgets**
- Keep widgets small, with `const` constructors.
- Lists use `ListView.builder` or slivers, keyed by stable IDs.
- No I/O or heavy work in `build`. Use `select` to avoid rebuild storms.

**RTL**
- Arabic is a launch language.
- Use `EdgeInsetsDirectional`, `AlignmentDirectional` and `start`/`end` only, never `left`/`right`.
- Mirror directional icons.
- Bubble text direction comes from the first strong character.

**Strings**
- No hard-coded user-facing strings. Add every string to `app_en.arb` and `app_ar.arb`, with a description.
- "Switchloft" is never translated.

**Theme**
- Use design tokens only, no raw colors in widgets.
- The palette is WhatsApp-style green. The rules, including the app icon rule, are in `brand/README.md`.
- Text must meet WCAG AA contrast.

**Accessibility and keyboard**
- `Semantics` on bubbles, chips and buttons.
- Visible focus rings and focus traversal groups.
- Every action reachable through `Shortcuts`/`Actions`.

**Media**
- Use `Image.file` with `cacheWidth` and local paths from the core. Never network images.

**Generated code**
- Don't edit `lib/src/rust/` or `*.g.dart`. Change the source and run `just codegen`. Commit the generated output.

**Tests**
- Widget tests; golden tests in {light, dark} × {LTR, RTL}, rendered on Linux in CI.
- `integration_test` runs against `waha-mock`.
- Use `debugPrint` or a logger, never `print`.

## WAHA pitfalls (from `docs/research/`)

- **`PUT /api/sessions/{s}` replaces the whole config.** Always read, merge and write, with a `config_hash` check, so webhooks, metadata and apps are never dropped.
- **Media links expire** after `WHATSAPP_FILES_LIFETIME` (180 s by default).
  - Download eagerly.
  - If a link has expired, fall back to `GET …/messages/{id}?downloadMedia=true`.
  - **Never send the API key to a foreign host** (for example an S3 presigned URL).
- **The API has no unread counts and no search.** Both are computed locally.
- **`@lid` and `@c.us` identify the same people.** Canonicalize IDs, keep an alias table, and pass `merge=true` on servers ≥ 2026.3.1.
- **463 is a reach-out timelock and 475 is message capping.**
  - No automatic retry: show a banner with the reset time.
  - Never suggest restart or logout for them.
- **Engines differ** (WEBJS, WPP, NOWEB, GOWS).
  - Ask the capability registry before every action (plan §7).
  - A 501 or 404 downgrades that action for that server at runtime.
- **WebSocket subscriptions:** use the explicit event list from plan §4.4, not `events=*`, which also excludes `engine.event`.
- **Presence:** `WAHA_PRESENCE_AUTO_ONLINE` silences the user's phone, so the app sets presence offline when idle.
- **Version gates:** for example, `new-message-id` needs ≥ 2026.4.3. Detect the version with `GET /api/server/version`.
- **Deprecated endpoints** (`/api/sendText` GET, `/api/reply`, `/api/messages`, …) are never used.

## Security and privacy

- No telemetry. Diagnostics stay local and never include message content or keys.
- TLS through rustls. Warn about `http://` to hosts other than localhost.
- The passkey bridge page:
  - binds to loopback on a random port;
  - needs a one-time token;
  - accepts only the assertion POST, then shuts down.
- Message history is sensitive. Don't write it anywhere except `store.db` and the media cache.
- Never commit secrets, `.env` files, certificates, or local machine config.

## When unsure

Check the spec, then the plan, then `docs/research/`. If they still don't answer it, ask the owner, or comment on the issue. Don't guess.
