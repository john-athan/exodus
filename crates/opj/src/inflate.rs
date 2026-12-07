//! Bounded DEFLATE (RFC 1951) and zlib (RFC 1950) decompression, std only.

use std::fmt;

/// Why a stream could not be inflated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct InflateError(pub(crate) &'static str);

impl fmt::Display for InflateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for InflateError {}

type Res<T> = Result<T, InflateError>;

const TRUNCATED: InflateError = InflateError("truncated compressed data");
const LIMIT: InflateError = InflateError("decompressed data exceeds the size limit");

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

/// LSB-first bit reader over a byte slice.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u32,
    cnt: u32,
}

impl Bits<'_> {
    /// Reads `n` (at most 16) bits.
    #[inline]
    fn bits(&mut self, n: u32) -> Res<u32> {
        while self.cnt < n {
            let b = *self.data.get(self.pos).ok_or(TRUNCATED)?;
            self.pos += 1;
            self.buf |= u32::from(b) << self.cnt;
            self.cnt += 8;
        }
        let v = self.buf & ((1u32 << n) - 1);
        self.buf >>= n;
        self.cnt -= n;
        Ok(v)
    }

    /// Bytes consumed so far, not counting whole bytes still in the buffer.
    fn consumed(&self) -> usize {
        self.pos.saturating_sub((self.cnt / 8) as usize)
    }
}

/// Canonical Huffman decoder (counts per length plus symbols in code order).
struct Huffman {
    count: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    /// Builds a decoder. Oversubscribed trees are refused. Incomplete trees
    /// are refused too, except an empty one and (when `allow_single`) one
    /// code of length 1, which zlib also accepts.
    fn build(lengths: &[u8], allow_single: bool) -> Res<Self> {
        let mut count = [0u16; 16];
        for &l in lengths {
            let c = count
                .get_mut(usize::from(l))
                .ok_or(InflateError("invalid code length"))?;
            *c += 1;
        }
        let zero = count.first().copied().unwrap_or(0);
        let total = lengths.len() - usize::from(zero);
        let mut left: i32 = 1;
        for &c in count.iter().skip(1) {
            left = (left << 1) - i32::from(c);
            if left < 0 {
                return Err(InflateError("oversubscribed Huffman code"));
            }
        }
        let single = allow_single && total == 1 && count.get(1).copied() == Some(1);
        if left > 0 && total != 0 && !single {
            return Err(InflateError("incomplete Huffman code"));
        }
        let mut offs = [0u16; 17];
        for len in 1..16 {
            let prev = offs.get(len).copied().unwrap_or(0);
            let c = count.get(len).copied().unwrap_or(0);
            if let Some(o) = offs.get_mut(len + 1) {
                *o = prev + c;
            }
        }
        let mut symbols = vec![0u16; total];
        for (sym, &l) in lengths.iter().enumerate() {
            if l == 0 {
                continue;
            }
            let o = offs
                .get_mut(usize::from(l))
                .ok_or(InflateError("invalid code length"))?;
            if let Some(slot) = symbols.get_mut(usize::from(*o)) {
                *slot = sym as u16;
            }
            *o += 1;
        }
        Ok(Huffman { count, symbols })
    }

    #[inline]
    fn decode(&self, br: &mut Bits) -> Res<u16> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for &c in self.count.iter().skip(1) {
            code |= br.bits(1)? as i32;
            let count = i32::from(c);
            if code - count < first {
                let i = usize::try_from(index + (code - first))
                    .map_err(|_| InflateError("invalid Huffman code"))?;
                return self
                    .symbols
                    .get(i)
                    .copied()
                    .ok_or(InflateError("invalid Huffman code"));
            }
            index += count;
            first += count;
            first <<= 1;
            code <<= 1;
        }
        Err(InflateError("invalid Huffman code"))
    }
}

/// Makes room for `n` more bytes, never growing past `max_out`.
#[inline]
fn room(out: &mut Vec<u8>, n: usize, max_out: usize) -> Res<()> {
    let len = out.len();
    match len.checked_add(n) {
        Some(t) if t <= max_out => {}
        _ => return Err(LIMIT),
    }
    if out.capacity() - len < n {
        let want = n.max(len.max(4096)).min(max_out - len);
        out.reserve_exact(want);
    }
    Ok(())
}

