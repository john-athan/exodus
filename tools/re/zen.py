import json, sys, time, urllib.request, urllib.parse
out = {}
for q in ['opju', 'opj', 'origin project file', 'OriginPro', 'Origin file', 'filetype:opju', 'filetype:opj']:
    for page in range(1, 9):
        url = 'https://zenodo.org/api/records?' + urllib.parse.urlencode({'q': q, 'size': 25, 'page': page})
        req = urllib.request.Request(url, headers={'Accept': 'application/json', 'User-Agent': 'corpus-search'})
        try:
            d = json.load(urllib.request.urlopen(req, timeout=30))
        except Exception as e:
            print('err', q, page, e, file=sys.stderr); break
        hits = d['hits']['hits']
        if not hits: break
        for h in hits:
            for f in h.get('files', []):
                k = f['key']
                if k.lower().endswith(('.opju', '.opj')):
                    out[f['links']['self']] = dict(rec=h['id'], key=k, size=f['size'], lic=(h['metadata'].get('license') or {}).get('id'), date=h['metadata']['publication_date'], title=h['metadata']['title'][:80])
        time.sleep(0.5)
json.dump(out, open(sys.argv[1], 'w'), indent=1)
print(len(out), 'files')
