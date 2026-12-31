//! From the record tree to [`exodus_model::Project`].
//!
//! Everything here reads; nothing here writes. Structure that does not fit is an [`Error`]
//! naming an offset. A field that is understood structurally but cannot be placed in the model
//! (an unmapped colour, a plot kind the model has no word for) is left out and listed as a
//! [`Warning`]; it is never replaced by a default without saying so.

use crate::codepage::CodePage;
use crate::error::{Error, ErrorKind, Result};
use crate::fields::Fields;
use crate::mask;
use crate::records::{AnnotationRec, DatasetRec, NoteRec, RecordFile, WindowRec};
use exodus_model::{
    Cell, Column, ColumnData, ColumnRef, Designation, FileVersion, Folder, Graph, Mask, MatrixBook,
    MatrixSheet, Note, Project, Severity, Window, WindowId, Workbook, Worksheet,
};
use std::collections::HashMap;

/// Something the codec saw but did not put into the model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    pub severity: Severity,
    /// File offset of the record the warning is about.
    pub offset: usize,
    /// The window or object the warning belongs to.
    pub subject: String,
    pub message: String,
}

/// A plot Origin keeps in a layer but does not draw: Plot Details, "Show" unticked (bit 0x40 of
/// curve byte 0x26 clear).
#[derive(Clone, Debug, PartialEq)]
pub struct HiddenPlot {
    /// The curve's place in the layer's curve records.
    pub curve: usize,
    /// How many plots the layer draws before it: the place it takes among them when shown.
    pub at: usize,
    /// The plot as it would be read if it were shown.
    pub plot: exodus_model::Plot,
}

/// The hidden plots of one layer of one graph.
#[derive(Clone, Debug, PartialEq)]
pub struct HiddenPlots {
    pub graph: WindowId,
    pub layer: usize,
    pub plots: Vec<HiddenPlot>,
}

/// A decoded project plus what was left out.
#[derive(Clone, Debug, PartialEq)]
pub struct Decoded {
    pub project: Project,
    pub warnings: Vec<Warning>,
    /// The plots Origin keeps in a graph's layers but does not draw (Show unticked), decoded as
    /// far as a plot goes; the writer's `show_plot` brings one back.
    pub hidden_plots: Vec<HiddenPlots>,
    /// The values the point labels of graphs showed (see [`crate::graph_points`]): the
    /// writer reads its output with these, so a label that follows an edited cell is compared
    /// by what it says, not by the value it shows.
    pub(crate) point_values: PointValues,
    /// The sheets cell formulas and links read by name (see `cellformula::Referenced`).
    pub(crate) referenced: crate::cellformula::Referenced,
}

/// A point label's value by its dataset index and row: `None` where the cell holds no number.
pub(crate) type PointValues = HashMap<(usize, u32), Option<f64>>;

/// Parses `CPYA 4.2878 724#` and `CPYA 4,3024 87 W64 #`: the build text is kept as written.
pub fn parse_version_line(line: &[u8]) -> Result<FileVersion> {
    let bad = |m: &str| {
        Error::new(
            0,
            ErrorKind::BadVersionLine(format!("{m}: {:?}", String::from_utf8_lossy(line))),
        )
    };
    let text = std::str::from_utf8(line).map_err(|_| bad("not ASCII"))?;
    let text = text.trim_end_matches(['\n', '\r']);
    let mut it = text.split(' ').filter(|s| !s.is_empty());
    let unicode = match it.next() {
        Some("CPYA") => false,
        Some("CPYUA") => true,
        _ => return Err(bad("does not start with CPYA or CPYUA")),
    };
    let build = it.next().ok_or_else(|| bad("no build"))?;
    if !build
        .bytes()
        .all(|b| b.is_ascii_digit() || b == b'.' || b == b',')
        || build.is_empty()
    {
        return Err(bad("build is not digits with a decimal separator"));
    }
    // `CPYA 4,2625 #` (18285025, two files) has no revision: read as 0.
    let rev = it.next().ok_or_else(|| bad("no revision"))?;
    let digits: String = rev.chars().take_while(char::is_ascii_digit).collect();
    let revision = if rev == "#" {
        0
    } else {
        digits
            .parse::<u32>()
            .map_err(|_| bad("revision is not a number"))?
    };
    // A window file may carry text after the mark: `... W64 #MALDI Import`.
    if !text.ends_with('#') && !text.contains(" #") {
        return Err(bad("has no # mark"));
    }
    Ok(FileVersion {
        unicode,
        build: build.to_string(),
        revision,
    })
}

/// What kind of data a dataset record holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DsKind {
    /// A worksheet column: `Book_Column`.
    Column,
    /// A matrix sheet.
    Matrix,
    /// A function (`dtype` 0x6081): a formula, no data block we decode.
    Function,
}

pub(crate) struct DsInfo<'a> {
    pub rec: &'a DatasetRec,
    pub dtype: u16,
    pub dtype_u: u8,
    pub valuesize: usize,
    /// Raw name field (25 bytes at 0x58) as text.
    pub name: String,
    /// For columns: the part before the last `_`.
    pub book: String,
    pub kind: DsKind,
}

pub(crate) const DS_NAME_OFF: usize = 0x58;
pub(crate) const DS_VALUESIZE_OFF: usize = 0x3D;

pub(crate) fn lower(s: &str) -> String {
    s.to_ascii_lowercase()
}

pub(crate) fn ds_info<'a>(rec: &'a DatasetRec, cp: CodePage) -> Result<DsInfo<'a>> {
    let h = Fields::new(&rec.header, "dataset header");
    let dtype = h.u16(0x16)?;
    let dtype_u = h.u8(0x3F)?;
    let mut valuesize = h.u8(DS_VALUESIZE_OFF)? as usize;
    if valuesize == 0 {
        valuesize = 8;
    }
    let name = cp.decode_cstr(h.bytes(DS_NAME_OFF, 25)?);
    let (book, kind) = match name.rfind('_') {
        Some(p) => (name[..p].to_string(), DsKind::Column),
        None if dtype == 0x6081 => (name.clone(), DsKind::Function),
        None => (name.clone(), DsKind::Matrix),
    };
    Ok(DsInfo {
        rec,
        dtype,
        dtype_u,
        valuesize,
        name,
        book,
        kind,
    })
}

