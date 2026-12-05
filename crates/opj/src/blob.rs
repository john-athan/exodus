//! The value blob behind a column header: `05 <varint rows>`, segments, `ce fa`.
//!
//! A segment is `ff ff <varint count> <u8 kind> <varint k>` followed by a payload:
//! kind 0 is `<u8 level>` and an FPC stream of `count` doubles (`k == 2 * count - 1`); kind 1
//! is `count` empty cells (`k == 2 * count`) and nothing else. Segments cover the rows
//! exactly; an optional `00` and the end marker `ce fa` close the blob. Everything else seen
//! in the corpus is a [`Skip`], never a guess.

use crate::fpc;
use ordinate_model::MISSING;

/// The decoder refuses columns longer than this, whatever the file says (a run of empty cells
/// costs a few bytes, so a count read from the file cannot be checked against the input).
pub const MAX_ROWS: u64 = 1 << 22;

/// Why a column's blob was not decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Skip {
    /// The blob is empty or ends inside a header field.
    Truncated,
    /// First byte is not `05` (`04` looks like integers or text).
    Codec(u8),
    /// More rows than [`MAX_ROWS`].
    RowsLimit(u64),
    /// The row count in the blob differs from the one in the column header.
    RowsMismatch { header: u32, blob: u64 },
    /// A segment flag other than `ff ff`, an unknown kind, or a count that does not fit.
    Segment,
    /// A kind 0 segment whose `k` is not `2 * count - 1`: the values come in several pieces
    /// whose cell positions are not understood.
    Chunked,
    /// A kind 1 segment with something after it (link strings were seen).
    CellPayload,
    /// The FPC stream was refused or ran out; the message names why.
    Fpc(String),
    /// All segments parsed and covered the rows, but `ce fa` does not follow: the one
    /// outcome that contradicts the layout, and a hard failure in the corpus test.
    NoEndMarker,
    /// The decoded layout ends before or after the length the trailer names.
    LengthMismatch { used: usize, announced: usize },
}

impl Skip {
    /// A stable short name for tallies.
    pub fn reason(&self) -> &'static str {
        match self {
            Skip::Truncated => "blob truncated",
            Skip::Codec(_) => "codec byte is not 05",
            Skip::RowsLimit(_) => "more rows than the decoder limit",
            Skip::RowsMismatch { .. } => "row count differs from the header",
            Skip::Segment => "unknown segment",
            Skip::Chunked => "values in several pieces",
            Skip::CellPayload => "empty-cell segment with payload",
            Skip::Fpc(_) => "FPC refused or ran out",
            Skip::NoEndMarker => "no end marker after a complete layout",
            Skip::LengthMismatch { .. } => "layout length differs from the trailer",
        }
    }
}

impl std::fmt::Display for Skip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Skip::Codec(b) => write!(f, "{}: 0x{b:02x}", self.reason()),
            Skip::RowsLimit(n) => write!(f, "{}: {n}", self.reason()),
            Skip::RowsMismatch { header, blob } => {
                write!(f, "{}: header {header}, blob {blob}", self.reason())
            }
            Skip::Fpc(m) => write!(f, "{}: {m}", self.reason()),
            Skip::LengthMismatch { used, announced } => {
                write!(f, "{}: used {used}, announced {announced}", self.reason())
            }
            _ => f.write_str(self.reason()),
        }
    }
}

/// A varint of at most 10 bytes (a `u64`); `None` when it is longer or the input ends.
pub fn varint(input: &[u8], pos: usize) -> Option<(u64, usize)> {
    let mut v = 0u64;
    for i in 0..10 {
        let b = *input.get(pos + i)?;
        let part = u64::from(b & 0x7F);
        if i == 9 && part > 1 {
            return None;
        }
        v |= part << (7 * i);
        if b & 0x80 == 0 {
            return Some((v, pos + i + 1));
        }
    }
    None
}

fn end_marker_at(blob: &[u8], pos: usize) -> Option<usize> {
    let p = if blob.get(pos) == Some(&0) {
        pos + 1
    } else {
        pos
    };
    (blob.get(p..p + 2) == Some(&[0xCE, 0xFA][..])).then_some(p + 2)
}

