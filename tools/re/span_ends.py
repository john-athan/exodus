"""For every `80 <varint LL>` whose LL token bytes parse completely, show how the span ends
(bare zero-run opcode or complete literal token) and the bytes right after it.

Usage: python3 -I span_ends.py <file.opju> [max lines]
"""
import collections
import struct
import sys

sys.path.insert(0, __file__.rsplit('/', 1)[0])
from walk_opju import varint  # noqa: E402


def parse(data, pos):
    ll, p = varint(data, pos + 1)
    end = p + ll
    size = 0
    bare = False
    while p < end:
        op = data[p]
        p += 1
        bare = False
        if op & 0x80:
            size += (op & 0x7F) + 3
            if p == end:
                bare = True
                break
            if data[p] & 0x80:
                continue
            n = data[p]
            p += 1
        else:
            n = op
        if p + n > end:
            return None
        size += n
        p += n
    return size, bare, end


def main():
    data = open(sys.argv[1], 'rb').read()
    limit = int(sys.argv[2]) if len(sys.argv) > 2 else 60
    tag = data.index(b'PrvwOPJU')
    (size,) = struct.unpack_from('<Q', data, tag + 8)
    start = tag + 16
    stop = start + size
    shown = 0
    kinds = collections.Counter()
    p = start
    while p < stop - 2:
        if data[p] == 0x80:
            try:
                r = parse(data, p)
            except IndexError:
                r = None
            if r and r[0] >= 16:
                n, bare, end = r
                kinds[(bare, data[end] if data[end] < 0x80 else 'op')] += 1
                if shown < limit and not bare:
                    print(f'@{p:#x} {n} bytes, bare={bare}, after: {data[end:end + 12].hex(" ")}')
                    shown += 1
        p += 1
    for k, v in kinds.most_common(20):
        print(v, k)


if __name__ == '__main__':
    main()
