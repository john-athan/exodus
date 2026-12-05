"""Walk an .opju block by the .opj record grammar, with the .opju record framings:

  80 <varint LL> <LL token bytes>          T: token-coded payload, no newline
  81 <varint dlen> <varint clen> <clen>    L: LZ4 block of dlen bytes
  <varint L> [<L bytes> 0a]                R: raw payload; L = 0 is the empty record
  <u32 size> 0a [<size bytes> 0a]          K: the classic .opj framing (global header, end
                                           marks, folder names)

Tokens: 0x00-0x7f n literals; 0x80-0xbf (b & 0x3f) + 3 zeros; 0xc0-0xff (b & 0x3f) + 3 copies
of the next byte.

Usage: python3 -I grammar.py <file.opju> [-v]
"""
import struct
import sys

MAX_OUT = 1 << 26


class Bad(Exception):
    pass


def varint(data, p):
    v = 0
    s = 0
    while True:
        if p >= len(data):
            raise Bad(f'varint runs off the end at {p:#x}')
        b = data[p]
        p += 1
        v |= (b & 0x7F) << s
        s += 7
        if not b & 0x80:
            return v, p
        if s > 63:
            raise Bad(f'varint too long at {p:#x}')


def tokens(data, p, end):
    out = bytearray()
    while p < end:
        op = data[p]
        p += 1
        if op < 0x80:
            if p + op > end:
                raise Bad(f'literal run crosses the span end at {p:#x}')
            out += data[p:p + op]
            p += op
        elif op < 0xC0:
            out += bytes((op & 0x3F) + 3)
        else:
            if p >= end:
                raise Bad(f'repeat without its byte at {p:#x}')
            out += bytes([data[p]]) * ((op & 0x3F) + 3)
            p += 1
        if len(out) > MAX_OUT:
            raise Bad('expansion too large')
    return bytes(out)


def lz4(data, p, want, end):
    out = bytearray()
    while len(out) < want:
        if p >= end:
            raise Bad(f'lz4 runs past its block at {p:#x}')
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
            raise Bad(f'lz4 offset {off} at {p - 2:#x}')
        for _ in range(ml):
            out.append(out[-off])
    if len(out) != want or p != end:
        raise Bad(f'lz4 block: {len(out)} of {want} bytes, ended {p:#x} not {end:#x}')
    return bytes(out)