/// A worksheet column's values, from its data block.
pub(crate) fn column_values(
    info: &DsInfo<'_>,
    text_numeric: bool,
    cp: CodePage,
    notes: &mut Vec<Warning>,
) -> Result<ColumnData> {
    let d = &info.rec.data;
    let vs = info.valuesize;
    let n_bytes = d.payload.len();
    let at = d.payload_offset();
    if !n_bytes.is_multiple_of(vs) {
        return Err(Error::bad_size(
            d.offset,
            "column data block",
            format!("a multiple of the value size {vs}"),
            n_bytes,
        ));
    }
    let rows = n_bytes / vs;
    let p = &d.payload;
    if vs == 8 {
        let v = (0..rows)
            .map(|i| f64::from_le_bytes(p[i * 8..i * 8 + 8].try_into().expect("8 bytes")))
            .collect();
        return Ok(ColumnData::Numeric(v));
    }
    // A text column (type bit 0x20 without the integer bit 0x800) keeps its cells as text
    // whatever its cell width: `18760052__thesis.opju` has one of type 0x6021 two bytes wide.
    let text = info.dtype & 0x820 == 0x020;
    if vs < 8 && !text {
        // Float and integer columns (only seen in files written by newer builds).
        return Ok(ColumnData::Numeric(matrix_values(info)?));
    }
    if info.dtype & 0x100 == 0x100 {
        // Text & numeric cells: two prefix bytes, then either 8 bytes of double or text.
        if vs < 10 {
            return Err(Error::value(
                at,
                format!("text and numeric cell of {vs} bytes"),
            ));
        }
        let mut cells = Vec::with_capacity(rows);
        for i in 0..rows {
            let c = &p[i * vs..(i + 1) * vs];
            if c[0] == 1 {
                let text = &c[2..];
                // A 0x0E in the text is a marker whose meaning is not known (liborigin turns
                // such cells into ""): the cell is kept as the text it holds and named in a
                // warning, never a reason to refuse the file (`16882143__F5_A.opj`, two cells
                // `0e 7f 7f 7f` and three letters, among cells that start `0d`, `0f` or `02` to
                // `05` the same way). Bytes after the NUL are left over from earlier contents
                // (4 corpus files hold a 0x0E there) and are not part of the text.
                let end = text.iter().position(|&b| b == 0).unwrap_or(text.len());
                if text[..end].contains(&0x0E) {
                    notes.push(Warning {
                        severity: Severity::Gap,
                        offset: at + i * vs,
                        subject: info.book.clone(),
                        message: format!(
                            "{}: row {} holds the bytes {:02x?} (a 0x0E marker not understood); kept as text",
                            info.name,
                            i + 1,
                            &text[..end]
                        ),
                    });
                }
                cells.push(Cell::Text(decode_text_cstr(cp, text)));
            } else {
                let v = f64::from_le_bytes(c[2..10].try_into().expect("8 bytes"));
                cells.push(Cell::Number(v));
            }
        }
        // A column whose cells are all text is a text column; one number among them (or a
        // missing value, which is a number) makes it a mixed column, so a missing cell is never
        // turned into an empty string.
        if !text_numeric && cells.iter().all(|c| matches!(c, Cell::Text(_))) {
            return Ok(ColumnData::Text(
                cells
                    .into_iter()
                    .map(|c| match c {
                        Cell::Text(s) => s,
                        _ => unreachable!("checked above"),
                    })
                    .collect(),
            ));
        }
        // In a mixed column an empty text (`01 00 00 ...`) is Origin's empty cell, as the
        // empty item is in `.opju` (`docs/saving.md`, "Empty cells and missing values").
        for c in &mut cells {
            if matches!(c, Cell::Text(s) if s.is_empty()) {
                *c = Cell::Empty;
            }
        }
        return Ok(ColumnData::Mixed(cells));
    }
    let v = (0..rows)
        .map(|i| decode_text_cstr(cp, &p[i * vs..(i + 1) * vs]))
        .collect();
    Ok(ColumnData::Text(v))
}

/// The masked rows of a column, from its dataset's mask block. A block of a form this reader
/// does not know leaves the mask unreadable and says so in a warning: the points stay drawn and
/// fitted as ordinary ones, and the window tells the person.
fn column_mask(info: &DsInfo<'_>, data: &ColumnData, warnings: &mut Vec<Warning>) -> Mask {
    let cells = match data {
        ColumnData::Numeric(v) => v.len(),
        ColumnData::Text(v) => v.len(),
        ColumnData::Mixed(v) => v.len(),
    };
    let block = &info.rec.mask;
    // The block has a byte for each row of the header; an `.opju` column's cells are put in
    // after this (its data record is empty here), so the header says how far to read.
    let rows = info
        .rec
        .header
        .payload
        .get(0x19..0x1D)
        .map_or(cells, |b| {
            u32::from_le_bytes(b.try_into().expect("4 bytes")) as usize
        })
        .max(cells);
    match mask::read(&block.payload, rows) {
        Ok(masked) => {
            let mut m = Mask::new(masked);
            if cells > 0 {
                m.truncate(cells);
            }
            m
        }
        Err(why) => {
            warnings.push(Warning {
                severity: Severity::Gap,
                offset: block.offset,
                subject: info.book.clone(),
                message: format!(
                    "{}: the mask block is not understood ({why}); masked points, if any, are drawn and fitted as ordinary points",
                    info.name
                ),
            });
            Mask::unreadable()
        }
    }
}

/// The column's width in its worksheet column header (`docs/format/opju.md`).
pub(crate) const CURVE_WIDTH: usize = 0x4A;
/// The byte of a curve header whose bit [`CURVE_SHOWN`] is clear for a hidden worksheet
/// column (and for a hidden curve of a graph).
pub(crate) const CURVE_FLAGS: usize = 0x26;
pub(crate) const CURVE_SHOWN: u8 = 0x40;

fn designation(code: u8) -> Option<Designation> {
    Some(match code {
        0 => Designation::Y,
        2 => Designation::YError,
        3 => Designation::X,
        4 => Designation::Label,
        5 => Designation::Z,
        6 => Designation::XError,
        1 => Designation::Disregard,
        _ => return None,
    })
}

/// Decodes the free text of a file (labels, notes, annotations, text cells). A file whose code
/// page is Windows-1252 may still hold UTF-8 text: 17477093 Fig_4a, Fig_5a and Fig_5b (.opj) store
/// the plus-minus sign of their fit labels as `c2 b1`, which Windows-1252 reads as "\u{c2}\u{b1}".
/// Text is taken as UTF-8 only when it is valid UTF-8 and has a multibyte sequence; a single
/// byte of Windows-1252 text above 0x7F (`b1` alone, `e4` before a letter) never is. Names that
/// other records refer to are not read this way, so references keep resolving.
pub(crate) fn decode_text(cp: CodePage, bytes: &[u8]) -> String {
    if cp == CodePage::Windows1252
        && bytes.iter().any(|&b| b >= 0x80)
        && std::str::from_utf8(bytes).is_ok()
    {
        return CodePage::Utf8.decode(bytes);
    }
    cp.decode(bytes)
}