fn stored(br: &mut Bits, out: &mut Vec<u8>, max_out: usize) -> Res<()> {
    let drop = br.cnt % 8;
    br.buf >>= drop;
    br.cnt -= drop;
    let len = br.bits(16)?;
    let nlen = br.bits(16)?;
    if len != !nlen & 0xffff {
        return Err(InflateError("stored block length check failed"));
    }
    let mut n = len as usize;
    room(out, n, max_out)?;
    while n > 0 && br.cnt > 0 {
        out.push(br.bits(8)? as u8);
        n -= 1;
    }
    let end = br.pos.checked_add(n).ok_or(TRUNCATED)?;
    let chunk = br.data.get(br.pos..end).ok_or(TRUNCATED)?;
    out.extend_from_slice(chunk);
    br.pos = end;
    Ok(())
}

fn codes(
    br: &mut Bits,
    out: &mut Vec<u8>,
    lit: &Huffman,
    dist: &Huffman,
    max_out: usize,
) -> Res<()> {
    loop {
        let sym = usize::from(lit.decode(br)?);
        if sym < 256 {
            room(out, 1, max_out)?;
            out.push(sym as u8);
            continue;
        }
        if sym == 256 {
            return Ok(());
        }
        let i = sym - 257;
        let base = LEN_BASE
            .get(i)
            .ok_or(InflateError("invalid length symbol"))?;
        let extra = LEN_EXTRA.get(i).copied().unwrap_or(0);
        let len = usize::from(*base) + br.bits(u32::from(extra))? as usize;
        let ds = usize::from(dist.decode(br)?);
        let dbase = DIST_BASE
            .get(ds)
            .ok_or(InflateError("invalid distance symbol"))?;
        let dextra = DIST_EXTRA.get(ds).copied().unwrap_or(0);
        let d = usize::from(*dbase) + br.bits(u32::from(dextra))? as usize;
        if d > out.len() {
            return Err(InflateError("distance reaches before the output start"));
        }
        room(out, len, max_out)?;
        for _ in 0..len {
            let b = out
                .get(out.len() - d)
                .copied()
                .ok_or(InflateError("distance reaches before the output start"))?;
            out.push(b);
        }
    }
}

fn dynamic(br: &mut Bits) -> Res<(Huffman, Huffman)> {
    let hlit = br.bits(5)? as usize + 257;
    let hdist = br.bits(5)? as usize + 1;
    let hclen = br.bits(4)? as usize + 4;
    if hlit > 286 || hdist > 30 {
        return Err(InflateError("too many length or distance codes"));
    }
    let mut cl = [0u8; 19];
    for &slot in CL_ORDER.iter().take(hclen) {
        let v = br.bits(3)? as u8;
        if let Some(c) = cl.get_mut(slot) {
            *c = v;
        }
    }
    let clh = Huffman::build(&cl, false)?;
    let total = hlit + hdist;
    let mut lengths: Vec<u8> = Vec::with_capacity(total);
    while lengths.len() < total {
        let sym = clh.decode(br)?;
        let (value, reps) = match sym {
            0..=15 => (sym as u8, 1),
            16 => {
                let prev = *lengths
                    .last()
                    .ok_or(InflateError("repeat with no previous length"))?;
                (prev, 3 + br.bits(2)? as usize)
            }
            17 => (0, 3 + br.bits(3)? as usize),
            _ => (0, 11 + br.bits(7)? as usize),
        };
        if lengths.len() + reps > total {
            return Err(InflateError("code length repeat overruns the table"));
        }
        lengths.resize(lengths.len() + reps, value);
    }
    let lit_lens = lengths.get(..hlit).ok_or(TRUNCATED)?;
    let dist_lens = lengths.get(hlit..).ok_or(TRUNCATED)?;
    if lit_lens.get(256).copied().unwrap_or(0) == 0 {
        return Err(InflateError("missing end-of-block code"));
    }
    Ok((
        Huffman::build(lit_lens, true)?,
        Huffman::build(dist_lens, true)?,
    ))
}