class W:
    def __init__(self, data, start, end, verbose):
        self.d = data
        self.p = start
        self.end = end
        self.v = verbose
        self.depth = 0
        self.sig = {}

    def log(self, what):
        if self.v:
            print('  ' * self.depth + what)

    def head(self, what):
        k, payload = self.rec(what)
        if k != 'T':
            raise Bad(f'{what}: a {k} record at {self.p:#x}, expected a token record')
        return k, payload

    def raw(self, what):
        """A record that is always raw: <varint L> [<L bytes> 0a]."""
        d, p = self.d, self.p
        k = self.try_classic()
        if k is not None:
            n, payload = k
            self.p = p + 5 + (n + 1 if n else 0)
            self.log(f'@{p:#x} {what}: K{n}')
            return 'K', payload
        n, q = varint(d, p)
        if n == 0:
            self.p = q
            self.log(f'@{p:#x} {what}: 00')
            return '0', b''
        if q + n >= self.end or d[q + n] != 0x0A:
            raise Bad(f'{what}: raw record of {n} at {p:#x} not closed by a newline')
        self.p = q + n + 1
        self.log(f'@{p:#x} {what}: R{n} {txt(d[q:q + min(n, 40)])!r}')
        return 'R', d[q:q + n]

    def rec(self, what):
        """One record in any of the T, L, R framings. Returns (kind, payload)."""
        d, p = self.d, self.p
        at = p
        if p >= self.end:
            raise Bad(f'{what}: end of block at {p:#x}')
        k = self.try_classic()
        if k is not None:
            n, payload = k
            self.p = p + 5 + (n + 1 if n else 0)
            kind = 'K'
        elif d[p] == 0x80:
            ll, q = varint(d, p + 1)
            payload = tokens(d, q, q + ll)
            self.p = q + ll
            kind = 'T'
        elif d[p] == 0x81:
            dlen, q = varint(d, p + 1)
            clen, q = varint(d, q)
            if clen == dlen:
                payload = d[q:q + clen]
            else:
                payload = lz4(d, q, dlen, q + clen)
            self.p = q + clen
            kind = 'L'
        else:
            n, q = varint(d, p)
            if n == 0:
                self.p = q
                kind, payload = '0', b''
            else:
                if q + n >= self.end or d[q + n] != 0x0A:
                    raise Bad(f'{what}: raw record of {n} at {at:#x} not closed by a newline')
                payload = d[q:q + n]
                self.p = q + n + 1
                kind = 'R'
        self.log(f'@{at:#x} {what}: {kind}{len(payload)} {txt(payload[:40])!r}')
        return kind, payload

    def try_classic(self):
        d, p = self.d, self.p
        if p + 5 > self.end or d[p + 4] != 0x0A:
            return None
        (n,) = struct.unpack_from('<I', d, p)
        if n == 0:
            return 0, b''
        if p + 5 + n >= self.end or d[p + 5 + n] != 0x0A:
            return None
        return n, d[p + 5:p + 5 + n]

    def count_classic(self, what):
        d, p = self.d, self.p
        if d[p + 4] != 0x0A:
            raise Bad(f'{what}: no classic count at {p:#x}')
        (n,) = struct.unpack_from('<I', d, p)
        self.log(f'@{p:#x} {what}: {n}')
        self.p = p + 5
        return n

    def classic(self, what):
        d, p = self.d, self.p
        (n,) = struct.unpack_from('<I', d, p)
        if d[p + 4] != 0x0A:
            raise Bad(f'{what}: no classic record at {p:#x}: {d[p:p + 12].hex(" ")}')
        if n == 0:
            self.p = p + 5
            self.log(f'@{p:#x} {what}: K-end')
            return b''
        if p + 5 + n >= self.end or d[p + 5 + n] != 0x0A:
            raise Bad(f'{what}: classic record of {n} at {p:#x} not closed')
        self.p = p + 6 + n
        self.log(f'@{p:#x} {what}: K{n} {txt(d[p + 5:p + 5 + min(n, 40)])!r}')
        return d[p + 5:p + 5 + n]

    def is_classic_end(self):
        return self.d[self.p:self.p + 5] == b'\0\0\0\0\n'

    def is_list_end(self):
        return self.d[self.p:self.p + 6] == b'\0\0\0\0\0\n'

    def list_end(self, what):
        if not self.is_list_end():
            raise Bad(f'{what}: no list end at {self.p:#x}: {self.d[self.p:self.p + 16].hex(" ")}')
        self.log(f'@{self.p:#x} {what}')
        self.p += 6

    def is_empty(self):
        return self.d[self.p] == 0

    def string(self, what):
        """A name or label: <varint L> <L bytes> 0a, the newline also when L is 0."""
        n, q = varint(self.d, self.p)
        if n == 0 and self.d[q] != 0x0A:
            self.log(f'@{self.p:#x} {what}: absent')
            self.p = q
            return b''
        if q + n >= self.end or self.d[q + n] != 0x0A:
            raise Bad(f'{what}: string of {n} at {self.p:#x} not closed by a newline')
        s = self.d[q:q + n]
        self.log(f'@{self.p:#x} {what}: S{n} {txt(s[:40])!r}')
        self.p = q + n + 1
        return s

    def count(self, what):
        n, q = varint(self.d, self.p)
        self.log(f'@{self.p:#x} {what}: count {n}')
        self.p = q
        return n


def txt(b):
    return ''.join(chr(c) if 32 <= c < 127 else '.' for c in b)


