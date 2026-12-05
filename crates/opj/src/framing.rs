//! Record framing: how sizes and payloads sit in the byte stream.
//!
//! `.opj` frames a record as `<u32 LE size> '\n' <size bytes> '\n'`; a size of 0 has neither
//! payload nor trailing newline and ends a list. `.opju` frames the same logical stream with
//! zero-run compression; it will add its own [`Framing`] and reuse everything above this seam.

use crate::error::{Error, ErrorKind, Result};
use std::fmt::Debug;

/// Reads and writes the two framing primitives. Everything above (the record tree) only
/// talks to this trait.
pub trait Framing: Debug {
    /// Reads `<u32 size> '\n'` at `pos`; returns the size and the position after it.
    fn read_size(&self, input: &[u8], pos: usize) -> Result<(u32, usize)>;
    /// Reads `size` payload bytes and their trailing `'\n'` at `pos`; only called for
    /// `size > 0`. Returns the payload and the position after the delimiter.
    fn read_body(&self, input: &[u8], pos: usize, size: u32) -> Result<(Vec<u8>, usize)>;
    /// Appends `<u32 size> '\n'`.
    fn write_size(&self, size: u32, out: &mut Vec<u8>);
    /// Appends a payload and its trailing `'\n'`; only called for non-empty payloads.
    fn write_body(&self, payload: &[u8], out: &mut Vec<u8>);
}

/// The raw `.opj` framing.
#[derive(Clone, Copy, Debug, Default)]
pub struct OpjFraming;

impl Framing for OpjFraming {
    fn read_size(&self, input: &[u8], pos: usize) -> Result<(u32, usize)> {
        let avail = input.len().saturating_sub(pos);
        if avail < 5 {
            return Err(Error::new(
                pos,
                ErrorKind::Truncated {
                    wanted: 5,
                    available: avail,
                },
            ));
        }
        let size = u32::from_le_bytes([input[pos], input[pos + 1], input[pos + 2], input[pos + 3]]);
        let d = input[pos + 4];
        if d != b'\n' {
            return Err(Error::new(pos + 4, ErrorKind::BadDelimiter { found: d }));
        }
        Ok((size, pos + 5))
    }

    fn read_body(&self, input: &[u8], pos: usize, size: u32) -> Result<(Vec<u8>, usize)> {
        let size = size as usize;
        let avail = input.len().saturating_sub(pos);
        if avail < size.saturating_add(1) {
            return Err(Error::new(
                pos,
                ErrorKind::Truncated {
                    wanted: size.saturating_add(1),
                    available: avail,
                },
            ));
        }
        let d = input[pos + size];
        if d != b'\n' {
            return Err(Error::new(pos + size, ErrorKind::BadDelimiter { found: d }));
        }
        Ok((input[pos..pos + size].to_vec(), pos + size + 1))
    }

    fn write_size(&self, size: u32, out: &mut Vec<u8>) {
        out.extend_from_slice(&size.to_le_bytes());
        out.push(b'\n');
    }

    fn write_body(&self, payload: &[u8], out: &mut Vec<u8>) {
        out.extend_from_slice(payload);
        out.push(b'\n');
    }
}

/// Longest zero run one token can carry: `0xBF` means 63 + 3 zeros (`0xC0` and up repeat
/// the next byte instead).
const MAX_ZERO_RUN: usize = 66;
/// Longest literal run one token can carry.
const MAX_LITERALS: usize = 127;
/// The trailer after a column header: `u64 24`, `u64` value blob length, 8 bytes unknown.
pub const TRAILER_LEN: usize = 24;

/// The token-coded record of `.opju` as it frames a column header (`docs/format/opju.md`).
///
/// A column record is `80 <varint LL>` and `LL` token bytes that expand to the header
/// (`0x00..=0x7F`: that many literals; `0x80..=0xBF`: `(b & 0x3F) + 3` zeros;
/// `0xC0..=0xFF`: `(b & 0x3F) + 3` copies of the next byte). The record after it is the
/// data record: raw `18 <24 bytes> 0a` (the trailer, then the value blob of the length it
/// names) or empty `00` (the blob follows and ends where its layout ends). As a candidate
/// filter, the tokens must end in a zero run, as every column header in the corpus does.
///
/// There is no size field: [`Framing::read_size`] returns the expanded length of header plus
/// trailer and leaves the position at `80`. [`Framing::read_body`] returns that payload
/// (header, then trailer when there is one) and the position after the data record.
/// [`Framing::write_size`] writes nothing, since the size is implied.
///
/// [`Framing::write_body`] is the canonical encoder: zero runs of 3 or more become zero-run
/// tokens, everything else literals. Its output decodes to the same payload; whether it equals
/// Origin's bytes is measured by the corpus test. A payload that no reader can have produced
/// (a header that does not end in 3 zero bytes) writes nothing, so a re-read fails instead of
/// returning a changed header.
#[derive(Clone, Copy, Debug, Default)]
pub struct OpjuFraming;

