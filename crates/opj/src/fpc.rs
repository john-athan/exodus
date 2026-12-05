//! FPC decoding (Burtscher and Ratanaworabhan, "FPC: A High-Speed Compressor for
//! Double-Precision Floating-Point Data", IEEE Transactions on Computers 58(1), 2009), as
//! found in `.opju` value blobs.
//!
//! Per value a 4-bit code: bit 3 picks the predictor (0 FCM, 1 DFCM), bits 0 to 2 the number
//! of stored residual bytes (0, 1, 2, 3, 5, 6, 7, 8). Two codes share one byte, the first
//! value in the low nibble, then the residual bytes of both, little-endian. The residual is the
//! value XOR the prediction.
//!
//! Every size read from the file is bounded before it drives an allocation or a loop: the
//! level must be 1..=24, and the count may not exceed what the remaining bytes can encode.

use crate::error::{Error, Result};
use std::collections::HashMap;

/// Smallest and largest table level accepted (Origin writes 12).
pub const MIN_LEVEL: u8 = 1;
pub const MAX_LEVEL: u8 = 24;

const NBYTES: [usize; 8] = [0, 1, 2, 3, 5, 6, 7, 8];

/// Up to this level a table is a plain array (2^16 entries, 512 KiB each). Above it a table
/// holds only the entries a stream actually touches, so a level 24 in a 20 byte file cannot
/// ask for 128 MiB per table.
const DENSE_MAX_LEVEL: u8 = 16;

enum Table {
    Dense(Vec<u64>),
    Sparse(HashMap<usize, u64>),
}

impl Table {
    fn new(level: u8) -> Table {
        if level <= DENSE_MAX_LEVEL {
            Table::Dense(vec![0; 1usize << level])
        } else {
            Table::Sparse(HashMap::new())
        }
    }

    fn get(&self, i: usize) -> u64 {
        match self {
            Table::Dense(v) => v[i],
            Table::Sparse(m) => m.get(&i).copied().unwrap_or(0),
        }
    }

    fn set(&mut self, i: usize, v: u64) {
        match self {
            Table::Dense(t) => t[i] = v,
            Table::Sparse(m) => {
                m.insert(i, v);
            }
        }
    }
}

/// Decodes `count` doubles from the FPC stream that starts at `input[pos]`, with predictor
/// tables of `2^level` entries. Returns the values and the position after the last byte used.
pub fn decode(input: &[u8], pos: usize, count: usize, level: u8) -> Result<(Vec<f64>, usize)> {
    if !(MIN_LEVEL..=MAX_LEVEL).contains(&level) {
        return Err(Error::value(
            pos,
            format!("FPC level {level} outside {MIN_LEVEL}..={MAX_LEVEL} (Origin writes 12)"),
        ));
    }
    let avail = input.len().saturating_sub(pos);
    // Every pair of values needs at least its code byte.
    if count.div_ceil(2) > avail {
        return Err(Error::value(
            pos,
            format!("FPC count {count} cannot fit in the {avail} bytes left"),
        ));
    }
    let mask = (1usize << level) - 1;
    let mut fcm = Table::new(level);
    let mut dfcm = Table::new(level);
    let (mut fhash, mut dhash, mut last) = (0usize, 0usize, 0u64);
    let mut out = Vec::with_capacity(count);
    let mut p = pos;
    while out.len() < count {
        let head = *input.get(p).ok_or_else(|| {
            Error::value(p, format!("FPC stream ends after {} of {count}", out.len()))
        })?;
        p += 1;
        for code in [head & 0x0F, head >> 4] {
            if out.len() == count {
                break;
            }
            let n = NBYTES[(code & 7) as usize];
            let bytes = input.get(p..p + n).ok_or_else(|| {
                Error::value(p, format!("FPC residual of {n} bytes runs past the stream"))
            })?;
            p += n;
            let mut resid = 0u64;
            for (i, b) in bytes.iter().enumerate() {
                resid |= u64::from(*b) << (8 * i);
            }
            let pred = if code & 8 != 0 {
                last.wrapping_add(dfcm.get(dhash))
            } else {
                fcm.get(fhash)
            };
            let val = resid ^ pred;
            fcm.set(fhash, val);
            fhash = ((fhash << 6) ^ (val >> 48) as usize) & mask;
            let stride = val.wrapping_sub(last);
            dfcm.set(dhash, stride);
            dhash = ((dhash << 2) ^ (stride >> 40) as usize) & mask;
            last = val;
            out.push(f64::from_bits(val));
        }
    }
    Ok((out, p))
}

