//! Legacy Excel workbooks (`.xls`: BIFF8, or BIFF5 of Excel 5 and 95, in a compound file). The
//! result is the one `xlsx.rs` gives: visible worksheets, shared and cell strings, numbers,
//! booleans, dates (by the number format of the cell's XF record) and the last calculated value
//! of a formula, which is counted so the person is told. Charts, macro sheets, hidden sheets,
//! styles other than the number format and encrypted files are not read. BIFF5 text is taken as
//! Latin-1 whatever its code page says.

use crate::cfb::Cfb;
use crate::value::day_number;
use crate::xlsx::{XBook, XCell, XSheet, date_format};
use std::collections::HashMap;

const MAX_STRINGS: usize = 8_000_000;
const MAX_STRING_BYTES: usize = 256 << 20;
const MAX_XFS: usize = 65_536;
const MAX_SHEETS: usize = 256;
const MAX_COLS: usize = crate::text::MAX_COLS;

const BOF: u16 = 0x0809;
const EOF: u16 = 0x000A;
const CONTINUE: u16 = 0x003C;

/// The records of a BIFF stream.
struct Recs<'a> {
    d: &'a [u8],
    pos: usize,
}

impl<'a> Recs<'a> {
    fn next(&mut self) -> Option<(u16, &'a [u8])> {
        let h = self.d.get(self.pos..self.pos + 4)?;
        let (id, n) = (
            u16::from_le_bytes([h[0], h[1]]),
            usize::from(u16::from_le_bytes([h[2], h[3]])),
        );
        let body = self.d.get(self.pos + 4..self.pos + 4 + n)?;
        self.pos += 4 + n;
        Some((id, body))
    }

    /// The CONTINUE records that follow the record just read.
    fn continues(&mut self) -> Vec<&'a [u8]> {
        let mut v = Vec::new();
        while let Some(h) = self.d.get(self.pos..self.pos + 2) {
            if u16::from_le_bytes([h[0], h[1]]) != CONTINUE {
                break;
            }
            match self.next() {
                Some((_, b)) => v.push(b),
                None => break,
            }
        }
        v
    }
}

/// A record and its CONTINUE records read as one run of bytes. A string that runs over a
/// boundary starts the next piece with a flag byte for its characters; nothing else does.
struct Segs<'a> {
    segs: Vec<&'a [u8]>,
    i: usize,
    p: usize,
}

impl<'a> Segs<'a> {
    fn new(first: &'a [u8], rest: Vec<&'a [u8]>) -> Self {
        let mut segs = vec![first];
        segs.extend(rest);
        Segs { segs, i: 0, p: 0 }
    }

    fn avail(&self) -> usize {
        self.segs.get(self.i).map_or(0, |s| s.len() - self.p)
    }

    fn advance(&mut self) -> bool {
        self.i += 1;
        self.p = 0;
        self.i < self.segs.len()
    }

    fn u8(&mut self) -> Option<u8> {
        while self.avail() == 0 {
            if !self.advance() {
                return None;
            }
        }
        let b = self.segs[self.i][self.p];
        self.p += 1;
        Some(b)
    }

    fn u16(&mut self) -> Option<u16> {
        Some(u16::from(self.u8()?) | u16::from(self.u8()?) << 8)
    }

    fn u32(&mut self) -> Option<u32> {
        Some(u32::from(self.u16()?) | u32::from(self.u16()?) << 16)
    }

    fn skip(&mut self, mut n: usize) -> bool {
        loop {
            let a = self.avail();
            if n <= a {
                self.p += n;
                return true;
            }
            n -= a;
            if !self.advance() {
                return false;
            }
        }
    }

