#!/bin/sh
# Checks the tools Switchloft needs. Prints one line per check and the fix for
# each failure. Installs nothing. Exits non-zero if any check fails.
# POSIX sh only: runs under macOS/Linux sh and Git for Windows sh.

here=$(dirname "$0")
# Pins (FLUTTER_VERSION, FRB_CODEGEN_VERSION); just also exports them via dotenv.
. "$here/versions.env"

failed=0
ok()   { printf 'OK    %-24s %s\n' "$1" "$2"; }
fail() { printf 'FAIL  %-24s %s\n      fix: %s\n' "$1" "$2" "$3"; failed=1; }
have() { command -v "$1" >/dev/null 2>&1; }

# --- Rust (toolchain from rust-toolchain.toml)
if have rustup; then
  tc=$(rustup show active-toolchain 2>/dev/null | head -n 1)
  if [ -n "$tc" ]; then ok "rust toolchain" "$tc"; else
    fail "rust toolchain" "rustup found, toolchain not installed" "run 'rustup show' in the repo root"; fi
  if cargo fmt --version >/dev/null 2>&1; then ok "rustfmt" "$(cargo fmt --version)"; else
    fail "rustfmt" "missing" "rustup component add rustfmt"; fi
  if cargo clippy --version >/dev/null 2>&1; then ok "clippy" "$(cargo clippy --version)"; else
    fail "clippy" "missing" "rustup component add clippy"; fi
else
  fail "rustup" "not found" "install rustup from https://rustup.rs, then run 'rustup show' in the repo root"
fi

# --- Flutter
if have flutter; then
  found=$(flutter --version --machine 2>/dev/null | grep '"frameworkVersion"' | sed 's/.*"frameworkVersion"[^"]*"\([^"]*\)".*/\1/')
  if [ "$found" = "$FLUTTER_VERSION" ]; then ok "flutter" "$found"; else
    fail "flutter" "expected $FLUTTER_VERSION, found ${found:-unknown}" "install Flutter $FLUTTER_VERSION (https://docs.flutter.dev/install/archive) or 'git -C <flutter-sdk> checkout $FLUTTER_VERSION'"; fi
else
  fail "flutter" "not found (expected $FLUTTER_VERSION)" "install Flutter $FLUTTER_VERSION and add its bin/ to PATH"
fi

# --- flutter_rust_bridge codegen
frb_fix="cargo install flutter_rust_bridge_codegen --version $FRB_CODEGEN_VERSION --locked"
if have flutter_rust_bridge_codegen; then
  found=$(flutter_rust_bridge_codegen --version 2>/dev/null | sed 's/[^0-9.]*\([0-9][0-9.]*\).*/\1/' | head -n 1)
  if [ "$found" = "$FRB_CODEGEN_VERSION" ]; then ok "frb codegen" "$found"; else
    fail "frb codegen" "expected $FRB_CODEGEN_VERSION, found ${found:-unknown}" "$frb_fix"; fi
else
  fail "frb codegen" "not found (expected $FRB_CODEGEN_VERSION)" "$frb_fix"
fi

# --- just
if have just; then ok "just" "$(just --version)"; else fail "just" "not found" "see https://just.systems"; fi

# --- OS build tools
case "$(uname -s)" in
  Darwin)
    if xcode-select -p >/dev/null 2>&1; then ok "xcode command line tools" "$(xcode-select -p)"; else
      fail "xcode command line tools" "missing" "xcode-select --install"; fi
    # Flutter's macOS desktop build needs full Xcode, not only the command line tools.
    if xcodebuild -version >/dev/null 2>&1; then ok "xcode" "$(xcodebuild -version | head -n 1)"; else
      fail "xcode" "full Xcode not installed or not selected" "install Xcode from the App Store, open it once, then: sudo xcode-select -s /Applications/Xcode.app"; fi
    if have pod; then ok "cocoapods" "$(pod --version)"; else
      fail "cocoapods" "not found" "brew install cocoapods"; fi
    ;;
  Linux)
    for t in clang cmake ninja pkg-config; do
      if have "$t"; then ok "$t" "$(command -v "$t")"; else
        fail "$t" "not found" "sudo apt install clang cmake ninja-build pkg-config (or your distro's packages)"; fi
    done
    if pkg-config --exists gtk+-3.0 2>/dev/null; then ok "gtk3 headers" "$(pkg-config --modversion gtk+-3.0)"; else
      fail "gtk3 headers" "not found" "sudo apt install libgtk-3-dev"; fi
    ;;
  MINGW*|MSYS*|CYGWIN*)
    # vswhere is Microsoft's locator (Flutter uses it too): it reports a Visual
    # Studio install that has the C++ x64 build tools. It sits under
    # %ProgramFiles(x86)%, and cygpath turns that into a path this shell can run
    # (Git Bash, MSYS2 and Cygwin all have cygpath).
    vswhere=""
    pf86=$(printenv 'ProgramFiles(x86)')
    if [ -n "$pf86" ] && have cygpath; then
      vswhere="$(cygpath -u "$pf86")/Microsoft Visual Studio/Installer/vswhere.exe"
    fi
    vs=""
    if [ -n "$vswhere" ] && [ -x "$vswhere" ]; then
      vs=$("$vswhere" -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property displayName 2>/dev/null | tr -d '\r' | head -n 1)
    fi
    if [ -n "$vs" ]; then ok "visual studio c++" "$vs"; else
      fail "visual studio c++" "no Visual Studio with the C++ build tools found" "install Visual Studio 2022 or later with 'Desktop development with C++'"; fi
    ;;
  *) fail "os" "unsupported: $(uname -s)" "use macOS, Linux or Windows (Git for Windows sh)" ;;
esac

if [ "$failed" -ne 0 ]; then
  echo "Some checks failed. Fix them and run 'just setup' again."
  exit 1
fi
echo "All checks passed."
