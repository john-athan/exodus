#!/bin/bash
# Compare every graph of many files with Origin's thumbnails and print the ranking, worst
# first. Usage: tools/re/thumbcheck.sh LIST [OUTDIR]
# LIST holds one path per line. OUTDIR gets ranking.tsv, log.txt and one folder of
# side-by-side pictures per file. EXODUS names the binary, JOBS the runs at once.
set -u
here=$(cd "$(dirname "$0")" && pwd)
list=${1:?usage: thumbcheck.sh LIST [OUTDIR]}
out=${2:-$(mktemp -d)}
bin=${EXODUS:-$here/../../target/release/exodus}
[ -x "$bin" ] || { echo "no binary at $bin: cargo build --release -p exodus-app" >&2; exit 1; }
mkdir -p "$out/runs"
export here out bin

# One file: its number in the list names its folder, so that two files of one name keep apart.
one() {
  n=$1
  file=$2
  dir=$out/runs/$n
  mkdir -p "$dir"
  "$here/memcap.sh" 2500 "$bin" --compare "$file" "$dir" >"$dir/lines.tsv" 2>"$dir/err.txt"
  status=$?
  # Exit 1 is a graph that could not be drawn, which has its own line.
  [ $status -le 1 ] || echo "exit $status: $file" >>"$out/log.txt"
}
export -f one

: >"$out/log.txt"
awk 'NF { printf "%d%c%s%c", ++n, 0, $0, 0 }' "$list" |
  xargs -0 -n 2 -P "${JOBS:-6}" bash -c 'one "$@"' _
{
  printf 'file\tgraph\tscore\tcolour\tgrey\thues\tfill\tlines\tlost\textra\tnear\tlevel\treason\toffset\tflags\tpicture\n'
  find "$out/runs" -name lines.tsv -exec cat {} + | sort -t "$(printf '\t')" -k3,3 -gr
} >"$out/ranking.tsv"
cut -f1-3,12,13,15 "$out/ranking.tsv"
echo "$(($(wc -l <"$out/ranking.tsv") - 1)) graphs, $(wc -l <"$out/log.txt" | tr -d ' ') files failed: $out/ranking.tsv" >&2