/// Encodes values with FPC as the paper's coder does, which is what Origin writes: the
/// predictor whose residual is the smaller number wins (DFCM only when strictly smaller), and
/// a residual of 4 significant bytes is stored in 5. Any valid stream decodes to the same
/// doubles; this choice also gives Origin's bytes (measured in `tests/write.rs`).
pub fn encode(values: &[f64], level: u8) -> Vec<u8> {
    let level = level.clamp(MIN_LEVEL, MAX_LEVEL);
    let mask = (1usize << level) - 1;
    let mut fcm = Table::new(level);
    let mut dfcm = Table::new(level);
    let (mut fhash, mut dhash, mut last) = (0usize, 0usize, 0u64);
    let mut out = Vec::new();
    for pair in values.chunks(2) {
        let mut head = 0u8;
        let mut body = Vec::new();
        for (i, v) in pair.iter().enumerate() {
            let val = v.to_bits();
            let p1 = fcm.get(fhash);
            let p2 = last.wrapping_add(dfcm.get(dhash));
            let (r1, r2) = (val ^ p1, val ^ p2);
            let (resid, flag) = if r2 < r1 { (r2, 8u8) } else { (r1, 0u8) };
            // Stored bytes: 8 minus whole leading zero bytes, but 4 cannot be coded, so 5.
            let lz = (resid.leading_zeros() / 8) as usize;
            let mut n = 8 - lz.min(8);
            if n == 4 {
                n = 5;
            }
            let code = NBYTES.iter().position(|&x| x == n).unwrap_or(7) as u8 | flag;
            head |= code << (4 * i);
            body.extend_from_slice(&resid.to_le_bytes()[..n]);
            fcm.set(fhash, val);
            fhash = ((fhash << 6) ^ (val >> 48) as usize) & mask;
            let stride = val.wrapping_sub(last);
            dfcm.set(dhash, stride);
            dhash = ((dhash << 2) ^ (stride >> 40) as usize) & mask;
            last = val;
        }
        out.push(head);
        out.extend_from_slice(&body);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_including_odd_counts_and_special_values() {
        for n in [0usize, 1, 2, 3, 7, 100, 911] {
            let v: Vec<f64> = (0..n)
                .map(|i| match i % 5 {
                    0 => 190.0 + i as f64,
                    1 => f64::from_bits(0x7FF8_0000_0000_0001),
                    2 => -1.23456789e-300,
                    3 => 0.0,
                    _ => (i as f64).sqrt(),
                })
                .collect();
            for level in [1u8, 12, 17, 24] {
                let enc = encode(&v, level);
                let (dec, end) = decode(&enc, 0, n, level).unwrap();
                assert_eq!(end, enc.len());
                let a: Vec<u64> = v.iter().map(|x| x.to_bits()).collect();
                let b: Vec<u64> = dec.iter().map(|x| x.to_bits()).collect();
                assert_eq!(a, b, "n {n} level {level}");
            }
        }
    }

    #[test]
    fn level_is_bounded() {
        for level in [0u8, 25, 100, 255] {
            let e = decode(&[0; 64], 0, 2, level).unwrap_err();
            assert!(e.to_string().contains("FPC level"), "{e}");
        }
    }

    #[test]
    fn count_is_bounded_by_the_remaining_bytes() {
        let e = decode(&[0; 4], 0, usize::MAX, 12).unwrap_err();
        assert!(e.to_string().contains("cannot fit"), "{e}");
        let e = decode(&[0; 4], 0, 9, 12).unwrap_err();
        assert!(e.to_string().contains("cannot fit"), "{e}");
    }

    #[test]
    fn truncated_residual_is_an_error() {
        // code 7 = 8 residual bytes, none present
        let e = decode(&[0x07], 0, 1, 12).unwrap_err();
        assert!(e.to_string().contains("runs past"), "{e}");
    }

    #[test]
    fn level_24_in_a_tiny_stream_allocates_nothing_large() {
        let (v, _) = decode(&[0x00, 0x00], 0, 3, 24).unwrap();
        assert_eq!(v.len(), 3);
    }
}