/// [`decode_text`] up to the first NUL.
pub(crate) fn decode_text_cstr(cp: CodePage, bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    decode_text(cp, &bytes[..end])
}

/// Splits a column's label block into long name, units and comments.
pub(crate) fn column_label(data: &[u8], cp: CodePage) -> (String, String, String) {
    let sigil = data
        .windows(3)
        .position(|w| w == b"@${")
        .unwrap_or(data.len());
    let nul = data.iter().position(|&b| b == 0).unwrap_or(data.len());
    let label = &data[..sigil.min(nul)];
    let strip = |l: &[u8]| -> Vec<u8> {
        let mut v = l.to_vec();
        if v.last() == Some(&b'\r') {
            v.pop();
        }
        v
    };
    let mut it = label.splitn(3, |&b| b == b'\n');
    let long = it.next().map(strip).unwrap_or_default();
    let units = it.next().map(strip).unwrap_or_default();
    let comments = it.next().map(strip).unwrap_or_default();
    (
        decode_text(cp, &long),
        decode_text(cp, &units),
        decode_text(cp, &comments),
    )
}

pub(crate) struct Decoder<'a> {
    pub rf: &'a RecordFile,
    pub cp: CodePage,
    pub ds: Vec<DsInfo<'a>>,
    pub warnings: Vec<Warning>,
    /// Fonts drawn in the default one. Kept apart so that they are listed after everything
    /// that matters more.
    pub font_warnings: Vec<Warning>,
    /// The Julian day the graph window being decoded was made (`$(@D,D0)`).
    pub drawn_on: Option<f64>,
    /// The hidden plots of the graphs decoded so far, and of the graph being decoded
    /// (`hidden_graph`, by layer; `hidden_layer` is the layer's, taken by the graph).
    pub hidden: Vec<HiddenPlots>,
    pub hidden_graph: Vec<(usize, Vec<HiddenPlot>)>,
    pub hidden_layer: Vec<HiddenPlot>,
    /// Tables on graphs, filled once every window is read (see [`crate::graph_table`]), and
    /// those of the layer and graph being decoded; the page of that graph in page units.
    pub tables: Vec<crate::graph_table::PendingTable>,
    pub graph_tables: Vec<crate::graph_table::PendingTable>,
    pub page_px: (f64, f64),
    /// Set while the layer of a layout page is decoded.
    pub layout: Option<crate::layout::Page>,
    /// Which workbook column each dataset index became.
    pub col_of_ds: HashMap<usize, ColumnRef>,
    /// Dataset index of each worksheet column, for edits.
    pub ds_of_col: HashMap<ColumnRef, usize>,
    /// For each column dataset, those of the columns right of it (see [`crate::graph_by_column`]).
    pub right_of: HashMap<usize, Vec<usize>>,
    /// For each column dataset, that of the nearest X column left of it in its sheet.
    pub x_left: HashMap<usize, usize>,
    /// Which matrix sheet each dataset index became: its book and sheet, the column empty.
    pub matrix_of_ds: HashMap<usize, ColumnRef>,
    /// The datasets that are virtual matrices, by index, or their axes (`None`); `.opju` only,
    /// see [`crate::virtual_matrix`].
    pub virtual_ds: HashMap<usize, Option<crate::virtual_matrix::Matrix>>,
    /// Labels of datasets that no window shows, by dataset index, from their attribute
    /// record (`.opju` only, see [`crate::opju_attrs`]).
    pub loose_labels: HashMap<usize, crate::opju_attrs::Labels>,
    /// Point labels of each graph window by its header offset (`.opju` only, see
    /// [`crate::graph_points`]), and those of the graph being decoded.
    /// From, to and step of a layer's own right Y axis, by the layer header's offset (`.opju`
    /// only, see [`crate::right_y`]).
    pub right_y: HashMap<usize, [f64; 3]>,
    /// The reference lines of a layer's axes, by the layer's offset (`.opju` only).
    pub(crate) ref_lines: HashMap<usize, crate::ref_lines::RefLines>,
    /// The records come from an `.opju`, whose layers carry their reference lines.
    pub(crate) opju: bool,
    /// The dataset a curve's storage names as its label column, by curve header offset.
    pub(crate) label_columns: HashMap<usize, String>,
    /// The panel columns of a trellis layer, keyed the same way.
    pub panels: HashMap<usize, Vec<String>>,
    pub connectors: HashMap<usize, Vec<crate::graph_points::Connector>>,
    pub window_connectors: Vec<crate::graph_points::Connector>,
    /// Legend sample length and line width by the annotation header's offset (`.opju` only,
    /// see [`crate::graph::legend_sample`]); absent means the usual.
    pub legend_samples: HashMap<usize, (f64, f64)>,
    /// Values of each dataset decoded before the project (`.opju`: from the blobs), for the
    /// point labels of graphs; empty for `.opj`.
    pub ds_values: Vec<Option<ColumnData>>,
    /// The values point labels showed, by dataset index and row; and values to show instead
    /// of the dataset's, when the writer reads back its output (see [`Decoded`]).
    pub point_values: PointValues,
    pub point_override: Option<PointValues>,
    /// The version line writes its number with a comma (`CPYUA 4,3268`): the writer's locale
    /// had a decimal comma, and its tick labels have one too.
    pub decimal_comma: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum WinKind {
    Book,
    Matrix,
    Other,
}

/// Whether the version number of a version line (`CPYUA 4,3268 193`) has a decimal comma.
/// Proof: `18746519__source data.opju` (4,3268) labels Graph29's time axis "0,2" to "0,8";
/// `18565723__Fig. 4d.opju` (4,3268) "0,0" to "2,0". The converse does not hold:
/// `18803775__QCM_Polymerization.opju` (4.3683) labels TestA "0,15", so a point in the
/// version line leaves the labels with a point.
pub(crate) fn version_has_comma(line: &[u8]) -> bool {
    line.split(|&b| b == b' ')
        .nth(1)
        .is_some_and(|v| v.contains(&b',') && v.iter().all(|&b| b.is_ascii_digit() || b == b','))
}

