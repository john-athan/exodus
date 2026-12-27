//! Virtual matrices (`.opju`): worksheet cells a heatmap plots as a matrix.
//!
//! A heatmap (curve type 105) names a dataset `VM1`, `VM2`, ... that holds no values. Its blob
//! is a `_virtual_series` node: `1d "_virtual_series" 05 01 <u16 n> <u32 size> <n - 4 bytes of
//! LZ4>`, which expand to `50 11 11 11 <u16 version> <u16 1> <u32 1, or 0 for the axis parts
//! VM1__0 and VM1__1> <u32> <u32 id>` and three titles. The cells are listed under that id in
//! the record that follows the table of thumbnails after the project tree. It is token coded,
//! and holds every range the project keeps:
//!
//! ```text
//! 27 11 11 11  00 00 01 00  <u32 id> <u32 n> <n bytes: a u32 sheet id for each part> 24 bytes
//! 33 11 11 11  05 00 01 00  <u32> <u8> <u32 parts>, then each part:
//! 34 11 11 11  <u16 version> <u16 1> <i32 row> <i32 column> <i32 last row> <i32 last column>
//!              <u32 n> <n bytes: "X", "Y" or "Z" with its NUL> and 17 to 33 more bytes
//! ```
//!
//! A sheet's id is the u32 at 0x101 of its layer header. Rows and columns count from 0; a
//! negative row is a label row, -2 the comments and -4 the long names. Proof:
//! `21819240__Raman_data.opju` Graph5 plots VM2, id 0xB0C, of sheet 0xA87 (`280°C_Red1`): X
//! column 0, Z the columns 1 to 70 of rows 0 to 400 (its dataset header counts 28 070 = 70 x
//! 401 cells), Y row -2, where the comments 0, 2, 4, ... are the minutes of the thumbnail's
//! axis. `20405232__original data.opju` VM5 has Y row -4 and the y title "长名称" (long name);
//! Graph24 shows the sheet's long names there ("Dust", "Dew"), and the sheet has no comments.

use crate::blob::varint;
use crate::opju_tree;
use std::collections::HashMap;

const NODE: &[u8] = b"\x1d_virtual_series\x05\x01";
const SERIES: [u8; 4] = [0x50, 0x11, 0x11, 0x11];
const RANGE: [u8; 8] = [0x27, 0x11, 0x11, 0x11, 0, 0, 1, 0];
const PARTS: [u8; 8] = [0x33, 0x11, 0x11, 0x11, 5, 0, 1, 0];
const PART: [u8; 4] = [0x34, 0x11, 0x11, 0x11];
/// The expanded node holds an id and three titles.
const MAX_NODE: usize = 1 << 16;
/// How far after a part's name the next part starts (17, 25 and 33 bytes seen).
const PART_GAP: usize = 64;

/// Rows and columns of a part, first to last, counted from 0; a negative row is a label row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Cells {
    pub row: i32,
    pub column: i32,
    pub last_row: i32,
    pub last_column: i32,
}

/// The cells of one virtual matrix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Range {
    pub sheet: u32,
    pub x: Option<Cells>,
    pub y: Option<Cells>,
    pub z: Cells,
}

/// A virtual matrix: its cells, where they were found, and the titles of x, y and z.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Matrix {
    pub cells: Option<Range>,
    pub titles: [String; 3],
}

/// What a dataset blob says when it is part of a virtual matrix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Series {
    /// The matrix, with the id of its cells and its titles.
    Matrix(u32, [String; 3]),
    /// One of its axes.
    Axis,
}

fn u32_at(b: &[u8], p: usize) -> Option<u32> {
    let s = b.get(p..p.checked_add(4)?)?;
    Some(u32::from_le_bytes(s.try_into().ok()?))
}

fn find(b: &[u8], needle: &[u8]) -> Option<usize> {
    b.windows(needle.len()).position(|w| w == needle)
}

/// Reads a dataset's blob; `None` when it is no virtual series.
pub(crate) fn series(blob: &[u8]) -> Option<Series> {
    let b = &blob[find(blob, NODE)? + NODE.len()..];
    let n = usize::from(u16::from_le_bytes([*b.first()?, *b.get(1)?]));
    let size = u32_at(b, 2)? as usize;
    let packed = b.get(6..n.checked_add(2)?)?;
    if size > MAX_NODE {
        return None;
    }
    let s = opju_tree::lz4(packed, size, 0).ok()?;
    if !s.starts_with(&SERIES) {
        return None;
    }
    match u32_at(&s, 8)? {
        1 => {
            // `<u32 length> <text with its NUL>` three times, after a u32.
            let mut p = 24;
            let mut title = || {
                let n = u32_at(&s, p)? as usize;
                let t = s.get(p + 4..(p + 4).checked_add(n)?)?;
                p += 4 + n;
                let t = t.strip_suffix(&[0]).unwrap_or(t);
                Some(String::from_utf8_lossy(t).into_owned())
            };
            let titles = std::array::from_fn(|_| title().unwrap_or_default());
            Some(Series::Matrix(u32_at(&s, 16)?, titles))
        }
        _ => Some(Series::Axis),
    }
}

