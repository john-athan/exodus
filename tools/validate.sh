#!/bin/sh
# Every check ordinate has, in one script. CI, `oss check ordinate` and every agent run this.
#   --corpus   also require the corpus of real Origin files (ORDINATE_CORPUS,
#              default ~/Downloads/opju-corpus); without it corpus tests skip.
set -eu
cd "$(dirname "$0")/.."

if [ "${1:-}" = "--corpus" ]; then
  export ORDINATE_REQUIRE_CORPUS=1
fi

# Platform crates only build on their own OS: elsewhere they are left out, and CI runs this
# script once per OS so each is checked where it compiles.
skip=""
[ "$(uname)" = "Darwin" ] || skip="--exclude ordinate-platform-mac"

fail=0
step() { printf '\n== %s\n' "$1"; }
check() { if "$@"; then echo "ok"; else echo "FAILED: $*"; fail=1; fi; }

step "format"
check cargo fmt --all --check

step "clippy, all warnings denied"
check cargo clippy --workspace $skip --all-targets --quiet -- -D warnings

step "tests"
check cargo test --workspace $skip --quiet

step "no dependencies outside the workspace"
check sh -c 'cargo metadata --format-version 1 --no-deps | python3 -I -c "
import json, sys
bad = [(p[\"name\"], d[\"name\"]) for p in json.load(sys.stdin)[\"packages\"]
       for d in p[\"dependencies\"] if not d[\"name\"].startswith(\"ordinate-\")]
for p, d in bad:
    print(f\"{p} depends on {d}\")
sys.exit(1 if bad else 0)"'

exit $fail
