//! The record tree of an `.opj` file: every record with its exact bytes, in the order and
//! nesting the format gives them, plus whatever follows the last understood record as opaque
//! bytes. Writing the tree back reproduces the input byte for byte.
//!
//! The nesting is the documented layout (see `docs/format/opj.md`): global header, datasets,
//! windows with layers and sublists, parameters, notes, project tree, and a tail (attachments)
//! this crate does not decode.

use crate::error::{Error, ErrorKind, Result};
use crate::framing::{Framing, OpjFraming};

/// One framed record. An empty payload is the size-0 record (`<u32 0> '\n'`), which is both
/// a list terminator and an empty data block.
#[derive(Clone, Debug, Default)]
pub struct Record {
    /// Offset of the record's size field in the file it was read from (0 for new records).
    pub offset: usize,
    pub payload: Vec<u8>,
}

/// Records are equal when their bytes are; the offset only says where they were read from.
impl PartialEq for Record {
    fn eq(&self, other: &Self) -> bool {
        self.payload == other.payload
    }
}

impl Eq for Record {}

impl Record {
    pub fn new(payload: Vec<u8>) -> Self {
        Record { offset: 0, payload }
    }

    /// Offset of the first payload byte in the file it was read from.
    pub fn payload_offset(&self) -> usize {
        self.offset + 5
    }
}

/// A column, matrix sheet or function: header, data block, mask block (often empty).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatasetRec {
    pub header: Record,
    pub data: Record,
    pub mask: Record,
}

/// A curve (a plot in a graph layer, a column in a worksheet layer): header and data block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CurveRec {
    pub header: Record,
    pub data: Record,
}

/// An annotation: header, block 1, block 2 or a nested group, block 3.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnnotationRec {
    pub header: Record,
    pub block1: Record,
    pub block2: Block2,
    pub block3: Record,
}

