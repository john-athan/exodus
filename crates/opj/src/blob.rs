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
//! text is an empty cell. Texts are UTF-8.
//!
//! That is the layout of a "text and numeric" column (bit 0x100 of the data type at 0x16 in
//! the header, as in `.opj`). A column without that bit has no items ([`Layout`]): a numeric
//! one holds the runs of one kind 0 segment of all rows, a text one (value size above 8)
//! holds every row as `<varint len> <bytes>`; neither ends with `ce fa`.
//!
//! Everything else seen in the corpus is a [`Skip`], never a guess. See
//! `docs/format/opju.md` for the proof of each rule.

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
    /// A text cell that is not UTF-8 (every other text of an `.opju` is).
    TextEncoding,
    /// A function or virtual dataset: its values are computed by Origin, not stored.
    Computed,
    /// A data type and value size whose blob layout is not known.
    Layout { dtype: u16, size: u8 },
    /// A column whose cells are 16 bytes (complex numbers): the layout is read, the values
    /// have no place in the model.
    Complex,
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
            Skip::TextEncoding => "text cell not UTF-8",
            Skip::Complex => "complex values have no model equivalent",
            Skip::Layout { .. } => "blob layout of this data type not known",
            Skip::Computed => "a function or virtual dataset: values computed, not stored",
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
            Skip::Layout { dtype, size } => {
                write!(
                    f,
                    "{}: type 0x{dtype:04x}, value size {size}",
                    self.reason()
                )
            }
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
    if std::str::from_utf8(s).is_err() {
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
    if std::str::from_utf8(s).is_err() {
        return Err(Skip::TextEncoding);
    }
    Ok((s, p))
}

/// Where a column's texts are.
#[derive(Clone, Copy)]
enum Strings<'a> {
    /// In the blob (codec 05).
    Inline,
    /// In the string set, the blob holds indices (codec 04).
    Set(&'a [u8]),
    /// Indices into a string set not at hand: read for the blob's length only, every text
    /// is taken as empty and the cells are not kept.
    Unresolved,
}

/// A text cell: in place (codec 05) or an index into the string set (codec 04).
fn text_cell<'a>(blob: &'a [u8], pos: usize, set: Strings<'a>) -> Result<(&'a [u8], usize), Skip> {
    match set {
        Strings::Set(set) => indexed(blob, pos, set),
        Strings::Inline => text(blob, pos),
        Strings::Unresolved => {
            let (_, p) = varint(blob, pos).ok_or(Skip::Truncated)?;
            Ok((&[], p))
        }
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

/// The forms the numbers of a blob were stored in. A date column (`24531040__09_doksuri.opju`
/// `Book1_A`) stores its numbers in kind 3 segments; a writer keeps that kind only where it
/// knows every number's form.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NumberForms {
    /// A kind 0 segment, or the runs of a numbers layout.
    pub numbers: bool,
    /// A kind 3 segment (dates).
    pub dates: bool,
    /// A single number item, `00 00 <value code>`.
    pub singles: bool,
}

/// The cells as they are read: numbers for every row, and the text runs on top.
struct Cells {
    forms: NumberForms,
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
        // UTF-8 was checked where the text was read.
        let s = std::str::from_utf8(s).map_err(|_| Skip::TextEncoding)?;
        self.texts.push((at, times, s.to_string()));
        Ok(())
    }

    /// Every cell as stored: a number, a text, or an empty cell (an empty text). The model
    /// reads an empty cell of a numeric column as the missing value; this keeps them apart, so
    /// a writer can store each untouched cell the way it was.
    fn stored(self) -> Result<Vec<Stored>, Skip> {
        let text_rows: usize = self.texts.iter().map(|t| t.1).sum();
        let need = self
            .nums
            .len()
            .checked_mul(size_of::<Stored>())
            .and_then(|n| n.checked_add(self.text_bytes))
            .ok_or(Skip::MemoryLimit)?;
        if need > self.budget || text_rows > self.nums.len() {
            return Err(Skip::MemoryLimit);
        }
        let mut cells: Vec<Stored> = self.nums.into_iter().map(Stored::Num).collect();
        for (at, n, s) in self.texts {
            let c = if s.is_empty() {
                Stored::Empty
            } else {
                Stored::Text(s)
            };
            cells[at..at + n].fill(c);
        }
        Ok(cells)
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

/// One cell as the blob stores it.
#[derive(Clone, Debug)]
pub enum Stored {
    /// A number (Origin's missing value included).
    Num(f64),
    /// A non-empty text.
    Text(String),
    /// An empty cell: an empty text, which the model reads as the missing value.
    Empty,
}

/// Cells are equal when their bits are: two missing values are equal, `0.0` and `-0.0` are not.
impl PartialEq for Stored {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Stored::Num(a), Stored::Num(b)) => a.to_bits() == b.to_bits(),
            (Stored::Text(a), Stored::Text(b)) => a == b,
            (Stored::Empty, Stored::Empty) => true,
            _ => false,
        }
    }
}