impl<'a> Decoder<'a> {
    pub fn new(rf: &'a RecordFile) -> Result<Self> {
        let cp = CodePage::default();
        let g = Fields::new(&rf.global, "global header");
        let file_version = if g.len() > 0x1B {
            let d = g.f64(0x1B)?;
            if d > 8.5 {
                (d * 100.0).trunc() as u32
            } else {
                10 * (d * 10.0).trunc() as u32
            }
        } else {
            0
        };
        if file_version == 350 {
            return Err(Error::value(
                g.at(0x1B),
                "Origin 3.5 files use a different dataset layout and are not supported",
            ));
        }
        let ds = rf
            .datasets
            .iter()
            .map(|d| ds_info(d, cp))
            .collect::<Result<Vec<_>>>()?;
        Ok(Decoder {
            rf,
            cp,
            ds,
            warnings: Vec::new(),
            font_warnings: Vec::new(),
            drawn_on: None,
            hidden: Vec::new(),
            hidden_graph: Vec::new(),
            hidden_layer: Vec::new(),
            tables: Vec::new(),
            graph_tables: Vec::new(),
            page_px: (0.0, 0.0),
            layout: None,
            col_of_ds: HashMap::new(),
            right_of: HashMap::new(),
            x_left: HashMap::new(),
            ds_of_col: HashMap::new(),
            matrix_of_ds: HashMap::new(),
            virtual_ds: HashMap::new(),
            loose_labels: HashMap::new(),
            right_y: HashMap::new(),
            ref_lines: HashMap::new(),
            opju: false,
            label_columns: HashMap::new(),
            panels: HashMap::new(),
            connectors: HashMap::new(),
            window_connectors: Vec::new(),
            legend_samples: HashMap::new(),
            ds_values: Vec::new(),
            point_values: HashMap::new(),
            point_override: None,
            decimal_comma: version_has_comma(&rf.version_line),
        })
    }

    pub fn warn(&mut self, offset: usize, subject: &str, message: impl Into<String>) {
        self.say(Severity::Gap, offset, subject, message);
    }

    pub fn say(
        &mut self,
        severity: Severity,
        offset: usize,
        subject: &str,
        message: impl Into<String>,
    ) {
        self.warnings.push(Warning {
            severity,
            offset,
            subject: subject.to_string(),
            message: message.into(),
        });
    }

    pub fn window_name(&self, w: &WindowRec) -> Result<String> {
        let h = Fields::new(&w.header, "window header");
        Ok(self.cp.decode_cstr(h.bytes(2, 25)?))
    }

    /// Whether the window of this name is a workbook.
    pub(crate) fn is_book(&self, name: &str) -> bool {
        self.classify(name) == WinKind::Book
    }

    fn classify(&self, name: &str) -> WinKind {
        let key = lower(name);
        if self
            .ds
            .iter()
            .any(|d| d.kind == DsKind::Column && lower(&d.book) == key)
        {
            return WinKind::Book;
        }
        let matrix_name = |d: &DsInfo<'_>| lower(d.name.split('@').next().unwrap_or(""));
        if self
            .ds
            .iter()
            .any(|d| d.kind != DsKind::Column && d.dtype != 0x6081 && matrix_name(d) == key)
        {
            return WinKind::Matrix;
        }
        WinKind::Other
    }

    /// Window label: text from 0xC3 up to the first NUL, cut at the storage sigil.
    pub(crate) fn window_label_pub(&self, w: &WindowRec) -> String {
        self.window_label(w)
    }

    fn window_label(&self, w: &WindowRec) -> String {
        let h = Fields::new(&w.header, "window header");
        if h.len() <= 0xC3 {
            return String::new();
        }
        let raw = h.cstr_to_end(0xC3);
        let cut = raw
            .windows(3)
            .position(|x| x == b"@${")
            .unwrap_or(raw.len());
        decode_text(self.cp, &raw[..cut])
    }

    pub fn project(&mut self) -> Result<Project> {
        let version = parse_version_line(&self.rf.version_line)?;
        let mut windows: Vec<Option<Window>> = Vec::new();
        let kinds: Vec<(String, WinKind)> = self
            .rf
            .windows
            .iter()
            .map(|w| {
                let n = self.window_name(w)?;
                let k = self.classify(&n);
                Ok((n, k))
            })
            .collect::<Result<_>>()?;
        // Window ids (see `WindowId`): the file's windows in their order from 1, then its notes
        // in theirs, then the books of loose datasets. Every reference to a column carries the
        // id of the window whose column record names the dataset, so two windows of one name
        // stay apart.
        let n_windows = self.rf.windows.len();
        let n_notes = self.rf.notes.as_ref().map_or(0, Vec::len);
        let window_id = |i: usize| WindowId(u32::try_from(i + 1).unwrap_or(u32::MAX));
        // Workbooks and matrices first: graphs refer to their columns.
        for (i, (w, (name, kind))) in self.rf.windows.iter().zip(&kinds).enumerate() {
            windows.push(match kind {
                WinKind::Book => Some(Window::Workbook(self.workbook(w, name, window_id(i))?)),
                WinKind::Matrix => Some(Window::Matrix(self.matrix(w, name, window_id(i))?)),
                WinKind::Other => None,
            });
        }
        // Loose datasets before graphs: a graph may plot a column of a book with no window.
        let loose = self.loose_workbooks(n_windows + n_notes)?;
        self.note_columns(windows.iter().flatten(), &loose);
        for (i, (w, (name, kind))) in self.rf.windows.iter().zip(&kinds).enumerate() {
            if *kind == WinKind::Other {
                // A window the reader cannot draw (3D, ternary, layout page ...) stays in the
                // project as a graph without layers, so the app can show Origin's thumbnail of
                // it (`fidelity`); its warning says why.
                self.hidden_graph.clear();
                self.graph_tables.clear();
                let decoded = self.graph(w, name)?;
                for mut t in std::mem::take(&mut self.graph_tables) {
                    if decoded.is_some() {
                        t.graph = window_id(i);
                        self.tables.push(t);
                    }
                }
                for (layer, plots) in std::mem::take(&mut self.hidden_graph) {
                    if decoded.is_some() && !plots.is_empty() {
                        self.hidden.push(HiddenPlots {
                            graph: window_id(i),
                            layer,
                            plots,
                        });
                    }
                }
                let mut g = decoded.unwrap_or_else(|| Graph {
                    name: name.clone(),
                    label: self.window_label(w),
                    ..Graph::default()
                });
                g.id = window_id(i);
                windows[i] = Some(Window::Graph(g));
            }
        }
        self.resolve_layouts(&mut windows);
        let notes = self.notes(n_windows)?;
        let mut root = self.folders(windows, notes)?;
        root.windows.extend(loose.into_iter().map(Window::Workbook));
        Ok(Project {
            version: Some(version),
            description: String::new(),
            root,
        })
    }

