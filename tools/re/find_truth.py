"""Find Zenodo records that publish an Origin file next to a plain-data file with the same stem
(csv, txt, dat, xlsx, xls): those pairs are ground truth for decoding the column values.

Usage: python3 -I find_truth.py <cands.json> <out.json>
"""
import collections
import json
import sys
import time
import urllib.request

cands = json.load(open(sys.argv[1]))
records = sorted({v['rec'] for v in cands.values()})
DATA = ('.csv', '.txt', '.dat', '.xlsx', '.xls', '.tsv')
found = []
for rec in records:
    req = urllib.request.Request(f'https://zenodo.org/api/records/{rec}',
                                 headers={'Accept': 'application/json', 'User-Agent': 'corpus-search'})
    for attempt in range(4):
        try:
            d = json.load(urllib.request.urlopen(req, timeout=30))
            break
        except Exception:
            time.sleep(15 * (attempt + 1))
    else:
        print('failed', rec, file=sys.stderr)
        continue
    files = d.get('files', [])
    stems = collections.defaultdict(dict)
    for f in files:
        key = f['key']
        low = key.lower()
        for ext in ('.opju', '.opj') + DATA:
            if low.endswith(ext):
                stems[low[: -len(ext)]][ext] = (key, f['size'], f['links']['self'])
    for stem, exts in stems.items():
        origin = [e for e in ('.opju', '.opj') if e in exts]
        plain = [e for e in DATA if e in exts]
        if origin and plain:
            found.append(dict(record=rec, stem=stem, origin={e: exts[e] for e in origin},
                              plain={e: exts[e] for e in plain}))
    time.sleep(1.2)
json.dump(found, open(sys.argv[2], 'w'), indent=1)
print(len(found), 'pairs in', len({f['record'] for f in found}), 'records')
for f in sorted(found, key=lambda f: min(v[1] for v in f['origin'].values()))[:15]:
    print(f['record'], f['stem'], {e: v[1] for e, v in f['origin'].items()}, {e: v[1] for e, v in f['plain'].items()})