/// How a column's cells are laid out in its blob, from the column header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Items (`ff ff` segments, single numbers and texts) and `ce fa`: a text and numeric
    /// column, the data type at 0x16 has bit 0x100.
    Items,
    /// The runs of one kind 0 segment over all rows: a numeric column of doubles.
    Numbers,
    /// Every row a `<varint len> <bytes>` text: a text column (value size above 8).
    Texts,
    /// Runs as in [`Layout::Numbers`] whose FPC pieces hold two doubles per cell.
    Complex,
}

/// The data type field and the value size field of a column header.
const DTYPE_OFF: usize = 0x16;
const VALUESIZE_OFF: usize = 0x3D;
/// Bit of the data type that marks a dataset whose values are computed, not stored: a
/// function (`0x6081` in `.opj`, `0x60b1` and `0x20b1` here, the blob `05 01` and the formula,
/// `0.08593*x-0.26664` in `20767290__Origin_dataset_TbAl2Ge2.opju`) or a virtual matrix
/// (`0x60a4`, `0x60a5`, `_virtual_series` in `21819240__Raman_data.opju`).
const COMPUTED: u16 = 0x80;
/// Bit of the data type that marks a text and numeric column (liborigin reads the same bit
/// in `.opj`).
const TEXT_NUMERIC: u16 = 0x100;

