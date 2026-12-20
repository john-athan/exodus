#!/bin/sh
# Runs the corpus-free regression scripts twice, once with the native build and once with the
# Windows exe under Wine, and compares what they logged and what they drew.
#   tools/wine-script.sh [outdir]       (default: target/wine-script)
# Needs: tools/build-windows.sh's tools, and Wine (brew install gcenx/wine/wine-stable, then
# remove the quarantine flag yourself: xattr -dr com.apple.quarantine "/Applications/Wine Stable.app").
# State lines must match apart from timings; PNGs are laid side by side for the eye, as Wine
# renders Direct2D in software and its fonts differ (see docs/windows.md).
# Every process it starts is stopped at the end, the Wine server included.
set -eu
cd "$(dirname "$0")/.."
out=${1:-target/wine-script}
rm -rf "$out"; mkdir -p "$out"
exe=$(tools/build-windows.sh debug | tail -1)
cargo build -q -p exodus-app --bin exodus
native=${CARGO_TARGET_DIR:-target}/debug/exodus

WINE=${WINE:-wine}
command -v "$WINE" >/dev/null 2>&1 || WINE="/Applications/Wine Stable.app/Contents/Resources/wine/bin/wine"
export WINEPREFIX="${WINEPREFIX:-$out/prefix}" WINEDEBUG=-all
cleanup() { WINESERVER="$(dirname "$WINE")/wineserver"; [ -x "$WINESERVER" ] && "$WINESERVER" -k 2>/dev/null || true; }
trap cleanup EXIT

# Timings differ run to run; everything else must not.
norm() { sed -E 's/ *\[[0-9.]+ ms\]//; s/ took [0-9.]+ ms//; s/: [0-9.]+ ms \(read [0-9.]+ ms\)//; s/ in [0-9.]+ ms//; s/ SLOW//' "$1"; }

fail=0
for s in $(grep -El '^# file: (synth|example):' crates/app/tests/scripts/*.txt); do
  name=$(basename "$s" .txt)
  spec=$(sed -n 's/^# file: //p' "$s" | head -1)
  mkdir -p "$out/mac/$name" "$out/win/$name"
  "$native" --script "$spec" "$s" "$out/mac/$name" >/dev/null 2>&1 || echo "native $name: nonzero exit"
  if timeout 300 "$WINE" "$exe" --script "$spec" "$s" "$out/win/$name" >/dev/null 2>&1; then :; else echo "wine $name: nonzero exit"; fi
  norm "$out/mac/$name/log.txt" > "$out/mac/$name/log.norm"
  norm "$out/win/$name/log.txt" > "$out/win/$name/log.norm" 2>/dev/null || : > "$out/win/$name/log.norm"
  if diff -u "$out/mac/$name/log.norm" "$out/win/$name/log.norm" > "$out/$name.diff"; then
    echo "same   $name"
  else
    echo "DIFFER $name ($out/$name.diff)"; fail=1
  fi
done
echo "PNGs: $out/mac/<script>/*.png against $out/win/<script>/*.png"
exit $fail
