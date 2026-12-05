"""LZ4 block decoder for poking at .opju bytes.

Decodes from a file offset until `want` bytes are produced (or the input runs out) and
prints how many input bytes it used, then the text.

Usage: python3 -I lz4.py <file> <hex offset> <want bytes>
"""
import sys

MAX_OUT = 1 << 24


def decode(data, pos, want):
    if want > MAX_OUT:
        raise ValueError(f'want {want} above {MAX_OUT}')
    out = bytearray()
    p = pos
    while len(out) < want:
        tok = data[p]
        p += 1
        lit = tok >> 4
        if lit == 15:
            while True:
                b = data[p]
                p += 1
                lit += b
                if b != 255:
                    break
        out += data[p:p + lit]
        p += lit
        if len(out) >= want:
            break
        off = data[p] | data[p + 1] << 8
        p += 2
        ml = tok & 15
        if ml == 15:
            while True:
                b = data[p]
                p += 1
                ml += b
                if b != 255:
                    break
        ml += 4
        if off == 0 or off > len(out):
            raise ValueError(f'bad offset {off} at {p - 2:#x}, out {len(out)}')
        for _ in range(ml):
            out.append(out[-off])
    return bytes(out), p


def main():
    data = open(sys.argv[1], 'rb').read()
    pos = int(sys.argv[2], 16)
    want = int(sys.argv[3])
    out, p = decode(data, pos, want)
    print(f'used {p - pos} bytes ({pos:#x}..{p:#x}), produced {len(out)}')
    print(out.decode('latin-1'))
    print(f'next: {data[p:p + 32].hex(" ")}')


if __name__ == '__main__':
    main()
