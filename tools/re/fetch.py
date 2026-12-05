import json, os, sys, time, urllib.request, collections, re
cands = json.load(open(sys.argv[1])); dest = sys.argv[2]
os.makedirs(dest, exist_ok=True)
by = collections.defaultdict(list)
for url, v in cands.items():
    if v['lic'] in ('cc-by-4.0', 'cc-zero') and v['size'] <= 60e6:
        by[v['rec']].append((v['size'], url, v))
manifest = []
for rec, fs in by.items():
    for size, url, v in sorted(fs, key=lambda x: x[0])[:3]:
        name = f"{rec}__" + re.sub(r'[^A-Za-z0-9._-]+', '_', v['key'])
        path = os.path.join(dest, name)
        if not os.path.exists(path):
            for attempt in range(4):
                try:
                    req = urllib.request.Request(url, headers={'User-Agent': 'corpus-fetch'})
                    with urllib.request.urlopen(req, timeout=120) as r, open(path + '.part', 'wb') as o:
                        o.write(r.read())
                    os.rename(path + '.part', path); break
                except Exception as e:
                    print('retry', name, e, file=sys.stderr); time.sleep(10 * (attempt + 1))
            time.sleep(1)
        manifest.append(dict(file=name, source=url, record=f"https://zenodo.org/records/{rec}", license=v['lic'], title=v['title'], published=v['date']))
json.dump(manifest, open(os.path.join(dest, 'manifest.json'), 'w'), indent=1)
print(len(manifest), 'files')
