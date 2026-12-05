"""Check the FPC decoding on the first column of every standard .opju: does the stream end
exactly at the blob's 'ce fa' end marker, and are the values finite?

Usage: python3 -I fpc_corpus.py <corpus dir>
"""
import collections
import math
import os
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from expand import expand, first_record  # noqa: E402
from fpc import fpc_decode  # noqa: E402

MISSING = -1.23456789e-300


def varint(buf, pos):
    v = shift = 0
    while True:
        b = buf[pos]
        pos += 1
        v |= (b & 0x7F) << shift
        shift += 7
        if not b & 0x80:
            return v, pos


def parse_blob(blob, rows):
    """05 <rows> then segments: <u16 flag> <count> <type> <k> [payload], until 'ce fa'.
    Type 0: <level> + FPC stream of `count` doubles. Type 1: `count` empty cells."""
    if blob[0] != 0x05:
        raise ValueError('codec byte')
    n, pos = varint(blob, 1)
    if n != rows:
        raise ValueError(f'blob rows {n} != header rows {rows}')
    vals, segs = [], []
    while blob[pos:] != b'\xce\xfa' and len(vals) < rows:
        flag = blob[pos:pos + 2]
        pos += 2
        count, pos = varint(blob, pos)
        kind = blob[pos]
        pos += 1
        k, pos = varint(blob, pos)
        segs.append((flag.hex(), count, kind, k))
        # a misread count must fail here, not allocate billions of cells
        if count > rows - len(vals):
            raise ValueError(f'segment count {count} exceeds the {rows - len(vals)} rows left')
        if kind == 0:
            level = blob[pos]
            got, pos = fpc_decode(blob, pos + 1, count, level)
            vals += got
        elif kind == 1:
            vals += [MISSING] * count
        else:
            raise ValueError(f'segment type {kind}')
    if blob[pos:pos + 1] == b'\x00' and blob[pos + 1:] == b'\xce\xfa':
        pos += 1
    return vals, pos, segs


stats = collections.Counter()
odd = []
for name in sorted(os.listdir(sys.argv[1])):
    if not name.endswith('.opju'):
        continue
    d = open(os.path.join(sys.argv[1], name), 'rb').read()
    q = first_record(d)
    if d[q] != 0x80 or d[q + 2] != 0x03:
        stats['first record not a column header'] += 1
        continue
    rec, end = expand(d, q + 2, 171)
    rows = struct.unpack_from('<I', rec, 0x19)[0]
    blob_len = struct.unpack_from('<Q', rec, 147 + 8)[0]
    blob = d[end + 1:end + 1 + blob_len]
    if blob[:1] != b'\x05':
        stats[f'codec byte {blob[:1].hex()}'] += 1
        continue
    try:
        vals, pos, segs = parse_blob(blob, rows)
    except (IndexError, ValueError) as e:
        stats['segment parse failed'] += 1
        odd.append((name, f'{e} | head {blob[:16].hex(" ")}'))
        continue
    tail = blob[pos:]
    finite = all(math.isfinite(v) for v in vals)
    key = f'rows covered: {len(vals) == rows}, ends on ce fa: {tail == b"\\xce\\xfa"}, finite: {finite}'
    stats[key] += 1
    if tail != b'\xce\xfa' or len(vals) != rows:
        odd.append((name, f'rows {rows} got {len(vals)} segs {segs} tail {tail[:12].hex(" ")} | head {blob[:16].hex(" ")}'))
for k, v in stats.most_common():
    print(f'{v:4}  {k}')
for name, why in odd[:12]:
    print('  ', name[:40], why)
