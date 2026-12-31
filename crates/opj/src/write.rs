//! Saving edits back to `.opj` and `.opju`: edit in place, never re-serialize.
//!
//! A [`ProjectEdit`] keeps the bytes it was opened from. Every edit replaces exactly the
//! records it touches (a column's dataset header, data record and value blob; its worksheet
//! column record; its label record; the sheet's layer header) and every other byte is copied
//! as it was. Unknown records are never dropped and never re-encoded.
//!
//! Inside a changed column, each cell whose value the edit leaves as it was keeps its stored
//! form: an empty cell stays empty (not Origin's missing value), a cell formula stays a formula,
//! a text typed as `--` stays that text. Only the cells the edit changes are encoded anew.
//!
//! What an `.opju` edit has to keep consistent (`docs/format/opju.md`, "Writing"):
//!
//! * the data record of a dataset: `u64 24`, the blob length and the blob's checksum
//!   ([`encode::checksum`]); a file whose datasets have no data record keeps none;
//! * the absolute file offsets after the project tree: the `PrvwOPJU` field (the offset of the
//!   thumbnail table), every table entry (the offset of a window's PNG), and the offset in the
//!   24-byte end trailer of files that carry the search index section;
//! * the sheet's row count (layer header `0x52`) and column count (`0x2B` and `0x151`).
//!
//! Before any byte reaches a file, [`ProjectEdit::to_bytes`] reads the result back with this
//! crate's reader and refuses it when a record other than the edited ones differs, when an
//! edited record does not hold what the edit intended, or when the project the reader returns
//! is not the edited project. [`ProjectEdit::save`] writes through a temporary file in the same
//! folder, reads that file back, and only then renames it over the target.

use crate::blob::{self, Layout, Stored};
use crate::codepage::CodePage;
use crate::decode::{DS_NAME_OFF, DS_VALUESIZE_OFF, Decoded, Decoder, Warning, ds_info};
use crate::encode;
use crate::error::{Error, ErrorKind, Result};
use crate::mask;
use crate::opju::Opju;
use crate::opju_tree::{self, FolderNode, Frame, Rec, Tree};
use crate::records::{CurveRec, DatasetRec, Record, RecordFile};
use exodus_model::{
    Cell, Column, ColumnData, ColumnRef, Designation, Folder, MISSING, Mask, Project, Window,
    WindowId, Workbook, Worksheet,
};
use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

mod colformula;
mod colorder;
mod graph_edit;
pub use graph_edit::{AxisSupport, GraphAxis, has_fill_field};
mod layers;
mod newgraph;
mod newmatrix;
mod newwin;
pub use newgraph::differs as graph_differs;
pub use newwin::{NewColumn, NewSheet};
mod tree_edit;
pub use tree_edit::{
    Applied, FolderPath, TreeEdit, WindowProperties, apply_tree_edit, short_name_refusal,
    window_properties,
};

/// Dataset header: rows, first and last row of the range Origin uses (u32 each).
const ROWS: usize = 0x19;
const FIRST: usize = 0x1D;
const LAST: usize = 0x21;
/// Worksheet layer header: rows of the sheet (u32), columns (u16, twice).
const SHEET_ROWS: usize = 0x52;
const SHEET_COLS: [usize; 2] = [0x2B, 0x151];
/// Worksheet column (curve) header: dataset id (u16, from 1), designation, short name.
const CURVE_DS: usize = 0x04;
const CURVE_DESIGNATION: usize = 0x11;
const CURVE_NAME: usize = 0x12;
const CURVE_NAME_LEN: usize = 12;
use crate::decode::{CURVE_FLAGS, CURVE_SHOWN, CURVE_WIDTH};
/// Graph curves name their y and x datasets here (`graph.rs`).
const PLOT_Y: usize = 0x04;
const PLOT_X: usize = 0x23;
/// The dataset name field holds 24 bytes and a NUL.
const DS_NAME_LEN: usize = 25;
/// The end trailer of a file with a search index: this magic, an absolute offset, a length.
const INDEX_MAGIC: [u8; 8] = [0xDE, 0xFA, 0xBE, 0xFA, 0xDE, 0xFA, 0xBE, 0xFA];
/// A label longer than this is refused (the walker expands a record to at most 64 MiB; no
/// label needs a megabyte).
const MAX_LABEL: usize = 1 << 20;

/// Why the writer refuses a column label of these parts in a file of this format (`opju`), in
/// the words [`ProjectEdit::set_label`] refuses it with; `None` when it can be written. The
/// label's length in bytes is checked only when saving. Public so an editor refuses at the
/// keyboard what saving would refuse later.
pub fn label_refusal(long: &str, units: &str, comments: &str, opju: bool) -> Option<String> {
    for (what, s, lines) in [
        ("long name", long, false),
        ("units", units, false),
        ("comments", comments, true),
    ] {
        if s.contains('\0')
            || s.contains("@${")
            || (!lines && (s.contains('\n') || s.contains('\r')))
            || s.ends_with('\r')
        {
            return Some(format!(
                "{what} {s:?}: a NUL, `@${{`, a line break (outside comments) or a final CR cannot be stored"
            ));
        }
    }
    if opju {
        return None;
    }
    [
        ("long name", long),
        ("units", units),
        ("comments", comments),
    ]
    .into_iter()
    .find(|(_, s)| CodePage::default().encode(s).is_none())
    .map(|(what, s)| format!("{what} {s:?} has characters the file's code page cannot hold"))
}

/// The label as stored: long name, units and comments on lines of their own.
fn label_text(long: &str, units: &str, comments: &str) -> String {
    let mut text = long.to_string();
    if !units.is_empty() || !comments.is_empty() {
        text.push_str("\r\n");
        text.push_str(units);
    }
    if !comments.is_empty() {
        text.push_str("\r\n");
        text.push_str(comments);
    }
    text
}

/// Why the writer refuses `t` as a text cell of a file of this format (`opju`), in the words
/// [`ProjectEdit::set_values`] refuses it with; `None` when it can be written. The cell size of
/// a `.opj` column is checked only when saving. Public for the same reason as
/// [`label_refusal`].
pub fn cell_text_refusal(t: &str, opju: bool) -> Option<String> {
    if t.contains('\0') {
        return Some("a text cell holds a NUL".into());
    }
    (!opju && CodePage::default().encode(t).is_none())
        .then(|| format!("text {t:?} has characters the file's code page cannot hold"))
}

fn refuse(msg: impl Into<String>) -> Error {
    Error::new(0, ErrorKind::Edit(msg.into()))
}

fn u32_at(h: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(h.get(at..at + 4)?.try_into().ok()?))
}

fn u16_at(h: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(h.get(at..at + 2)?.try_into().ok()?))
}

/// Writes a dataset header's sampling interval (f64 0x25 the first x, 0x2D the step; 1 and 1
/// are row numbers). A header without one is left as it is when there is none to write.
pub(super) fn put_sampling(header: &mut [u8], s: Option<(f64, f64)>) -> Result<()> {
    if s.is_none() && crate::graph::sampling(header).is_none() {
        return Ok(());
    }
    let (first, step) = s.unwrap_or((1.0, 1.0));
    let f = header
        .get_mut(0x25..0x35)
        .ok_or_else(|| refuse("dataset header too short for a sampling interval"))?;
    f[..8].copy_from_slice(&first.to_le_bytes());
    f[8..].copy_from_slice(&step.to_le_bytes());
    Ok(())
}

fn put_u32(h: &mut [u8], at: usize, v: u32) -> Result<()> {
    let len = h.len();
    h.get_mut(at..at + 4)
        .ok_or_else(|| refuse(format!("header of {len} bytes has no field at 0x{at:x}")))?
        .copy_from_slice(&v.to_le_bytes());
    Ok(())
}

fn put_u16(h: &mut [u8], at: usize, v: u16) -> Result<()> {
    let len = h.len();
    h.get_mut(at..at + 2)
        .ok_or_else(|| refuse(format!("header of {len} bytes has no field at 0x{at:x}")))?
        .copy_from_slice(&v.to_le_bytes());
    Ok(())
}

fn designation_code(d: Designation) -> u8 {
    match d {
        Designation::Y => 0,
        Designation::Disregard => 1,
        Designation::YError => 2,
        Designation::X => 3,
        Designation::Label => 4,
        Designation::Z => 5,
        Designation::XError => 6,
    }
}

/// A cell as the model holds it: a number (Origin's missing value is one number among
/// others), a text, or an empty cell (an empty text is an empty cell). The missing value and
/// an empty cell are different cells: see [`same_cell`] for the one place they meet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Canon<'a> {
    Value(u64),
    Text(&'a str),
    Empty,
}

fn data_len(d: &ColumnData) -> usize {
    match d {
        ColumnData::Numeric(v) => v.len(),
        ColumnData::Text(v) => v.len(),
        ColumnData::Mixed(v) => v.len(),
    }
}

fn canon_text(s: &str) -> Canon<'_> {
    if s.is_empty() {
        Canon::Empty
    } else {
        Canon::Text(s)
    }
}

fn canon(d: &ColumnData, i: usize) -> Canon<'_> {
    match d {
        ColumnData::Numeric(v) => Canon::Value(v[i].to_bits()),
        ColumnData::Text(v) => canon_text(&v[i]),
        // In a mixed column an empty text is not an empty cell: Origin stores only the
        // empty cell, and the reader reads it back as one.
        ColumnData::Mixed(v) => match &v[i] {
            Cell::Number(x) => Canon::Value(x.to_bits()),
            Cell::Text(s) => Canon::Text(s),
            Cell::Empty => Canon::Empty,
        },
    }
}

/// An empty cell, an empty text or the missing value.
fn blank(c: Canon<'_>) -> bool {
    c == Canon::Empty || c == Canon::Text("") || c == Canon::Value(MISSING.to_bits())
}

/// Whether row `i` of `a` and of `b` is the same cell. Strict, with one exception: a column
/// that holds only numbers ([`ColumnData::Numeric`]) has no empty cell, its missing value
/// stands for both, and a column of only texts ([`ColumnData::Text`]) has no missing value, its
/// empty text stands for both; there an empty cell, an empty text and the missing value are
/// the same. In a mixed column, and between two mixed columns, they never are
/// (`docs/saving.md`).
fn same_cell(a: &ColumnData, b: &ColumnData, i: usize) -> bool {
    let (x, y) = (canon(a, i), canon(b, i));
    let pure = |d: &ColumnData| !matches!(d, ColumnData::Mixed(_));
    x == y || (pure(a) || pure(b)) && blank(x) && blank(y)
}

/// Whether a stored cell already is cell `i` of `data` (as [`same_cell`] compares).
fn holds(stored: &Stored, data: &ColumnData, i: usize) -> bool {
    let want = canon(data, i);
    let have = match stored {
        Stored::Num(x) => Canon::Value(x.to_bits()),
        Stored::Text(s) => canon_text(s),
        Stored::Empty => Canon::Empty,
    };
    have == want || !matches!(data, ColumnData::Mixed(_)) && blank(have) && blank(want)
}

/// The cell to store for a value the edit sets: the missing value of a number stays that
/// number (Origin shows `--`), an empty text or cell is an empty cell.
fn stored_of(d: &ColumnData, i: usize) -> Stored {
    match d {
        ColumnData::Numeric(v) => Stored::Num(v[i]),
        ColumnData::Text(v) if v[i].is_empty() => Stored::Empty,
        ColumnData::Text(v) => Stored::Text(v[i].clone()),
        ColumnData::Mixed(v) => match &v[i] {
            Cell::Number(x) => Stored::Num(*x),
            Cell::Text(s) if s.is_empty() => Stored::Empty,
            Cell::Text(s) => Stored::Text(s.clone()),
            Cell::Empty => Stored::Empty,
        },
    }
}

/// A stored cell Origin computes when it opens the project: a cell formula or a cell link.
fn is_formula(c: &Stored) -> bool {
    matches!(c, Stored::Text(s) if s.starts_with('=') || s.starts_with("cell://"))
}

/// Two columns hold the same cells (see [`same_cell`]).
fn same_cells(a: &ColumnData, b: &ColumnData) -> bool {
    data_len(a) == data_len(b) && (0..data_len(a)).all(|i| same_cell(a, b, i))
}

/// One cell of a column being edited: kept from the column as read, or set by the edit.
#[derive(Clone, Debug)]
enum Slot {
    Orig(usize),
    New(Stored),
}

/// How a column's cells are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// `.opju`, the blob layout its header names.
    Blob(Layout),
    /// `.opj`, cells of `size` bytes: `00 00 <f64>` or `01 00 <text>` padded.
    TextNumeric(usize),
    /// `.opj`, 8-byte doubles.
    Doubles,
    /// `.opj`, texts of `size` bytes.
    Texts(usize),
}

/// Which rule the header's first and last row follow, read from the column as stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Range {
    /// First and last cell holding a value (neither empty nor the missing value).
    Values,
    /// First and last cell that is not empty.
    Filled,
    /// The whole column.
    All,
    /// A range set by hand: kept, cut to the rows.
    Kept,
}

fn range_of(cells: &[Stored], rule: Range) -> Option<(u32, u32)> {
    let keep: &dyn Fn(&Stored) -> bool = match rule {
        Range::Values => &|c| match c {
            Stored::Num(v) => v.to_bits() != MISSING.to_bits(),
            Stored::Text(_) => true,
            Stored::Empty => false,
        },
        Range::Filled => &|c| !matches!(c, Stored::Empty),
        Range::All => return Some((0, cells.len() as u32)),
        Range::Kept => return None,
    };
    let first = cells.iter().position(keep).map_or(0, |i| i as u32);
    let last = cells.iter().rposition(keep).map_or(0, |i| i as u32 + 1);
    Some((first, last))
}

fn range_rule(header: &[u8], cells: &[Stored]) -> Range {
    let stored = (u32_at(header, FIRST), u32_at(header, LAST));
    for r in [Range::Values, Range::Filled, Range::All] {
        if range_of(cells, r).map(|(a, b)| (Some(a), Some(b))) == Some(stored) {
            return r;
        }
    }
    Range::Kept
}

/// A worksheet column of the file and what the edits made of it.
#[derive(Clone, Debug)]
struct Col {
    cref: ColumnRef,
    /// Dataset index (0-based) in the dataset list; new columns follow the file's datasets.
    ds: usize,
    win: usize,
    layer: usize,
    /// Index in the layer's column list; new columns follow the layer's columns.
    curve: usize,
    new: bool,
    deleted: bool,
    header: Vec<u8>,
    curve_header: Vec<u8>,
    /// The label as stored, expanded: `long \r\n units \r\n comments`, a NUL, and whatever
    /// follows; empty when the column has no label record.
    label: Vec<u8>,
    kind: Kind,
    /// The cells as stored, read when the column is first edited.
    orig: Option<Vec<Stored>>,
    /// The forms its numbers were stored in (`.opju`), read with [`Col::orig`].
    forms: blob::NumberForms,
    /// The cells after the edits; `None` while the values are untouched.
    cells: Option<Vec<Slot>>,
    range: Option<Range>,
    values_dirty: bool,
    curve_dirty: bool,
    label_dirty: bool,
    /// `.opju`: the dataset has the 24-byte data record (else `00`).
    trailer: bool,
    /// No worksheet column shows the dataset: `win`, `layer` and `curve` mean nothing.
    loose: bool,
    /// The dataset's mask block as the file has it, empty when it has none.
    mask: Vec<u8>,
    /// The masked rows were set (`ProjectEdit::set_mask`).
    mask_dirty: bool,
}

