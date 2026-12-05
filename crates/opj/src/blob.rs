//! The value blob behind a column header: `05 <varint rows>`, items, `ce fa`.
//!
//! Items cover the rows in order:
//!
//! * `ff ff <varint count> <u8 kind> <runs>`: a segment of `count` cells. Kind 0 holds
//!   numbers, kind 1 text. A run is `<varint x>`: odd `x` stores `(x + 1) / 2` cells one after
//!   another, even `x` stores one cell that repeats `x / 2` times. In kind 0 a run of several
//!   stored numbers is `<u8 level>` and an FPC stream, every other number is a value code
//!   (below); in kind 1 every text is `<varint len> <bytes>`.
//! * `00 00 <value code>`: one number. `01 00 <varint len> <bytes>`: one text.
//!
//! A value code is one byte: `9n + 8` (n = 1..8) followed by the top `n` bytes of the double
//! (the low bytes are zero), `0x64` for `+0.0`, `0x65` for Origin's missing value. An empty
//! text is an empty cell. Everything else seen in the corpus is a [`Skip`], never a guess.
//! See `docs/format/opju.md` for the proof of each rule.

use crate::fpc;
use ordinate_model::{Cell, ColumnData, MISSING};

/// The decoder refuses columns longer than this, whatever the file says (a repeated cell
/// costs a few bytes, so a count read from the file cannot be checked against the input).
pub const MAX_ROWS: u64 = 1 << 22;

/// The most memory the decoded values of one file may take (see [`cost`]). A repeated cell
/// costs a few bytes in the file whatever its length in memory, so a small file could
/// otherwise ask for any amount; the corpus's largest file decodes to about 100 MB.
pub const MAX_FILE_BYTES: usize = 1 << 30;

/// Why a column's blob was not decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Skip {
    /// The blob is empty or ends inside a field.
    Truncated,
    /// First byte is not `05`. `04` holds text cells as numbers that point into a string set
    /// kept outside the blob, which is not decoded.
    Codec(u8),
    /// More rows than [`MAX_ROWS`].
    RowsLimit(u64),
    /// The row count in the blob differs from the one in the column header.
    RowsMismatch { header: u32, blob: u64 },
    /// An item tag other than `ff ff`, `00 00`, `01 00`; a kind other than 0 and 1; a count or
    /// run that is zero or does not fit the rows left.
    Segment,
    /// A value code that is not `9n + 8`, `0x64` or `0x65`.
    ValueCode(u8),
    /// A text cell with bytes above 0x7F: every text in the corpus is ASCII, so the encoding
    /// of the others is not proven.
    TextEncoding,
    /// The values would take more memory than the file's budget has left
    /// ([`MAX_FILE_BYTES`]).
    MemoryLimit,
    /// The FPC stream was refused or ran out; the message names why.
    Fpc(String),
    /// All items parsed and covered the rows, but `ce fa` does not follow: the one outcome
    /// that contradicts the layout, and a hard failure in the corpus test.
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
            Skip::ValueCode(_) => "unknown value code",
            Skip::TextEncoding => "text cell not ASCII",
            Skip::MemoryLimit => "decoded size over the decoder limit",
            Skip::Fpc(_) => "FPC refused or ran out",
            Skip::NoEndMarker => "no end marker after a complete layout",
            Skip::LengthMismatch { .. } => "layout length differs from the trailer",
        }
    }
}

impl std::fmt::Display for Skip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Skip::Codec(b) | Skip::ValueCode(b) => write!(f, "{}: 0x{b:02x}", self.reason()),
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

/// Code of `+0.0` and of the missing value; the others are `9n + 8`.
pub const CODE_ZERO: u8 = 0x64;
pub const CODE_MISSING: u8 = 0x65;

/// One value code at `blob[pos]`: the double and the position after it.
fn value(blob: &[u8], pos: usize) -> Result<(f64, usize), Skip> {
    let code = *blob.get(pos).ok_or(Skip::Truncated)?;
    match code {
        CODE_ZERO => Ok((0.0, pos + 1)),
        CODE_MISSING => Ok((MISSING, pos + 1)),
        _ if code >= 17 && (code - 8) % 9 == 0 && code <= 80 => {
            let n = usize::from((code - 8) / 9);
            let top = blob.get(pos + 1..pos + 1 + n).ok_or(Skip::Truncated)?;
            let mut le = [0u8; 8];
            le[8 - n..].copy_from_slice(top);
            Ok((f64::from_le_bytes(le), pos + 1 + n))
        }
        _ => Err(Skip::ValueCode(code)),
    }
}

