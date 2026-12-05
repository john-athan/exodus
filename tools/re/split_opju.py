"""Split an .opju into its parts: header line, preamble record, the PrvwOPJU block, the rest.

Layout seen so far:
  'CPYUA <version> <build>\\n'
  <1-byte size N> <N bytes preamble> '\\n'
  'PrvwOPJU' <u64 LE size S> <S bytes, starting with an .opj-style global header>
  <rest>

Writes <out>/block.opj (the block, behind a synthetic 'CPYA' header line so .opj readers
accept it) and <out>/rest.bin, and prints the offsets.
Usage: python3 -I split_opju.py <file.opju> <out dir>
"""
import os
import struct
import sys

path, out = sys.argv[1], sys.argv[2]
data = open(path, 'rb').read()
nl = data.index(b'\n')
header = data[:nl].decode('latin-1')
pos = nl + 1
pre_len = data[pos]
preamble = data[pos + 1:pos + 1 + pre_len]
pos = pos + 1 + pre_len
assert data[pos] == 0x0A, f'no newline after preamble at {pos:#x}: {data[pos]:#x}'
pos += 1
assert data[pos:pos + 8] == b'PrvwOPJU', f'no PrvwOPJU at {pos:#x}: {data[pos:pos + 8]!r}'
(size,) = struct.unpack_from('<Q', data, pos + 8)
start = pos + 16
end = start + size
print(f'{header!r}; file {len(data)} bytes')
print(f'preamble {pre_len} bytes: {preamble.hex(" ")}')
print(f'PrvwOPJU block @{start:#x}..{end:#x} ({size} bytes, {100 * size / len(data):.1f} % of file)')
print(f'rest @{end:#x}: {len(data) - end} bytes, starts {data[end:end + 48].hex(" ")}')

os.makedirs(out, exist_ok=True)
version, build = header.split()[1:3]
with open(os.path.join(out, 'block.opj'), 'wb') as f:
    f.write(f'CPYA {version} {build} W64 #\n'.encode())
    f.write(data[start:end])
with open(os.path.join(out, 'rest.bin'), 'wb') as f:
    f.write(data[end:])