impl Layout {
    /// The layout a column header announces. A value size the corpus does not prove (4, or
    /// 9 to 15 without the text and numeric bit) is a [`Skip::Layout`].
    pub fn of_header(h: &[u8]) -> Result<Layout, Skip> {
        let (Some(d), Some(&size)) = (h.get(DTYPE_OFF..DTYPE_OFF + 2), h.get(VALUESIZE_OFF)) else {
            return Err(Skip::Truncated);
        };
        let dtype = u16::from_le_bytes([d[0], d[1]]);
        if dtype & COMPUTED != 0 {
            return Err(Skip::Computed);
        }
        if dtype & TEXT_NUMERIC != 0 {
            return Ok(Layout::Items);
        }
        match size {
            8 => Ok(Layout::Numbers),
            16 => Ok(Layout::Complex),
            s if s > 16 => Ok(Layout::Texts),
            s => Err(Skip::Layout { dtype, size: s }),
        }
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
    decode_as(blob, header_rows, budget, strings, Layout::Items)
}

/// [`decode_with`] for the layout the column header names ([`Layout::of_header`]).
pub fn decode_as(
    blob: &[u8],
    header_rows: u32,
    budget: usize,
    strings: Option<&[u8]>,
    layout: Layout,
) -> Result<(ColumnData, usize), Skip> {
    let codec = *blob.first().ok_or(Skip::Truncated)?;
    let set = match (codec, strings) {
        (0x05, _) => Strings::Inline,
        (0x04, Some(s)) => Strings::Set(s),
        _ => return Err(Skip::Codec(codec)),
    };
    decode_strings(blob, header_rows, budget, set, layout)
}

/// The length of a blob in `layout`, the end marker included, without its values: a codec 04
/// blob is read without its string set (the walk meets the blob before the record that holds
/// the set).
pub fn blob_len(blob: &[u8], header_rows: u32, layout: Layout) -> Result<usize, Skip> {
    let set = match blob.first() {
        Some(0x04) => Strings::Unresolved,
        _ => Strings::Inline,
    };
    decode_strings(blob, header_rows, MAX_FILE_BYTES, set, layout).map(|(_, n)| n)
}

/// [`decode_as`] that keeps every cell as stored ([`Stored`]): an empty cell stays apart from
/// a missing number. Codec 05 only; the same bounds as [`decode`].
pub fn decode_stored(
    blob: &[u8],
    header_rows: u32,
    budget: usize,
    layout: Layout,
) -> Result<(Vec<Stored>, usize), Skip> {
    decode_stored_forms(blob, header_rows, budget, layout).map(|(c, n, _)| (c, n))
}

/// [`decode_stored`], and the forms its numbers were stored in.
pub fn decode_stored_forms(
    blob: &[u8],
    header_rows: u32,
    budget: usize,
    layout: Layout,
) -> Result<(Vec<Stored>, usize, NumberForms), Skip> {
    match blob.first() {
        Some(0x05) => {}
        Some(&c) => return Err(Skip::Codec(c)),
        None => return Err(Skip::Truncated),
    }
    let (cells, used) = decode_cells(blob, header_rows, budget, Strings::Inline, layout)?;
    let forms = cells.forms;
    Ok((cells.stored()?, used, forms))
}

fn decode_strings(
    blob: &[u8],
    header_rows: u32,
    budget: usize,
    set: Strings<'_>,
    layout: Layout,
) -> Result<(ColumnData, usize), Skip> {
    let (cells, used) = decode_cells(blob, header_rows, budget, set, layout)?;
    Ok((cells.finish()?, used))
}

fn decode_cells(
    blob: &[u8],
    header_rows: u32,
    budget: usize,
    set: Strings<'_>,
    layout: Layout,
) -> Result<(Cells, usize), Skip> {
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
        forms: NumberForms::default(),
        nums: Vec::new(),
        texts: Vec::new(),
        text_bytes: 0,
        budget,
    };
    match layout {
        Layout::Items => {}
        Layout::Numbers | Layout::Complex if rows == 0 => {
            return Ok((cells, pos));
        }
        Layout::Numbers => {
            cells.forms.numbers = true;
            let end = runs(blob, pos, rows, 0, &mut cells, set, 1)?;
            return Ok((cells, end));
        }
        Layout::Complex => {
            // read to know where the blob ends; two doubles per cell are not a column
            let mut scratch = Cells {
                forms: NumberForms::default(),
                nums: Vec::new(),
                texts: Vec::new(),
                text_bytes: 0,
                budget,
            };
            runs(blob, pos, rows, 0, &mut scratch, set, 2)?;
            return Err(Skip::Complex);
        }
        Layout::Texts => {
            for _ in 0..rows {
                let (s, p) = text_cell(blob, pos, set)?;
                cells.text(s, 1)?;
                pos = p;
            }
            return Ok((cells, pos));
        }
    }
    while cells.nums.len() < rows {
        match blob.get(pos..pos + 2) {
            Some([0x00, 0x00]) => {
                cells.forms.singles = true;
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
    Ok((cells, pos + 2))
}

/// One `ff ff` segment from its count field on; returns the position after it.
fn segment(
    blob: &[u8],
    pos: usize,
    rows: usize,
    cells: &mut Cells,
    set: Strings<'_>,
) -> Result<usize, Skip> {
    let (count, p) = varint(blob, pos).ok_or(Skip::Truncated)?;
    let kind = *blob.get(p).ok_or(Skip::Truncated)?;
    // A count that does not fit the rows left is refused before anything is allocated.
    let left = rows - cells.nums.len();
    if count == 0 || count > left as u64 || !matches!(kind, 0 | 1 | 3) {
        return Err(Skip::Segment);
    }
    // Kind 3 holds numbers as kind 0 does: the dates of a date column (Origin's day numbers,
    // `24531040__09_doksuri.opju` `Book1_A`: 4 703 times from 2460152, 2023-07-27, in one
    // FPC piece; the x of Graph1 to Graph8).
    match kind {
        0 => cells.forms.numbers = true,
        3 => cells.forms.dates = true,
        _ => {}
    }
    let kind = if kind == 3 { 0 } else { kind };
    runs(blob, p + 1, count as usize, kind, cells, set, 1)
}

/// The runs of a segment of `count` cells of `kind`, from `blob[pos]`; returns the position
/// after them. `per_cell` doubles make one cell of an FPC piece (2 for complex numbers; such
/// cells are only counted, the caller does not keep them).
fn runs(
    blob: &[u8],
    mut pos: usize,
    count: usize,
    kind: u8,
    cells: &mut Cells,
    set: Strings<'_>,
    per_cell: usize,
) -> Result<usize, Skip> {
    let mut left = count;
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
                let (vals, end) = fpc::decode(blob, pos + 1, m * per_cell, level)
                    .map_err(|e| Skip::Fpc(e.to_string()))?;
                if per_cell == 1 {
                    cells.nums.extend(vals);
                } else {
                    cells.number(MISSING, m);
                }
                pos = end;
            }
            (0, _) => {
                // one stored number, or one number repeated
                let mut v = 0.0;
                for _ in 0..per_cell {
                    (v, pos) = value(blob, pos)?;
                }
                cells.number(v, m);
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
    fn date_segments_hold_numbers() {
        // `24531040__09_doksuri.opju` `Book1_A`: `ff ff <count> 03`, then FPC as in kind 0
        let days = [
            2460152.0,
            2460152.0 + 1.0 / 1440.0,
            2460152.0 + 2.0 / 1440.0,
        ];
        let mut b = head(3);
        seg(&mut b, 3, 3);
        b.extend(varint_bytes(5));
        b.push(12);
        b.extend(fpc::encode(&days, 12));
        b.extend([0xCE, 0xFA]);
        let (c, used) = decode(&b, 3, MAX_FILE_BYTES).unwrap();
        assert_eq!(used, b.len());
        assert_eq!(
            nums(c),
            days.iter().map(|x| x.to_bits()).collect::<Vec<_>>()
        );
        // kinds 2 and 4 stay unknown
        for k in [2, 4] {
            // 05 03, ff ff, the count, then the kind at 5
            let mut x = b.clone();
            x[5] = k;
            assert_eq!(
                decode(&x, 3, MAX_FILE_BYTES),
                Err(Skip::Segment),
                "kind {k}"
            );
        }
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
    fn stored_cells_are_bounded_by_the_budget() {
        // 1000 repeated zeros: 1000 stored cells fit a budget of 1000 cells, not one less
        let b = crate::encode::items_blob(&vec![Stored::Num(0.0); 1000]);
        assert!(b.len() < 16, "a repeat: {b:02x?}");
        let cell = size_of::<Stored>();
        let (cells, used) = decode_stored(&b, 1000, 1000 * cell, Layout::Items).unwrap();
        assert_eq!((cells.len(), used), (1000, b.len()));
        assert_eq!(
            decode_stored(&b, 1000, 1000 * cell - 1, Layout::Items),
            Err(Skip::MemoryLimit)
        );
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

    /// A header with the data type at 0x16 and the value size at 0x3D.
    fn header(dtype: u16, size: u8) -> Vec<u8> {
        let mut h = vec![0u8; 0x40];
        h[0x16..0x18].copy_from_slice(&dtype.to_le_bytes());
        h[0x3D] = size;
        h
    }

    #[test]
    fn the_header_names_the_layout() {
        let l = |d, s| Layout::of_header(&header(d, s));
        assert_eq!(l(0x6121, 0x0A), Ok(Layout::Items));
        assert_eq!(l(0x6001, 8), Ok(Layout::Numbers));
        assert_eq!(l(0x0401, 8), Ok(Layout::Numbers));
        assert_eq!(l(0x0601, 16), Ok(Layout::Complex));
        assert_eq!(l(0x5021, 0x32), Ok(Layout::Texts));
        assert_eq!(l(0x60B1, 0x12), Err(Skip::Computed));
        assert_eq!(l(0x60A5, 8), Err(Skip::Computed));
        assert_eq!(
            l(0x6801, 4),
            Err(Skip::Layout {
                dtype: 0x6801,
                size: 4
            })
        );
        assert_eq!(Layout::of_header(&[0; 0x20]), Err(Skip::Truncated));
    }

    #[test]
    fn numbers_without_items_and_without_end_marker() {
        // 50 rows: 5 FPC values, then 45 times the missing value (`10715905__Fig2b` Book1_B.Y2)
        let vals = [1.5, 2.5, -3.0, 4.0, 0.125];
        let mut b = head(50);
        b.extend(varint_bytes(9));
        b.push(12);
        b.extend(fpc::encode(&vals, 12));
        b.extend(varint_bytes(90));
        b.push(CODE_MISSING);
        let (d, used) = decode_as(&b, 50, MAX_FILE_BYTES, None, Layout::Numbers).unwrap();
        assert_eq!(used, b.len());
        let ColumnData::Numeric(v) = d else { panic!() };
        assert_eq!(&v[..5], &vals);
        assert!(v[5..].iter().all(|&x| x == MISSING) && v.len() == 50);
        assert_eq!(blob_len(&b, 50, Layout::Numbers), Ok(b.len()));
        // the same bytes read as items are refused
        assert!(decode(&b, 50, MAX_FILE_BYTES).is_err());
        // a run past the rows is refused
        assert_eq!(
            decode_as(&b, 49, MAX_FILE_BYTES, None, Layout::Numbers),
            Err(Skip::RowsMismatch {
                header: 49,
                blob: 50
            })
        );
        // the rows bound the memory before anything is read
        let big = head(MAX_ROWS);
        assert_eq!(
            decode_as(&big, MAX_ROWS as u32, 1024, None, Layout::Numbers),
            Err(Skip::MemoryLimit)
        );
    }

    #[test]
    fn texts_one_per_row_in_utf8() {
        // `24147135__OB_data_for_Li_and_Mg_salts` Book1_B: "500 °C", "525 °C", then empty
        let mut b = head(4);
        for t in ["500 \u{b0}C", "525 \u{b0}C", "", ""] {
            b.extend(varint_bytes(t.len() as u64));
            b.extend(t.as_bytes());
        }
        let (d, used) = decode_as(&b, 4, MAX_FILE_BYTES, None, Layout::Texts).unwrap();
        assert_eq!(used, b.len());
        assert_eq!(
            d,
            ColumnData::Text(vec![
                "500 \u{b0}C".into(),
                "525 \u{b0}C".into(),
                "".into(),
                "".into()
            ])
        );
        // a text that is not UTF-8
        let b = [0x05, 0x01, 0x01, 0xE4];
        assert_eq!(
            decode_as(&b, 1, MAX_FILE_BYTES, None, Layout::Texts),
            Err(Skip::TextEncoding)
        );
        // many rows announced, few bytes: refused when the bytes end, after at most one cell
        // per byte was kept
        let mut b = head(MAX_ROWS);
        b.extend([0; 16]);
        assert_eq!(
            decode_as(&b, MAX_ROWS as u32, MAX_FILE_BYTES, None, Layout::Texts),
            Err(Skip::Truncated)
        );
    }

    #[test]
    fn complex_cells_are_read_for_their_length_and_refused() {
        // `17853876__Figure_6_Keratinization` CS_1: 4 cells of two doubles, then a repeat of
        // two value codes (missing, zero)
        let mut b = head(10);
        b.extend(varint_bytes(7));
        b.push(12);
        b.extend(fpc::encode(&[0.0, 4.0, 0.0, 3.0, 0.0, 6.0, 0.0, 6.0], 12));
        b.extend(varint_bytes(12));
        b.extend([CODE_MISSING, CODE_ZERO]);
        assert_eq!(
            decode_as(&b, 10, MAX_FILE_BYTES, None, Layout::Complex),
            Err(Skip::Complex)
        );
        assert_eq!(blob_len(&b, 10, Layout::Complex), Err(Skip::Complex));
    }

    #[test]
    fn codec_04_length_without_the_string_set() {
        // index 1, then a numeric segment: the walk needs the length before the set
        let mut b = vec![0x04, 0x02, 0x01, 0x00, 0x05];
        b.extend([0, 0, CODE_ZERO, 0xCE, 0xFA]);
        assert_eq!(blob_len(&b, 2, Layout::Items), Ok(b.len()));
        assert_eq!(decode(&b, 2, MAX_FILE_BYTES), Err(Skip::Codec(4)));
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
