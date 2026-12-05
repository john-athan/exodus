#!/bin/bash
# Copy the .opj test files of the open-source Origin readers into the corpus,
# prefixed by project, with a sources file naming where each set came from.
set -eu
src="$1"
dest="$2"
mkdir -p "$dest"

copy() {
  local prefix="$1" dir="$2"
  for f in "$dir"/*.opj; do
    cp "$f" "$dest/${prefix}__$(basename "$f")"
  done
}

copy labplot   "$src/labplot/tests/import_export/Project/data"
copy liborigin "$src/gerlachs__liborigin/tests/examples"
copy Ropj      "$src/aitap__Ropj/inst"
copy openopj   "$src/jgonera__openopj/support"

cat > "$dest/sources.tsv" <<EOF
labplot__*	https://invent.kde.org/education/labplot/-/tree/master/tests/import_export/Project/data	GPL-2.0-or-later (repo)
liborigin__*	https://github.com/gerlachs/liborigin/tree/master/tests/examples	GPL-3.0 (repo)
Ropj__*	https://github.com/aitap/Ropj/tree/master/inst	GPL-3.0 (repo)
openopj__*	https://github.com/jgonera/openopj/tree/master/support	see repo
EOF

ls "$dest" | grep -c '\.opj$'
