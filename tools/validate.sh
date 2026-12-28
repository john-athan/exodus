#!/bin/sh
# Every check Exodus has, in one script. CI, `oss check Exodus` and every agent run this.
#   --no-windows  skip the Windows cross-checks that a Mac or Linux run adds (they need the
#              msvc target: rustup target add x86_64-pc-windows-msvc)
#   --corpus   also require the corpus of real Origin files (EXODUS_CORPUS,
#              default ~/Downloads/opju-corpus); without it corpus tests skip.
set -eu
cd "$(dirname "$0")/.."

windows=1
for a in "$@"; do
  case "$a" in
    --corpus) export EXODUS_REQUIRE_CORPUS=1 ;;
    --no-windows) windows=0 ;;
  esac
done

# Platform crates only build on their own OS: elsewhere they are left out, and CI runs this
# script once per OS so each is checked where it compiles.
skip=""
case "$(uname)" in
  Darwin) ;;
  *) skip="--exclude exodus-platform-mac" ;;
esac
# On Windows itself (Git Bash) the whole Windows part runs natively above; on a Mac or Linux
# the Windows code is type-checked and linted for the msvc target, which needs no Windows.
native_windows=0
case "$(uname)" in MINGW*|MSYS*|CYGWIN*) native_windows=1 ;; esac

fail=0
step() { printf '\n== %s\n' "$1"; }
check() { if "$@"; then echo "ok"; else echo "FAILED (exit $?): $*"; fail=1; fi; }

step "format"
check cargo fmt --all --check

step "clippy, all warnings denied"
check cargo clippy --workspace $skip --all-targets --quiet -- -D warnings

step "tests"
check cargo test --workspace $skip --quiet --no-fail-fast

if [ "$native_windows" = 1 ]; then
  step "windows: graphical launcher"
  check cargo clippy -p exodus-app --features windows-gui --quiet -- -D warnings
elif [ "$windows" = 1 ]; then
  target=x86_64-pc-windows-msvc
  if rustup target list --installed 2>/dev/null | grep -q "^$target\$"; then
    step "windows: check and clippy for $target"
    check cargo clippy --workspace --exclude exodus-platform-mac --target "$target" --all-targets --quiet -- -D warnings
    check cargo clippy -p exodus-app --target "$target" --features windows-gui --quiet -- -D warnings
  else
    echo "skipped the Windows cross-check: rustup target add $target"
  fi
fi

# The web build: the app and its web layer type-checked and linted for WebAssembly (every
# platform crate but its own left out), then, where a headless Chrome for Testing is named in
# $CHROME, the page run end to end: tools/build-web.sh, then tools/web-check.mjs.
wasm=wasm32-unknown-unknown
if PATH="$HOME/.cargo/bin:$PATH" rustup target list --installed 2>/dev/null | grep -q "^$wasm\$"; then
  step "web: clippy for $wasm"
  check env PATH="$HOME/.cargo/bin:$PATH" cargo clippy --workspace --exclude exodus-platform-mac --exclude exodus-platform-win --target "$wasm" --quiet -- -D warnings
  if [ -n "${CHROME:-}" ] && command -v bun >/dev/null 2>&1; then
    step "web: build and end to end check"
    check tools/build-web.sh
    check bun tools/web-check.mjs
  else
    echo "skipped the web end to end check: needs CHROME (Chrome for Testing) and bun"
  fi
else
  echo "skipped the web check: rustup target add $wasm"
fi

# CI on Windows sets EXODUS_SHOTS to a folder: the corpus-free scripts run once more through
# the real binary and leave their log and PNGs there, for the run to upload.
if [ -n "${EXODUS_SHOTS:-}" ]; then
  step "scripts through the binary, shots in $EXODUS_SHOTS"
  check cargo build --quiet -p exodus-app --bin exodus
  bin=${CARGO_TARGET_DIR:-target}/debug/exodus
  [ -x "$bin" ] || bin="$bin.exe"
  for s in $(grep -El '^# file: (synth|example):' crates/app/tests/scripts/*.txt); do
    name=$(basename "$s" .txt)
    mkdir -p "$EXODUS_SHOTS/$name"
    check "$bin" --script "$(sed -n 's/^# file: //p' "$s" | head -1)" "$s" "$EXODUS_SHOTS/$name"
  done
fi

step "no dependencies outside the workspace"
check sh -c 'cargo metadata --format-version 1 --no-deps | python3 -I -c "
import json, sys
bad = [(p[\"name\"], d[\"name\"]) for p in json.load(sys.stdin)[\"packages\"]
       for d in p[\"dependencies\"] if not d[\"name\"].startswith(\"exodus-\")]
for p, d in bad:
    print(f\"{p} depends on {d}\")
sys.exit(1 if bad else 0)"'

exit $fail