    /// `cch` characters, compressed (one byte each) or wide as `wide` says at first and as the
    /// flag byte of each following piece says after.
    fn chars(&mut self, cch: usize, mut wide: bool) -> Option<String> {
        let mut units: Vec<u16> = Vec::new();
        let mut rem = cch;
        while rem > 0 {
            let per = if wide { 2 } else { 1 };
            if self.avail() < per {
                // The piece is used up (or a wide character is cut in two): go on in the next,
                // which starts with the flag byte.
                if !self.advance() {
                    return None;
                }
                wide = self.u8()? & 1 == 1;
                continue;
            }
            let n = (self.avail() / per).min(rem);
            let s = &self.segs[self.i][self.p..self.p + n * per];
            if wide {
                units.extend(s.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)));
            } else {
                units.extend(s.iter().map(|&b| u16::from(b)));
            }
            self.p += n * per;
            rem -= n;
        }
        Some(String::from_utf16_lossy(&units))
    }

    /// A BIFF8 string with a 16 bit length (or the 8 bit one of a sheet name, `short`), and the
    /// rich text and phonetic data after it, skipped.
    fn xl_string(&mut self, short: bool) -> Option<String> {
        let cch = if short {
            usize::from(self.u8()?)
        } else {
            usize::from(self.u16()?)
        };
        let flags = self.u8()?;
        let runs = if flags & 8 != 0 {
            usize::from(self.u16()?)
        } else {
            0
        };
        let ext = if flags & 4 != 0 {
            self.u32()? as usize
        } else {
            0
        };
        let s = self.chars(cch, flags & 1 == 1)?;
        // A cut at the very end of the data still gives the string.
        let _ = self.skip(runs * 4 + ext);
        Some(s)
    }

    /// A BIFF5 string: bytes taken as Latin-1.
    fn byte_string(&mut self, short: bool) -> Option<String> {
        let cch = if short {
            usize::from(self.u8()?)
        } else {
            usize::from(self.u16()?)
        };
        self.chars(cch, false)
    }
}

fn u16_at(b: &[u8], at: usize) -> Option<usize> {
    Some(usize::from(u16::from_le_bytes(
        b.get(at..at + 2)?.try_into().ok()?,
    )))
}

fn rk(v: u32) -> f64 {
    let x = if v & 2 != 0 {
        f64::from((v as i32) >> 2)
    } else {
        f64::from_bits(u64::from(v & 0xFFFF_FFFC) << 32)
    };
    if v & 1 != 0 { x / 100.0 } else { x }
}

fn sst(r: &mut Recs<'_>, first: &[u8]) -> Result<Vec<String>, String> {
    let mut s = Segs::new(first, r.continues());
    let _total = s.u32();
    let unique = s.u32().unwrap_or(0) as usize;
    if unique > MAX_STRINGS {
        return Err(format!(
            "the workbook has more than {MAX_STRINGS} shared strings"
        ));
    }
    let (mut out, mut bytes) = (Vec::new(), 0usize);
    while out.len() < unique {
        let Some(t) = s.xl_string(false) else { break };
        bytes += t.len();
        if bytes > MAX_STRING_BYTES {
            return Err(format!(
                "the shared strings hold more than {} MiB of text",
                MAX_STRING_BYTES >> 20
            ));
        }
        out.push(t);
    }
    Ok(out)
}

struct Sheet {
    cols: Vec<Vec<XCell>>,
    max_row: usize,
    /// The most cells (columns times rows) the sheet may take.
    budget: usize,
    truncated: bool,
    sparse: bool,
    too_wide: bool,
}

impl Sheet {
    fn put(&mut self, row: usize, col: usize, v: XCell, max_rows: usize) {
        if v == XCell::Empty || v == XCell::Text(String::new()) {
            return;
        }
        if col >= MAX_COLS {
            self.too_wide = true;
            return;
        }
        if row >= max_rows {
            self.truncated = true;
            return;
        }
        // Every column is as long as the last row, so a few cells far apart in a small file
        // would cost columns times rows: the file's size sets how many that may be.
        if (self.cols.len().max(col + 1)).saturating_mul(self.max_row.max(row + 1)) > self.budget {
            self.sparse = true;
            return;
        }
        if self.cols.len() <= col {
            self.cols.resize_with(col + 1, Vec::new);
        }
        if self.cols[col].len() <= row {
            self.cols[col].resize(row + 1, XCell::Empty);
        }
        self.cols[col][row] = v;
        self.max_row = self.max_row.max(row + 1);
    }
}

struct Ctx<'a> {
    strings: &'a [String],
    dated: &'a [bool],
    epoch: f64,
    max_rows: usize,
    biff8: bool,
}

