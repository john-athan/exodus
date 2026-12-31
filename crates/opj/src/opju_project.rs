//! An `.opju` file as a [`Project`]: the record tree of [`crate::opju_tree`] turned into the
//! `.opj` record types, so the `.opj` decoder (workbooks, matrices, graphs, notes, folders)
//! reads it unchanged.
//!
//! Three things differ from `.opj` and are bridged here:
//!
//! * Values are FPC blobs, not raw cells. The decoder sees empty data blocks for worksheet
//!   columns, and the decoded blob replaces each column's data afterwards; a matrix sheet's
//!   blob is decoded first and handed over as 8-byte doubles.
//! * Names and labels are UTF-8 ([`CodePage::Utf8`]).
//! * A window's label, a sheet's name and a column's label block sit in records of their
//!   own; they are written into the places the `.opj` decoder reads them from (window header
//!   at 0xC3, layer header at 0xD2, the curve data block without its length prefix).

use crate::blob;
use crate::codepage::CodePage;
use crate::decode::{
    DS_NAME_OFF, DS_VALUESIZE_OFF, Decoded, Decoder, DsKind, PointValues, Warning, ds_info,
};
use crate::error::Result;
use crate::framing::OpjFraming;
use crate::opju::Opju;
use crate::opju_strings;
use crate::opju_tree::{self, AnnotationNode, DatasetNode, FolderNode, Frame, Rec, Tree};
use crate::records::{
    AnnotationRec, Block2, CurveRec, DatasetRec, FolderRec, LayerRec, LeafRec, NoteRec, Parameter,
    Record, RecordFile, TreeRec, WindowRec,
};
use crate::virtual_matrix;
use exodus_model::Severity;
use exodus_model::{ColumnData, ColumnRef, Folder, Window};
use std::collections::HashMap;

/// Where the `.opj` decoder reads a window's label.
const WINDOW_LABEL_OFF: usize = 0xC3;
/// Where it reads a worksheet or matrix sheet's name, and how long the field is.
const SHEET_NAME_OFF: usize = 0xD2;
const SHEET_NAME_LEN: usize = 32;
/// Data type of a matrix of doubles.
const DTYPE_F64: u16 = 0x6001;

fn rec(r: &Rec) -> Record {
    Record {
        offset: r.offset,
        payload: r.payload.clone(),
    }
}

fn empty(offset: usize) -> Record {
    Record {
        offset,
        payload: Vec::new(),
    }
}

/// A worksheet column's label block without the varint length in front of it.
/// A worksheet column's label record holds token-coded text (`long\r\nunits\r\ncomments\0`
/// and what follows). Reading the first token as a length, as before, cut every label at its
/// first run of three equal bytes and at 127 bytes: 774 labels of the corpus read wrong
/// (`11181663__LocakThickness.opju`: `mu = 0.000000` read as `mu = 0.`).
fn label_block(r: &Rec) -> Record {
    let p = &r.payload;
    let payload = match r.frame {
        Frame::Empty => Vec::new(),
        _ => opju_tree::tokens(p, r.offset).unwrap_or_else(|_| p.clone()),
    };
    Record {
        offset: r.offset,
        payload,
    }
}

fn annotation(a: &AnnotationNode) -> AnnotationRec {
    AnnotationRec {
        header: rec(&a.header),
        block1: rec(&a.block1),
        block2: Block2::Data(rec(&a.block2)),
        block3: rec(&a.block3),
    }
}

fn folder(f: &FolderNode) -> FolderRec {
    FolderRec {
        header: rec(&f.header),
        name: Record {
            offset: f.header.offset,
            payload: f.name.clone(),
        },
        props: f.props.iter().map(rec).collect(),
        files: f
            .leaves
            .iter()
            .map(|l| LeafRec {
                pre: empty(l.offset),
                data: rec(l),
            })
            .collect(),
        folders: f.folders.iter().map(folder).collect(),
    }
}

