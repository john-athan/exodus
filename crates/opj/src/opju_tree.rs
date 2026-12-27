//! The record grammar of the `.opju` preview block: the `.opj` record tree (datasets,
//! windows with layers, annotations and curves, parameters, notes, the project tree) written
//! with other framings. See `docs/format/opju.md` for the proof of each rule.
//!
//! A record is framed one of five ways; the first byte tells which, except where a slot is
//! known to hold only raw records (a raw length can start with `80` or `81`):
//!
//! | Bytes | Record |
//! |---|---|
//! | `<u32 size> 0a <size bytes> 0a`, `00 00 00 00 0a` | classic, as in `.opj` |
//! | `80 <varint n> <n token bytes>` | token coded (below) |
//! | `81 <varint d> <varint c> <c bytes>` | LZ4 block of `d` bytes; stored as is when `c == d` |
//! | `<varint n> <n bytes> 0a`, `n > 0` | raw |
//! | `00` | empty |
//!
//! Tokens: `0x00..=0x7F` is a count of literal bytes that follow, `0x80..=0xBF` is
//! `(b & 0x3F) + 3` zero bytes, `0xC0..=0xFF` is `(b & 0x3F) + 3` copies of the next byte.
//! A list ends with `00` followed by the classic end mark (`00 00 00 00 00 0a`).
//!
//! Nothing here allocates more than the input allows: a token record expands to at most
//! [`MAX_EXPANDED`] bytes, an LZ4 block to at most that and to at most 255 times its input,
//! every count is checked against the bytes left, and nesting is limited.

use crate::blob;
use crate::decode::DS_NAME_OFF;
use crate::error::{Error, ErrorKind, Result};

/// The most bytes one token or LZ4 record may expand to. The corpus's largest is a few
/// hundred kilobytes (an annotation's LZ4 block); a file value above this is refused before
/// any memory is taken.
pub(crate) const MAX_EXPANDED: usize = 1 << 26;
/// How deep folders may nest.
const MAX_DEPTH: usize = 64;
/// The blob length a trailer writes when the length is not known (`22` repeated); the blob
/// that follows ends where its layout ends.
const PLACEHOLDER: u64 = 0x2222_2222_2222_2222;
/// The smallest dataset header: the name field (25 bytes at 0x58) must fit.
const MIN_HEADER: usize = DS_NAME_OFF + 25;
/// The classic end mark preceded by an empty record: the end of every list.
const LIST_END: [u8; 6] = [0, 0, 0, 0, 0, b'\n'];

/// How a record was framed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frame {
    /// The single byte `00`.
    Empty,
    /// `<varint n> <n bytes> 0a`.
    Raw,
    /// `80 <varint n> <tokens>`.
    Token,
    /// `81 <varint d> <varint c> <LZ4>`.
    Lz4,
    /// `81 <varint n> <varint n> <n bytes>`: an LZ4 record that kept its bytes.
    Stored,
    /// `<u32 size> 0a [<payload> 0a]`.
    Classic,
}

/// One record: where it starts in the file, how it was framed, its payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rec {
    pub offset: usize,
    pub frame: Frame,
    pub payload: Vec<u8>,
    /// File offset after the record's last byte: `offset..end` are its bytes as stored.
    pub end: usize,
}

/// A dataset: its header (the `.opj` column header layout), the data record (the 24-byte
/// trailer, or empty), and where its value blob sits.
#[derive(Clone, Debug)]
pub struct DatasetNode {
    pub header: Rec,
    pub data: Rec,
    /// File offset and length of the value blob (empty for a dataset without one).
    pub blob: (usize, usize),
    /// Four records after the blob: attributes (`SYSTEM` and the like) and three more.
    pub extras: Vec<Rec>,
}

/// An annotation: header, an attribute record, the three `.opj` blocks, and the records
/// after them (two; three when block 1 is empty).
#[derive(Clone, Debug)]
pub struct AnnotationNode {
    pub header: Rec,
    pub storage: Rec,
    pub block1: Rec,
    pub block2: Rec,
    pub block3: Rec,
    pub extras: Vec<Rec>,
}

/// A curve: in a worksheet layer a column, in a graph layer a plot.
#[derive(Clone, Debug)]
pub struct CurveNode {
    pub header: Rec,
    pub storage: Rec,
    /// For a worksheet column: the label block (`<varint n> <long name \r\n units \r\n
    /// comments>`).
    pub data: Rec,
    pub extra: Rec,
}

