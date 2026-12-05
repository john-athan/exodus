"""Count the token records found by scan_records over the corpus by expanded size and
trailer length, with one example file each.

Usage: python3 -I survey_records.py <corpus dir> [min size]
"""
import collections
import os
import struct
import sys

sys.path.insert(0, __file__.rsplit('/', 1)[0])
from walk_opju import token_record  # noqa: E402


def records(data, least):
    tag = data.index(b'PrvwOPJU')
    (size,) = struct.unpack_from('<Q', data, tag + 8)
    start = tag + 16
    end = start + size
    (g,) = struct.unpack_from('<I', data, start)
    p = start + 5 + g + 1 + 5
    while p < end:
        if data[p] != 0x80:
            p += 1
            continue
        try:
            h, lits, q = token_record(data, p)
        except (ValueError, IndexError):
            p += 1
            continue
        if len(h) < least or q > end:
            p += 1
            continue
        if len(lits) == 24 and data[q] == 0x0A:
            (blen,) = struct.unpack_from('<Q', lits, 8)
            if blen < end - q:
                q += 1 + blen
        yield p, h, lits, q
        p = q


def main():
    root = sys.argv[1]
    least = int(sys.argv[2]) if len(sys.argv) > 2 else 20
    count = collections.Counter()
    example = {}
    for name in sorted(os.listdir(root)):
        if not name.endswith('.opju'):
            continue
        data = open(os.path.join(root, name), 'rb').read()
        for p, h, lits, q in records(data, least):
            k = (len(h), len(lits) if len(lits) in (0, 24) else 'n', h[:3].hex())
            count[k] += 1
            example.setdefault(k, f'{name[:40]} @{p:#x}')
    for k, v in sorted(count.items(), key=lambda x: -x[1])[:80]:
        print(f'{v:7}  size {k[0]:5} lits {k[1]!s:3} head {k[2]}  e.g. {example[k]}')


if __name__ == '__main__':
    main()