    /// Worksheet datasets that no window shows (their book was closed or deleted, but the data
    /// stayed in the file). They become workbooks of their own in the root folder. The file
    /// stores no designation for them: it is `Y`, and a warning says so. Their long name,
    /// units and comments come from the attribute record in `.opju` (`loose_labels`) and are
    /// empty otherwise.
    /// The books are numbered after `ids_before` window ids, in the order of their first dataset.
    fn loose_workbooks(&mut self, ids_before: usize) -> Result<Vec<Workbook>> {
        let mut out: Vec<Workbook> = Vec::new();
        let mut first_offset: Option<usize> = None;
        for di in 0..self.ds.len() {
            let info = &self.ds[di];
            if info.kind != DsKind::Column
                || self.col_of_ds.contains_key(&di)
                || self.virtual_ds.contains_key(&di)
            {
                continue;
            }
            let full = info.name.clone();
            let cut = full.rfind('_').unwrap_or(0);
            let (col, sheet_no) = {
                let c = &full[cut + 1..];
                match c.rfind('@') {
                    Some(at) => match c[at + 1..].parse::<usize>() {
                        // A sheet number cannot exceed the dataset count: bounds the loop below.
                        Ok(n) if n >= 1 && n <= self.ds.len() => (c[..at].to_string(), n - 1),
                        _ => (c.to_string(), 0),
                    },
                    None => (c.to_string(), 0),
                }
            };
            let mut notes = Vec::new();
            let data = column_values(info, false, self.cp, &mut notes)?;
            self.warnings.extend(notes);
            let mask = column_mask(info, &data, &mut self.warnings);
            first_offset.get_or_insert(info.rec.header.offset);
            let book = info.book.clone();
            let wb = match out.iter().position(|w| lower(&w.name) == lower(&book)) {
                Some(i) => i,
                None => {
                    out.push(Workbook {
                        id: WindowId(u32::try_from(ids_before + out.len() + 1).unwrap_or(u32::MAX)),
                        name: book.clone(),
                        label: String::new(),
                        sheets: Vec::new(),
                    });
                    out.len() - 1
                }
            };
            let sheets = &mut out[wb].sheets;
            // The file stores no sheet name for these, only the `@N` of the dataset names. Each
            // sheet gets Origin's default name for its number, so that plots find the sheet
            // they plot from (every sheet named "" made them all resolve to the first one).
            while sheets.len() <= sheet_no {
                sheets.push(Worksheet {
                    name: format!("Sheet{}", sheets.len() + 1),
                    columns: Vec::new(),
                });
            }
            let cref = ColumnRef {
                book: out[wb].name.clone(),
                book_id: out[wb].id,
                sheet: out[wb].sheets[sheet_no].name.clone(),
                column: col.clone(),
            };
            self.col_of_ds.insert(di, cref.clone());
            self.ds_of_col.insert(cref, di);
            let labels = self.loose_labels.remove(&di).unwrap_or_default();
            out[wb].sheets[sheet_no].columns.push(Column {
                name: col,
                long_name: labels.long_name,
                units: labels.units,
                comments: labels.comments,
                data,
                mask,
                sampling: crate::graph::sampling(&info.rec.header.payload),
                ..Column::default()
            });
        }
        if let Some(off) = first_offset {
            let names: Vec<String> = out.iter().map(|w| w.name.clone()).collect();
            self.say(
 Severity::Trace,
                off,
                "loose datasets",
                format!(
                    "{} workbook(s) have data but no window ({}); their designation is not stored and is Y",
                    out.len(),
                    names.join(", ")
                ),
            );
        }
        Ok(out)
    }

    fn workbook(&mut self, w: &WindowRec, name: &str, book_id: WindowId) -> Result<Workbook> {
        // Sheets are ordered by the index in the layer header (0x12D), which is also the `@N`
        // number in the dataset names; the order the layers are stored in is a different one
        // (last used first). Layers of old files have no such byte and keep their file order.
        let mut sheets: Vec<(usize, Worksheet)> = Vec::new();
        for (pos, layer) in w.layers.iter().enumerate() {
            let lh = Fields::new(&layer.header, "worksheet layer header");
            let sheet_index = if lh.len() > 0x12D {
                usize::from(lh.u8(0x12D)?)
            } else {
                pos
            };
            let sheet_name = if lh.len() >= 0xD2 + 32 {
                self.cp.decode_cstr(lh.bytes(0xD2, 32)?)
            } else {
                String::new()
            };
            let mut columns = Vec::new();
            for curve in &layer.curves {
                let ch = Fields::new(&curve.header, "column header");
                let id = ch.u16(4)? as usize;
                if id == 0 || id > self.ds.len() {
                    return Err(Error::value(
                        ch.at(4),
                        format!("column refers to dataset {id}, file has {}", self.ds.len()),
                    ));
                }
                let di = id - 1;
                let info = &self.ds[di];
                if info.kind != DsKind::Column || lower(&info.book) != lower(name) {
                    return Err(Error::structure(
                        ch.at(4),
                        format!(
                            "column of workbook {name:?} refers to dataset {:?}",
                            info.name
                        ),
                    ));
                }
                let mut col_name = self
                    .cp
                    .decode_cstr(ch.bytes(0x12, 12)?.split(|&b| b == 0).next().unwrap_or(&[]));
                // The header field holds 11 characters; the dataset name keeps the full short
                // name. When the header name is a prefix of it, the dataset's is the real one.
                if let Some(p) = info.name.rfind('_') {
                    let full = &info.name[p + 1..];
                    let full = full.split('@').next().unwrap_or(full);
                    if full.len() > col_name.len()
                        && full.starts_with(&col_name)
                        && col_name.len() == 11
                    {
                        col_name = full.to_string();
                    }
                }
                let code = ch.u8(0x11)?;
                let designation = designation(code).ok_or_else(|| {
                    Error::value(ch.at(0x11), format!("unknown column designation {code}"))
                })?;
                let width = if ch.len() >= CURVE_WIDTH + 2 {
                    ch.u16(CURVE_WIDTH)?
                } else {
                    0
                };
                let hidden = ch.len() > CURVE_FLAGS && ch.u8(CURVE_FLAGS)? & CURVE_SHOWN == 0;
                let c1 = ch.u8(0x1E)?;
                let text_numeric = c1 & 0x0F == 0x09;
                let mut notes = Vec::new();
                let data = column_values(info, text_numeric, self.cp, &mut notes)?;
                self.warnings.extend(notes);
                let mask = column_mask(info, &data, &mut self.warnings);
                let (long_name, units, comments) = column_label(&curve.data.payload, self.cp);
                let formula = crate::colformula::find(&layer.annotations, &col_name, self.cp)
                    .and_then(|(_, f)| f)
                    .map(Box::new);
                let cref = ColumnRef {
                    book: name.to_string(),
                    book_id,
                    sheet: sheet_name.clone(),
                    column: col_name.clone(),
                };
                if self.col_of_ds.insert(di, cref.clone()).is_some() {
                    return Err(Error::structure(
                        ch.at(4),
                        format!("dataset {} is used by two columns", di + 1),
                    ));
                }
                self.ds_of_col.insert(cref, di);
                columns.push(Column {
                    name: col_name,
                    long_name,
                    units,
                    comments,
                    designation,
                    data,
                    mask,
                    formula,
                    width,
                    hidden,
                    sampling: crate::graph::sampling(&info.rec.header.payload),
                });
            }
            sheets.push((
                sheet_index,
                Worksheet {
                    name: sheet_name,
                    columns,
                },
            ));
        }
        sheets.sort_by_key(|(i, _)| *i);
        let sheets = sheets.into_iter().map(|(_, s)| s).collect();
        Ok(Workbook {
            id: book_id,
            name: name.to_string(),
            label: self.window_label(w),
            sheets,
        })
    }

