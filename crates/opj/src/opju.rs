//! Reading `.opju` files: the layout, the column records inside the preview block, and their
//! values. See `docs/format/opju.md` for what is known and where each claim was seen.
//!
//! The file is kept as three byte ranges (head, block, rest) and written back unchanged, so
//! whatever this module does not understand is preserved. Columns are found by validating
//! record candidates, not by walking a fully understood stream: a candidate must have a token
//! span that ends in a zero-run token, a trailer that names its blob, and a blob that ends in
//! `ce fa`. Bytes between records are left alone and reported when they are not the plain four
//! zero bytes.

use crate::blob::{self, Skip};
use crate::codepage::CodePage;
use crate::decode::{DS_NAME_OFF, Warning, ds_info, parse_version_line};
use crate::error::{Error, ErrorKind, Result};
use crate::framing::{Framing, OpjFraming, TRAILER_LEN, read_record};
use crate::opju_tree::{self, Tree};
use crate::records::{DatasetRec, Record};
use ordinate_model::{ColumnData, FileVersion};

const PREVIEW_TAG: &[u8; 8] = b"PrvwOPJU";
/// The smallest header that holds everything this module reads (name field ends at 0x71).
const MIN_HEADER: usize = DS_NAME_OFF + 25;
const ROWS_OFF: usize = 0x19;

/// One column record of the preview block.
#[derive(Clone, Debug)]
pub struct OpjuColumn {
    /// File offset of the record (`80 <LL>`).
    pub offset: usize,
    /// File offset of the value blob.
    pub blob_offset: usize,
    /// Length of the blob (to and including `ce fa`).
    pub blob_len: usize,
    /// The expanded column header (the `.opj` column header layout, 147 bytes or a little more).
    pub header: Vec<u8>,
    /// The 24-byte trailer, when the record has one: `u64 24`, `u64` blob length, 8 bytes
    /// whose meaning is not known.
    pub trailer: Option<[u8; TRAILER_LEN]>,
    /// `Book1_A`: the name field of the header.
    pub name: String,
    /// Part of `name` before its last `_`; the whole name when there is none.
    pub book: String,
    /// Part of `name` after its last `_`.
    pub column: String,
    /// Value size byte of the header, 8 when stored as 0.
    pub value_size: usize,
    /// Row count in the header.
    pub rows: u32,
    /// The values, or why they were left out.
    pub data: std::result::Result<ColumnData, Skip>,
}

/// A parsed `.opju` file.
#[derive(Debug)]
pub struct Opju {
    version_line: Vec<u8>,
    version: FileVersion,
    preamble: Vec<u8>,
    /// File offset of the `PrvwOPJU` tag.
    tag_offset: usize,
    global: Vec<u8>,
    head: Vec<u8>,
    block: Vec<u8>,
    rest: Vec<u8>,
    columns: Vec<OpjuColumn>,
    warnings: Vec<Warning>,
    tree: Tree,
}

fn truncated(offset: usize, wanted: usize, available: usize) -> Error {
    Error::new(offset, ErrorKind::Truncated { wanted, available })
}

impl Opju {
    /// Parses `.opju` bytes. A file that does not have the layout is an error; a column that
    /// cannot be decoded is a [`Skip`] on that column and the rest carries on.
    pub fn parse(bytes: &[u8]) -> Result<Opju> {
        Opju::parse_with_budget(bytes, blob::MAX_FILE_BYTES)
    }