/// `bytes` written over `h[at..at + len]`, NUL padded; a header too short is padded first.
fn put(h: &mut Vec<u8>, at: usize, len: usize, bytes: &[u8]) {
    if h.len() < at + len {
        h.resize(at + len, 0);
    }
    let n = bytes.len().min(len - 1);
    h[at..at + n].copy_from_slice(&bytes[..n]);
    h[at + n..at + len].fill(0);
}

/// The values of each dataset: from the column records validation found, else decoded from
/// the blob the walk placed. The memory of all of them together stays within the file budget.
fn values(o: &Opju, t: &Tree, warnings: &mut Vec<Warning>) -> Vec<Option<ColumnData>> {
    let found: HashMap<usize, &ColumnData> = o
        .columns()
        .iter()
        .filter_map(|c| c.data.as_ref().ok().map(|d| (c.offset, d)))
        .collect();
    let mut budget = blob::MAX_FILE_BYTES;
    let block = o.block();
    let base = o.block_offset();
    t.datasets
        .iter()
        .map(|d| {
            if let Some(&data) = found.get(&d.header.offset) {
                budget = budget.saturating_sub(blob::cost(data));
                return Some(data.clone());
            }
            let (at, len) = d.blob;
            if len == 0 {
                return None;
            }
            let rows = d
                .header
                .payload
                .get(0x19..0x1D)
                .map_or(0, |b| u32::from_le_bytes(b.try_into().expect("4 bytes")));
            let bytes = &block[at - base..at - base + len];
            let strings = (bytes.first() == Some(&4))
                .then(|| opju_strings::string_set(&d.extras))
                .flatten();
            let decoded = blob::Layout::of_header(&d.header.payload)
                .and_then(|l| blob::decode_as(bytes, rows, budget, strings.as_deref(), l));
            match decoded {
                Ok((data, _)) => {
                    budget = budget.saturating_sub(blob::cost(&data));
                    Some(data)
                }
                // Its cells are in a worksheet: nothing is left out.
                Err(_) if virtual_series(o, d).is_some() => None,
                Err(skip) => {
                    let name = CodePage::Utf8
                        .decode_cstr(d.header.payload.get(DS_NAME_OFF..).unwrap_or_default());
                    warnings.push(Warning {
                        // A function plot is computed from its formula where it is drawn.
                        severity: match skip {
                            blob::Skip::Computed => Severity::Trace,
                            _ => Severity::Gap,
                        },
                        offset: at,
                        subject: name,
                        message: format!("values left out: {skip}"),
                    });
                    None
                }
            }
        })
        .collect()
}