#[derive(Clone, Debug)]
pub struct LayerNode {
    pub header: Rec,
    /// Sheet name of a worksheet or matrix layer; empty in graph layers.
    pub name: Vec<u8>,
    pub storage: Rec,
    pub extra: Rec,
    pub annotations: Vec<AnnotationNode>,
    pub curves: Vec<CurveNode>,
    /// Axis breaks, then the x, y and z axis parameter lists, as in `.opj`.
    pub axis: [Vec<Rec>; 4],
    pub tail: Rec,
}

#[derive(Clone, Debug)]
pub struct WindowNode {
    pub header: Rec,
    /// The long name ("label"), without the NUL some writers add.
    pub label: Vec<u8>,
    pub storage: Rec,
    pub extra: Rec,
    pub layers: Vec<LayerNode>,
    /// A raw record after the layers: a 24-byte trailer and a PNG thumbnail of the window.
    pub tail: Rec,
}

#[derive(Clone, Debug)]
pub struct NoteNode {
    pub header: Rec,
    pub label: Vec<u8>,
    pub contents: Rec,
    pub extra: Rec,
}

#[derive(Clone, Debug)]
pub struct FolderNode {
    pub header: Rec,
    pub name: Vec<u8>,
    pub props: Vec<Rec>,
    /// The data record of each entry: `u32 kind`, `u32 index` (a window, or a note when
    /// kind is `0x100000`), as in `.opj`.
    pub leaves: Vec<Rec>,
    pub folders: Vec<FolderNode>,
    /// File offsets of the varint that counts the entries (`2n`), and where it ends.
    pub leaf_count: (usize, usize),
    /// File offset and end of the name slot.
    pub name_at: (usize, usize),
    /// Offset and end of each entry with its empty records.
    pub leaf_spans: Vec<(usize, usize)>,
    /// The subfolder count.
    pub sub_count: (usize, usize),
    /// The whole folder, header to the end of its last subfolder.
    pub span: (usize, usize),
    /// File offset after the last entry (where the subfolder count starts).
    pub leaves_end: usize,
}

/// Everything the walk read, in file order. When the walk stopped, `stopped` says where and
/// why, and the lists hold what was complete before that point.
#[derive(Clone, Debug, Default)]
pub struct Tree {
    pub datasets: Vec<DatasetNode>,
    pub windows: Vec<WindowNode>,
    pub parameters: Vec<(Vec<u8>, [u8; 8])>,
    pub notes: Vec<NoteNode>,
    pub root: Option<FolderNode>,
    /// File offset of the u32 before the tree that counts the tree's bytes.
    pub size_at: usize,
    /// File offset where the walk ended (after the project tree when it finished).
    pub end: usize,
    pub stopped: Option<Error>,
}

/// Walks a block. `block[0]` is at file offset `base`; `start` is the block position of the
/// first dataset (after the global header and its end mark). `columns` are the file offsets
/// of the column records found by validation (see [`crate::opju`]), in order: a blob whose
/// length nothing gives ends where the records after it reach the next of them.
pub fn walk(block: &[u8], base: usize, start: usize, columns: &[usize]) -> Tree {
    let mut w = Walker {
        d: block,
        p: start,
        base,
        columns,
    };
    let mut t = Tree::default();
    if let Err(e) = w.all(&mut t) {
        t.stopped = Some(e);
    }
    t.end = base + w.p;
    t
}

struct Walker<'a> {
    d: &'a [u8],
    p: usize,
    base: usize,
    columns: &'a [usize],
}

fn trunc(at: usize, wanted: usize, available: usize) -> Error {
    Error::new(at, ErrorKind::Truncated { wanted, available })
}

/// Expands token bytes. The output is bounded by [`MAX_EXPANDED`] before it grows.
pub fn tokens(src: &[u8], at: usize) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut p = 0;
    while p < src.len() {
        let op = src[p];
        p += 1;
        let (byte, n) = match op {
            0x00..=0x7F => {
                let n = usize::from(op);
                let lit = src
                    .get(p..p + n)
                    .ok_or_else(|| trunc(at + p, n, src.len() - p))?;
                if out.len() + n > MAX_EXPANDED {
                    return Err(Error::value(at + p, "token record expands too far"));
                }
                out.extend_from_slice(lit);
                p += n;
                continue;
            }
            0x80..=0xBF => (0u8, usize::from(op & 0x3F) + 3),
            _ => {
                let b = *src.get(p).ok_or_else(|| trunc(at + p, 1, 0))?;
                p += 1;
                (b, usize::from(op & 0x3F) + 3)
            }
        };
        if out.len() + n > MAX_EXPANDED {
            return Err(Error::value(at + p, "token record expands too far"));
        }
        out.resize(out.len() + n, byte);
    }
    Ok(out)
}

