"""Expand one zero-run record of an .opju block and print it next to the .opj dataset header
layout, field by field.

Tokens: <0x80 | zeros> <count> <count literal bytes>, until a byte without the high bit.
Usage: python3 -I expand.py <block file> <offset of the first token> [pad to N]
"""
import struct
import sys

data = open(sys.argv[1], 'rb').read()
pos = int(sys.argv[2], 0)
pad = int(sys.argv[3]) if len(sys.argv) > 3 else 0
out = bytearray()
while data[pos] & 0x80:
    zeros, count = data[pos] & 0x7F, data[pos + 1]
    out += bytes(zeros) + data[pos + 2:pos + 2 + count]
    pos += 2 + count
print(f'decoded {len(out)} bytes, stopped at @{pos:#x} on {data[pos]:#04x}')
out += bytes(max(0, pad - len(out)))

FIELDS = [  # offset, name, format (from the .opj dataset header, build 4.3330)
    (0x00, 'u16 @0', '<H'), (0x02, 'u32 @2', '<I'), (0x06, 'u32 @6', '<I'),
    (0x0A, 'u16 @A', '<H'), (0x16, 'data type', '<H'), (0x18, 'type u', '<B'),
    (0x19, 'total rows', '<I'), (0x1D, 'first row', '<I'), (0x21, 'last row', '<I'),
    (0x3D, 'value size', '<B'), (0x58, 'name', '25s'),
]
for off, name, fmt in FIELDS:
    if off + struct.calcsize(fmt) <= len(out):
        (v,) = struct.unpack_from(fmt, out, off)
        print(f'  {off:#04x} {name:12} {v!r}')
print(out.hex(' '))