fn truncated(at: usize, wanted: usize, input: &[u8]) -> Error {
    Error::new(
        at,
        ErrorKind::Truncated {
            wanted,
            available: input.len().saturating_sub(at),
        },
    )
}

/// The header of the column record whose `80` is `input[pos]`, and the position after its
/// token span.
fn scan_span(input: &[u8], pos: usize) -> Result<(Vec<u8>, usize)> {
    match input.get(pos) {
        Some(0x80) => {}
        Some(&b) => return Err(Error::new(pos, ErrorKind::BadDelimiter { found: b })),
        None => return Err(truncated(pos, 1, input)),
    }
    let (ll, start) = crate::blob::varint(input, pos + 1)
        .ok_or_else(|| Error::structure(pos + 1, "token span length is not a varint"))?;
    let end = usize::try_from(ll)
        .ok()
        .and_then(|ll| start.checked_add(ll))
        .filter(|&e| e <= input.len())
        .ok_or_else(|| truncated(start, ll.min(usize::MAX as u64) as usize, input))?;
    let span = &input[start..end];
    // Where the last token starts: it must be a zero run.
    let mut p = 0;
    let mut last = None;
    while p < span.len() {
        last = Some(span[p]);
        p += match span[p] {
            n @ 0x00..=0x7F => 1 + usize::from(n),
            0x80..=0xBF => 1,
            _ => 2,
        };
    }
    if p != span.len() {
        return Err(Error::structure(
            start,
            "literal run crosses the end of the token span",
        ));
    }
    if !matches!(last, Some(0x80..=0xBF)) {
        return Err(Error::structure(
            start,
            "token span does not end in a zero-run token",
        ));
    }
    let header = crate::opju_tree::tokens(span, start)?;
    Ok((header, end))
}

/// Reads the column record whose `80` is `input[pos]`: the expanded header, the trailer when
/// there is one, and the position after the data record (after the trailer's `'\n'`, or
/// after the empty `00`).
pub(crate) fn read_record(
    input: &[u8],
    pos: usize,
) -> Result<(Vec<u8>, Option<[u8; TRAILER_LEN]>, usize)> {
    let (header, at) = scan_span(input, pos)?;
    match input.get(at) {
        Some(0) => return Ok((header, None, at + 1)),
        Some(&n) if usize::from(n) == TRAILER_LEN => {}
        Some(&n) => {
            return Err(Error::structure(
                at,
                format!("data record of {n} bytes; only 0 and {TRAILER_LEN} are known"),
            ));
        }
        None => return Err(truncated(at, 1, input)),
    }
    let at = at + 1;
    let lits = input
        .get(at..at + TRAILER_LEN)
        .ok_or_else(|| truncated(at, TRAILER_LEN, input))?;
    let mut trailer = [0u8; TRAILER_LEN];
    trailer.copy_from_slice(lits);
    let next = at + TRAILER_LEN;
    match input.get(next) {
        Some(b'\n') => Ok((header, Some(trailer), next + 1)),
        Some(&b) => Err(Error::new(next, ErrorKind::BadDelimiter { found: b })),
        None => Err(truncated(next, 1, input)),
    }
}

impl Framing for OpjuFraming {
    fn read_size(&self, input: &[u8], pos: usize) -> Result<(u32, usize)> {
        let (header, trailer, _) = read_record(input, pos)?;
        let n = header.len() + trailer.map_or(0, |t| t.len());
        let n = u32::try_from(n).map_err(|_| Error::value(pos, "column record too large"))?;
        Ok((n, pos))
    }

