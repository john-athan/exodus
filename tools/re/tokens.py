"""Print the zero-run tokens of an .opju from a file offset, one per line, with the running
expanded length, so record boundaries can be looked for by eye.

Usage: python3 -I tokens.py <file.opju> <hex offset of first token> [max tokens]
"""
import sys


def main():
    data = open(sys.argv[1], 'rb').read()
    p = int(sys.argv[2], 16)
    limit = int(sys.argv[3]) if len(sys.argv) > 3 else 60
    total = 0
    for _ in range(limit):
        if p >= len(data):
            break
        at = p
        op = data[p]
        p += 1
        zeros = 0
        if op & 0x80:
            zeros = (op & 0x7F) + 3
            n = data[p]
            p += 1
        else:
            n = op
        lit = data[p:p + n]
        p += n
        total += zeros + n
        shown = lit[:40]
        text = ''.join(chr(b) if 32 <= b < 127 else '.' for b in shown)
        print(f'{at:#07x} z{zeros:<4} n{n:<4} sum{total:<6} {shown.hex(" ")}  {text}')


if __name__ == '__main__':
    main()
