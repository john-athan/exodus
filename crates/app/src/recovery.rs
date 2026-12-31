//! Crash recovery (`docs/recovery.md`): an append-only journal of the edits made since the
//! last state that is safe on disk. A run, an undo and a redo each append one record; when a
//! journal is found for exactly the bytes of the file being opened, its records are carried
//! out again through the history, so undo works across the restore.
//!
//! The journal lies in the application's own folder, never beside the user's file. A record is
//! `length, checksum, payload`; a half written last record fails the check and is dropped.
//! Each window of the app holds a journal of its own, by a file lock.

use crate::edit::{AxisId, Change, Command, History, Noted};
use crate::figure::AxisKind;
use crate::fitmodel::ModelKind;
use crate::fitting::{Action, Spec, Swap, Target, Weights};
use crate::importview::Made;
use crate::interact::ProjectAxes;
use crate::matrixstore::Stored;
use crate::newgraph::{GraphChange, Rescale};
use crate::plotstyle::{PlotEdit, StyleChange};
use crate::saveview::Button;
use crate::session::Session;
use crate::sheetedit::{Meta, Op, SheetChange};
use crate::treeedit::TreeChange;
use crate::view::Viewer;
use exodus_model::{
    Axis, Cell, Column, ColumnData, Designation, Folder, Graph, Layer, Mask, Plot, Project,
    SetFormula, Window, WindowId, Workbook, Worksheet,
};
use exodus_opj::TreeEdit;
use std::collections::{BTreeMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::Sender;

/// The first bytes of a journal; the number is the format's version.
const MAGIC: &[u8] = b"exodus-journal 1\n";
/// Journals of one project: windows and running copies of the app that hold one at a time.
const SLOTS: usize = 8;
/// The largest journal read.
const MAX_BYTES: u64 = 2 << 30;
/// Step names listed in the question.
const NAMED: usize = 4;

const HEAD: u8 = 1;
const RUN: u8 = 2;
const UNDO: u8 = 3;
const REDO: u8 = 4;
const IMPORT: u8 = 5;
/// Something that could not be kept and that the later steps do not build on.
const NOTE: u8 = 6;
/// A step that could not be kept: nothing after it can be carried out.
const LOST: u8 = 7;

type R<T> = Result<T, String>;

// -- the bytes -------------------------------------------------------------------------------

#[derive(Default)]
struct Enc(Vec<u8>);

impl Enc {
    fn record(tag: u8, label: &str) -> Enc {
        let mut e = Enc(vec![tag]);
        e.str(label);
        e
    }
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn size(&mut self, v: usize) {
        self.u64(v as u64);
    }
    fn str(&mut self, s: &str) {
        self.size(s.len());
        self.0.extend_from_slice(s.as_bytes());
    }
}

struct Dec<'a>(&'a [u8]);

impl<'a> Dec<'a> {
    fn take(&mut self, n: usize) -> R<&'a [u8]> {
        if n > self.0.len() {
            return Err("the record ends early".into());
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u8(&mut self) -> R<u8> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> R<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().expect("4")))
    }
    fn u64(&mut self) -> R<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().expect("8")))
    }
    fn size(&mut self) -> R<usize> {
        usize::try_from(self.u64()?).map_err(|_| "a number is too large".into())
    }
    /// A count of items of at least `each` bytes: never more than the record still holds, so
    /// nothing is allocated that the file cannot fill.
    fn count(&mut self, each: usize) -> R<usize> {
        let n = self.size()?;
        if n > self.0.len() / each {
            return Err("a list is longer than its record".into());
        }
        Ok(n)
    }
    fn str(&mut self) -> R<String> {
        let n = self.count(1)?;
        String::from_utf8(self.take(n)?.to_vec()).map_err(|_| "text is not UTF-8".into())
    }
}

/// A fast, stable hash (FNV-1a over eight bytes at a time): the file's content, its path,
/// each record's checksum.
fn hash(b: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    let mut mix = |v: u64| h = (h ^ v).wrapping_mul(0x0000_0100_0000_01b3).rotate_left(29);
    let (words, rest) = b.as_chunks::<8>();
    for &c in words {
        mix(u64::from_le_bytes(c));
    }
    for &c in rest {
        mix(u64::from(c));
    }
    mix(b.len() as u64);
    h
}

// -- cells and columns -----------------------------------------------------------------------

fn put_data(e: &mut Enc, d: &ColumnData) {
    match d {
        ColumnData::Numeric(v) => {
            e.u8(0);
            e.size(v.len());
            e.0.reserve(v.len() * 8);
            for x in v {
                e.u64(x.to_bits());
            }
        }
        ColumnData::Text(v) => {
            e.u8(1);
            e.size(v.len());
            for s in v {
                e.str(s);
            }
        }
        ColumnData::Mixed(v) => {
            e.u8(2);
            e.size(v.len());
            for c in v {
                match c {
                    Cell::Number(x) => {
                        e.u8(0);
                        e.u64(x.to_bits());
                    }
                    Cell::Text(s) => {
                        e.u8(1);
                        e.str(s);
                    }
                    Cell::Empty => e.u8(2),
                }
            }
        }
    }
}

fn get_data(d: &mut Dec<'_>) -> R<ColumnData> {
    Ok(match d.u8()? {
        0 => {
            let n = d.count(8)?;
            let raw = d.take(n * 8)?;
            ColumnData::Numeric(
                raw.as_chunks::<8>()
                    .0
                    .iter()
                    .map(|&c| f64::from_bits(u64::from_le_bytes(c)))
                    .collect(),
            )
        }
        1 => {
            let n = d.count(8)?;
            ColumnData::Text((0..n).map(|_| d.str()).collect::<R<_>>()?)
        }
        2 => {
            let n = d.count(1)?;
            let mut v = Vec::with_capacity(n);
            for _ in 0..n {
                v.push(match d.u8()? {
                    0 => Cell::Number(f64::from_bits(d.u64()?)),
                    1 => Cell::Text(d.str()?),
                    2 => Cell::Empty,
                    _ => return Err("unknown cell".into()),
                });
            }
            ColumnData::Mixed(v)
        }
        _ => return Err("unknown column data".into()),
    })
}

/// Cells equal bit for bit (a NaN equals itself, `-0` is not `0`).
fn same_data(a: &ColumnData, b: &ColumnData) -> bool {
    let (mut x, mut y) = (Enc::default(), Enc::default());
    put_data(&mut x, a);
    put_data(&mut y, b);
    x.0 == y.0
}

fn put_designation(e: &mut Enc, d: Designation) {
    e.u8(match d {
        Designation::X => 0,
        Designation::Y => 1,
        Designation::Z => 2,
        Designation::XError => 3,
        Designation::YError => 4,
        Designation::Label => 5,
        Designation::Disregard => 6,
    });
}

fn get_designation(d: &mut Dec<'_>) -> R<Designation> {
    use Designation::*;
    [X, Y, Z, XError, YError, Label, Disregard]
        .get(usize::from(d.u8()?))
        .copied()
        .ok_or_else(|| "unknown column role".into())
}

fn put_mask(e: &mut Enc, m: &Mask) {
    e.u8(u8::from(m.is_unreadable()));
    e.size(m.rows().len());
    for &r in m.rows() {
        e.u32(r);
    }
}

fn get_mask(d: &mut Dec<'_>) -> R<Mask> {
    let unreadable = d.u8()? != 0;
    let n = d.count(4)?;
    let rows = (0..n).map(|_| d.u32()).collect::<R<Vec<_>>>()?;
    Ok(if unreadable {
        Mask::unreadable()
    } else {
        Mask::new(rows)
    })
}

/// Set in the designation's byte when a column width follows it; a journal of an older
/// Exodus has none.
const HAS_WIDTH: u8 = 0x80;
/// A column with a sampling interval: first x and step follow the formula.
const IS_SAMPLED: u8 = 0x20;

fn put_designation_width(e: &mut Enc, designation: Designation, width: u16) {
    let at = e.0.len();
    put_designation(e, designation);
    if width != 0 {
        e.0[at] |= HAS_WIDTH;
        e.0.extend_from_slice(&width.to_le_bytes());
    }
}

/// Set in the same byte of a column that is hidden.
const IS_HIDDEN: u8 = 0x40;

fn get_designation_width(d: &mut Dec<'_>) -> R<(Designation, u16)> {
    let code = d.u8()?;
    let designation = get_designation(&mut Dec(&[code & !(HAS_WIDTH | IS_HIDDEN | IS_SAMPLED)]))?;
    let width = match code & HAS_WIDTH {
        0 => 0,
        _ => u16::from_le_bytes(d.take(2)?.try_into().expect("2")),
    };
    Ok((designation, width))
}

fn put_meta(e: &mut Enc, m: &Meta) {
    let Meta {
        long_name,
        units,
        comments,
        designation,
        width,
    } = m;
    e.str(long_name);
    e.str(units);
    e.str(comments);
    put_designation_width(e, *designation, *width);
}

fn get_meta(d: &mut Dec<'_>) -> R<Meta> {
    let (long_name, units, comments) = (d.str()?, d.str()?, d.str()?);
    let (designation, width) = get_designation_width(d)?;
    Ok(Meta {
        long_name,
        units,
        comments,
        designation,
        width,
    })
}

fn put_column(e: &mut Enc, c: &Column) {
    let Column {
        name,
        long_name,
        units,
        comments,
        designation,
        data,
        mask,
        formula,
        width,
        hidden,
        sampling,
    } = c;
    e.str(name);
    e.str(long_name);
    e.str(units);
    e.str(comments);
    let at = e.0.len();
    put_designation_width(e, *designation, *width);
    if *hidden {
        e.0[at] |= IS_HIDDEN;
    }
    put_data(e, data);
    put_mask(e, mask);
    put_formula(e, formula.as_deref());
    if let Some((first, step)) = sampling {
        e.0[at] |= IS_SAMPLED;
        e.0.extend_from_slice(&first.to_le_bytes());
        e.0.extend_from_slice(&step.to_le_bytes());
    }
}

fn get_column(d: &mut Dec<'_>) -> R<Column> {
    let (name, long_name, units, comments) = (d.str()?, d.str()?, d.str()?, d.str()?);
    let hidden = d.0.first().is_some_and(|b| b & IS_HIDDEN != 0);
    let sampled = d.0.first().is_some_and(|b| b & IS_SAMPLED != 0);
    let (designation, width) = get_designation_width(d)?;
    let mut column = Column {
        hidden,
        name,
        long_name,
        units,
        comments,
        designation,
        width,
        data: get_data(d)?,
        mask: get_mask(d)?,
        formula: get_formula(d)?,
        sampling: None,
    };
    if sampled {
        let mut f = || -> R<f64> { Ok(f64::from_le_bytes(d.take(8)?.try_into().expect("8"))) };
        column.sampling = Some((f()?, f()?));
    }
    Ok(column)
}