    fn read_body(&self, input: &[u8], pos: usize, size: u32) -> Result<(Vec<u8>, usize)> {
        let (header, trailer, next) = read_record(input, pos)?;
        let total = header.len() + trailer.map_or(0, |t| t.len());
        if total != size as usize {
            return Err(Error::bad_size(
                pos,
                "column record",
                size.to_string(),
                total,
            ));
        }
        let mut payload = header;
        if let Some(t) = trailer {
            payload.extend_from_slice(&t);
        }
        Ok((payload, next))
    }

    fn write_size(&self, _size: u32, _out: &mut Vec<u8>) {}

    fn write_body(&self, payload: &[u8], out: &mut Vec<u8>) {
        let has_trailer = payload.len() >= TRAILER_LEN
            && payload[payload.len() - TRAILER_LEN..][..8] == (TRAILER_LEN as u64).to_le_bytes();
        let split = payload.len() - if has_trailer { TRAILER_LEN } else { 0 };
        let (header, trailer) = payload.split_at(split);
        let trailing = header.iter().rev().take_while(|&&b| b == 0).count();
        if trailing < 3 {
            return;
        }
        let final_run = trailing.min(MAX_ZERO_RUN);
        let body = &header[..header.len() - final_run];
        // Zeros beyond the final run's reach stay in `body` and become runs of their own.
        let mut tokens = Vec::new();
        encode_tokens(body, &mut tokens);
        tokens.push(0x80 | (final_run - 3) as u8);
        out.push(0x80);
        let mut ll = tokens.len();
        while ll >= 0x80 {
            out.push((ll as u8) | 0x80);
            ll >>= 7;
        }
        out.push(ll as u8);
        out.extend_from_slice(&tokens);
        out.push(trailer.len() as u8);
        out.extend_from_slice(trailer);
        if has_trailer {
            out.push(b'\n');
        }
    }
}

/// Canonical tokens for `data`: a zero run of 3 or more (at most [`MAX_ZERO_RUN`]) as one
/// token, followed by a literal count, as Origin writes column headers.
fn encode_tokens(data: &[u8], out: &mut Vec<u8>) {
    let mut i = 0;
    while i < data.len() {
        let mut z = 0;
        while i + z < data.len() && data[i + z] == 0 && z < MAX_ZERO_RUN {
            z += 1;
        }
        let zeros = if z >= 3 { z } else { 0 };
        let start = i + zeros;
        let mut j = start;
        while j < data.len() && j - start < MAX_LITERALS {
            // stop before a zero run long enough to become a token of its own
            if data[j] == 0 && data[j..].iter().take(3).filter(|&&b| b == 0).count() == 3 {
                break;
            }
            j += 1;
        }
        if zeros > 0 {
            out.push(0x80 | (zeros - 3) as u8);
        }
        out.push((j - start) as u8);
        out.extend_from_slice(&data[start..j]);
        i = j;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_and_body_round_trip() {
        let f = OpjFraming;
        let mut out = Vec::new();
        f.write_size(3, &mut out);
        f.write_body(b"abc", &mut out);
        assert_eq!(out, b"\x03\0\0\0\nabc\n");
        let (n, p) = f.read_size(&out, 0).unwrap();
        assert_eq!((n, p), (3, 5));
        let (body, end) = f.read_body(&out, p, n).unwrap();
        assert_eq!((body.as_slice(), end), (&b"abc"[..], out.len()));
    }

    #[test]
    fn zero_size_is_five_bytes() {
        let mut out = Vec::new();
        OpjFraming.write_size(0, &mut out);
        assert_eq!(out, b"\0\0\0\0\n");
    }

    #[test]
    fn bad_delimiters_and_truncation_name_the_offset() {
        let f = OpjFraming;
        let e = f.read_size(b"\x01\0\0\0X", 0).unwrap_err();
        assert_eq!(e.offset, 4);
        assert_eq!(e.kind, ErrorKind::BadDelimiter { found: b'X' });
        let e = f.read_size(b"\x01\0\0", 0).unwrap_err();
        assert!(matches!(e.kind, ErrorKind::Truncated { .. }));
        let e = f.read_body(b"ab", 0, 2).unwrap_err();
        assert!(matches!(e.kind, ErrorKind::Truncated { .. }));
        let e = f.read_body(b"abX", 0, 2).unwrap_err();
        assert_eq!(e.offset, 2);
        assert_eq!(e.kind, ErrorKind::BadDelimiter { found: b'X' });
    }
}
