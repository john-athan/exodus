"""Decode an FPC stream (Burtscher & Ratanaworabhan, "FPC: A High-Speed Compressor for
Double-Precision Floating-Point Data", IEEE TC 2009) as found in .opju value blobs.

Per value a 4-bit code: bit 3 selects the predictor (0 = FCM, 1 = DFCM), bits 0-2 give how many
low bytes of the residual (value XOR prediction) are stored: 0,1,2,3,5,6,7,8. Two codes share
one byte, the first value in the low nibble; the residual bytes of both follow, little-endian.

Usage: python3 -I fpc.py <file.opju>   (decodes the first column and prints the values)
"""
import os
import struct
import sys

NBYTES = [0, 1, 2, 3, 5, 6, 7, 8]
MASK64 = (1 << 64) - 1


def fpc_decode(buf, pos, count, level):
    # level comes from the file: unchecked, a misread byte asks for 2**255 table entries
    if not 1 <= level <= 24:
        raise ValueError(f'FPC level {level} out of range (Origin writes 12)')
    if count > len(buf) * 2:
        raise ValueError(f'FPC count {count} cannot fit in {len(buf)} bytes')
    size = 1 << level
    fcm = [0] * size
    dfcm = [0] * size
    fhash = dhash = last = 0
    out = []
    while len(out) < count:
        head = buf[pos]
        pos += 1
        codes = [head & 0x0F, head >> 4]
        for code in codes:
            if len(out) == count:
                break
            n = NBYTES[code & 7]
            resid = int.from_bytes(buf[pos:pos + n], 'little')
            pos += n
            pred1 = fcm[fhash]
            pred2 = (last + dfcm[dhash]) & MASK64
            val = resid ^ (pred2 if code & 8 else pred1)
            fcm[fhash] = val
            fhash = ((fhash << 6) ^ (val >> 48)) & (size - 1)
            stride = (val - last) & MASK64
            dfcm[dhash] = stride
            dhash = ((dhash << 2) ^ (stride >> 40)) & (size - 1)
            last = val
            out.append(struct.unpack('<d', struct.pack('<Q', val))[0])
    return out, pos


def main():
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    from expand import expand, first_record
    d = open(sys.argv[1], 'rb').read()
    q = first_record(d)
    rec, end = expand(d, q + 2, 171)
    rows = struct.unpack_from('<I', rec, 0x19)[0]
    blob_len = struct.unpack_from('<Q', rec, 147 + 8)[0]
    blob = d[end + 1:end + 1 + blob_len]
    i = blob.index(0x0C, 1)  # level byte; header before it still being worked out
    vals, pos = fpc_decode(blob, i + 1, rows, blob[i])
    print(f'rows {rows}, level {blob[i]}, decoded {len(vals)}, used {pos} of {len(blob)} bytes, tail {blob[pos:].hex(" ")}')
    print(vals[:6], '...', vals[-3:])
    return vals


if __name__ == '__main__':
    main()