impl Ctx<'_> {
    fn number(&self, x: f64, ixfe: usize) -> XCell {
        if !x.is_finite() {
            XCell::Empty
        } else if self.dated.get(ixfe).copied().unwrap_or(false) {
            XCell::Date(self.epoch + x)
        } else {
            XCell::Num(x)
        }
    }
}

/// One worksheet substream, from its BOF to its EOF.
fn sheet(wb: &[u8], at: usize, name: &str, cx: &Ctx<'_>) -> Result<XSheet, String> {
    let mut r = Recs { d: wb, pos: at };
    match r.next() {
        Some((BOF, b)) if u16_at(b, 2) == Some(0x0010) => {}
        _ => {
            return Err(format!(
                "sheet {name}: its data is not where the workbook says"
            ));
        }
    }
    let mut sh = Sheet {
        cols: Vec::new(),
        max_row: 0,
        budget: (1 << 20) + 16 * wb.len().min(crate::MAX_CELLS),
        truncated: false,
        sparse: false,
        too_wide: false,
    };
    sh.budget = sh.budget.min(crate::MAX_CELLS);
    let (mut formulas, mut errors, mut merged) = (0usize, 0usize, 0usize);
    let mut depth = 1usize;
    let mut pending: Option<(usize, usize)> = None;
    while let Some((id, d)) = r.next() {
        let at2 = |i| u16_at(d, i).unwrap_or(0);
        match id {
            BOF => depth += 1,
            EOF => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ if depth > 1 => {}
            0x00FD if d.len() >= 10 => {
                pending = None;
                let i = u32::from_le_bytes([d[6], d[7], d[8], d[9]]) as usize;
                if let Some(s) = cx.strings.get(i) {
                    sh.put(at2(0), at2(2), XCell::Text(s.clone()), cx.max_rows);
                }
            }
            0x0204 | 0x00D6 if d.len() >= 8 => {
                pending = None;
                let mut s = Segs::new(&d[6..], r.continues());
                let t = if cx.biff8 {
                    s.xl_string(false)
                } else {
                    s.byte_string(false)
                };
                if let Some(t) = t {
                    sh.put(at2(0), at2(2), XCell::Text(t), cx.max_rows);
                }
            }
            0x0203 if d.len() >= 14 => {
                pending = None;
                let x = f64::from_le_bytes(d[6..14].try_into().unwrap_or([0; 8]));
                sh.put(at2(0), at2(2), cx.number(x, at2(4)), cx.max_rows);
            }
            0x027E if d.len() >= 10 => {
                pending = None;
                let v = u32::from_le_bytes([d[6], d[7], d[8], d[9]]);
                sh.put(at2(0), at2(2), cx.number(rk(v), at2(4)), cx.max_rows);
            }
            0x00BD if d.len() >= 6 => {
                pending = None;
                for (k, e) in d[4..d.len() - 2].as_chunks::<6>().0.iter().enumerate() {
                    let v = u32::from_le_bytes([e[2], e[3], e[4], e[5]]);
                    let ixfe = usize::from(u16::from_le_bytes([e[0], e[1]]));
                    sh.put(at2(0), at2(2) + k, cx.number(rk(v), ixfe), cx.max_rows);
                }
            }
            0x0205 if d.len() >= 8 => {
                pending = None;
                if d[7] != 0 {
                    errors += 1;
                } else {
                    let t = if d[6] != 0 { "TRUE" } else { "FALSE" };
                    sh.put(at2(0), at2(2), XCell::Text(t.into()), cx.max_rows);
                }
            }
            0x0006 if d.len() >= 20 => {
                pending = None;
                formulas += 1;
                let (row, col) = (at2(0), at2(2));
                let res = &d[6..14];
                if res[6] == 0xFF && res[7] == 0xFF {
                    match res[0] {
                        0 => pending = Some((row, col)),
                        1 => {
                            let t = if res[2] != 0 { "TRUE" } else { "FALSE" };
                            sh.put(row, col, XCell::Text(t.into()), cx.max_rows);
                        }
                        2 => errors += 1,
                        _ => {}
                    }
                } else {
                    let x = f64::from_le_bytes(res.try_into().unwrap_or([0; 8]));
                    sh.put(row, col, cx.number(x, at2(4)), cx.max_rows);
                }
            }
            0x0207 => {
                if let Some((row, col)) = pending.take() {
                    let mut s = Segs::new(d, r.continues());
                    let t = if cx.biff8 {
                        s.xl_string(false)
                    } else {
                        s.byte_string(false)
                    };
                    if let Some(t) = t {
                        sh.put(row, col, XCell::Text(t), cx.max_rows);
                    }
                }
            }
            0x00E5 => merged += at2(0),
            _ => {}
        }
    }
    let mut notes = Vec::new();
    if formulas > 0 {
        notes.push(format!(
            "{name}: {formulas} cells hold formulas; their last calculated values were imported, not the formulas"
        ));
    }
    if errors > 0 {
        notes.push(format!(
            "{name}: {errors} cells show an Excel error and were left empty"
        ));
    }
    if merged > 0 {
        notes.push(format!(
            "{name}: {merged} merged ranges; only the top left cell of each holds a value"
        ));
    }
    if sh.too_wide {
        notes.push(format!("{name}: columns past {MAX_COLS} were not read"));
    }
    if sh.sparse {
        notes.push(format!(
            "{name}: cells far from the others were not read: the sheet would need more memory than its file is worth"
        ));
    }
    if sh.truncated {
        notes.push(format!("{name}: read only the first {} rows", sh.max_row));
    }
    let rows = sh.max_row;
    for c in &mut sh.cols {
        c.resize(rows, XCell::Empty);
    }
    Ok(XSheet {
        name: name.to_string(),
        cols: sh.cols,
        rows,
        truncated: sh.truncated || sh.sparse,
        notes,
    })
}