    /// [`Opju::parse`] with the memory the decoded values of the whole file may take: once it
    /// is spent, a column with a trailer is a [`Skip::MemoryLimit`] and one without (whose
    /// length only its decoding gives) stays among the undecoded bytes.
    fn parse_with_budget(bytes: &[u8], budget: usize) -> Result<Opju> {
        // Version line: `CPYUA 4.3551 171\n`, without the `#` the `.opj` line ends in.
        let nl = bytes
            .iter()
            .position(|&b| b == b'\n')
            .ok_or_else(|| truncated(0, 1, bytes.len()))?;
        let version_line = bytes[..=nl].to_vec();
        let mut line = version_line[..nl].to_vec();
        if !line.ends_with(b"#") {
            line.extend_from_slice(b" #");
        }
        line.push(b'\n');
        let version = parse_version_line(&line)?;
        if !version.unicode {
            return Err(Error::new(
                0,
                ErrorKind::BadVersionLine("an .opju starts with CPYUA".into()),
            ));
        }
        // `<u8 N> <N bytes> '\n'`
        let mut pos = nl + 1;
        let n = *bytes.get(pos).ok_or_else(|| truncated(pos, 1, 0))? as usize;
        let pre = bytes
            .get(pos + 1..pos + 1 + n)
            .ok_or_else(|| truncated(pos + 1, n, bytes.len().saturating_sub(pos + 1)))?;
        let preamble = pre.to_vec();
        pos += 1 + n;
        match bytes.get(pos) {
            Some(b'\n') => pos += 1,
            Some(&b) => return Err(Error::new(pos, ErrorKind::BadDelimiter { found: b })),
            None => return Err(truncated(pos, 1, 0)),
        }
        // `PrvwOPJU <u64 size>`
        let tag_offset = pos;
        let tag = bytes
            .get(pos..pos + 16)
            .ok_or_else(|| truncated(pos, 16, bytes.len().saturating_sub(pos)))?;
        if &tag[..8] != PREVIEW_TAG {
            return Err(Error::structure(
                pos,
                "no PrvwOPJU block after the preamble",
            ));
        }
        let size = u64::from_le_bytes(tag[8..16].try_into().expect("8 bytes"));
        let start = pos + 16;
        let avail = bytes.len() - start;
        if size > avail as u64 {
            return Err(Error::value(
                pos + 8,
                format!("preview block of {size} bytes, {avail} left in the file"),
            ));
        }
        let end = start + size as usize;
        let block = bytes[start..end].to_vec();
        let mut o = Opju {
            version_line,
            version,
            preamble,
            tag_offset,
            global: Vec::new(),
            head: bytes[..start].to_vec(),
            block,
            rest: bytes[end..].to_vec(),
            columns: Vec::new(),
            warnings: Vec::new(),
            tree: Tree::default(),
        };
        o.read_block(start, budget)?;
        Ok(o)
    }

    fn read_block(&mut self, block_offset: usize, mut budget: usize) -> Result<()> {
        // The block opens like an `.opj`: `<u32 size> '\n'`, the global header, `<u32 0> '\n'`.
        let f = OpjFraming;
        let (size, p) = f
            .read_size(&self.block, 0)
            .map_err(|e| shift(e, block_offset))?;
        let (global, p) = f
            .read_body(&self.block, p, size)
            .map_err(|e| shift(e, block_offset))?;
        let (zero, p) = f
            .read_size(&self.block, p)
            .map_err(|e| shift(e, block_offset))?;
        if zero != 0 {
            return Err(Error::structure(
                block_offset + p - 5,
                "the global header is not followed by the end mark",
            ));
        }
        self.global = global;
        let block = std::mem::take(&mut self.block);
        let mut cursor = p;
        let mut i = p;
        while i < block.len() {
            if block[i] == 0x80
                && let Some(rec) = candidate(&block, i, block_offset, budget)
            {
                if let Ok(d) = &rec.column.data {
                    budget -= blob::cost(d);
                }
                self.gap(&block, cursor, i, block_offset);
                let end = rec.end;
                self.columns.push(rec.column);
                i = end;
                cursor = end;
                continue;
            }
            i += 1;
        }
        if cursor < block.len() {
            self.gap(&block, cursor, block.len(), block_offset);
        }
        let offsets: Vec<usize> = self.columns.iter().map(|c| c.offset).collect();
        self.tree = opju_tree::walk(&block, block_offset, p, &offsets);
        self.block = block;
        Ok(())
    }