/// One text `<varint len> <bytes>` at `blob[pos]`.
fn text(blob: &[u8], pos: usize) -> Result<(&[u8], usize), Skip> {
    let (len, p) = varint(blob, pos).ok_or(Skip::Truncated)?;
    let avail = blob.len().saturating_sub(p) as u64;
    if len > avail {
        return Err(Skip::Truncated);
    }
    let len = len as usize;
    let s = &blob[p..p + len];
    if !s.is_ascii() {
        return Err(Skip::TextEncoding);
    }
    Ok((s, p + len))
}

/// One text cell of codec 04: `<varint index>` into the column's string set, the strings
/// written one after another, each ended by NUL. Index 0 is the empty cell, any other is the
/// byte offset of a string plus one; an index that does not point at the start of a string
/// is refused.
fn indexed<'a>(blob: &[u8], pos: usize, set: &'a [u8]) -> Result<(&'a [u8], usize), Skip> {
    let (i, p) = varint(blob, pos).ok_or(Skip::Truncated)?;
    if i == 0 {
        return Ok((&[], p));
    }
    let off = usize::try_from(i - 1).map_err(|_| Skip::Segment)?;
    if off >= set.len() || (off > 0 && set[off - 1] != 0) {
        return Err(Skip::Segment);
    }
    let end = set[off..]
        .iter()
        .position(|&b| b == 0)
        .ok_or(Skip::Segment)?;
    let s = &set[off..off + end];
    if !s.is_ascii() {
        return Err(Skip::TextEncoding);
    }
    Ok((s, p))
}

/// A text cell: in place (codec 05) or an index into the string set (codec 04).
fn text_cell<'a>(
    blob: &'a [u8],
    pos: usize,
    set: Option<&'a [u8]>,
) -> Result<(&'a [u8], usize), Skip> {
    match set {
        Some(set) => indexed(blob, pos, set),
        None => text(blob, pos),
    }
}

/// Memory the decoded values take: what [`decode`] counts against its budget.
pub fn cost(data: &ColumnData) -> usize {
    match data {
        ColumnData::Numeric(v) => v.len() * size_of::<f64>(),
        ColumnData::Text(v) => {
            v.len() * size_of::<String>() + v.iter().map(String::len).sum::<usize>()
        }
        ColumnData::Mixed(v) => {
            v.len() * size_of::<Cell>()
                + v.iter()
                    .map(|c| match c {
                        Cell::Text(s) => s.len(),
                        _ => 0,
                    })
                    .sum::<usize>()
        }
    }
}

/// The cells as they are read: numbers for every row, and the text runs on top.
struct Cells {
    nums: Vec<f64>,
    /// `(first row, rows, text)`; an empty text is an empty cell.
    texts: Vec<(usize, usize, String)>,
    /// Bytes the texts will take once every cell holds its own copy.
    text_bytes: usize,
    /// What the column may take in all.
    budget: usize,
}

impl Cells {
    fn number(&mut self, v: f64, times: usize) {
        self.nums.resize(self.nums.len() + times, v);
    }

    fn text(&mut self, s: &[u8], times: usize) -> Result<(), Skip> {
        // Checked before the text is kept: a repeated text costs its length once per cell.
        let cost = s.len().checked_mul(times).ok_or(Skip::MemoryLimit)?;
        self.text_bytes = self
            .text_bytes
            .checked_add(cost)
            .filter(|&n| n <= self.budget)
            .ok_or(Skip::MemoryLimit)?;
        let at = self.nums.len();
        self.nums.resize(at + times, MISSING);
        // Consecutive equal texts (runs of empty cells) share one entry.
        if let Some(last) = self.texts.last_mut()
            && last.0 + last.1 == at
            && last.2.as_bytes() == s
        {
            last.1 += times;
            return Ok(());
        }
        // ASCII was checked, so this is the text as stored.
        self.texts
            .push((at, times, s.iter().map(|&b| char::from(b)).collect()));
        Ok(())
    }