    pub(crate) fn annotation_name(&self, a: &AnnotationRec) -> Result<String> {
        let h = Fields::new(&a.header, "annotation header");
        // Older files have a shorter header: the name field is whatever is left.
        let n = h.len().saturating_sub(0x46).min(41);
        Ok(self.cp.decode_cstr(h.bytes(0x46, n)?))
    }

    /// Reads the text of annotation block 1 as a number (matrix extents are stored as text).
    fn annotation_number(&self, a: &AnnotationRec) -> Result<f64> {
        let text = self.cp.decode_cstr(&a.block1.payload);
        text.trim().parse::<f64>().map_err(|_| {
            Error::value(
                a.block1.payload_offset(),
                format!("matrix extent {text:?} is not a number"),
            )
        })
    }

    fn matrix(&mut self, w: &WindowRec, name: &str, id: WindowId) -> Result<MatrixBook> {
        let key = lower(name);
        // Sheets are stored as datasets `Name`, `Name@2`, ... in order.
        let sheet_ds: Vec<usize> = self
            .ds
            .iter()
            .enumerate()
            .filter(|(_, d)| {
                d.kind != DsKind::Column
                    && d.dtype != 0x6081
                    && lower(d.name.split('@').next().unwrap_or("")) == key
            })
            .map(|(i, _)| i)
            .collect();
        let same_name = self
            .rf
            .windows
            .iter()
            .filter(|x| self.window_name(x).is_ok_and(|n| lower(&n) == key))
            .count();
        if same_name > 1 {
            // The file ties a matrix's data to it by name only: with two windows of the name,
            // which datasets are this one's cannot be told, so it is left empty, not guessed.
            self.warn(
                w.header.offset,
                name,
                "another window has this name: the file names a matrix's data only by its name, so which data are this one's cannot be told; the matrix is left empty",
            );
            return Ok(MatrixBook {
                id,
                name: name.to_string(),
                label: self.window_label(w),
                sheets: Vec::new(),
            });
        }
        if sheet_ds.len() != w.layers.len() {
            return Err(Error::structure(
                w.header.offset,
                format!(
                    "matrix {name:?} has {} layers and {} datasets",
                    w.layers.len(),
                    sheet_ds.len()
                ),
            ));
        }
        let mut sheets = Vec::new();
        for (layer, &di) in w.layers.iter().zip(&sheet_ds) {
            let lh = Fields::new(&layer.header, "matrix layer header");
            let mut columns = lh.u16(0x2B)? as usize;
            let mut rows = lh.u16(0x52)? as usize;
            let sheet_name = if lh.len() > 0xD2 {
                self.cp
                    .decode_cstr(lh.bytes(0xD2, (lh.len() - 0xD2).min(32))?)
            } else {
                self.ds[di].name.clone()
            };
            let mut values = matrix_values(&self.ds[di])?;
            if values.len() != rows * columns {
                // `17879999__TiO2 DHQ 457nm_final.opj` holds three matrices whose data block is
                // one zero int32 while the layer says 643 x 642: the values are not in the file,
                // so the sheet is shown empty rather than the project refused.
                self.warn(
                    self.ds[di].rec.data.offset,
                    name,
                    format!(
                        "sheet {sheet_name:?}: the data block holds {} values, not {rows} rows x {columns} columns = {}; the sheet is left empty",
                        values.len(),
                        rows * columns
                    ),
                );
                (rows, columns) = (0, 0);
                values.clear();
            }
            self.matrix_of_ds.insert(
                di,
                ColumnRef {
                    book: name.to_string(),
                    book_id: id,
                    sheet: sheet_name.clone(),
                    column: String::new(),
                },
            );
            let mut ext = [None::<f64>; 4];
            for a in &layer.annotations {
                let slot = match self.annotation_name(a)?.as_str() {
                    "X1" => 0,
                    "X2" => 1,
                    "Y1" => 2,
                    "Y2" => 3,
                    _ => continue,
                };
                ext[slot] = Some(self.annotation_number(a)?);
            }
            let [x1, x2, y1, y2] = ext;
            let (Some(x1), Some(x2), Some(y1), Some(y2)) = (x1, x2, y1, y2) else {
                // No extent annotations: the matrix maps its columns and rows to 1..=n.
                self.warn(
                    layer.header.offset,
                    name,
                    format!("sheet {sheet_name:?} has no X1/X2/Y1/Y2 extent annotations; extents set to the index range 1..=n"),
                );
                sheets.push(MatrixSheet {
                    name: sheet_name,
                    rows,
                    columns,
                    values,
                    x: (1.0, columns as f64),
                    y: (1.0, rows as f64),
                });
                continue;
            };
            sheets.push(MatrixSheet {
                name: sheet_name,
                rows,
                columns,
                values,
                x: (x1, x2),
                y: (y1, y2),
            });
        }
        Ok(MatrixBook {
            id,
            name: name.to_string(),
            label: self.window_label(w),
            sheets,
        })
    }

