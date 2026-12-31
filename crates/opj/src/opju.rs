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
use exodus_model::{ColumnData, FileVersion, Severity};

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
        // 0: the file has no thumbnail table (no window was drawn into one), and the record
        // stream runs on to the storage records at the end of the file (five corpus files of
        // build 195, e.g. `23336664__data.opju`).
        let size = if size == 0 { avail as u64 } else { size };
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
        // Every candidate's token span is checked in one pass over the block (see `Spans`),
        // so a position costs the same whatever lengths the bytes after it claim.
        let mut spans = Spans::of(&block, p);
        let mut next_span = 0;
        let mut cursor = p;
        let mut i = p;
        while i < block.len() {
            if block[i] == 0x80 {
                while spans.found.get(next_span).is_some_and(|s| s.pos < i) {
                    next_span += 1;
                }
                let span = spans.found.get(next_span).copied().filter(|s| s.pos == i);
                if let Some(rec) =
                    span.and_then(|s| candidate(&block, &s, &mut spans, block_offset, budget))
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
            severity: Severity::Trace,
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
                    severity: Severity::Gap,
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

/// A position that may start a column record: `80 <varint LL>` whose span ends in a byte that
/// can be a zero-run token, followed by an empty data record or a 24-byte trailer whose blob
/// fits and ends in `ce fa`. Every check here is one the record must pass anyway, and each
/// costs O(1).
#[derive(Clone, Copy, Debug)]
struct Span {
    /// Block position of the `80`.
    pos: usize,
    /// First token byte.
    start: usize,
    /// Position after the last token byte.
    end: usize,
    /// What the tokens expand to, when they end exactly at `end` in a zero-run token.
    expanded: Option<u64>,
}

/// The spans of a block, and the runs of `00` bytes their headers were seen to cross.
struct Spans {
    found: Vec<Span>,
    /// `start -> end` of runs of zero bytes, filled as [`Spans::prefix`] meets them: a `00`
    /// token expands to nothing, and remembering each run means no zero byte is stepped over
    /// twice however many spans cross it.
    zero_runs: std::collections::BTreeMap<usize, usize>,
}

/// Steps of one token at `b`: where the next token starts, relative, and how many bytes it
/// expands to (see [`crate::framing::OpjuFraming`]).
fn token(b: u8) -> (usize, u64) {
    match b {
        0x00..=0x7F => (1 + usize::from(b), u64::from(b)),
        0x80..=0xBF => (1, u64::from(b & 0x3F) + 3),
        _ => (2, u64::from(b & 0x3F) + 3),
    }
}

impl Spans {
    /// Finds every span from block position `from` on and decides, for all of them in one
    /// pass, whether their tokens end exactly at the span's end and what they expand to.
    ///
    /// Reading the tokens of each candidate in turn costs the length each one claims, which
    /// in compressed values is often megabytes, at tens of thousands of candidates. Instead:
    /// the tokens from any position form a chain (each token says where the next starts, at
    /// most 128 bytes on), and a span is valid exactly when the chain from its first token
    /// passes through its last byte, a zero-run token. One sweep moves every live chain
    /// forward token by token; chains that meet are merged (union-find, with the expanded
    /// length carried as an offset), so each block byte is visited once.
    fn of(block: &[u8], from: usize) -> Spans {
        let found = (from..block.len())
            .filter(|&pos| block[pos] == 0x80)
            .filter_map(|pos| span_at(block, pos))
            .collect();
        let mut spans = Spans {
            found,
            zero_runs: Default::default(),
        };
        spans.sweep(block);
        spans
    }

    fn sweep(&mut self, block: &[u8]) {
        let n = self.found.len();
        if n == 0 {
            return;
        }
        let mut by_start: Vec<usize> = (0..n).collect();
        by_start.sort_by_key(|&k| self.found[k].start);
        let mut by_last: Vec<usize> = (0..n).collect();
        by_last.sort_by_key(|&k| self.found[k].end - 1);
        let last = self.found[by_last[n - 1]].end - 1;
        let mut uf = Chains::new(n);
        for (k, s) in self.found.iter().enumerate() {
            uf.until[k] = s.end - 1;
        }
        // The chain whose next token is at position t, for t within 128 of the sweep. A chain
        // is dropped once it passes the last byte any of its spans asks about, and while no
        // chain is in flight the sweep jumps to the next span's first token (inside value
        // blobs, most of a large file).
        let mut at = [usize::MAX; 256];
        let mut live = 0usize;
        let (mut si, mut li) = (0, 0);
        let mut t = self.found[by_start[0]].start;
        while t <= last {
            if live == 0 {
                let Some(&k) = by_start.get(si) else { break };
                t = t.max(self.found[k].start);
                while li < n && self.found[by_last[li]].end - 1 < t {
                    li += 1;
                }
            }
            let byte = block[t];
            let slot = t & 255;
            while si < n && self.found[by_start[si]].start == t {
                let k = by_start[si];
                match at[slot] {
                    usize::MAX => {
                        at[slot] = k;
                        live += 1;
                    }
                    g => uf.join_new(k, g),
                }
                si += 1;
            }
            while li < n && self.found[by_last[li]].end - 1 == t {
                let k = by_last[li];
                if at[slot] != usize::MAX && uf.find(at[slot]).0 == uf.find(k).0 {
                    let (_, before) = uf.find(k);
                    let last_token = token(byte).1;
                    self.found[k].expanded = Some(before as u64 + last_token);
                }
                li += 1;
            }
            t += 1;
            let g = std::mem::replace(&mut at[slot], usize::MAX);
            if g == usize::MAX {
                continue;
            }
            live -= 1;
            let (step, bytes) = token(byte);
            let r = uf.find(g).0;
            uf.total[r] += bytes as i64;
            let next = t - 1 + step;
            if next > uf.until[r] {
                continue;
            }
            let ns = next & 255;
            at[ns] = match at[ns] {
                usize::MAX => {
                    live += 1;
                    r
                }
                h => uf.union(r, h),
            };
        }
    }

    /// Where the run of zero bytes that holds `block[p]` ends. Each byte is scanned once: a
    /// scan stops at a run already known and joins it.
    fn zero_run_end(&mut self, block: &[u8], p: usize) -> usize {
        if let Some((_, &e)) = self.zero_runs.range(..=p).next_back()
            && e > p
        {
            return e;
        }
        let next_known = self.zero_runs.range(p + 1..).next().map(|(&s, &e)| (s, e));
        let mut e = p;
        while e < block.len() && block[e] == 0 {
            if let Some((s, known)) = next_known
                && e == s
            {
                e = known;
                self.zero_runs.remove(&s);
                break;
            }
            e += 1;
        }
        self.zero_runs.insert(p, e);
        e
    }

    /// The first `want` bytes the tokens `block[start..end]` expand to. Only called for a
    /// span whose tokens end at `end` and expand to at least `want` bytes.
    fn prefix(&mut self, block: &[u8], start: usize, end: usize, want: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(want + 66);
        let mut p = start;
        while p < end && out.len() < want {
            let b = block[p];
            if b == 0 {
                // A run of empty literal tokens: skip it whole.
                p = self.zero_run_end(block, p).min(end);
                continue;
            }
            let (step, n) = token(b);
            match b {
                0x01..=0x7F => out.extend_from_slice(&block[p + 1..p + step]),
                0x80..=0xBF => out.resize(out.len() + n as usize, 0),
                _ => out.resize(out.len() + n as usize, block[p + 1]),
            }
            p += step;
        }
        out.truncate(want);
        out
    }
}

/// The O(1) checks of a column record at `block[pos]` (`pos` holds `80`).
fn span_at(block: &[u8], pos: usize) -> Option<Span> {
    let (ll, start) = blob::varint(block, pos + 1)?;
    let end = usize::try_from(ll)
        .ok()
        .and_then(|ll| start.checked_add(ll))
        .filter(|&e| e <= block.len() && e > start)?;
    if !matches!(block[end - 1], 0x80..=0xBF) {
        return None;
    }
    match *block.get(end)? {
        // An empty data record: the blob follows, and only codec 05 decodes without a
        // string set.
        0 if block.get(end + 1) == Some(&0x05) => {}
        n if usize::from(n) == TRAILER_LEN => {
            let t = block.get(end + 1..end + 1 + TRAILER_LEN)?;
            if *block.get(end + 1 + TRAILER_LEN)? != b'\n'
                || u64::from_le_bytes(t[..8].try_into().ok()?) != TRAILER_LEN as u64
            {
                return None;
            }
            let after = end + 2 + TRAILER_LEN;
            let len = u64::from_le_bytes(t[8..16].try_into().ok()?);
            if len < 2 || len > (block.len() - after) as u64 {
                return None;
            }
            let len = len as usize;
            if block[after + len - 2..after + len] != [0xCE, 0xFA] {
                return None;
            }
        }
        _ => return None,
    }
    Some(Span {
        pos,
        start,
        end,
        expanded: None,
    })
}

/// Union-find over the chains of [`Spans::sweep`]: each set is the spans whose token chains
/// have met; `total` of a root is what its chain has expanded to so far, and a span's own
/// expansion is that plus the offsets on its path to the root.
struct Chains {
    parent: Vec<usize>,
    size: Vec<u32>,
    offset: Vec<i64>,
    total: Vec<i64>,
    /// Of a root: the last byte any span of the set asks about.
    until: Vec<usize>,
    path: Vec<usize>,
}

impl Chains {
    fn new(n: usize) -> Chains {
        Chains {
            parent: (0..n).collect(),
            size: vec![1; n],
            offset: vec![0; n],
            total: vec![0; n],
            until: vec![0; n],
            path: Vec::new(),
        }
    }

    /// The root of `k` and how many bytes `k`'s tokens have expanded to so far.
    fn find(&mut self, k: usize) -> (usize, i64) {
        let mut r = k;
        while self.parent[r] != r {
            self.path.push(r);
            r = self.parent[r];
        }
        let mut acc = 0;
        while let Some(x) = self.path.pop() {
            acc += self.offset[x];
            self.offset[x] = acc;
            self.parent[x] = r;
        }
        let own = if k == r { 0 } else { self.offset[k] };
        (r, self.total[r] + own)
    }

    /// Adds the new span `k` (nothing expanded yet) to the chain of `g`.
    fn join_new(&mut self, k: usize, g: usize) {
        let r = self.find(g).0;
        self.parent[k] = r;
        self.offset[k] = -self.total[r];
        self.size[r] += 1;
        self.until[r] = self.until[r].max(self.until[k]);
    }

    /// Merges two chains that reached the same token; returns the root kept.
    fn union(&mut self, a: usize, b: usize) -> usize {
        let a = self.find(a).0;
        let b = self.find(b).0;
        if a == b {
            return a;
        }
        let (big, small) = if self.size[a] >= self.size[b] {
            (a, b)
        } else {
            (b, a)
        };
        self.parent[small] = big;
        self.offset[small] = self.total[small] - self.total[big];
        self.size[big] += self.size[small];
        self.until[big] = self.until[big].max(self.until[small]);
        big
    }
}

/// Reads the column record of a span whose O(1) checks passed. Anything that does not fit is
/// `None`. The full header is expanded only once the record is otherwise accepted.
fn candidate(
    block: &[u8],
    span: &Span,
    spans: &mut Spans,
    base: usize,
    budget: usize,
) -> Option<Candidate> {
    let expanded = span.expanded?;
    if expanded < MIN_HEADER as u64 || expanded > opju_tree::MAX_EXPANDED as u64 {
        return None;
    }
    let head = spans.prefix(block, span.start, span.end, MIN_HEADER);
    let name_of = |header: Vec<u8>| -> Option<(String, usize)> {
        let rec = DatasetRec {
            header: Record::new(header),
            data: Record::new(Vec::new()),
            mask: Record::new(Vec::new()),
        };
        let info = ds_info(&rec, CodePage::default()).ok()?;
        Some((info.name, info.valuesize))
    };
    let rows = u32::from_le_bytes(head[ROWS_OFF..ROWS_OFF + 4].try_into().ok()?);
    if name_of(head)?.0.is_empty() {
        return None;
    }
    let (blob_start, blob_len, data) = if block[span.end] == 0 {
        // No length is announced: only a blob that decodes by a known layout counts.
        let after = span.end + 1;
        let (cells, used) = blob::decode(&block[after..], rows, budget).ok()?;
        (after, used, Ok(cells))
    } else {
        // The trailer, its length and the blob's `ce fa` were checked by `span_at`.
        let after = span.end + 2 + TRAILER_LEN;
        let t = &block[span.end + 1..after - 1];
        let len = u64::from_le_bytes(t[8..16].try_into().ok()?) as usize;
        let data = match blob::decode(&block[after..after + len], rows, budget) {
            Ok((cells, used)) if used == len => Ok(cells),
            Ok((_, used)) => Err(Skip::LengthMismatch {
                used,
                announced: len,
            }),
            Err(s) => Err(s),
        };
        (after, len, data)
    };
    // Accepted: now the whole header is expanded (its cost is the span's own bytes, which
    // the scan then steps over).
    let (header, trailer, after) = read_record(block, span.pos).ok()?;
    debug_assert_eq!(after, blob_start);
    let (name, value_size) = name_of(header.clone())?;
    let (book, column) = match name.rfind('_') {
        Some(i) => (name[..i].to_string(), name[i + 1..].to_string()),
        None => (name.clone(), String::new()),
    };
    Some(Candidate {
        end: blob_start + blob_len,
        column: OpjuColumn {
            offset: base + span.pos,
            blob_offset: base + blob_start,
            blob_len,
            header,
            trailer,
            name,
            book,
            column,
            value_size,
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

    /// The column search as it was before `Spans`: `candidate` tried at every `80`, each
    /// reading its whole token span. Kept to prove the one-pass search finds the same records.
    fn reference_columns(block: &[u8], from: usize, budget: usize) -> Vec<(usize, usize, String)> {
        fn old_candidate(block: &[u8], pos: usize, budget: usize) -> Option<(usize, String)> {
            let (header, trailer, after) = read_record(block, pos).ok()?;
            if header.len() < MIN_HEADER {
                return None;
            }
            let rows = u32::from_le_bytes(header[ROWS_OFF..ROWS_OFF + 4].try_into().ok()?);
            let end = match &trailer {
                Some(t) => {
                    if u64::from_le_bytes(t[..8].try_into().ok()?) != TRAILER_LEN as u64 {
                        return None;
                    }
                    let len = u64::from_le_bytes(t[8..16].try_into().ok()?);
                    if len < 2 || len > (block.len() - after) as u64 {
                        return None;
                    }
                    let len = len as usize;
                    if block[after + len - 2..after + len] != [0xCE, 0xFA] {
                        return None;
                    }
                    after + len
                }
                None => after + blob::decode(&block[after..], rows, budget).ok()?.1,
            };
            let rec = DatasetRec {
                header: Record::new(header),
                data: Record::new(Vec::new()),
                mask: Record::new(Vec::new()),
            };
            let info = ds_info(&rec, CodePage::default()).ok()?;
            (!info.name.is_empty()).then_some((end, info.name))
        }
        let mut out = Vec::new();
        let mut i = from;
        while i < block.len() {
            if block[i] == 0x80
                && let Some((end, name)) = old_candidate(block, i, budget)
            {
                out.push((i, end, name));
                i = end;
                continue;
            }
            i += 1;
        }
        out
    }

    /// xorshift64: deterministic bytes for the comparisons below.
    fn noise(seed: u64, n: usize, bias: &[u8]) -> Vec<u8> {
        let mut x = seed | 1;
        (0..n)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                // a third of the bytes from the bias set: the bytes the framing reacts to
                if x.is_multiple_of(3) {
                    bias[(x >> 8) as usize % bias.len()]
                } else {
                    (x >> 24) as u8
                }
            })
            .collect()
    }

    #[test]
    fn the_one_pass_search_finds_what_trying_every_position_finds() {
        let records = file_with_columns(4);
        let start = records.iter().position(|&b| b == b'P').unwrap() + 16;
        let body = &records[start + 0x30 + 5 + 5..];
        let bias = [
            0x80, 0x81, 0xBF, 0xC0, 0x00, 0x18, 0x05, 0xCE, 0xFA, 0x0A, 0x02, 0x01,
        ];
        let mut found = 0;
        for seed in 1..400u64 {
            let mut block = vec![0x30, 0, 0, 0, b'\n'];
            block.extend_from_slice(&[0u8; 0x30]);
            block.extend_from_slice(&[b'\n', 0, 0, 0, 0, b'\n']);
            let from = block.len();
            let mut b = noise(seed, 3000 + (seed as usize % 7) * 500, &bias);
            // real records inside the noise, some of them with a byte changed
            let at = (seed as usize * 37) % 2000;
            b.splice(at..at, body.iter().copied());
            if seed % 4 == 0 {
                let k = at + (seed as usize % body.len());
                b[k] ^= 0x80;
            }
            block.extend_from_slice(&b);
            let want = reference_columns(&block, from, blob::MAX_FILE_BYTES);
            let mut file = b"CPYUA 4.3551 171\n".to_vec();
            file.extend([2, b'a', b'b', b'\n']);
            file.extend_from_slice(PREVIEW_TAG);
            file.extend_from_slice(&(block.len() as u64).to_le_bytes());
            let base = file.len();
            file.extend_from_slice(&block);
            let o = Opju::parse(&file).unwrap();
            let got: Vec<_> = o
                .columns()
                .iter()
                .map(|c| {
                    (
                        c.offset - base,
                        c.blob_offset - base + c.blob_len,
                        c.name.clone(),
                    )
                })
                .collect();
            assert_eq!(got, want, "seed {seed}");
            found += got.len();
        }
        assert!(found > 400, "the comparison saw real records: {found}");
    }

    #[test]
    fn a_block_of_span_lookalikes_reads_in_one_pass() {
        // `80 <LL> ... bf 00 05`: every `80` passes the O(1) checks and claims a span that
        // reaches far ahead. Tried one at a time this took time quadratic in the block.
        let n = 1 << 20;
        let mut block = vec![0x30, 0, 0, 0, b'\n'];
        block.extend_from_slice(&[0u8; 0x30]);
        block.extend_from_slice(&[b'\n', 0, 0, 0, 0, b'\n']);
        while block.len() < n {
            // LL = 16382 (`fe 7f`), so each span ends on a `bf` followed by `00 05`
            block.extend_from_slice(&[0x80, 0xFE, 0x7F, 0x01, 0xBF, 0x00, 0x05]);
        }
        let spans = Spans::of(&block, 0x30 + 11);
        assert!(spans.found.len() > 140_000, "{}", spans.found.len());
        let mut file = b"CPYUA 4.3551 171\n".to_vec();
        file.extend([2, b'a', b'b', b'\n']);
        file.extend_from_slice(PREVIEW_TAG);
        file.extend_from_slice(&(block.len() as u64).to_le_bytes());
        file.extend_from_slice(&block);
        let t = exodus_model::host::Instant::now();
        let o = Opju::parse(&file).unwrap();
        assert!(o.columns().is_empty());
        assert_eq!(o.to_bytes(), file);
        // One pass over a MiB; the per-position search needed minutes in debug builds.
        assert!(t.elapsed().as_secs() < 20, "{:?}", t.elapsed());
    }

    #[test]
    fn zero_runs_are_found_from_any_byte_and_scanned_once() {
        let mut block = vec![1u8; 10];
        block.extend([0; 50]);
        block.push(7);
        block.extend([0; 5]);
        let mut s = Spans {
            found: Vec::new(),
            zero_runs: Default::default(),
        };
        assert_eq!(s.zero_run_end(&block, 40), 60);
        assert_eq!(s.zero_run_end(&block, 12), 60, "joins the run seen from 40");
        assert_eq!(s.zero_runs.len(), 1);
        assert_eq!(s.zero_run_end(&block, 59), 60);
        assert_eq!(s.zero_run_end(&block, 61), 66, "a run that ends the block");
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
