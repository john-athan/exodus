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
cp web/index.html web/exodus.css web/exodus.js web/_headers web/example.opju web/manifest.webmanifest web/sw.js \
  assets/launch/light.png assets/launch/dark.png assets/social-preview.png \
  web/icon-192.png web/icon-512.png web/icon-maskable-512.png web/apple-touch-icon.png "$out/"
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
# Cache a single copy of the bundled project for offline use. The original
# .opju URL stays available for direct links. Hash the worker template too,
# so a change to the caching policy retires the previous cache.
files=$(cd "$out" && ls | grep -v -e '^_headers$' -e '^sw\.js$' | LC_ALL=C sort)
version=$(cd "$out" && { cat sw.js; for f in $files; do printf '%s\n' "$f"; cat "$f"; done; } | shasum -a 256 | cut -c1-12)
list='"/"'
for f in $files; do
  case "$f" in example.opju|social-preview.png) continue ;; esac
  list="$list, \"/$f\""
done
sed -e "s|^const VERSION = .*|const VERSION = \"$version\";|" -e "s|^const FILES = .*|const FILES = [$list];|" web/sw.js > "$out/sw.js"
echo "wasm: $(wc -c < "$wasm" | tr -d ' ') bytes; exodus-wasm.js: $(wc -c < "$out/exodus-wasm.js" | tr -d ' ') bytes"
echo "service worker cache: exodus-$version, $(echo "$files" | wc -l | tr -d ' ') files; dist: $(du -sk "$out" | cut -f1) KiB"
echo "$out"
