"""Summarise an Origin file corpus by the format header in each file's first line.

.opj files start with 'CPYA <version> <build>', .opju files with 'CPYUA <version> <build>'.
Usage: python3 -I survey.py <dir>...
"""
import collections
import os
import sys

by_header = collections.Counter()
by_kind = collections.Counter()
bad = []
total = 0
for root_dir in sys.argv[1:]:
    for root, _, files in os.walk(root_dir):
        for name in files:
            if not name.lower().endswith(('.opj', '.opju')):
                continue
            path = os.path.join(root, name)
            with open(path, 'rb') as f:
                head = f.read(64).split(b'\n', 1)[0]
            parts = head.decode('latin-1').split()
            if len(parts) >= 2 and parts[0] in ('CPYA', 'CPYUA'):
                by_header[(parts[0], parts[1])] += 1
                by_kind[parts[0]] += 1
            else:
                bad.append((name, head[:20]))
            total += 1

print(f'{total} files; kinds: {dict(by_kind)}')
for (kind, version), n in sorted(by_header.items(), key=lambda kv: (kv[0][0], float(kv[0][1].replace(',', '.')))):
    print(f'  {kind:5} {version:8} {n}')
if bad:
    print('not an Origin header:')
    for name, head in bad:
        print('  ', name, head)