/// Decodes one LZ4 block (the block format: sequences of a token, literals, a 2-byte offset
/// and a match) that must produce exactly `want` bytes and use all of `src`.
pub(crate) fn lz4(src: &[u8], want: usize, at: usize) -> Result<Vec<u8>> {
    let (out, used) = lz4_prefix(src, want, at)?;
    if used != src.len() {
        return Err(Error::value(
            at + used,
            "LZ4 block: ends before the block does",
        ));
    }
    Ok(out)
}

/// [`lz4`] for a block with bytes after it: the output and how many bytes of `src` made it.
pub(crate) fn lz4_prefix(src: &[u8], want: usize, at: usize) -> Result<(Vec<u8>, usize)> {
    // LZ4 cannot expand one input byte to more than 255 output bytes plus a sequence's few.
    if want > MAX_EXPANDED || want > src.len().saturating_mul(255).saturating_add(16) {
        return Err(Error::value(
            at,
            format!(
                "LZ4 block claims {want} bytes from {} input bytes",
                src.len()
            ),
        ));
    }
    let mut out: Vec<u8> = Vec::with_capacity(want);
    let mut p = 0;
    let bad = |p: usize, m: &str| Error::value(at + p, format!("LZ4 block: {m}"));
    let length = |p: &mut usize, mut n: usize| -> Result<usize> {
        if n == 15 {
            loop {
                let b = *src
                    .get(*p)
                    .ok_or_else(|| bad(*p, "length runs off the block"))?;
                *p += 1;
                n += usize::from(b);
                if b != 255 {
                    break;
                }
            }
        }
        Ok(n)
    };
    while out.len() < want {
        let tok = *src.get(p).ok_or_else(|| bad(p, "ends before its size"))?;
        p += 1;
        let lit = length(&mut p, usize::from(tok >> 4))?;
        if out.len() + lit > want {
            return Err(bad(p, "literals run past the size"));
        }
        let l = src
            .get(p..p + lit)
            .ok_or_else(|| bad(p, "literals run off the block"))?;
        out.extend_from_slice(l);
        p += lit;
        if out.len() == want {
            break;
        }
        let o = src
            .get(p..p + 2)
            .ok_or_else(|| bad(p, "offset runs off the block"))?;
        let off = usize::from(u16::from_le_bytes([o[0], o[1]]));
        p += 2;
        let m = length(&mut p, usize::from(tok & 15))? + 4;
        if off == 0 || off > out.len() {
            return Err(bad(p, "match offset outside the output"));
        }
        if out.len() + m > want {
            return Err(bad(p, "match runs past the size"));
        }
        for _ in 0..m {
            out.push(out[out.len() - off]);
        }
    }
    Ok((out, p))
}

