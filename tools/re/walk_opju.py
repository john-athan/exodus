"""Walk the record stream of an .opju block item by item and print what each item is,
stopping (with context) at the first byte the grammar does not know.

Grammar being tested:
  80 <varint LL> <LL token bytes, last one a zero-run opcode> <n> <n literals> ['\\n' if n]
                                         a token record (header as in .opj)
  00 00 00 00 0a                         end mark
  <varint L> <L bytes> 0a                a small raw record
Column records (n == 24) are followed by their value blob of the length in the trailer.

Usage: python3 -I walk_opju.py <file.opju> [max items] [start hex]
"""
import struct
import sys


def varint(data, p):
    v = 0
    s = 0
    while True:
        b = data[p]
        p += 1
        v |= (b & 0x7F) << s
        s += 7
        if not b & 0x80:
            return v, p
        if s > 63:
            raise ValueError('varint too long')


def token_record(data, pos):
    """pos at 0x80. Returns (expanded, trailer literals, next pos)."""
    ll, p = varint(data, pos + 1)
    end = p + ll
    out = bytearray()
    while p < end:
        op = data[p]
        p += 1
        if op & 0x80:
            out += bytes((op & 0x7F) + 3)
            if p == end:
                n = data[end]
                lits = data[end + 1:end + 1 + n]
                q = end + 1 + n
                return bytes(out), lits, q
            if data[p] & 0x80:
                continue
            n = data[p]
            p += 1
        else:
            n = op
        if p + n > end:
            raise ValueError(f'literal run crosses span end at {p:#x}')
        out += data[p:p + n]
        p += n
    raise ValueError('span does not end in a zero run')


def attrs(data, q):
    n, r = varint(data, q)
    if n == 0:
        return r
    body = data[r:r + n]
    print(f'     attrs {n}: {text(body[:80])!r}')
    if data[r + n] != 0x0A:
        print(f'     attrs not closed by newline: {data[r + n:r + n + 12].hex(" ")}')
    return r + n + 1


def text(b):
    return ''.join(chr(c) if 32 <= c < 127 else '.' for c in b)


def main():
    data = open(sys.argv[1], 'rb').read()
    limit = int(sys.argv[2]) if len(sys.argv) > 2 else 200
    tag = data.index(b'PrvwOPJU')
    (size,) = struct.unpack_from('<Q', data, tag + 8)
    start = tag + 16
    end = start + size
    if len(sys.argv) > 3:
        p = int(sys.argv[3], 16)
    else:
        (g,) = struct.unpack_from('<I', data, start)
        p = start + 5 + g + 1 + 5
    print(f'block {start:#x}..{end:#x}')
    for _ in range(limit):
        if p >= end:
            print(f'@{p:#x} end of block')
            break
        if data[p:p + 5] == b'\0\0\0\0\n':
            print(f'@{p:#x} END')
            p += 5
            continue
        if data[p] == 0x80:
            try:
                h, lits, q = token_record(data, p)
            except (ValueError, IndexError) as e:
                print(f'@{p:#x} bad token record: {e}')
                break
            name = h[2:27].split(b'\0')[0]
            if len(lits) == 24:
                (blen,) = struct.unpack_from('<Q', lits, 8)
                assert data[q] == 0x0A
                q += 1
                print(f'@{p:#x} COLUMN hdr {len(h)} name {text(h[0x58:0x58 + 25].split(bytes(1))[0])} blob {blen}')
                q += blen
                q = attrs(data, q)
                print(f'     after column: {data[q:q + 6].hex(" ")}')
                if data[q:q + 3] == bytes(3):
                    q += 3
            else:
                print(f'@{p:#x} REC {len(h)} +{len(lits)} lits {lits[:24].hex(" ")} | {h[:24].hex(" ")} {text(name)!r}')
                if lits:
                    if data[q] != 0x0A:
                        print(f'   no newline after literals: {data[q:q + 16].hex(" ")}')
                        break
                    q += 1
                q = attrs(data, q)
            p = q
            continue
        try:
            n, q = varint(data, p)
        except (ValueError, IndexError):
            n, q = -1, p
        if 0 <= n and q + n < end and data[q + n] == 0x0A:
            print(f'@{p:#x} RAW {n}: {data[q:q + min(n, 48)].hex(" ")} {text(data[q:q + min(n, 48)])}')
            p = q + n + 1
            continue
        print(f'@{p:#x} UNKNOWN: {data[p:p + 64].hex(" ")}')
        print(f'   {text(data[p:p + 64])}')
        break


if __name__ == '__main__':
    main()