/// The second block of an annotation, or a group of annotations in its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block2 {
    Data(Record),
    /// Block 1 is 0x5E or 0x0A bytes and block 2 announces 4 bytes: a group of annotations
    /// follows directly. `announced` is the size field as written; the 4 bytes it names are
    /// the size field of the first member and are not a record of their own.
    Group {
        announced: u32,
        members: Vec<AnnotationRec>,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayerRec {
    pub header: Record,
    pub annotations: Vec<AnnotationRec>,
    pub curves: Vec<CurveRec>,
    pub axis_breaks: Vec<Record>,
    /// Axis parameter lists for x, y and z.
    pub axis_params: [Vec<Record>; 3],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowRec {
    pub header: Record,
    pub layers: Vec<LayerRec>,
}

/// One entry of the parameter list: `name '\n' <f64 LE> '\n'`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parameter {
    pub name: Vec<u8>,
    /// The 8 value bytes as written.
    pub value: [u8; 8],
}

impl Parameter {
    pub fn value_f64(&self) -> f64 {
        f64::from_le_bytes(self.value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteRec {
    pub header: Record,
    pub label: Record,
    pub contents: Record,
}

/// A window entry in a project-tree folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeafRec {
    pub pre: Record,
    pub data: Record,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FolderRec {
    pub header: Record,
    pub name: Record,
    /// Additional property records, as many as the count that precedes them.
    pub props: Vec<Record>,
    pub files: Vec<LeafRec>,
    pub folders: Vec<FolderRec>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeRec {
    pub pre1: Record,
    pub pre2: Record,
    pub root: FolderRec,
}

/// The parsed file: every record, in file order, plus the opaque tail.
#[derive(Debug)]
pub struct RecordFile {
    pub framing: Box<dyn Framing>,
    /// First line including its `'\n'`.
    pub version_line: Vec<u8>,
    pub global: Record,
    pub datasets: Vec<DatasetRec>,
    pub windows: Vec<WindowRec>,
    pub parameters: Vec<Parameter>,
    /// `None` when the file ends after the parameters (very old files).
    pub notes: Option<Vec<NoteRec>>,
    pub tree: Option<TreeRec>,
    /// Everything after the last understood record (attachments), byte for byte.
    pub tail: Vec<u8>,
    /// Offset where the tail starts in the file read.
    pub tail_offset: usize,
}

struct Rd<'a> {
    input: &'a [u8],
    pos: usize,
    f: &'a dyn Framing,
}

impl Rd<'_> {
    fn at_end(&self) -> bool {
        self.pos >= self.input.len()
    }

    /// `<u32> '\n'` read as a number, with no payload.
    fn count(&mut self) -> Result<(u32, usize)> {
        let at = self.pos;
        let (n, next) = self.f.read_size(self.input, at)?;
        self.pos = next;
        Ok((n, at))
    }

    /// A record; size 0 gives the empty record.
    fn record(&mut self) -> Result<Record> {
        let (size, at) = self.count()?;
        if size == 0 {
            return Ok(Record {
                offset: at,
                payload: Vec::new(),
            });
        }
        let (payload, next) = self.f.read_body(self.input, self.pos, size)?;
        self.pos = next;
        Ok(Record {
            offset: at,
            payload,
        })
    }

    /// A record, or `None` for the size-0 list terminator.
    fn item(&mut self) -> Result<Option<Record>> {
        let r = self.record()?;
        Ok(if r.payload.is_empty() { None } else { Some(r) })
    }

    /// A record that must be the size-0 mark.
    fn end_mark(&mut self, what: &str) -> Result<()> {
        let r = self.record()?;
        if r.payload.is_empty() {
            Ok(())
        } else {
            Err(Error::structure(
                r.offset,
                format!(
                    "{what}: expected an end mark, found a record of {} bytes",
                    r.payload.len()
                ),
            ))
        }
    }

    fn annotations(&mut self, depth: usize) -> Result<Vec<AnnotationRec>> {
        if depth > 256 {
            return Err(Error::structure(
                self.pos,
                "annotation groups nested deeper than 256",
            ));
        }
        let mut out = Vec::new();
        while let Some(header) = self.item()? {
            let block1 = self.record()?;
            let (size2, at2) = self.count()?;
            let group =
                (block1.payload.len() == 0x5E || block1.payload.len() == 0x0A) && size2 == 4;
            let block2 = if group {
                Block2::Group {
                    announced: size2,
                    members: self.annotations(depth + 1)?,
                }
            } else if size2 == 0 {
                Block2::Data(Record {
                    offset: at2,
                    payload: Vec::new(),
                })
            } else {
                let (payload, next) = self.f.read_body(self.input, self.pos, size2)?;
                self.pos = next;
                Block2::Data(Record {
                    offset: at2,
                    payload,
                })
            };
            let block3 = self.record()?;
            out.push(AnnotationRec {
                header,
                block1,
                block2,
                block3,
            });
        }
        Ok(out)
    }

    fn layer(&mut self, header: Record) -> Result<LayerRec> {
        let annotations = self.annotations(0)?;
        let mut curves = Vec::new();
        while let Some(header) = self.item()? {
            let data = self.record()?;
            curves.push(CurveRec { header, data });
        }
        let list = |rd: &mut Self| -> Result<Vec<Record>> {
            let mut v = Vec::new();
            while let Some(r) = rd.item()? {
                v.push(r);
            }
            Ok(v)
        };
        let axis_breaks = list(self)?;
        let x = list(self)?;
        let y = list(self)?;
        let z = list(self)?;
        Ok(LayerRec {
            header,
            annotations,
            curves,
            axis_breaks,
            axis_params: [x, y, z],
        })
    }

    /// One line up to (not including) `'\n'`; consumes the newline.
    fn line(&mut self) -> Result<Vec<u8>> {
        let rest = &self.input[self.pos.min(self.input.len())..];
        match rest.iter().position(|&b| b == b'\n') {
            Some(i) => {
                let l = rest[..i].to_vec();
                self.pos += i + 1;
                Ok(l)
            }
            None => Err(Error::new(
                self.pos,
                ErrorKind::Truncated {
                    wanted: 1,
                    available: rest.len(),
                },
            )),
        }
    }

    fn folder(&mut self, depth: usize) -> Result<FolderRec> {
        if depth > 256 {
            return Err(Error::structure(self.pos, "folders nested deeper than 256"));
        }
        let header = self.record()?;
        self.end_mark("folder header")?;
        let name = self.record()?;
        let (nprops, at) = self.count()?;
        if nprops as usize > self.input.len() {
            return Err(Error::value(
                at,
                format!("folder property count {nprops} exceeds the file"),
            ));
        }
        let mut props = Vec::new();
        for _ in 0..nprops {
            props.push(self.record()?);
        }
        let n_files = self.small_count("number of files")?;
        let mut files = Vec::new();
        for _ in 0..n_files {
            let pre = self.record()?;
            let data = self.record()?;
            self.end_mark("project leaf")?;
            files.push(LeafRec { pre, data });
        }
        let n_folders = self.small_count("number of subfolders")?;
        let mut folders = Vec::new();
        for _ in 0..n_folders {
            folders.push(self.folder(depth + 1)?);
        }
        Ok(FolderRec {
            header,
            name,
            props,
            files,
            folders,
        })
    }

    /// A record holding one little-endian u32 (a count), as the project tree writes them.
    /// Returns the number; the record itself is rebuilt on write from the number.
    fn small_count(&mut self, what: &'static str) -> Result<usize> {
        let r = self.record()?;
        if r.payload.len() != 4 {
            return Err(Error::bad_size(r.offset, what, "4", r.payload.len()));
        }
        let n =
            u32::from_le_bytes([r.payload[0], r.payload[1], r.payload[2], r.payload[3]]) as usize;
        if n > self.input.len() {
            return Err(Error::value(
                r.offset,
                format!("{what} {n} exceeds the file"),
            ));
        }
        Ok(n)
    }
}

impl RecordFile {
    /// Parses `input` with the given framing.
    pub fn parse_with(input: &[u8], framing: Box<dyn Framing>) -> Result<RecordFile> {
        let nl = input
            .iter()
            .position(|&b| b == b'\n')
            .ok_or_else(|| Error::new(0, ErrorKind::BadVersionLine("no newline".into())))?;
        let version_line = input[..=nl].to_vec();
        let mut rd = Rd {
            input,
            pos: nl + 1,
            f: framing.as_ref(),
        };
        let global = rd.record()?;
        rd.end_mark("global header")?;
        if global.payload.is_empty() {
            return Err(Error::structure(global.offset, "empty global header"));
        }

        let mut datasets = Vec::new();
        while let Some(header) = rd.item()? {
            let data = rd.record()?;
            let mask = rd.record()?;
            datasets.push(DatasetRec { header, data, mask });
        }

        let mut windows = Vec::new();
        while let Some(header) = rd.item()? {
            let mut layers = Vec::new();
            while let Some(lh) = rd.item()? {
                layers.push(rd.layer(lh)?);
            }
            windows.push(WindowRec { header, layers });
        }

        // Parameters: `name\n<f64>\n` entries, ended by a lone NUL line and a size-0 mark.
        let mut parameters = Vec::new();
        loop {
            if rd.at_end() {
                return Err(Error::new(
                    rd.pos,
                    ErrorKind::Truncated {
                        wanted: 5,
                        available: 0,
                    },
                ));
            }
            if rd.input[rd.pos] == 0 {
                let at = rd.pos;
                if rd.line()? != [0u8] {
                    return Err(Error::structure(
                        at,
                        "parameter list end mark is not a lone NUL line",
                    ));
                }
                rd.end_mark("parameter list")?;
                break;
            }
            let name = rd.line()?;
            let at = rd.pos;
            let raw = rd.input.get(at..at + 9).ok_or_else(|| {
                Error::new(
                    at,
                    ErrorKind::Truncated {
                        wanted: 9,
                        available: rd.input.len().saturating_sub(at),
                    },
                )
            })?;
            if raw[8] != b'\n' {
                return Err(Error::new(
                    at + 8,
                    ErrorKind::BadDelimiter { found: raw[8] },
                ));
            }
            let mut value = [0u8; 8];
            value.copy_from_slice(&raw[..8]);
            rd.pos += 9;
            parameters.push(Parameter { name, value });
        }

        let mut notes = None;
        let mut tree = None;
        if !rd.at_end() {
            let mut v = Vec::new();
            while let Some(header) = rd.item()? {
                let label = rd.record()?;
                let contents = rd.record()?;
                v.push(NoteRec {
                    header,
                    label,
                    contents,
                });
            }
            notes = Some(v);
            if !rd.at_end() {
                let pre1 = rd.record()?;
                let pre2 = rd.record()?;
                let root = rd.folder(0)?;
                rd.end_mark("project tree")?;
                tree = Some(TreeRec { pre1, pre2, root });
            }
        }
        let tail_offset = rd.pos;
        let tail = input[rd.pos..].to_vec();
        Ok(RecordFile {
            framing,
            version_line,
            global,
            datasets,
            windows,
            parameters,
            notes,
            tree,
            tail,
            tail_offset,
        })
    }

    /// Parses `.opj` bytes.
    pub fn parse(input: &[u8]) -> Result<RecordFile> {
        Self::parse_with(input, Box::new(OpjFraming))
    }

    /// Writes the tree back.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Wr {
            out: Vec::new(),
            f: self.framing.as_ref(),
        };
        w.out.extend_from_slice(&self.version_line);
        w.record(&self.global);
        w.end();
        for d in &self.datasets {
            w.record(&d.header);
            w.record(&d.data);
            w.record(&d.mask);
        }
        w.end();
        for win in &self.windows {
            w.record(&win.header);
            for l in &win.layers {
                w.record(&l.header);
                w.annotations(&l.annotations);
                for c in &l.curves {
                    w.record(&c.header);
                    w.record(&c.data);
                }
                w.end();
                for r in &l.axis_breaks {
                    w.record(r);
                }
                w.end();
                for list in &l.axis_params {
                    for r in list {
                        w.record(r);
                    }
                    w.end();
                }
            }
            w.end();
        }
        w.end();
        for p in &self.parameters {
            w.out.extend_from_slice(&p.name);
            w.out.push(b'\n');
            w.out.extend_from_slice(&p.value);
            w.out.push(b'\n');
        }
        w.out.extend_from_slice(b"\0\n");
        w.end();
        if let Some(notes) = &self.notes {
            for n in notes {
                w.record(&n.header);
                w.record(&n.label);
                w.record(&n.contents);
            }
            w.end();
            if let Some(t) = &self.tree {
                w.record(&t.pre1);
                w.record(&t.pre2);
                w.folder(&t.root);
                w.end();
            }
        }
        w.out.extend_from_slice(&self.tail);
        w.out
    }
}

struct Wr<'a> {
    out: Vec<u8>,
    f: &'a dyn Framing,
}