/// A column formula with what the file does not store: whether Exodus computes it, so a
/// restored formula is live again, and whether Save can write it.
fn put_formula(e: &mut Enc, f: Option<&SetFormula>) {
    e.u8(u8::from(f.is_some()));
    let Some(SetFormula {
        formula,
        script,
        rows,
        live,
        unsaved,
    }) = f
    else {
        return;
    };
    e.str(formula);
    e.str(script);
    e.u8(u8::from(rows.is_some()));
    if let Some((first, last)) = rows {
        e.size(*first);
        e.size(*last);
    }
    e.u8(u8::from(*live));
    e.u8(u8::from(*unsaved));
}

fn get_formula(d: &mut Dec<'_>) -> R<Option<Box<SetFormula>>> {
    if d.u8()? == 0 {
        return Ok(None);
    }
    Ok(Some(Box::new(SetFormula {
        formula: d.str()?,
        script: d.str()?,
        rows: match d.u8()? {
            0 => None,
            _ => Some((d.size()?, d.size()?)),
        },
        live: d.u8()? != 0,
        unsaved: d.u8()? != 0,
    })))
}

fn put_sheet(e: &mut Enc, ws: &Worksheet) {
    let Worksheet { name, columns } = ws;
    e.str(name);
    e.size(columns.len());
    for c in columns {
        put_column(e, c);
    }
}

fn get_sheet(d: &mut Dec<'_>) -> R<Worksheet> {
    let name = d.str()?;
    let n = d.count(8)?;
    let columns = (0..n).map(|_| get_column(d)).collect::<R<_>>()?;
    Ok(Worksheet { name, columns })
}

fn put_op(e: &mut Enc, op: &Op) {
    match op {
        Op::Splice {
            col,
            start,
            old,
            new,
            mask,
        } => {
            e.u8(0);
            e.size(*col);
            e.size(*start);
            put_data(e, old);
            put_data(e, new);
            e.u8(u8::from(mask.is_some()));
            if let Some((a, b)) = mask {
                put_mask(e, a);
                put_mask(e, b);
            }
        }
        Op::Retype { col, old, new } => {
            e.u8(1);
            e.size(*col);
            put_data(e, old);
            put_data(e, new);
        }
        Op::Meta { col, old, new } => {
            e.u8(2);
            e.size(*col);
            put_meta(e, old);
            put_meta(e, new);
        }
        Op::InsertColumn { at, column } => {
            e.u8(3);
            e.size(*at);
            put_column(e, column);
        }
        Op::RemoveColumn { at, column } => {
            e.u8(4);
            e.size(*at);
            put_column(e, column);
        }
        Op::Formula { col, old, new } => {
            e.u8(5);
            e.size(*col);
            put_formula(e, old.as_deref());
            put_formula(e, new.as_deref());
        }
        Op::MoveColumn { from, to } => {
            e.u8(6);
            e.size(*from);
            e.size(*to);
        }
    }
}

fn get_op(d: &mut Dec<'_>) -> R<Op> {
    Ok(match d.u8()? {
        0 => Op::Splice {
            col: d.size()?,
            start: d.size()?,
            old: get_data(d)?,
            new: get_data(d)?,
            mask: match d.u8()? {
                0 => None,
                _ => Some((get_mask(d)?, get_mask(d)?)),
            },
        },
        1 => Op::Retype {
            col: d.size()?,
            old: get_data(d)?,
            new: get_data(d)?,
        },
        2 => Op::Meta {
            col: d.size()?,
            old: get_meta(d)?,
            new: get_meta(d)?,
        },
        3 => Op::InsertColumn {
            at: d.size()?,
            column: get_column(d)?,
        },
        4 => Op::RemoveColumn {
            at: d.size()?,
            column: get_column(d)?,
        },
        5 => Op::Formula {
            col: d.size()?,
            old: get_formula(d)?,
            new: get_formula(d)?,
        },
        6 => Op::MoveColumn {
            from: d.size()?,
            to: d.size()?,
        },
        _ => return Err("unknown worksheet change".into()),
    })
}

/// Carries `ops` out on a copy of the sheet, each only when the cells, labels and columns it
/// replaces are the ones it recorded.
fn check_ops(ws: &Worksheet, ops: &[Op], forward: bool) -> R<()> {
    let mut ws = ws.clone();
    let differs = || Err("the sheet does not hold what this step changed".to_string());
    let mut order: Vec<&Op> = ops.iter().collect();
    if !forward {
        order.reverse();
    }
    for op in order {
        match op {
            Op::Splice {
                col,
                start,
                old,
                new,
                ..
            } => {
                let want = if forward { old } else { new };
                let have = ws.columns.get(*col).and_then(|c| {
                    let end = start.checked_add(crate::sheetedit::len(want))?;
                    Some(match &c.data {
                        ColumnData::Numeric(v) => ColumnData::Numeric(v.get(*start..end)?.to_vec()),
                        ColumnData::Text(v) => ColumnData::Text(v.get(*start..end)?.to_vec()),
                        ColumnData::Mixed(v) => ColumnData::Mixed(v.get(*start..end)?.to_vec()),
                    })
                });
                if !have.is_some_and(|h| same_data(&h, want)) {
                    return differs();
                }
            }
            Op::Retype { col, old, new } => {
                let want = if forward { old } else { new };
                if !ws
                    .columns
                    .get(*col)
                    .is_some_and(|c| same_data(&c.data, want))
                {
                    return differs();
                }
            }
            Op::Meta { col, old, new } => {
                let want = if forward { old } else { new };
                if ws.columns.get(*col).map(crate::sheetedit::meta).as_ref() != Some(want) {
                    return differs();
                }
            }
            Op::InsertColumn { at, column } | Op::RemoveColumn { at, column } => {
                let inserts = matches!(op, Op::InsertColumn { .. }) == forward;
                if !inserts && ws.columns.get(*at).map(|c| &c.name) != Some(&column.name) {
                    return differs();
                }
            }
            // `apply` checks that both places are there.
            Op::MoveColumn { from: _, to: _ } => {}
            Op::Formula { col, old, new } => {
                let want = if forward { old } else { new };
                // Not `live`: after a save the window may compute a formula that a reading of
                // the saved file does not.
                let text = |f: &Option<Box<SetFormula>>| f.as_deref().map(SetFormula::stored);
                if !ws.columns.get(*col).is_some_and(|c| {
                    // A formula the file cannot hold is not in the file read again.
                    text(&c.formula) == text(want) || want.as_deref().is_some_and(|w| w.unsaved)
                }) {
                    return differs();
                }
            }
        }
        crate::sheetedit::apply(&mut ws, std::slice::from_ref(op), forward)?;
    }
    Ok(())
}

// -- graphs, through the companion file's own printer and reader ----------------------------

fn put_layer(e: &mut Enc, l: &Layer) {
    e.str(&crate::graphstore::print_layer(l));
}

/// A reference keeps its window id while that window still has its name; otherwise it goes to
/// the first book of the name, as when a companion file is loaded.
fn fix_refs(project: &Project, g: &mut Graph) {
    g.refs_mut(&mut |r| {
        let named =
            |w: &Window| matches!(w, Window::Workbook(_) | Window::Matrix(_)) && w.name() == r.book;
        if !project.root.window(r.book_id).is_some_and(named) {
            r.book_id = project
                .root
                .all_windows()
                .into_iter()
                .find(|w| named(w))
                .map_or(WindowId::NONE, Window::id);
        }
    });
}

fn get_layer(d: &mut Dec<'_>, project: &Project) -> R<Layer> {
    let layer = crate::graphstore::parse_layer(&d.str()?)?;
    let mut g = Graph {
        id: WindowId::NONE,
        name: String::new(),
        label: String::new(),
        width: 0.0,
        height: 0.0,
        layers: vec![layer],
        layout: None,
    };
    fix_refs(project, &mut g);
    Ok(g.layers.remove(0))
}

/// One plot, or one style, as a layer that holds only it.
fn put_plot(e: &mut Enc, p: &Plot) {
    put_layer(
        e,
        &Layer {
            plots: vec![p.clone()],
            ..Layer::default()
        },
    );
}

fn get_plot(d: &mut Dec<'_>, project: &Project) -> R<Plot> {
    get_layer(d, project)?
        .plots
        .pop()
        .ok_or_else(|| "a plot is missing".into())
}

// -- windows by name -------------------------------------------------------------------------

fn kind_of(w: &Window) -> u8 {
    match w {
        Window::Workbook(_) => 0,
        Window::Matrix(_) => 1,
        Window::Graph(_) => 2,
        Window::Note(_) => 3,
    }
}

/// A window as `kind, name, which of that name`: ids are given anew by every reading of a
/// file, the order of equal names is kept.
fn put_window(e: &mut Enc, project: &Project, id: WindowId) -> R<()> {
    let all = project.root.all_windows();
    let w = all
        .iter()
        .find(|w| !id.is_none() && w.id() == id)
        .ok_or("its window is not in the project")?;
    let nth = all
        .iter()
        .take_while(|x| x.id() != id)
        .filter(|x| kind_of(x) == kind_of(w) && x.name() == w.name())
        .count();
    e.u8(kind_of(w));
    e.str(w.name());
    e.size(nth);
    Ok(())
}

fn get_window(d: &mut Dec<'_>, project: &Project) -> R<WindowId> {
    let (kind, name, nth) = (d.u8()?, d.str()?, d.size()?);
    project
        .root
        .all_windows()
        .into_iter()
        .filter(|w| kind_of(w) == kind && w.name() == name)
        .nth(nth)
        .map(Window::id)
        .ok_or_else(|| format!("{name} is not in the project"))
}

fn get_row(d: &mut Dec<'_>, v: &Viewer) -> R<usize> {
    let id = get_window(d, &v.project)?;
    v.row_of(id)
        .ok_or_else(|| "its window is not listed".into())
}

// -- structure: the edit, carried out again ---------------------------------------------------

fn put_path(e: &mut Enc, p: &[usize]) {
    e.size(p.len());
    for &i in p {
        e.size(i);
    }
}

fn get_path(d: &mut Dec<'_>) -> R<Vec<usize>> {
    (0..d.count(8)?).map(|_| d.size()).collect()
}

