"""Find every plausible token record (`80 <varint LL> <tokens>`) in an .opju block and print
them in order with the bytes between them, to see the skeleton of the stream.

A candidate counts when its span decodes exactly (last token a zero-run opcode) and the
expanded size is at least `min` bytes. Column records (24-literal trailer) skip their blob.

Usage: python3 -I scan_records.py <file.opju> [min size] [max gap bytes shown]
"""
import struct
import sys

sys.path.insert(0, __file__.rsplit('/', 1)[0])
from walk_opju import token_record  # noqa: E402


def text(b):
    return ''.join(chr(c) if 32 <= c < 127 else '.' for c in b)


def main():
    data = open(sys.argv[1], 'rb').read()
    least = int(sys.argv[2]) if len(sys.argv) > 2 else 20
    show = int(sys.argv[3]) if len(sys.argv) > 3 else 48
    tag = data.index(b'PrvwOPJU')
    (size,) = struct.unpack_from('<Q', data, tag + 8)
    start = tag + 16
    end = start + size
    (g,) = struct.unpack_from('<I', data, start)
    p = start + 5 + g + 1 + 5
    last = p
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
        gap = data[last:p]
        if gap:
            print(f'   gap {len(gap)}: {gap[:show].hex(" ")}  {text(gap[:show])}')
        kind = ''
        if len(lits) == 24:
            (blen,) = struct.unpack_from('<Q', lits, 8)
            if data[q] == 0x0A and blen < end - q:
                q += 1 + blen
                kind = f'column {text(h[0x58:0x58 + 25].split(bytes(1))[0])} blob {blen}'
        if not kind:
            kind = f'+{len(lits)} lits {text(lits[:32])!r} head {h[:8].hex(" ")} name2 {text(h[2:27].split(bytes(1))[0])!r}'
        print(f'@{p:#x} rec {len(h)} {kind}')
        last = q
        p = q
    print(f'   tail gap {end - last}')


if __name__ == '__main__':
    main()
