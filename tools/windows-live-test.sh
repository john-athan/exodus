#!/bin/sh
# The live-window test: the Windows build opens a real window on a generated project and sends
# it real messages (resize, mouse, typing, Ctrl+Z, wheel, context menu, clipboard, DPI), saving
# what the window shows after each step as <outdir>/NN-step.png with a log.txt. Exits 1 and names
# the failing step when one had no effect. Needs a desktop session: run it on Windows only
# (CI job `windows`; the screen of windows-latest is enough).
#   tools/windows-live-test.sh [outdir]      default: $EXODUS_SHOTS/live-window or shots/live-window
set -eu
cd "$(dirname "$0")/.."

out=${1:-${EXODUS_SHOTS:-shots}/live-window}
cargo build --quiet -p exodus-app --bin exodus
bin=${CARGO_TARGET_DIR:-target}/debug/exodus
[ -x "$bin" ] || bin="$bin.exe"
mkdir -p "$out"
# The limit is for a window that hangs: a run takes seconds.
timeout 150 "$bin" --selftest-window synth:400x6 "$out"
