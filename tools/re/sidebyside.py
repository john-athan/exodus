"""Put two PNGs next to each other: Origin's thumbnail left, ours right, both 600 px wide.

Uses macOS `sips` to resample and zlib + struct for the PNG reading and writing (no PIL).

Usage: python3 -I sidebyside.py <left.png> <right.png> <out.png> [width]
"""
import os
import struct
import subprocess
import sys
import tempfile
import zlib

MAX_PIXELS = 40_000_000


def read_png(path):
    d = open(path, 'rb').read()
    if d[:8] != b'\x89PNG\r\n\x1a\n':
        raise ValueError(f'{path}: not a PNG')
    q, idat, hdr, plte = 8, [], None, None
    while q + 12 <= len(d):
        (n,) = struct.unpack_from('>I', d, q)
        if n > len(d) - q - 12:
            raise ValueError('chunk beyond file')
        k = d[q + 4:q + 8]
        body = d[q + 8:q + 8 + n]
        if k == b'IHDR':
            hdr = struct.unpack('>IIBBBBB', body)
        elif k == b'PLTE':
            plte = body
        elif k == b'IDAT':
            idat.append(body)
        elif k == b'IEND':
            break
        q += 12 + n
    w, h, depth, ctype, _, _, inter = hdr
    if depth != 8 or inter != 0 or ctype not in (0, 2, 3, 4, 6) or w * h > MAX_PIXELS:
        raise ValueError(f'{path}: unsupported PNG {hdr}')
    ch = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}[ctype]
    raw = zlib.decompress(b''.join(idat))
    stride = w * ch
    if len(raw) != (stride + 1) * h:
        raise ValueError('bad IDAT size')
    rows, prev = [], bytearray(stride)
    for y in range(h):
        f = raw[y * (stride + 1)]
        cur = bytearray(raw[y * (stride + 1) + 1:(y + 1) * (stride + 1)])
        if f == 1:
            for i in range(ch, stride):
                cur[i] = (cur[i] + cur[i - ch]) & 255
        elif f == 2:
            for i in range(stride):
                cur[i] = (cur[i] + prev[i]) & 255
        elif f == 3:
            for i in range(stride):
                a = cur[i - ch] if i >= ch else 0
                cur[i] = (cur[i] + ((a + prev[i]) >> 1)) & 255
        elif f == 4:
            for i in range(stride):
                a = cur[i - ch] if i >= ch else 0
                b = prev[i]
                c = prev[i - ch] if i >= ch else 0
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pr = a if pa <= pb and pa <= pc else (b if pb <= pc else c)
                cur[i] = (cur[i] + pr) & 255
        elif f != 0:
            raise ValueError('bad filter')
        rows.append(cur)
        prev = cur
    out = []
    for r in rows:  # to RGB over white
        o = bytearray()
        if ctype == 2:
            o = r
        elif ctype == 0:
            for v in r:
                o += bytes((v, v, v))
        elif ctype == 3:
            for v in r:
                o += plte[3 * v:3 * v + 3]
        else:
            for i in range(0, stride, ch):
                if ctype == 4:
                    v, a = r[i], r[i + 1]
                    px = (v, v, v)
                else:
                    px, a = (r[i], r[i + 1], r[i + 2]), r[i + 3]
                o += bytes((c * a + 255 * (255 - a)) // 255 for c in px)
        out.append(bytes(o))
    return w, h, out


def write_png(path, w, rows):
    raw = b''.join(b'\0' + r for r in rows)

    def chunk(k, b):
        return struct.pack('>I', len(b)) + k + b + struct.pack('>I', zlib.crc32(k + b))

    with open(path, 'wb') as f:
        f.write(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', w, len(rows), 8, 2, 0, 0, 0))
                + chunk(b'IDAT', zlib.compress(raw, 6)) + chunk(b'IEND', b''))


def sized(path, width, tmp, tag):
    out = os.path.join(tmp, tag + '.png')
    subprocess.run(['sips', '-s', 'format', 'png', '--resampleWidth', str(width), path, '--out', out],
                   check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    return read_png(out)


def main():
    if len(sys.argv) not in (4, 5):
        sys.exit(__doc__)
    left, right, out = sys.argv[1:4]
    width = int(sys.argv[4]) if len(sys.argv) == 5 else 600
    with tempfile.TemporaryDirectory() as tmp:
        lw, lh, lr = sized(left, width, tmp, 'l')
        rw, rh, rr = sized(right, width, tmp, 'r')
    h = max(lh, rh)
    gap = bytes((200, 200, 200)) * 6
    pad = bytes((235, 235, 235)) * width
    rows = []
    for y in range(h):
        a = lr[y] if y < lh else pad
        b = rr[y] if y < rh else pad
        rows.append(a + gap + b)
    write_png(out, 2 * width + 6, rows)


if __name__ == '__main__':
    main()