    /// Numbers only when no cell holds a text; text only when no cell holds a number.
    fn finish(self) -> Result<ColumnData, Skip> {
        if self.texts.iter().all(|t| t.2.is_empty()) {
            return Ok(ColumnData::Numeric(self.nums));
        }
        let text_rows: usize = self.texts.iter().map(|t| t.1).sum();
        let per_cell = if text_rows == self.nums.len() {
            size_of::<String>()
        } else {
            size_of::<Cell>()
        };
        if self.nums.len() * per_cell + self.text_bytes > self.budget {
            return Err(Skip::MemoryLimit);
        }
        if text_rows == self.nums.len() {
            let mut v = Vec::with_capacity(text_rows);
            for (_, n, s) in &self.texts {
                v.resize(v.len() + n, s.clone());
            }
            return Ok(ColumnData::Text(v));
        }
        let mut cells: Vec<Cell> = self.nums.into_iter().map(Cell::Number).collect();
        for (at, n, s) in self.texts {
            let c = if s.is_empty() {
                Cell::Empty
            } else {
                Cell::Text(s)
            };
            cells[at..at + n].fill(c);
        }
        Ok(ColumnData::Mixed(cells))
    }
}

/// Decodes a blob that starts at `blob[0]`. Returns the cells and the number of bytes used,
/// the end marker included. `blob` may continue after the marker. The values may take at most
/// `budget` bytes of memory ([`cost`]); the check comes before the memory is taken.
pub fn decode(blob: &[u8], header_rows: u32, budget: usize) -> Result<(ColumnData, usize), Skip> {
    decode_with(blob, header_rows, budget, None)
}

/// [`decode`], and codec 04 when the column's string set is given: the same items, but a
/// text cell is an index into `strings` (see `docs/format/opju.md`).
pub fn decode_with(
    blob: &[u8],
    header_rows: u32,
    budget: usize,
    strings: Option<&[u8]>,
) -> Result<(ColumnData, usize), Skip> {
    let codec = *blob.first().ok_or(Skip::Truncated)?;
    let set = match (codec, strings) {
        (0x05, _) => None,
        (0x04, Some(s)) => Some(s),
        _ => return Err(Skip::Codec(codec)),
    };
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
    if rows * size_of::<f64>() > budget {
        return Err(Skip::MemoryLimit);
    }
    let mut cells = Cells {
        nums: Vec::new(),
        texts: Vec::new(),
        text_bytes: 0,
        budget,
    };
    while cells.nums.len() < rows {
        match blob.get(pos..pos + 2) {
            Some([0x00, 0x00]) => {
                let (v, p) = value(blob, pos + 2)?;
                cells.number(v, 1);
                pos = p;
            }
            Some([0x01, 0x00]) => {
                let (s, p) = text_cell(blob, pos + 2, set)?;
                cells.text(s, 1)?;
                pos = p;
            }
            Some([0xFF, 0xFF]) => pos = segment(blob, pos + 2, rows, &mut cells, set)?,
            Some(_) => return Err(Skip::Segment),
            None => return Err(Skip::Truncated),
        }
    }
    if blob.get(pos..pos + 2) != Some(&[0xCE, 0xFA][..]) {
        return Err(Skip::NoEndMarker);
    }
    Ok((cells.finish()?, pos + 2))
}

