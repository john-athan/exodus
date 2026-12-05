"""Try Gorilla-style XOR float decoding on a value record, over bit orders, field widths and
start offsets, and score each result by how many values are "decimal-clean" (equal to
themselves rounded to 6 decimals), which a wrong decoding almost never produces.

Gorilla: the first value is 64 raw bits; each next value is XORed with the previous one:
  '0'                        -> same value
  '10' + bits                -> meaningful bits fit the previous leading/trailing window
  '11' + L (lead bits) + N (len bits) + N bits -> new window
Usage: python3 -I gorilla.py <file> <record offset> <rows> [search bytes, default 16]
"""
import math
import struct
import sys

data = open(sys.argv[1], 'rb').read()
rec_off, rows = int(sys.argv[2], 0), int(sys.argv[3])
span = int(sys.argv[4]) if len(sys.argv) > 4 else 16
rec = data[rec_off:rec_off + 4096]


class Bits:
    def __init__(self, buf, bit, lsb):
        self.buf, self.bit, self.lsb = buf, bit, lsb

    def read(self, n):
        v = 0
        for k in range(n):
            byte = self.buf[self.bit >> 3]
            sh = (self.bit & 7) if self.lsb else 7 - (self.bit & 7)
            b = (byte >> sh) & 1
            if self.lsb:
                v |= b << k
            else:
                v = (v << 1) | b
            self.bit += 1
        return v


def decode(start_bit, lsb, lead_bits, len_bits, first_raw_le):
    r = Bits(rec, start_bit, lsb)
    if first_raw_le:
        # first value as 8 little-endian bytes at a byte boundary
        if start_bit % 8:
            return None
        o = start_bit // 8
        prev = struct.unpack_from('<Q', rec, o)[0]
        r.bit = start_bit + 64
    else:
        prev = r.read(64)
    vals = [prev]
    lead = trail = None
    for _ in range(rows - 1):
        if r.read(1) == 0:
            vals.append(prev)
            continue
        if r.read(1) == 0:
            if lead is None:
                return None
        else:
            lead = r.read(lead_bits)
            n = r.read(len_bits) or 64
            trail = 64 - lead - n
            if trail < 0:
                return None
        n = 64 - lead - trail
        x = r.read(n) << trail
        prev ^= x
        vals.append(prev)
    return [struct.unpack('<d', struct.pack('<Q', v))[0] for v in vals], r.bit


def clean(v):
    # zero and tiny values say nothing: a broken decoding produces them easily
    return math.isfinite(v) and 1e-6 < abs(v) < 1e9 and abs(v - round(v, 6)) < 1e-9 * abs(v)


best = []
for start in range(span * 8):
    for lsb in (True, False):
        for lead_bits in (5, 6):
            for len_bits in (6,):
                for first_raw_le in (True, False):
                    try:
                        res = decode(start, lsb, lead_bits, len_bits, first_raw_le)
                    except IndexError:
                        continue
                    if not res:
                        continue
                    vals, end = res
                    score = sum(map(clean, vals))
                    best.append((score, start, lsb, lead_bits, first_raw_le, end, vals))
best.sort(key=lambda b: -b[0])
for score, start, lsb, lead_bits, raw, end, vals in best[:6]:
    print(f'score {score}/{rows} start bit {start} lsb {lsb} lead {lead_bits} rawLE {raw} end byte {end / 8:.1f}')
    print('   ', [round(v, 6) for v in vals[:10]])