/// A structural edit, its windows named as `project` has them before it runs.
pub(crate) fn tree_record(project: &Project, op: &TreeEdit) -> R<Vec<u8>> {
    let mut e = Enc::default();
    match op {
        TreeEdit::LongName { id, long } => {
            e.u8(0);
            put_window(&mut e, project, *id)?;
            e.str(long);
        }
        TreeEdit::ShortName { id, name } => {
            e.u8(1);
            put_window(&mut e, project, *id)?;
            e.str(name);
        }
        TreeEdit::SheetName { book, sheet, name } => {
            e.u8(2);
            put_window(&mut e, project, *book)?;
            e.size(*sheet);
            e.str(name);
        }
        TreeEdit::FolderName { path, name } => {
            e.u8(3);
            put_path(&mut e, path);
            e.str(name);
        }
        TreeEdit::NewFolder { parent, name } => {
            e.u8(4);
            put_path(&mut e, parent);
            e.str(name);
        }
        TreeEdit::MoveFolder { path, to } => {
            e.u8(5);
            put_path(&mut e, path);
            put_path(&mut e, to);
        }
        TreeEdit::DeleteFolder { path } => {
            e.u8(6);
            put_path(&mut e, path);
        }
        TreeEdit::MoveWindow { id, to } => {
            e.u8(7);
            put_window(&mut e, project, *id)?;
            put_path(&mut e, to);
        }
        TreeEdit::NoteText { id, text } => {
            e.u8(8);
            put_window(&mut e, project, *id)?;
            e.str(text);
        }
        TreeEdit::NewNote { folder, name, text } => {
            e.u8(9);
            put_path(&mut e, folder);
            e.str(name);
            e.str(text);
        }
        TreeEdit::DeleteWindow { id } => {
            e.u8(10);
            put_window(&mut e, project, *id)?;
        }
        TreeEdit::DeleteSheet { book, sheet } => {
            e.u8(11);
            put_window(&mut e, project, *book)?;
            e.size(*sheet);
        }
        TreeEdit::DuplicateBook { id } => {
            e.u8(12);
            put_window(&mut e, project, *id)?;
        }
        TreeEdit::DuplicateSheet { book, sheet } => {
            e.u8(13);
            put_window(&mut e, project, *book)?;
            e.size(*sheet);
        }
        TreeEdit::NewBook { folder } => {
            e.u8(14);
            put_path(&mut e, folder);
        }
        TreeEdit::DuplicateGraph { id } => {
            e.u8(15);
            put_window(&mut e, project, *id)?;
        }
        TreeEdit::DeleteWithGraphs { graphs, target } => {
            e.u8(16);
            e.size(graphs.len());
            for &g in graphs {
                put_window(&mut e, project, g)?;
            }
            e.0.extend(tree_record(project, target)?);
        }
        TreeEdit::ColumnName {
            book,
            sheet,
            column,
            name,
        } => {
            e.u8(17);
            put_window(&mut e, project, *book)?;
            e.size(*sheet);
            e.str(column);
            e.str(name);
        }
    }
    Ok(e.0)
}

fn get_tree(d: &mut Dec<'_>, project: &Project) -> R<TreeEdit> {
    Ok(match d.u8()? {
        0 => TreeEdit::LongName {
            id: get_window(d, project)?,
            long: d.str()?,
        },
        1 => TreeEdit::ShortName {
            id: get_window(d, project)?,
            name: d.str()?,
        },
        2 => TreeEdit::SheetName {
            book: get_window(d, project)?,
            sheet: d.size()?,
            name: d.str()?,
        },
        3 => TreeEdit::FolderName {
            path: get_path(d)?,
            name: d.str()?,
        },
        4 => TreeEdit::NewFolder {
            parent: get_path(d)?,
            name: d.str()?,
        },
        5 => TreeEdit::MoveFolder {
            path: get_path(d)?,
            to: get_path(d)?,
        },
        6 => TreeEdit::DeleteFolder { path: get_path(d)? },
        7 => TreeEdit::MoveWindow {
            id: get_window(d, project)?,
            to: get_path(d)?,
        },
        17 => TreeEdit::ColumnName {
            book: get_window(d, project)?,
            sheet: d.size()?,
            column: d.str()?,
            name: d.str()?,
        },
        8 => TreeEdit::NoteText {
            id: get_window(d, project)?,
            text: d.str()?,
        },
        9 => TreeEdit::NewNote {
            folder: get_path(d)?,
            name: d.str()?,
            text: d.str()?,
        },
        10 => TreeEdit::DeleteWindow {
            id: get_window(d, project)?,
        },
        11 => TreeEdit::DeleteSheet {
            book: get_window(d, project)?,
            sheet: d.size()?,
        },
        12 => TreeEdit::DuplicateBook {
            id: get_window(d, project)?,
        },
        13 => TreeEdit::DuplicateSheet {
            book: get_window(d, project)?,
            sheet: d.size()?,
        },
        14 => TreeEdit::NewBook {
            folder: get_path(d)?,
        },
        15 => TreeEdit::DuplicateGraph {
            id: get_window(d, project)?,
        },
        16 => {
            let graphs = (0..d.count(8)?)
                .map(|_| get_window(d, project))
                .collect::<R<Vec<_>>>()?;
            // Only a deletion follows, so a damaged record cannot nest without end.
            if !matches!(d.0.first(), Some(10 | 11)) {
                return Err("not a deletion".into());
            }
            TreeEdit::DeleteWithGraphs {
                graphs,
                target: Box::new(get_tree(d, project)?),
            }
        }
        _ => return Err("unknown structural change".into()),
    })
}

// -- fits: the action, carried out again -----------------------------------------------------

/// Writes the actions of a fit step. A fit is deterministic, so it is carried out again from
/// its settings instead of being stored with every number it reported.
fn put_fit(e: &mut Enc, project: &Project, actions: &[Action]) -> R<()> {
    e.size(actions.len());
    for a in actions {
        match a {
            Action::Fit(t, spec) => {
                e.u8(0);
                put_target(e, project, t)?;
                put_spec(e, spec);
            }
            Action::Remove(t) => {
                e.u8(1);
                put_target(e, project, t)?;
            }
            Action::Global(targets, specs, shared) => {
                e.u8(2);
                e.size(targets.len());
                for (t, s) in targets.iter().zip(specs) {
                    put_target(e, project, t)?;
                    put_spec(e, s);
                }
                e.size(shared.len());
                for &b in shared {
                    e.u8(u8::from(b));
                }
            }
            Action::Batch(targets, spec) => {
                e.u8(3);
                e.size(targets.len());
                for t in targets {
                    put_target(e, project, t)?;
                }
                put_spec(e, spec);
            }
            Action::Drop(name) => {
                e.u8(4);
                e.str(name);
            }
        }
    }
    Ok(())
}

fn put_target(e: &mut Enc, project: &Project, target: &Target) -> R<()> {
    let Target {
        graph,
        graph_id,
        layer,
        plot,
    } = target;
    put_window(e, project, *graph_id)?;
    e.str(graph);
    e.size(*layer);
    e.size(*plot);
    Ok(())
}

fn put_number(e: &mut Enc, v: Option<f64>) {
    e.u8(u8::from(v.is_some()));
    if let Some(x) = v {
        e.u64(x.to_bits());
    }
}

fn get_number(d: &mut Dec<'_>) -> R<Option<f64>> {
    Ok(match d.u8()? {
        0 => None,
        _ => Some(f64::from_bits(d.u64()?)),
    })
}

fn put_spec(e: &mut Enc, spec: &Spec) {
    let Spec {
        model,
        weights,
        starts,
        locked,
        bounds,
        rows,
        x_range,
        bands,
    } = spec;
    match model {
        ModelKind::Linear => e.u8(0),
        ModelKind::Poly(n) => {
            e.u8(1);
            e.u8(*n);
        }
        ModelKind::ExpDecay1 => e.u8(2),
        ModelKind::ExpDecay2 => e.u8(3),
        ModelKind::Gauss => e.u8(4),
        ModelKind::Lorentz => e.u8(5),
        ModelKind::Boltzmann => e.u8(6),
        ModelKind::Power => e.u8(7),
        ModelKind::Custom(c) => {
            e.u8(8);
            e.str(c.text());
        }
        ModelKind::Lib(f) => {
            e.u8(9);
            e.str(&ModelKind::Lib(*f).name());
        }
    }
    e.u8(match weights {
        Weights::None => 0,
        Weights::Instrumental => 1,
        Weights::Statistical => 2,
        Weights::Direct => 3,
    });
    e.u8(u8::from(starts.is_some()));
    if let Some(s) = starts {
        e.size(s.len());
        for x in s {
            e.u64(x.to_bits());
        }
    }
    e.size(locked.len());
    for &l in locked {
        e.u8(u8::from(l));
    }
    e.size(bounds.len());
    for &(lo, hi) in bounds {
        put_number(e, lo);
        put_number(e, hi);
    }
    e.u8(u8::from(rows.is_some()));
    if let Some(r) = rows {
        e.size(r.len());
        for &x in r {
            e.size(x);
        }
    }
    put_number(e, x_range.0);
    put_number(e, x_range.1);
    e.u8(u8::from(bands.0));
    e.u8(u8::from(bands.1));
}

fn get_spec(d: &mut Dec<'_>) -> R<Spec> {
    let model = match d.u8()? {
        0 => ModelKind::Linear,
        1 => ModelKind::Poly(d.u8()?),
        2 => ModelKind::ExpDecay1,
        3 => ModelKind::ExpDecay2,
        4 => ModelKind::Gauss,
        5 => ModelKind::Lorentz,
        6 => ModelKind::Boltzmann,
        7 => ModelKind::Power,
        8 => ModelKind::Custom(std::sync::Arc::new(
            crate::customfit::CustomModel::new(&d.str()?)
                .map_err(|_| "its formula is not accepted any more".to_string())?,
        )),
        9 => {
            let name = d.str()?;
            crate::fitlib::ALL
                .into_iter()
                .map(ModelKind::Lib)
                .find(|m| m.name() == name)
                .ok_or("unknown fit function")?
        }
        _ => return Err("unknown fit model".into()),
    };
    let weights = match d.u8()? {
        0 => Weights::None,
        1 => Weights::Instrumental,
        2 => Weights::Statistical,
        3 => Weights::Direct,
        _ => return Err("unknown weights".into()),
    };
    let starts = match d.u8()? {
        0 => None,
        _ => {
            let n = d.count(8)?;
            Some(
                (0..n)
                    .map(|_| d.u64().map(f64::from_bits))
                    .collect::<R<_>>()?,
            )
        }
    };
    let n = d.count(1)?;
    let locked = (0..n).map(|_| Ok(d.u8()? != 0)).collect::<R<_>>()?;
    let n = d.count(2)?;
    let bounds = (0..n)
        .map(|_| Ok((get_number(d)?, get_number(d)?)))
        .collect::<R<_>>()?;
    let rows = match d.u8()? {
        0 => None,
        _ => {
            let n = d.count(8)?;
            Some((0..n).map(|_| d.size()).collect::<R<_>>()?)
        }
    };
    Ok(Spec {
        model,
        weights,
        starts,
        locked,
        bounds,
        rows,
        x_range: (get_number(d)?, get_number(d)?),
        bands: (d.u8()? != 0, d.u8()? != 0),
    })
}