fn fixed() -> Res<(Huffman, Huffman)> {
    let mut l = [8u8; 288];
    for (i, v) in l.iter_mut().enumerate() {
        *v = match i {
            0..=143 => 8,
            144..=255 => 9,
            256..=279 => 7,
            _ => 8,
        };
    }
    Ok((
        Huffman::build(&l, false)?,
        Huffman::build(&[5u8; 32], false)?,
    ))
}

/// Inflates; returns the output and the number of input bytes used.
fn inflate_inner(data: &[u8], max_out: usize) -> Res<(Vec<u8>, usize)> {
    let mut br = Bits {
        data,
        pos: 0,
        buf: 0,
        cnt: 0,
    };
    let mut out: Vec<u8> = Vec::new();
    loop {
        let last = br.bits(1)?;
        match br.bits(2)? {
            0 => stored(&mut br, &mut out, max_out)?,
            1 => {
                let (l, d) = fixed()?;
                codes(&mut br, &mut out, &l, &d, max_out)?;
            }
            2 => {
                let (l, d) = dynamic(&mut br)?;
                codes(&mut br, &mut out, &l, &d, max_out)?;
            }
            _ => return Err(InflateError("invalid block type")),
        }
        if last == 1 {
            break;
        }
    }
    Ok((out, br.consumed()))
}

/// Inflates a raw DEFLATE stream; output above `max_out` bytes is an error. The project readers
/// need zlib streams ([`zlib_decompress`]); zip entries (xlsx import) are raw, through
/// [`crate::inflate_raw`].
pub(crate) fn inflate(data: &[u8], max_out: usize) -> Result<Vec<u8>, InflateError> {
    inflate_inner(data, max_out).map(|(v, _)| v)
}

pub(crate) fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for chunk in data.chunks(5552) {
        for &x in chunk {
            a += u32::from(x);
            b += a;
        }
        a %= 65521;
        b %= 65521;
    }
    (b << 16) | a
}

