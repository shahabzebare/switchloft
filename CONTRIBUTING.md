# Contributing to Switchloft

Thanks for helping. Switchloft is a desktop client for WAHA: a Flutter UI on top of a Rust core, connected by flutter_rust_bridge. This guide covers:
- setting up a machine;
- how the work is organized;
- the rules every pull request follows.

The architecture and every decision are in [`docs/IMPLEMENTATION_PLAN.md`](docs/IMPLEMENTATION_PLAN.md) ("the plan").

## Prerequisites

| Tool | Version | Notes |
|---|---|---|
| rustup | latest | Installs the toolchain pinned in `rust-toolchain.toml` (stable, edition 2024) |
| Flutter | 3.50.1 (Dart 3.14) | Stable channel. `just setup` checks the version |
| flutter_rust_bridge_codegen | 2.13.0 | `cargo install flutter_rust_bridge_codegen --version 2.13.0 --locked` |
| just | latest | Task runner for every command below |

Desktop build tools for your OS:

- **macOS:** Xcode (from the App Store; open it once to accept the license) and CocoaPods.
- **Windows:** Visual Studio 2022 with the "Desktop development with C++" workload, and Git for Windows. The `just` recipes run under Git for Windows `sh`, not WSL.
- **Linux:** Flutter's Linux desktop packages, for example on Ubuntu: `clang cmake ninja-build pkg-config libgtk-3-dev liblzma-dev libstdc++-12-dev`.

## Commands

