//! Reader and writer for Origin `.opj` project files.
//!
//! Two layers:
//!
//! * [`RecordFile`] reads a file into the tree of records it is made of, with their exact
//!   bytes, and writes it back. An unchanged tree reproduces the input byte for byte; whatever
//!   the codec does not understand (attachments at the end of the file, every header field it
//!   does not read) is kept as it was.
//! * [`Opj`] wraps a `RecordFile` and decodes it into an [`exodus_model::Project`], and lets
//!   a column's values be replaced so that only that column's dataset records change.
//!
//! The record framing is a seam ([`Framing`]): `.opj` frames records raw, `.opju` uses the
//! zero-run token framing ([`OpjuFraming`]). [`Opju`] reads `.opju` files: the file layout,
//! the column records of the preview block and their FPC-compressed values.

mod axis_flags;
pub mod blob;
pub mod cellformula;
pub mod codepage;
mod colformula;
pub mod decode;
mod emf;
pub mod encode;
pub mod error;
pub mod fidelity;
mod fields;
mod filter;
mod font;
mod fontcp;
pub mod fpc;
pub mod framing;
mod function;
mod graph;
mod graph3d;
mod graph_area;
mod graph_blank;
mod graph_box;
mod graph_by_column;
mod graph_codes;
mod graph_fill;
mod graph_gradient;
mod graph_labels;
mod graph_points;
mod graph_poly;
mod graph_table;
mod graph_tick_table;
mod graph_xyz;
mod inflate;
mod jpeg;
pub mod kinds;
mod layout;
pub mod mask;
mod matrix_picture;
pub mod opju;
mod opju_attrs;
pub mod opju_placement;
mod opju_project;
mod opju_strings;
mod opju_thumbs;
pub mod opju_tree;
mod picture;
mod png;
pub mod records;
mod ref_lines;
pub mod report;
mod right_y;
mod scale_labels;
mod svg_in;
mod virtual_matrix;
pub mod write;

pub use blob::Skip;
pub use codepage::CodePage;
pub use decode::{Decoded, HiddenPlot, HiddenPlots, Warning, parse_version_line};
pub use error::{Error, ErrorKind, Result};
pub use framing::{Framing, OpjFraming, OpjuFraming};
pub use opju::{Opju, OpjuColumn};
pub use opju_placement::{PixelRect, PlacedKind, TitleMode, WindowPlacement, WindowState};
pub use opju_thumbs::MAX_THUMBNAILS;
pub use records::RecordFile;
pub use write::{
    Applied, AxisSupport, FolderPath, GraphAxis, NewColumn, NewSheet, ProjectEdit, TreeEdit,
    WindowProperties, apply_tree_edit, graph_differs, has_fill_field, short_name_refusal,
    window_properties,
};

/// Inflates a raw DEFLATE stream (RFC 1951, the form a zip entry holds); output above `max_out`
/// bytes is an error, so a hostile stream cannot grow without bound.
pub fn inflate_raw(data: &[u8], max_out: usize) -> std::result::Result<Vec<u8>, String> {
    inflate::inflate(data, max_out).map_err(|e| e.to_string())
}

use decode::{Decoder, DsKind};
use exodus_model::{ColumnData, ColumnRef, MISSING};

/// A parsed `.opj` file.
#[derive(Debug)]
pub struct Opj {
    records: RecordFile,
}

impl Opj {
    /// Parses `.opj` bytes with the raw `.opj` framing.
    pub fn parse(bytes: &[u8]) -> Result<Opj> {
        Ok(Opj {
            records: RecordFile::parse(bytes)?,
        })
    }

    /// Parses bytes with another framing (the seam `.opju` uses).
    pub fn parse_with(bytes: &[u8], framing: Box<dyn Framing>) -> Result<Opj> {
        Ok(Opj {
            records: RecordFile::parse_with(bytes, framing)?,
        })
    }

    /// The record tree.
    pub fn records(&self) -> &RecordFile {
        &self.records
    }

    /// Writes the file. Unchanged, this is the input byte for byte.
    pub fn to_bytes(&self) -> Vec<u8> {
        self.records.to_bytes()
    }

    /// Decodes the project into the model.
    pub fn project(&self) -> Result<Decoded> {
        self.project_as(true)
    }

