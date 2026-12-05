#!/bin/bash
# Compare Origin's own window thumbnails with our render of the same graphs.
# Usage: tools/re/compare.sh <file.opju> <outdir> [ordinate binary]
# Writes <outdir>/thumbs/, <outdir>/ours/ and <outdir>/side/<window>.png (Origin left, ours
# right). Build the binary first: cargo build --release -p ordinate-app. The thumbnails come
# from the Rust walk (crates/opj/examples/thumbs.rs), built here.
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
file="$1"
out="$2"
bin="${3:-$here/../../target/release/ordinate}"
mkdir -p "$out/thumbs" "$out/ours" "$out/side"
rm -f "$out"/thumbs/*.png "$out"/ours/*.png "$out"/side/*.png
( cd "$here/../.." && cargo build --quiet --release -p ordinate-opj --example thumbs )
"$here/memcap.sh" 4096 "$here/../../target/release/examples/thumbs" "$file" "$out/thumbs" > "$out/thumbs.tsv"
"$here/memcap.sh" 4096 "$bin" --png "$file" "$out/ours" > "$out/ours.log" 2>&1 || true
n=0
for t in "$out"/thumbs/*_*.png; do
  [ -e "$t" ] || continue
  name="$(basename "$t" .png)"
  name="${name#*_}"
  o="$(ls "$out"/ours/*_"$name".png 2>/dev/null | head -1 || true)"
  [ -n "$o" ] || continue
  "$here/memcap.sh" 4096 python3 -I "$here/sidebyside.py" "$t" "$o" "$out/side/$name.png" \
    && n=$((n + 1))
done
echo "$(basename "$file"): $(ls "$out"/thumbs | wc -l | tr -d ' ') thumbnails, $(ls "$out"/ours | wc -l | tr -d ' ') ours, $n side-by-side"