/// The `.opj` record tree an `.opju` walk amounts to, and the values of each dataset.
fn records(o: &Opju, warnings: &mut Vec<Warning>) -> (RecordFile, Vec<Option<ColumnData>>) {
    let t = o.tree();
    let vals = values(o, t, warnings);
    let mut datasets: Vec<DatasetRec> = t
        .datasets
        .iter()
        .zip(&vals)
        .map(|(d, v)| {
            let mut header = rec(&d.header);
            let mut data = empty(d.blob.0);
            // A matrix sheet's values go in as doubles; a column's are put back afterwards.
            let name = ds_name(&d.header.payload);
            if !name.contains('_')
                && let Some(ColumnData::Numeric(v)) = v
                && header.payload.len() > DS_VALUESIZE_OFF
            {
                header.payload[0x16..0x18].copy_from_slice(&DTYPE_F64.to_le_bytes());
                header.payload[DS_VALUESIZE_OFF] = 8;
                data.payload = v.iter().flat_map(|x| x.to_le_bytes()).collect();
            }
            // A function's formula: its blob after `05 01`, as `.opj` stores it in the data
            // record (see `crate::function`).
            let dtype = d
                .header
                .payload
                .get(0x16..0x18)
                .map(|b| u16::from_le_bytes([b[0], b[1]]));
            if !name.contains('_')
                && dtype.is_some_and(|t| t & 0x81 == 0x81)
                && let Some(blob) = d
                    .blob
                    .0
                    .checked_sub(o.block_offset())
                    .and_then(|at| o.block().get(at..)?.get(..d.blob.1))
                && let Some(text) = blob.strip_prefix(&[5, 1])
            {
                data.payload = text[..text.len().min(crate::function::MAX_FORMULA + 1)].to_vec();
            }
            // The third record after the blob is the mask block; its token coded bytes expand
            // to the `.opj` block (`crate::mask`). One that does not expand stays as stored,
            // so the decoder calls it unreadable.
            let mask = match d.extras.get(2) {
                Some(e) if !e.payload.is_empty() => Record {
                    offset: e.offset,
                    payload: crate::opju_tree::tokens(&e.payload, e.offset)
                        .unwrap_or_else(|_| e.payload.clone()),
                },
                _ => empty(d.blob.0 + d.blob.1),
            };
            DatasetRec { header, data, mask }
        })
        .collect();
    let mut windows: Vec<WindowRec> = t
        .windows
        .iter()
        .map(|w| {
            let mut header = rec(&w.header);
            header.payload.truncate(WINDOW_LABEL_OFF);
            header.payload.resize(WINDOW_LABEL_OFF, 0);
            // `long name \r\n comments`, as in a column's label block; the model keeps the
            // long name only.
            let label = w.label.split(|&b| b == 0).next().unwrap_or_default();
            let label = label
                .windows(2)
                .position(|x| x == b"\r\n")
                .map_or(label, |p| &label[..p]);
            header.payload.extend_from_slice(label);
            header.payload.push(0);
            WindowRec {
                header,
                layers: w
                    .layers
                    .iter()
                    .map(|l| {
                        let mut header = rec(&l.header);
                        let name = l.name.split(|&b| b == 0).next().unwrap_or_default();
                        if !name.is_empty() {
                            put(&mut header.payload, SHEET_NAME_OFF, SHEET_NAME_LEN, name);
                        }
                        LayerRec {
                            header,
                            annotations: l.annotations.iter().map(annotation).collect(),
                            curves: l
                                .curves
                                .iter()
                                .map(|c| CurveRec {
                                    header: rec(&c.header),
                                    data: label_block(&c.data),
                                })
                                .collect(),
                            axis_breaks: l.axis[0].iter().map(rec).collect(),
                            axis_params: [
                                l.axis[1].iter().map(rec).collect(),
                                l.axis[2].iter().map(rec).collect(),
                                l.axis[3].iter().map(rec).collect(),
                            ],
                        }
                    })
                    .collect(),
            }
        })
        .collect();
    reconcile(&mut datasets, &mut windows, &vals, warnings);
    let notes = t
        .notes
        .iter()
        .map(|n| NoteRec {
            header: rec(&n.header),
            label: Record {
                offset: n.header.offset,
                payload: n.label.clone(),
            },
            contents: rec(&n.contents),
        })
        .collect();
    let tree = t.root.as_ref().map(|r| TreeRec {
        pre1: empty(r.header.offset),
        pre2: empty(r.header.offset),
        root: folder(r),
    });
    let rf = RecordFile {
        framing: Box::new(OpjFraming),
        // `.opj` ends its version line with `#`; `.opju` does not.
        version_line: {
            let l = o.version_line();
            let l = l.strip_suffix(b"\n").unwrap_or(l);
            let mut v = l.strip_suffix(b"#").unwrap_or(l).to_vec();
            v.extend_from_slice(b"#\n");
            v
        },
        global: Record {
            offset: o.block_offset(),
            payload: o.global_header().to_vec(),
        },
        datasets,
        windows,
        parameters: t
            .parameters
            .iter()
            .map(|(name, value)| Parameter {
                name: name.clone(),
                value: *value,
            })
            .collect(),
        notes: Some(notes),
        tree,
        tail: Vec::new(),
        tail_offset: t.end,
    };
    (rf, vals)
}

fn ds_name(h: &[u8]) -> String {
    CodePage::Utf8.decode_cstr(h.get(DS_NAME_OFF..DS_NAME_OFF + 25).unwrap_or_default())
}

