"""Walk an .opj-style record stream: each record is <u32 LE size> '\\n' <size bytes> '\\n',
size 0 is a list end mark ('<u32 0> \\n' only). Reports where the walk breaks.

Usage: python3 -I walk_opj.py <file> [start offset, default: after the first line] [--show N]
"""
import struct
import sys

argv = sys.argv[1:]
show = 30
if '--show' in argv:
    i = argv.index('--show')
    show = int(argv[i + 1])
    del argv[i:i + 2]
args = argv
data = open(args[0], 'rb').read()
pos = int(args[1], 0) if len(args) > 1 else data.index(b'\n') + 1

n = 0
zeros = 0
sizes = []
while pos + 5 <= len(data):
    (size,) = struct.unpack_from('<I', data, pos)
    if data[pos + 4] != 0x0A:
        print(f'BREAK @{pos:#x}: no newline after size {size:#x}; next bytes {data[pos:pos + 32].hex(" ")}')
        break
    if size == 0:
        if n < show:
            print(f'  @{pos:#x} end mark')
        zeros += 1
        pos += 5
        continue
    end = pos + 5 + size
    if end >= len(data) or data[end] != 0x0A:
        print(f'BREAK @{pos:#x}: record of {size} bytes not closed by newline')
        break
    if n < show:
        body = data[pos + 5:pos + 5 + min(size, 24)]
        print(f'  @{pos:#x} rec {size}: {body.hex(" ")}')
    sizes.append(size)
    n += 1
    pos = end + 1
print(f'{n} records, {zeros} end marks, walked to {pos:#x} of {len(data):#x}')
