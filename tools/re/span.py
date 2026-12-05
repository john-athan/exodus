"""Decode one `80 <LL>` token span of an .opju at a file offset and print what follows.

A span is LL token bytes: `n` (< 0x80) then n literals, or `0x80|k` (k + 3 zeros) then `n`
literals; the last token is a zero-run opcode whose literal count sits just after the span.

Usage: python3 -I span.py <file.opju> <hex offset of the 80 byte> [bytes of context after]
"""
import sys


def span(data, pos):
    """pos: offset of the 0x80 marker. Returns (expanded, count byte offset) or raises."""
    assert data[pos] == 0x80, f'{data[pos]:#x} at {pos:#x}'
    ll = data[pos + 1]
    p = pos + 2
    end = p + ll
    out = bytearray()
    while p < end:
        op = data[p]
        p += 1
        if op & 0x80:
            out += bytes((op & 0x7F) + 3)
            if p == end:
                return bytes(out), end
        if op & 0x80:
            if data[p] & 0x80:
                continue  # a zero run directly followed by another opcode
            n = data[p]
            p += 1
        else:
            n = op
        if p + n > end:
            raise ValueError(f'literal run crosses span end at {p:#x}')
        out += data[p:p + n]
        p += n
    raise ValueError('span does not end in a zero run')


def main():
    data = open(sys.argv[1], 'rb').read()
    pos = int(sys.argv[2], 16)
    ctx = int(sys.argv[3]) if len(sys.argv) > 3 else 64
    out, cb = span(data, pos)
    print(f'span @{pos:#x}: {len(out)} bytes expanded, count byte @{cb:#x} = {data[cb]}')
    for i in range(0, len(out), 16):
        print(f'  {i:04x}: {out[i:i + 16].hex(" ")}')
    print(f'after: {data[cb:cb + ctx].hex(" ")}')


if __name__ == '__main__':
    main()