/// Two things `.opju` files hold that the `.opj` decoder refuses, made readable:
///
/// * A worksheet column whose dataset is named for another book (`data6pwaveBB_A` in book
///   `data6pwaveA`, three times in `17713921__Master_Origin_data.opju`): the dataset is
///   renamed for the book that shows it, when no other column uses it.
/// * A matrix whose values could not be decoded: its sheets become 0 x 0, so the window
///   and its place in the tree stay.
fn reconcile(
    datasets: &mut [DatasetRec],
    windows: &mut [WindowRec],
    vals: &[Option<ColumnData>],
    warnings: &mut Vec<Warning>,
) {
    let lower = |s: &str| s.to_lowercase();
    let names: Vec<String> = datasets
        .iter()
        .map(|d| ds_name(&d.header.payload))
        .collect();
    let book_of = |n: &str| n.rfind('_').map(|p| lower(&n[..p]));
    let books: std::collections::HashSet<String> =
        names.iter().filter_map(|n| book_of(n)).collect();
    let mut uses: HashMap<usize, usize> = HashMap::new();
    for w in windows.iter() {
        let wn = lower(&ds_name_at(&w.header.payload, 2));
        if !books.contains(&wn) {
            continue;
        }
        for c in w.layers.iter().flat_map(|l| &l.curves) {
            if let Some(id) = curve_ds(c) {
                *uses.entry(id).or_default() += 1;
            }
        }
    }
    for w in windows.iter_mut() {
        let wname = ds_name_at(&w.header.payload, 2);
        let wn = lower(&wname);
        if books.contains(&wn) {
            for c in w.layers.iter().flat_map(|l| &l.curves) {
                let Some(id) = curve_ds(c) else { continue };
                let Some(old) = names.get(id) else { continue };
                let Some(book) = book_of(old) else { continue };
                if book == wn || uses.get(&id) != Some(&1) {
                    continue;
                }
                let col = CodePage::Utf8
                    .decode_cstr(c.header.payload.get(0x12..0x12 + 12).unwrap_or_default());
                let sheet = old.rfind('@').map_or("", |p| &old[p..]);
                let new = format!("{wname}_{col}{sheet}");
                let h = &mut datasets[id].header.payload;
                if col.is_empty() || new.len() > 24 || h.len() < DS_NAME_OFF + 25 {
                    continue;
                }
                put(h, DS_NAME_OFF, 25, new.as_bytes());
                warnings.push(Warning {
                    severity: Severity::Gap,
                    offset: datasets[id].header.offset,
                    subject: wname.clone(),
                    message: format!(
                        "column {col:?} is stored as dataset {old:?} of another book; read as {new:?}"
                    ),
                });
            }
        }
        let missing = names.iter().zip(vals).any(|(n, v)| {
            !n.contains('_')
                && lower(n.split('@').next().unwrap_or("")) == wn
                && !matches!(v, Some(ColumnData::Numeric(_)))
        });
        if missing && !books.contains(&wn) {
            for l in &mut w.layers {
                for at in [0x2B, 0x52] {
                    if let Some(f) = l.header.payload.get_mut(at..at + 2) {
                        f.fill(0);
                    }
                }
            }
            warnings.push(Warning {
                severity: Severity::Gap,
                offset: w.header.offset,
                subject: wname,
                message: "matrix values not decoded; its sheets are left empty".into(),
            });
        }
    }
}

fn ds_name_at(h: &[u8], at: usize) -> String {
    CodePage::Utf8.decode_cstr(h.get(at..at + 25).unwrap_or_default())
}

/// The dataset index (0-based) a worksheet curve refers to.
fn curve_ds(c: &CurveRec) -> Option<usize> {
    let b = c.header.payload.get(4..6)?;
    usize::from(u16::from_le_bytes([b[0], b[1]])).checked_sub(1)
}

/// What a dataset says of a virtual matrix. The walk ends such a blob at the first records that
/// lead to the next dataset, up to 3 bytes before the node's end (its last bytes are zeros and
/// read as empty records), so a few bytes more are looked at.
fn virtual_series(o: &Opju, d: &DatasetNode) -> Option<virtual_matrix::Series> {
    let b = o.block().get(d.blob.0.checked_sub(o.block_offset())?..)?;
    virtual_matrix::series(&b[..b.len().min(d.blob.1 + 8)])
}

