"""Walk value blobs by the layout of docs/format/opju.md and tally where each one stops.

After `05 <varint rows>` come items until the rows are covered:
  ff ff <varint count> <u8 kind> runs      a segment of `count` cells
  00 00 <value code>                       one number
  01 00 <varint len> <bytes>               one text
A run is `<varint x>`: x odd stores (x+1)/2 cells, x even one cell repeated x/2 times.
Kind 0 (numbers): several stored cells are `<level> <FPC>`, every other cell a value code.
Kind 1 (text): every text is `<varint len> <bytes>`; an empty text is an empty cell.
A value code is 9n + 8 and the top n bytes of the double (n = 1..8), 0x64 (+0.0) or
0x65 (missing). The blob ends with `ce fa` right after the last item.

Usage: python3 -I layout.py <dump.tsv> [status] [--col <file prefix> <column>]
The dump has one line per column record: file, name, rows, status, header hex, blob hex,
record offset (written by dump_columns.rs). Run under memcap.sh.
"""
import collections
import struct
import sys

sys.path.insert(0, __import__('os').path.dirname(__import__('os').path.abspath(__file__)))
from blobs import rows, varint  # noqa: E402
from fpc import fpc_decode  # noqa: E402

CODES = {9 * n + 8: n for n in range(1, 9)}
ZERO = {0x64, 0x65}


class Stop(Exception):
    pass


def value(b, p):
    code = b[p]
    if code in CODES:
        n = CODES[code]
        raw = bytes(8 - n) + b[p + 1:p + 1 + n]
        if len(raw) != 8:
            raise Stop('value past end')
        return struct.unpack('<d', raw)[0], p + 1 + n, code
    if code in ZERO:
        return ('z%02x' % code), p + 1, code
    raise Stop(f'value code {code:#04x}')


MAX_ROWS = 1 << 22  # as the Rust decoder: a repeat costs no bytes, so rows are capped


def walk(b, nrows, log):
    r, p = varint(b, 1)
    if r > MAX_ROWS:
        raise Stop('rows over the cap')
    cells = []
    while len(cells) < r:
        tag = b[p:p + 2]
        if tag == b'\x00\x00':
            v, p, code = value(b, p + 2)
            log['single %02x' % code] += 1
            cells.append(v)
            continue
        if tag == b'\x01\x00':
            ln, p = varint(b, p + 2)
            if p + ln > len(b):
                raise Stop('string past end')
            cells.append(b[p:p + ln])
            log['single text len %s' % min(ln, 3)] += 1
            p += ln
            continue
        if tag != b'\xff\xff':
            raise Stop('item tag ' + b[p:p + 3].hex(' '), p)
        cnt, p = varint(b, p + 2)
        kind = b[p]
        p += 1
        if cnt == 0 or cnt > r - len(cells):
            raise Stop('segment count')
        got = 0
        while got < cnt:
            x, p = varint(b, p)
            m = (x + 1) // 2 if x % 2 else x // 2
            if m == 0 or got + m > cnt:
                raise Stop(f'run of {m} in kind {kind}, {cnt - got} left')
            if kind == 0 and x % 2:
                log[f'odd run m={min(m, 3)} next {b[p]:02x}' if b[p] != 0x0C else f'odd run m={min(m, 3)} level 0c'] += 1
            if kind == 0 and m == 1 and x == 1:
                v, p, code = value(b, p)
                cells.append(v)
                log['k0 one value %02x' % code] += 1
            elif kind == 0 and x % 2:
                vals, p = fpc_decode(b, p + 1, m, b[p])
                cells += vals
                log['k0 fpc'] += 1
            elif kind == 0:
                v, p, code = value(b, p)
                cells += [v] * m
                log['k0 repeat %02x' % code] += 1
            elif kind == 1 and x % 2:
                for _ in range(m):
                    ln, p = varint(b, p)
                    if p + ln > len(b):
                        raise Stop('string past end')
                    cells.append(b[p:p + ln])
                    p += ln
                log['k1 strings'] += 1
            elif kind == 1:
                ln, p = varint(b, p)
                if p + ln > len(b):
                    raise Stop('string past end')
                cells += [b[p:p + ln]] * m
                p += ln
                log['k1 repeat len %s' % min(ln, 3)] += 1
            else:
                raise Stop(f'kind {kind}')
            got += m
        log[f'after kind {kind}: {b[p:p + 1].hex()}'] += 1
    q = p
    if b[q:q + 2] != b'\xce\xfa':
        raise Stop('no ce fa: ' + b[p:p + 6].hex(' '))
    if q + 2 != len(b):
        raise Stop('ce fa before the end')
    return cells


def main():
    path = sys.argv[1]
    if '--col' in sys.argv:
        i = sys.argv.index('--col')
        fpre, cname = sys.argv[i + 1], sys.argv[i + 2]
        for f, name, n, st, head, blob, off in rows(path):
            if f.startswith(fpre) and name == cname:
                log = collections.Counter()
                cells = walk(blob, n, log)
                print(f, name, n, st, dict(log))
                print(cells)
        return
    status = sys.argv[2] if len(sys.argv) > 2 and not sys.argv[2].startswith('--') else None
    show = int(sys.argv[sys.argv.index('--show') + 1]) if '--show' in sys.argv else 0
    out = collections.Counter()
    log = collections.Counter()
    ex = {}
    for f, name, n, st, head, blob, off in rows(path, status):
        if blob[:1] != b'\x05':
            out[(st, 'codec %02x' % blob[0])] += 1
            continue
        try:
            walk(blob, n, log)
            key = (st, 'ok')
        except Stop as e:
            key = (st, str(e))
        except (ValueError, IndexError) as e:
            key = (st, 'err ' + str(e)[:50])
        out[key] += 1
        ex.setdefault(key, []).append((f, name, n))
    for k, v in out.most_common(60):
        print(f'{v:6}  {k}  {ex.get(k, [None])[0]}')
    print()
    for k, v in sorted(log.items()):
        print(f'{v:8}  {k}')
    if show:
        for k, v in out.most_common(60):
            if k[1] != 'ok':
                print(k, ex.get(k, [])[:show])


if __name__ == '__main__':
    main()
