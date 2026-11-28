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

# Regenerate the flutter_rust_bridge bindings
codegen:
    @if [ -f app/flutter_rust_bridge.yaml ]; then cd app && flutter_rust_bridge_codegen generate; else echo "skipped: codegen config arrives with P0-05 (#6)"; fi

# Run the mock WAHA server (defaults, or flags such as `just dev-mock --seed tenk`)
dev-mock *ARGS:
    @if [ -f core/Cargo.toml ]; then cd core && cargo run -p waha-mock -- "$@"; else echo "skipped: waha-mock arrives with P0-03 (#4) and P0-07 (#8)"; fi

# Generate the 10k-message test chat into tools/fixtures/generated/ (git-ignored)
fixtures:
    @if [ -f core/Cargo.toml ]; then cd core && cargo run --release -p waha-mock --bin gen-fixtures; else echo "skipped: the Cargo workspace arrives with P0-03 (#4)"; fi

# Run all tests (Rust, then Flutter)
test: test-rust test-app

# Run the Rust tests
test-rust:
    @if [ -f core/Cargo.toml ]; then cd core && cargo test --workspace; else echo "skipped: the Cargo workspace arrives with P0-03 (#4)"; fi

# Run the Flutter tests (extra args go to `flutter test`, e.g. --exclude-tags golden)
test-app *ARGS:
    @if [ -f app/pubspec.yaml ]; then cd app && flutter test {{ARGS}}; else echo "skipped: the Flutter app arrives with P0-04 (#5)"; fi

# Run all linters (Rust, then Flutter)
lint: lint-rust lint-app

# Check Rust formatting and run clippy with warnings as errors
lint-rust:
    @if [ -f core/Cargo.toml ]; then cd core && cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings; else echo "skipped: the Cargo workspace arrives with P0-03 (#4)"; fi

# Check Dart formatting and run flutter analyze
lint-app:
    @if [ -f app/pubspec.yaml ]; then cd app && dart format --output=none --set-exit-if-changed lib test && flutter analyze; else echo "skipped: the Flutter app arrives with P0-04 (#5)"; fi

# Format Rust and Dart code in place
fmt:
    @if [ -f core/Cargo.toml ]; then cd core && cargo fmt --all; else echo "skipped: the Cargo workspace arrives with P0-03 (#4)"; fi
    @if [ -f app/pubspec.yaml ]; then cd app && dart format lib test; else echo "skipped: the Flutter app arrives with P0-04 (#5)"; fi

# Check the crate dependency direction (Plan §2)
check-deps:
    @if [ -f core/Cargo.toml ]; then sh tools/checks/check-deps.sh; else echo "skipped: the Cargo workspace arrives with P0-03 (#4)"; fi

# Run the desktop app in debug mode on this OS
run:
    @if [ -f app/pubspec.yaml ]; then cd app && flutter run -d {{os()}}; else echo "skipped: the Flutter app arrives with P0-04 (#5)"; fi