    /// The notes, numbered after `ids_before` window ids in file order (the Results Log, which is
    /// not a window, keeps its number).
    fn notes(&mut self, ids_before: usize) -> Result<Vec<Note>> {
        let mut out = Vec::new();
        let Some(list) = &self.rf.notes else {
            return Ok(out);
        };
        for (j, n) in list.iter().enumerate() {
            if let Some(mut note) = self.note(n)? {
                note.id = WindowId(u32::try_from(ids_before + j + 1).unwrap_or(u32::MAX));
                out.push(note);
            }
        }
        Ok(out)
    }

    fn note(&self, n: &NoteRec) -> Result<Option<Note>> {
        let h = Fields::new(&n.header, "note header");
        let right = h.i32(8)?;
        let bottom = h.i32(12)?;
        // The Results Log has an all-zero frame and is not a window of the project.
        if right as i16 == 0 || bottom as i16 == 0 {
            return Ok(None);
        }
        let name = self.cp.decode_cstr(&n.label.payload);
        let c = &n.contents.payload;
        let labellen = if h.len() >= 0x3F {
            h.u32(0x3C)? as usize
        } else {
            0
        };
        let body: &[u8] = if labellen > 1 {
            c.get(labellen..).ok_or_else(|| {
                Error::bad_size(
                    n.contents.offset,
                    "note contents",
                    format!("at least the label length {labellen}"),
                    c.len(),
                )
            })?
        } else {
            c
        };
        Ok(Some(Note {
            id: WindowId::NONE,
            name,
            text: decode_text_cstr(self.cp, body),
        }))
    }

    fn folders(&mut self, windows: Vec<Option<Window>>, notes: Vec<Note>) -> Result<Folder> {
        let mut pl = Placement {
            seen_w: vec![false; windows.len()],
            windows,
            seen_n: vec![false; notes.len()],
            notes: notes.into_iter().map(Some).collect(),
        };
        let Some(tree) = &self.rf.tree else {
            // Old files have no project tree: every window sits in one root folder.
            let mut root = Folder::default();
            root.windows.extend(pl.windows.into_iter().flatten());
            root.windows
                .extend(pl.notes.into_iter().flatten().map(Window::Note));
            return Ok(root);
        };
        let mut root = self.folder(&tree.root, &mut pl)?;
        // A single-window file (`.ogg`, `.ogwu`, ...) has a tree that lists nothing.
        let lists_any = pl.seen_w.contains(&true) || pl.seen_n.contains(&true);
        for i in 0..pl.windows.len() {
            if pl.seen_w[i] {
                continue;
            }
            if let Some(w) = pl.windows[i].take() {
                let off = self.rf.windows[i].header.offset;
                if lists_any {
                    self.say(
                        Severity::Trace,
                        off,
                        "project tree",
                        "window is not listed in the project tree; placed in the root folder",
                    );
                }
                root.windows.push(w);
            }
        }
        for i in 0..pl.notes.len() {
            if pl.seen_n[i] {
                continue;
            }
            if let Some(n) = pl.notes[i].take() {
                if lists_any {
                    self.say(
                        Severity::Trace,
                        0,
                        "project tree",
                        format!(
                            "note {:?} is not listed in the project tree; placed in the root folder",
                            n.name
                        ),
                    );
                }
                root.windows.push(Window::Note(n));
            }
        }
        Ok(root)
    }

    fn folder(&mut self, f: &crate::records::FolderRec, pl: &mut Placement) -> Result<Folder> {
        let mut out = Folder {
            name: self.cp.decode_cstr(&f.name.payload),
            ..Folder::default()
        };
        for leaf in &f.files {
            let d = Fields::new(&leaf.data, "project tree leaf");
            let kind = d.u32(0)?;
            let id = d.u32(4)? as usize;
            if kind == 0x10_0000 {
                if id >= pl.notes.len() {
                    return Err(Error::value(
                        d.at(4),
                        format!("tree refers to note {id}, file has {}", pl.notes.len()),
                    ));
                }
                if std::mem::replace(&mut pl.seen_n[id], true) {
                    return Err(Error::structure(
                        d.at(4),
                        format!("note {id} is listed twice in the project tree"),
                    ));
                }
                if let Some(n) = pl.notes[id].take() {
                    out.windows.push(Window::Note(n));
                }
            } else {
                if id >= pl.windows.len() {
                    return Err(Error::value(
                        d.at(4),
                        format!("tree refers to window {id}, file has {}", pl.windows.len()),
                    ));
                }
                if std::mem::replace(&mut pl.seen_w[id], true) {
                    return Err(Error::structure(
                        d.at(4),
                        format!("window {id} is listed twice in the project tree"),
                    ));
                }
                // A window that did not decode was skipped with a warning of its own.
                if let Some(w) = pl.windows[id].take() {
                    out.windows.push(w);
                }
            }
        }
        for sub in &f.folders {
            out.folders.push(self.folder(sub, pl)?);
        }
        Ok(out)
    }
}

struct Placement {
    windows: Vec<Option<Window>>,
    seen_w: Vec<bool>,
    notes: Vec<Option<Note>>,
    seen_n: Vec<bool>,
}

