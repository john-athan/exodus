"""Look for columns that prove the value rules of docs/format/opju.md.

A cell written with a value code (not FPC) is checked against cells FPC decoded on its own:
  progression   a value-coded cell inside an exact arithmetic progression of FPC cells
  equal-before  a repeat run whose value has the same 64 bits as the FPC cell before it
  zero/missing  a 0x64 / 0x65 run right after an FPC +0.0 / missing value
Prints counts and the first examples of each.

Usage: python3 -I truth.py <dump.tsv>   (run under memcap.sh)
"""
import collections
import struct
import sys

sys.path.insert(0, __import__('os').path.dirname(__import__('os').path.abspath(__file__)))
from blobs import rows, varint  # noqa: E402
from fpc import fpc_decode  # noqa: E402
from layout import value  # noqa: E402

MISSING = 0x81AA74FE1C132C0E


def bits(x):
    return struct.unpack('<Q', struct.pack('<d', x))[0]


def cells_with_source(b):
    """[(value or 'z64'/'z65' or bytes, source)] for a 05 blob, or None."""
    r, p = varint(b, 1)
    if r > 1 << 22:
        return None
    out = []
    while len(out) < r:
        tag = b[p:p + 2]
        if tag == b'\x00\x00':
            v, p, code = value(b, p + 2)
            out.append((v, 'single'))
            continue
        if tag == b'\x01\x00':
            ln, p = varint(b, p + 2)
            out.append((b[p:p + ln], 'text'))
            p += ln
            continue
        if tag != b'\xff\xff':
            return None
        cnt, p = varint(b, p + 2)
        kind = b[p]
        p += 1
        if cnt > r - len(out):
            return None
        got = 0
        while got < cnt:
            x, p = varint(b, p)
            m = (x + 1) // 2 if x % 2 else x // 2
            if m == 0 or got + m > cnt:
                return None
            if kind == 0 and x % 2 and m > 1:
                vals, p = fpc_decode(b, p + 1, m, b[p])
                out += [(v, 'fpc') for v in vals]
            elif kind == 0:
                v, p, code = value(b, p)
                out += [(v, 'one' if x % 2 else f'rep{len(out)}')] * m
            else:
                for _ in range(m if x % 2 else 1):
                    ln, p = varint(b, p)
                    out += [(b[p:p + ln], 'text')] * (1 if x % 2 else m)
                    p += ln
            got += m
    return out


def main():
    c = collections.Counter()
    ex = collections.defaultdict(list)
    for f, name, n, st, head, blob, off in rows(sys.argv[1]):
        if blob[:1] != b'\x05':
            continue
        try:
            cells = cells_with_source(blob)
        except Exception:
            continue
        if not cells:
            continue
        for i, (v, s) in enumerate(cells):
            if s in ('single', 'one') and isinstance(v, float) and 2 <= i < len(cells) - 2:
                win = cells[i - 2:i + 3]
                if all(isinstance(w[0], float) for w in win) and all(w[1] == 'fpc' for k, w in enumerate(win) if k != 2):
                    a, b2, _, d, e = (w[0] for w in win)
                    step = b2 - a
                    if step and d - b2 == 2 * step and e - d == step:
                        k = f'progression {s}: value {"=" if v == b2 + step else "!="} b + step'
                        c[k] += 1
                        ex[k].append((f, name, i, a, b2, v, d, e))
            if s.startswith('rep') and i > 0 and cells[i - 1][1] != s:
                pv, ps = cells[i - 1]
                if ps != 'fpc' or not isinstance(pv, float):
                    continue
                if isinstance(v, str):
                    k = f'{v} after fpc ' + ('+0' if bits(pv) == 0 else 'missing' if bits(pv) == MISSING else 'other')
                else:
                    k = 'repeat after fpc: ' + ('equal bits' if bits(pv) == bits(v) else 'differs')
                c[k] += 1
                ex[k].append((f, name, i, pv, v))
    for k, v in sorted(c.items()):
        print(f'{v:7}  {k}')
        for e in ex[k][:3]:
            print('          ', e)


if __name__ == '__main__':
    main()