fn get_target(d: &mut Dec<'_>, project: &Project) -> R<Target> {
    let graph_id = get_window(d, project)?;
    Ok(Target {
        graph: d.str()?,
        graph_id,
        layer: d.size()?,
        plot: d.size()?,
    })
}

fn get_fit(d: &mut Dec<'_>, project: &Project) -> R<Vec<Action>> {
    let n = d.count(1)?;
    let mut out = Vec::new();
    for _ in 0..n {
        out.push(match d.u8()? {
            0 => Action::Fit(get_target(d, project)?, Box::new(get_spec(d)?)),
            1 => Action::Remove(get_target(d, project)?),
            2 => {
                let n = d.count(1)?;
                let (mut targets, mut specs) = (Vec::new(), Vec::new());
                for _ in 0..n {
                    targets.push(get_target(d, project)?);
                    specs.push(get_spec(d)?);
                }
                let n = d.count(1)?;
                let shared = (0..n).map(|_| Ok(d.u8()? != 0)).collect::<R<_>>()?;
                Action::Global(targets, specs, shared)
            }
            3 => {
                let n = d.count(1)?;
                let targets = (0..n).map(|_| get_target(d, project)).collect::<R<_>>()?;
                Action::Batch(targets, Box::new(get_spec(d)?))
            }
            4 => Action::Drop(d.str()?),
            _ => return Err("unknown fit step".into()),
        });
    }
    Ok(out)
}

/// The actions of `swap`, from `before` to `after` or back.
fn actions_of(swap: &Swap, undo: bool) -> R<Vec<Action>> {
    let actions = if undo {
        crate::fitting::difference(&swap.after, &swap.before)
    } else {
        crate::fitting::actions(&swap.act, &swap.before, &swap.after)
    };
    actions.ok_or_else(|| "a global fit without its plots".into())
}

// -- commands --------------------------------------------------------------------------------

/// Writes `cmd` into the record. Every field of every part is taken apart without `..`, so a
/// new field or a new kind of change does not compile until it is written here.
fn put_command(e: &mut Enc, v: &Viewer, cmd: &Command) -> R<()> {
    let Command {
        label: _,
        changes,
        fit,
        sheet,
        graph,
        style,
        tree,
    } = cmd;
    if let Some(t) = tree {
        // A structural step is nothing else.
        let crate::treeedit::TreeChange {
            before: _,
            after: _,
            ids: _,
            back: _,
            record,
            session: _,
            created: _,
        } = &**t;
        if !changes.is_empty()
            || fit.is_some()
            || sheet.is_some()
            || graph.is_some()
            || style.is_some()
        {
            return Err("a structural step with other changes".into());
        }
        e.u8(2);
        e.0.extend_from_slice(record.as_ref()?);
        return Ok(());
    }
    e.u8(u8::from(fit.is_some()));
    if let Some(swap) = fit {
        // A fit step is nothing else.
        if !changes.is_empty() || sheet.is_some() || graph.is_some() || style.is_some() {
            return Err("a fit step with other changes".into());
        }
        return put_fit(e, &v.project, &actions_of(swap, false)?);
    }
    e.size(changes.len());
    for Change {
        axis: AxisId { graph, layer, kind },
        before,
        after,
    } in changes
    {
        put_window(e, &v.project, v.window_id(*graph))?;
        e.size(*layer);
        e.u8(match kind {
            AxisKind::X => 0,
            AxisKind::Y => 1,
        });
        for a in [before, after] {
            put_layer(
                e,
                &Layer {
                    x: a.clone(),
                    ..Layer::default()
                },
            );
        }
    }
    e.u8(u8::from(sheet.is_some()));
    if let Some(s) = sheet {
        let SheetChange {
            book_row: _,
            sheet,
            book_id,
            book,
            sheet_name,
            ops,
            new_sheet,
        } = &**s;
        put_window(e, &v.project, *book_id)?;
        e.size(*sheet);
        e.str(book);
        e.str(sheet_name);
        e.size(ops.len());
        for op in ops {
            put_op(e, op);
        }
        e.u8(u8::from(new_sheet.is_some()));
        if let Some(ws) = new_sheet {
            put_sheet(e, ws);
        }
    }
    // 1: a graph. 2: new workbooks (an analysis result), with or without one. 3: matrices made
    // here. 4: new positions for the pixels of a matrix.
    e.u8(graph.as_ref().map_or(0, |g| {
        if g.rescale.is_some() {
            4
        } else if !g.matrices.is_empty() {
            3
        } else if g.books.is_empty() && g.graphs.len() == 1 {
            1
        } else {
            2
        }
    }));
    'step: {
        let Some(g) = graph else {
            break 'step;
        };
        let GraphChange {
            folder,
            index: _,
            books,
            graphs,
            matrices,
            rescale,
        } = &**g;
        e.size(folder.len());
        for &i in folder {
            e.size(i);
        }
        if let Some(Rescale {
            matrix,
            sheet,
            before,
            after,
        }) = rescale
        {
            e.str(matrix);
            e.size(*sheet);
            for ((a, b), (c, d)) in [before, after] {
                for v in [a, b, c, d] {
                    e.u64(v.to_bits());
                }
            }
            break 'step;
        }
        if !matrices.is_empty() {
            let stored: Vec<Stored> = matrices
                .iter()
                .map(|m| Stored {
                    folder: Vec::new(),
                    book: m.clone(),
                })
                .collect();
            let bytes = crate::matrixstore::encode(&stored);
            e.size(bytes.len());
            for b in bytes {
                e.u8(b);
            }
            break 'step;
        }
        if !books.is_empty() || graphs.len() != 1 {
            e.size(books.len());
            for Workbook {
                id: _,
                name,
                label,
                sheets,
            } in books
            {
                e.str(name);
                e.str(label);
                e.size(sheets.len());
                for sheet in sheets {
                    put_sheet(e, sheet);
                }
            }
            // How many graphs follow: 0 or 1 for one result, more for a control chart.
            e.u8(graphs.len() as u8);
        }
        for graph in graphs {
            e.str(&crate::graphstore::print(&[crate::graphstore::Stored {
                folder: Vec::new(),
                graph: graph.clone(),
            }]));
        }
    }
    e.u8(u8::from(style.is_some()));
    if let Some(s) = style {
        let StyleChange {
            graph,
            layer,
            edits,
        } = &**s;
        put_window(e, &v.project, v.window_id(*graph))?;
        e.size(*layer);
        e.size(edits.len());
        for edit in edits {
            put_edit(e, edit);
        }
    }
    Ok(())
}

fn put_edit(e: &mut Enc, edit: &PlotEdit) {
    match edit {
        PlotEdit::Style {
            plot,
            before,
            after,
        } => {
            e.u8(0);
            e.size(*plot);
            for s in [before, after] {
                put_plot(
                    e,
                    &Plot {
                        style: (**s).clone(),
                        ..Plot::default()
                    },
                );
            }
        }
        PlotEdit::Kind {
            plot,
            before,
            after,
        } => {
            e.u8(1);
            e.size(*plot);
            for k in [before, after] {
                put_plot(
                    e,
                    &Plot {
                        kind: k.0,
                        style: k.1.clone(),
                        ..Plot::default()
                    },
                );
            }
        }
        PlotEdit::Hide { plot, was } => {
            e.u8(2);
            e.size(*plot);
            put_plot(e, was);
        }
        PlotEdit::Show { at, plot } => {
            e.u8(3);
            e.size(*at);
            put_plot(e, plot);
        }
        PlotEdit::Add { at, plot } => {
            e.u8(4);
            e.size(*at);
            put_plot(e, plot);
        }
        PlotEdit::Objects { before, after } => {
            e.u8(5);
            for o in [before, after] {
                let mut l = Layer::default();
                o.put(&mut l);
                put_layer(e, &l);
            }
        }
        PlotEdit::Page { before, after } => {
            e.u8(6);
            for v in [before.0, before.1, after.0, after.1] {
                e.u64(v.to_bits());
            }
        }
        PlotEdit::Move { from, to } => {
            e.u8(8);
            e.size(*from);
            e.size(*to);
        }
        PlotEdit::Data {
            plot,
            before,
            after,
        } => {
            e.u8(9);
            e.size(*plot);
            put_plot(e, before);
            put_plot(e, after);
        }
        PlotEdit::Whole { before, after } => {
            e.u8(10);
            for f in [before, after] {
                e.u64(f.size.0.to_bits());
                e.u64(f.size.1.to_bits());
                e.size(f.layers.len());
                for l in &f.layers {
                    put_layer(e, l);
                }
            }
        }
        PlotEdit::Layers(all) => {
            e.u8(7);
            e.size(all.len());
            for (layer, edit) in all {
                e.size(*layer);
                put_edit(e, edit);
            }
        }
    }
}

fn get_edit(d: &mut Dec<'_>, project: &Project) -> R<PlotEdit> {
    let tag = d.u8()?;
    if tag == 7 {
        let mut all = Vec::new();
        for _ in 0..d.count(9)? {
            let layer = d.size()?;
            let edit = get_edit(d, project)?;
            if matches!(edit, PlotEdit::Layers(_)) {
                return Err("a step of layers inside another".into());
            }
            all.push((layer, edit));
        }
        return Ok(PlotEdit::Layers(all));
    }
    Ok(match tag {
        0 => PlotEdit::Style {
            plot: d.size()?,
            before: Box::new(get_plot(d, project)?.style),
            after: Box::new(get_plot(d, project)?.style),
        },
        1 => {
            let plot = d.size()?;
            let (a, b) = (get_plot(d, project)?, get_plot(d, project)?);
            PlotEdit::Kind {
                plot,
                before: Box::new((a.kind, a.style)),
                after: Box::new((b.kind, b.style)),
            }
        }
        2 => PlotEdit::Hide {
            plot: d.size()?,
            was: Box::new(get_plot(d, project)?),
        },
        3 => PlotEdit::Show {
            at: d.size()?,
            plot: Box::new(get_plot(d, project)?),
        },
        4 => PlotEdit::Add {
            at: d.size()?,
            plot: Box::new(get_plot(d, project)?),
        },
        5 => PlotEdit::Objects {
            before: Box::new(crate::objects::Objects::of(&get_layer(d, project)?)),
            after: Box::new(crate::objects::Objects::of(&get_layer(d, project)?)),
        },
        6 => {
            let mut v = [0.0; 4];
            for v in &mut v {
                *v = f64::from_bits(d.u64()?);
            }
            PlotEdit::Page {
                before: (v[0], v[1]),
                after: (v[2], v[3]),
            }
        }
        10 => PlotEdit::Whole {
            before: Box::new(get_figure(d, project)?),
            after: Box::new(get_figure(d, project)?),
        },
        8 => PlotEdit::Move {
            from: d.size()?,
            to: d.size()?,
        },
        9 => PlotEdit::Data {
            plot: d.size()?,
            before: Box::new(get_plot(d, project)?),
            after: Box::new(get_plot(d, project)?),
        },
        _ => return Err("unknown plot change".into()),
    })
}

