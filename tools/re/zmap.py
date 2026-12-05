"""Map an Origin file: every zlib stream (offset, compressed and inflated size, first bytes),
and the raw bytes between streams.

Usage: python3 -I zmap.py <file> [--gaps N]   (N: how many gap bytes to show, default 48)
"""
import sys
import zlib

path = sys.argv[1]
show = int(sys.argv[sys.argv.index('--gaps') + 1]) if '--gaps' in sys.argv else 48
data = open(path, 'rb').read()
print(f'{path}: {len(data)} bytes')

pos = 0
i = 0
while i < len(data) - 2:
    if data[i] == 0x78 and data[i + 1] in (0x01, 0x5E, 0x9C, 0xDA) and ((data[i] << 8) | data[i + 1]) % 31 == 0:
        d = zlib.decompressobj()
        try:
            out = d.decompress(data[i:])
        except zlib.error:
            i += 1
            continue
        if not d.eof:
            i += 1
            continue
        used = len(data) - i - len(d.unused_data)
        gap = data[pos:i]
        print(f'  gap @{pos:#x} len {len(gap)}: {gap[:show].hex(" ")}{" ..." if len(gap) > show else ""}')
        print(f'  ZLIB @{i:#x} {used} -> {len(out)}: {out[:40]!r}')
        pos = i = i + used
        continue
    i += 1
gap = data[pos:]
print(f'  tail @{pos:#x} len {len(gap)}: {gap[:show].hex(" ")}{" ..." if len(gap) > show else ""}')
