"""Tokenise an .opju block into items without assuming the nesting, to find the grammar.

Items, tried in this order at each position:
  T<n>[+k]   token record `80 <varint LL> ...`, n expanded bytes, k trailer literals
             (a 24-literal trailer is followed by '\\n' and its blob: shown as C)
  E          `00 00 00 00 0a`
  R<n>       raw record `<varint n> <n bytes> 0a`, n > 0
  0          a single zero byte
  ?          anything else: prints context and stops

Usage: python3 -I items.py <file.opju> [max items] [start hex]
"""
import struct
import sys

sys.path.insert(0, __file__.rsplit('/', 1)[0])
from walk_opju import token_record, varint  # noqa: E402


def text(b):
    return ''.join(chr(c) if 32 <= c < 127 else '.' for c in b)


def main():
    data = open(sys.argv[1], 'rb').read()
    limit = int(sys.argv[2]) if len(sys.argv) > 2 else 400
    tag = data.index(b'PrvwOPJU')
    (size,) = struct.unpack_from('<Q', data, tag + 8)
    start = tag + 16
    end = start + size
    if len(sys.argv) > 3:
        p = int(sys.argv[3], 16)
    else:
        (g,) = struct.unpack_from('<I', data, start)
        p = start + 5 + g + 1 + 5
    line = []
    for _ in range(limit):
        if p >= end:
            line.append('|END OF BLOCK')
            break
        at = p
        if data[p] == 0x80:
            try:
                h, lits, q = token_record(data, p)
                if len(lits) == 24 and data[q] == 0x0A:
                    (blen,) = struct.unpack_from('<Q', lits, 8)
                    if blen < end - q:
                        line.append(f'\n@{at:#x} C{len(h)}:{text(h[0x58:0x58 + 25].split(bytes(1))[0])}[{blen}]')
                        p = q + 1 + blen
                        continue
                tag_ = text(h[2:20].split(bytes(1))[0])
                s = f'\n@{at:#x} T{len(h)}+{len(lits)}'
                if tag_:
                    s += f'({tag_})'
                if lits:
                    s += f'[{text(lits[:20])}]'
                    if data[q] == 0x0A:
                        q += 1
                    else:
                        s += '(no nl)'
                line.append(s)
                p = q
                continue
            except (ValueError, IndexError):
                pass
        if data[p:p + 5] == b'\0\0\0\0\n':
            line.append('E')
            p += 5
            continue
        try:
            n, q = varint(data, p)
        except (ValueError, IndexError):
            n, q = 0, p
        if n > 0 and q + n < end and data[q + n] == 0x0A:
            body = data[q:q + n]
            line.append(f'R{n}<{text(body[:24])}>')
            p = q + n + 1
            continue
        if data[p] == 0:
            line.append('0')
            p += 1
            continue
        line.append(f'\n? @{p:#x}: {data[p:p + 48].hex(" ")}  {text(data[p:p + 48])}')
        break
    print(' '.join(line))


if __name__ == '__main__':
    main()