/// A matrix sheet's values as doubles, from the data block and the dataset's value type.
pub(crate) fn matrix_values(info: &DsInfo<'_>) -> Result<Vec<f64>> {
    let d = &info.rec.data;
    let vs = info.valuesize;
    let p = &d.payload;
    if !p.len().is_multiple_of(vs) {
        return Err(Error::bad_size(
            d.offset,
            "matrix data block",
            format!("a multiple of the value size {vs}"),
            p.len(),
        ));
    }
    let n = p.len() / vs;
    let unsigned = info.dtype_u == 8;
    let want = |size: usize| -> Result<()> {
        if vs == size {
            Ok(())
        } else {
            Err(Error::value(
                d.payload_offset(),
                format!(
                    "matrix data type 0x{:04x} with value size {vs}, expected {size}",
                    info.dtype
                ),
            ))
        }
    };
    let chunk = |i: usize| &p[i * vs..(i + 1) * vs];
    Ok(match info.dtype {
        0x6001 => {
            want(8)?;
            (0..n)
                .map(|i| f64::from_le_bytes(chunk(i).try_into().expect("8")))
                .collect()
        }
        0x6003 => {
            want(4)?;
            (0..n)
                .map(|i| f64::from(f32::from_le_bytes(chunk(i).try_into().expect("4"))))
                .collect()
        }
        0x6801 => {
            want(4)?;
            (0..n)
                .map(|i| {
                    let b: [u8; 4] = chunk(i).try_into().expect("4");
                    if unsigned {
                        f64::from(u32::from_le_bytes(b))
                    } else {
                        f64::from(i32::from_le_bytes(b))
                    }
                })
                .collect()
        }
        0x6803 => {
            want(2)?;
            (0..n)
                .map(|i| {
                    let b: [u8; 2] = chunk(i).try_into().expect("2");
                    if unsigned {
                        f64::from(u16::from_le_bytes(b))
                    } else {
                        f64::from(i16::from_le_bytes(b))
                    }
                })
                .collect()
        }
        0x6821 => {
            want(1)?;
            (0..n)
                .map(|i| {
                    if unsigned {
                        f64::from(chunk(i)[0])
                    } else {
                        f64::from(chunk(i)[0] as i8)
                    }
                })
                .collect()
        }
        t => {
            return Err(Error::value(
                d.payload_offset(),
                format!("unknown matrix data type 0x{t:04x}"),
            ));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_comma_in_the_version_number() {
        assert!(version_has_comma(b"CPYUA 4,3268 193"));
        assert!(!version_has_comma(b"CPYUA 4.3683 132"));
        assert!(!version_has_comma(b"CPYA 4.2673 188#\n"));
        assert!(!version_has_comma(b"CPYUA"));
        assert!(!version_has_comma(b"CPYUA x,y 1"));
    }

    #[test]
    fn column_label_splits_name_units_comments() {
        let cp = CodePage::Windows1252;
        let (l, u, c) = column_label(b"Capacity\r\nwt%\r\n25 \xb0C@${[0|4|x]}", cp);
        assert_eq!((l.as_str(), u.as_str()), ("Capacity", "wt%"));
        assert_eq!(
            c,
            "25 \u{b0}C\r\n".trim_end_matches("\r\n").to_string() + ""
        );
    }

    #[test]
    fn empty_label_is_three_empty_strings() {
        assert_eq!(
            column_label(b"", CodePage::Windows1252),
            (String::new(), String::new(), String::new())
        );
    }

    #[test]
    fn utf8_text_in_a_1252_file_is_read_only_when_provably_utf8() {
        let cp = CodePage::Windows1252;
        assert_eq!(
            decode_text(cp, b"(0.101\xc2\xb10.003) deg"),
            "(0.101\u{b1}0.003) deg"
        );
        // A lone high byte, or one before a letter, is Windows-1252.
        assert_eq!(decode_text(cp, b"25 \xb0C"), "25 \u{b0}C");
        assert_eq!(decode_text(cp, b"\xe4pfel"), "\u{e4}pfel");
        assert_eq!(decode_text_cstr(cp, b"ab\xc2\xb1\0zz"), "ab\u{b1}");
    }

    #[test]
    fn a_version_line_without_revision_reads_as_revision_0() {
        let v = parse_version_line(b"CPYA 4,2625 #\n").unwrap();
        assert_eq!((v.build.as_str(), v.revision), ("4,2625", 0));
        assert_eq!(
            parse_version_line(b"CPYA 4.2878 724#").unwrap().revision,
            724
        );
        assert!(parse_version_line(b"CPYA 4,2625 x#").is_err());
        assert!(parse_version_line(b"CPYA 4,2625").is_err());
    }

    fn dataset(dtype: u16, valuesize: u8, data: Vec<u8>) -> DatasetRec {
        let mut h = vec![0u8; 0x71];
        h[0x16..0x18].copy_from_slice(&dtype.to_le_bytes());
        h[DS_VALUESIZE_OFF] = valuesize;
        h[DS_NAME_OFF..DS_NAME_OFF + 7].copy_from_slice(b"Book1_A");
        let rec = |payload| crate::records::Record { offset: 0, payload };
        DatasetRec {
            header: rec(h),
            data: rec(data),
            mask: rec(Vec::new()),
        }
    }

    fn read(rec: &DatasetRec, text_numeric: bool) -> (Result<ColumnData>, Vec<Warning>) {
        let info = ds_info(rec, CodePage::Windows1252).unwrap();
        let mut notes = Vec::new();
        let data = column_values(&info, text_numeric, CodePage::Windows1252, &mut notes);
        (data, notes)
    }

    #[test]
    fn a_0x0e_text_cell_is_kept_as_text_with_a_warning() {
        // Two cells of 10 bytes: `0e 7f 7f 7f "ado"` (16882143__F5_A.opj) and a number.
        let mut cells = vec![1, 0, 0x0E, 0x7F, 0x7F, 0x7F, b'a', b'd', b'o', 0];
        cells.extend([0, 0]);
        cells.extend(2.5f64.to_le_bytes());
        let (data, notes) = read(&dataset(0x6121, 10, cells), false);
        assert_eq!(
            data.unwrap(),
            ColumnData::Mixed(vec![
                Cell::Text("\u{e}\u{7f}\u{7f}\u{7f}ado".into()),
                Cell::Number(2.5)
            ])
        );
        assert_eq!(notes.len(), 1);
        assert!(
            notes[0].message.contains("[0e, 7f, 7f, 7f, 61, 64, 6f]"),
            "{}",
            notes[0].message
        );
    }

    #[test]
    fn a_0x0e_after_the_nul_is_left_over_and_not_read() {
        // `18757474__viscosity curves.opj`: the text ends at the NUL, a 0x0E follows.
        let cells = vec![1, 0, b'a', b'b', 0, 0x0E, 0x0E, 0, 0, 0];
        let (data, notes) = read(&dataset(0x6121, 10, cells), false);
        assert_eq!(data.unwrap(), ColumnData::Text(vec!["ab".into()]));
        assert!(notes.is_empty());
    }

    #[test]
    fn a_narrow_text_column_is_text_not_a_matrix() {
        // `18760052__thesis.opju`: type 0x6021 with cells two bytes wide.
        let (data, _) = read(&dataset(0x6021, 2, b"a\0b\0".to_vec()), false);
        assert_eq!(
            data.unwrap(),
            ColumnData::Text(vec!["a".into(), "b".into()])
        );
        // An integer type of the same width stays a number.
        let (data, _) = read(&dataset(0x6803, 2, vec![7, 0]), false);
        assert_eq!(data.unwrap(), ColumnData::Numeric(vec![7.0]));
    }
}
