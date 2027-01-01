# Switchloft dev tasks. Run `just` to list them.
# Recipes use just's default `sh` (Git for Windows `sh` on Windows).
# While a target doesn't exist yet, its recipe prints "skipped: ..." and exits 0.

set dotenv-load
# Recipe arguments are also passed as "$@", so quoted values stay whole.
set positional-arguments
set dotenv-path := "tools/toolchain/versions.env"

# List the recipes
default:
    @just --list

# Check the tools and versions this repo needs (installs nothing)
setup:
    @sh tools/toolchain/check.sh

# Regenerate the flutter_rust_bridge bindings, then their freezed classes
codegen:
    @if [ -f app/flutter_rust_bridge.yaml ]; then cd app && flutter pub get && flutter_rust_bridge_codegen generate && dart run build_runner build; else echo "skipped: codegen config arrives with P0-05 (#6)"; fi

# Run the mock WAHA server (defaults, or flags such as `--seed tenk` or `--scenario qr_expire`; see `--help`)
dev-mock *ARGS:
    @if [ -f core/Cargo.toml ]; then cd core && cargo run -p waha-mock -- "$@"; else echo "skipped: waha-mock arrives with P0-03 (#4) and P0-07 (#8)"; fi

# Generate the 10k-message test chat into tools/fixtures/generated/ (git-ignored)
fixtures:
    @if [ -f core/Cargo.toml ]; then cd core && cargo run --release -p waha-mock --bin gen-fixtures; else echo "skipped: the Cargo workspace arrives with P0-03 (#4)"; fi

# Record scrubbed fixtures from a real WAHA server, e.g. `just record-fixtures --server URL --engine GOWS --rest`. The key comes from WAHA_API_KEY. See docs/fixtures.md
[no-cd]
record-fixtures *ARGS:
    @cargo run --quiet --manifest-path "{{justfile_directory()}}/core/Cargo.toml" -p waha-ws --features recorder --example record_fixtures -- "$@"

# Run all tests (Rust, Flutter, then the CI scripts)
test: test-rust test-app test-ci

# Run the Rust tests
test-rust:
    @if [ -f core/Cargo.toml ]; then cd core && cargo test --workspace; else echo "skipped: the Cargo workspace arrives with P0-03 (#4)"; fi

# Run the Flutter tests (extra args go to `flutter test`, e.g. --exclude-tags golden)
test-app *ARGS:
    @if [ -f app/pubspec.yaml ]; then cd app && flutter test {{ARGS}}; else echo "skipped: the Flutter app arrives with P0-04 (#5)"; fi

# Test the CI scripts in tools/ci (the cargokit cache scripts against fake build folders, and the ci-ok check)
test-ci:
    @sh tools/ci/cargokit-cache-report.test.sh
    @sh tools/ci/cargokit-cache-prune.test.sh
    @sh tools/ci/ci-ok.test.sh

# Exits with 1 when an endpoint or event we use changed, and 2 when a file can't
# be read. `--full FILE` also writes every change to FILE.
# Show what changed between two WAHA OpenAPI documents for the endpoints and events we use (spec M1-07)
[no-cd]
contract-diff OLD NEW *ARGS:
    @cargo run --quiet --manifest-path "{{justfile_directory()}}/core/Cargo.toml" -p switchloft-core --example contract_diff -- "$@"

# (CI runs these five recipes as separate steps, not `just lint`.)
# Run all linters (Rust, then Flutter), then check left/right-only layout, that secrets stay out of the bridge and that recorded fixtures are scrubbed
lint: lint-rust lint-app check-directional check-secrets check-fixtures

# Check Rust formatting and run clippy with warnings as errors
lint-rust:
    @if [ -f core/Cargo.toml ]; then cd core && cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings; else echo "skipped: the Cargo workspace arrives with P0-03 (#4)"; fi

