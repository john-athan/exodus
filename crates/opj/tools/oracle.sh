#!/bin/bash
# Compares our decoding of every .opj in the corpus with liborigin's (GPL, test tool only, never
# part of the repo): builds tools/oracle_dump.cpp against a liborigin clone with the system c++,
# dumps both sides in one canonical line format and diffs them.
#
#   tools/oracle.sh [--full] [LIBORIGIN_DIR]
#
# LIBORIGIN_DIR defaults to $LIBORIGIN, then ./liborigin next to this script. Work files go to
# $ORACLE_WORK (default: a fresh temp dir). The corpus is read only.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
full=""
if [ "${1:-}" = "--full" ]; then full="--full"; shift; fi
lib=${1:-${LIBORIGIN:-$here/liborigin}}
corpus=${ORDINATE_CORPUS:-$HOME/Downloads/opju-corpus}
work=${ORACLE_WORK:-$(mktemp -d)}
[ -d "$lib" ] || { echo "liborigin clone not found at $lib (set LIBORIGIN)" >&2; exit 2; }
[ -d "$corpus" ] || { echo "corpus not found at $corpus" >&2; exit 2; }
mkdir -p "$work/inc" "$work/ours" "$work/theirs"
cat > "$work/inc/config.h" <<'H'
#define LIBORIGIN_VERSION_MAJOR 3
#define LIBORIGIN_VERSION_MINOR 0
#define LIBORIGIN_VERSION_PATCH 4
#define LIBORIGIN_VERSION ((3 << 24) | (0 << 16) | (4 << 8))
#define LIBORIGIN_VERSION_STRING "3.0.4"
H
if [ ! -x "$work/oracle_dump" ]; then
  c++ -std=c++17 -O1 -w -I"$work/inc" -I"$lib" -o "$work/oracle_dump" \
    "$here/oracle_dump.cpp" "$lib/OriginFile.cpp" "$lib/OriginParser.cpp" "$lib/OriginAnyParser.cpp"
fi
if [ -n "${ORACLE_OURS:-}" ]; then ours=$ORACLE_OURS; else
  (cd "$root" && cargo build -q --release -p ordinate-opj --example oracle_dump)
  ours="$root/target/release/examples/oracle_dump"
fi
total=0; match=0; order_diff=0; : > "$work/report.txt"
for f in "$corpus"/*.opj "$corpus"/*.OPJ "$corpus"/reader-tests/*.opj; do
  [ -f "$f" ] || continue
  b=$(basename "$f")
  total=$((total + 1))
  "$work/oracle_dump" $full "$f" 2>/dev/null | LC_ALL=C sort > "$work/theirs/$b.txt" || true
  "$ours" $full "$f" 2>"$work/ours/$b.err" | LC_ALL=C sort > "$work/ours/$b.txt" || true
  # ORDER lines are compared separately: we keep the layer's column order, liborigin the
  # order of the dataset records (see Decoder::workbook in src/decode.rs).
  grep -v '^ORDER' "$work/theirs/$b.txt" > "$work/theirs/$b.core"
  grep -v '^ORDER' "$work/ours/$b.txt" > "$work/ours/$b.core"
  if ! cmp -s <(grep '^ORDER' "$work/theirs/$b.txt") <(grep '^ORDER' "$work/ours/$b.txt") 2>/dev/null; then
    order_diff=$((order_diff + 1))
  fi
  if cmp -s "$work/theirs/$b.core" "$work/ours/$b.core"; then
    match=$((match + 1))
  else
    tags=$(diff "$work/theirs/$b.core" "$work/ours/$b.core" | grep '^[<>]' | cut -c3- | cut -f1 | LC_ALL=C sort -u | tr '\n' ' ')
    echo "DIFF $b: $tags" >> "$work/report.txt"
  fi
done
cat "$work/report.txt"
echo "differing sections:"
sed 's/^[^:]*: //' "$work/report.txt" | tr ' ' '\n' | grep . | LC_ALL=C sort | uniq -c
echo "files: $total, identical to liborigin: $match, different: $((total - match)); column order differs in $order_diff (work dir: $work)"