/// Decodes a blob that starts at `blob[0]`. Returns the cells and the number of bytes used,
/// the end marker included. `blob` may continue after the marker.
pub fn decode(blob: &[u8], header_rows: u32) -> Result<(Vec<f64>, usize), Skip> {
    let codec = *blob.first().ok_or(Skip::Truncated)?;
    if codec != 0x05 {
        return Err(Skip::Codec(codec));
    }
    let (rows, mut pos) = varint(blob, 1).ok_or(Skip::Truncated)?;
    if rows > MAX_ROWS {
        return Err(Skip::RowsLimit(rows));
    }
    if rows != u64::from(header_rows) {
        return Err(Skip::RowsMismatch {
            header: header_rows,
            blob: rows,
        });
    }
    let rows = rows as usize;
    let mut cells: Vec<f64> = Vec::new();
    while cells.len() < rows {
        if blob.get(pos..pos + 2) != Some(&[0xFF, 0xFF][..]) {
            return Err(Skip::Segment);
        }
        let (count, p) = varint(blob, pos + 2).ok_or(Skip::Truncated)?;
        let kind = *blob.get(p).ok_or(Skip::Truncated)?;
        let (k, p) = varint(blob, p + 1).ok_or(Skip::Truncated)?;
        // A count that does not fit the rows left is refused before anything is allocated.
        if count == 0 || count > (rows - cells.len()) as u64 {
            return Err(Skip::Segment);
        }
        let count = count as usize;
        pos = p;
        match kind {
            0 => {
                if k != 2 * count as u64 - 1 {
                    return Err(Skip::Chunked);
                }
                let level = *blob.get(pos).ok_or(Skip::Truncated)?;
                let (vals, end) = fpc::decode(blob, pos + 1, count, level)
                    .map_err(|e| Skip::Fpc(e.to_string()))?;
                cells.extend(vals);
                pos = end;
            }
            1 => {
                if k != 2 * count as u64 {
                    return Err(Skip::Segment);
                }
                cells.resize(cells.len() + count, MISSING);
                let more = blob.get(pos..pos + 2) == Some(&[0xFF, 0xFF][..]);
                if !more && end_marker_at(blob, pos).is_none() {
                    return Err(Skip::CellPayload);
                }
            }
            _ => return Err(Skip::Segment),
        }
    }
    let end = end_marker_at(blob, pos).ok_or(Skip::NoEndMarker)?;
    Ok((cells, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn varint_bytes(mut v: u64) -> Vec<u8> {
        let mut o = Vec::new();
        loop {
            let b = (v & 0x7F) as u8;
            v >>= 7;
            if v == 0 {
                o.push(b);
                return o;
            }
            o.push(b | 0x80);
        }
    }

    fn blob_of(values: &[f64], empties: u64) -> Vec<u8> {
        let rows = values.len() as u64 + empties;
        let mut b = vec![0x05];
        b.extend(varint_bytes(rows));
        if !values.is_empty() {
            let n = values.len() as u64;
            b.extend([0xFF, 0xFF]);
            b.extend(varint_bytes(n));
            b.push(0);
            b.extend(varint_bytes(2 * n - 1));
            b.push(12);
            b.extend(fpc::encode(values, 12));
        }
        if empties > 0 {
            b.extend([0xFF, 0xFF]);
            b.extend(varint_bytes(empties));
            b.push(1);
            b.extend(varint_bytes(2 * empties));
        }
        b.extend([0xCE, 0xFA]);
        b
    }

    #[test]
    fn values_and_empty_cells() {
        let v = [1.5, 2.5, -3.0];
        let b = blob_of(&v, 4);
        let (cells, used) = decode(&b, 7).unwrap();
        assert_eq!(used, b.len());
        assert_eq!(&cells[..3], &v);
        assert!(cells[3..].iter().all(|c| c.to_bits() == MISSING.to_bits()));
    }

    #[test]
    fn varint_is_capped_at_ten_bytes() {
        assert_eq!(varint(&[0x80; 11], 0), None);
        let mut ten = vec![0xFF; 9];
        ten.push(0x01);
        assert_eq!(varint(&ten, 0), Some((u64::MAX, 10)));
        ten[9] = 0x02;
        assert_eq!(varint(&ten, 0), None, "bit 64 does not fit");
        assert_eq!(varint(&[0x80], 0), None);
    }

    #[test]
    fn crafted_counts_and_rows_are_bounded() {
        // rows far above the limit
        let mut b = vec![0x05];
        b.extend(varint_bytes(u64::MAX));
        assert!(matches!(decode(&b, 1), Err(Skip::RowsLimit(_))));
        // header rows disagree
        assert!(matches!(
            decode(&blob_of(&[1.0], 0), 2),
            Err(Skip::RowsMismatch { .. })
        ));
        // a segment count larger than the rows left
        let mut b = vec![0x05, 0x02, 0xFF, 0xFF];
        b.extend(varint_bytes(1 << 40));
        b.extend([0, 0x01, 12]);
        assert_eq!(decode(&b, 2), Err(Skip::Segment));
        // an empty-cell count of 2^22 + 1 in a file of a few bytes is refused by the rows limit
        let mut b = vec![0x05];
        b.extend(varint_bytes(MAX_ROWS + 1));
        assert!(matches!(
            decode(&b, MAX_ROWS as u32 + 1),
            Err(Skip::RowsLimit(_))
        ));
        // an FPC level outside 1..=24
        let mut b = blob_of(&[1.0], 0);
        b[7] = 200;
        assert!(matches!(decode(&b, 1), Err(Skip::Fpc(_))));
        // FPC count the remaining bytes cannot hold
        let b = vec![0x05, 0x40, 0xFF, 0xFF, 0x40, 0, 0x7F, 12];
        assert!(matches!(decode(&b, 64), Err(Skip::Fpc(_))));
    }

    #[test]
    fn unknown_layouts_are_skips_not_guesses() {
        assert_eq!(decode(&[0x04, 1], 1), Err(Skip::Codec(4)));
        assert_eq!(decode(&[], 1), Err(Skip::Truncated));
        let mut b = blob_of(&[1.0, 2.0], 0);
        let n = b.len();
        b[n - 2] = 0; // no end marker
        assert_eq!(decode(&b, 2), Err(Skip::NoEndMarker));
        // kind 0 with an even k
        let b = vec![0x05, 0x01, 0xFF, 0xFF, 0x01, 0, 0x04, 12, 0, 0xCE, 0xFA];
        assert_eq!(decode(&b, 1), Err(Skip::Chunked));
        // kind 1 followed by a payload
        let b = vec![0x05, 0x01, 0xFF, 0xFF, 0x01, 1, 0x02, 0x22, 0xCE, 0xFA];
        assert_eq!(decode(&b, 1), Err(Skip::CellPayload));
    }
}
