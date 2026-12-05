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

/// Longest zero run one token can carry: `0x80 | 127` means 127 + 3 zeros.
const MAX_ZERO_RUN: usize = 130;
/// Longest literal run one token can carry.
const MAX_LITERALS: usize = 127;
/// The trailer after a column header: `u64 24`, `u64` value blob length, 8 bytes unknown.
pub const TRAILER_LEN: usize = 24;

/// The zero-run token encoding of `.opju` and its column-header framing.
///
/// A column record opens with `80 <LL>`. The next `LL` bytes are tokens (`n < 0x80`: `n`
/// literals; `0x80 | k, n`: `k + 3` zeros, then `n` literals) that expand to the header; the
/// last of them is a zero run whose literal count byte lies just outside the span. That count
/// is 24 when a trailer follows (the literals are the trailer, then `'\n'`, then the value
/// blob of the length the trailer names) or 0 when the blob follows directly.
///
/// There is no size field: [`Framing::read_size`] returns the expanded length of header plus
/// trailer literals, and the position after `80 <LL>`. [`Framing::read_body`] returns that
/// payload (header, then trailer when there is one) and the position after the trailer's
/// `'\n'`, or after the count byte when there is no trailer. [`Framing::write_size`] writes
/// nothing, since the size is implied.
///
/// [`Framing::write_body`] is the canonical encoder: zero runs of 3 or more become zero-run
/// tokens, everything else literals. Its output decodes to the same payload; whether it equals
/// Origin's bytes is measured by the corpus test. A payload that no reader can have produced
/// (a header that does not end in 3 zero bytes) writes nothing, so a re-read fails instead of
/// returning a changed header.
#[derive(Clone, Copy, Debug, Default)]
pub struct OpjuFraming;

/// A column record's token span, expanded.
struct Span {
    header: Vec<u8>,
    /// Literal count byte of the final zero-run token: 0 or 24.
    trailer_len: usize,
    /// Position of the first trailer literal (just after the count byte).
    after_count: usize,
}

fn scan_span(input: &[u8], pos: usize) -> Result<Span> {
    // `pos` is the first token byte; `80 <LL>` sits before it.
    let ll = match pos.checked_sub(1).and_then(|i| input.get(i)) {
        Some(&b) => b as usize,
        None => {
            return Err(Error::structure(
                pos,
                "token span has no length byte before it",
            ));
        }
    };
    let end = pos + ll;
    if end >= input.len() {
        return Err(Error::new(
            pos,
            ErrorKind::Truncated {
                wanted: ll + 1,
                available: input.len().saturating_sub(pos),
            },
        ));
    }
    let mut header = Vec::new();
    let mut p = pos;
    while p < end {
        let op = input[p];
        p += 1;
        if op & 0x80 != 0 {
            let zeros = (op & 0x7F) as usize + 3;
            if p == end {
                // Final token: its count byte (outside the span) says how many trailer
                // literals follow.
                header.extend(std::iter::repeat_n(0u8, zeros));
                let n = input[end] as usize;
                if n != 0 && n != TRAILER_LEN {
                    return Err(Error::structure(
                        end,
                        format!("record tail of {n} literals; only 0 and {TRAILER_LEN} are known"),
                    ));
                }
                return Ok(Span {
                    header,
                    trailer_len: n,
                    after_count: end + 1,
                });
            }
            let n = input[p] as usize;
            p += 1;
            let lit = input
                .get(p..p + n)
                .filter(|_| p + n <= end)
                .ok_or_else(|| {
                    Error::structure(p, "literal run crosses the end of the token span")
                })?;
            header.extend(std::iter::repeat_n(0u8, zeros));
            header.extend_from_slice(lit);
            p += n;
        } else {
            let n = op as usize;
            let lit = input
                .get(p..p + n)
                .filter(|_| p + n <= end)
                .ok_or_else(|| {
                    Error::structure(p, "literal run crosses the end of the token span")
                })?;
            header.extend_from_slice(lit);
            p += n;
        }
    }
    Err(Error::structure(
        pos,
        "token span does not end in a zero-run token",
    ))
}

/// Reads the record whose first token byte is `input[pos]` (the byte after `80 <LL>`):
/// the expanded header, the trailer when there is one, and the position after the record
/// head (after the trailer's `'\n'`, or after the count byte without a trailer).
pub(crate) fn read_record(
    input: &[u8],
    pos: usize,
) -> Result<(Vec<u8>, Option<[u8; TRAILER_LEN]>, usize)> {
    let span = scan_span(input, pos)?;
    if span.trailer_len == 0 {
        return Ok((span.header, None, span.after_count));
    }
    let at = span.after_count;
    let lits = input.get(at..at + TRAILER_LEN).ok_or_else(|| {
        Error::new(
            at,
            ErrorKind::Truncated {
                wanted: TRAILER_LEN,
                available: input.len().saturating_sub(at),
            },
        )
    })?;
    let mut trailer = [0u8; TRAILER_LEN];
    trailer.copy_from_slice(lits);
    let next = at + TRAILER_LEN;
    match input.get(next) {
        Some(b'\n') => Ok((span.header, Some(trailer), next + 1)),
        Some(&b) => Err(Error::new(next, ErrorKind::BadDelimiter { found: b })),
        None => Err(Error::new(
            next,
            ErrorKind::Truncated {
                wanted: 1,
                available: 0,
            },
        )),
    }
}

impl Framing for OpjuFraming {
    fn read_size(&self, input: &[u8], pos: usize) -> Result<(u32, usize)> {
        let avail = input.len().saturating_sub(pos);
        if avail < 3 {
            return Err(Error::new(
                pos,
                ErrorKind::Truncated {
                    wanted: 3,
                    available: avail,
                },
            ));
        }
        if input[pos] != 0x80 {
            return Err(Error::new(
                pos,
                ErrorKind::BadDelimiter { found: input[pos] },
            ));
        }
        let span = scan_span(input, pos + 2)?;
        Ok(((span.header.len() + span.trailer_len) as u32, pos + 2))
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
        let mut tokens = Vec::new();
        encode_tokens(body, &mut tokens);
        // The zeros beyond one token's reach go before the final run as a run of their own.
        let extra = trailing - final_run;
        if extra > 0 {
            encode_tokens(&vec![0u8; extra], &mut tokens);
        }
        tokens.push(0x80 | (final_run - 3) as u8);
        if tokens.len() > 255 {
            return;
        }
        // `80 <LL>` counts the tokens up to and including the final opcode.
        out.push(0x80);
        out.push(tokens.len() as u8);
        out.extend_from_slice(&tokens);
        out.push(trailer.len() as u8);
        out.extend_from_slice(trailer);
        if has_trailer {
            out.push(b'\n');
        }
    }
}

/// Canonical tokens for `data` (no final-opcode handling).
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