/// One `ff ff` segment from its count field on; returns the position after it.
fn segment(
    blob: &[u8],
    pos: usize,
    rows: usize,
    cells: &mut Cells,
    set: Option<&[u8]>,
) -> Result<usize, Skip> {
    let (count, p) = varint(blob, pos).ok_or(Skip::Truncated)?;
    let kind = *blob.get(p).ok_or(Skip::Truncated)?;
    let mut pos = p + 1;
    // A count that does not fit the rows left is refused before anything is allocated.
    let left = rows - cells.nums.len();
    if count == 0 || count > left as u64 || kind > 1 {
        return Err(Skip::Segment);
    }
    let mut left = count as usize;
    while left > 0 {
        let (x, p) = varint(blob, pos).ok_or(Skip::Truncated)?;
        pos = p;
        let stored = x % 2 == 1;
        let m = if stored { x / 2 + 1 } else { x / 2 };
        if m == 0 || m > left as u64 {
            return Err(Skip::Segment);
        }
        let m = m as usize;
        match (kind, stored) {
            (0, true) if m >= 2 => {
                let level = *blob.get(pos).ok_or(Skip::Truncated)?;
                let (vals, end) =
                    fpc::decode(blob, pos + 1, m, level).map_err(|e| Skip::Fpc(e.to_string()))?;
                cells.nums.extend(vals);
                pos = end;
            }
            (0, _) => {
                // one stored number, or one number repeated
                let (v, p) = value(blob, pos)?;
                cells.number(v, m);
                pos = p;
            }
            (_, true) => {
                for _ in 0..m {
                    let (s, p) = text_cell(blob, pos, set)?;
                    cells.text(s, 1)?;
                    pos = p;
                }
            }
            (_, false) => {
                let (s, p) = text_cell(blob, pos, set)?;
                cells.text(s, m)?;
                pos = p;
            }
        }
        left -= m;
    }
    Ok(pos)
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

    fn head(rows: u64) -> Vec<u8> {
        let mut b = vec![0x05];
        b.extend(varint_bytes(rows));
        b
    }

    fn seg(b: &mut Vec<u8>, count: u64, kind: u8) {
        b.extend([0xFF, 0xFF]);
        b.extend(varint_bytes(count));
        b.push(kind);
    }

    fn blob_of(values: &[f64], empties: u64) -> Vec<u8> {
        let mut b = head(values.len() as u64 + empties);
        if !values.is_empty() {
            let n = values.len() as u64;
            seg(&mut b, n, 0);
            b.extend(varint_bytes(2 * n - 1));
            b.push(12);
            b.extend(fpc::encode(values, 12));
        }
        if empties > 0 {
            seg(&mut b, empties, 1);
            b.extend(varint_bytes(2 * empties));
            b.push(0);
        }
        b.extend([0xCE, 0xFA]);
        b
    }

    fn nums(d: ColumnData) -> Vec<u64> {
        match d {
            ColumnData::Numeric(v) => v.iter().map(|x| x.to_bits()).collect(),
            other => panic!("not numeric: {other:?}"),
        }
    }

    #[test]
    fn values_and_empty_cells() {
        let v = [1.5, 2.5, -3.0];
        let b = blob_of(&v, 4);
        let (cells, used) = decode(&b, 7, MAX_FILE_BYTES).unwrap();
        assert_eq!(used, b.len());
        let mut want: Vec<u64> = v.iter().map(|x| x.to_bits()).collect();
        want.extend([MISSING.to_bits(); 4]);
        assert_eq!(nums(cells), want);
    }

    #[test]
    fn value_codes_store_the_top_bytes() {
        // 1.0 in 2 bytes, 0.085 in 8, -0.0 in 1, then +0.0 and missing without bytes
        let mut b = head(6);
        b.extend([0, 0, 0x1A, 0xF0, 0x3F]);
        b.extend([0, 0, 0x50]);
        b.extend(0.085f64.to_le_bytes());
        b.extend([0, 0, 0x11, 0x80]);
        b.extend([0, 0, CODE_ZERO, 0, 0, CODE_MISSING]);
        // one cell repeated: 4095.0 in 3 bytes, twice
        seg(&mut b, 2, 0);
        b.extend([0x04, 0x23, 0xFE, 0xAF, 0x40]);
        b.extend([0xCE, 0xFA]);
        b[1] = 7;
        let (c, used) = decode(&b, 7, MAX_FILE_BYTES).unwrap();
        assert_eq!(used, b.len());
        let want = [1.0, 0.085, -0.0, 0.0, MISSING, 4095.0, 4095.0];
        let want: Vec<u64> = want.iter().map(|x| x.to_bits()).collect();
        assert_eq!(nums(c), want);
    }

    #[test]
    fn runs_mix_fpc_repeats_and_single_values() {
        // 3 FPC values, 6 repeats of 4095, 1 single value (x = 1), 2 FPC values
        let mut b = head(12);
        seg(&mut b, 12, 0);
        b.extend([0x05, 12]);
        b.extend(fpc::encode(&[1.0, 2.0, 3.0], 12));
        b.extend([0x0C, 0x23, 0xFE, 0xAF, 0x40]);
        b.extend([0x01, 0x1A, 0x08, 0x40]);
        b.extend([0x03, 12]);
        b.extend(fpc::encode(&[5.0, 6.0], 12));
        b.extend([0xCE, 0xFA]);
        let (c, used) = decode(&b, 12, MAX_FILE_BYTES).unwrap();
        assert_eq!(used, b.len());
        let mut want = vec![1.0, 2.0, 3.0];
        want.extend([4095.0; 6]);
        want.extend([3.0, 5.0, 6.0]);
        assert_eq!(c, ColumnData::Numeric(want));
    }

    #[test]
    fn texts_make_text_or_mixed_columns() {
        // two texts, then three empty cells
        let mut b = head(5);
        seg(&mut b, 5, 1);
        b.extend([0x03, 2, b'a', b'b', 1, b'c', 0x06, 0]);
        b.extend([0xCE, 0xFA]);
        let (c, _) = decode(&b, 5, MAX_FILE_BYTES).unwrap();
        assert_eq!(
            c,
            ColumnData::Text(vec![
                "ab".into(),
                "c".into(),
                "".into(),
                "".into(),
                "".into()
            ])
        );
        // a single text, a single number, an empty single text
        let mut b = head(3);
        b.extend([1, 0, 1, b'x', 0, 0, 0x1A, 0xF0, 0x3F, 1, 0, 0, 0xCE, 0xFA]);
        let (c, _) = decode(&b, 3, MAX_FILE_BYTES).unwrap();
        assert_eq!(
            c,
            ColumnData::Mixed(vec![Cell::Text("x".into()), Cell::Number(1.0), Cell::Empty])
        );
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
        assert!(matches!(
            decode(&b, 1, MAX_FILE_BYTES),
            Err(Skip::RowsLimit(_))
        ));
        // header rows disagree
        assert!(matches!(
            decode(&blob_of(&[1.0], 0), 2, MAX_FILE_BYTES),
            Err(Skip::RowsMismatch { .. })
        ));
        // a segment count larger than the rows left
        let mut b = vec![0x05, 0x02, 0xFF, 0xFF];
        b.extend(varint_bytes(1 << 40));
        b.extend([0, 0x01, 12]);
        assert_eq!(decode(&b, 2, MAX_FILE_BYTES), Err(Skip::Segment));
        // an empty-cell count of 2^22 + 1 in a file of a few bytes is refused by the rows limit
        let mut b = vec![0x05];
        b.extend(varint_bytes(MAX_ROWS + 1));
        assert!(matches!(
            decode(&b, MAX_ROWS as u32 + 1, MAX_FILE_BYTES),
            Err(Skip::RowsLimit(_))
        ));
        // a run longer than its segment, and a run of zero cells
        for x in [u64::MAX, 1 << 40, 6, 0] {
            let mut b = head(2);
            seg(&mut b, 2, 0);
            b.extend(varint_bytes(x));
            b.extend([CODE_ZERO, 0xCE, 0xFA]);
            assert_eq!(decode(&b, 2, MAX_FILE_BYTES), Err(Skip::Segment), "run {x}");
        }
        // an FPC level outside 1..=24
        let mut b = blob_of(&[1.0, 2.0], 0);
        b[7] = 200;
        assert!(matches!(decode(&b, 2, MAX_FILE_BYTES), Err(Skip::Fpc(_))));
        // FPC count the remaining bytes cannot hold
        let b = vec![0x05, 0x40, 0xFF, 0xFF, 0x40, 0, 0x7F, 12];
        assert!(matches!(decode(&b, 64, MAX_FILE_BYTES), Err(Skip::Fpc(_))));
    }

    #[test]
    fn crafted_text_is_bounded() {
        // a text length far beyond the blob
        let mut b = head(1);
        b.extend([1, 0]);
        b.extend(varint_bytes(u64::MAX >> 1));
        assert_eq!(decode(&b, 1, MAX_FILE_BYTES), Err(Skip::Truncated));
        // a 1 KiB text repeated 2^22 times would be 4 GiB: refused before it is built
        let mut b = head(MAX_ROWS);
        seg(&mut b, MAX_ROWS, 1);
        b.extend(varint_bytes(2 * MAX_ROWS));
        b.extend(varint_bytes(1024));
        b.extend([b'a'; 1024]);
        b.extend([0xCE, 0xFA]);
        assert_eq!(
            decode(&b, MAX_ROWS as u32, MAX_FILE_BYTES),
            Err(Skip::MemoryLimit)
        );
        // the numbers alone over what the budget has left
        let b = blob_of(&[1.0, 2.0], 0);
        assert_eq!(decode(&b, 2, 15), Err(Skip::MemoryLimit));
        assert!(decode(&b, 2, 16).is_ok());
        // one text among many empty cells: the cells of a mixed column count, not the text
        let mut b = head(1000);
        b.extend([1, 0, 1, b'x', 0, 0, CODE_ZERO]);
        seg(&mut b, 998, 1);
        b.extend(varint_bytes(2 * 998));
        b.extend([0, 0xCE, 0xFA]);
        let (c, _) = decode(&b, 1000, MAX_FILE_BYTES).unwrap();
        let need = cost(&c);
        assert_eq!(need, 1000 * size_of::<Cell>() + 1);
        assert_eq!(decode(&b, 1000, need - 1), Err(Skip::MemoryLimit));
        assert!(decode(&b, 1000, need).is_ok());
        // the same run of empty texts costs no text bytes and decodes
        let mut b = head(MAX_ROWS);
        seg(&mut b, MAX_ROWS, 1);
        b.extend(varint_bytes(2 * MAX_ROWS));
        b.extend([0, 0xCE, 0xFA]);
        let (c, _) = decode(&b, MAX_ROWS as u32, MAX_FILE_BYTES).unwrap();
        assert!(matches!(c, ColumnData::Numeric(v) if v.len() == MAX_ROWS as usize));
        // text bytes above 0x7F
        let mut b = head(1);
        b.extend([1, 0, 1, 0xE4, 0xCE, 0xFA]);
        assert_eq!(decode(&b, 1, MAX_FILE_BYTES), Err(Skip::TextEncoding));
    }

    #[test]
    fn unknown_layouts_are_skips_not_guesses() {
        assert_eq!(decode(&[0x04, 1], 1, MAX_FILE_BYTES), Err(Skip::Codec(4)));
        assert_eq!(decode(&[], 1, MAX_FILE_BYTES), Err(Skip::Truncated));
        let mut b = blob_of(&[1.0, 2.0], 0);
        let n = b.len();
        b[n - 2] = 0; // no end marker
        assert_eq!(decode(&b, 2, MAX_FILE_BYTES), Err(Skip::NoEndMarker));
        // a value code outside 9n + 8, 0x64, 0x65
        for code in [0x00, 0x08, 0x12, 0x59, 0x63, 0x66, 0xFF] {
            let b = vec![0x05, 0x01, 0, 0, code, 0, 0, 0, 0, 0, 0, 0, 0, 0xCE, 0xFA];
            assert_eq!(decode(&b, 1, MAX_FILE_BYTES), Err(Skip::ValueCode(code)));
        }
        // kind 2, an unknown item tag
        let b = vec![0x05, 0x01, 0xFF, 0xFF, 0x01, 2, 0x01, CODE_ZERO, 0xCE, 0xFA];
        assert_eq!(decode(&b, 1, MAX_FILE_BYTES), Err(Skip::Segment));
        let b = vec![0x05, 0x01, 0x02, 0x00, CODE_ZERO, 0xCE, 0xFA];
        assert_eq!(decode(&b, 1, MAX_FILE_BYTES), Err(Skip::Segment));
        // a zero byte between the last item and the end marker is not part of the layout
        let b = vec![0x05, 0x01, 0, 0, CODE_ZERO, 0, 0xCE, 0xFA];
        assert_eq!(decode(&b, 1, MAX_FILE_BYTES), Err(Skip::NoEndMarker));
    }

    #[test]
    fn codec_04_cells_point_into_the_string_set() {
        // 4 rows: one stored index run of 3 (1, 7, 0), then index 7 twice... as 2 cells.
        let set = b"1 min\x0027 min\x00";
        let mut b = vec![0x04, 4];
        seg(&mut b, 4, 1);
        b.extend([5, 1, 7, 0]); // 3 stored cells
        b.extend([2, 7]); // one cell, once
        b.extend([0xCE, 0xFA]);
        let (cells, used) = decode_with(&b, 4, MAX_FILE_BYTES, Some(set)).unwrap();
        assert_eq!(used, b.len());
        assert_eq!(
            cells,
            ColumnData::Text(vec![
                "1 min".into(),
                "27 min".into(),
                String::new(),
                "27 min".into()
            ])
        );
        // Without its string set a codec 04 blob is a skip.
        assert_eq!(decode(&b, 4, MAX_FILE_BYTES), Err(Skip::Codec(4)));
    }

    #[test]
    fn codec_04_refuses_an_index_inside_a_string_or_past_the_set() {
        let set = b"1 min\x0027 min\x00";
        for bad in [3u8, 40] {
            let mut b = vec![0x04, 1];
            seg(&mut b, 1, 1);
            b.extend([1, bad, 0xCE, 0xFA]);
            assert_eq!(
                decode_with(&b, 1, MAX_FILE_BYTES, Some(set)),
                Err(Skip::Segment),
                "index {bad}"
            );
        }
    }
}