/// A worksheet layer whose header an edit changed.
#[derive(Clone, Debug)]
struct LayerEdit {
    header: Vec<u8>,
}

/// The absolute offsets after the `.opju` project tree.
#[derive(Clone, Debug)]
struct Tail {
    /// File offset of the `PrvwOPJU` field and its value (the thumbnail table's offset);
    /// `None` where the field is 0: the file has no table (no thumbnails), and the field stays 0.
    field: usize,
    table: Option<usize>,
    /// File offset of each table entry's offset field, and the entry `(offset, length)`.
    entries: Vec<(usize, u64, u64)>,
    /// File offset of the end trailer's offset field and its value, when the file ends with
    /// the search index section.
    index: Option<(usize, u64)>,
}

/// Reads the thumbnail table and the end trailer of `.opju` bytes. Every count and offset is
/// checked against the file before it is used.
fn read_tail(b: &[u8], tag: usize) -> Result<Tail> {
    let bad = |m: String| Error::structure(tag, format!("after the project tree: {m}"));
    let field = tag + 8;
    let table = u64::from_le_bytes(
        b.get(field..field + 8)
            .ok_or_else(|| bad("no PrvwOPJU field".into()))?
            .try_into()
            .expect("8 bytes"),
    );
    if table == 0 {
        // No thumbnail table: nothing after the tree points into the file but the end trailer.
        return Ok(Tail {
            field,
            table: None,
            entries: Vec::new(),
            index: end_trailer(b, &bad)?,
        });
    }
    let table = usize::try_from(table)
        .ok()
        .filter(|&t| t.checked_add(16).is_some_and(|e| e <= b.len()))
        .ok_or_else(|| bad(format!("table offset {table} outside the file")))?;
    let n = u64::from_le_bytes(b[table..table + 8].try_into().expect("8 bytes"));
    let zero = u32::from_le_bytes(b[table + 8..table + 12].try_into().expect("4 bytes"));
    let bytes = u32::from_le_bytes(b[table + 12..table + 16].try_into().expect("4 bytes"));
    // Each entry takes 16 bytes: a count the rest of the file cannot hold is refused before
    // anything is allocated.
    let left = (b.len() - table - 16) as u64 / 16;
    if n > left || zero != 0 || u64::from(bytes) != n * 16 {
        return Err(bad(format!(
            "thumbnail table head ({n}, {zero}, {bytes}) is not (n, 0, 16 n) with n at most {left}"
        )));
    }
    let mut entries = Vec::with_capacity(n as usize);
    for i in 0..n as usize {
        let at = table + 16 + 16 * i;
        let off = u64::from_le_bytes(b[at..at + 8].try_into().expect("8 bytes"));
        let len = u64::from_le_bytes(b[at + 8..at + 16].try_into().expect("8 bytes"));
        if !png_at(b, off, len) {
            return Err(bad(format!(
                "table entry {i} ({off}, {len}) is not a PNG of the file"
            )));
        }
        entries.push((at, off, len));
    }
    Ok(Tail {
        field,
        table: Some(table),
        entries,
        index: end_trailer(b, &bad)?,
    })
}

/// The end trailer of a file with the search index section: the offset field and its value.
fn end_trailer(b: &[u8], bad: &dyn Fn(String) -> Error) -> Result<Option<(usize, u64)>> {
    if b.len() < 24 || b[b.len() - 24..b.len() - 16] != INDEX_MAGIC {
        return Ok(None);
    }
    let at = b.len() - 16;
    let off = u64::from_le_bytes(b[at..at + 8].try_into().expect("8 bytes"));
    let len = u64::from_le_bytes(b[at + 8..].try_into().expect("8 bytes"));
    if off.checked_add(len) != Some(b.len() as u64) || off > b.len() as u64 {
        return Err(bad(format!(
            "end trailer names {off} + {len}, the file has {}",
            b.len()
        )));
    }
    Ok(Some((at, off)))
}

/// A PNG of `len` bytes starts at `off` and ends with its `IEND` chunk.
fn png_at(b: &[u8], off: u64, len: u64) -> bool {
    let (Ok(off), Ok(len)) = (usize::try_from(off), usize::try_from(len)) else {
        return false;
    };
    let Some(end) = off.checked_add(len).filter(|&e| e <= b.len() && len >= 20) else {
        return false;
    };
    b[off..off + 8] == *b"\x89PNG\r\n\x1a\n" && b[end - 8..end - 4] == *b"IEND"
}

/// The parsed file an edit works on.
#[derive(Debug)]
enum Backend {
    Opj(Box<RecordFile>),
    Opju(Box<Opju>, Tail),
}

/// An `.opj` or `.opju` project opened for editing. See the module documentation.
#[derive(Debug)]
pub struct ProjectEdit {
    /// Layers whose column records change places: `(window, layer, from)`.
    reorder: Vec<(usize, usize, Vec<usize>)>,
    bytes: Vec<u8>,
    backend: Backend,
    before: Decoded,
    after: Project,
    cols: Vec<Col>,
    by_ref: HashMap<ColumnRef, usize>,
    layers: HashMap<(usize, usize), LayerEdit>,
    /// Datasets in the file as read.
    n_datasets: usize,
    edited_books: HashSet<WindowId>,
    /// The file's graph records and the edits of them (`graph_edit.rs`).
    graph: graph_edit::GraphEdits,
    /// New workbooks and sheets (`newwin.rs`).
    news: newwin::News,
    /// New graphs and their folders, written after every other edit (`newgraph.rs`).
    graphs_new: Vec<(exodus_model::Graph, Vec<String>)>,
    /// New matrix windows and their folders, written last (`newmatrix.rs`).
    matrices_new: Vec<(exodus_model::MatrixBook, Vec<String>)>,
    /// The datasets of the matrix window being written.
    matrices_data: Vec<newmatrix::NewData>,
    /// Column formulas set or dropped (`colformula.rs`).
    formulas: colformula::Formulas,
    /// Layers added to and removed from graphs of the file, written after every other edit of
    /// theirs (`layers.rs`).
    layer_ops: Vec<layers::LayerOp>,
    /// Set while a new layer's legend is written ([`layers`]).
    legend_over_hidden: bool,
}

fn find_column<'a>(f: &'a Folder, c: &ColumnRef) -> Option<&'a Column> {
    f.find_column(c)
}

/// The sheet `c` names that holds column `c.column`, in the book of `c`'s id.
fn find_sheet_mut<'a>(f: &'a mut Folder, c: &ColumnRef) -> Option<&'a mut Worksheet> {
    f.find_workbook_mut(c)?
        .sheets
        .iter_mut()
        .find(|s| s.name == c.sheet && s.columns.iter().any(|x| x.name == c.column))
}

fn column_mut<'a>(p: &'a mut Project, c: &ColumnRef) -> Result<&'a mut Column> {
    find_sheet_mut(&mut p.root, c)
        .and_then(|s| s.columns.iter_mut().find(|x| x.name == c.column))
        .ok_or_else(|| refuse(format!("no column {c:?} in the project")))
}

/// The workbooks of `f` named `book`, in any case (as the file's windows are matched by name).
fn books_named<'a>(f: &'a Folder, book: &str) -> Vec<&'a Workbook> {
    f.all_windows()
        .into_iter()
        .filter_map(|w| match w {
            Window::Workbook(b) if b.name.to_lowercase() == book.to_lowercase() => Some(b),
            _ => None,
        })
        .collect()
}

/// Whether bytes are `.opju` (see `lib.rs`).
fn is_opju(bytes: &[u8]) -> bool {
    let line = &bytes[..bytes.len().min(64)];
    let line = line.split(|&b| b == b'\n').next().unwrap_or_default();
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    line.starts_with(b"CPYUA") && !line.ends_with(b"#")
}

/// Where the reader's decoder put each worksheet column: dataset index by reference.
fn column_datasets(rf: &RecordFile, cp: CodePage) -> Result<HashMap<ColumnRef, usize>> {
    let mut d = Decoder::new(rf)?;
    d.cp = cp;
    d.ds = rf
        .datasets
        .iter()
        .map(|r| ds_info(r, cp))
        .collect::<Result<Vec<_>>>()?;
    d.project()?;
    Ok(d.ds_of_col)
}

/// The worksheet columns of `bytes` whose numbers the file stores as dates: in an `.opju`,
/// blob segments of kind 3 ([`blob::NumberForms::dates`]), Origin's day numbers
/// (`24531040__09_doksuri.opju` and `24531040__10_haikui.opju` `Book1_A`). An `.opj` gives
/// none, and so does a file that cannot be read. The app shows these cells as dates.
pub fn date_columns(bytes: &[u8]) -> Vec<ColumnRef> {
    if !is_opju(bytes) {
        return Vec::new();
    }
    let Ok(o) = Opju::parse(bytes) else {
        return Vec::new();
    };
    let rf = crate::opju_project::record_file(&o);
    let Ok(ds_of_col) = column_datasets(&rf, CodePage::Utf8) else {
        return Vec::new();
    };
    let t = o.tree();
    let mut out: Vec<ColumnRef> = ds_of_col
        .into_iter()
        .filter(|(_, di)| {
            let (Some(d), Some(r)) = (t.datasets.get(*di), rf.datasets.get(*di)) else {
                return false;
            };
            let header = &r.header.payload;
            let (Ok(layout), Some(blob)) = (
                Layout::of_header(header),
                bytes.get(d.blob.0..d.blob.0 + d.blob.1),
            ) else {
                return false;
            };
            let rows = u32_at(header, ROWS).unwrap_or(0);
            blob.first() == Some(&0x05)
                && blob::decode_stored_forms(blob, rows, blob::MAX_FILE_BYTES, layout)
                    .is_ok_and(|(_, _, f)| f.dates)
        })
        .map(|(c, _)| c)
        .collect();
    out.sort_by(|a, b| (a.book_id, &a.sheet, &a.column).cmp(&(b.book_id, &b.sheet, &b.column)));
    out
}

/// The window name at 2 of a window header.
fn window_name(h: &[u8], cp: CodePage) -> String {
    cp.decode_cstr(h.get(2..27).unwrap_or_default())
}

impl ProjectEdit {
    /// Opens `.opj` or `.opju` bytes for editing. A file whose structure the writer does not
    /// fully know (a project tree the walk could not finish, an unknown table after it) opens
    /// for reading elsewhere but is refused here.
    pub fn open(bytes: Vec<u8>) -> Result<ProjectEdit> {
        // The reader and the records are two walks of the same bytes: side by side.
        let opju = is_opju(&bytes);
        let (before, records) = exodus_model::host::beside(
            || crate::read_project(&bytes),
            || opju.then(|| Opju::parse(&bytes)),
        );
        let before = before?;
        let after = before.project.clone();
        let (backend, rf, cp) = if let Some(o) = records {
            let o = o?;
            if let Some(e) = &o.tree().stopped {
                return Err(refuse(format!(
                    "the record walk stopped at {} ({e}); a file not fully understood is not written",
                    e.offset
                )));
            }
            let tail = read_tail(&bytes, o.block_tag_offset())?;
            let rf = crate::opju_project::record_file(&o);
            (Backend::Opju(Box::new(o), tail), rf, CodePage::Utf8)
        } else {
            let rf = RecordFile::parse(&bytes)?;
            let rf2 = RecordFile::parse(&bytes)?;
            (Backend::Opj(Box::new(rf2)), rf, CodePage::default())
        };
        let ds_of_col = column_datasets(&rf, cp)?;
        let n_datasets = rf.datasets.len();
        let mut cols = Vec::new();
        let mut by_ref = HashMap::new();
        // The worksheet column that shows each dataset: a curve of a window named for the
        // dataset's book.
        let mut at: HashMap<(String, usize), (usize, usize, usize)> = HashMap::new();
        for (wi, w) in rf.windows.iter().enumerate() {
            let name = window_name(&w.header.payload, cp).to_lowercase();
            for (li, l) in w.layers.iter().enumerate() {
                for (ci, c) in l.curves.iter().enumerate() {
                    if let Some(id) = u16_at(&c.header.payload, CURVE_DS) {
                        at.entry((name.clone(), usize::from(id)))
                            .or_insert((wi, li, ci));
                    }
                }
            }
        }
        let mut refs: Vec<(&ColumnRef, &usize)> = ds_of_col.iter().collect();
        refs.sort_by_key(|(_, d)| **d);
        for (cref, &di) in refs {
            if find_column(&before.project.root, cref).is_none() {
                continue;
            }
            // A dataset no worksheet column shows (a book without a window): its values can
            // change, nothing else.
            let place = at.get(&(cref.book.to_lowercase(), di + 1)).copied();
            let (win, layer, curve) = place.unwrap_or((usize::MAX, usize::MAX, usize::MAX));
            let header = rf.datasets[di].header.payload.clone();
            let (curve_header, label, kind, trailer) = match &backend {
                Backend::Opju(o, _) => {
                    let t = o.tree();
                    let kind = match Layout::of_header(&header) {
                        Ok(l) => Kind::Blob(l),
                        Err(_) => Kind::Blob(Layout::Complex),
                    };
                    let trailer = t.datasets[di].data.payload.len() == 24;
                    match place {
                        Some(_) => {
                            let c = &t.windows[win].layers[layer].curves[curve];
                            let label = match c.data.frame {
                                Frame::Empty => Vec::new(),
                                _ => opju_tree::tokens(&c.data.payload, c.data.offset)
                                    .unwrap_or_else(|_| c.data.payload.clone()),
                            };
                            (c.header.payload.clone(), label, kind, trailer)
                        }
                        None => (Vec::new(), Vec::new(), kind, trailer),
                    }
                }
                Backend::Opj(r) => {
                    let dtype = u16_at(&header, 0x16).unwrap_or(0);
                    let vs = match header.get(DS_VALUESIZE_OFF) {
                        Some(0) | None => 8,
                        Some(&v) => usize::from(v),
                    };
                    let kind = if dtype & 0x100 != 0 && vs >= 10 {
                        Kind::TextNumeric(vs)
                    } else if vs == 8 {
                        Kind::Doubles
                    } else if vs > 8 {
                        Kind::Texts(vs)
                    } else {
                        // value size 1 to 7: integers and floats, not written
                        Kind::Texts(0)
                    };
                    match place {
                        Some(_) => {
                            let c = &r.windows[win].layers[layer].curves[curve];
                            (
                                c.header.payload.clone(),
                                c.data.payload.clone(),
                                kind,
                                false,
                            )
                        }
                        None => (Vec::new(), Vec::new(), kind, false),
                    }
                }
            };
            by_ref.insert(cref.clone(), cols.len());
            cols.push(Col {
                cref: cref.clone(),
                ds: di,
                win,
                layer,
                curve,
                new: false,
                deleted: false,
                header,
                curve_header,
                label,
                kind,
                orig: None,
                forms: blob::NumberForms::default(),
                cells: None,
                range: None,
                values_dirty: false,
                curve_dirty: false,
                label_dirty: false,
                trailer,
                loose: place.is_none(),
                mask: rf.datasets[di].mask.payload.clone(),
                mask_dirty: false,
            });
        }
        let graph = graph_edit::GraphEdits {
            ds_names: rf
                .datasets
                .iter()
                .map(|r| ds_info(r, cp).map(|i| i.name))
                .collect::<Result<Vec<_>>>()?,
            windows: rf.windows,
            cp,
            ..Default::default()
        };
        Ok(ProjectEdit {
            bytes,
            backend,
            before,
            after,
            cols,
            by_ref,
            layers: HashMap::new(),
            n_datasets,
            edited_books: HashSet::new(),
            graph,
            news: newwin::News::default(),
            graphs_new: Vec::new(),
            matrices_new: Vec::new(),
            matrices_data: Vec::new(),
            formulas: colformula::Formulas::new(),
            layer_ops: Vec::new(),
            legend_over_hidden: false,
            reorder: Vec::new(),
        })
    }

