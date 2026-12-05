"""Extract every embedded PNG of an .opju and name it after the window that holds it.

Origin writes one PNG thumbnail per window: it is the last part of the window's raw tail
record (24-byte head, then the PNG). The name comes from walking the record tree with
grammar.py (the window header names the window, the tail record bounds the PNG). When the
walk fails, images are still written, as <NNN>_unnamed.png.

Usage: python3 -I thumbs.py <file.opju> <outdir>
Prints one line per image: index, offset, size, window, how it was associated.
"""
import importlib.util
import os
import re
import struct
import sys

SIG = b'\x89PNG\r\n\x1a\n'
MAX_IMAGES = 10000


def png_end(d, p):
    """End offset of the PNG that starts at p (parsing chunks up to IEND), or None."""
    q = p + 8
    n = len(d)
    while True:
        if q + 12 > n:
            return None
        (ln,) = struct.unpack_from('>I', d, q)
        if ln > n - q - 12:  # refuse a chunk longer than the file
            return None
        kind = d[q + 4:q + 8]
        if not re.fullmatch(rb'[A-Za-z]{4}', kind):
            return None
        q += 12 + ln
        if kind == b'IEND':
            return q


def find_pngs(d):
    out = []
    i = 0
    while len(out) < MAX_IMAGES:
        i = d.find(SIG, i)
        if i < 0:
            break
        e = png_end(d, i)
        if e is None:
            i += 8
            continue
        out.append((i, e))
        i = e
    return out


def window_tails(d):
    """[(name, tail_start, tail_end)] from the grammar walk, or [] when it fails."""
    here = os.path.dirname(os.path.abspath(__file__))
    spec = importlib.util.spec_from_file_location('grammar', os.path.join(here, 'grammar.py'))
    g = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(g)
    spans = []
    orig = g.W.raw

    def raw(self, what):
        start = self.p
        r = orig(self, what)
        if what == 'window tail':
            spans.append((start, self.p))
        return r

    g.W.raw = raw
    try:
        _, names, _, _, _, _ = g.walk(d, False)
    except (g.Bad, IndexError, struct.error, ValueError):
        names, spans[:] = [], []
    g.W.raw = orig
    return [(n, a, b) for n, (a, b) in zip(names, spans)] if len(names) == len(spans) else []


def safe(name):
    s = re.sub(r'[^A-Za-z0-9._-]', '_', name)[:60].strip('.')
    return s or 'window'


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    d = open(sys.argv[1], 'rb').read()
    out = sys.argv[2]
    os.makedirs(out, exist_ok=True)
    tails = window_tails(d)
    for k, (a, b) in enumerate(find_pngs(d)):
        owner = [n for n, s, e in tails if s <= a and b <= e]
        name = owner[0] if len(owner) == 1 else None
        how = 'tail record' if name else 'unassociated'
        fn = f'{k:03d}_{safe(name) if name else "unnamed"}.png'
        with open(os.path.join(out, fn), 'wb') as f:
            f.write(d[a:b])
        print(f'{k:03d}\t{a}\t{b - a}\t{name}\t{how}\t{fn}')


if __name__ == '__main__':
    main()