/// A structural step being taken back that the journal does not hold: the file as it was
/// before it, which is what Undo puts in its place.
fn put_taken_back(e: &mut Enc, t: &TreeChange) -> R<()> {
    let TreeChange {
        before,
        after: _,
        ids,
        back,
        record,
        session,
        created,
    } = t;
    if !session.iter().all(Session::is_empty) {
        return Err("what the file does not hold cannot be kept".into());
    }
    e.u8(3);
    e.size(before.len());
    e.0.extend_from_slice(before);
    for map in [ids, back] {
        e.size(map.len());
        for (from, to) in map {
            e.u32(from.0);
            e.u8(u8::from(to.is_some()));
            e.u32(to.map_or(0, |w| w.0));
        }
    }
    for names in created {
        e.size(names.len());
        names.iter().for_each(|n| e.str(n));
    }
    e.u8(u8::from(record.is_ok()));
    if let Ok(r) = record {
        e.size(r.len());
        e.0.extend_from_slice(r);
    }
    Ok(())
}

/// The step [`put_taken_back`] wrote, on the file as the restore has it now.
fn get_taken_back(d: &mut Dec<'_>, v: &Viewer) -> R<TreeChange> {
    let n = d.count(1)?;
    let before = Rc::new(d.take(n)?.to_vec());
    let after = Rc::new(v.file_bytes().ok_or("the window has no file")?.to_vec());
    let mut map = || -> R<BTreeMap<WindowId, Option<WindowId>>> {
        (0..d.count(9)?)
            .map(|_| {
                let from = WindowId(d.u32()?);
                let some = d.u8()? != 0;
                let to = WindowId(d.u32()?);
                Ok((from, some.then_some(to)))
            })
            .collect()
    };
    let (ids, back) = (map()?, map()?);
    let mut names = || -> R<Vec<String>> { (0..d.count(1)?).map(|_| d.str()).collect() };
    let created = [names()?, names()?];
    let record = if d.u8()? != 0 {
        let n = d.count(1)?;
        Ok(d.take(n)?.to_vec())
    } else {
        Err("this step cannot be kept".into())
    };
    Ok(TreeChange {
        before,
        after,
        ids,
        back,
        record,
        session: Default::default(),
        created,
    })
}

fn get_figure(d: &mut Dec<'_>, project: &Project) -> R<crate::plotstyle::Figure> {
    let size = (f64::from_bits(d.u64()?), f64::from_bits(d.u64()?));
    let layers = (0..d.count(8)?)
        .map(|_| get_layer(d, project))
        .collect::<R<Vec<_>>>()?;
    Ok(crate::plotstyle::Figure { size, layers })
}

enum Decoded {
    Command(Box<Command>),
    Fit(Vec<Action>),
    Tree(TreeEdit),
}

/// The windows a step added to a folder: `with_books` when it made workbooks. Forward they are
/// given new ids; backward they are found by name where the step put them.
fn get_added(d: &mut Dec<'_>, v: &Viewer, with_books: bool, forward: bool) -> R<GraphChange> {
    let folder = (0..d.count(8)?).map(|_| d.size()).collect::<R<Vec<_>>>()?;
    let mut books = Vec::new();
    let mut graphs_len = 1;
    if with_books {
        for _ in 0..d.count(8)? {
            let (name, label) = (d.str()?, d.str()?);
            let sheets = (0..d.count(8)?)
                .map(|_| get_sheet(d))
                .collect::<R<Vec<_>>>()?;
            books.push(Workbook {
                id: WindowId::NONE,
                name,
                label,
                sheets,
            });
        }
        graphs_len = usize::from(d.u8()?);
    }
    let mut graphs = Vec::new();
    for _ in 0..graphs_len {
        graphs.push(
            crate::graphstore::parse(&d.str()?)
                .map_err(|e| e.to_string())?
                .pop()
                .ok_or("the graph is missing")?
                .graph,
        );
    }
    let names: Vec<String> = books
        .iter()
        .map(|b| b.name.clone())
        .chain(graphs.iter().map(|g| g.name.clone()))
        .collect();
    let first = names.first().ok_or("the step adds no window")?;
    let windows = &folder_at(&v.project, &folder)?.windows;
    let index;
    let mut ids = Vec::new();
    if forward {
        let all = v.project.root.all_windows();
        if let Some(taken) = names
            .iter()
            .find(|n| all.iter().any(|w| w.name().eq_ignore_ascii_case(n)))
        {
            return Err(format!("a window called {taken} is there already"));
        }
        index = windows.len();
        let next = v.project.next_window_id().0;
        ids.extend((next..).take(names.len()).map(WindowId));
    } else {
        index = windows
            .iter()
            .position(|w| w.name() == first)
            .ok_or_else(|| format!("{first} is not there"))?;
        for (k, name) in names.iter().enumerate() {
            let w = windows
                .get(index + k)
                .filter(|w| w.name() == name)
                .ok_or_else(|| format!("{name} is not there"))?;
            ids.push(w.id());
        }
    }
    for (book, id) in books.iter_mut().zip(&ids) {
        book.id = *id;
    }
    for (k, g) in graphs.iter_mut().enumerate() {
        g.id = ids[books.len() + k];
        // The new workbooks are not in the project yet: their references first.
        g.refs_mut(&mut |r| {
            if let Some(b) = books.iter().find(|b| b.name == r.book) {
                r.book_id = b.id;
            }
        });
        if books.is_empty() {
            fix_refs(&v.project, g);
        }
    }
    Ok(GraphChange {
        folder,
        index,
        books,
        graphs,
        matrices: Vec::new(),
        rescale: None,
    })
}

/// The matrices a step added (`imagepanel.rs`), in the form of their companion file.
fn get_matrices(d: &mut Dec<'_>, v: &Viewer, forward: bool) -> R<GraphChange> {
    let folder = (0..d.count(8)?).map(|_| d.size()).collect::<R<Vec<_>>>()?;
    let n = d.count(1)?;
    let mut matrices: Vec<_> = crate::matrixstore::decode(d.take(n)?)?
        .into_iter()
        .map(|s| s.book)
        .collect();
    let first = matrices.first().ok_or("the step adds no window")?;
    let windows = &folder_at(&v.project, &folder)?.windows;
    let index = if forward {
        let all = v.project.root.all_windows();
        if let Some(m) = matrices
            .iter()
            .find(|m| all.iter().any(|w| w.name().eq_ignore_ascii_case(&m.name)))
        {
            return Err(format!("a window called {} is there already", m.name));
        }
        let next = v.project.next_window_id().0;
        for (m, id) in matrices.iter_mut().zip(next..) {
            m.id = WindowId(id);
        }
        windows.len()
    } else {
        let index = windows
            .iter()
            .position(|w| w.name() == first.name)
            .ok_or_else(|| format!("{} is not there", first.name))?;
        for (k, m) in matrices.iter_mut().enumerate() {
            m.id = windows
                .get(index + k)
                .filter(|w| w.name() == m.name)
                .ok_or_else(|| format!("{} is not there", m.name))?
                .id();
        }
        index
    };
    Ok(GraphChange {
        folder,
        index,
        books: Vec::new(),
        graphs: Vec::new(),
        matrices,
        rescale: None,
    })
}

fn get_rescale(d: &mut Dec<'_>, v: &Viewer) -> R<GraphChange> {
    let folder = (0..d.count(8)?).map(|_| d.size()).collect::<R<Vec<_>>>()?;
    let matrix = d.str()?;
    let sheet = d.size()?;
    let mut n = [0.0; 8];
    for x in &mut n {
        *x = f64::from_bits(d.u64()?);
    }
    let found = v
        .project
        .root
        .all_windows()
        .iter()
        .any(|w| matches!(w, Window::Matrix(m) if m.name == matrix && sheet < m.sheets.len()));
    if !found {
        return Err(format!("the matrix {matrix} is not there"));
    }
    Ok(GraphChange {
        folder,
        index: 0,
        books: Vec::new(),
        graphs: Vec::new(),
        matrices: Vec::new(),
        rescale: Some(Rescale {
            matrix,
            sheet,
            before: ((n[0], n[1]), (n[2], n[3])),
            after: ((n[4], n[5]), (n[6], n[7])),
        }),
    })
}

fn folder_at<'a>(project: &'a Project, path: &[usize]) -> R<&'a Folder> {
    path.iter()
        .try_fold(&project.root, |f, &i| f.folders.get(i))
        .ok_or_else(|| "its folder is not in the project".into())
}