    /// The project as the edits made it: what the written file reads back as.
    pub fn project(&self) -> &Project {
        &self.after
    }

    /// The project and warnings as read, before any edit.
    pub fn original(&self) -> &Decoded {
        &self.before
    }

    /// The id of the one workbook named `book` (in any case). A project may hold two workbooks
    /// of one name (12 corpus files, `10715905__Fig2b.opju` has two `Book1`): a name they share
    /// cannot tell which is meant, and is refused. Edits name books by id
    /// ([`exodus_model::WindowId`]); this is for callers that only know a name.
    pub fn book_named(&self, book: &str) -> Result<WindowId> {
        match books_named(&self.before.project.root, book)[..] {
            [b] => Ok(b.id),
            [] => Err(refuse(format!("no workbook {book:?}"))),
            ref all => Err(refuse(format!(
                "the file has {} workbooks named {book:?}; which one is meant cannot be told from the name, so the edit is not written",
                all.len()
            ))),
        }
    }

    /// `c` with its book's id: as given, or the one book of its name when it has none.
    fn with_id(&self, c: &ColumnRef) -> Result<ColumnRef> {
        if !c.book_id.is_none() {
            return Ok(c.clone());
        }
        Ok(ColumnRef {
            book_id: self.book_named(&c.book)?,
            ..c.clone()
        })
    }

    /// The book of id `book` as read, and that the sheet (and column, when given) it names is
    /// one place in it: a book holding two sheets of one name is refused, as the edit could
    /// reach the other.
    fn sheet_of(&self, book: WindowId, sheet: &str, column: Option<&str>) -> Result<String> {
        let b = match self.before.project.root.window(book) {
            Some(Window::Workbook(b)) => b,
            _ => return Err(refuse(format!("no workbook with id {}", book.0))),
        };
        let n = b
            .sheets
            .iter()
            .filter(|s| {
                s.name == sheet && column.is_none_or(|c| s.columns.iter().any(|x| x.name == c))
            })
            .count();
        if n > 1 {
            return Err(refuse(format!(
                "workbook {:?} has {n} sheets named {sheet:?}; which one is meant cannot be told from the names, so the edit is not written",
                b.name
            )));
        }
        Ok(b.name.clone())
    }

    fn col(&self, c: &ColumnRef) -> Result<usize> {
        let c = &self.with_id(c)?;
        // A column the edit added is not in the project as read.
        if !self.by_ref.get(c).is_some_and(|&i| self.cols[i].new) {
            self.sheet_of(c.book_id, &c.sheet, Some(&c.column))?;
        }
        let i = *self.by_ref.get(c).ok_or_else(|| {
            refuse(format!(
                "no worksheet column {:?} in sheet {:?} of workbook {:?}",
                c.column, c.sheet, c.book
            ))
        })?;
        if self.cols[i].deleted {
            return Err(refuse(format!("column {c:?} was deleted")));
        }
        Ok(i)
    }

    /// Whether `c` is a worksheet column with its own record: every edit applies to it. A
    /// column of a book without a window has only its values (and is a book of its own, apart
    /// from a worksheet of the same name).
    pub fn has_column_record(&self, c: &ColumnRef) -> bool {
        self.with_id(c).is_ok_and(|c| {
            self.by_ref
                .get(&c)
                .is_some_and(|&i| !self.cols[i].loose && !self.cols[i].deleted)
        })
    }

    /// [`ProjectEdit::col`] for edits that need the worksheet column record.
    fn placed(&self, c: &ColumnRef) -> Result<usize> {
        let i = self.col(c)?;
        if self.cols[i].loose {
            return Err(refuse(format!(
                "column {:?} of {:?} has no worksheet window in the file, only its values; only they can change",
                c.column, c.book
            )));
        }
        Ok(i)
    }

    fn has_index(&self) -> bool {
        matches!(&self.backend, Backend::Opju(_, t) if t.index.is_some())
    }

    /// Text edits are refused in a file with the search index section: it lists names, labels
    /// and units (`23931668__XRD_Diffraction_Pattern_Default_Template.opju`), and how Origin
    /// rebuilds it is not known.
    fn check_text_allowed(&self, what: &str) -> Result<()> {
        if self.has_index() {
            return Err(refuse(format!(
                "{what}: this file ends with a search index of its names and labels, which the writer cannot update"
            )));
        }
        Ok(())
    }

    /// The cells of a column as stored.
    fn load(&mut self, i: usize) -> Result<()> {
        if self.cols[i].orig.is_some() {
            return Ok(());
        }
        let (cells, forms) = self.stored_cells_forms(&self.cols[i])?;
        let col = &mut self.cols[i];
        col.forms = forms;
        col.range = Some(range_rule(&col.header, &cells));
        col.cells = Some((0..cells.len()).map(Slot::Orig).collect());
        col.orig = Some(cells);
        Ok(())
    }

    /// The cells of a column as the file stores them.
    fn stored_cells(&self, col: &Col) -> Result<Vec<Stored>> {
        self.stored_cells_forms(col).map(|(c, _)| c)
    }

    /// [`Self::stored_cells`], and the forms of its numbers.
    fn stored_cells_forms(&self, col: &Col) -> Result<(Vec<Stored>, blob::NumberForms)> {
        let rows = u32_at(&col.header, ROWS).unwrap_or(0);
        let mut forms = blob::NumberForms::default();
        let cells = match (&self.backend, col.kind) {
            (Backend::Opju(o, _), Kind::Blob(layout)) => {
                let d = &o.tree().datasets[col.ds];
                let (at, len) = d.blob;
                let blob = &self.bytes[at..at + len];
                if blob.first() == Some(&0x04) {
                    return Err(refuse(format!(
                        "column {:?} keeps its texts in a string set (codec 04), which the writer does not write",
                        col.cref
                    )));
                }
                if layout == Layout::Complex {
                    return Err(refuse(format!(
                        "column {:?} has a layout the writer does not write",
                        col.cref
                    )));
                }
                let (cells, used, f) =
                    blob::decode_stored_forms(blob, rows, blob::MAX_FILE_BYTES, layout).map_err(
                        |s| refuse(format!("column {:?}: values not decoded: {s}", col.cref)),
                    )?;
                forms = f;
                if used != len {
                    return Err(refuse(format!(
                        "column {:?}: blob of {len} bytes, layout ends at {used}",
                        col.cref
                    )));
                }
                cells
            }
            (Backend::Opj(rf), kind) => {
                let d = &rf.datasets[col.ds].data.payload;
                let size = match kind {
                    Kind::TextNumeric(s) | Kind::Texts(s) => s,
                    Kind::Doubles => 8,
                    Kind::Blob(_) => 0,
                };
                if size == 0 || !d.len().is_multiple_of(size) {
                    return Err(refuse(format!(
                        "column {:?} is stored in a cell layout the writer does not write",
                        col.cref
                    )));
                }
                let cp = CodePage::default();
                d.chunks(size)
                    .map(|c| match kind {
                        Kind::Doubles => {
                            Stored::Num(f64::from_le_bytes(c.try_into().expect("8 bytes")))
                        }
                        Kind::TextNumeric(_) if c[0] == 1 => {
                            let s = crate::decode::decode_text_cstr(cp, &c[2..]);
                            if s.is_empty() {
                                Stored::Empty
                            } else {
                                Stored::Text(s)
                            }
                        }
                        Kind::TextNumeric(_) => {
                            Stored::Num(f64::from_le_bytes(c[2..10].try_into().expect("8 bytes")))
                        }
                        _ => {
                            let s = crate::decode::decode_text_cstr(cp, c);
                            if s.is_empty() {
                                Stored::Empty
                            } else {
                                Stored::Text(s)
                            }
                        }
                    })
                    .collect()
            }
            _ => return Err(refuse("column kind does not match the file")),
        };
        Ok((cells, forms))
    }

    /// Replaces a worksheet column's values. Cells whose value stays the same keep their
    /// stored form; a changed cell is stored as the model gives it (a number, the missing
    /// value, a text, or an empty cell for an empty text). The column may get longer or
    /// shorter; the sheet's row count grows with it.
    ///
    /// Refused: a cell formula or link that would change or go, a text in a column whose
    /// layout holds numbers only (or a number in one of texts), more rows than the reader
    /// reads ([`blob::MAX_ROWS`]), a text the file's code page cannot write.
    pub fn set_values(&mut self, c: &ColumnRef, data: &ColumnData) -> Result<()> {
        let c = &self.with_id(c)?;
        let i = self.col(c)?;
        self.load(i)?;
        let n = data_len(data);
        if n as u64 > blob::MAX_ROWS {
            return Err(refuse(format!(
                "{n} rows; the reader reads at most {}",
                blob::MAX_ROWS
            )));
        }
        let cur = find_column(&self.after.root, c)
            .ok_or_else(|| refuse(format!("no column {c:?} in the project")))?
            .data
            .clone();
        let has_text = (0..n).any(|k| matches!(canon(data, k), Canon::Text(_)));
        if has_text {
            self.check_text_allowed("a text cell")?;
        }
        let col = &self.cols[i];
        let orig = col.orig.as_ref().expect("loaded");
        let slots = col.cells.as_ref().expect("loaded");
        let resolve = |s: &Slot| -> Stored {
            match s {
                Slot::Orig(k) => orig[*k].clone(),
                Slot::New(x) => x.clone(),
            }
        };
        let cur_n = data_len(&cur);
        let mut out = Vec::with_capacity(n);
        for k in 0..n {
            let old = slots.get(k).filter(|_| k < cur_n);
            // A cell keeps its stored form only when that form already is the cell the edit
            // sets: a missing value never stays an empty cell, nor the reverse.
            if let Some(o) = old
                && holds(&resolve(o), data, k)
            {
                out.push(o.clone());
                continue;
            }
            if old.is_some_and(|o| is_formula(&resolve(o))) {
                return Err(refuse(format!(
                    "row {} of column {c:?} is a cell formula or link; changing it is not written",
                    k + 1
                )));
            }
            let mut s = stored_of(data, k);
            match (col.kind, &s) {
                (Kind::Blob(Layout::Numbers) | Kind::Doubles, Stored::Text(_)) => {
                    return Err(refuse(format!(
                        "column {c:?} is stored as numbers only; row {} is a text",
                        k + 1
                    )));
                }
                (Kind::Blob(Layout::Numbers) | Kind::Doubles, Stored::Empty) => {
                    s = Stored::Num(MISSING);
                }
                (Kind::Blob(Layout::Texts) | Kind::Texts(_), Stored::Num(v)) => {
                    if v.to_bits() != MISSING.to_bits() {
                        return Err(refuse(format!(
                            "column {c:?} is stored as texts only; row {} is a number",
                            k + 1
                        )));
                    }
                    s = Stored::Empty;
                }
                _ => {}
            }
            if let Stored::Text(t) = &s {
                self.check_cell_text(col, t)?;
            }
            out.push(Slot::New(s));
        }
        for (k, slot) in slots.iter().enumerate().take(cur_n).skip(n) {
            if is_formula(&resolve(slot)) {
                return Err(refuse(format!(
                    "row {} of column {c:?} is a cell formula or link; removing it is not written",
                    k + 1
                )));
            }
        }
        let col = &mut self.cols[i];
        col.cells = Some(out);
        col.values_dirty = true;
        self.edited_books.insert(c.book_id);
        // The model: kept cells keep the value they had, set cells the value given.
        let mut cells: Vec<Cell> = Vec::with_capacity(n);
        for k in 0..n {
            let kept = k < cur_n && same_cell(&cur, data, k);
            let src = if kept && !matches!(data, ColumnData::Mixed(_)) {
                &cur
            } else {
                data
            };
            // An empty text is stored as the empty cell, so the model holds that.
            cells.push(match src {
                ColumnData::Numeric(v) => Cell::Number(v[k]),
                ColumnData::Text(v) if v[k].is_empty() => Cell::Empty,
                ColumnData::Text(v) => Cell::Text(v[k].clone()),
                ColumnData::Mixed(v) => match &v[k] {
                    Cell::Text(s) if s.is_empty() => Cell::Empty,
                    c => c.clone(),
                },
            });
        }
        let data = normalize(cells);
        let m = column_mut(&mut self.after, c)?;
        m.data = data;
        m.mask.truncate(n);
        self.grow_sheet(i, n)
    }