    fn gap(&mut self, block: &[u8], from: usize, to: usize, base: usize) {
        if to == from {
            return;
        }
        // Between two columns the plain case is four zero bytes (an empty mask block).
        let plain = to - from == 4 && block[from..to] == [0; 4];
        let first = self.columns.is_empty();
        if plain || first && to - from == 0 {
            return;
        }
        self.warnings.push(Warning {
            offset: base + from,
            subject: "record stream".into(),
            message: format!(
                "{} bytes between records are not decoded (kept as they are)",
                to - from
            ),
        });
    }

    /// The version line, including its `'\n'`.
    pub fn version_line(&self) -> &[u8] {
        &self.version_line
    }

    /// The parsed version line.
    pub fn version(&self) -> &FileVersion {
        &self.version
    }

    /// The preamble record between the version line and the preview block (it holds the
    /// project description as a NUL-terminated string).
    pub fn preamble(&self) -> &[u8] {
        &self.preamble
    }

    /// The 123 or 132 byte global header at the start of the block, the same layout as in
    /// `.opj`.
    pub fn global_header(&self) -> &[u8] {
        &self.global
    }

    /// File offset of the `PrvwOPJU` tag.
    pub fn block_tag_offset(&self) -> usize {
        self.tag_offset
    }

    /// File offset of the first byte of [`Opju::block`].
    pub fn block_offset(&self) -> usize {
        self.head.len()
    }

    /// The record stream inside the preview block, exactly as stored.
    pub fn block(&self) -> &[u8] {
        &self.block
    }

    /// Everything after the preview block (offset table and the `<OriginStorage>` XML),
    /// kept as opaque bytes.
    pub fn rest(&self) -> &[u8] {
        &self.rest
    }

    /// The record tree of the block as far as the grammar reaches (all of it in most files;
    /// [`Tree::stopped`] says where and why when not).
    pub fn tree(&self) -> &Tree {
        &self.tree
    }

    /// Where each window and note sat in Origin's MDI area, its state and its folder.
    pub fn placements(&self) -> Vec<crate::opju_placement::WindowPlacement> {
        crate::opju_placement::placements(&self.tree)
    }

    /// Every column record found, in file order.
    pub fn columns(&self) -> &[OpjuColumn] {
        &self.columns
    }

    /// What was seen but not decoded: unplaced bytes between records, and one warning per
    /// column whose values were left out.
    pub fn warnings(&self) -> Vec<Warning> {
        let mut w = self.warnings.clone();
        for c in &self.columns {
            if let Err(s) = &c.data {
                w.push(Warning {
                    offset: c.blob_offset,
                    subject: c.name.clone(),
                    message: format!("values not decoded: {s}"),
                });
            }
        }
        w.sort_by_key(|x| x.offset);
        w
    }

    /// Writes the file. Unchanged, this is the input byte for byte.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(self.head.len() + self.block.len() + self.rest.len());
        v.extend_from_slice(&self.head);
        v.extend_from_slice(&self.block);
        v.extend_from_slice(&self.rest);
        v
    }
}

fn shift(mut e: Error, by: usize) -> Error {
    e.offset += by;
    e
}

struct Candidate {
    column: OpjuColumn,
    end: usize,
}

