#!/bin/bash
# Fetch the four .opju files GitHub code search found, with each repo's license.
# Usage: fetch_github.sh <dest dir>   (the dir is recreated)
set -u
dest="$1"
rm -rf "$dest"
mkdir -p "$dest"

while read -r repo path; do
  name="${repo//\//__}__$(basename "$path")"
  # All four are stored in Git LFS: the contents API returns only the pointer.
  if curl -sfL "https://media.githubusercontent.com/media/$repo/HEAD/$path" -o "$dest/$name"; then
    license=$(gh api "repos/$repo" --jq '.license.spdx_id // "no license"')
    printf '%s\thttps://github.com/%s/blob/HEAD/%s\t%s\n' "$name" "$repo" "$path" "$license" >> "$dest/sources.tsv"
  else
    rm -f "$dest/$name"
    echo "failed: $repo $path" >&2
  fi
done <<EOF
Zhang-Zhaoji/SAM-finetuned-on-BTCV statdata/statdata.opju
Zhang-Zhaoji/SAM-finetuned-on-BTCV statdata/statdata2.opju
Raminyazdani/igem-saarland-2026-docking-comparison final_tasks/data/input/F01_Naresh_igem.opju
KelvinRyman/Post-processing-of-VASP-data withoutSOC.opju
EOF

cat "$dest/sources.tsv"