/// Reads a command against the project as it is now. `forward`: it is about to be run;
/// otherwise the project holds its result and it is about to be taken back.
fn get_command(d: &mut Dec<'_>, v: &Viewer, label: &str, forward: bool) -> R<Decoded> {
    match d.u8()? {
        0 => {}
        1 => return Ok(Decoded::Fit(get_fit(d, &v.project)?)),
        2 => return Ok(Decoded::Tree(get_tree(d, &v.project)?)),
        3 => {
            let change = get_taken_back(d, v)?;
            return Ok(Decoded::Command(Box::new(Command {
                label: label.to_string(),
                changes: Vec::new(),
                fit: None,
                sheet: None,
                graph: None,
                style: None,
                tree: Some(Box::new(change)),
            })));
        }
        _ => return Err("unknown step".into()),
    }
    let mut cmd = Command {
        label: label.to_string(),
        changes: Vec::new(),
        fit: None,
        sheet: None,
        graph: None,
        style: None,
        tree: None,
    };
    for _ in 0..d.count(1)? {
        let graph = get_row(d, v)?;
        let layer = d.size()?;
        let kind = match d.u8()? {
            0 => AxisKind::X,
            _ => AxisKind::Y,
        };
        let before: Axis = get_layer(d, &v.project)?.x;
        let after: Axis = get_layer(d, &v.project)?.x;
        let axis = AxisId { graph, layer, kind };
        if v.axis_of(axis) != Some(if forward { &before } else { &after }) {
            return Err("the axis is not as this step found it".into());
        }
        cmd.changes.push(Change {
            axis,
            before,
            after,
        });
    }
    if d.u8()? != 0 {
        let id = get_window(d, &v.project)?;
        let book_row = v.row_of(id).ok_or("its workbook is not listed")?;
        let sheet = d.size()?;
        let book = d.str()?;
        let sheet_name = d.str()?;
        let ops = (0..d.count(1)?).map(|_| get_op(d)).collect::<R<Vec<_>>>()?;
        let new_sheet = match d.u8()? {
            0 => None,
            _ => Some(Box::new(get_sheet(d)?)),
        };
        if let Some(added) = &new_sheet {
            let Some(Window::Workbook(b)) = v.window(book_row) else {
                return Err("its workbook is not there".into());
            };
            let there = if forward {
                b.sheets.iter().all(|s| s.name != added.name)
            } else {
                b.sheets.last().is_some_and(|s| s.name == added.name)
            };
            if !there {
                return Err(format!(
                    "the sheet {} is not as this step left it",
                    added.name
                ));
            }
        }
        let ws = v
            .worksheet(book_row, sheet)
            .filter(|w| w.name == sheet_name)
            .ok_or_else(|| format!("the sheet {sheet_name} is not there"))?;
        check_ops(ws, &ops, forward)?;
        cmd.sheet = Some(Box::new(SheetChange {
            book_row,
            sheet,
            book_id: id,
            book,
            sheet_name,
            ops,
            new_sheet,
        }));
    }
    let added = d.u8()?;
    if added != 0 {
        cmd.graph = Some(Box::new(match added {
            1 | 2 => get_added(d, v, added == 2, forward)?,
            3 => get_matrices(d, v, forward)?,
            4 => get_rescale(d, v)?,
            _ => return Err("unknown kind of added window".into()),
        }));
    }
    if d.u8()? != 0 {
        let graph = get_row(d, v)?;
        let layer = d.size()?;
        let edits = (0..d.count(1)?)
            .map(|_| get_edit(d, &v.project))
            .collect::<R<Vec<_>>>()?;
        let change = StyleChange {
            graph,
            layer,
            edits,
        };
        check_style(v, &change, forward)?;
        cmd.style = Some(Box::new(change));
    }
    Ok(Decoded::Command(Box::new(cmd)))
}

/// Each edit finds the plot, style or texts it recorded.
fn check_style(v: &Viewer, change: &StyleChange, forward: bool) -> R<()> {
    let Some(Window::Graph(g)) = v.window(change.graph) else {
        return Err("its graph is not there".into());
    };
    let mut g = g.clone();
    let mut edits: Vec<&PlotEdit> = change.edits.iter().collect();
    if !forward {
        edits.reverse();
    }
    for e in edits {
        check_edit(&mut g, change, change.layer, e, forward)?;
    }
    Ok(())
}

/// One edit finds what it recorded on layer `layer` of `g`, and is carried out there for the
/// edits after it.
fn check_edit(
    g: &mut Graph,
    change: &StyleChange,
    layer: usize,
    e: &PlotEdit,
    forward: bool,
) -> R<()> {
    if let PlotEdit::Layers(all) = e {
        for (layer, e) in all {
            check_edit(g, change, *layer, e, forward)?;
        }
        return Ok(());
    }
    if let PlotEdit::Whole { before, after } = e {
        if crate::plotstyle::Figure::of(g) != **if forward { before } else { after } {
            return Err("the graph is not as this step found it".into());
        }
        let one = StyleChange {
            graph: change.graph,
            layer,
            edits: vec![e.clone()],
        };
        crate::plotstyle::apply(g, &one, forward);
        return Ok(());
    }
    let same_page = |a: (f64, f64)| (g.width, g.height) == a;
    let ok = if let PlotEdit::Page { before, after } = e {
        same_page(if forward { *before } else { *after })
    } else {
        let l = g.layers.get(layer).ok_or("its layer is not there")?;
        let plot = |i: &usize| l.plots.get(*i);
        let same = |a: Option<&Plot>, b: &Plot| a.is_some_and(|a| a.name == b.name && a.y == b.y);
        match e {
            PlotEdit::Style {
                plot: i,
                before,
                after,
            } => {
                let want = if forward { before } else { after };
                plot(i).is_some_and(|p| p.style == **want)
            }
            PlotEdit::Kind {
                plot: i,
                before,
                after,
            } => {
                let want = if forward { before } else { after };
                plot(i).is_some_and(|p| p.kind == want.0 && p.style == want.1)
            }
            PlotEdit::Hide { plot: i, was } => {
                if forward {
                    same(plot(i), was)
                } else {
                    *i <= l.plots.len()
                }
            }
            PlotEdit::Show { at, plot: p } | PlotEdit::Add { at, plot: p } => {
                if forward {
                    *at <= l.plots.len()
                } else {
                    same(plot(at), p)
                }
            }
            PlotEdit::Objects { before, after } => {
                crate::objects::Objects::of(l) == **if forward { before } else { after }
            }
            PlotEdit::Move { from, to } => *from.max(to) < l.plots.len(),
            PlotEdit::Data {
                plot: i,
                before,
                after,
            } => same(plot(i), if forward { before } else { after }),
            PlotEdit::Page { .. } | PlotEdit::Layers(_) | PlotEdit::Whole { .. } => false,
        }
    };
    if !ok {
        return Err("the graph is not as this step found it".into());
    }
    // A page step alone would be taken for the whole step.
    let edits = match e {
        PlotEdit::Page { .. } => vec![PlotEdit::Layers(vec![(layer, e.clone())])],
        e => vec![e.clone()],
    };
    let one = StyleChange {
        graph: change.graph,
        layer,
        edits,
    };
    crate::plotstyle::apply(g, &one, forward);
    Ok(())
}

// -- the file --------------------------------------------------------------------------------

/// What a journal says about the state its records start from.
struct Head {
    size: u64,
    hash: u64,
    /// The companion text of the graphs made here, as it was then.
    graphs: String,
}

/// The records of a journal file: each payload with the offset where it ends. Reading stops at
/// the first record that is cut off or does not match its checksum.
fn records(bytes: &[u8]) -> Vec<(&[u8], usize)> {
    let mut out = Vec::new();
    if !bytes.starts_with(MAGIC) {
        return out;
    }
    let mut at = MAGIC.len();
    while let Some(frame) = bytes.get(at..at + 16) {
        let len = u64::from_le_bytes(frame[..8].try_into().expect("8"));
        let sum = u64::from_le_bytes(frame[8..].try_into().expect("8"));
        let Some(end) = usize::try_from(len)
            .ok()
            .and_then(|n| (at + 16).checked_add(n))
        else {
            break;
        };
        match bytes.get(at + 16..end) {
            Some(p) if hash(p) == sum => out.push((p, end)),
            _ => break,
        }
        at = end;
    }
    out
}

fn read_head(payload: &[u8]) -> R<Head> {
    let mut d = Dec(payload);
    if d.u8()? != HEAD {
        return Err("no head".into());
    }
    d.str()?;
    d.str()?; // the version of Exodus that wrote it
    d.str()?; // the project's path
    Ok(Head {
        size: d.u64()?,
        hash: d.u64()?,
        graphs: d.str()?,
    })
}

/// The changes a journal holds that are not in the file: their number and the last names.
fn summary(records: &[(&[u8], usize)]) -> (usize, Vec<String>) {
    let (mut done, mut undone): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
    for (p, _) in records.iter().skip(1) {
        let mut d = Dec(p);
        let (Ok(tag), Ok(label)) = (d.u8(), d.str()) else {
            continue;
        };
        match tag {
            UNDO => {
                if done.pop().is_none() {
                    undone.push(format!("Undo {label}"));
                }
            }
            NOTE => {}
            // The date marks of an import or re-import belong to that step.
            IMPORT if label.starts_with("Dates from ") => {}
            _ => done.push(label),
        }
    }
    undone.extend(done);
    let n = undone.len();
    (n, undone.split_off(n.saturating_sub(NAMED)))
}

struct Journal {
    file: File,
    path: PathBuf,
    /// History entries the journal already has, so undoing one is one short record.
    known: HashSet<u64>,
    /// Wakes the thread that flushes to the disk.
    sync: Sender<()>,
}