# Check Dart formatting and run flutter analyze, also on the left/right check's script
lint-app:
    @if [ -f app/pubspec.yaml ]; then cd app && dart format --output=none --set-exit-if-changed lib test ../tools/lint/check_directional.dart && flutter analyze && dart analyze --fatal-infos ../tools/lint; else echo "skipped: the Flutter app arrives with P0-04 (#5)"; fi

# Format Rust and Dart code in place
fmt:
    @if [ -f core/Cargo.toml ]; then cd core && cargo fmt --all; else echo "skipped: the Cargo workspace arrives with P0-03 (#4)"; fi
    @if [ -f app/pubspec.yaml ]; then cd app && dart format lib test ../tools/lint/check_directional.dart; else echo "skipped: the Flutter app arrives with P0-04 (#5)"; fi

# Check the crate dependency direction (Plan §2)
check-deps:
    @if [ -f core/Cargo.toml ]; then sh tools/checks/check-deps.sh; else echo "skipped: the Cargo workspace arrives with P0-03 (#4)"; fi

# Fail on left/right-only layout code in app/lib, such as EdgeInsets.only(left:) (spec M1-18, R4); its tests run in `just test`
check-directional:
    @dart tools/lint/check_directional.dart

# Fail if the bridge mentions Secret, SecretStore or expose( (spec M1-12), after a self-test of the check
check-secrets:
    @sh tools/checks/check-secrets-selftest.sh
    @sh tools/checks/check-secrets.sh

# Fail if a recorded fixture holds a real number or an API key (spec M3-01), after a self-test of the check
check-fixtures:
    @sh tools/checks/check-fixtures-selftest.sh
    @sh tools/checks/check-fixtures.sh

# Run the desktop app in debug mode on this OS
run:
    @if [ -f app/pubspec.yaml ]; then cd app && flutter run -d {{os()}}; else echo "skipped: the Flutter app arrives with P0-04 (#5)"; fi

# ---- The inbox (M3-09) --------------------------------------------------------

# Inbox: frame timings of 2,000 chats, 50 a page, in a profile build; printed and written to app/build/inbox-perf/frame-report.md (M3-09, AC5)
inbox-perf:
    cd app && flutter drive --profile -d {{os()}} --driver=test_driver/spike_driver.dart --target=integration_test/inbox_perf_test.dart

# Inbox: screenshots in light and dark, English and Arabic, into app/build/spike-screenshots/ (M3-09, AC6)
inbox-shots:
    cd app && flutter drive -d {{os()}} --driver=test_driver/spike_driver.dart --target=integration_test/inbox_shots_test.dart

# ---- The thread (M3-10) -------------------------------------------------------

# Thread: frame timings scrolling 10,000 messages to the oldest and back, in a profile build; printed and written to app/build/thread-perf/frame-report.md (M3-10, AC1)
thread-perf:
    cd app && flutter drive --profile -d {{os()}} --driver=test_driver/spike_driver.dart --target=integration_test/thread_perf_test.dart

# Thread: jump to a date six months back and to a quoted message, then page both ways (M3-10, AC2)
thread-jump:
    cd app && flutter drive -d {{os()}} --driver=test_driver/spike_driver.dart --target=integration_test/thread_jump_test.dart

# Thread: from a MessagesChanged to the frame that shows its bubble, 200 times, in a profile build; p50, p95 and the maximum, printed and written to app/build/thread-perf/latency-report.md (M3-10, AC7)
thread-latency:
    cd app && flutter drive --profile -d {{os()}} --driver=test_driver/spike_driver.dart --target=integration_test/thread_latency_test.dart

# Thread: screenshots in light and dark, English and Arabic, into app/build/spike-screenshots/ (M3-10)
thread-shots:
    cd app && flutter drive -d {{os()}} --driver=test_driver/spike_driver.dart --target=integration_test/thread_shots_test.dart

# Bubbles: selection per bubble and Copy with real gestures (M3-11, AC5), then screenshots in light and dark, English and Arabic, into app/build/spike-screenshots/
bubble-shots:
    cd app && flutter drive -d {{os()}} --driver=test_driver/spike_driver.dart --target=integration_test/bubble_shots_test.dart
