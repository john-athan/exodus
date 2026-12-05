"""Print hex context around every occurrence of a byte string in a file.

Usage: python3 -I ctx.py <file> <ascii needle> [before] [after] [max hits]
"""
import sys


def main():
    data = open(sys.argv[1], 'rb').read()
    needle = sys.argv[2].encode('latin-1')
    before = int(sys.argv[3]) if len(sys.argv) > 3 else 32
    after = int(sys.argv[4]) if len(sys.argv) > 4 else 64
    limit = int(sys.argv[5]) if len(sys.argv) > 5 else 10
    i = data.find(needle)
    hits = 0
    while i >= 0 and hits < limit:
        a = max(0, i - before)
        chunk = data[a:i + after]
        t = ''.join(chr(c) if 32 <= c < 127 else '.' for c in chunk)
        print(f'@{i:#x} (from {a:#x})')
        print('  ' + chunk.hex(' '))
        print('  ' + t)
        hits += 1
        i = data.find(needle, i + 1)


if __name__ == '__main__':
    main()
