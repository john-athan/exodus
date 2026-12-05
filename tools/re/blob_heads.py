"""For the first column of each standard .opju, print rows and value size from the decoded
column header, and the head of the value blob that follows, so the blob header can be read.

Usage: python3 -I blob_heads.py <corpus dir> [head bytes, default 20]
"""
import os
import struct
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from expand import expand, first_record  # noqa: E402

root = sys.argv[1]
head = int(sys.argv[2]) if len(sys.argv) > 2 else 20
for name in sorted(os.listdir(root)):
    if not name.endswith('.opju'):
        continue
    d = open(os.path.join(root, name), 'rb').read()
    q = first_record(d)
    if d[q] != 0x80 or d[q + 2] != 0x03:
        continue
    rec, end = expand(d, q + 2, 171)
    if len(rec) != 171 or d[end] != 0x0A:
        continue
    rows = struct.unpack_from('<I', rec, 0x19)[0]
    vsize = rec[0x3D]
    blob_len = struct.unpack_from('<Q', rec, 147 + 8)[0]
    blob = d[end + 1:end + 1 + blob_len]
    print(f'{name[:30]:30} rows {rows:6} vsize {vsize:2} blob {blob_len:6} | {blob[:head].hex(" ")}')
