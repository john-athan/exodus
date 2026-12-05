"""List the numeric value blobs: tag 05 1d ff ff 1d 00 <n> 0c <control> <first double LE> ...

Prints file, offset, n, control byte, first value and the bytes after it, so blobs whose
values are predictable (integers, even steps) can be picked out.
Usage: python3 -I value_blobs.py <corpus dir> [--first V]  (only blobs whose first value is V)
"""
import os
import struct
import sys

argv = sys.argv[1:]
want = None
if '--first' in argv:
    i = argv.index('--first')
    want = float(argv[i + 1])
    del argv[i:i + 2]
TAG = b'\x05\x1d\xff\xff\x1d\x00'
for dirpath, _, names in os.walk(argv[0]):
    for name in sorted(names):
        if not name.lower().endswith('.opju'):
            continue
        data = open(os.path.join(dirpath, name), 'rb').read()
        i = data.find(TAG)
        while i != -1:
            n, mark, ctrl = data[i + 6], data[i + 7], data[i + 8]
            if mark == 0x0C:
                (v,) = struct.unpack_from('<d', data, i + 9)
                if want is None or v == want:
                    print(f'{name[:44]:44} @{i:#9x} n={n:#04x} ctrl={ctrl:08b} first={v!r:24} {data[i + 17:i + 41].hex(" ")}')
            i = data.find(TAG, i + 1)
