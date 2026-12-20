#!/bin/sh
# On Windows with Git Bash and the x64 MSVC toolchain, build both release executables:
#   tools/build-windows.sh native
# Cross-compile from a Mac or Linux machine with the mingw-w64 linker:
#   brew install mingw-w64     (or apt install gcc-mingw-w64-x86-64)
#   rustup target add x86_64-pc-windows-gnu
#   tools/build-windows.sh gui        # Explorer launch, without a console
#   tools/build-windows.sh [release|debug]  # terminal and script builds
# The exe is a real Windows binary; tools/wine-script.sh runs it under Wine. The release
# build for people is made on Windows with the msvc target (see docs/windows.md).
set -eu
cd "$(dirname "$0")/.."
target=x86_64-pc-windows-gnu
profile=${1:-release}
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target}"
case "$profile" in
  native)
    if ! rustc -vV | grep -q '^host: x86_64-pc-windows-msvc'; then
      echo "native needs the x64 Windows MSVC toolchain" >&2
      exit 2
    fi
    out="$CARGO_TARGET_DIR/package-windows"
    mkdir -p "$out"
    cargo build --locked --release -p exodus-app --bin exodus
    cp "$CARGO_TARGET_DIR/release/exodus.exe" "$out/exodus-cli.exe"
    cargo build --locked --release -p exodus-app --bin exodus --features windows-gui
    cp "$CARGO_TARGET_DIR/release/exodus.exe" "$out/Exodus.exe"
    # Verify a real edit with the exact console executable that ships.
    check=$(mktemp -d "$CARGO_TARGET_DIR/release-check.XXXXXX")
    "$out/exodus-cli.exe" --script example: crates/app/tests/scripts/ui7-measurement-copy.txt "$check"
    rm -rf "$check"
    echo "$out"
    exit 0 ;;
  gui) CARGO_TARGET_DIR="$CARGO_TARGET_DIR/windows-app"; profile=release
       set -- --release --features windows-gui ;;
  release) set -- --release ;;
  debug) set -- ;;
  *) echo "usage: tools/build-windows.sh [native|gui|release|debug]" >&2; exit 2 ;;
esac
# rustc's own linker name for this target is the mingw gcc.
cargo build -p exodus-app --bin exodus --target "$target" "$@"
echo "$CARGO_TARGET_DIR/$target/$profile/exodus.exe"