struct BoundSheet {
    pos: usize,
    state: u8,
    kind: u8,
    name: String,
}

/// Reads the workbook in `bytes`, each sheet to at most `max_rows` rows.
pub fn read(bytes: &[u8], max_rows: usize) -> Result<XBook, String> {
    let cfb = Cfb::open(bytes)?;
    let wb = match cfb.stream("Workbook")? {
        Some(w) => w,
        None => match cfb.stream("Book")? {
            Some(w) => w,
            None if cfb.find("EncryptedPackage").is_some() => {
                return Err(
                    "this is a password-protected Excel file: remove the password in Excel and save it as .xlsx"
                        .into(),
                );
            }
            None => {
                return Err(
                    "this compound file has no Workbook stream: it is not an Excel workbook".into(),
                );
            }
        },
    };
    let mut r = Recs { d: &wb, pos: 0 };
    let version = match r.next() {
        Some((BOF, b)) => u16_at(b, 0).unwrap_or(0),
        _ => return Err("the Workbook stream does not start with a BIFF record".into()),
    };
    let biff8 = match version {
        0x0600 => true,
        0x0500 => false,
        v => {
            return Err(format!(
                "this Excel file is BIFF version {v:#06x}, older than Excel 5: open it in Excel and save it as .xlsx"
            ));
        }
    };
    let (mut strings, mut xfs, mut sheets_in) = (Vec::new(), Vec::new(), Vec::new());
    let mut codes: HashMap<u16, String> = HashMap::new();
    let mut epoch1904 = false;
    let mut depth = 1usize;
    while let Some((id, d)) = r.next() {
        match id {
            BOF => depth += 1,
            EOF => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ if depth > 1 => {}
            0x002F => {
                return Err(
                    "this Excel file is encrypted or password-protected: remove the password in Excel and save it as .xlsx"
                        .into(),
                );
            }
            0x0022 => epoch1904 = u16_at(d, 0) == Some(1),
            0x00FC if biff8 => strings = sst(&mut r, d)?,
            0x041E if d.len() >= 3 && codes.len() < 10_000 => {
                let mut s = Segs::new(&d[2..], r.continues());
                let t = if biff8 {
                    s.xl_string(false)
                } else {
                    s.byte_string(true)
                };
                if let Some(t) = t {
                    codes.insert(u16::from_le_bytes([d[0], d[1]]), t);
                }
            }
            0x00E0 if d.len() >= 4 => {
                if xfs.len() >= MAX_XFS {
                    return Err(format!("the workbook has more than {MAX_XFS} cell styles"));
                }
                xfs.push(u16::from_le_bytes([d[2], d[3]]));
            }
            0x0085 if d.len() >= 8 => {
                if sheets_in.len() >= MAX_SHEETS {
                    return Err(format!("the workbook has more than {MAX_SHEETS} sheets"));
                }
                let mut s = Segs::new(&d[6..], Vec::new());
                let name = if biff8 {
                    s.xl_string(true)
                } else {
                    s.byte_string(true)
                };
                sheets_in.push(BoundSheet {
                    pos: u32::from_le_bytes([d[0], d[1], d[2], d[3]]) as usize,
                    state: d[4],
                    kind: d[5],
                    name: name.unwrap_or_default(),
                });
            }
            _ => {}
        }
    }
    // A date is what the number format of the cell's XF says, as in `xlsx.rs`.
    let dated: Vec<bool> = xfs
        .iter()
        .map(|&id| date_format(u32::from(id), codes.get(&id).map(String::as_str)))
        .collect();
    // Excel's day 0 is 1899-12-30 (the 1900 system counts a leap day that never was).
    let epoch = if epoch1904 {
        day_number(1904, 1, 1, 0.0)
    } else {
        day_number(1899, 12, 30, 0.0)
    }
    .unwrap_or(0.0);
    let cx = Ctx {
        strings: &strings,
        dated: &dated,
        epoch,
        max_rows,
        biff8,
    };
    let (mut sheets, mut hidden, mut other) = (Vec::new(), 0usize, 0usize);
    for b in &sheets_in {
        if b.kind != 0 {
            other += 1;
        } else if b.state != 0 {
            hidden += 1;
        } else {
            sheets.push(sheet(&wb, b.pos, &b.name, &cx)?);
        }
    }
    let mut notes = Vec::new();
    if hidden > 0 {
        notes.push(format!("{hidden} hidden sheets were not imported"));
    }
    if other > 0 {
        notes.push(format!("{other} chart or macro sheets were not imported"));
    }
    if sheets.is_empty() {
        return Err("the workbook has no visible worksheets".into());
    }
    Ok(XBook { sheets, notes })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_string_split_across_continue_changes_its_character_width() {
        // "ab" compressed, then "\u{20ac}c" wide in the next piece, whose first byte is the flag.
        let first = [4u8, 0, 0, b'a', b'b'];
        let second = [1u8, 0xAC, 0x20, b'c', 0];
        let mut s = Segs::new(&first, vec![&second]);
        assert_eq!(s.xl_string(false).as_deref(), Some("ab\u{20ac}c"));
        // The next string starts in a piece of its own, with no flag byte.
        let a = [1u8, 0, 0, b'x'];
        let b = [1u8, 0, 0, b'y'];
        let mut s = Segs::new(&a, vec![&b]);
        assert_eq!(s.xl_string(false).as_deref(), Some("x"));
        assert_eq!(s.xl_string(false).as_deref(), Some("y"));
        // A string longer than its data is not made up.
        let cut = [9u8, 0, 0, b'a'];
        assert_eq!(Segs::new(&cut, Vec::new()).xl_string(false), None);
    }

    #[test]
    fn rich_text_runs_and_phonetic_data_are_skipped() {
        // cch 2, flags rich (8) and ext (4), 1 run, 3 bytes of ext data, then a second string.
        let d = [
            2u8, 0, 12, 1, 0, 3, 0, 0, 0, b'h', b'i', 0, 0, 0, 0, 9, 9, 9, 1, 0, 0, b'z',
        ];
        let mut s = Segs::new(&d, Vec::new());
        assert_eq!(s.xl_string(false).as_deref(), Some("hi"));
        assert_eq!(s.xl_string(false).as_deref(), Some("z"));
    }

    #[test]
    fn rk_numbers() {
        assert_eq!(rk((5 << 2) | 2), 5.0);
        assert_eq!(rk((125 << 2) | 3), 1.25);
        assert_eq!(rk(0u32.wrapping_sub(4) | 2), -1.0);
        // The high 30 bits of an IEEE double: 1.5 is 0x3FF8_0000_0000_0000.
        assert_eq!(rk(0x3FF8_0000), 1.5);
    }

    #[test]
    fn not_a_workbook_is_refused_with_a_reason() {
        assert!(read(b"nothing", 10).unwrap_err().contains("compound file"));
    }
}
