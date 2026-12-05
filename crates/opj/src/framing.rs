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