/// The virtual matrices among the datasets and their axes (see [`crate::virtual_matrix`]).
fn virtual_datasets(o: &Opju, t: &Tree) -> HashMap<usize, Option<virtual_matrix::Matrix>> {
    use virtual_matrix::{Series, ranges};
    let found: Vec<(usize, Series)> = t
        .datasets
        .iter()
        .enumerate()
        .filter_map(|(i, d)| Some((i, virtual_series(o, d)?)))
        .collect();
    let ids: Vec<u32> = found
        .iter()
        .filter_map(|(_, s)| match s {
            Series::Matrix(id, _) => Some(*id),
            Series::Axis => None,
        })
        .collect();
    let cells = if ids.is_empty() {
        HashMap::new()
    } else {
        // The record starts in the block and runs on in what follows it.
        let mut b = o
            .block()
            .get(t.end - o.block_offset()..)
            .unwrap_or_default()
            .to_vec();
        b.extend_from_slice(o.rest());
        ranges(&b, &ids)
    };
    found
        .into_iter()
        .map(|(i, s)| match s {
            Series::Matrix(id, titles) => {
                let cells = cells.get(&id).copied();
                (i, Some(virtual_matrix::Matrix { cells, titles }))
            }
            Series::Axis => (i, None),
        })
        .collect()
}

/// Puts each worksheet column's values in place, by the column's reference.
fn fill(f: &mut Folder, by_ref: &mut HashMap<ColumnRef, ColumnData>) {
    for w in &mut f.windows {
        let Window::Workbook(b) = w else { continue };
        for s in &mut b.sheets {
            for c in &mut s.columns {
                let key = ColumnRef {
                    book: b.name.clone(),
                    book_id: b.id,
                    sheet: s.name.clone(),
                    column: c.name.clone(),
                };
                if let Some(d) = by_ref.remove(&key) {
                    c.data = d;
                    // The mask was read against the header's row count; it marks cells only.
                    let n = match &c.data {
                        ColumnData::Numeric(v) => v.len(),
                        ColumnData::Text(v) => v.len(),
                        ColumnData::Mixed(v) => v.len(),
                    };
                    c.mask.truncate(n);
                }
            }
        }
    }
    for sub in &mut f.folders {
        fill(sub, by_ref);
    }
}

/// The `.opju` record tree in the `.opj` record types, as the project decoder reads it (column
/// values decoded from their blobs are not in it).
pub fn record_file(o: &Opju) -> RecordFile {
    records(o, &mut Vec::new()).0
}

/// Decodes an `.opju` file into a project.
pub fn project(o: &Opju) -> Result<Decoded> {
    project_with(o, None, true)
}

