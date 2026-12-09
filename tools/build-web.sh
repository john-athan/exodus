#!/bin/sh
# Builds the web version: the app as WebAssembly plus the page, into web/dist (ignored by git).
#   rustup target add wasm32-unknown-unknown      (rustup's cargo, not Homebrew's)
# Deploy is not part of this: see docs/web.md.
set -eu
cd "$(dirname "$0")/.."
PATH="$HOME/.cargo/bin:$PATH"
target=wasm32-unknown-unknown
if ! rustup target list --installed 2>/dev/null | grep -q "^$target\$"; then
  echo "missing the $target target: rustup target add $target" >&2
  exit 1
fi
# Size first: the page is downloaded, not installed. Unwinding is not needed (a panic stops
# the page's module either way), and symbols are the page's to ignore.
export CARGO_PROFILE_RELEASE_OPT_LEVEL="${EXODUS_WEB_OPT:-s}"
export CARGO_PROFILE_RELEASE_PANIC=abort
export CARGO_PROFILE_RELEASE_STRIP=symbols
cargo build --release --quiet --target "$target" -p exodus-app --bin exodus
wasm="${CARGO_TARGET_DIR:-target}/$target/release/exodus.wasm"
out=web/dist
rm -rf "$out"
mkdir -p "$out"
cp web/index.html web/exodus.css web/exodus.js web/_headers web/example.opju "$out/"
# The page may not fetch anything (connect-src 'none'), the module's own file included, so the
# module's bytes travel inside a script of the page's own origin.
{
  printf 'export default "'
  base64 < "$wasm" | tr -d '\n'
  printf '";\n'
} > "$out/exodus-wasm.js"
{
  printf 'export default "'
  base64 < web/example.opju | tr -d '\n'
  printf '";\n'
} > "$out/example-data.js"
echo "wasm: $(wc -c < "$wasm" | tr -d ' ') bytes; exodus-wasm.js: $(wc -c < "$out/exodus-wasm.js" | tr -d ' ') bytes"
echo "$out"