def walk(data, verbose):
    tag = data.index(b'PrvwOPJU')
    (size,) = struct.unpack_from('<Q', data, tag + 8)
    start = tag + 16
    w = W(data, start, start + size, verbose)
    w.classic('global header')
    if w.classic('global end') != b'':
        raise Bad('no end mark after the global header')
    datasets = 0
    while not w.is_list_end():
        k, h = w.head('dataset header')
        k2, tr = w.rec('dataset data')
        if len(tr) == 24:
            (blen,) = struct.unpack_from('<Q', tr, 8)
            if blen != 0x2222222222222222:
                w.log(f'@{w.p:#x} blob {blen}')
                w.p += blen
        elif k2 == '0':
            raise Bad(f'dataset without trailer at {w.p:#x}: blob length unknown here')
        for i in range(4):
            w.raw(f'dataset extra {i}')
        datasets += 1
    w.list_end('datasets end')
    w.rec('before windows')
    windows = []
    while not w.is_list_end():
        w.depth = 1
        k, h = w.head('window header')
        name = h[2:27].split(b'\0')[0]
        windows.append(txt(name))
        w.string('window label')
        w.raw('window storage')
        w.raw('window extra')
        while not w.is_list_end():
            w.depth = 2
            w.head('layer header')
            w.string('layer name')
            w.raw('layer storage')
            w.raw('layer extra')
            w.depth = 3
            annotations(w, 0)
            while not w.is_list_end():
                w.head('curve header')
                w.raw('curve storage')
                w.raw('curve data')
                w.rec('curve extra')
            w.list_end('curves end')
            for lst in ('axis breaks', 'x params', 'y params', 'z params'):
                while not w.is_list_end():
                    w.rec(lst)
                w.list_end(lst + ' end')
            w.rec('layer tail')
        w.depth = 1
        w.list_end('layers end')
        w.raw('window tail')
    w.depth = 0
    w.list_end('windows end')
    w.rec('before parameters')
    params = 0
    while w.d[w.p] != 0:
        nl = w.d.index(b'\n', w.p)
        if w.d[nl + 9] != 0x0A:
            raise Bad(f'parameter value not closed at {nl + 9:#x}')
        w.log(f'@{w.p:#x} parameter {txt(w.d[w.p:nl])}')
        w.p = nl + 10
        params += 1
    if w.d[w.p:w.p + 2] != b'\0\n':
        raise Bad(f'no parameter end line at {w.p:#x}')
    w.p += 2
    w.classic('parameters end')
    w.rec('before notes')
    notes = []
    while not w.is_list_end():
        w.depth = 1
        w.head('note header')
        label = w.string('note label')
        notes.append(txt(label.split(b'\0')[0]))
        w.raw('note contents')
        w.rec('note extra')
    w.depth = 0
    w.list_end('notes end')
    w.rec('before tree')
    w.count_classic('tree pre1')
    w.rec('tree pre2')
    folders = []
    folder(w, 0, folders)
    w.log(f'@{w.p:#x} after tree: {w.d[w.p:w.p + 32].hex(" ")}')
    return datasets, windows, w, notes, folders, params


def folder(w, depth, out):
    if depth > 64:
        raise Bad('folders too deep')
    w.depth = depth
    w.rec('folder header')
    w.rec('folder end mark')
    _, name = w.rec('folder name')
    out.append('  ' * depth + txt(name.split(b'\0')[0]))
    n = w.count('props')
    if n % 2:
        raise Bad(f'odd prop count {n}')
    for i in range(n):
        w.rec(f'prop {i}')
    n = w.count('files')
    if n % 2:
        raise Bad(f'odd file count {n}')
    for i in range(n // 2):
        w.rec('leaf pre')
        _, d = w.rec('leaf data')
        out.append('  ' * depth + '  - ' + d.hex(' '))
        w.rec('leaf end')
    n = w.count('folders')
    if n % 2:
        raise Bad(f'odd folder count {n}')
    for i in range(n // 2):
        folder(w, depth + 1, out)
    w.depth = depth


def annotations(w, depth):
    if depth > 64:
        raise Bad('annotation groups too deep')
    while not w.is_list_end():
        w.head('annotation header')
        w.raw('annotation storage')
        k1, b1 = w.rec('block1')
        w.sig[('b1', k1, len(b1))] = w.sig.get(('b1', k1, len(b1)), 0) + 1
        k, b2 = w.rec('block2')
        w.raw('block3')
        # Two more raw records, three when block 1 is empty (470 of 470 in the corpus).
        n = 3 if len(b1) == 0 else 2
        for _ in range(n):
            w.raw('annotation extra')
        w.sig[n] = w.sig.get(n, 0) + 1
    w.list_end('annotations end')


def main():
    data = open(sys.argv[1], 'rb').read()
    verbose = '-v' in sys.argv
    try:
        ds, wins, w, notes, folders, params = walk(data, verbose)
        print(f'OK {ds} datasets, {params} params, windows {wins}, notes {notes}')
        for f in folders:
            print('   ' + f)
    except (Bad, IndexError, struct.error) as e:
        print(f'FAIL {e}')


if __name__ == '__main__':
    main()