impl Wr<'_> {
    fn end(&mut self) {
        self.f.write_size(0, &mut self.out);
    }

    fn record(&mut self, r: &Record) {
        self.f.write_size(r.payload.len() as u32, &mut self.out);
        if !r.payload.is_empty() {
            self.f.write_body(&r.payload, &mut self.out);
        }
    }

    fn number(&mut self, n: usize) {
        self.record(&Record::new((n as u32).to_le_bytes().to_vec()));
    }

    fn annotations(&mut self, list: &[AnnotationRec]) {
        for a in list {
            self.record(&a.header);
            self.record(&a.block1);
            match &a.block2 {
                Block2::Data(r) => self.record(r),
                Block2::Group { announced, members } => {
                    self.f.write_size(*announced, &mut self.out);
                    self.annotations(members);
                }
            }
            self.record(&a.block3);
        }
        self.end();
    }

    fn folder(&mut self, fo: &FolderRec) {
        self.record(&fo.header);
        self.end();
        self.record(&fo.name);
        self.f.write_size(fo.props.len() as u32, &mut self.out);
        for p in &fo.props {
            self.record(p);
        }
        self.number(fo.files.len());
        for l in &fo.files {
            self.record(&l.pre);
            self.record(&l.data);
            self.end();
        }
        self.number(fo.folders.len());
        for s in &fo.folders {
            self.folder(s);
        }
    }
}
