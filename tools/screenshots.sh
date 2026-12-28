#!/bin/bash
# Retakes every picture of the app in assets/ from the bundled example, the renders side by
# side. Needs sips (macOS), $CHROME (Chrome for Testing), bun and the wasm target (tools/build-web.sh).
# Look at `git diff --stat assets` afterwards and keep only what visibly changed.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${CHROME:?set CHROME to Chrome for Testing}"
export PATH="$HOME/.cargo/bin:$PATH"
target="${CARGO_TARGET_DIR:-target}"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

cargo build --release --quiet -p exodus-app --bin exodus
bin="$target/release/exodus"
pids=()

# render NAME SIZE: the script on standard input runs on the example.
render() {
  { printf 'motion off\nsize %s\n' "$2"; cat; } > "$tmp/$1.txt"
  mkdir "$tmp/$1"
  ( "$bin" --script example: "$tmp/$1.txt" "$tmp/$1" > "$tmp/$1.out" 2>&1 ||
      { echo "$1 failed:"; tail -5 "$tmp/$1.out"; exit 1; } ) &
  pids+=($!)
}

render figure "1440 900" <<'S'
hover sample:0,4,769
shot figure
theme dark
hover 700 20
shot night
S
render source "1440 900" <<'S'
click sample:0,4,769
expect "row 770"
shot window
S
render compare "1440 900" <<'S'
click tree:Graph3
key c
expect "workspace: Compare"
shot compare
S
render export "1440 900" <<'S'
menu ExportGraph
click exp:png
click exp:w114
click exp:d600
expect "2693"
shot export
S
render desk "1440 900" <<'S'
click tool:Overview
expect "view: Desktop"
shot overview
key v
shot grid
S
render compact "390 844" <<'S'
key s
expect "row 770"
shot compact
S
render landscape "844 390" <<'S'
key s
expect "row 770"
shot landscape
S
# The peak found outside the shown range is removed, so the panel is about what is on screen.
render analysis "1440 900" <<'S'
click trace:0,4
click panel:peaks
settle
click cu:row:1
settle
key delete
settle
click cu:row:0
settle
curvesinfo
expect "peaks: 1 fresh true"
shot analysis
S
# 1113 38 is the toolbar's "Focus on Graph16".
render panels "1440 900" <<'S'
rclick tree:Graph15
choose "Choose for Combining"
rclick tree:Graph13
choose "Choose for Combining"
rclick tree:Graph13
choose "Combine into One Figure"
key return
click 1113 38
hover 700 20
expect "Graph16"
shot panels
S

# The opening screen is the page's own: the single file build, photographed by Chrome.
(
  tools/build-web.sh > "$tmp/web.out" 2>&1 && bun tools/web-single.mjs >> "$tmp/web.out" 2>&1 &&
    "$CHROME" --headless=new --user-data-dir="$tmp/chrome" --hide-scrollbars --mute-audio \
      --force-device-scale-factor=2 --window-size=800,500 --virtual-time-budget=8000 \
      --screenshot="$tmp/launch.png" "file://$PWD/target/Exodus.html" >> "$tmp/web.out" 2>&1 ||
    { echo "launch failed:"; tail -5 "$tmp/web.out"; exit 1; }
) &
pids+=($!)

failed=0
for p in "${pids[@]}"; do wait "$p" || failed=1; done
[ "$failed" = 0 ] || exit 1

cp "$tmp/source/window.png" assets/window.png
for f in figure/figure figure/night compare/compare export/export desk/overview desk/grid \
  compact/compact landscape/landscape analysis/analysis panels/panels; do
  cp "$tmp/$f.png" assets/interface/
done
cp "$tmp/launch.png" assets/interface/launch.png

# The social card shows the window picture inside assets/social-preview.svg.
printf '%s' "$(base64 < assets/window.png | tr -d '\n')" > "$tmp/window.b64"
python3 -I - "$tmp/window.b64" <<'PY'
import re, sys
path = "assets/social-preview.svg"
svg = open(path, encoding="utf-8").read()
data = open(sys.argv[1]).read()
# The second picture of the card; the first is the icon.
m = list(re.finditer(r"base64,([A-Za-z0-9+/=]+)", svg))[1]
open(path, "w", encoding="utf-8").write(svg[: m.start(1)] + data + svg[m.end(1) :])
PY
"$CHROME" --headless=new --user-data-dir="$tmp/chrome2" --hide-scrollbars --mute-audio \
  --force-device-scale-factor=1 --window-size=1280,640 \
  --screenshot="$tmp/social.png" "file://$PWD/assets/social-preview.svg" > /dev/null 2>&1
cp "$tmp/social.png" assets/social-preview.png
sips -g pixelWidth -g pixelHeight assets/social-preview.png assets/interface/launch.png | grep pixel
git diff --stat -- assets