| Command | What it does |
|---|---|
| `just setup` | Checks tool versions and fetches Dart and Rust dependencies |
| `just codegen` | Regenerates the flutter_rust_bridge bindings |
| `just dev-mock` | Runs the mock WAHA server for UI work without a phone. `just dev-mock --seed tenk` adds a 10,000-message Arabic/English group chat; `just dev-mock --scenario qr_expire` plays a pairing scenario (`just dev-mock --help` lists them and shows how to move the mock's clock) |
| `just fixtures` | Generates the 10k test chat (messages, images) into `tools/fixtures/generated/` (git-ignored). See `tools/fixtures/README.md` |
| `just record-fixtures` | Records scrubbed payloads from a real WAHA server into `tools/fixtures/<engine>/`. See [`docs/fixtures.md`](docs/fixtures.md) |
| `just test` | Runs the Rust and Flutter tests, then `just test-ci` (the tests of the CI scripts in `tools/ci`) |
| `just fmt` | Formats Rust and Dart code |
| `just lint` | Runs clippy (warnings as errors) and `flutter analyze`, then `just check-directional`, `just check-secrets` and `just check-fixtures` |
| `just run` | Runs the desktop app in debug mode |
| `just check-directional` | Fails on left/right-only layout code in `app/lib`, such as `EdgeInsets.only(left:)` or `Alignment.centerRight`. See **Right-to-left layout** below |
| `just check-secrets` | Fails if the bridge crate mentions `Secret`, `SecretStore` or `expose(`: secrets never cross the bridge |
| `just check-fixtures` | Fails if a recorded fixture holds a real phone number, LID or API key |
| `just contract-diff <old.json> <new.json>` | Shows what changed between two WAHA OpenAPI documents for the endpoints and events we use. See `tools/openapi/README.md` |

## CI and required checks

[`ci.yml`](.github/workflows/ci.yml) runs on Linux and Windows for every pull request. Every push to `main`, and every manual run, adds macOS. The repo is private, so Actions minutes are billed, and macOS minutes cost ten times as much.

| Job | What it runs | Reproduce locally |
|---|---|---|
| `rust` (one per OS) | `cargo fmt --check`, clippy with warnings as errors, `cargo test`, the crate dependency check, the secrets-in-the-bridge check. On Linux also: the recorded fixtures check and the Secret Service fallback test | `just lint-rust && just test-rust && just check-deps && just check-secrets && just check-fixtures`. Linux only: `cd core && cargo test -p switchloft-sys --lib -- --ignored --exact secrets::tests::linux_without_secret_service_opens_locked_file_store` (needs a machine without a Secret Service) |
| `app` (one per OS) | `just setup`, `dart format` check, `flutter analyze`, the left/right check, `flutter test` (golden tests on Linux only; on Linux, failing goldens upload their images as `switchloft-golden-failures-…`), `just test-ci`, and a debug desktop build that also compiles the Rust core (its Cargo build folder is cached, see **Caches** below) | `just setup && just lint-app && just check-directional && just test-app && just test-ci`, then `flutter build <os> --debug` in `app/` |
| `codegen drift` (Linux) | Regenerates the flutter_rust_bridge code and fails if it differs from what's committed | `just codegen && git status --porcelain` (must print nothing) |
| `update goldens` (Linux, manual only) | Makes the golden images: see **Golden images** below | Never locally |
| `ci-ok` | Passes only if every job above passed. Fails on purpose on a run that only makes goldens | |

**Required checks on `main`:** `ci-ok`, and `Claude review` from [`claude-pr-review.yml`](.github/workflows/claude-pr-review.yml). A new push cancels the previous run of the same pull request. Every push to `main` runs to the end.

**macOS before merging:** pull request CI has no macOS job, so on a Mac run `just lint` and `just test` before you push. To run the full three-OS matrix on a branch, open *Actions → CI → Run workflow* and pick the branch, or run `gh workflow run ci.yml --ref <branch>`. Do this before merging anything that could break only on macOS, such as changes to the Xcode project, cargokit or a macOS plugin.

**The secrets file's `cfg` cases:** `switchloft-sys` builds the encrypted secrets file only on Linux with the `file-fallback` feature, and in tests. CI builds each OS with default features only, so when you change those `cfg`s, check every case from any machine (add the targets once with `rustup target add x86_64-unknown-linux-gnu x86_64-pc-windows-msvc`):

```sh
cd core
for target in x86_64-unknown-linux-gnu x86_64-pc-windows-msvc; do
  cargo clippy -p switchloft-sys --target "$target" --all-targets -- -D warnings
  cargo clippy -p switchloft-sys --target "$target" --no-default-features --all-targets -- -D warnings
done
```

**Caches:** `Swatinem/rust-cache` keeps `~/.cargo` and `core/target` for each job and OS, and `subosito/flutter-action` keeps the Flutter SDK and the pub cache. The `app` job also keeps the bridge's Cargo build folder (spec P0-06c):
- Cargokit gives cargo its own `--target-dir` inside the Flutter build tree, which rust-cache doesn't see. So the debug build sets Cargo's `build.build-dir` (`CARGO_BUILD_BUILD_DIR`) to `$RUNNER_TEMP/cargokit-build`. Cargo builds everything there and copies only the final libraries into cargokit's folder. The job caches that folder, minus the workspace crates: never cargokit's Dart tool, Xcode's files or the Flutter build output.
- The key is `cargokit-<OS>-<CPU>-flutter<version>-rustc<release>-<hash of rust-toolchain.toml>-<hash of core/Cargo.lock>`. The rustc release is there because `rust-toolchain.toml` only says `stable`. When only `Cargo.lock` changed, the job starts from the newest entry with the same prefix and rebuilds what changed. The old crate versions stay in the folder next to the new ones, so an entry grows a little with each dependency change until a new stable Rust or Flutter version starts a fresh one.
- A cache never hides a change under `core/`. The job touches every file in `core/crates` before the build, so the workspace crates always recompile, and only third-party crates come from the cache. That is also why the workspace crates, the bridge's own libraries among them, are left out of the saved entry. The step that drops them ([`tools/ci/cargokit-cache-prune.sh`](tools/ci/cargokit-cache-prune.sh)) prints how many it dropped, and warns if it found none, for example after a change in Cargo's build folder layout.
- Only pushes to `main` and manual runs save an entry, and only when no entry matches the key exactly. Pull requests restore `main`'s entry and never save their own, because only later runs of the same pull request could read it. So after a new Flutter or Rust version, pull requests build the bridge cold until `main` has an entry for it.
- The step "Report what cargo rebuilt for the bridge" ([`tools/ci/cargokit-cache-report.sh`](tools/ci/cargokit-cache-report.sh)) prints how many units cargo reused and rebuilt, and lists the rebuilt ones. It fails the job if cargo didn't build in the cached folder, for example after a Flutter or cargokit upgrade: on a cold run the folder is missing, and on a warm run `switchloft-bridge` wasn't rebuilt in it. `just test-ci` tests both scripts against fake build folders.
- The CI build also sets `CARGO_PROFILE_DEV_DEBUG=line-tables-only` and `CARGO_INCREMENTAL=0`, so its compiler settings differ from a local `flutter build`. It is a compile check and never runs: full debug info would make the entry about a quarter bigger, and incremental data would only add to it.
- To start cold, delete the `cargokit-` entries under *Actions → Caches*.

| OS | `cargokit-` entry (compressed) | Folder on disk: saved, and after a build |
|---|---|---|
| Linux | 185.5 MB | 779 MB, 1 023 MB |
| Windows | 99.3 MB | 414 MB, 574 MB |
| macOS | 112.0 MB | 460 MB, 594 MB |

Measured on `main` on 2026-12-01: the first run after the cache landed saved the entries ([run 46639952584](https://github.com/shahabzebare/switchloft/actions/runs/46639952584)), and a manual run restored them ([run 46642469380](https://github.com/shahabzebare/switchloft/actions/runs/46642469380)). The three entries add about 0.4 GB.

**What the cache saves is small.** On a warm run cargo reuses every third-party unit and rebuilds only the 9 workspace crates, but the debug build step took about the same time: Linux 1m46s cold and 1m56s warm, Windows 3m07s and 2m24s, macOS 4m13s and 4m01s. Most of that step is the Flutter build itself and the workspace crates, which the cache doesn't cover.

GitHub keeps at most 10 GB of caches per repo, evicts the least recently used entries above that, and drops entries unused for 7 days. On 2026-11-30, before the `cargokit-` cache, the repo already held 10.73 GB in 48 entries (Actions caches API). That is 9.99 GiB, so the repo was at the limit whether GitHub counts it in GB or GiB, and eviction was already happening:
- `main` held 7.4 GB. The Flutter SDK entries are the largest: Linux 1.67 GB, Windows 1.87 GB and macOS 2.12 GB.
- Each open pull request held 0.7–1.1 GB, mostly rust-cache entries for Linux and Windows.
- The `cargokit-` cache adds one entry per OS on `main` and none for pull requests, about 0.4 GB in all (table above). Eviction removes the least recently used entries to stay at the limit.

**Nightly contract:** [`nightly-contract.yml`](.github/workflows/nightly-contract.yml) compares the WAHA OpenAPI document that the contract test is pinned to with the newest one WAHA publishes. It fails when an endpoint or event we use changed, and its job summary says which. It isn't a required check. The contract test itself is part of `just test-rust`. See [`tools/openapi/README.md`](tools/openapi/README.md).

**Spike builds:** for downloadable Windows and Linux builds of a branch, open *Actions → Spike builds → Run workflow* and enter the branch, tag or commit. Each build is uploaded as `switchloft-spike-<os>-<commit>` and kept for 14 days. Spike tasks add their files to its "Spike data" step.

## How work is organized: spec tasks

Every piece of work is a GitHub issue labelled `spec`. The issue is the specification for exactly **one pull request**. Each spec has:

- **Requirements** (R1, R2, …), written as testable statements.
- **Acceptance criteria** (AC1, AC2, …), each tied to requirements and saying how it is verified.
- **Design notes**, a **test plan** and **out of scope** items.

Issues are grouped into milestones (Phase 0, M1–M9, v1.x). Each milestone has an `epic` tracking issue. The "Depends on" line at the top of a spec says which issues must land first.

To change what a task does, **edit the spec first** (or comment on the issue), then the code. Reviewers check the pull request against the spec, not against their own idea of the feature.

## Branches, commits and pull requests

- **Branch name:** `<task-key>/<slug>` in lowercase, for example `p0-07/waha-mock`. The task key is the prefix of the issue title.
- **Commits** follow [Conventional Commits 1.0.0](https://www.conventionalcommits.org/en/v1.0.0/), scoped by area:
  - format: `feat(core): …`, `fix(app): …`, `docs(plan): …`;
  - scopes: `core`, `protocol`, `store`, `media`, `voice`, `sys`, `bridge`, `mock`, `app`, `i18n`, `ci`, `release`, `perf`, `docs`;
  - the changelog is generated from these messages (plan §10).
- **One task per pull request.** The pull request description:
  - links its issue with a closing keyword (`Closes #12`);
  - copies every acceptance criterion and ticks it with its evidence (a test name, CI job, command output or screenshot);
  - lists any deviation from the spec;
  - has a **Screenshots** section showing the change: the app window for a UI change (light and dark, plus RTL where text or layout changed), or real output for a change with no UI. Drag images into the description on GitHub.
- Keep pull requests reviewable. If a task turns out to be bigger than one pull request, split the spec first.

## Architecture rules (checked in review)

From plan §2:

1. Rust and SQLite are the source of truth. Dart holds view state only.
2. Secrets never cross the bridge. API keys live in the OS keychain and are used only in Rust.
3. The UI never calls WAHA directly. Every request goes through the core.
4. Offline first: paint from SQLite, then sync in the background.
5. Capability-gated UI: every action asks the core first. Unsupported actions are hidden or explained, never left to fail.
6. Media by file path: Rust downloads into the cache, and Flutter shows local files.
7. No polling. Live state comes from the WebSocket.
8. `switchloft-core` has no UI dependency.

**Generated code is never edited by hand:** `app/lib/src/rust/`, `core/crates/switchloft-bridge/src/frb_generated.rs` and `*.g.dart`. Change the source and run `just codegen`. CI fails if generated code is out of date.

## Dependencies and assets

A pull request that adds a dependency (Rust crate, Dart package), font or other bundled asset must:

- pin its exact version (Rust crates in `[workspace.dependencies]`; also update the pinned tables in plan §4.1 or §5.1);
- add a row to [`NOTICE`](NOTICE) with its license and how it is used (linked, bundled or dynamically loaded), then copy it to `app/assets/NOTICE` (`cp NOTICE app/assets/NOTICE`). The app's license page shows that copy, because Flutter bundles only files below `app/`; a test fails when the two differ.

## Translations

UI strings live in ARB files under `app/l10n/` (`app_en.arb`, `app_ar.arb`). Every new string needs an English entry and a description for translators, and the same key in every other ARB file (a test checks). `flutter pub get` writes the `AppLocalizations` class into `app/lib/core/l10n/gen/`; commit it. Widgets read the strings with `context.l10n`. The product name stays **Switchloft** in every language (see [`brand/README.md`](brand/README.md)).

## Right-to-left layout

Arabic is a launch language, so layout names start and end, never left and right: `EdgeInsetsDirectional`, `AlignmentDirectional`, `PositionedDirectional`, `BorderRadiusDirectional`, `BorderDirectional`, `TextAlign.start` and `TextAlign.end`. `just check-directional` ([`tools/lint/check_directional.dart`](tools/lint/check_directional.dart)) fails on the physical forms. When a side really is physical, end the line with `// rtl-ok: <reason>`. Icons that point a way (back, forward, chevrons, send, reply) use `DirectionalIcon`, which mirrors them in right-to-left layouts.

## Golden images

Golden tests use `goldenMatrix` from `app/test/golden/golden_harness.dart`, which renders a widget in light and dark, English left to right and Arabic right to left, with the app's real fonts. They live in `app/test/golden/`, and their images in `app/test/golden/goldens/<name>_<variant>.png`. They are tagged `golden` and run only on Linux, because text renders differently on each OS: **never make golden images on macOS or Windows.** To make or update them, run CI by hand on your branch with `update_goldens`:

```sh
gh workflow run ci.yml --ref <branch> -f update_goldens=true
```

Download its `switchloft-goldens-<short commit id>` artifact, unzip it into `app/test/`, check the images, and commit them.

That run checks nothing, so its `ci-ok` fails on purpose. It lands on your branch's head commit, so the pull request shows a red `ci-ok` until you push the images or re-run the pull request's CI. A skipped `ci-ok` would count as passed, which is why it fails instead. The goldens job lives in `ci.yml` and not in a workflow of its own because GitHub runs a manual workflow only if its file is already on `main`.

## Reporting security issues

Don't open public issues for security problems. See [`SECURITY.md`](SECURITY.md).

## Code of conduct

This project follows the [Contributor Covenant 2.1](CODE_OF_CONDUCT.md).
