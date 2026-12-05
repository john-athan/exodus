"""Helpers over a column dump (one line per column record: file, name, rows, status,
header hex, blob hex, record offset), written by dump_columns.rs.

Usage: python3 -I blobs.py <dump.tsv> <status> [prefix-bytes]
  counts the byte patterns that follow `05 <varint rows>` for columns with that status.
"""
import collections
import sys


def varint(b, p):
    v = s = 0
    for i in range(10):
        x = b[p + i]
        v |= (x & 0x7F) << s
        s += 7
        if not x & 0x80:
            return v, p + i + 1
    raise ValueError('varint longer than 10 bytes')


def rows(path, status=None):
    for line in open(path):
        f, name, n, st, head, blob, off = line.rstrip('\n').split('\t')
        if status is None or st == status:
            yield f, name, int(n), st, bytes.fromhex(head), bytes.fromhex(blob), int(off)


def main():
    path, status = sys.argv[1], sys.argv[2]
    k = int(sys.argv[3]) if len(sys.argv) > 3 else 3
    c = collections.Counter()
    for f, name, n, st, head, blob, off in rows(path, status):
        _, p = varint(blob, 1)
        c[blob[p:p + k].hex(' ')] += 1
    for pat, v in c.most_common(40):
        print(f'{v:6}  {pat}')


if __name__ == '__main__':
    main()