    fn check_cell_text(&self, col: &Col, t: &str) -> Result<()> {
        let opj = matches!(col.kind, Kind::TextNumeric(_) | Kind::Texts(_));
        if let Some(why) = cell_text_refusal(t, !opj) {
            return Err(refuse(why));
        }
        match col.kind {
            Kind::TextNumeric(size) | Kind::Texts(size) => {
                let room = if matches!(col.kind, Kind::TextNumeric(_)) {
                    size - 2
                } else {
                    size
                };
                let b = CodePage::default()
                    .encode(t)
                    .expect("checked by cell_text_refusal");
                if b.len() > room {
                    return Err(refuse(format!(
                        "text {t:?} takes {} bytes; cells of column {:?} hold {room}",
                        b.len(),
                        col.cref
                    )));
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Raises the sheet's row count to `rows` when it is lower.
    fn grow_sheet(&mut self, i: usize, rows: usize) -> Result<()> {
        if self.cols[i].loose {
            return Ok(());
        }
        let (win, layer) = (self.cols[i].win, self.cols[i].layer);
        let mut h = self.layer_header(win, layer);
        let cur = u32_at(&h, SHEET_ROWS).ok_or_else(|| refuse("layer header too short"))?;
        if (rows as u64) > u64::from(cur) {
            put_u32(&mut h, SHEET_ROWS, rows as u32)?;
            self.layers.insert((win, layer), LayerEdit { header: h });
        }
        Ok(())
    }

    fn layer_header(&self, win: usize, layer: usize) -> Vec<u8> {
        if let Some(l) = self.layers.get(&(win, layer)) {
            return l.header.clone();
        }
        match &self.backend {
            Backend::Opju(o, _) => o.tree().windows[win].layers[layer].header.payload.clone(),
            Backend::Opj(rf) => rf.windows[win].layers[layer].header.payload.clone(),
        }
    }

    /// Why the rows of a sheet cannot change their order: something else names them by number.
    /// (Cell formulas and links in the sheet itself are for the caller to see.)
    pub fn row_order_refusal(&self, book: WindowId, sheet: &str) -> Option<&'static str> {
        if self
            .before
            .referenced
            .contains(&(book, sheet.to_lowercase()))
        {
            return Some(
                "cell formulas or links of another sheet read rows of this sheet by number",
            );
        }
        let labelled = self.sheet_cols(book, sheet).into_iter().any(|i| {
            let ds = self.cols[i].ds;
            self.before.point_values.keys().any(|&(d, _)| d == ds)
        });
        labelled.then_some("a graph has a point label on a row of this sheet, by row number")
    }

    /// The column's designation (X, Y, error, label, ...).
    pub fn set_designation(&mut self, c: &ColumnRef, d: Designation) -> Result<()> {
        let c = &self.with_id(c)?;
        let i = self.placed(c)?;
        let col = &mut self.cols[i];
        *col.curve_header
            .get_mut(CURVE_DESIGNATION)
            .ok_or_else(|| refuse("column header too short"))? = designation_code(d);
        col.curve_dirty = true;
        self.edited_books.insert(c.book_id);
        column_mut(&mut self.after, c)?.designation = d;
        Ok(())
    }

    /// The width of the column in its worksheet, in the stored unit (screen pixels of the
    /// saving machine); `0` stores none.
    pub fn set_column_width(&mut self, c: &ColumnRef, width: u16) -> Result<()> {
        let c = &self.with_id(c)?;
        let i = self.placed(c)?;
        let col = &mut self.cols[i];
        col.curve_header
            .get_mut(CURVE_WIDTH..CURVE_WIDTH + 2)
            .ok_or_else(|| refuse("column header too short to hold a width"))?
            .copy_from_slice(&width.to_le_bytes());
        col.curve_dirty = true;
        self.edited_books.insert(c.book_id);
        column_mut(&mut self.after, c)?.width = width;
        Ok(())
    }

    /// The column's long name, units and comments, each as given (`None` keeps it).
    pub fn set_label(
        &mut self,
        c: &ColumnRef,
        long_name: Option<&str>,
        units: Option<&str>,
        comments: Option<&str>,
    ) -> Result<()> {
        self.check_text_allowed("a label")?;
        let c = &self.with_id(c)?;
        let i = self.placed(c)?;
        let m = find_column(&self.after.root, c)
            .ok_or_else(|| refuse(format!("no column {c:?} in the project")))?;
        let long = long_name.unwrap_or(&m.long_name).to_string();
        let units = units.unwrap_or(&m.units).to_string();
        let comments = comments.unwrap_or(&m.comments).to_string();
        let opju = matches!(self.backend, Backend::Opju(..));
        if let Some(why) = label_refusal(&long, &units, &comments, opju) {
            return Err(refuse(why));
        }
        let text = label_text(&long, &units, &comments);
        let mut bytes = if opju {
            text.into_bytes()
        } else {
            CodePage::default()
                .encode(&text)
                .expect("checked by label_refusal")
        };
        let col = &self.cols[i];
        let old = &col.label;
        let cut = old.iter().position(|&b| b == 0).unwrap_or(old.len()).min(
            old.windows(3)
                .position(|w| w == b"@${")
                .unwrap_or(old.len()),
        );
        let suffix = &old[cut..];
        if suffix.is_empty() && !bytes.is_empty() && opju {
            bytes.push(0);
        } else {
            bytes.extend_from_slice(suffix);
        }
        if bytes == [0] {
            bytes.clear();
        }
        if opju && bytes.len() > MAX_LABEL {
            return Err(refuse(format!(
                "label of {} bytes; at most {MAX_LABEL} are written",
                bytes.len()
            )));
        }
        let col = &mut self.cols[i];
        col.label = bytes;
        col.label_dirty = true;
        self.edited_books.insert(c.book_id);
        let m = column_mut(&mut self.after, c)?;
        m.long_name = long;
        m.units = units;
        m.comments = comments;
        Ok(())
    }

    fn sheet_cols(&self, book: WindowId, sheet: &str) -> Vec<usize> {
        let mut v: Vec<usize> = self
            .cols
            .iter()
            .enumerate()
            .filter(|(_, c)| {
                !c.deleted && !c.loose && c.cref.book_id == book && c.cref.sheet == sheet
            })
            .map(|(i, _)| i)
            .collect();
        v.sort_by_key(|&i| self.cols[i].curve);
        v
    }

    /// Takes rows `at..at + remove` out of every column of a sheet that reaches row `at` and
    /// puts `insert` empty rows in their place. Every other cell keeps its stored form.
    fn reshape(
        &mut self,
        book_id: WindowId,
        sheet: &str,
        at: usize,
        remove: usize,
        insert: usize,
    ) -> Result<()> {
        let book = &self.sheet_of(book_id, sheet, None)?;
        let idx = self.sheet_cols(book_id, sheet);
        if idx.is_empty() {
            return Err(refuse(format!(
                "no sheet {sheet:?} with columns in workbook {book:?}"
            )));
        }
        let longest = idx
            .iter()
            .filter_map(|&i| find_column(&self.after.root, &self.cols[i].cref))
            .map(|c| data_len(&c.data))
            .max()
            .unwrap_or(0);
        if (longest - remove.min(longest)).saturating_add(insert) as u64 > blob::MAX_ROWS {
            return Err(refuse(format!(
                "more than {} rows; the reader reads no more",
                blob::MAX_ROWS
            )));
        }
        // Formulas refer to rows: moving them is refused, in the sheet that holds them and in a
        // sheet they read by name.
        let lower = sheet.to_lowercase();
        if self.before.referenced.contains(&(book_id, lower)) {
            return Err(refuse(format!(
                "sheet {sheet:?} of workbook {book:?} is read by cell formulas or links of another sheet, which name its rows; rows are not inserted or deleted"
            )));
        }
        for &i in &idx {
            self.load(i)?;
            let col = &self.cols[i];
            let orig = col.orig.as_ref().expect("loaded");
            let any = col.cells.as_ref().expect("loaded").iter().any(|s| match s {
                Slot::Orig(k) => is_formula(&orig[*k]),
                Slot::New(x) => is_formula(x),
            });
            if any {
                return Err(refuse(format!(
                    "column {:?} holds cell formulas or links, which refer to rows; rows are not inserted or deleted",
                    col.cref
                )));
            }
        }
        for i in idx {
            let cref = self.cols[i].cref.clone();
            let m = column_mut(&mut self.after, &cref)?;
            let n = data_len(&m.data);
            if n < at || (n == at && insert == 0) {
                continue;
            }
            let cut = remove.min(n - at);
            let mut cells = cells_of(&m.data);
            cells.splice(at..at + cut, std::iter::repeat_n(Cell::Empty, insert));
            if !m.mask.is_empty() {
                let moved = m.mask.rows().iter().filter_map(|&r| {
                    let r = r as usize;
                    if r < at {
                        u32::try_from(r).ok()
                    } else if r < at + cut {
                        None
                    } else {
                        u32::try_from(r - cut + insert).ok()
                    }
                });
                m.mask = Mask::new(moved.collect());
            }
            m.data = normalize(cells);
            let col = &mut self.cols[i];
            let empty = match col.kind {
                Kind::Blob(Layout::Numbers) | Kind::Doubles => Stored::Num(MISSING),
                _ => Stored::Empty,
            };
            let slots = col.cells.as_mut().expect("loaded");
            slots.splice(at..at + cut, std::iter::repeat_n(Slot::New(empty), insert));
            col.values_dirty = true;
        }
        self.edited_books.insert(book_id);
        Ok(())
    }

    /// Sets the sheet's own row count (layer header `0x52`).
    fn set_sheet_rows(&mut self, book: WindowId, sheet: &str, rows: usize) -> Result<()> {
        let idx = self.sheet_cols(book, sheet);
        let &first = idx
            .first()
            .ok_or_else(|| refuse(format!("no sheet {sheet:?} in workbook {}", book.0)))?;
        let (win, layer) = (self.cols[first].win, self.cols[first].layer);
        let mut h = self.layer_header(win, layer);
        put_u32(
            &mut h,
            SHEET_ROWS,
            u32::try_from(rows).map_err(|_| refuse("row count over u32"))?,
        )?;
        self.layers.insert((win, layer), LayerEdit { header: h });
        Ok(())
    }

    fn sheet_rows(&self, book: WindowId, sheet: &str) -> usize {
        let idx = self.sheet_cols(book, sheet);
        idx.first().map_or(0, |&i| {
            let c = &self.cols[i];
            u32_at(&self.layer_header(c.win, c.layer), SHEET_ROWS).unwrap_or(0) as usize
        })
    }

    /// Sets the number of rows of every column of a sheet: longer columns are cut, shorter
    /// ones get empty cells. The sheet's row count becomes `rows`.
    pub fn set_rows(&mut self, book: WindowId, sheet: &str, rows: usize) -> Result<()> {
        self.sheet_of(book, sheet, None)?;
        let idx = self.sheet_cols(book, sheet);
        for i in idx {
            let cref = self.cols[i].cref.clone();
            let n = find_column(&self.after.root, &cref).map_or(0, |c| data_len(&c.data));
            if n > rows {
                self.reshape_one(i, rows, n - rows, 0)?;
            } else if n < rows {
                self.reshape_one(i, n, 0, rows - n)?;
            }
        }
        self.set_sheet_rows(book, sheet, rows)
    }

    fn reshape_one(&mut self, i: usize, at: usize, remove: usize, insert: usize) -> Result<()> {
        // reshape works on a whole sheet; for one column, run it on a sheet of that column
        let keep: Vec<bool> = self.cols.iter().map(|c| c.deleted).collect();
        let (book, sheet) = (self.cols[i].cref.book_id, self.cols[i].cref.sheet.clone());
        for (k, c) in self.cols.iter_mut().enumerate() {
            if k != i && c.cref.book_id == book && c.cref.sheet == sheet {
                c.deleted = true;
            }
        }
        let r = self.reshape(book, &sheet, at, remove, insert);
        for (c, d) in self.cols.iter_mut().zip(keep) {
            c.deleted = d;
        }
        r
    }

    /// Inserts `count` empty rows before row `at` (from 0) in every column of a sheet that
    /// reaches that row. The sheet's row count grows with them.
    pub fn insert_rows(
        &mut self,
        book: WindowId,
        sheet: &str,
        at: usize,
        count: usize,
    ) -> Result<()> {
        self.reshape(book, sheet, at, 0, count)?;
        let cur = self.sheet_rows(book, sheet);
        if cur >= at {
            self.set_sheet_rows(book, sheet, cur + count)?;
        }
        Ok(())
    }

    /// Deletes rows `at..at + count` (from 0) in every column of a sheet; the rows below move
    /// up. The sheet's row count shrinks with them.
    pub fn delete_rows(
        &mut self,
        book: WindowId,
        sheet: &str,
        at: usize,
        count: usize,
    ) -> Result<()> {
        self.reshape(book, sheet, at, count, 0)?;
        let cur = self.sheet_rows(book, sheet);
        if cur > at {
            self.set_sheet_rows(book, sheet, cur - count.min(cur - at))?;
        }
        Ok(())
    }

    /// The column `add_column` copies its records from for `data`: the sheet's last column when
    /// it is stored the way the data is, else the sheet's last such column, else the file's
    /// first, else the last column. One rule for `add_column` and `new_column_stores_numbers`.
    fn model_column(&self, idx: &[usize], last: usize, data: &ColumnData) -> usize {
        let fits = |k: Kind| match data {
            ColumnData::Numeric(_) => matches!(k, Kind::Doubles | Kind::Blob(Layout::Numbers)),
            ColumnData::Mixed(_) => matches!(k, Kind::TextNumeric(_) | Kind::Blob(Layout::Items)),
            ColumnData::Text(_) => false,
        };
        let model = |c: &Col| {
            !c.new && !c.deleted && !c.loose && !c.curve_header.is_empty() && fits(c.kind)
        };
        if fits(self.cols[last].kind) {
            last
        } else {
            idx.iter()
                .rev()
                .copied()
                .find(|&i| model(&self.cols[i]))
                .or_else(|| self.cols.iter().position(model))
                .unwrap_or(last)
        }
    }

    /// Whether a new column of numbers on `book`/`sheet` is stored as a numeric column: the file
    /// has a numeric worksheet column to copy its records from. When not (most files), `add_column`
    /// stores it as Text & Numeric, Origin's own default, and a window should make it Mixed.
    pub fn new_column_stores_numbers(&self, book: WindowId, sheet: &str) -> bool {
        let idx = self.sheet_cols(book, sheet);
        let Some(&last) = idx.last() else {
            return false;
        };
        let pick = self.model_column(&idx, last, &ColumnData::Numeric(Vec::new()));
        matches!(
            self.cols[pick].kind,
            Kind::Doubles | Kind::Blob(Layout::Numbers)
        )
    }

    /// Adds a column at the end of a sheet, built like the sheet's last column (its dataset
    /// header, data record form and column record), with no attributes of its own. Its dataset
    /// follows the file's last dataset, so no other record's dataset number changes.
    pub fn add_column(
        &mut self,
        book_id: WindowId,
        sheet: &str,
        name: &str,
        designation: Designation,
        data: &ColumnData,
    ) -> Result<ColumnRef> {
        self.check_text_allowed("a new column")?;
        let book = &self.sheet_of(book_id, sheet, None)?;
        self.refuse_in_new_window(book_id, sheet)?;
        if name.is_empty()
            || name.len() > CURVE_NAME_LEN - 1
            || !name.bytes().all(|b| b.is_ascii_alphanumeric())
        {
            return Err(refuse(format!(
                "column name {name:?}: 1 to {} ASCII letters and digits",
                CURVE_NAME_LEN - 1
            )));
        }
        if self.cols.iter().any(|c| c.deleted) {
            return Err(refuse(
                "a column was deleted in this edit; save first, then add the new one",
            ));
        }
        let idx = self.sheet_cols(book_id, sheet);
        let &last = idx.last().ok_or_else(|| {
            refuse(format!(
                "sheet {sheet:?} of {book:?} has no column to model a new one on"
            ))
        })?;
        let cref = ColumnRef {
            book: book.clone(),
            book_id,
            sheet: sheet.into(),
            column: name.into(),
        };
        if idx
            .iter()
            .any(|&i| self.cols[i].cref.column.eq_ignore_ascii_case(name))
        {
            return Err(refuse(format!(
                "sheet {sheet:?} already has a column {name:?}"
            )));
        }
        // The sheet's last column places the new one; its records are copied from a column
        // stored the way the data is, as Origin makes a new numeric column numeric: the
        // sheet's last such column, else the file's, else the last column (`docs/saving.md`).
        let at_end = &self.cols[last];
        let (win, layer) = (at_end.win, at_end.layer);
        let (last_name, last_ref) = (at_end.header.clone(), at_end.cref.clone());
        let pick = self.model_column(&idx, last, data);
        let t = self.cols[pick].clone();
        if matches!(t.kind, Kind::Blob(Layout::Complex) | Kind::Texts(0)) {
            return Err(refuse(
                "the sheet's last column has a layout the writer does not write",
            ));
        }
        // Dataset name: the sheet's last column's, with this column's name (`Book1_C@2`).
        let tname = CodePage::Utf8.decode_cstr(
            last_name
                .get(DS_NAME_OFF..DS_NAME_OFF + DS_NAME_LEN)
                .unwrap_or_default(),
        );
        let us = tname
            .rfind('_')
            .ok_or_else(|| refuse(format!("dataset name {tname:?} has no `_`")))?;
        let sheet_part = tname[us + 1..]
            .find('@')
            .map_or("", |p| &tname[us + 1 + p..]);
        let dsname = format!("{}_{name}{sheet_part}", &tname[..us]);
        if dsname.len() >= DS_NAME_LEN {
            return Err(refuse(format!(
                "dataset name {dsname:?} longer than 24 bytes"
            )));
        }
        let new_ds = self.n_datasets + self.cols.iter().filter(|c| c.new).count();
        let id = u16::try_from(new_ds + 1).map_err(|_| refuse("more than 65535 datasets"))?;
        let mut header = t.header.clone();
        let f = header
            .get_mut(DS_NAME_OFF..DS_NAME_OFF + DS_NAME_LEN)
            .ok_or_else(|| refuse("dataset header too short"))?;
        f.fill(0);
        f[..dsname.len()].copy_from_slice(dsname.as_bytes());
        // The model column's sampling interval is its own, not the new one's.
        put_sampling(&mut header, None)?;
        let mut curve_header = t.curve_header.clone();
        put_u16(&mut curve_header, CURVE_DS, id)?;
        let f = curve_header
            .get_mut(CURVE_NAME..CURVE_NAME + CURVE_NAME_LEN)
            .ok_or_else(|| refuse("column header too short"))?;
        f.fill(0);
        f[..name.len()].copy_from_slice(name.as_bytes());
        *curve_header
            .get_mut(CURVE_DESIGNATION)
            .ok_or_else(|| refuse("column header too short"))? = designation_code(designation);
        // A new column is shown, whatever the one copied from is.
        if let Some(f) = curve_header.get_mut(CURVE_FLAGS) {
            *f |= CURVE_SHOWN;
        }
        // The model column's own width: none.
        if let Some(f) = curve_header.get_mut(CURVE_WIDTH..CURVE_WIDTH + 2) {
            f.fill(0);
        }
        let curve = self
            .cols
            .iter()
            .filter(|c| c.win == win && c.layer == layer)
            .map(|c| c.curve)
            .max()
            .unwrap_or(0)
            + 1;
        let col = Col {
            cref: cref.clone(),
            ds: new_ds,
            win,
            layer,
            curve,
            new: true,
            deleted: false,
            header,
            curve_header,
            label: Vec::new(),
            kind: t.kind,
            orig: Some(Vec::new()),
            forms: blob::NumberForms::default(),
            cells: Some(Vec::new()),
            range: Some(Range::Values),
            values_dirty: true,
            curve_dirty: true,
            label_dirty: true,
            trailer: t.trailer,
            loose: false,
            mask: Vec::new(),
            mask_dirty: false,
        };
        let i = self.cols.len();
        self.forget_formula(win, layer, &col.cref.column);
        self.cols.push(col);
        self.by_ref.insert(cref.clone(), i);
        // The sheet's column count, when it counts the columns stored.
        let mut h = self.layer_header(win, layer);
        let n = idx.len();
        for at in SHEET_COLS {
            let v = u16_at(&h, at).ok_or_else(|| refuse("layer header too short"))?;
            if usize::from(v) != n {
                return Err(refuse(format!(
                    "the sheet's column count at 0x{at:x} is {v}, it stores {n} columns"
                )));
            }
            put_u16(&mut h, at, (n + 1) as u16)?;
        }
        self.layers.insert((win, layer), LayerEdit { header: h });
        let sheet_m = find_sheet_mut(&mut self.after.root, &last_ref)
            .ok_or_else(|| refuse(format!("no sheet {sheet:?} in {book:?}")))?;
        sheet_m.columns.push(Column {
            name: name.into(),
            designation,
            data: ColumnData::Numeric(Vec::new()),
            ..Column::default()
        });
        self.edited_books.insert(book_id);
        self.set_values(&cref, data)?;
        Ok(cref)
    }

    /// Gives a column this edit added the sampling interval `(first, step)` its curves run
    /// along when they have no x column.
    pub fn set_new_column_sampling(&mut self, c: &ColumnRef, s: (f64, f64)) -> Result<()> {
        let c = &self.with_id(c)?;
        let i = self.placed(c)?;
        if !self.cols[i].new {
            return Err(refuse(format!(
                "the sampling interval of column {c:?} of the file cannot be changed"
            )));
        }
        put_sampling(&mut self.cols[i].header, Some(s))?;
        if let Some(col) = find_sheet_mut(&mut self.after.root, c)
            .and_then(|s| s.columns.iter_mut().find(|x| x.name == c.column))
        {
            col.sampling = Some(s);
        }
        Ok(())
    }

    /// Deletes a column. Only the column whose dataset is the file's last one can go (deleting
    /// another would renumber every dataset after it in every plot and column record, and
    /// not every field that holds such a number is known), and only when no graph plots it.
    pub fn delete_column(&mut self, c: &ColumnRef) -> Result<()> {
        let c = &self.with_id(c)?;
        let i = self.placed(c)?;
        if self.news.has_layer(self.cols[i].win, self.cols[i].layer) {
            return Err(refuse(
                "the column is in a window or sheet this edit adds; save first, then change it",
            ));
        }
        let live = self.n_datasets + self.cols.iter().filter(|x| x.new).count();
        let last_ds = (0..live)
            .rev()
            .find(|&d| !self.cols.iter().any(|x| x.ds == d && x.deleted))
            .unwrap_or(0);
        if self.cols[i].ds != last_ds {
            return Err(refuse(format!(
                "column {c:?} is dataset {} of {live}; only the last dataset can be deleted without renumbering the others",
                self.cols[i].ds + 1
            )));
        }
        let id = (self.cols[i].ds + 1) as u16;
        // No other record may name the dataset: graph curves (y at 0x04, x at 0x23) and
        // worksheet columns (0x04). In the column's own workbook only 0x04 means a dataset.
        let book = self.cols[i].win;
        let mut users = 0;
        let mut count = |h: &[u8], in_book: bool| {
            if u16_at(h, PLOT_Y) == Some(id) {
                users += 1;
            }
            if !in_book && u16_at(h, PLOT_X) == Some(id) {
                users += 1;
            }
        };
        let windows: Vec<Vec<&[u8]>> = match &self.backend {
            Backend::Opju(o, _) => o
                .tree()
                .windows
                .iter()
                .map(|w| {
                    w.layers
                        .iter()
                        .flat_map(|l| l.curves.iter().map(|c| c.header.payload.as_slice()))
                        .collect()
                })
                .collect(),
            Backend::Opj(rf) => rf
                .windows
                .iter()
                .map(|w| {
                    w.layers
                        .iter()
                        .flat_map(|l| l.curves.iter().map(|c| c.header.payload.as_slice()))
                        .collect()
                })
                .collect(),
        };
        for (wi, curves) in windows.iter().enumerate() {
            for h in curves {
                count(h, wi == book);
            }
        }
        let own = usize::from(!self.cols[i].new);
        if users > own {
            return Err(refuse(format!(
                "column {c:?} is plotted or used elsewhere ({} references)",
                users - own
            )));
        }
        // A heatmap of cells names a block of the sheet, not each dataset.
        if let Some(graph) = heatmap_of(&self.after.root, c) {
            return Err(refuse(format!(
                "column {c:?} is part of the heatmap in {graph}"
            )));
        }
        let (win, layer) = (self.cols[i].win, self.cols[i].layer);
        let idx = self.sheet_cols(c.book_id, &c.sheet);
        let mut h = self.layer_header(win, layer);
        let n = idx.len();
        for at in SHEET_COLS {
            let v = u16_at(&h, at).ok_or_else(|| refuse("layer header too short"))?;
            if usize::from(v) != n {
                return Err(refuse(format!(
                    "the sheet's column count at 0x{at:x} is {v}, it stores {n} columns"
                )));
            }
            put_u16(&mut h, at, (n - 1) as u16)?;
        }
        self.layers.insert((win, layer), LayerEdit { header: h });
        if self.cols[i].new {
            let (win, layer) = (self.cols[i].win, self.cols[i].layer);
            self.forget_formula(win, layer, &c.column);
            self.cols.remove(i);
            self.by_ref = self
                .cols
                .iter()
                .enumerate()
                .map(|(k, x)| (x.cref.clone(), k))
                .collect();
        } else {
            let (win, layer) = (self.cols[i].win, self.cols[i].layer);
            self.forget_formula(win, layer, &c.column);
            self.cols[i].deleted = true;
        }
        let s = find_sheet_mut(&mut self.after.root, c)
            .ok_or_else(|| refuse(format!("no sheet {:?}", c.sheet)))?;
        s.columns.retain(|x| x.name != c.column);
        self.edited_books.insert(c.book_id);
        Ok(())
    }

    /// The cells of a column after the edits, as stored.
    fn final_cells(&self, col: &Col) -> Vec<Stored> {
        let orig = col.orig.as_deref().unwrap_or_default();
        col.cells
            .as_ref()
            .map(|v| {
                v.iter()
                    .map(|s| match s {
                        Slot::Orig(k) => orig[*k].clone(),
                        Slot::New(x) => x.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The dataset header after a value edit: rows, and the range by the column's rule.
    fn final_header(&self, col: &Col, cells: &[Stored]) -> Result<Vec<u8>> {
        let mut h = col.header.clone();
        let n = cells.len() as u32;
        put_u32(&mut h, ROWS, n)?;
        match range_of(cells, col.range.unwrap_or(Range::Kept)) {
            Some((a, b)) => {
                put_u32(&mut h, FIRST, a)?;
                put_u32(&mut h, LAST, b)?;
            }
            None => {
                let b = u32_at(&h, LAST).unwrap_or(0).min(n);
                let a = u32_at(&h, FIRST).unwrap_or(0).min(b);
                put_u32(&mut h, FIRST, a)?;
                put_u32(&mut h, LAST, b)?;
            }
        }
        Ok(h)
    }

    fn blob_of(&self, col: &Col, cells: &[Stored]) -> Result<Vec<u8>> {
        let f = col.forms;
        if f.dates {
            // A date column keeps its numbers in kind 3 segments; a number outside one (a kind
            // 0 segment or a single item) would come back as a plain number in Origin, and how
            // Origin stores a single date is not known.
            if f.numbers || f.singles {
                return Err(refuse(format!(
                    "column {:?} stores its numbers both as dates and as plain numbers; which form a changed cell takes is not known",
                    col.cref
                )));
            }
            let mut i = 0;
            while i < cells.len() {
                let num = matches!(cells[i], Stored::Num(_));
                let mut j = i + 1;
                while j < cells.len() && matches!(cells[j], Stored::Num(_)) == num {
                    j += 1;
                }
                if num && j - i < encode::MIN_SEGMENT {
                    return Err(refuse(format!(
                        "column {:?} is a date column: rows {}..{} would hold fewer than {} dates in a row, stored as single items, whose date form is not known",
                        col.cref,
                        i + 1,
                        j,
                        encode::MIN_SEGMENT
                    )));
                }
                i = j;
            }
            return Ok(encode::items_blob_as(cells, 3));
        }
        Ok(match col.kind {
            Kind::Blob(Layout::Numbers) => {
                let v: Vec<f64> = cells
                    .iter()
                    .map(|c| match c {
                        Stored::Num(x) => *x,
                        _ => MISSING,
                    })
                    .collect();
                encode::numbers_blob(&v)
            }
            Kind::Blob(Layout::Texts) => {
                let v: Vec<&str> = cells
                    .iter()
                    .map(|c| match c {
                        Stored::Text(s) => s.as_str(),
                        _ => "",
                    })
                    .collect();
                encode::texts_blob(&v)
            }
            _ => encode::items_blob(cells),
        })
    }

    /// The `.opj` data block of a column.
    fn opj_data(&self, col: &Col) -> Vec<u8> {
        let orig_raw: &[u8] = match &self.backend {
            Backend::Opj(rf) if !col.new => &rf.datasets[col.ds].data.payload,
            _ => &[],
        };
        let cp = CodePage::default();
        let size = match col.kind {
            Kind::TextNumeric(s) | Kind::Texts(s) => s,
            _ => 8,
        };
        let slots = col.cells.as_deref().unwrap_or_default();
        let mut out = Vec::with_capacity(slots.len() * size);
        for s in slots {
            match s {
                Slot::Orig(k) => out.extend_from_slice(&orig_raw[k * size..(k + 1) * size]),
                Slot::New(c) => {
                    let mut cell = vec![0u8; size];
                    match (col.kind, c) {
                        (Kind::Doubles, Stored::Num(v)) => cell.copy_from_slice(&v.to_le_bytes()),
                        (Kind::Doubles, _) => cell.copy_from_slice(&MISSING.to_le_bytes()),
                        (Kind::TextNumeric(_), Stored::Num(v)) => {
                            cell[2..10].copy_from_slice(&v.to_le_bytes())
                        }
                        (Kind::TextNumeric(_), Stored::Text(t)) => {
                            cell[0] = 1;
                            let b = cp.encode(t).unwrap_or_default();
                            cell[2..2 + b.len()].copy_from_slice(&b);
                        }
                        // Origin's empty cell here is an empty text (`01 00 00 ...`, 310 303
                        // cells of the corpus); `00 00 <missing value>` is the missing value.
                        (Kind::TextNumeric(_), Stored::Empty) => cell[0] = 1,
                        (_, Stored::Text(t)) => {
                            let b = cp.encode(t).unwrap_or_default();
                            cell[..b.len()].copy_from_slice(&b);
                        }
                        _ => {}
                    }
                    out.extend(cell);
                }
            }
        }
        out
    }

    /// The edited file. It is read back before it is returned: see
    /// [`ProjectEdit::verify`]. Without edits this is the input, byte for byte.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let out = self.build()?;
        self.verify(&out)
            .map_err(|e| refuse(format!("verification failed: {e}")))?;
        // Each new graph is added to the verified bytes and verified in turn.
        let mut out = out;
        for op in &self.layer_ops {
            out = op.apply(&out)?;
        }
        for (graph, folder) in &self.graphs_new {
            out = newgraph::apply(&out, graph, folder)?.0;
        }
        for (book, folder) in &self.matrices_new {
            out = newmatrix::apply(&out, book, folder)?.0;
        }
        Ok(out)
    }

    fn build(&self) -> Result<Vec<u8>> {
        match &self.backend {
            Backend::Opj(_) => Ok(self.opj_records()?.to_bytes()),
            Backend::Opju(o, tail) => self.opju_bytes(o, tail),
        }
    }

    /// The new mask block of a column whose cells or mask the edits changed, `None` when the
    /// file's stays as it is. The block holds a byte per row of the dataset header
    /// (`docs/format/mask.md`), so it follows the column's rows; a block of a form the reader
    /// does not know cannot follow them, and an edit that would need it to is refused.
    fn new_mask(&self, col: &Col, header: &[u8], cells: usize) -> Result<Option<Vec<u8>>> {
        let model = find_column(&self.after.root, &col.cref)
            .ok_or_else(|| refuse(format!("no column {:?} in the project", col.cref)))?;
        let rows = u32_at(header, ROWS)
            .map_or(cells, |r| r as usize)
            .max(cells);
        if model.mask.is_unreadable() {
            if rows + mask::HEAD != col.mask.len() {
                return Err(refuse(format!(
                    "column {:?} has a mask block of an unknown form, which cannot follow a change of its row count",
                    col.cref
                )));
            }
            return Ok(None);
        }
        let old = find_column(&self.before.project.root, &col.cref);
        let same = old.is_some_and(|c| c.mask == model.mask);
        if same && (col.mask.is_empty() || col.mask.len() == mask::HEAD + rows) {
            return Ok(None);
        }
        let out = mask::write(&col.mask, rows, cells, model.mask.rows());
        Ok((out != col.mask).then_some(out))
    }

    /// Masks exactly these rows (from 0) of a column; no rows unmasks it.
    pub fn set_mask(&mut self, c: &ColumnRef, rows: &[u32]) -> Result<()> {
        let c = &self.with_id(c)?;
        let i = self.col(c)?;
        self.load(i)?;
        let m = column_mut(&mut self.after, c)?;
        let n = data_len(&m.data);
        if m.mask.is_unreadable() {
            return Err(refuse(format!(
                "column {c:?} has a mask block of an unknown form; it is not rewritten"
            )));
        }
        let new = Mask::new(rows.to_vec());
        if new.rows().last().is_some_and(|&r| r as usize >= n) {
            return Err(refuse(format!(
                "column {c:?} has {n} rows; a row past them cannot be masked"
            )));
        }
        m.mask = new;
        self.cols[i].mask_dirty = true;
        self.edited_books.insert(c.book_id);
        Ok(())
    }

    /// The `.opj` record tree with the edits applied.
    fn opj_records(&self) -> Result<RecordFile> {
        let mut rf = RecordFile::parse(&self.bytes)?;
        self.newwin_into_opj(&mut rf)?;
        let mut new_cols: Vec<&Col> = self.cols.iter().filter(|c| c.new).collect();
        new_cols.sort_by_key(|c| c.ds);
        for col in self.cols.iter().filter(|c| !c.new && !c.deleted) {
            if col.values_dirty {
                let cells = self.final_cells(col);
                let header = self.final_header(col, &cells)?;
                let mask = self.new_mask(col, &header, cells.len())?;
                let d = &mut rf.datasets[col.ds];
                d.header.payload = header;
                d.data.payload = self.opj_data(col);
                if let Some(m) = mask {
                    d.mask.payload = m;
                }
            } else if col.mask_dirty {
                let cells = self.final_cells(col).len();
                if let Some(m) = self.new_mask(col, &col.header, cells)? {
                    rf.datasets[col.ds].mask.payload = m;
                }
            }
            if col.loose {
                continue;
            }
            let cu = &mut rf.windows[col.win].layers[col.layer].curves[col.curve];
            if col.curve_dirty {
                cu.header.payload = col.curve_header.clone();
            }
            if col.label_dirty {
                cu.data.payload = col.label.clone();
            }
        }
        for col in &new_cols {
            let cells = self.final_cells(col);
            let header = self.final_header(col, &cells)?;
            let mask = self.new_mask(col, &header, cells.len())?;
            rf.datasets.push(DatasetRec {
                header: Record::new(header),
                data: Record::new(self.opj_data(col)),
                mask: Record::new(mask.unwrap_or_default()),
            });
            if self.news.has_layer(col.win, col.layer) {
                continue;
            }
            rf.windows[col.win].layers[col.layer].curves.push(CurveRec {
                header: Record::new(col.curve_header.clone()),
                data: Record::new(col.label.clone()),
            });
        }
        for d in &self.matrices_data {
            rf.datasets.push(DatasetRec {
                header: Record::new(d.header.clone()),
                data: Record::new(d.values.iter().flat_map(|v| v.to_le_bytes()).collect()),
                mask: Record::new(Vec::new()),
            });
        }
        let mut gone: Vec<&Col> = self.cols.iter().filter(|c| c.deleted).collect();
        gone.sort_by_key(|c| std::cmp::Reverse(c.ds));
        for col in gone {
            rf.datasets.remove(col.ds);
            rf.windows[col.win].layers[col.layer]
                .curves
                .remove(col.curve);
        }
        for (&(w, l), e) in &self.layers {
            if !self.news.has_layer(w, l) {
                rf.windows[w].layers[l].header.payload = e.header.clone();
            }
        }
        self.graph_into_opj(&mut rf)?;
        self.formulas_into_opj(&mut rf)?;
        for (w, l, from) in &self.reorder {
            let curves = &mut rf.windows[*w].layers[*l].curves;
            *curves = from.iter().map(|&k| curves[k].clone()).collect();
        }
        for &(w, l) in &self.news.dropped {
            rf.windows[w].layers.truncate(l);
        }
        Ok(rf)
    }

    /// The records an `.opju` edit replaces, removes and inserts, by original file offset.
    fn opju_changes(&self, o: &Opju) -> Result<Changes> {
        let t = o.tree();
        let mut ch = Changes::default();
        for col in self.cols.iter().filter(|c| !c.new) {
            let d = &t.datasets[col.ds];
            if col.deleted {
                let cu = &t.windows[col.win].layers[col.layer].curves[col.curve];
                let end = d.extras.last().map_or(d.blob.0 + d.blob.1, |e| e.end);
                ch.cut(d.header.offset, end);
                ch.cut(cu.header.offset, cu.extra.end);
                continue;
            }
            if col.values_dirty || col.mask_dirty {
                let cells = self.final_cells(col);
                let header = if col.values_dirty {
                    self.final_header(col, &cells)?
                } else {
                    col.header.clone()
                };
                if let Some(m) = self.new_mask(col, &header, cells.len())? {
                    let e = d.extras.get(2).ok_or_else(|| {
                        refuse(format!("column {:?} has no place for a mask", col.cref))
                    })?;
                    ch.put(e.offset, e.end, Item::Label(m));
                }
            }
            if col.values_dirty {
                let cells = self.final_cells(col);
                let blob = self.blob_of(col, &cells)?;
                let header = self.final_header(col, &cells)?;
                let data = if col.trailer {
                    encode::trailer(&blob).to_vec()
                } else {
                    Vec::new()
                };
                ch.put(d.header.offset, d.header.end, Item::Token(header));
                ch.put(d.data.offset, d.data.end, Item::Raw(data));
                ch.put(d.blob.0, d.blob.0 + d.blob.1, Item::Blob(blob));
            }
            if col.loose {
                continue;
            }
            let cu = &t.windows[col.win].layers[col.layer].curves[col.curve];
            if col.curve_dirty {
                ch.put(
                    cu.header.offset,
                    cu.header.end,
                    Item::Token(col.curve_header.clone()),
                );
            }
            if col.label_dirty {
                ch.put(cu.data.offset, cu.data.end, Item::Label(col.label.clone()));
            }
        }
        for (&(w, l), e) in &self.layers {
            if self.news.has_layer(w, l) {
                continue;
            }
            let h = &t.windows[w].layers[l].header;
            ch.put(h.offset, h.end, Item::Token(e.header.clone()));
        }
        for (w, l, from) in &self.reorder {
            let curves = &t.windows[*w].layers[*l].curves;
            for (slot, &k) in curves.iter().zip(from) {
                let (a, b) = (curves[k].header.offset, curves[k].extra.end);
                let record = self
                    .bytes
                    .get(a..b)
                    .ok_or_else(|| refuse("a column record lies outside the file"))?;
                ch.put(
                    slot.header.offset,
                    slot.extra.end,
                    Item::Blob(record.to_vec()),
                );
            }
        }
        self.newwin_into_opju(o, &mut ch)?;
        self.graph_into_opju(t, &mut ch)?;
        self.formulas_into_opju(t, &mut ch)?;
        let mut new_cols: Vec<&Col> = self.cols.iter().filter(|c| c.new).collect();
        new_cols.sort_by_key(|c| c.ds);
        let last = t
            .datasets
            .last()
            .ok_or_else(|| refuse("the file has no dataset to add a column after"))?;
        let ds_end = last
            .extras
            .last()
            .map_or(last.blob.0 + last.blob.1, |e| e.end);
        for d in &self.matrices_data {
            let blob = encode::numbers_blob(&d.values);
            ch.insert(
                ds_end,
                vec![
                    Item::Token(d.header.clone()),
                    Item::Raw(encode::trailer(&blob).to_vec()),
                    Item::Blob(blob),
                    Item::Raw(Vec::new()),
                    Item::Raw(Vec::new()),
                    Item::Label(Vec::new()),
                    Item::Raw(Vec::new()),
                ],
            );
        }
        for col in new_cols {
            let cells = self.final_cells(col);
            let blob = self.blob_of(col, &cells)?;
            let data = if col.trailer {
                encode::trailer(&blob).to_vec()
            } else {
                Vec::new()
            };
            let header = self.final_header(col, &cells)?;
            let mask = self.new_mask(col, &header, cells.len())?;
            ch.insert(
                ds_end,
                vec![
                    Item::Token(header),
                    Item::Raw(data),
                    Item::Blob(blob),
                    Item::Raw(Vec::new()),
                    Item::Raw(Vec::new()),
                    Item::Label(mask.unwrap_or_default()),
                    Item::Raw(Vec::new()),
                ],
            );
            if self.news.has_layer(col.win, col.layer) {
                continue;
            }
            let layer = &t.windows[col.win].layers[col.layer];
            let at = layer
                .curves
                .last()
                .map(|c| c.extra.end)
                .ok_or_else(|| refuse("the sheet has no column record to follow"))?;
            ch.insert(
                at,
                vec![
                    Item::Token(col.curve_header.clone()),
                    Item::Raw(Vec::new()),
                    Item::Label(col.label.clone()),
                    Item::Raw(Vec::new()),
                ],
            );
        }
        Ok(ch)
    }

    fn opju_bytes(&self, o: &Opju, tail: &Tail) -> Result<Vec<u8>> {
        let ch = self.opju_changes(o)?;
        let src = &self.bytes;
        let mut out = Vec::with_capacity(src.len() + 1024);
        let mut pos = 0;
        // (original offset, shift after it): offsets at or after a change's end move by the
        // sum of the size changes before them.
        let mut shifts: Vec<(usize, i64)> = Vec::new();
        let mut delta: i64 = 0;
        for (start, end, items) in ch.ordered() {
            if start < pos {
                return Err(refuse(format!("changes overlap at {start}")));
            }
            out.extend_from_slice(&src[pos..start]);
            let before = out.len();
            for it in items {
                it.write(&mut out);
            }
            delta += (out.len() - before) as i64 - (end - start) as i64;
            shifts.push((end, delta));
            pos = end;
        }
        out.extend_from_slice(&src[pos..]);
        let map = |x: u64| -> Result<u64> {
            let xu = usize::try_from(x).map_err(|_| refuse("offset does not fit"))?;
            for (start, end, _) in ch.ordered() {
                if start < xu && xu < end {
                    return Err(refuse(format!("offset {x} points into a changed record")));
                }
            }
            let d = shifts
                .iter()
                .rev()
                .find(|(end, _)| *end <= xu)
                .map_or(0, |(_, d)| *d);
            u64::try_from(x as i64 + d).map_err(|_| refuse("offset below 0"))
        };
        let new_at = |at: usize| -> Result<usize> { map(at as u64).map(|v| v as usize) };
        let mut put = |at: usize, v: u64| -> Result<()> {
            let at = new_at(at)?;
            out.get_mut(at..at + 8)
                .ok_or_else(|| refuse("offset field outside the output"))?
                .copy_from_slice(&v.to_le_bytes());
            Ok(())
        };
        if let Some(table) = tail.table {
            put(tail.field, map(table as u64)?)?;
        }
        for &(at, off, _) in &tail.entries {
            put(at, map(off)?)?;
        }
        if let Some((at, off)) = tail.index {
            put(at, map(off)?)?;
        }
        Ok(out)
    }

    /// Reads `out` back and refuses it unless it is exactly the edited project: see the module
    /// documentation. Called by [`ProjectEdit::to_bytes`] and [`ProjectEdit::save`].
    pub fn verify(&self, out: &[u8]) -> Result<()> {
        // The written file as parsed for the record check, for the model check to use.
        let mut parsed = None;
        match &self.backend {
            Backend::Opj(_) => {
                let want = self.opj_records()?;
                let got = RecordFile::parse(out)?;
                let same = got.version_line == want.version_line
                    && got.global == want.global
                    && got.datasets == want.datasets
                    && got.windows == want.windows
                    && got.parameters == want.parameters
                    && got.notes == want.notes
                    && got.tree == want.tree
                    && got.tail == want.tail;
                if !same {
                    return Err(refuse("the written records differ from the edited ones"));
                }
            }
            Backend::Opju(o, tail) => parsed = Some(self.verify_opju(o, tail, out)?),
        }
        self.verify_model(out, parsed)
    }

    fn verify_opju(&self, o: &Opju, tail: &Tail, out: &[u8]) -> Result<Opju> {
        let n = Opju::parse(out)?;
        if let Some(e) = &n.tree().stopped {
            return Err(refuse(format!("the written file does not walk: {e}")));
        }
        // Every record: the original's, or what the edit put there.
        let ch = self.opju_changes(o)?;
        let want = flatten(o.tree(), &self.bytes, Some(&ch));
        let got = flatten(n.tree(), out, None);
        if want.len() != got.len() {
            return Err(refuse(format!(
                "the written file has {} records, the edit makes {}",
                got.len(),
                want.len()
            )));
        }
        for (k, (w, g)) in want.iter().zip(&got).enumerate() {
            if w != g {
                return Err(refuse(format!(
                    "record {k} ({}) of the written file differs from the edited one",
                    w.0
                )));
            }
        }
        // The data records the edit wrote are part of the records compared: each holds the
        // length and checksum of the blob compared next to it.
        // The tables after the tree: the same thumbnails at their new places, the same bytes.
        let t2 = read_tail(out, n.block_tag_offset())?;
        if t2.entries.len() != tail.entries.len() {
            return Err(refuse("the thumbnail table lost entries"));
        }
        for (a, b) in tail.entries.iter().zip(&t2.entries) {
            let pa = &self.bytes[a.1 as usize..(a.1 + a.2) as usize];
            let pb = &out[b.1 as usize..(b.1 + b.2) as usize];
            if pa != pb {
                return Err(refuse("a thumbnail table entry points at other bytes"));
            }
        }
        // From the end of the tree or the table, whichever comes first, to the file end.
        let old_end = tail.table.map_or(o.tree().end, |t| o.tree().end.min(t));
        let new_end = t2.table.map_or(n.tree().end, |t| n.tree().end.min(t));
        let mut a = self.bytes[old_end..].to_vec();
        let mut b = out[new_end..].to_vec();
        let zero = |v: &mut Vec<u8>, at: usize| {
            if let Some(f) = v.get_mut(at..at + 8) {
                f.fill(0);
            }
        };
        for (e, e2) in tail.entries.iter().zip(&t2.entries) {
            zero(&mut a, e.0 - old_end);
            zero(&mut b, e2.0 - new_end);
        }
        if let (Some(i1), Some(i2)) = (tail.index, t2.index) {
            zero(&mut a, i1.0 - old_end);
            zero(&mut b, i2.0 - new_end);
        } else if tail.index.is_some() != t2.index.is_some() {
            return Err(refuse("the end trailer appeared or went"));
        }
        if a != b {
            return Err(refuse("the bytes after the project tree changed"));
        }
        let head_a = &self.bytes[..tail.field];
        let head_b = &out[..t2.field];
        let gap = |t: Option<usize>, end: usize| t.map(|t| t - end);
        if head_a != head_b || gap(t2.table, new_end) != gap(tail.table, old_end) {
            return Err(refuse("the file head changed"));
        }
        Ok(n)
    }

    /// Whether an edited book has this name. Warnings name their window by name only, so the
    /// warnings of a book that shares its name with an edited one are not compared either.
    fn edited_book_named(&self, name: &str) -> bool {
        self.edited_books.iter().any(|&id| {
            // A new window has an id some note had before: both are asked.
            [&self.before.project, &self.after]
                .iter()
                .any(|p| p.root.window(id).is_some_and(|w| w.name() == name))
        })
    }

    /// Whether a warning's subject is an edited book or one of its datasets (`Book1_G`): its
    /// warnings may change with the edit (a deleted column's go with it).
    fn of_edited_book(&self, subject: &str) -> bool {
        self.edited_book_named(subject)
            || subject
                .rsplit_once('_')
                .is_some_and(|(b, _)| self.edited_book_named(b))
    }

    /// Whether a warning names a graph an edit touched: its warnings may change with the edit
    /// (a line style the reader did not know, a function's points drawn over a new range).
    fn of_edited_graph(&self, subject: &str) -> bool {
        self.graph.edited_names.contains(subject)
    }

    /// Whether a warning says what a table on a graph lacks, and the table shows an edited
    /// workbook: a new unit or comment adds a row to the table.
    fn of_edited_table(&self, message: &str) -> bool {
        message
            .strip_prefix("table \"")
            .and_then(|m| m.split('"').next())
            .is_some_and(|book| self.of_edited_book(book))
    }

    fn verify_model(&self, out: &[u8], parsed: Option<Opju>) -> Result<()> {
        // A point label shows its point's values, which an edit may change (the cell, or the
        // rows before it). Its text and link are in records compared byte by byte above; here
        // it is read with the values it showed before, so the label is compared by what it
        // says and the values by the columns.
        let got = if is_opju(out) {
            let parsed = match parsed {
                Some(o) => o,
                None => Opju::parse(out)?,
            };
            crate::opju_project::project_with(&parsed, Some(&self.before.point_values), true)?
        } else {
            crate::read_project(out)?
        };
        let mut want = self.after.clone();
        let mut have = got.project.clone();
        // Columns: those an edit touched must hold the edited cells; the others the cells
        // they had, except cells that store a formula or link. The file keeps a formula's text
        // only, and Origin computes it on open from the cells it reads, in this book or another
        // (`5004700__3._Figure_4BC.opj` MG16BOXPLOT links GROWMG1655SDS): a difference there is
        // the formula's new result. Its text is what is stored, and it is compared: the
        // records of a column no edit touched are compared byte for byte above, and an edited
        // column's stored cells are the edit's.
        let mut problems = Vec::new();
        compare_columns(&want.root, &have.root, &mut problems);
        // A column no edit touched whose blob the writer does not decode itself (texts in a
        // string set, codec 04) is compared by the stored texts the reader gives, before and
        // after; read once, when such a column differs.
        let mut unevaluated: Option<(Project, Project)> = None;
        let mut left = Vec::new();
        for (cref, rows) in problems {
            let col = self.by_ref.get(&cref).map(|&i| &self.cols[i]);
            let stored = match col {
                Some(col) if col.orig.is_some() => Some(self.final_cells(col)),
                Some(col) => self.stored_cells(col).ok(),
                None => None,
            };
            let formulas = match stored {
                Some(stored) => rows.iter().all(|&r| stored.get(r).is_some_and(is_formula)),
                None => {
                    if unevaluated.is_none() {
                        unevaluated = Some((
                            crate::read_project_stored(&self.bytes)?.project,
                            crate::read_project_stored(out)?.project,
                        ));
                    }
                    let (a, b) = unevaluated.as_ref().expect("read");
                    let text = |p: &Project, r: usize| match p.root.find_column(&cref) {
                        Some(c) => match &c.data {
                            ColumnData::Text(v) => v.get(r).cloned(),
                            ColumnData::Mixed(v) => match v.get(r) {
                                Some(Cell::Text(t)) => Some(t.clone()),
                                _ => None,
                            },
                            ColumnData::Numeric(_) => None,
                        },
                        None => None,
                    };
                    rows.iter().all(|&r| {
                        let t = text(a, r);
                        t.clone().is_some_and(|t| is_formula(&Stored::Text(t))) && t == text(b, r)
                    })
                }
            };
            if !formulas {
                left.push((cref, rows));
            }
        }
        let problems = left;
        if let Some((c, rows)) = problems.first() {
            return Err(refuse(format!(
                "read back: column {}!{}!{} holds other cells than the edit set (rows {:?})",
                c.book,
                c.sheet,
                c.column,
                &rows[..rows.len().min(5)]
            )));
        }
        blank_columns(&mut want.root);
        blank_columns(&mut have.root);
        // A table on a graph is read from its workbook, whose cells are checked above.
        drop_tables(&mut want.root);
        drop_tables(&mut have.root);
        graph_edit::blank_function_points(&mut want.root, &self.graph.edited);
        graph_edit::blank_function_points(&mut have.root, &self.graph.edited);
        // Matrix values are compared by their bits, not through their text below: printing
        // millions of doubles took seconds (`22207821__origin_fields.opju`).
        let (mut ma, mut mb) = (Vec::new(), Vec::new());
        take_matrix_values(&mut want.root, &mut ma);
        take_matrix_values(&mut have.root, &mut mb);
        let bits = |v: &[Vec<f64>]| -> Vec<Vec<u64>> {
            v.iter()
                .map(|m| m.iter().map(|x| x.to_bits()).collect())
                .collect()
        };
        if bits(&ma) != bits(&mb) {
            return Err(refuse("read back: the matrix values differ"));
        }
        // Picture pixels likewise: the pretty-printed text has a line per byte (`FigS4.opju`:
        // 16 s and gigabytes for one check).
        let (mut pa, mut pb) = (Vec::new(), Vec::new());
        take_picture_pixels(&mut want.root, &mut pa);
        take_picture_pixels(&mut have.root, &mut pb);
        if pa != pb {
            return Err(refuse("read back: the pixels of a picture differ"));
        }
        let (a, b) = (format!("{want:#?}"), format!("{have:#?}"));
        if a != b {
            let line = a
                .lines()
                .zip(b.lines())
                .find(|(x, y)| x != y)
                .map_or_else(String::new, |(x, y)| {
                    format!(": {} became {}", x.trim(), y.trim())
                });
            return Err(refuse(format!(
                "read back: the project differs outside the column values{line}"
            )));
        }
        // What the cells make a graph say may change with an edit: the file read back has to
        // say what the edited project says, and everything else what the file said before.
        let findings = crate::data_findings;
        if findings(&self.after) != findings(&got.project) {
            return Err(refuse(
                "read back: the warnings about the data of the graphs differ",
            ));
        }
        let (old, new) = (findings(&self.before.project), findings(&got.project));
        let key = |w: &Warning| (w.subject.clone(), w.message.clone());
        let mut a: Vec<_> = self
            .before
            .warnings
            .iter()
            .filter(|w| !old.contains(&key(w)))
            .filter(|w| !self.of_edited_book(&w.subject) && !self.of_edited_graph(&w.subject))
            .filter(|w| !self.of_edited_table(&w.message))
            .map(key)
            .collect();
        let mut b: Vec<_> = got
            .warnings
            .iter()
            .filter(|w| !new.contains(&key(w)))
            .filter(|w| !self.of_edited_book(&w.subject) && !self.of_edited_graph(&w.subject))
            .filter(|w| !self.of_edited_table(&w.message))
            .map(key)
            .collect();
        a.sort();
        b.sort();
        if a != b {
            let extra = b
                .iter()
                .find(|x| !a.contains(x))
                .or_else(|| a.iter().find(|x| !b.contains(x)));
            return Err(refuse(format!(
                "read back: the warnings differ ({extra:?})"
            )));
        }
        Ok(())
    }

    /// Writes the edited project to `path` without ever truncating it: the bytes go to a new
    /// file in the same folder, are flushed to disk, read back and checked, and then renamed
    /// over `path` in one step.
    pub fn save(&self, path: &Path) -> Result<()> {
        let out = self.to_bytes()?;
        let io = |e: std::io::Error| refuse(format!("{}: {e}", path.display()));
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let name = path
            .file_name()
            .ok_or_else(|| refuse(format!("{} names no file", path.display())))?;
        let tmp = dir.join(format!(
            ".{}.exodus-{}.tmp",
            name.to_string_lossy(),
            std::process::id()
        ));
        let result = (|| {
            use std::io::Write;
            {
                let mut f = std::fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&tmp)
                    .map_err(io)?;
                f.write_all(&out).map_err(io)?;
                f.sync_all().map_err(io)?;
            }
            let back = std::fs::read(&tmp).map_err(io)?;
            if back != out {
                return Err(refuse("the file on disk differs from the bytes written"));
            }
            // With new graphs the bytes on disk are the ones `to_bytes` verified.
            if self.graphs_new.is_empty() {
                self.verify(&back)?;
            }
            std::fs::rename(&tmp, path).map_err(io)?;
            if let Ok(d) = std::fs::File::open(dir) {
                let _ = d.sync_all();
            }
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        result
    }
}

/// The cells of a column as model cells: numbers stay numbers (the missing value too), empty
/// texts become empty cells.
fn cells_of(d: &ColumnData) -> Vec<Cell> {
    match d {
        ColumnData::Numeric(v) => v.iter().map(|&x| Cell::Number(x)).collect(),
        ColumnData::Text(v) => v
            .iter()
            .map(|s| {
                if s.is_empty() {
                    Cell::Empty
                } else {
                    Cell::Text(s.clone())
                }
            })
            .collect(),
        ColumnData::Mixed(v) => v.clone(),
    }
}

/// Model cells as the narrowest column type that holds them without losing a cell: numbers
/// only when there is no text and no empty cell (a numeric column has no empty cell), texts
/// only when there is no number (an empty text is an empty cell).
fn normalize(cells: Vec<Cell>) -> ColumnData {
    let texts = cells.iter().any(|c| matches!(c, Cell::Text(_)));
    let numbers = cells.iter().any(|c| matches!(c, Cell::Number(_)));
    let empties = cells.iter().any(|c| matches!(c, Cell::Empty));
    if !texts && !empties {
        ColumnData::Numeric(
            cells
                .into_iter()
                .map(|c| match c {
                    Cell::Number(x) => x,
                    _ => MISSING,
                })
                .collect(),
        )
    } else if texts && !numbers {
        ColumnData::Text(
            cells
                .into_iter()
                .map(|c| match c {
                    Cell::Text(s) => s,
                    _ => String::new(),
                })
                .collect(),
        )
    } else {
        ColumnData::Mixed(cells)
    }
}

/// Moves the values of every matrix sheet out of the project, in order.
fn take_matrix_values(f: &mut Folder, out: &mut Vec<Vec<f64>>) {
    for w in &mut f.windows {
        if let Window::Matrix(m) = w {
            for s in &mut m.sheets {
                out.push(std::mem::take(&mut s.values));
            }
        }
    }
    for s in &mut f.folders {
        take_matrix_values(s, out);
    }
}

/// A picture's pixels and vector items.
type PictureContent = (
    std::sync::Arc<Vec<u8>>,
    Option<std::sync::Arc<exodus_scene::Scene>>,
);

/// Moves every picture's content out of the folder's graphs, so the project can be compared as
/// text and the pixels and vector items as values.
fn take_picture_pixels(f: &mut Folder, out: &mut Vec<PictureContent>) {
    for w in &mut f.windows {
        if let Window::Graph(g) = w {
            for l in &mut g.layers {
                for p in &mut l.pictures {
                    out.push((std::mem::take(&mut p.rgba), p.vector.take()));
                }
            }
        }
    }
    for s in &mut f.folders {
        take_picture_pixels(s, out);
    }
}

/// Takes the tables off every graph: they follow their workbooks.
fn drop_tables(f: &mut Folder) {
    for w in &mut f.windows {
        if let Window::Graph(g) = w {
            g.layers.iter_mut().for_each(|l| l.tables.clear());
        }
    }
    f.folders.iter_mut().for_each(drop_tables);
}

fn blank_columns(f: &mut Folder) {
    for w in &mut f.windows {
        if let Window::Workbook(b) = w {
            for s in &mut b.sheets {
                for c in &mut s.columns {
                    c.data = ColumnData::Numeric(Vec::new());
                }
            }
        }
    }
    for s in &mut f.folders {
        blank_columns(s);
    }
}

/// Every column whose cells differ, with the rows that differ.
fn compare_columns(want: &Folder, have: &Folder, out: &mut Vec<(ColumnRef, Vec<usize>)>) {
    for (w, h) in want.windows.iter().zip(&have.windows) {
        let (Window::Workbook(a), Window::Workbook(b)) = (w, h) else {
            continue;
        };
        for (sa, sb) in a.sheets.iter().zip(&b.sheets) {
            for (ca, cb) in sa.columns.iter().zip(&sb.columns) {
                if same_cells(&ca.data, &cb.data) {
                    continue;
                }
                let n = data_len(&ca.data).max(data_len(&cb.data));
                let rows = (0..n)
                    .filter(|&i| {
                        i >= data_len(&ca.data)
                            || i >= data_len(&cb.data)
                            || !same_cell(&ca.data, &cb.data, i)
                    })
                    .collect();
                out.push((
                    ColumnRef {
                        book: a.name.clone(),
                        book_id: a.id,
                        sheet: sa.name.clone(),
                        column: ca.name.clone(),
                    },
                    rows,
                ));
            }
        }
    }
    for (a, b) in want.folders.iter().zip(&have.folders) {
        compare_columns(a, b, out);
    }
}

/// One record of the output: framed as before, with a new payload.
#[derive(Clone, Debug)]
enum Item {
    /// A token record of this payload (headers).
    Token(Vec<u8>),
    /// A raw record of this payload; empty is the record `00`.
    Raw(Vec<u8>),
    /// A label record: raw framing around the token-coded text (as Origin codes it); empty
    /// is `00`.
    Label(Vec<u8>),
    /// Value blob bytes, unframed.
    Blob(Vec<u8>),
    /// A classic record (`<u32 length> 0a <payload> 0a`): the text of some objects.
    Classic(Vec<u8>),
    /// A group of records written as they are (a new window or sheet, `newwin.rs`).
    Group(newwin::Group),
}

impl Item {
    fn write(&self, out: &mut Vec<u8>) {
        match self {
            Item::Token(p) => out.extend(encode::token_record(p)),
            Item::Raw(p) => out.extend(encode::raw_record(p)),
            Item::Label(p) if p.is_empty() => out.push(0),
            Item::Label(p) => out.extend(encode::raw_record(&encode::tokens(p))),
            Item::Blob(b) => out.extend_from_slice(b),
            Item::Classic(p) => {
                out.extend((p.len() as u32).to_le_bytes());
                out.push(b'\n');
                if !p.is_empty() {
                    out.extend_from_slice(p);
                    out.push(b'\n');
                }
            }
            Item::Group(g) => out.extend_from_slice(&g.bytes),
        }
    }

    /// The payload the reader returns for this record.
    fn payload(&self) -> Cow<'_, [u8]> {
        match self {
            Item::Token(p) | Item::Raw(p) | Item::Blob(p) | Item::Classic(p) => Cow::Borrowed(p),
            Item::Label(p) if p.is_empty() => Cow::Borrowed(&[]),
            Item::Label(p) => Cow::Owned(encode::tokens(p)),
            Item::Group(_) => Cow::Borrowed(&[]),
        }
    }
}

/// What an `.opju` edit does to the record stream, by original file offset.
#[derive(Default, Debug)]
struct Changes {
    /// `start -> (end, items)`: the bytes `start..end` become the items (none: removed).
    put: std::collections::BTreeMap<usize, (usize, Vec<Item>)>,
    /// Records inserted at an offset (after the record that ends there), in order.
    insert: std::collections::BTreeMap<usize, Vec<Item>>,
    /// New project tree entries: the folder (by place in the walk) and the entry's record.
    leaves: Vec<(usize, Vec<u8>)>,
}

impl Changes {
    fn put(&mut self, start: usize, end: usize, item: Item) {
        self.put.insert(start, (end, vec![item]));
    }

    fn cut(&mut self, start: usize, end: usize) {
        self.put.insert(start, (end, Vec::new()));
    }

    fn insert(&mut self, at: usize, items: Vec<Item>) {
        self.insert.entry(at).or_default().extend(items);
    }

    /// `(start, end, items)` in file order; an insertion is a change of no bytes.
    fn ordered(&self) -> Vec<(usize, usize, Vec<&Item>)> {
        let mut v: Vec<(usize, usize, Vec<&Item>)> = Vec::new();
        for (&s, (e, items)) in &self.put {
            v.push((s, *e, items.iter().collect()));
        }
        for (&at, items) in &self.insert {
            v.push((at, at, items.iter().collect()));
        }
        // At one offset, a change of bytes comes before an insertion (which follows the record
        // ending there).
        v.sort_by_key(|(s, e, _)| (*s, e == s));
        v
    }

    /// The new payload of the record that started at `offset`: `None` keeps it, `Some(None)`
    /// removes it.
    fn of(&self, offset: usize) -> Option<Option<&Item>> {
        self.put.get(&offset).map(|(_, items)| items.first())
    }
}

/// Every record of a tree in walk order, as `(kind, payload)`. With `ch`, each record takes
/// the payload the changes give it, removed records are left out and inserted ones put in.
fn flatten<'a>(
    t: &'a Tree,
    bytes: &'a [u8],
    ch: Option<&'a Changes>,
) -> Vec<(&'static str, Cow<'a, [u8]>)> {
    let mut out: Vec<(&'static str, Cow<'a, [u8]>)> = Vec::new();
    let mut removed_until: usize = 0;
    let mut push_rec = |out: &mut Vec<(&'static str, Cow<'a, [u8]>)>,
                        kind: &'static str,
                        start: usize,
                        end: usize,
                        payload: Cow<'a, [u8]>| {
        if let Some(ch) = ch {
            // A removed record still has the insertions that follow it (a deleted last object
            // and an added one at the end of its list).
            if start >= removed_until {
                match ch.of(start) {
                    Some(None) => removed_until = ch.put[&start].0,
                    Some(Some(it)) => out.push((kind, Cow::Owned(it.payload().into_owned()))),
                    None => out.push((kind, payload)),
                }
            }
            if let Some(items) = ch.insert.get(&end) {
                let kinds = if kind == "annotation record" || kind == "layer record" {
                    ["annotation record"].as_slice()
                } else if kind == "axis record" {
                    ["axis record"].as_slice()
                } else if kind == "dataset extra" {
                    [
                        "dataset header",
                        "dataset data",
                        "blob",
                        "dataset extra",
                        "dataset extra",
                        "dataset extra",
                        "dataset extra",
                    ]
                    .as_slice()
                } else {
                    [
                        "column header",
                        "column storage",
                        "column label",
                        "column extra",
                    ]
                    .as_slice()
                };
                let mut k = 0;
                for it in items {
                    if let Item::Group(g) = it {
                        for (kind, p) in &g.recs {
                            out.push((kind, Cow::Owned(p.clone())));
                        }
                        continue;
                    }
                    out.push((
                        kinds[k % kinds.len()],
                        Cow::Owned(it.payload().into_owned()),
                    ));
                    k += 1;
                }
            }
        } else {
            out.push((kind, payload));
        }
    };
    let rec = |r: &'a Rec| (r.offset, r.end, Cow::Borrowed(r.payload.as_slice()));
    for d in &t.datasets {
        let (s, e, p) = rec(&d.header);
        push_rec(&mut out, "dataset header", s, e, p);
        let (s, e, p) = rec(&d.data);
        push_rec(&mut out, "dataset data", s, e, p);
        let (a, n) = d.blob;
        push_rec(&mut out, "blob", a, a + n, Cow::Borrowed(&bytes[a..a + n]));
        let k = d.extras.len();
        for (i, x) in d.extras.iter().enumerate() {
            let (s, e, p) = rec(x);
            // New datasets are inserted after the last dataset's last extra only.
            let end = if i + 1 == k { e } else { usize::MAX };
            push_rec(&mut out, "dataset extra", s, end, p);
        }
    }
    for w in &t.windows {
        for r in [&w.header, &w.storage, &w.extra] {
            let (s, e, p) = rec(r);
            push_rec(&mut out, "window record", s, e, p);
        }
        out.push(("window label", Cow::Borrowed(w.label.as_slice())));
        for l in &w.layers {
            for r in [&l.header, &l.storage, &l.extra] {
                let (s, e, p) = rec(r);
                // The first object of a layer that had none follows its sheet name in this
                // list, though its bytes follow the layer's last record.
                let e = if l.annotations.is_empty() && std::ptr::eq(r, &l.extra) {
                    usize::MAX
                } else {
                    e
                };
                push_rec(&mut out, "layer record", s, e, p);
            }
            // A removed layer ([`layers`]) takes its name with it.
            if ch
                .and_then(|c| c.of(l.header.offset))
                .is_none_or(|i| i.is_some())
            {
                out.push(("sheet name", Cow::Borrowed(l.name.as_slice())));
            }
            if l.annotations.is_empty()
                && let Some(items) = ch.and_then(|c| c.insert.get(&l.extra.end))
            {
                for it in items {
                    if let Item::Group(g) = it {
                        for (kind, p) in &g.recs {
                            out.push((kind, Cow::Owned(p.clone())));
                        }
                    }
                }
            }
            for a in &l.annotations {
                for r in [&a.header, &a.storage, &a.block1, &a.block2, &a.block3]
                    .into_iter()
                    .chain(&a.extras)
                {
                    let (s, e, p) = rec(r);
                    push_rec(&mut out, "annotation record", s, e, p);
                }
            }
            for c in &l.curves {
                let (s, e, p) = rec(&c.header);
                push_rec(&mut out, "column header", s, e, p);
                let (s, e, p) = rec(&c.storage);
                push_rec(&mut out, "column storage", s, e, p);
                let (s, e, p) = rec(&c.data);
                push_rec(&mut out, "column label", s, e, p);
                let (s, e, p) = rec(&c.extra);
                push_rec(&mut out, "column extra", s, e, p);
            }
            for (j, list) in l.axis.iter().enumerate() {
                for r in list {
                    let (s, e, p) = rec(r);
                    push_rec(&mut out, "axis record", s, e, p);
                }
                // A break added to a layer that has none goes where the list's end marker is,
                // which is no record's end.
                if let (0, true, Some(ch)) = (j, list.is_empty(), ch)
                    && let Some(items) = ch.insert.get(&graph_edit::break_list_end(l))
                {
                    for it in items {
                        out.push(("axis record", Cow::Owned(it.payload().into_owned())));
                    }
                }
            }
            let (s, e, p) = rec(&l.tail);
            push_rec(&mut out, "layer tail", s, e, p);
        }
        let (s, e, p) = rec(&w.tail);
        push_rec(&mut out, "window tail", s, e, p);
    }
    for (name, v) in &t.parameters {
        out.push((
            "parameter",
            Cow::Owned([name.as_slice(), b"\n", v.as_slice()].concat()),
        ));
    }
    for n in &t.notes {
        let (s, e, p) = rec(&n.header);
        push_rec(&mut out, "note record", s, e, p);
        out.push(("note label", Cow::Borrowed(n.label.as_slice())));
        for r in [&n.contents, &n.extra] {
            let (s, e, p) = rec(r);
            push_rec(&mut out, "note record", s, e, p);
        }
    }
    fn folder<'a>(
        f: &'a FolderNode,
        out: &mut Vec<(&'static str, Cow<'a, [u8]>)>,
        new: &'a [(usize, Vec<u8>)],
        at: &mut usize,
    ) {
        let me = *at;
        *at += 1;
        out.push(("folder", Cow::Borrowed(f.header.payload.as_slice())));
        out.push(("folder name", Cow::Borrowed(f.name.as_slice())));
        for r in f.props.iter().chain(&f.leaves) {
            out.push(("folder record", Cow::Borrowed(r.payload.as_slice())));
        }
        for (_, p) in new.iter().filter(|(i, _)| *i == me) {
            out.push(("folder record", Cow::Borrowed(p.as_slice())));
        }
        for s in &f.folders {
            folder(s, out, new, at);
        }
    }
    if let Some(r) = &t.root {
        let new: &[(usize, Vec<u8>)] = ch.map_or(&[], |c| c.leaves.as_slice());
        folder(r, &mut out, new, &mut 0);
    }
    out
}

/// The name of a graph with a heatmap that reads column `c`.
fn heatmap_of<'a>(f: &'a Folder, c: &ColumnRef) -> Option<&'a str> {
    let reads = |g: &exodus_model::Graph| {
        let mut plots = g.layers.iter().flat_map(|l| &l.plots);
        plots.any(|p| p.cells.is_some() && p.columns().any(|r| r == c))
    };
    f.windows
        .iter()
        .find_map(|w| match w {
            Window::Graph(g) if reads(g) => Some(g.name.as_str()),
            _ => None,
        })
        .or_else(|| f.folders.iter().find_map(|f| heatmap_of(f, c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `PrvwOPJU`, the table offset, filler, a PNG, the table and the end.
    fn tail_file(count: u64, png_len: u64) -> Vec<u8> {
        let mut b = b"PrvwOPJU".to_vec();
        b.extend([0u8; 8]);
        let png_at = b.len() as u64;
        b.extend(b"\x89PNG\r\n\x1a\n");
        b.extend([0u8; 8]);
        b.extend(b"IEND\xae\x42\x60\x82");
        let table = b.len() as u64;
        b[8..16].copy_from_slice(&table.to_le_bytes());
        b.extend(count.to_le_bytes());
        b.extend(0u32.to_le_bytes());
        b.extend((count as u32).wrapping_mul(16).to_le_bytes());
        b.extend(png_at.to_le_bytes());
        b.extend(png_len.to_le_bytes());
        b
    }

    #[test]
    fn the_thumbnail_table_is_read() {
        let b = tail_file(1, 24);
        let t = read_tail(&b, 0).unwrap();
        assert_eq!(t.entries, vec![(t.table.unwrap() + 16, 16, 24)]);
        assert!(t.index.is_none());
    }

    #[test]
    fn a_table_count_the_file_cannot_hold_is_an_error_before_any_allocation() {
        for n in [2, 1 << 40, u64::MAX] {
            let e = read_tail(&tail_file(n, 24), 0).unwrap_err();
            assert!(e.to_string().contains("thumbnail table head"), "{e}");
        }
    }

    #[test]
    fn table_offsets_and_entries_outside_the_file_are_errors() {
        let mut b = tail_file(1, 24);
        b[8..16].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(read_tail(&b, 0).is_err());
        // a PNG running past the end, or one that is not a PNG
        assert!(read_tail(&tail_file(1, 1 << 50), 0).is_err());
        assert!(read_tail(&tail_file(1, 23), 0).is_err());
    }

    #[test]
    fn the_end_trailer_must_cover_the_file_end() {
        let mut b = tail_file(1, 24);
        let at = b.len() as u64;
        b.extend(INDEX_MAGIC);
        b.extend(at.to_le_bytes());
        b.extend(24u64.to_le_bytes());
        assert_eq!(read_tail(&b, 0).unwrap().index, Some((b.len() - 16, at)));
        let n = b.len();
        b[n - 8..].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(read_tail(&b, 0).is_err());
    }

    #[test]
    fn an_empty_cell_and_the_missing_value_differ_in_a_mixed_column() {
        let m = |c: Cell| ColumnData::Mixed(vec![Cell::Text("t".into()), c]);
        let (miss, empty) = (m(Cell::Number(MISSING)), m(Cell::Empty));
        assert!(!same_cell(&miss, &empty, 1));
        assert!(!same_cell(&empty, &miss, 1));
        // an empty text is neither: Origin stores only the empty cell
        let blank_text = m(Cell::Text(String::new()));
        assert!(!same_cell(&empty, &blank_text, 1) && !same_cell(&miss, &blank_text, 1));
        assert!(holds(
            &Stored::Empty,
            &ColumnData::Text(vec![String::new()]),
            0
        ));
        // a column of numbers only has no empty cell, one of texts only no missing value
        let num = ColumnData::Numeric(vec![0.0, MISSING]);
        let txt = ColumnData::Text(vec!["t".into(), String::new()]);
        assert!(same_cell(&num, &empty, 1) && same_cell(&txt, &miss, 1));
        assert!(!same_cell(&num, &m(Cell::Number(0.0)), 1));
        // a stored empty cell is not the missing value a mixed column asks for
        assert!(!holds(&Stored::Empty, &miss, 1));
        assert!(!holds(&Stored::Num(MISSING), &empty, 1));
        assert!(holds(&Stored::Empty, &num, 1));
        assert!(holds(&Stored::Num(MISSING), &miss, 1));
    }

    #[test]
    fn the_range_rule_is_read_from_the_stored_cells() {
        let cells = [
            Stored::Empty,
            Stored::Num(MISSING),
            Stored::Num(1.0),
            Stored::Num(MISSING),
            Stored::Empty,
        ];
        let mut h = vec![0u8; 0x40];
        put_u32(&mut h, FIRST, 2).unwrap();
        put_u32(&mut h, LAST, 3).unwrap();
        assert_eq!(range_rule(&h, &cells), Range::Values);
        put_u32(&mut h, FIRST, 1).unwrap();
        put_u32(&mut h, LAST, 4).unwrap();
        assert_eq!(range_rule(&h, &cells), Range::Filled);
        put_u32(&mut h, FIRST, 0).unwrap();
        put_u32(&mut h, LAST, 5).unwrap();
        assert_eq!(range_rule(&h, &cells), Range::All);
        put_u32(&mut h, LAST, 2).unwrap();
        assert_eq!(range_rule(&h, &cells), Range::Kept);
    }
}