/// Inflates a zlib stream and verifies its header and Adler-32 trailer.
pub(crate) fn zlib_decompress(data: &[u8], max_out: usize) -> Result<Vec<u8>, InflateError> {
    let (cmf, flg) = match data {
        [a, b, ..] => (*a, *b),
        _ => return Err(TRUNCATED),
    };
    if cmf & 0x0f != 8 || cmf >> 4 > 7 {
        return Err(InflateError("unsupported zlib compression method"));
    }
    if (u32::from(cmf) * 256 + u32::from(flg)) % 31 != 0 {
        return Err(InflateError("bad zlib header check"));
    }
    if flg & 0x20 != 0 {
        return Err(InflateError("zlib preset dictionary not supported"));
    }
    let body = data.get(2..).ok_or(TRUNCATED)?;
    let (out, used) = inflate_inner(body, max_out)?;
    let end = used.checked_add(4).ok_or(TRUNCATED)?;
    let tail = body.get(used..end).ok_or(TRUNCATED)?;
    let want = match tail {
        [a, b, c, d] => u32::from_be_bytes([*a, *b, *c, *d]),
        _ => return Err(TRUNCATED),
    };
    if want != adler32(&out) {
        return Err(InflateError("zlib Adler-32 mismatch"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXED: [u8; 24] = [
        120, 218, 203, 72, 205, 201, 201, 87, 200, 64, 39, 117, 160, 156, 242, 252, 162, 156, 20,
        0, 246, 188, 13, 89,
    ];
    const ABC: [u8; 29] = [
        120, 218, 237, 194, 65, 17, 0, 0, 12, 2, 160, 172, 106, 255, 14, 171, 177, 7, 28, 233, 162,
        170, 170, 254, 126, 236, 212, 124, 173,
    ];
    const DYN: [u8; 130] = [
        120, 218, 237, 143, 201, 17, 192, 32, 12, 3, 107, 149, 124, 187, 255, 2, 98, 67, 25, 1,
        120, 137, 29, 29, 0, 64, 43, 72, 49, 89, 130, 50, 226, 30, 106, 128, 1, 131, 179, 148, 168,
        48, 53, 243, 108, 72, 64, 154, 45, 72, 1, 50, 252, 170, 180, 165, 253, 120, 184, 28, 19,
        82, 19, 116, 232, 92, 39, 210, 72, 30, 53, 26, 214, 55, 47, 6, 237, 140, 204, 154, 31, 239,
        161, 55, 112, 31, 186, 174, 58, 38, 218, 203, 142, 88, 174, 99, 66, 177, 233, 166, 53, 129,
        193, 109, 156, 166, 114, 212, 233, 49, 52, 150, 237, 211, 162, 241, 6, 190, 129, 111, 224,
        27, 248, 191, 129, 31, 121, 53, 74, 140,
    ];
    const STORED: [u8; 28] = [
        120, 1, 1, 17, 0, 238, 255, 115, 116, 111, 114, 101, 100, 32, 98, 108, 111, 99, 107, 32,
        116, 101, 120, 116, 60, 52, 6, 162,
    ];
    const EMPTY: [u8; 8] = [120, 218, 3, 0, 0, 0, 0, 1];

    fn dyn_plain() -> Vec<u8> {
        (0..1500usize)
            .map(|i| b"aaaabbbcdefghij"[(i * i / 3 + i / 5) % 15])
            .collect()
    }

    #[test]
    fn adler_known() {
        assert_eq!(adler32(b"Wikipedia"), 0x11E6_0398);
        assert_eq!(adler32(b""), 1);
    }

    #[test]
    fn fixed_huffman() {
        let out = zlib_decompress(&FIXED, 1000).unwrap();
        assert_eq!(out, b"hello hello hello hello, hello world");
    }

    #[test]
    fn long_back_references() {
        let out = zlib_decompress(&ABC, 3000).unwrap();
        assert_eq!(out, b"abc".repeat(1000));
    }

    #[test]
    fn dynamic_huffman() {
        assert_eq!(zlib_decompress(&DYN, 1500).unwrap(), dyn_plain());
    }

    #[test]
    fn stored_and_empty() {
        assert_eq!(zlib_decompress(&STORED, 100).unwrap(), b"stored block text");
        assert_eq!(zlib_decompress(&EMPTY, 0).unwrap(), b"");
    }

    #[test]
    fn raw_inflate_matches() {
        let raw = FIXED.get(2..FIXED.len() - 4).unwrap();
        assert_eq!(inflate(raw, 100).unwrap().len(), 36);
    }

    #[test]
    fn output_over_limit() {
        assert_eq!(zlib_decompress(&ABC, 2999), Err(LIMIT));
        assert_eq!(zlib_decompress(&ABC, 3000).unwrap().len(), 3000);
        assert!(zlib_decompress(&STORED, 16).is_err());
        assert!(zlib_decompress(&DYN, 10).is_err());
    }

    #[test]
    fn adler_mismatch() {
        let mut v = FIXED.to_vec();
        let n = v.len();
        v[n - 1] ^= 1;
        assert_eq!(
            zlib_decompress(&v, 100),
            Err(InflateError("zlib Adler-32 mismatch"))
        );
    }

    #[test]
    fn header_checks() {
        assert!(zlib_decompress(&[], 10).is_err());
        assert!(zlib_decompress(&[0x78], 10).is_err());
        // wrong method
        assert!(zlib_decompress(&[0x79, 0x9c, 3, 0, 0, 0, 0, 1], 10).is_err());
        // bad FCHECK
        assert!(zlib_decompress(&[0x78, 0x9d, 3, 0, 0, 0, 0, 1], 10).is_err());
        // FDICT: 0x78 0xbb passes FCHECK and sets the flag
        let e = zlib_decompress(&[0x78, 0xbb, 0, 0, 0, 0, 3, 0, 0, 0, 0, 1], 10).unwrap_err();
        assert!(e.0.contains("dictionary"));
    }

    #[test]
    fn truncated_everywhere() {
        for src in [&FIXED[..], &ABC[..], &DYN[..], &STORED[..]] {
            for n in 0..src.len() {
                assert!(zlib_decompress(&src[..n], 5000).is_err(), "cut {n}");
            }
        }
    }

    #[test]
    fn distance_too_far_back() {
        // fixed block: literal 'a', then length 3 at distance 2 (only 1 byte out)
        // bits: BFINAL=1, BTYPE=01, lit 'a' (0x61 -> 8-bit code 0x91), len sym 257
        let mut w = BitWriter::default();
        w.put(1, 1);
        w.put(1, 2);
        w.huff(0x30 + 0x61, 8);
        w.huff(1, 7); // symbol 257, length 3
        w.huff(1, 5); // distance symbol 1 = distance 2
        w.huff(0, 7); // end of block
        let e = inflate(&w.finish(), 100).unwrap_err();
        assert!(e.0.contains("before the output start"));
    }

    #[test]
    fn bad_stored_length() {
        let raw = [1u8, 3, 0, 0, 0, b'a', b'b', b'c'];
        assert!(inflate(&raw, 10).is_err());
        let ok = [1u8, 3, 0, 0xfc, 0xff, b'a', b'b', b'c'];
        assert_eq!(inflate(&ok, 10).unwrap(), b"abc");
        assert_eq!(inflate(&ok, 2), Err(LIMIT));
    }

    #[test]
    fn invalid_block_type_and_trees() {
        assert!(inflate(&[0b0000_0111], 10).is_err());
        // dynamic header with hlit=286+ (31 -> 288 codes) refused
        assert!(inflate(&[0b1111_1101, 0xff, 0xff], 10).is_err());
        // oversubscribed: three codes of length 1
        assert!(Huffman::build(&[1, 1, 1], false).is_err());
        // incomplete: two codes of length 2
        assert!(Huffman::build(&[2, 2], true).is_err());
        // a single code of length 1 is tolerated only on request
        assert!(Huffman::build(&[1], true).is_ok());
        assert!(Huffman::build(&[1], false).is_err());
        assert!(Huffman::build(&[0, 0], false).is_ok());
        assert!(Huffman::build(&[16], false).is_err());
    }

    #[derive(Default)]
    struct BitWriter {
        bytes: Vec<u8>,
        acc: u32,
        n: u32,
    }

    impl BitWriter {
        fn put(&mut self, v: u32, bits: u32) {
            for i in 0..bits {
                self.acc |= ((v >> i) & 1) << self.n;
                self.n += 1;
                if self.n == 8 {
                    self.bytes.push(self.acc as u8);
                    self.acc = 0;
                    self.n = 0;
                }
            }
        }
        /// Huffman codes go out most significant bit first.
        fn huff(&mut self, code: u32, bits: u32) {
            for i in (0..bits).rev() {
                self.put((code >> i) & 1, 1);
            }
        }
        fn finish(mut self) -> Vec<u8> {
            if self.n > 0 {
                self.bytes.push(self.acc as u8);
            }
            self.bytes
        }
    }

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    fn mutate(rng: &mut Rng, src: &[u8]) -> Vec<u8> {
        let mut v = src.to_vec();
        for _ in 0..=rng.below(3) {
            if v.is_empty() {
                v.push(rng.next() as u8);
                continue;
            }
            let at = rng.below(v.len());
            match rng.below(5) {
                0 => v[at] = rng.next() as u8,
                1 => v[at] ^= 1 << rng.below(8),
                2 => v.truncate(at),
                3 => v.insert(at, rng.next() as u8),
                _ => {
                    let end = (at + 1 + rng.below(8)).min(v.len());
                    v.drain(at..end);
                }
            }
        }
        v
    }

    #[test]
    fn mutation_fuzz_never_panics() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let seeds: [&[u8]; 5] = [&FIXED, &ABC, &DYN, &STORED, &EMPTY];
        let mut ok = 0usize;
        for i in 0..10_000 {
            let src = seeds[i % seeds.len()];
            let m = mutate(&mut rng, src);
            if zlib_decompress(&m, 4096).is_ok() {
                ok += 1;
            }
            let raw = m.get(2..).unwrap_or(&[]);
            let _ = inflate(raw, 4096);
        }
        assert!(ok < 10_000);
    }
}
