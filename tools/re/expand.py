"""Expand the zero-run encoded records of an .opju.

Encoding (worked out against the .opj column header, see docs/format/opju.md):
  n < 0x80            n literal bytes follow
  0x80 | k, n         k + 3 zero bytes, then n literal bytes
A record is framed as 80 <LL> <tokens>; the first record after the global header in nearly
every corpus file is a column header.

Usage:
  python3 -I expand.py <file.opju>                  check the first record of one file
  python3 -I expand.py --corpus <dir> [size]        check all files: decoded size and next byte
"""
import collections
import os
import struct
import sys


def expand(data, pos, want):
    """Decode tokens from pos until `want` bytes are produced. Returns (bytes, end pos)."""
    out = bytearray()
    while len(out) < want:
        c = data[pos]
        if c & 0x80:
            out += bytes((c & 0x7F) + 3)
            pos += 1
        n = data[pos]
        out += data[pos + 1:pos + 1 + n]
        pos += 1 + n
    return bytes(out), pos


def first_record(data):
    p = data.find(b'PrvwOPJU')
    q = p + 16
    (gh,) = struct.unpack_from('<I', data, q)
    return q + 5 + gh + 1 + 5


def main():
    if sys.argv[1] == '--corpus':
        root = sys.argv[2]
        size = int(sys.argv[3]) if len(sys.argv) > 3 else 147
        stats = collections.Counter()
        for name in sorted(os.listdir(root)):
            if not name.endswith('.opju'):
                continue
            data = open(os.path.join(root, name), 'rb').read()
            q = first_record(data)
            if data[q] != 0x80:
                stats['not framed with 80'] += 1
                continue
            try:
                out, end = expand(data, q + 2, size)
            except IndexError:
                stats['ran off the end'] += 1
                continue
            name_field = out[0x58:0x58 + 25].split(b'\0')[0]
            exact = len(out) == size
            stats[f'decoded exactly {size}: {exact}, next byte {data[end]:#04x}, '
                  f'name printable: {name_field.isascii() and len(name_field) > 0}'] += 1
        for k, v in stats.most_common():
            print(f'{v:4}  {k}')
        return
    data = open(sys.argv[1], 'rb').read()
    q = first_record(data)
    out, end = expand(data, q + 2, 147)
    print(f'decoded {len(out)} bytes, next byte {data[end]:#04x}')
    print(out.hex(' '))
    print('name:', out[0x58:0x58 + 25].split(b'\0')[0])


if __name__ == '__main__':
    main()
