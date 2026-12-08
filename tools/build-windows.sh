#!/bin/sh
# Builds exodus.exe for Windows from a Mac or Linux machine, with the mingw-w64 linker:
#   brew install mingw-w64     (or apt install gcc-mingw-w64-x86-64)
#   rustup target add x86_64-pc-windows-gnu
# The exe is a real Windows binary; tools/wine-script.sh runs it under Wine. The release
# build for people is made on Windows with the msvc target (see docs/windows.md).
set -eu
cd "$(dirname "$0")/.."
target=x86_64-pc-windows-gnu
profile=${1:-release}
flag=--release
[ "$profile" = debug ] && flag=""
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target}"
# rustc's own linker name for this target is the mingw gcc.
cargo build -p exodus-app --bin exodus --target "$target" $flag
echo "$CARGO_TARGET_DIR/$target/$profile/exodus.exe"