impl Journal {
    fn new(file: File, path: PathBuf) -> R<Journal> {
        let (sync, woken) = std::sync::mpsc::channel::<()>();
        // Its own opening of the file: a duplicate of `file` would keep the lock alive after
        // the window is gone.
        let disk = OpenOptions::new()
            .write(true)
            .open(&path)
            .map_err(|e| e.to_string())?;
        // A flush takes milliseconds (on the Mac it empties the drive's cache), so typing
        // does not wait for it. What was written survives a crash of Exodus at once.
        std::thread::Builder::new()
            .name("recovery".into())
            .spawn(move || {
                while woken.recv().is_ok() {
                    while woken.try_recv().is_ok() {}
                    let _ = disk.sync_data();
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(Journal {
            file,
            path,
            known: HashSet::new(),
            sync,
        })
    }

    fn append(&mut self, payload: &[u8]) -> R<()> {
        let mut head = Vec::with_capacity(16);
        head.extend_from_slice(&(payload.len() as u64).to_le_bytes());
        head.extend_from_slice(&hash(payload).to_le_bytes());
        self.file
            .write_all(&head)
            .and_then(|()| self.file.write_all(payload))
            .map_err(|e| format!("cannot write {}: {e}", self.path.display()))?;
        let _ = self.sync.send(());
        Ok(())
    }

    fn remove(self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn slot(dir: &Path, project: &Path, n: usize) -> PathBuf {
    let full = project
        .canonicalize()
        .unwrap_or_else(|_| project.to_path_buf());
    let key = hash(full.as_os_str().as_encoded_bytes());
    dir.join(match n {
        0 => format!("{key:016x}.journal"),
        n => format!("{key:016x}.{n}.journal"),
    })
}

/// A journal found for the file just opened, held until the question is answered.
struct Offer {
    file: File,
    path: PathBuf,
    bytes: Vec<u8>,
}

/// What the recovery question or report says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Restore { changes: usize, last: Vec<String> },
    Changed { changes: usize },
    Report { lines: Vec<String> },
}

impl Ask {
    /// Its lines (the first is the title), buttons, default button and key hint.
    pub(crate) fn sheet(&self, name: &str) -> (Vec<String>, Vec<Button>, Button, &'static str) {
        let were = |n: usize| {
            format!(
                "{} {} saved",
                crate::draw::plural(n, "change", "changes"),
                if n == 1 { "was" } else { "were" }
            )
        };
        match self {
            Ask::Restore { changes, last } => {
                let mut lines = vec![
                    format!("Exodus closed before {}", were(*changes)),
                    format!("in \u{201c}{name}\u{201d}. The last steps:"),
                ];
                lines.extend(last.iter().map(|s| format!("\u{2022} {s}")));
                lines.push("Restore carries them out again; Undo works across them.".into());
                (
                    lines,
                    vec![Button::Forget, Button::Restore],
                    Button::Restore,
                    "Return restores \u{b7} Esc decides later",
                )
            }
            Ask::Changed { changes } => (
                vec![
                    format!("\u{201c}{name}\u{201d} changed on disk"),
                    format!(
                        "Exodus closed before {}, but the file is not the one that was being edited. Nothing is replayed on other data.",
                        were(*changes)
                    ),
                    "Keep leaves the journal for when the file is as it was. Discard removes it."
                        .into(),
                ],
                vec![Button::Forget, Button::Later],
                Button::Later,
                "Return or Esc keeps the journal",
            ),
            Ask::Report { lines } => {
                let mut all = vec!["Not everything was restored".to_string()];
                all.extend(lines.iter().cloned());
                (all, vec![Button::Ok], Button::Ok, "Return or Esc closes")
            }
        }
    }
}

/// The recovery state of a window.
pub struct Recovery {
    dir: PathBuf,
    /// The graphs made here as they were at the last state safe on disk.
    base: String,
    journal: Option<Journal>,
    offer: Option<Offer>,
    /// The journal could not be written: said once, then left alone.
    off: bool,
}

impl Viewer {
    /// Keeps a journal of this window's edits in `dir` from here on, and asks about one that
    /// a crashed window left for this file.
    pub fn attach_recovery(&mut self, dir: PathBuf) {
        if self.save.doc.is_none() {
            return;
        }
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.status_note = Some(format!("No crash recovery: {}: {e}", dir.display()));
            return;
        }
        let mut r = Recovery {
            dir,
            base: self.companion_text().unwrap_or_default(),
            journal: None,
            offer: None,
            off: false,
        };
        self.history.noted.clear();
        if !self.save.example {
            self.look_for_journal(&mut r);
        }
        self.recovery = Some(r);
    }

    fn look_for_journal(&mut self, r: &mut Recovery) {
        let Some(doc) = &self.save.doc else { return };
        for n in 0..SLOTS {
            let path = slot(&r.dir, &doc.path, n);
            let Ok(mut file) = OpenOptions::new().read(true).write(true).open(&path) else {
                continue;
            };
            // Held by another window or another running Exodus: theirs.
            if file.try_lock().is_err() {
                continue;
            }
            let mut bytes = Vec::new();
            if (&mut file).take(MAX_BYTES).read_to_end(&mut bytes).is_err() {
                continue;
            }
            let found = records(&bytes);
            let Some(head) = found.first().and_then(|(p, _)| read_head(p).ok()) else {
                // Not a journal this Exodus reads: kept aside, never removed.
                if !bytes.is_empty() {
                    let _ = std::fs::rename(&path, path.with_extension("unreadable"));
                } else {
                    let _ = std::fs::remove_file(&path);
                }
                continue;
            };
            let (changes, last) = summary(&found);
            if changes == 0 {
                // Bytes after the last good record are steps that cannot be read: kept aside.
                if found.last().is_some_and(|(_, end)| *end < bytes.len()) {
                    let _ = std::fs::rename(&path, path.with_extension("unreadable"));
                } else {
                    let _ = std::fs::remove_file(&path);
                }
                continue;
            }
            let same = head.size == doc.bytes.len() as u64 && head.hash == hash(&doc.bytes);
            self.save.sheet = Some(crate::saveview::SaveSheet::Recovery(if same {
                Ask::Restore { changes, last }
            } else {
                Ask::Changed { changes }
            }));
            r.offer = Some(Offer { file, path, bytes });
            return;
        }
    }

    /// Appends what the history did since the last call. Called after every event.
    pub fn recovery_flush(&mut self) {
        // A structural step under way has not reached the window: what is safe is not yet
        // known, so the records wait for it.
        if self.history.noted.is_empty() || self.tree_running().is_some() {
            return;
        }
        let noted = std::mem::take(&mut self.history.noted);
        let Some(mut r) = self.recovery.take() else {
            return;
        };
        // After a save the old journal is of no use, and a new one may have room again.
        if noted.contains(&Noted::Saved) || !self.needs_asking() {
            r.off = false;
        }
        if !r.off
            && !self.save.example
            && let Err(e) = self.journal(&mut r, noted)
        {
            r.off = true;
            self.status_note = Some(format!("Crash recovery is off for this window: {e}"));
        }
        self.recovery = Some(r);
    }

    fn journal(&mut self, r: &mut Recovery, mut noted: Vec<Noted>) -> R<()> {
        // A graph made here is safe once its companion file is written.
        self.persist_graphs();
        let saved = noted.iter().rposition(|n| matches!(n, Noted::Saved));
        if saved.is_some() || !self.needs_asking() {
            // Everything up to here is safe, or can be written again as what it is now.
            if let Some(j) = r.journal.take() {
                j.remove();
            }
            r.base = self.companion_text().unwrap_or_default();
            if !self.needs_asking() {
                return Ok(());
            }
        }
        if let Some(k) = saved {
            // A save writes every fit or refuses as a whole: nothing before it is carried.
            noted.drain(..=k);
        }
        for n in noted {
            let (tag, id) = match n {
                Noted::Run(id) => (RUN, id),
                Noted::Undo(id) => (UNDO, id),
                Noted::Redo(id) => (REDO, id),
                Noted::Saved => continue,
                Noted::Extra(payload) => {
                    self.open_journal(r)?.append(&payload)?;
                    continue;
                }
            };
            self.open_journal(r)?;
            let j = r.journal.as_mut().expect("opened");
            let known = !j.known.insert(id);
            let Some(cmd) = self.history.get(id) else {
                j.append(&Enc::record(LOST, "a step").0)?;
                continue;
            };
            let mut e = Enc::record(tag, &cmd.label);
            // Undoing or redoing a step the journal has needs no copy of it.
            let body = tag == RUN || !known;
            if tag != RUN {
                e.u8(u8::from(body));
            }
            if body {
                // Taking back a structural step needs the file as it was before it,
                // which a journal begun after a save does not have.
                let done = match (tag, &cmd.fit) {
                    // A structural step the journal does not have (it was done before a save,
                    // or before an Undo that left nothing unsaved): done again it is that
                    // step run anew, taken back it needs the file as it was before it.
                    (REDO, _) if cmd.tree.is_some() => {
                        e = Enc::record(RUN, &cmd.label);
                        put_command(&mut e, self, cmd)
                    }
                    (UNDO, _) if let Some(t) = &cmd.tree => put_taken_back(&mut e, t),
                    // Taking back a fit step that is not in the journal is the opposite fit.
                    (UNDO, Some(swap)) => {
                        j.known.remove(&id);
                        e = Enc::record(RUN, &format!("Undo {}", cmd.label));
                        e.u8(1);
                        actions_of(swap, true).and_then(|a| put_fit(&mut e, &self.project, &a))
                    }
                    _ => put_command(&mut e, self, cmd),
                };
                // A journal past what is read back would lose its end without a word.
                let length = j.file.metadata().map_or(0, |m| m.len());
                if done.is_err() || length + e.0.len() as u64 > MAX_BYTES - 4096 {
                    e = Enc::record(LOST, &cmd.label);
                }
            }
            r.journal.as_mut().expect("opened").append(&e.0)?;
        }
        Ok(())
    }

    /// The journal of this window, made with its head on the first record.
    fn open_journal<'a>(&self, r: &'a mut Recovery) -> R<&'a mut Journal> {
        if r.journal.is_none() {
            let doc = self.save.doc.as_ref().ok_or("the window has no file")?;
            let mut found = None;
            for n in 0..SLOTS {
                let path = slot(&r.dir, &doc.path, n);
                let file = OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(false)
                    .open(&path)
                    .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
                // A slot that is held, or holds changes nobody answered for, stays.
                if file.try_lock().is_ok() && file.metadata().is_ok_and(|m| m.len() == 0) {
                    found = Some((file, path));
                    break;
                }
            }
            let (mut file, path) = found.ok_or("all recovery places of this file are in use")?;
            file.write_all(MAGIC).map_err(|e| e.to_string())?;
            let mut j = Journal::new(file, path)?;
            let mut e = Enc::record(HEAD, "");
            e.str(env!("CARGO_PKG_VERSION"));
            e.str(&doc.path.to_string_lossy());
            e.u64(doc.bytes.len() as u64);
            e.u64(hash(&doc.bytes));
            e.str(&r.base);
            j.append(&e.0)?;
            r.journal = Some(j);
        }
        Ok(r.journal.as_mut().expect("made above"))
    }

    /// Records what an import made since `mark` (of [`ImportState::made`]): workbooks and
    /// sheets are not on the undo stack, and date formats are kept beside it.
    ///
    /// [`ImportState::made`]: crate::importview::ImportState
    pub(crate) fn note_imported(&mut self, mark: usize) {
        if self.recovery.is_none() || self.import.made.len() <= mark {
            return;
        }
        let made = self.import.made[mark..].to_vec();
        let mut label = String::new();
        let mut e = Enc::default();
        let mut failed = false;
        for m in &made {
            let (source, ok) = match m {
                Made::Book { id, source } => (source, self.put_book(&mut e, *id).is_some()),
                Made::Sheet { id, sheet, source } => (source, {
                    e.u8(1);
                    let ws = match self.project.root.window(*id) {
                        Some(Window::Workbook(b)) => b.sheets.iter().find(|s| s.name == *sheet),
                        _ => None,
                    };
                    let ok = put_window(&mut e, &self.project, *id).is_ok();
                    ws.map(|ws| put_sheet(&mut e, ws)).is_some() && ok
                }),
                Made::Dates { .. } => continue,
            };
            e.str(source);
            label = format!("Import {source}");
            failed |= !ok;
        }
        // Date formats come after the windows and columns they belong to.
        for m in &made {
            let Made::Dates {
                id,
                sheet,
                column,
                source,
            } = m
            else {
                continue;
            };
            e.u8(2);
            failed |= put_window(&mut e, &self.project, *id).is_err();
            for s in [sheet, column, source] {
                e.str(s);
            }
            if label.is_empty() {
                label = format!("Dates from {source}");
            }
        }
        let mut record = Enc::record(if failed { LOST } else { IMPORT }, &label);
        record.0.extend(e.0);
        self.history.noted.push(Noted::Extra(record.0));
    }

    fn put_book(&self, e: &mut Enc, id: WindowId) -> Option<()> {
        fn find(f: &Folder, id: WindowId, path: &mut Vec<usize>) -> bool {
            f.windows.iter().any(|w| w.id() == id)
                || f.folders.iter().enumerate().any(|(i, s)| {
                    path.push(i);
                    let found = find(s, id, path);
                    if !found {
                        path.pop();
                    }
                    found
                })
        }
        let mut path = Vec::new();
        if !find(&self.project.root, id, &mut path) {
            return None;
        }
        let Some(Window::Workbook(b)) = self.project.root.window(id) else {
            return None;
        };
        let Workbook {
            id: _,
            name,
            label,
            sheets,
        } = b;
        e.u8(0);
        e.size(path.len());
        for i in path {
            e.size(i);
        }
        e.str(name);
        e.str(label);
        e.size(sheets.len());
        for s in sheets {
            put_sheet(e, s);
        }
        Some(())
    }

    fn replay_import(&mut self, d: &mut Dec<'_>) -> R<()> {
        while !d.0.is_empty() {
            match d.u8()? {
                0 => {
                    let path = (0..d.count(8)?).map(|_| d.size()).collect::<R<Vec<_>>>()?;
                    folder_at(&self.project, &path)?;
                    let (name, label) = (d.str()?, d.str()?);
                    let sheets = (0..d.count(8)?)
                        .map(|_| get_sheet(d))
                        .collect::<R<Vec<_>>>()?;
                    let source = d.str()?;
                    let id = self.project.next_window_id();
                    let book = Workbook {
                        id,
                        name,
                        label,
                        sheets,
                    };
                    self.add_books(vec![book], &path);
                    self.import.made.push(Made::Book { id, source });
                }
                1 => {
                    let id = get_window(d, &self.project)?;
                    let ws = get_sheet(d)?;
                    let source = d.str()?;
                    let sheet = ws.name.clone();
                    let Some(Window::Workbook(b)) = self.project.root.window_mut(id) else {
                        return Err("its workbook is not there".into());
                    };
                    if b.sheets.iter().any(|s| s.name == sheet) {
                        return Err(format!("the sheet {sheet} is there already"));
                    }
                    b.sheets.push(ws);
                    self.history.track_import(id, &sheet);
                    if let Some(row) = self.row_of(id) {
                        self.sheet_changed(row);
                    }
                    self.import.made.push(Made::Sheet { id, sheet, source });
                }
                2 => {
                    let id = get_window(d, &self.project)?;
                    let (sheet, column, source) = (d.str()?, d.str()?, d.str()?);
                    self.date_cols.insert((id, sheet.clone(), column.clone()));
                    self.import.made.push(Made::Dates {
                        id,
                        sheet,
                        column,
                        source,
                    });
                }
                _ => return Err("unknown import".into()),
            }
        }
        self.data_rev += 1;
        Ok(())
    }

    fn replay_fit(&mut self, actions: Vec<Action>, label: &str) -> R<()> {
        let leaving: Vec<String> = actions
            .iter()
            .filter_map(|a| match a {
                Action::Remove(t) => Some(self.fits.records[self.fits.find(t)?].curve_book.clone()),
                _ => None,
            })
            .collect();
        self.note_linked_books(&leaving);
        let swap = crate::fitting::redo(&mut self.project, &mut self.fits, actions)?;
        self.history.record(Command {
            label: label.to_string(),
            changes: Vec::new(),
            fit: Some(Box::new(swap)),
            sheet: None,
            graph: None,
            style: None,
            tree: None,
        });
        self.fits_changed();
        Ok(())
    }

    fn history_step(
        &mut self,
        step: impl FnOnce(&mut History, &mut ProjectAxes<'_>) -> Option<Command>,
    ) -> Option<Command> {
        let mut store = ProjectAxes {
            project: &mut self.project,
            rows: &self.rows,
            fits: &mut self.fits,
        };
        step(&mut self.history, &mut store)
    }

    fn track_added_sheet(&mut self, cmd: &Command) {
        if let Some(s) = &cmd.sheet
            && let Some(added) = &s.new_sheet
        {
            self.history.track_import(s.book_id, &added.name);
        }
    }

    /// One record of a journal, carried out.
    fn replay(&mut self, tag: u8, label: &str, d: &mut Dec<'_>) -> R<()> {
        match tag {
            RUN => match get_command(d, self, label, true)? {
                Decoded::Fit(a) => self.replay_fit(a, label)?,
                Decoded::Tree(op) => {
                    if !self.restructure(op, label) {
                        let why = self.sheet_warning.take();
                        return Err(why.unwrap_or_else(|| "the file cannot take it now".into()));
                    }
                }
                Decoded::Command(cmd) => {
                    self.track_added_sheet(&cmd);
                    let done = (*cmd).clone();
                    self.history_step(|h, s| {
                        h.run(s, *cmd);
                        None
                    });
                    self.after_command(&done, true);
                }
            },
            UNDO | REDO => {
                let back = tag == UNDO;
                // A step from before the journal started is put on its stack first.
                if d.u8()? != 0 {
                    let decoded = get_command(d, self, label, !back)?;
                    if let Decoded::Command(cmd) = &decoded {
                        self.track_added_sheet(cmd);
                    }
                    match decoded {
                        Decoded::Command(cmd) if back => {
                            // Done before the journal started: the file holds the graph it made.
                            for g in cmd.graph.iter().flat_map(|g| &g.graphs) {
                                self.newgraph.in_file.insert(g.name.clone());
                            }
                            self.history.preload_done(*cmd);
                        }
                        Decoded::Command(cmd) => self.history.preload_undone(*cmd),
                        Decoded::Fit(a) => return self.replay_fit(a, label),
                        Decoded::Tree(_) => return Err("the steps are out of order".into()),
                    }
                }
                let done = self
                    .history_step(|h, s| {
                        if back {
                            h.undo(s).cloned()
                        } else {
                            h.redo(s).cloned()
                        }
                    })
                    .ok_or("there is no such step")?;
                if done.label != label {
                    return Err("the steps are out of order".into());
                }
                self.after_command(&done, !back);
                // A large file's structural step runs beside the window: the next record
                // builds on it.
                self.tree_wait();
            }
            IMPORT => self.replay_import(d)?,
            LOST => return Err("this kind of change could not be kept".into()),
            _ => return Err("a newer Exodus wrote it".into()),
        }
        Ok(())
    }

    /// Restore: the journal's records, carried out on the file as it is open now.
    pub(crate) fn recovery_restore(&mut self) {
        let Some(mut r) = self.recovery.take() else {
            return;
        };
        if let Some(offer) = r.offer.take()
            && let Err(e) = self.restore(&mut r, offer)
        {
            r.off = true;
            self.status_note = Some(format!("Crash recovery is off for this window: {e}"));
        }
        self.recovery = Some(r);
        self.persist_layout();
    }

    fn restore(&mut self, r: &mut Recovery, offer: Offer) -> R<()> {
        let Offer {
            mut file,
            path,
            bytes,
        } = offer;
        let found = records(&bytes);
        let (first, rest) = found.split_first().ok_or("the journal is empty")?;
        let head = read_head(first.0)?;
        let now = self.companion_text().unwrap_or_default();
        if head.graphs != now {
            self.replace_companion(&head.graphs)?;
        }
        r.base = head.graphs;
        let (mut good, mut notes, mut failed) = (first.1, Vec::new(), None);
        for (k, (payload, end)) in rest.iter().enumerate() {
            let mut d = Dec(payload);
            let (tag, label) = (d.u8()?, d.str()?);
            if tag == NOTE {
                notes.push(format!("Not kept: {label}"));
            } else if let Err(why) = self.replay(tag, &label, &mut d) {
                failed = Some((label, why, rest.len() - k));
                break;
            }
            good = *end;
        }
        if let Some((label, why, left)) = &failed {
            // Nothing is thrown away: the whole journal, and the graphs as they were on disk,
            // are copied before this one is cut back to what could be restored.
            std::fs::write(path.with_extension("incomplete"), &bytes).map_err(|e| e.to_string())?;
            if !now.is_empty() {
                std::fs::write(path.with_extension("incomplete-graphs"), &now)
                    .map_err(|e| e.to_string())?;
            }
            notes.insert(
                0,
                format!("Cannot be recovered: \u{201c}{label}\u{201d}, because {why}."),
            );
            notes.push(format!(
                "Restored up to that step; {} not restored. The journal is kept in {}.",
                crate::draw::plural(*left, "record", "records"),
                path.with_extension("incomplete").display()
            ));
        }
        let mut damaged = String::new();
        if failed.is_none() && good < bytes.len() {
            let aside = path.with_extension("unreadable");
            std::fs::write(&aside, &bytes).map_err(|e| e.to_string())?;
            damaged = format!(
                " The end of the journal is damaged; a copy is kept in {}.",
                aside.display()
            );
        }
        file.set_len(good as u64)
            .and_then(|()| file.seek(SeekFrom::End(0)).map(|_| ()))
            .map_err(|e| e.to_string())?;
        let mut j = Journal::new(file, path)?;
        j.known = self.history.ids().collect();
        r.journal = Some(j);
        self.history.noted.clear();
        let restored = summary(&records(&bytes[..good])).0;
        self.flash = Some(format!(
            "Restored {}. Nothing is saved yet.{damaged}",
            crate::draw::plural(restored, "change", "changes")
        ));
        if !notes.is_empty() {
            self.save.sheet = Some(crate::saveview::SaveSheet::Recovery(Ask::Report {
                lines: notes,
            }));
        }
        Ok(())
    }

    /// Discard: the offered journal is removed.
    pub(crate) fn recovery_discard(&mut self) {
        if let Some(o) = self.recovery.as_mut().and_then(|r| r.offer.take()) {
            let _ = std::fs::remove_file(&o.path);
        }
    }

    /// Not now: the journal stays for the next time the file is opened.
    pub(crate) fn recovery_later(&mut self) {
        if let Some(r) = self.recovery.as_mut() {
            r.offer = None;
        }
    }

    /// The window closes without saving, by choice: nothing is left to recover.
    pub(crate) fn recovery_close(&mut self) {
        self.history.noted.clear();
        if let Some(mut r) = self.recovery.take()
            && let Some(j) = r.journal.take()
        {
            j.remove();
        }
    }
}

#[cfg(test)]
#[path = "recovery_tests.rs"]
mod tests;