impl Walker<'_> {
    fn at(&self) -> usize {
        self.base + self.p
    }

    fn byte(&self, at: usize) -> Result<u8> {
        self.d
            .get(at)
            .copied()
            .ok_or_else(|| trunc(self.base + at, 1, 0))
    }

    fn varint(&mut self) -> Result<u64> {
        let (v, q) = blob::varint(self.d, self.p).ok_or_else(|| {
            Error::structure(self.at(), "varint runs off the block or is too long")
        })?;
        self.p = q;
        Ok(v)
    }

    /// A length read from the file, checked against the bytes left after `self.p`.
    fn len_left(&self, n: u64, at: usize) -> Result<usize> {
        let left = self.d.len().saturating_sub(self.p);
        if n > left as u64 {
            return Err(trunc(
                self.base + at,
                n.min(usize::MAX as u64) as usize,
                left,
            ));
        }
        Ok(n as usize)
    }

    fn newline(&mut self) -> Result<()> {
        match self.d.get(self.p) {
            Some(b'\n') => {
                self.p += 1;
                Ok(())
            }
            Some(&b) => Err(Error::new(self.at(), ErrorKind::BadDelimiter { found: b })),
            None => Err(trunc(self.at(), 1, 0)),
        }
    }

    /// A classic record at `self.p`, if the bytes are one: `<u32 n> 0a`, then `n` bytes and
    /// `0a` when `n > 0`.
    fn classic(&self) -> Option<(usize, Vec<u8>)> {
        let p = self.p;
        let head = self.d.get(p..p + 5)?;
        if head[4] != b'\n' {
            return None;
        }
        let n = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
        if n == 0 {
            return Some((5, Vec::new()));
        }
        if n > self.d.len() - p - 5 || self.d.get(p + 5 + n) != Some(&b'\n') {
            return None;
        }
        Some((n + 6, self.d[p + 5..p + 5 + n].to_vec()))
    }

    /// Where a classic or raw record starting at `p` ends, without reading it.
    fn raw_end(&self, p: usize) -> Option<usize> {
        let head = self.d.get(p..p + 5)?;
        if head[4] == b'\n' {
            let n = u32::from_le_bytes([head[0], head[1], head[2], head[3]]) as usize;
            if n == 0 {
                return Some(p + 5);
            }
            if n <= self.d.len() - p - 5 && self.d.get(p + 5 + n) == Some(&b'\n') {
                return Some(p + 6 + n);
            }
        }
        let (n, q) = blob::varint(self.d, p)?;
        if n == 0 {
            return Some(q);
        }
        let end = q.checked_add(usize::try_from(n).ok()?)?;
        (self.d.get(end) == Some(&b'\n')).then_some(end + 1)
    }

    fn is_list_end(&self) -> bool {
        self.d.get(self.p..self.p + 6) == Some(&LIST_END[..])
    }

    fn list_end(&mut self, what: &str) -> Result<()> {
        if !self.is_list_end() {
            return Err(Error::structure(self.at(), format!("{what}: no list end")));
        }
        self.p += 6;
        Ok(())
    }

    /// A record whose slot holds only classic or raw records.
    fn raw(&mut self) -> Result<Rec> {
        self.raw_or_classic(true)
    }

    /// A record whose slot holds only raw records. A raw record of three bytes reads as a
    /// classic head too (`03 a b c 0a`), and whether a `0a` happens to stand where that
    /// classic length ends decides nothing: in the window, layer and column slots no file of
    /// the corpus has a classic record, so these slots do not try one. (A column label `A`,
    /// `03 02 41 00 0a`, read as classic once an edit had moved a `0a` to where its four bytes
    /// pointed.)
    fn plain(&mut self) -> Result<Rec> {
        self.raw_or_classic(false)
    }

    fn raw_or_classic(&mut self, classic: bool) -> Result<Rec> {
        let offset = self.at();
        if let Some((used, payload)) = self.classic().filter(|_| classic) {
            self.p += used;
            return Ok(Rec {
                offset,
                frame: Frame::Classic,
                payload,
                end: self.at(),
            });
        }
        let at = self.p;
        let n = self.varint()?;
        if n == 0 {
            return Ok(Rec {
                offset,
                frame: Frame::Empty,
                payload: Vec::new(),
                end: self.at(),
            });
        }
        let n = self.len_left(n, at)?;
        let payload = self.d[self.p..self.p + n].to_vec();
        self.p += n;
        self.newline()?;
        Ok(Rec {
            offset,
            frame: Frame::Raw,
            payload,
            end: self.at(),
        })
    }

    /// A record in any framing.
    /// A record in any framing. A raw record whose length is a multiple of 128 (or one
    /// more) starts with `80` (`81`) too: when the token (LZ4) reading fails, the raw one is
    /// tried.
    fn any(&mut self) -> Result<Rec> {
        let start = self.p;
        match self.framed() {
            Ok(r) => Ok(r),
            Err(e) if matches!(self.d.get(start), Some(0x80 | 0x81)) => {
                self.p = start;
                self.raw().map_err(|_| e)
            }
            Err(e) => Err(e),
        }
    }

    fn framed(&mut self) -> Result<Rec> {
        let offset = self.at();
        if self.classic().is_some() {
            return self.raw();
        }
        match self.byte(self.p)? {
            0x80 => {
                self.p += 1;
                let at = self.p;
                let n = self.varint()?;
                let n = self.len_left(n, at)?;
                let payload = tokens(&self.d[self.p..self.p + n], self.at())?;
                self.p += n;
                Ok(Rec {
                    offset,
                    frame: Frame::Token,
                    payload,
                    end: self.at(),
                })
            }
            0x81 => {
                self.p += 1;
                let dlen = self.varint()?;
                let at = self.p;
                let clen = self.varint()?;
                let c = self.len_left(clen, at)?;
                let src = &self.d[self.p..self.p + c];
                let (frame, payload) = if dlen == clen {
                    (Frame::Stored, src.to_vec())
                } else {
                    let want = usize::try_from(dlen)
                        .map_err(|_| Error::value(offset, "LZ4 size does not fit"))?;
                    (Frame::Lz4, lz4(src, want, self.at())?)
                };
                self.p += c;
                Ok(Rec {
                    offset,
                    frame,
                    payload,
                    end: self.at(),
                })
            }
            _ => self.raw(),
        }
    }

    /// A record that must be token coded (every header is).
    fn head(&mut self, what: &str) -> Result<Rec> {
        let r = self.any()?;
        if r.frame != Frame::Token {
            return Err(Error::structure(
                r.offset,
                format!(
                    "{what}: a {:?} record where a token record belongs",
                    r.frame
                ),
            ));
        }
        Ok(r)
    }

    /// A name: `<varint n> <n bytes> 0a`, the newline also when `n` is 0. A lone `00` not
    /// followed by a newline is an absent name.
    fn string(&mut self) -> Result<Vec<u8>> {
        let at = self.p;
        let n = self.varint()?;
        if n == 0 && self.d.get(self.p) != Some(&b'\n') {
            return Ok(Vec::new());
        }
        let n = self.len_left(n, at)?;
        let s = self.d[self.p..self.p + n].to_vec();
        self.p += n;
        self.newline()?;
        Ok(s)
    }

    fn all(&mut self, t: &mut Tree) -> Result<()> {
        while !self.is_list_end() {
            let ds = self.dataset()?;
            t.datasets.push(ds);
        }
        self.list_end("datasets")?;
        let r = self.any()?;
        if r.frame != Frame::Empty {
            return Err(Error::structure(
                r.offset,
                "no empty record before the windows",
            ));
        }
        while !self.is_list_end() {
            let w = self.window()?;
            t.windows.push(w);
        }
        self.list_end("windows")?;
        self.parameters(t)?;
        let r = self.any()?;
        if r.frame != Frame::Empty {
            return Err(Error::structure(
                r.offset,
                "no empty record before the notes",
            ));
        }
        while !self.is_list_end() {
            let header = self.head("note header")?;
            let label = self.string()?;
            let contents = self.raw()?;
            let extra = self.raw()?;
            t.notes.push(NoteNode {
                header,
                label,
                contents,
                extra,
            });
        }
        self.list_end("notes")?;
        let r = self.any()?;
        if r.frame != Frame::Empty {
            return Err(Error::structure(
                r.offset,
                "no empty record before the project tree",
            ));
        }
        // `<u32> 0a` without a payload, then a token record, then the root folder.
        match self.d.get(self.p..self.p + 5) {
            Some(h) if h[4] == b'\n' => {
                t.size_at = self.at();
                self.p += 5;
            }
            _ => return Err(Error::structure(self.at(), "project tree: no count record")),
        }
        self.any()?;
        t.root = Some(self.folder(0)?);
        Ok(())
    }

    fn dataset(&mut self) -> Result<DatasetNode> {
        let header = self.head("dataset header")?;
        let data = self.any()?;
        let blob_at = self.p;
        let len = match (data.frame, data.payload.len()) {
            (Frame::Raw, 24) => {
                let n = u64::from_le_bytes(data.payload[8..16].try_into().expect("8 bytes"));
                if n == PLACEHOLDER {
                    self.blob_len(&header)?
                } else {
                    self.len_left(n, blob_at)?
                }
            }
            (Frame::Empty, 0) => self.blob_len(&header)?,
            _ => {
                return Err(Error::structure(
                    data.offset,
                    "dataset data record is neither a 24-byte trailer nor empty",
                ));
            }
        };
        self.p += len;
        let mut extras = Vec::with_capacity(4);
        for _ in 0..4 {
            extras.push(self.raw()?);
        }
        Ok(DatasetNode {
            header,
            data,
            blob: (self.base + blob_at, len),
            extras,
        })
    }

    /// The length of a blob whose trailer does not give it: its layout decides. When the
    /// decoder cannot read it, the blob ends where its four records reach the nearest next
    /// column record found by validation, dataset header, or end of the dataset list
    /// followed by a window. The blob's values stay unread.
    fn blob_len(&self, header: &Rec) -> Result<usize> {
        let rows = header
            .payload
            .get(0x19..0x1D)
            .map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")))
            .ok_or_else(|| Error::structure(header.offset, "dataset header too short"))?;
        let layout = blob::Layout::of_header(&header.payload);
        let skip = match layout.and_then(|l| blob::blob_len(&self.d[self.p..], rows, l)) {
            Ok(used) => return Ok(used),
            Err(s) => s,
        };
        let here = self.base + self.p;
        let next = self.columns.iter().copied().find(|&c| c > here);
        let limit = next.map_or(self.d.len(), |c| c - self.base);
        // Of all ends whose four records land on a dataset (or the list end), the one landing
        // nearest wins: the next dataset is the first after the blob. Among ends landing on
        // the same place, the latest (the shortest records, mostly empty ones).
        let mut best: Option<(usize, usize)> = None;
        for e in self.p..limit {
            if best.is_some_and(|(_, q)| e >= q) {
                break;
            }
            let mut q = Some(e);
            for _ in 0..4 {
                q = q.and_then(|q| self.raw_end(q));
            }
            let Some(q) = q else { continue };
            let list_end = self.d.get(q..q + 8) == Some(&[0, 0, 0, 0, 0, b'\n', 0, 0x80][..]);
            if (Some(self.base + q) == next || list_end || self.is_dataset_head(q))
                && best.is_none_or(|(_, bq)| q <= bq)
            {
                best = Some((e, q));
            }
        }
        if let Some((e, _)) = best {
            return Ok(e - self.p);
        }
        Err(Error::structure(
            self.at(),
            format!(
                "value blob without a length cannot be read ({skip}) and no dataset or list \
                 end follows it, so the walk cannot go on"
            ),
        ))
    }

    /// Whether a dataset header starts at `q`: a token record of a column header's size with
    /// a printable name, followed by a 24-byte trailer whose first field is 24, or by `00`.
    fn is_dataset_head(&self, q: usize) -> bool {
        if self.d.get(q) != Some(&0x80) {
            return false;
        }
        let Some((n, t)) = blob::varint(self.d, q + 1) else {
            return false;
        };
        let Some(end) = usize::try_from(n).ok().and_then(|n| t.checked_add(n)) else {
            return false;
        };
        let Some(src) = self.d.get(t..end) else {
            return false;
        };
        let Ok(h) = tokens(src, 0) else { return false };
        if h.len() < MIN_HEADER {
            return false;
        }
        let name = &h[DS_NAME_OFF..DS_NAME_OFF + 25];
        let name = &name[..name.iter().position(|&b| b == 0).unwrap_or(25)];
        if name.is_empty() || !name.iter().all(|b| b.is_ascii_graphic()) {
            return false;
        }
        match self.d.get(end..end + 9) {
            Some([0, ..]) => true,
            Some(r) => r[0] == 24 && r[1..9] == 24u64.to_le_bytes(),
            None => false,
        }
    }

    fn window(&mut self) -> Result<WindowNode> {
        let header = self.head("window header")?;
        let label = self.string()?;
        let storage = self.plain()?;
        let extra = self.plain()?;
        let mut layers = Vec::new();
        while !self.is_list_end() {
            layers.push(self.layer()?);
        }
        self.list_end("layers")?;
        let tail = self.plain()?;
        Ok(WindowNode {
            header,
            label,
            storage,
            extra,
            layers,
            tail,
        })
    }

    fn layer(&mut self) -> Result<LayerNode> {
        let header = self.head("layer header")?;
        let name = self.string()?;
        let storage = self.plain()?;
        let extra = self.plain()?;
        let mut annotations = Vec::new();
        while !self.is_list_end() {
            annotations.push(self.annotation()?);
        }
        self.list_end("annotations")?;
        let mut curves = Vec::new();
        while !self.is_list_end() {
            let header = self.head("curve header")?;
            let storage = self.plain()?;
            let data = self.plain()?;
            let extra = self.plain()?;
            curves.push(CurveNode {
                header,
                storage,
                data,
                extra,
            });
        }
        self.list_end("curves")?;
        let mut axis: [Vec<Rec>; 4] = Default::default();
        for list in &mut axis {
            while !self.is_list_end() {
                list.push(self.any()?);
            }
            self.list_end("axis list")?;
        }
        let tail = self.any()?;
        Ok(LayerNode {
            header,
            name,
            storage,
            extra,
            annotations,
            curves,
            axis,
            tail,
        })
    }

    fn annotation(&mut self) -> Result<AnnotationNode> {
        let header = self.head("annotation header")?;
        let storage = self.raw()?;
        let block1 = self.any()?;
        // `.opj` nests a group of annotations after a block 1 of 0x5E or 0x0A bytes; no
        // `.opju` in the corpus has one, so its framing is unknown.
        if block1.frame == Frame::Token && matches!(block1.payload.len(), 0x5E | 0x0A) {
            return Err(Error::structure(
                block1.offset,
                "annotation block 1 of a group: groups are not known in .opju",
            ));
        }
        let block2 = self.any()?;
        let block3 = self.raw()?;
        let n = if block1.frame == Frame::Empty { 3 } else { 2 };
        let mut extras = Vec::with_capacity(n);
        for _ in 0..n {
            extras.push(self.raw()?);
        }
        Ok(AnnotationNode {
            header,
            storage,
            block1,
            block2,
            block3,
            extras,
        })
    }

    /// `name 0a <f64> 0a` entries, ended by `00 0a` and the classic end mark.
    fn parameters(&mut self, t: &mut Tree) -> Result<()> {
        let r = self.any()?;
        if r.frame != Frame::Empty {
            return Err(Error::structure(
                r.offset,
                "no empty record before the parameters",
            ));
        }
        while self.byte(self.p)? != 0 {
            let nl = self.d[self.p..]
                .iter()
                .position(|&b| b == b'\n')
                .ok_or_else(|| trunc(self.at(), 1, 0))?;
            let name = self.d[self.p..self.p + nl].to_vec();
            self.p += nl + 1;
            let v = self
                .d
                .get(self.p..self.p + 9)
                .ok_or_else(|| trunc(self.at(), 9, self.d.len() - self.p))?;
            if v[8] != b'\n' {
                return Err(Error::new(
                    self.at() + 8,
                    ErrorKind::BadDelimiter { found: v[8] },
                ));
            }
            let mut value = [0u8; 8];
            value.copy_from_slice(&v[..8]);
            self.p += 9;
            t.parameters.push((name, value));
        }
        if self.d.get(self.p..self.p + 7) != Some(&[0, b'\n', 0, 0, 0, 0, b'\n'][..]) {
            return Err(Error::structure(self.at(), "parameter list: no end mark"));
        }
        self.p += 7;
        Ok(())
    }

    /// A count of the project tree: `<varint 2n>`.
    fn count(&mut self, what: &str) -> Result<usize> {
        let at = self.at();
        let v = self.varint()?;
        if v % 2 != 0 {
            return Err(Error::value(at, format!("{what}: odd count {v}")));
        }
        // Every item takes at least one byte.
        self.len_left(v / 2, at - self.base)
    }

    fn folder(&mut self, depth: usize) -> Result<FolderNode> {
        if depth > MAX_DEPTH {
            return Err(Error::structure(self.at(), "folders nested too deep"));
        }
        let header = self.any()?;
        let end = self.any()?;
        if end.frame != Frame::Empty {
            return Err(Error::structure(
                end.offset,
                "folder header: no empty record after it",
            ));
        }
        let name_rec = self.raw()?;
        let name_at = (name_rec.offset, name_rec.end);
        let name = name_rec.payload;
        let n = self.count("folder properties")?;
        let mut props = Vec::new();
        // Two records per property.
        for _ in 0..2 * n {
            props.push(self.any()?);
        }
        let count_at = self.at();
        let n = self.count("folder entries")?;
        let leaf_count = (count_at, self.at());
        let mut leaves = Vec::new();
        let mut leaf_spans = Vec::new();
        for _ in 0..n {
            let pre = self.any()?;
            let data = self.any()?;
            let end = self.any()?;
            if !pre.payload.is_empty() || !end.payload.is_empty() {
                return Err(Error::structure(
                    data.offset,
                    "folder entry is not framed by empty records",
                ));
            }
            leaf_spans.push((pre.offset, end.end));
            leaves.push(data);
        }
        let leaves_end = self.at();
        let n = self.count("subfolders")?;
        let sub_count = (leaves_end, self.at());
        let mut folders = Vec::new();
        for _ in 0..n {
            folders.push(self.folder(depth + 1)?);
        }
        Ok(FolderNode {
            name_at,
            leaf_spans,
            sub_count,
            span: (header.offset, self.at()),
            header,
            name,
            props,
            leaves,
            folders,
            leaf_count,
            leaves_end,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_literals_zeros_and_repeats() {
        // 'G', three 0x11, 0x01, 31 zeros: a folder property as the corpus writes it.
        let t = tokens(&[0x01, 0x47, 0xC0, 0x11, 0x01, 0x01, 0x9C], 0).unwrap();
        let mut want = vec![0x47, 0x11, 0x11, 0x11, 0x01];
        want.extend([0u8; 31]);
        assert_eq!(t, want);
    }

    #[test]
    fn tokens_stop_at_the_expansion_limit() {
        // Each 0xBF is 66 zero bytes: this many would make more than MAX_EXPANDED.
        let src = vec![0xBF; MAX_EXPANDED / 66 + 2];
        let e = tokens(&src, 0).unwrap_err();
        assert!(e.to_string().contains("expands too far"), "{e}");
    }

    #[test]
    fn tokens_refuse_a_literal_run_past_the_end() {
        assert!(tokens(&[0x05, 1, 2], 0).is_err());
        assert!(tokens(&[0xC0], 0).is_err());
    }

    #[test]
    fn lz4_round_numbers() {
        // literal "abc", then a match of 6 at offset 3: "abcabcabc"
        let src = [0x32, b'a', b'b', b'c', 3, 0, 0x00];
        // token 0x32: 3 literals, match 2 + 4 = 6; then a last token with no literals.
        let out = lz4(&src[..6], 9, 0).unwrap();
        assert_eq!(out, b"abcabcabc");
    }

    #[test]
    fn lz4_refuses_sizes_the_input_cannot_hold() {
        // A 2-byte block cannot make a gigabyte: refused before any allocation.
        assert!(lz4(&[0x10, 0], 1 << 30, 0).is_err());
        assert!(lz4(&[0x10, 0], MAX_EXPANDED + 1, 0).is_err());
        // An offset reaching before the output.
        assert!(lz4(&[0x10, b'a', 9, 0], 8, 0).is_err());
    }

    #[test]
    fn a_count_larger_than_the_block_is_refused() {
        // A folder whose entry count (varint 2n) claims more entries than bytes left.
        let block = [0xFE, 0xFF, 0x03];
        let mut w = Walker {
            d: &block,
            p: 0,
            base: 0,
            columns: &[],
        };
        assert!(w.count("entries").is_err());
    }

    #[test]
    fn a_token_record_longer_than_the_block_is_refused() {
        let block = [0x80, 0xFF, 0x7F, 0x00];
        let mut w = Walker {
            d: &block,
            p: 0,
            base: 0,
            columns: &[],
        };
        assert!(w.any().is_err());
    }

    #[test]
    fn folders_nested_past_the_limit_are_refused() {
        // header `00`, end mark `00`, name `00`, no properties, no entries, one subfolder.
        let block: Vec<u8> = [0u8, 0, 0, 0, 0, 2].repeat(MAX_DEPTH + 8);
        let mut w = Walker {
            d: &block,
            p: 0,
            base: 0,
            columns: &[],
        };
        let e = w.folder(0).unwrap_err();
        assert!(e.to_string().contains("nested too deep"), "{e}");
    }

    #[test]
    fn a_classic_record_longer_than_the_block_is_not_taken() {
        // `<u32 1000> 0a` with 3 bytes after it: not a classic record, and as raw the varint
        // 0xE8 0x03 claims more than is left.
        let block = [0xE8, 0x03, 0, 0, b'\n', 1, 2, 3];
        let mut w = Walker {
            d: &block,
            p: 0,
            base: 0,
            columns: &[],
        };
        assert!(w.raw().is_err());
    }

    #[test]
    fn garbage_and_truncated_blocks_end_in_an_error_not_a_panic() {
        // A fixed pseudo-random sequence, so the test is the same every run.
        let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        };
        for len in [0usize, 1, 5, 6, 64, 700, 4096] {
            for _ in 0..50 {
                let block: Vec<u8> = (0..len).map(|_| next()).collect();
                let t = walk(&block, 0, 0, &[]);
                assert!(t.end <= block.len());
            }
        }
        // Valid-looking prefixes cut short: an empty dataset list, then nothing.
        let mut block = LIST_END.to_vec();
        block.push(0);
        for cut in 0..block.len() {
            let t = walk(&block[..cut], 0, 0, &[]);
            assert!(t.stopped.is_some());
        }
    }
}