/// [`project`], with the point labels of graphs showing `point_values` where they name a
/// dataset row (the writer's read-back, see [`Decoded`]).
/// With `evaluate` false, cell formulas and links keep their text.
pub(crate) fn project_with(
    o: &Opju,
    point_values: Option<&PointValues>,
    evaluate: bool,
) -> Result<Decoded> {
    let mut warnings = Vec::new();
    let t = o.tree();
    if let Some(e) = &t.stopped {
        warnings.push(Warning {
            severity: Severity::Gap,
            offset: e.offset,
            subject: "project".into(),
            message: format!(
                "the record walk stopped here ({e}); what follows is not in the project"
            ),
        });
    }
    let (rf, mut vals) = records(o, &mut warnings);
    let mut d = Decoder::new(&rf)?;
    d.opju = true;
    d.cp = CodePage::Utf8;
    let mut params_of_ds: HashMap<usize, Vec<String>> = HashMap::new();
    for (i, ds) in t.datasets.iter().enumerate() {
        let recs: Vec<&[u8]> = ds.extras.iter().map(|r| r.payload.as_slice()).collect();
        if let Some(l) = crate::opju_attrs::labels(&recs) {
            d.loose_labels.insert(i, l);
        }
        let p = crate::opju_attrs::user_params(&recs);
        if !p.is_empty() {
            params_of_ds.insert(i, p);
        }
    }
    d.ds = rf
        .datasets
        .iter()
        .map(|r| ds_info(r, CodePage::Utf8))
        .collect::<Result<Vec<_>>>()?;
    d.virtual_ds = virtual_datasets(o, t);
    for w in &t.windows {
        let c = crate::graph_points::connectors(&w.storage.payload);
        if !c.is_empty() {
            d.connectors.insert(w.header.offset, c);
        }
        for l in &w.layers {
            if let Some(r) = crate::right_y::range(&l.extra.payload) {
                d.right_y.insert(l.header.offset, r);
            }
            if let Some(r) = crate::ref_lines::RefLines::read(&l.extra.payload) {
                d.ref_lines.insert(l.header.offset, r);
            }
            let p = crate::right_y::panel_columns(&l.extra.payload);
            if !p.is_empty() {
                d.panels.insert(l.header.offset, p);
            }
        }
        for c in w.layers.iter().flat_map(|l| &l.curves) {
            if let Some(n) = crate::graph_labels::column_name(&c.storage.payload) {
                d.label_columns.insert(c.header.offset, n);
            }
        }
        for a in w.layers.iter().flat_map(|l| &l.annotations) {
            let s = a
                .extras
                .first()
                .map_or((0.0, 0.0), |x| crate::graph::legend_sample(&x.payload));
            if s != (0.0, 0.0) {
                d.legend_samples.insert(a.header.offset, s);
            }
        }
    }
    // Lent to the decoder for the point labels of graphs, then taken back.
    d.ds_values = std::mem::take(&mut vals);
    d.point_override = point_values.cloned();
    let project = d.project();
    vals = std::mem::take(&mut d.ds_values);
    let mut project = project?;
    let mut by_ref = HashMap::new();
    for (cref, &di) in &d.ds_of_col {
        if d.ds[di].kind == DsKind::Column
            && let Some(v) = vals[di].take()
        {
            by_ref.insert(cref.clone(), v);
        }
    }
    fill(&mut project.root, &mut by_ref);
    let mut params = HashMap::new();
    for (cref, di) in &d.ds_of_col {
        if let Some(p) = params_of_ds.remove(di) {
            params.insert((cref.book_id, cref.sheet.clone(), cref.column.clone()), p);
        }
    }
    let file = || o.to_bytes();
    let reports = crate::report::Lazy::new(&file, &rf);
    let referenced = if evaluate {
        crate::cellformula::evaluate_with(&mut project, &params, Some(&reports), &mut warnings)
    } else {
        Default::default()
    };
    crate::graph_codes::attach(&mut project, &mut d.warnings, &reports);
    crate::graph_table::attach(
        &mut project,
        std::mem::take(&mut d.tables),
        &mut warnings,
        &reports,
    );
    // graph.rs flags text with two bytes from 0xA1..=0xFE in a row as possibly East Asian;
    // in UTF-8 every non-ASCII character is such a pair, and the text decoded right.
    let fonts = std::mem::take(&mut d.font_warnings);
    warnings.extend(d.warnings.into_iter().filter(|w| {
        !w.message
            .starts_with("text may be in a double-byte code page")
    }));
    let block_end = o.block_offset() + o.block().len();
    if t.stopped.is_none() && t.end < block_end {
        warnings.push(Warning {
            severity: Severity::Trace,
            offset: t.end,
            subject: "project".into(),
            message: format!(
                "{} bytes after the project tree are kept but not read",
                block_end - t.end
            ),
        });
    }
    warnings.sort_by_key(|w| w.offset);
    warnings.extend(fonts);
    crate::graph_blank::note(&project, &rf.windows, &mut warnings);
    Ok(Decoded {
        project,
        warnings,
        hidden_plots: d.hidden,
        point_values: d.point_values,
        referenced,
    })
}