/// Tries to read a column record at `block[pos]`. Anything that does not fit is `None`.
fn candidate(block: &[u8], pos: usize, base: usize, budget: usize) -> Option<Candidate> {
    if block.get(pos + 1).is_none() || block[pos] != 0x80 {
        return None;
    }
    let (header, trailer, after) = read_record(block, pos).ok()?;
    if header.len() < MIN_HEADER {
        return None;
    }
    let rows = u32::from_le_bytes(header[ROWS_OFF..ROWS_OFF + 4].try_into().ok()?);
    let (blob_start, blob_len, data) = match &trailer {
        Some(t) => {
            if u64::from_le_bytes(t[..8].try_into().ok()?) != TRAILER_LEN as u64 {
                return None;
            }
            let len = u64::from_le_bytes(t[8..16].try_into().ok()?);
            if len < 2 || len > (block.len() - after) as u64 {
                return None;
            }
            let len = len as usize;
            let b = &block[after..after + len];
            if b[len - 2..] != [0xCE, 0xFA] {
                return None;
            }
            let data = match blob::decode(b, rows, budget) {
                Ok((cells, used)) if used == len => Ok(cells),
                Ok((_, used)) => Err(Skip::LengthMismatch {
                    used,
                    announced: len,
                }),
                Err(s) => Err(s),
            };
            (after, len, data)
        }
        None => {
            // No length is announced: only a blob that decodes by a known layout counts.
            let (cells, used) = blob::decode(&block[after..], rows, budget).ok()?;
            (after, used, Ok(cells))
        }
    };
    let rec = DatasetRec {
        header: Record::new(header.clone()),
        data: Record::new(Vec::new()),
        mask: Record::new(Vec::new()),
    };
    let info = ds_info(&rec, CodePage::default()).ok()?;
    if info.name.is_empty() {
        return None;
    }
    let (book, column) = match info.name.rfind('_') {
        Some(i) => (info.name[..i].to_string(), info.name[i + 1..].to_string()),
        None => (info.name.clone(), String::new()),
    };
    Some(Candidate {
        end: blob_start + blob_len,
        column: OpjuColumn {
            offset: base + pos,
            blob_offset: base + blob_start,
            blob_len,
            header,
            trailer,
            name: info.name,
            book,
            column,
            value_size: info.valuesize,
            rows,
            data,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file_with_columns(n: usize) -> Vec<u8> {
        let mut block = Vec::new();
        block.extend_from_slice(&0x30u32.to_le_bytes());
        block.push(b'\n');
        block.extend_from_slice(&[0u8; 0x30]);
        block.push(b'\n');
        block.extend_from_slice(&[0, 0, 0, 0, b'\n']);
        // two values, both 0.0 by prediction
        let blob = [
            0x05, 0x02, 0xFF, 0xFF, 0x02, 0x00, 0x03, 12, 0x00, 0xCE, 0xFA,
        ];
        for _ in 0..n {
            let mut header = vec![0u8; 0x7F];
            header[ROWS_OFF..ROWS_OFF + 4].copy_from_slice(&2u32.to_le_bytes());
            header[DS_NAME_OFF..DS_NAME_OFF + 7].copy_from_slice(b"Book1_A");
            let mut tokens = vec![0x7F];
            tokens.extend_from_slice(&header);
            tokens.push(0x80 | 29);
            // `80 <varint LL>`: 129 tokens take two bytes.
            let ll = tokens.len();
            block.extend([0x80, (ll as u8 & 0x7F) | 0x80, (ll >> 7) as u8]);
            block.extend_from_slice(&tokens);
            block.push(24);
            block.extend_from_slice(&24u64.to_le_bytes());
            block.extend_from_slice(&(blob.len() as u64).to_le_bytes());
            block.extend_from_slice(&[0; 8]);
            block.push(b'\n');
            block.extend_from_slice(&blob);
            block.extend_from_slice(&[0; 4]);
        }
        let mut b = b"CPYUA 4.3551 171\n".to_vec();
        b.extend([2, b'a', b'b', b'\n']);
        b.extend_from_slice(PREVIEW_TAG);
        b.extend_from_slice(&(block.len() as u64).to_le_bytes());
        b.extend_from_slice(&block);
        b
    }

    #[test]
    fn the_file_budget_is_shared_by_its_columns() {
        let b = file_with_columns(3);
        // each column takes 16 bytes: 40 hold two of them
        let o = Opju::parse_with_budget(&b, 40).unwrap();
        let got: Vec<_> = o.columns().iter().map(|c| c.data.clone()).collect();
        assert_eq!(got.len(), 3);
        assert!(got[0].is_ok() && got[1].is_ok());
        assert_eq!(got[2], Err(Skip::MemoryLimit));
        assert_eq!(o.to_bytes(), b, "the bytes are kept whatever is decoded");
        let o = Opju::parse(&b).unwrap();
        assert!(o.columns().iter().all(|c| c.data.is_ok()));
    }
}
