"""Print, per .opju build, the first bytes after the global header inside PrvwOPJU, to see
whether the record encoding changes between Origin versions.

Usage: python3 -I first_records.py <corpus dir> [bytes, default 40]
"""
import collections
import os
import struct
import sys

root = sys.argv[1]
n = int(sys.argv[2]) if len(sys.argv) > 2 else 40
seen = collections.defaultdict(list)
for dirpath, _, names in os.walk(root):
    for name in sorted(names):
        if not name.lower().endswith('.opju'):
            continue
        path = os.path.join(dirpath, name)
        data = open(path, 'rb').read()
        nl = data.index(b'\n')
        build = data[:nl].decode('latin-1').split()[1].replace(',', '.')
        p = data.find(b'PrvwOPJU')
        if p < 0:
            seen[build].append((name, 'no PrvwOPJU'))
            continue
        q = p + 16
        (gh,) = struct.unpack_from('<I', data, q)
        q += 5 + gh + 1 + 5  # size, newline, header, newline, end mark
        seen[build].append((name, data[q:q + n].hex(' ')))
for build in sorted(seen, key=float):
    rows = seen[build]
    print(f'{build}  ({len(rows)} files)')
    for name, hexs in rows[:3]:
        print(f'   {name[:34]:34} {hexs}')