    /// [`Opj::project`]; with `evaluate` false, cell formulas and links keep their text (as
    /// the file stores them).
    fn project_as(&self, evaluate: bool) -> Result<Decoded> {
        let mut d = Decoder::new(&self.records)?;
        let mut project = d.project()?;
        let file = || self.to_bytes();
        let reports = report::Lazy::new(&file, &self.records);
        let referenced = if evaluate {
            cellformula::evaluate_with(
                &mut project,
                &Default::default(),
                Some(&reports),
                &mut d.warnings,
            )
        } else {
            Default::default()
        };
        graph_codes::attach(&mut project, &mut d.warnings, &reports);
        graph_table::attach(
            &mut project,
            std::mem::take(&mut d.tables),
            &mut d.warnings,
            &reports,
        );
        d.warnings.append(&mut d.font_warnings);
        graph_blank::note(&project, &self.records.windows, &mut d.warnings);
        Ok(Decoded {
            project,
            warnings: d.warnings,
            hidden_plots: d.hidden,
            point_values: d.point_values,
            referenced,
        })
    }

    /// Replaces the values of one worksheet column and nothing else: only that column's
    /// dataset (its header row counts and its data block) changes; every other byte of the
    /// file stays as it was.
    ///
    /// Only 8-byte numeric columns can be edited. Text and mixed columns, and any change the
    /// column's stored layout cannot hold, are refused with [`ErrorKind::Edit`].
    pub fn set_column(&mut self, target: &ColumnRef, data: &ColumnData) -> Result<()> {
        let di = {
            let mut d = Decoder::new(&self.records)?;
            d.project()?;
            *d.ds_of_col.get(target).ok_or_else(|| {
                Error::new(
                    0,
                    ErrorKind::Edit(format!(
                        "no column {} in sheet {:?} of workbook {:?}",
                        target.column, target.sheet, target.book
                    )),
                )
            })?
        };
        let ColumnData::Numeric(values) = data else {
            return Err(Error::new(
                0,
                ErrorKind::Edit("only numeric column data can be written back".into()),
            ));
        };
        let rec = &mut self.records.datasets[di];
        let info = decode::ds_info(rec, CodePage::default())?;
        if info.kind != DsKind::Column || info.valuesize != 8 {
            return Err(Error::new(
                rec.header.offset,
                ErrorKind::Edit(format!(
                    "column is stored with value size {}; only 8-byte numeric columns can be edited",
                    info.valuesize
                )),
            ));
        }
        let n = i32::try_from(values.len())
            .map_err(|_| Error::new(rec.header.offset, ErrorKind::Edit("too many rows".into())))?;
        let valid = |v: &&f64| v.to_bits() != MISSING.to_bits();
        let first = values
            .iter()
            .position(|v| valid(&v))
            .map_or(0, |i| i as i32);
        let last = values
            .iter()
            .rposition(|v| valid(&v))
            .map_or(0, |i| i as i32 + 1);
        let mut bytes = Vec::with_capacity(values.len() * 8);
        for v in values {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        let h = &mut rec.header.payload;
        h[0x19..0x1D].copy_from_slice(&n.to_le_bytes());
        h[0x1D..0x21].copy_from_slice(&first.to_le_bytes());
        h[0x21..0x25].copy_from_slice(&last.to_le_bytes());
        rec.data.payload = bytes;
        Ok(())
    }
}

/// Whether bytes are `.opju`: the first line starts `CPYUA` and, unlike a Unicode `.opj`,
/// does not end with `#`.
fn is_opju(bytes: &[u8]) -> bool {
    let line = &bytes[..bytes.len().min(64)];
    let line = line.split(|&b| b == b'\n').next().unwrap_or_default();
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    line.starts_with(b"CPYUA") && !line.ends_with(b"#")
}

/// Where each window and note of an `.opj` or `.opju` file sat in Origin's MDI area, its
/// state and its folder (see [`WindowPlacement`]).
pub fn read_placements(bytes: &[u8]) -> Result<Vec<WindowPlacement>> {
    if is_opju(bytes) {
        return Ok(Opju::parse(bytes)?.placements());
    }
    Ok(opju_placement::placements_opj(Opj::parse(bytes)?.records()))
}

/// The thumbnail Origin stored for each window of an `.opju` file: `(window name, PNG)`, in
/// file order, at most [`MAX_THUMBNAILS`]. An `.opj` stores none and gives an
/// empty list.
pub fn read_thumbnails(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    if is_opju(bytes) {
        return Ok(opju_thumbs::thumbnails(Opju::parse(bytes)?.tree()));
    }
    Ok(Vec::new())
}

pub use matrix_picture::MatrixPicture;

/// The warnings, as graph name and message, that follow from the cells of a project (a plot
/// without values or off the axes, a box of one value). The check after a save compares them
/// between the edited project and the file read back.
#[doc(hidden)]
pub fn data_findings(project: &exodus_model::Project) -> Vec<(String, String)> {
    graph_blank::findings(project)
        .into_iter()
        .map(|(_, name, _, message)| (name.to_string(), message))
        .chain(graph_labels::data_findings(project))
        .collect()
}

/// The pictures stored with the matrix windows named in `matrices` (image matrices, whose
/// value block can be empty). A window without one is left out.
pub fn read_matrix_pictures(bytes: &[u8], matrices: &[String]) -> Result<Vec<MatrixPicture>> {
    matrix_picture::matrix_pictures(bytes, matrices)
}

/// The record tree of `.opj` or `.opju` bytes in the `.opj` record types: what the decoder
/// reads, for research and tools. Column values of an `.opju` are not in it.
pub fn read_records(bytes: &[u8]) -> Result<RecordFile> {
    if is_opju(bytes) {
        return Ok(opju_project::record_file(&Opju::parse(bytes)?));
    }
    RecordFile::parse(bytes)
}

/// A project read in one parse: the decoded model and what was left out, and where each
/// window sat in Origin.
#[derive(Debug)]
pub struct ProjectFile {
    pub decoded: Decoded,
    /// From the back of Origin's window stack to the front, windows first, then notes.
    pub placements: Vec<WindowPlacement>,
    /// The folder Project Explorer showed, by the index of each subfolder from the root.
    pub current_folder: Option<Vec<usize>>,
    /// Every graph window with how far Exodus draws it faithfully and Origin's own thumbnail
    /// of it ([`fidelity`]).
    pub previews: Vec<fidelity::GraphPreview>,
}

/// Decodes `.opj` or `.opju` bytes (told apart by the first line) into a project, what was
/// left out, and the window placements, parsing the file once. [`read_project`] and
/// [`read_placements`] each give one part of it.
pub fn read_project_file(bytes: &[u8]) -> Result<ProjectFile> {
    if is_opju(bytes) {
        let o = Opju::parse(bytes)?;
        let mut decoded = opju_project::project(&o)?;
        decoded.warnings.extend(filter::warnings(bytes));
        let starts: Vec<usize> = o.tree().windows.iter().map(|w| w.header.offset).collect();
        let previews = fidelity::previews(
            &decoded.project,
            &decoded.warnings,
            &starts,
            &opju_thumbs::by_window(o.tree()),
        );
        return Ok(ProjectFile {
            decoded,
            placements: o.placements(),
            current_folder: opju_placement::current_folder(o.tree()),
            previews,
        });
    }
    let opj = Opj::parse(bytes)?;
    let mut decoded = opj.project()?;
    decoded.warnings.extend(filter::warnings(bytes));
    let starts: Vec<usize> = opj
        .records()
        .windows
        .iter()
        .map(|w| w.header.offset)
        .collect();
    let previews = fidelity::previews(&decoded.project, &decoded.warnings, &starts, &[]);
    Ok(ProjectFile {
        decoded,
        placements: opju_placement::placements_opj(opj.records()),
        current_folder: opju_placement::current_folder_opj(opj.records()),
        previews,
    })
}

/// Decodes `.opj` or `.opju` bytes (told apart by the first line) into a project, and what
/// was left out.
pub fn read_project(bytes: &[u8]) -> Result<Decoded> {
    read_project_file(bytes).map(|f| f.decoded)
}

/// [`read_project`] with every cell as the file stores it: a cell formula or link is its text,
/// not evaluated (`docs/format/opju.md`, "Cell formulas and links"). A check of a saved file
/// compares formula cells this way: Origin recomputes them on open from the text.
pub fn read_project_stored(bytes: &[u8]) -> Result<Decoded> {
    if is_opju(bytes) {
        return opju_project::project_with(&Opju::parse(bytes)?, None, false);
    }
    Opj::parse(bytes)?.project_as(false)
}