/// The cells of the virtual matrices `ids`, from the bytes after the project tree.
pub(crate) fn ranges(after_tree: &[u8], ids: &[u32]) -> HashMap<u32, Range> {
    expand(after_tree)
        .map(|b| {
            b.windows(RANGE.len())
                .enumerate()
                .filter(|(_, w)| *w == RANGE)
                .filter_map(|(p, _)| range(&b[p..]))
                .filter(|(id, _)| ids.contains(id))
                .collect()
        })
        .unwrap_or_default()
}

/// The record after the thumbnail table (`00 00`, u64 count, u64 bytes, 16 bytes a window).
fn expand(b: &[u8]) -> Option<Vec<u8>> {
    let count = usize::try_from(u64::from_le_bytes(b.get(2..10)?.try_into().ok()?)).ok()?;
    let at = count.checked_mul(16)?.checked_add(18)?;
    let (n, p) = varint(b, at)?;
    let end = p.checked_add(usize::try_from(n).ok()?)?;
    opju_tree::tokens(b.get(p..end)?, 0).ok()
}

/// The range that starts at `b`, when it has a `Z` part.
fn range(b: &[u8]) -> Option<(u32, Range)> {
    let (id, n) = (u32_at(b, 8)?, u32_at(b, 12)? as usize);
    let sheet = u32_at(b, 16)?;
    // Every part lies in one sheet.
    let sheets = b.get(16..n.checked_add(16)?)?;
    if n == 0 || !sheets.chunks(4).all(|s| s == sheet.to_le_bytes()) {
        return None;
    }
    let p = b.get(n + 40..)?;
    if !p.starts_with(&PARTS) {
        return None;
    }
    let (mut x, mut y, mut z) = (None, None, None);
    let mut p = p.get(17..)?;
    for left in (0..n / 4).rev() {
        if !p.starts_with(&PART) {
            return None;
        }
        let i = |k: usize| u32_at(p, 8 + 4 * k).map(|v| i32::from_le_bytes(v.to_le_bytes()));
        let cells = Cells {
            row: i(0)?,
            column: i(1)?,
            last_row: i(2)?,
            last_column: i(3)?,
        };
        let len = u32_at(p, 24)? as usize;
        let rest = p.get(28..)?;
        match rest.get(..len)? {
            b"X\0" => x = Some(cells),
            b"Y\0" => y = Some(cells),
            b"Z\0" => z = Some(cells),
            _ => return None,
        }
        if left > 0 {
            let rest = &rest[len..];
            p = &rest[find(&rest[..rest.len().min(PART_GAP)], &PART)?..];
        }
    }
    Some((id, Range { sheet, x, y, z: z? }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A range record of parts `(name, [row, column, last row, last column])` in sheet 9.
    fn record(id: u32, parts: &[(&[u8; 2], [i32; 4])]) -> Vec<u8> {
        let mut b = RANGE.to_vec();
        b.extend(id.to_le_bytes());
        b.extend((parts.len() as u32 * 4).to_le_bytes());
        parts.iter().for_each(|_| b.extend(9u32.to_le_bytes()));
        b.extend([0; 24]);
        b.extend(PARTS);
        b.extend([1, 0, 0, 0, 0]);
        b.extend((parts.len() as u32).to_le_bytes());
        for (name, cells) in parts {
            b.extend(PART);
            b.extend([2, 0, 1, 0]);
            cells.iter().for_each(|v| b.extend(v.to_le_bytes()));
            b.extend(2u32.to_le_bytes());
            b.extend(*name);
            b.extend([0; 17]);
        }
        b
    }

    /// The bytes after the tree: a table of two windows, then `record` as literal tokens.
    fn after_tree(record: &[u8]) -> Vec<u8> {
        let mut t = Vec::new();
        for c in record.chunks(100) {
            t.push(c.len() as u8);
            t.extend(c);
        }
        let mut b = vec![0, 0];
        b.extend(2u64.to_le_bytes());
        b.extend(32u64.to_le_bytes());
        b.extend([7; 32]);
        b.extend([t.len() as u8 | 0x80, (t.len() >> 7) as u8]);
        b.extend(t);
        b.push(b'\n');
        b
    }

    #[test]
    fn the_cells_of_an_id_are_found() {
        let parts = [
            (b"X\0", [0, 0, 400, 0]),
            (b"Y\0", [-2, 1, -2, 70]),
            (b"Z\0", [0, 1, 400, 70]),
        ];
        let b = after_tree(&record(0xB0C, &parts));
        let r = ranges(&b, &[0xB0C])[&0xB0C];
        assert_eq!(r.sheet, 9);
        assert_eq!((r.x.unwrap().last_row, r.y.unwrap().row), (400, -2));
        assert_eq!((r.z.column, r.z.last_column), (1, 70));
        assert!(ranges(&b, &[1]).is_empty());
        // Cut anywhere, it gives nothing and does not panic.
        for n in 0..b.len() - 20 {
            assert!(ranges(&b[..n], &[0xB0C]).is_empty(), "{n}");
        }
    }

    #[test]
    fn a_range_without_values_is_left_out() {
        let b = after_tree(&record(5, &[(b"X\0", [0, 0, 4, 0])]));
        assert!(ranges(&b, &[5]).is_empty());
    }

    #[test]
    fn a_node_that_claims_too_much_is_refused() {
        let mut b = NODE.to_vec();
        b.extend([8, 0]);
        b.extend(u32::MAX.to_le_bytes());
        b.extend([0; 4]);
        assert_eq!(series(&b), None);
        assert_eq!(series(b"\x05\x01x/2"), None);
    }
}
