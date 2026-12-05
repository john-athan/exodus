"""Test the zero-run hypothesis on the compact records of an .opju block.

Hypothesis: a token is <0x80 | zeros> <literal count> <literal bytes>, meaning `zeros` zero
bytes followed by the literals. Prints the token stream from an offset with the running
decoded length, so the record boundary (147 bytes for a 4.3330 column header) shows.

Usage: python3 -I zrun.py <file> <offset> [max tokens]
"""
import sys

data = open(sys.argv[1], 'rb').read()
pos = int(sys.argv[2], 0)
limit = int(sys.argv[3]) if len(sys.argv) > 3 else 40
out = 0
for _ in range(limit):
    b = data[pos]
    if not b & 0x80:
        print(f'@{pos:#x} non-token byte {b:#04x}; decoded so far {out}')
        break
    zeros = b & 0x7F
    count = data[pos + 1]
    lit = data[pos + 2:pos + 2 + count]
    out += zeros + count
    print(f'@{pos:#x} zeros {zeros:3} lit {count:3} -> {out:4}  {lit[:20].hex(" ")}')
    pos += 2 + count
