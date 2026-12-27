"""Fetch the single-window samples listed in window_samples.tsv (all from Zenodo, licences in
the third column) into a folder outside the repository.

    python3 -I tools/re/fetch_windows.py <dest dir>
    EXODUS_WINDOW_CORPUS=<dest dir> cargo test -p exodus-opj --test window_files

The files are only ever parsed, never run."""

import os
import sys
import time
import urllib.request

dest = sys.argv[1]
os.makedirs(dest, exist_ok=True)
with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "window_samples.tsv")) as f:
    rows = [line.rstrip("\n").split("\t") for line in f if line.strip()]
for name, url, _licence in rows:
    path = os.path.join(dest, os.path.basename(name))
    if os.path.exists(path):
        continue
    request = urllib.request.Request(url, headers={"User-Agent": "corpus-fetch"})
    with urllib.request.urlopen(request, timeout=120) as r, open(path + ".part", "wb") as out:
        out.write(r.read())
    os.rename(path + ".part", path)
    time.sleep(1.5)
print(len(rows), "samples in", dest)
