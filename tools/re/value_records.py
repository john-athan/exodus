"""Collect the compressed value records of every .opju in a corpus.

A value record starts with the marker 05 1d ff ff 1d (seen in 15130472__Figure4_c_.opju and the
16 MB project). For each hit, print the file, offset, the 8 bytes after the marker, and the
first literal double if the bytes after the control byte read as one.

Usage: python3 -I value_records.py <corpus dir> [--dump N]   (N: bytes to dump per record)
"""
import collections
import os
import struct
import sys

argv = sys.argv[1:]
dump = 0
if '--dump' in argv:
    i = argv.index('--dump')
    dump = int(argv[i + 1])
    del argv[i:i + 2]
root = argv[0]

MARK = b'\x05\x1d\xff\xff\x1d'
heads = collections.Counter()
for dirpath, _, names in os.walk(root):
    for name in sorted(names):
        if not name.lower().endswith('.opju'):
            continue
        data = open(os.path.join(dirpath, name), 'rb').read()
        i = data.find(MARK)
        while i != -1:
            after = data[i + 5:i + 13]
            heads[after[:3].hex(' ')] += 1
            if dump:
                print(f'{name} @{i:#x}: {data[i:i + dump].hex(" ")}')
            i = data.find(MARK, i + 1)
print('bytes after the marker, most common first:')
for k, v in heads.most_common(25):
    print(f'  {v:5}  {k}')
