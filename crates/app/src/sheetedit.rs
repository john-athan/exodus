//! Editing worksheets: what typed or pasted text means for a column, and the changes to a
//! sheet's cells and structure as undoable operations. Pure: no drawing, no window.
//!
//! The rules that keep the numbers trustworthy:
//!
//! * Text is read without locale: `1.5`, `-2`, `1e-3` are numbers; `1,5` is not (a comma is
//!   never a decimal point), and the reason says so.
//! * `--` or nothing is Origin's missing value, stored as the exact double [`MISSING`].
//! * A cell's value is changed only when the person typed or pasted into it: an operation
//!   names exactly the rows it replaces, and keeps the values it replaced for undo, bit for
//!   bit.
//! * A numeric column takes text only when the person confirms it (see [`decide`]); a paste
//!   never turns a numeric column into a text one.
//!
//! "Set Column Values" (formulas) plugs in at [`set_cells`]: whatever computes the values hands
//! them over as [`Value`]s and gets one undoable command, like a paste.

use crate::edit::parse_number;
use exodus_model::{
    Cell, Column, ColumnData, Designation, MISSING, Mask, SetFormula, Worksheet, is_missing,
};
use std::collections::BTreeSet;
use std::ops::Range;

/// A cell's content as typed or pasted, read without locale.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Number(f64),
    /// Origin's missing value: typed as `--` or left empty.
    Missing,
    Text(String),
}

/// Reads typed text: a finite number in the fixed format, `--` or nothing for missing, else
/// text exactly as typed.
pub fn read(s: &str) -> Value {
    let t = s.trim();
    if t.is_empty() || t == "--" {
        return Value::Missing;
    }
    match parse_number(t) {
        Ok(v) => Value::Number(v),
        Err(_) => Value::Text(s.to_string()),
    }
}

/// Whether `s` reads as a number once its commas are taken as decimal points or thousands
/// separators: text that was most likely meant as a number in another locale.
pub fn locale_number(s: &str) -> bool {
    let t = s.trim();
    t.contains(',')
        && t.chars().any(|c| c.is_ascii_digit())
        && (t.replacen(',', ".", 1).parse::<f64>().is_ok()
            || t.replace(',', "").parse::<f64>().is_ok())
}

/// Why `s` cannot be a cell's number although it is written as one: beyond the largest
/// double (`1e309`), or so small it would be stored as 0 (`1e-400`). `None` for anything
/// else, numbers and text alike.
pub fn out_of_range(s: &str) -> Option<String> {
    let t = s.trim().replace('\u{2212}', "-");
    let t = t.strip_prefix('+').unwrap_or(&t);
    // Only what is written as a number: "inf" and "NaN" are words.
    if !t.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let v: f64 = t.parse().ok()?;
    let mantissa = t.split(['e', 'E']).next().unwrap_or("");
    if v.is_infinite() {
        Some(format!(
            "\"{t}\" is beyond the largest number a cell holds (about 1.8e308)"
        ))
    } else if v == 0.0 && mantissa.chars().any(|c| ('1'..='9').contains(&c)) {
        Some(format!(
            "\"{t}\" is below the smallest number a cell holds (about 4.9e-324) and would be stored as 0"
        ))
    } else {
        None
    }
}

/// The kind of a column, as far as typing into it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Numeric,
    Text,
    Mixed,
}

pub fn kind(d: &ColumnData) -> Kind {
    match d {
        ColumnData::Numeric(_) => Kind::Numeric,
        ColumnData::Text(_) => Kind::Text,
        ColumnData::Mixed(_) => Kind::Mixed,
    }
}

/// What a commit of typed text into a cell of a `kind` column does.
#[derive(Clone, Debug, PartialEq)]
pub enum Verdict {
    /// Store the value.
    Store(Value),
    /// Store it only on a second Return: the reason is shown under the cell first. `retype`
    /// says the column becomes Text & Numeric.
    Confirm {
        value: Value,
        reason: String,
        retype: bool,
    },
    /// Not stored at all: the reason is shown under the cell until the text is changed.
    Refuse(String),
}

/// What typing `text` into a cell of column `name` (of `kind`) means.
///
/// A numeric column holds numbers: text there is a decision the person makes on purpose, so
/// the first Return explains and a second Return with the same text stores it (and the column
/// becomes Text & Numeric). Text that reads as a number in another locale (`1,5`) is refused
/// in numeric and Text & Numeric columns alike, since it was most likely meant as a number. A
/// Text column stores what was typed as it is.
pub fn decide(kind: Kind, name: &str, text: &str) -> Verdict {
    if kind == Kind::Text {
        return Verdict::Store(Value::Text(text.to_string()));
    }
    if let Some(why) = out_of_range(text) {
        // Meant as a number, and no double holds it: storing it as text, or as 0, would hide
        // that.
        return Verdict::Refuse(format!("{why}. Esc cancels."));
    }
    let v = read(text);
    let Value::Text(t) = &v else {
        return Verdict::Store(v);
    };
    let shown = t.trim();
    if locale_number(t) {
        // Almost surely meant as a number: never stored as text behind the user's back.
        return Verdict::Refuse(format!(
            "\"{shown}\" is not a number: decimals take a point (1.5), no thousands separators. Esc cancels."
        ));
    }
    match kind {
        Kind::Numeric => Verdict::Confirm {
            reason: format!(
                "\"{shown}\" is not a number. Return again stores it as text and makes {name} a Text & Numeric column; Esc cancels."
            ),
            value: v,
            retype: true,
        },
        _ => Verdict::Store(v),
    }
}

/// The number cell at `row` of column `col`, unless it is missing.
pub fn number_at(ws: &Worksheet, col: usize, row: usize) -> Option<f64> {
    let x = match &ws.columns.get(col)?.data {
        ColumnData::Numeric(v) => *v.get(row)?,
        ColumnData::Mixed(v) => match v.get(row)? {
            Cell::Number(x) => *x,
            _ => return None,
        },
        ColumnData::Text(_) => return None,
    };
    (!is_missing(x)).then_some(x)
}

/// The text a cell starts editing with: every digit of a number (the shortest text that reads
/// back as the same double), `--` for missing, text as it is.
pub fn edit_text(ws: &Worksheet, col: usize, row: usize) -> String {
    let Some(c) = ws.columns.get(col) else {
        return String::new();
    };
    match &c.data {
        ColumnData::Numeric(v) => match v.get(row) {
            Some(&x) if is_missing(x) => "--".into(),
            Some(&x) => crate::table::exact(x),
            None => String::new(),
        },
        ColumnData::Text(v) => v.get(row).cloned().unwrap_or_default(),
        ColumnData::Mixed(v) => match v.get(row) {
            Some(Cell::Number(x)) if is_missing(*x) => "--".into(),
            Some(Cell::Number(x)) => crate::table::exact(*x),
            Some(Cell::Text(s)) => s.clone(),
            Some(Cell::Empty) => "--".into(),
            None => String::new(),
        },
    }
}

/// Whether cell `row` of column `col` already holds `v`, bit for bit. Past the end of the
/// column there is nothing, which a missing value (or empty text) leaves as it is.
pub fn holds(ws: &Worksheet, col: usize, row: usize, v: &Value) -> bool {
    let Some(c) = ws.columns.get(col) else {
        return false;
    };
    let same_num = |x: f64| match v {
        Value::Number(y) => x.to_bits() == y.to_bits(),
        Value::Missing => is_missing(x),
        Value::Text(_) => false,
    };
    match &c.data {
        ColumnData::Numeric(d) => d.get(row).map_or(*v == Value::Missing, |&x| same_num(x)),
        ColumnData::Text(d) => match (d.get(row), v) {
            (Some(s), Value::Text(t)) => s == t,
            (None, Value::Text(t)) => t.is_empty(),
            (None, Value::Missing) => true,
            _ => false,
        },
        ColumnData::Mixed(d) => match (d.get(row), v) {
            (None, Value::Missing) | (Some(Cell::Empty), Value::Missing) => true,
            (Some(Cell::Number(x)), _) => same_num(*x),
            (Some(Cell::Text(s)), Value::Text(t)) => s == t,
            _ => false,
        },
    }
}

/// Number of cells in a column.
pub fn len(d: &ColumnData) -> usize {
    match d {
        ColumnData::Numeric(v) => v.len(),
        ColumnData::Text(v) => v.len(),
        ColumnData::Mixed(v) => v.len(),
    }
}

/// Rows of a sheet: its longest column.
pub fn rows(ws: &Worksheet) -> usize {
    ws.columns.iter().map(|c| len(&c.data)).max().unwrap_or(0)
}

/// `n` empty cells of a `kind` column: the missing value, empty text, empty cells.
fn blanks(kind: Kind, n: usize) -> ColumnData {
    match kind {
        Kind::Numeric => ColumnData::Numeric(vec![MISSING; n]),
        Kind::Text => ColumnData::Text(vec![String::new(); n]),
        Kind::Mixed => ColumnData::Mixed(vec![Cell::Empty; n]),
    }
}

/// Rows `r` of a column, as a column of the same kind.
pub(crate) fn slice(d: &ColumnData, r: Range<usize>) -> ColumnData {
    match d {
        ColumnData::Numeric(v) => ColumnData::Numeric(v[r].to_vec()),
        ColumnData::Text(v) => ColumnData::Text(v[r].to_vec()),
        ColumnData::Mixed(v) => ColumnData::Mixed(v[r].to_vec()),
    }
}

/// Values in the representation of a `kind` column. `None` when text meets a numeric one.
fn encode(kind: Kind, values: &[Value]) -> Option<ColumnData> {
    Some(match kind {
        Kind::Numeric => ColumnData::Numeric(
            values
                .iter()
                .map(|v| match v {
                    Value::Number(x) => Some(*x),
                    Value::Missing => Some(MISSING),
                    Value::Text(_) => None,
                })
                .collect::<Option<Vec<f64>>>()?,
        ),
        Kind::Text => ColumnData::Text(
            values
                .iter()
                .map(|v| match v {
                    Value::Number(x) => crate::table::exact(*x),
                    Value::Missing => String::new(),
                    Value::Text(s) => s.clone(),
                })
                .collect(),
        ),
        Kind::Mixed => ColumnData::Mixed(
            values
                .iter()
                .map(|v| match v {
                    Value::Number(x) => Cell::Number(*x),
                    Value::Missing => Cell::Empty,
                    Value::Text(s) => Cell::Text(s.clone()),
                })
                .collect(),
        ),
    })
}

/// A numeric column as a Text & Numeric one; every number keeps its bits (the missing value
/// too).
fn to_mixed(d: &ColumnData) -> ColumnData {
    match d {
        ColumnData::Numeric(v) => ColumnData::Mixed(v.iter().map(|&x| Cell::Number(x)).collect()),
        other => other.clone(),
    }
}

/// What the inspector edits of a column besides its cells.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Meta {
    pub long_name: String,
    pub units: String,
    pub comments: String,
    pub designation: Designation,
    /// [`Column::width`].
    pub width: u16,
}

pub fn meta(c: &Column) -> Meta {
    Meta {
        long_name: c.long_name.clone(),
        units: c.units.clone(),
        comments: c.comments.clone(),
        designation: c.designation,
        width: c.width,
    }
}

/// One reversible change to a sheet.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// Rows `start..start + old.len()` of column `col` become `new` (the lengths may differ:
    /// rows inserted, deleted, or the column grown past its end). `old` and `new` are of the
    /// column's kind.
    Splice {
        col: usize,
        start: usize,
        old: ColumnData,
        new: ColumnData,
        /// The column's mask before and after, when the rows moved under masked ones (rows
        /// inserted or deleted among them); `None` when the mask stays as it is.
        mask: Option<(Mask, Mask)>,
    },
    /// The whole data of column `col` changes kind (a numeric column takes text).
    Retype {
        col: usize,
        old: ColumnData,
        new: ColumnData,
    },
    Meta {
        col: usize,
        old: Meta,
        new: Meta,
    },
    /// The column's formula changes; its values are changed by their own operations.
    Formula {
        col: usize,
        old: Option<Box<SetFormula>>,
        new: Option<Box<SetFormula>>,
    },
    InsertColumn {
        at: usize,
        column: Column,
    },
    /// The column at `from` goes to `to`; the others keep their order.
    MoveColumn {
        from: usize,
        to: usize,
    },
    RemoveColumn {
        at: usize,
        column: Column,
    },
}

/// Which sheet a change is about: the tree row of its workbook and the sheet's index, with
/// their names for messages.
#[derive(Clone, Debug, PartialEq)]
pub struct SheetChange {
    pub book_row: usize,
    pub sheet: usize,
    /// The workbook's window id: what Save and undo find it by when names repeat.
    pub book_id: exodus_model::WindowId,
    pub book: String,
    pub sheet_name: String,
    pub ops: Vec<Op>,
    /// A sheet added to the workbook in the same step (the table of a peak fit).
    pub new_sheet: Option<Box<Worksheet>>,
}

fn splice(data: &mut ColumnData, start: usize, remove: usize, insert: &ColumnData) -> bool {
    fn go<T: Clone>(v: &mut Vec<T>, start: usize, remove: usize, ins: &[T]) -> bool {
        if start + remove > v.len() {
            return false;
        }
        v.splice(start..start + remove, ins.iter().cloned());
        true
    }
    match (data, insert) {
        (ColumnData::Numeric(v), ColumnData::Numeric(i)) => go(v, start, remove, i),
        (ColumnData::Text(v), ColumnData::Text(i)) => go(v, start, remove, i),
        (ColumnData::Mixed(v), ColumnData::Mixed(i)) => go(v, start, remove, i),
        _ => false,
    }
}

fn apply_op(ws: &mut Worksheet, op: &Op, forward: bool) -> Result<(), String> {
    let gone = || "the sheet no longer matches this step".to_string();
    match op {
        Op::Splice {
            col,
            start,
            old,
            new,
            mask,
        } => {
            let (rm, ins) = if forward { (old, new) } else { (new, old) };
            let c = ws.columns.get_mut(*col).ok_or_else(gone)?;
            if !splice(&mut c.data, *start, len(rm), ins) {
                return Err(gone());
            }
            if let Some((before, after)) = mask {
                c.mask = if forward { after } else { before }.clone();
            }
        }
        Op::Retype { col, old, new } => {
            let c = ws.columns.get_mut(*col).ok_or_else(gone)?;
            c.data = if forward { new.clone() } else { old.clone() };
        }
        Op::Meta { col, old, new } => {
            let c = ws.columns.get_mut(*col).ok_or_else(gone)?;
            let m = if forward { new } else { old };
            c.long_name = m.long_name.clone();
            c.units = m.units.clone();
            c.comments = m.comments.clone();
            c.designation = m.designation;
            c.width = m.width;
        }
        Op::Formula { col, old, new } => {
            let c = ws.columns.get_mut(*col).ok_or_else(gone)?;
            c.formula = if forward { new } else { old }.clone();
        }
        Op::MoveColumn { from, to } => {
            let (a, b) = if forward { (from, to) } else { (to, from) };
            if *a >= ws.columns.len() || *b >= ws.columns.len() {
                return Err(gone());
            }
            let column = ws.columns.remove(*a);
            ws.columns.insert(*b, column);
        }
        Op::InsertColumn { at, column } | Op::RemoveColumn { at, column } => {
            let insert = matches!(op, Op::InsertColumn { .. }) == forward;
            if insert {
                if *at > ws.columns.len() {
                    return Err(gone());
                }
                ws.columns.insert(*at, column.clone());
            } else {
                if *at >= ws.columns.len() {
                    return Err(gone());
                }
                ws.columns.remove(*at);
            }
        }
    }
    Ok(())
}

/// Carries out `ops` on `ws` (forward), or takes them back in reverse order.
pub fn apply(ws: &mut Worksheet, ops: &[Op], forward: bool) -> Result<(), String> {
    if forward {
        ops.iter().try_for_each(|op| apply_op(ws, op, true))
    } else {
        ops.iter().rev().try_for_each(|op| apply_op(ws, op, false))
    }
}

/// The operations that write `values` into column `col` from row `start` down. Past the end of
/// the column it grows, the rows between its end and `start` filled with empty cells. Text
/// into a numeric column needs `retype` (the person confirmed it): the column becomes Text &
/// Numeric first; without it the write is refused.
///
/// This is also where "Set Column Values" hands over what a formula computed.
pub fn set_cells(
    ws: &Worksheet,
    col: usize,
    start: usize,
    values: &[Value],
    retype: bool,
) -> Result<Vec<Op>, String> {
    let c = ws
        .columns
        .get(col)
        .ok_or_else(|| format!("There is no column {}", col + 1))?;
    let mut ops = Vec::new();
    let mut k = kind(&c.data);
    // The column is copied only when it changes kind.
    let mut retyped: Option<ColumnData> = None;
    let has_text = values.iter().any(|v| matches!(v, Value::Text(_)));
    if k == Kind::Numeric && has_text {
        if !retype {
            return Err(format!(
                "{} holds numbers: text needs to be confirmed",
                c.name
            ));
        }
        let new = to_mixed(&c.data);
        ops.push(Op::Retype {
            col,
            old: c.data.clone(),
            new: new.clone(),
        });
        retyped = Some(new);
        k = Kind::Mixed;
    }
    let data = retyped.as_ref().unwrap_or(&c.data);
    let encoded = encode(k, values).ok_or_else(|| format!("{} holds numbers", c.name))?;
    ops.push(splice_op(data, col, start, encoded));
    Ok(ops)
}

/// The operations that make column `col` hold `new` in place of all it holds: its rows are
/// replaced, its mask keeps the rows that still exist, and a column of another kind changes
/// kind first. A Text & Numeric column stays one when the new data is numbers. Nothing when
/// the data is the same. (A re-import's way of refreshing a column.)
pub fn replace_column(ws: &Worksheet, col: usize, new: ColumnData) -> Vec<Op> {
    let Some(c) = ws.columns.get(col) else {
        return Vec::new();
    };
    let new = if kind(&c.data) == Kind::Mixed {
        to_mixed(&new)
    } else {
        new
    };
    if c.data == new {
        return Vec::new();
    }
    let mut mask = c.mask.clone();
    mask.truncate(len(&new));
    let mask = (mask != c.mask).then(|| (c.mask.clone(), mask));
    let mut ops = Vec::new();
    let mut old = c.data.clone();
    if kind(&old) != kind(&new) {
        let blank = blanks(kind(&new), len(&old));
        ops.push(Op::Retype {
            col,
            old,
            new: blank.clone(),
        });
        old = blank;
    }
    ops.push(Op::Splice {
        col,
        start: 0,
        old,
        new,
        mask,
    });
    ops
}

/// [`replace_column`] with no rows at all, in the column's own kind.
pub fn empty_column(ws: &Worksheet, col: usize) -> Vec<Op> {
    match ws.columns.get(col) {
        Some(c) => replace_column(ws, col, blanks(kind(&c.data), 0)),
        None => Vec::new(),
    }
}

/// Empties the cells `rows` x `cols` (missing values, empty text). Cells past the end of a
/// column are not there and stay so.
pub fn clear(ws: &Worksheet, rows: Range<usize>, cols: Range<usize>) -> Vec<Op> {
    let mut ops = Vec::new();
    for col in cols {
        let Some(c) = ws.columns.get(col) else { break };
        let n = len(&c.data);
        let (a, b) = (rows.start.min(n), rows.end.min(n));
        if a >= b {
            continue;
        }
        ops.push(Op::Splice {
            col,
            start: a,
            old: slice(&c.data, a..b),
            new: blanks(kind(&c.data), b - a),
            mask: None,
        });
    }
    ops
}

/// A column's mask before and after `removed` rows at `start` are replaced by `inserted` empty
/// ones: the masked rows below move with their cells, the removed ones go. `None` when the
/// mask stays as it is. (A mask that is not understood has no rows to move.)
fn moved_mask(mask: &Mask, start: usize, removed: usize, inserted: usize) -> Option<(Mask, Mask)> {
    if mask.is_empty() || removed == inserted {
        return None;
    }
    let rows = mask
        .rows()
        .iter()
        .filter_map(|&r| {
            let r = r as usize;
            if r < start {
                Some(r)
            } else if r < start + removed {
                None
            } else {
                Some(r - removed + inserted)
            }
        })
        .filter_map(|r| u32::try_from(r).ok())
        .collect();
    Some((mask.clone(), Mask::new(rows)))
}

/// Inserts `n` empty rows before row `at` in every column that reaches it (a column that ends
/// at `at` gets them at its end).
pub fn insert_rows(ws: &Worksheet, at: usize, n: usize) -> Vec<Op> {
    ws.columns
        .iter()
        .enumerate()
        .filter(|(_, c)| len(&c.data) >= at && n > 0)
        .map(|(col, c)| Op::Splice {
            col,
            start: at,
            old: blanks(kind(&c.data), 0),
            new: blanks(kind(&c.data), n),
            mask: moved_mask(&c.mask, at, 0, n),
        })
        .collect()
}

/// Deletes rows `rows` from every column; the rows below move up.
pub fn delete_rows(ws: &Worksheet, rows: Range<usize>) -> Vec<Op> {
    let mut ops = Vec::new();
    for (col, c) in ws.columns.iter().enumerate() {
        let n = len(&c.data);
        let (a, b) = (rows.start.min(n), rows.end.min(n));
        if a >= b {
            continue;
        }
        ops.push(Op::Splice {
            col,
            start: a,
            old: slice(&c.data, a..b),
            new: blanks(kind(&c.data), 0),
            mask: moved_mask(&c.mask, a, b - a, 0),
        });
    }
    ops
}

/// Origin's column names in order: A..Z, AA, AB, ...
pub(crate) fn letters(mut i: usize) -> String {
    let mut s = Vec::new();
    loop {
        s.push(b'A' + (i % 26) as u8);
        if i < 26 {
            break;
        }
        i = i / 26 - 1;
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

/// The first name in Origin's order that is not in `taken`. `taken` holds the sheet's names
/// and every name a plot of the project still points at in this sheet, so a new column never
/// picks up the plot of a deleted one.
pub fn next_name(taken: &BTreeSet<String>) -> String {
    (0..)
        .map(letters)
        .find(|n| !taken.contains(n))
        .unwrap_or_default()
}

/// A new, empty Y column: numeric, or Text & Numeric (Origin's default for a new column) when
/// the file has no numeric worksheet column to copy a header from and the writer can only
/// store the new one that way.
pub fn new_column_of(name: String, numeric: bool) -> Column {
    Column {
        name,
        designation: Designation::Y,
        data: if numeric {
            ColumnData::Numeric(Vec::new())
        } else {
            ColumnData::Mixed(Vec::new())
        },
        ..Column::default()
    }
}

/// Inserts `n` new numeric columns before column `at`, named from `taken` on (the tests; the
/// menu asks [`insert_columns_of`]).
#[cfg(test)]
pub fn insert_columns(at: usize, n: usize, taken: &BTreeSet<String>) -> Vec<Op> {
    insert_columns_of(at, n, taken, true)
}

/// [`insert_columns`] with the kind of the new columns: `numeric` as
/// `Viewer::new_column_numeric` answers.
pub fn insert_columns_of(at: usize, n: usize, taken: &BTreeSet<String>, numeric: bool) -> Vec<Op> {
    let mut taken = taken.clone();
    (0..n)
        .map(|k| {
            let name = next_name(&taken);
            taken.insert(name.clone());
            Op::InsertColumn {
                at: at + k,
                column: new_column_of(name, numeric),
            }
        })
        .collect()
}

/// Deletes columns `cols`, the last first so each index still names its column.
pub fn delete_columns(ws: &Worksheet, cols: Range<usize>) -> Vec<Op> {
    cols.rev()
        .filter_map(|at| {
            Some(Op::RemoveColumn {
                at,
                column: ws.columns.get(at)?.clone(),
            })
        })
        .collect()
}

/// Sets the inspector's fields of column `col`; nothing when they are unchanged.
pub fn set_meta(ws: &Worksheet, col: usize, new: Meta) -> Vec<Op> {
    match ws.columns.get(col) {
        Some(c) if meta(c) != new => vec![Op::Meta {
            col,
            old: meta(c),
            new,
        }],
        _ => Vec::new(),
    }
}

/// Tab-separated text as a block of cells, borrowed from the text: lines end at `\n` (a `\r`
/// before it is dropped), the last line break is not a row, short rows end in empty cells.
/// Nothing is copied: a pasted block of 178 MB is read in place.
pub struct Tsv<'a> {
    lines: Vec<&'a str>,
    width: usize,
}

impl<'a> Tsv<'a> {
    pub fn parse(text: &'a str) -> Tsv<'a> {
        let body = text.strip_suffix('\n').unwrap_or(text);
        let body = body.strip_suffix('\r').unwrap_or(body);
        if body.is_empty() {
            return Tsv {
                lines: Vec::new(),
                width: 0,
            };
        }
        let lines: Vec<&str> = body
            .split('\n')
            .map(|l| l.strip_suffix('\r').unwrap_or(l))
            .collect();
        let width = lines
            .iter()
            .map(|l| l.bytes().filter(|&b| b == b'\t').count() + 1)
            .max()
            .unwrap_or(0);
        Tsv { lines, width }
    }

    pub fn height(&self) -> usize {
        self.lines.len()
    }

    pub fn width(&self) -> usize {
        self.width
    }

    /// Every row as owned cells, padded to the width (for tests and small blocks).
    #[cfg(test)]
    pub fn rows(&self) -> Vec<Vec<String>> {
        self.lines
            .iter()
            .map(|l| {
                let mut r: Vec<String> = l.split('\t').map(str::to_string).collect();
                r.resize(self.width, String::new());
                r
            })
            .collect()
    }
}

/// Name of a cell: column name and row number in brackets (`B[7]`). Column names may end in
/// digits (`Y2`, `E.Y2`), so the row is never written straight after the name.
pub fn cell_name(ws: &Worksheet, row: usize, col: usize) -> String {
    let c = ws
        .columns
        .get(col)
        .map_or_else(|| letters(col), |c| c.name.clone());
    format!("{c}[{}]", row + 1)
}

/// Why a sheet of `rows` rows cannot be saved, in the writer's words, or `None`. The limit is
/// the reader's ([`exodus_opj::blob::MAX_ROWS`]): the writer refuses more, so the editor does
/// too, before anything changes.
pub fn rows_refusal(rows: usize) -> Option<String> {
    let max = exodus_opj::blob::MAX_ROWS;
    (rows as u64 > max).then(|| format!("{rows} rows; the reader reads at most {max}"))
}

/// The rows each column of `ws` has after `ops` (columns inserted and removed included).
pub fn rows_after(ws: &Worksheet, ops: &[Op]) -> usize {
    let mut lens: Vec<usize> = ws.columns.iter().map(|c| len(&c.data)).collect();
    for op in ops {
        match op {
            Op::Splice { col, old, new, .. } => {
                if let Some(n) = lens.get_mut(*col) {
                    *n = (*n + len(new)).saturating_sub(len(old));
                }
            }
            Op::Retype { col, new, .. } => {
                if let Some(n) = lens.get_mut(*col) {
                    *n = len(new);
                }
            }
            Op::InsertColumn { at, column } => {
                lens.insert((*at).min(lens.len()), len(&column.data));
            }
            Op::RemoveColumn { at, .. } => {
                if *at < lens.len() {
                    lens.remove(*at);
                }
            }
            Op::Meta { .. } | Op::Formula { .. } => {}
            Op::MoveColumn { from, to } => {
                if *from < lens.len() && *to < lens.len() {
                    let n = lens.remove(*from);
                    lens.insert(*to, n);
                }
            }
        }
    }
    lens.into_iter().max().unwrap_or(0)
}

/// One pasted column as it is read: the cells in the representation its column needs.
enum Built {
    Numbers(Vec<f64>),
    Cells(Vec<Cell>),
    Texts(Vec<String>),
}

/// Why a pasted cell cannot go where it would land: its row in the block, and the reason.
type Bad = (usize, Why);

enum Why {
    /// Written as a number no double holds (`1e309`): the reason.
    Range(String),
    /// A number in another locale (`1,5`): the cell as pasted.
    Locale(String),
    /// Text for a numeric column: the cell as pasted.
    Text(String),
    /// Text the file cannot hold, in the writer's words.
    Unwritable(String),
    Thread,
}

/// Reads column `j` of rows `lines` (starting at block row `first`) for a column of `kind`;
/// `grows` says a numeric column is new and may become Text & Numeric for text.
fn read_column(
    lines: &[&str],
    first: usize,
    j: usize,
    kind: Option<Kind>,
    opju: bool,
) -> Result<Built, Bad> {
    let writable = |i: usize, t: &str| match exodus_opj::write::cell_text_refusal(t, opju) {
        Some(why) => Err((first + i, Why::Unwritable(why))),
        None => Ok(()),
    };
    fn field(l: &str, j: usize) -> &str {
        l.split('\t').nth(j).unwrap_or("")
    }
    if kind == Some(Kind::Text) {
        let mut out = Vec::with_capacity(lines.len());
        for (i, l) in lines.iter().enumerate() {
            let t = field(l, j);
            writable(i, t)?;
            out.push(t.to_string());
        }
        return Ok(Built::Texts(out));
    }
    let mut nums: Vec<f64> = Vec::with_capacity(lines.len());
    let mut cells: Option<Vec<Cell>> = (kind == Some(Kind::Mixed)).then(Vec::new);
    for (i, l) in lines.iter().enumerate() {
        let s = field(l, j);
        if let Some(why) = out_of_range(s) {
            return Err((first + i, Why::Range(why)));
        }
        if locale_number(s) {
            return Err((first + i, Why::Locale(s.trim().to_string())));
        }
        let v = read(s);
        if let Value::Text(t) = &v {
            writable(i, t)?;
        }
        if let Value::Text(t) = &v
            && cells.is_none()
        {
            if kind == Some(Kind::Numeric) {
                return Err((first + i, Why::Text(t.trim().to_string())));
            }
            // A new column with text: Text & Numeric, the numbers so far kept bit for bit.
            cells = Some(
                nums.drain(..)
                    .map(|x| {
                        if is_missing(x) {
                            Cell::Empty
                        } else {
                            Cell::Number(x)
                        }
                    })
                    .collect(),
            );
        }
        match (&mut cells, v) {
            (Some(c), Value::Number(x)) => c.push(Cell::Number(x)),
            (Some(c), Value::Missing) => c.push(Cell::Empty),
            (Some(c), Value::Text(t)) => c.push(Cell::Text(t)),
            (None, Value::Number(x)) => nums.push(x),
            (None, _) => nums.push(MISSING),
        }
    }
    Ok(match cells {
        Some(c) => Built::Cells(c),
        None => Built::Numbers(nums),
    })
}

/// [`read_column`] over every row, the rows shared among threads for a large block; the
/// first refusal by row wins, so the reason does not depend on the thread count.
fn read_column_all(lines: &[&str], j: usize, kind: Option<Kind>, opju: bool) -> Result<Built, Bad> {
    const PER_THREAD: usize = 50_000;
    let threads = exodus_model::host::threads()
        .min(lines.len() / PER_THREAD)
        .max(1);
    if threads == 1 {
        return read_column(lines, 0, j, kind, opju);
    }
    let chunk = lines.len().div_ceil(threads);
    let parts: Vec<Result<Built, Bad>> = std::thread::scope(|sc| {
        let handles: Vec<_> = lines
            .chunks(chunk)
            .enumerate()
            .map(|(k, part)| sc.spawn(move || read_column(part, k * chunk, j, kind, opju)))
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or(Err((0, Why::Thread))))
            .collect()
    });
    let mut out: Option<Built> = None;
    for p in parts {
        let p = p?;
        out = Some(match (out, p) {
            (None, p) => p,
            (Some(Built::Numbers(mut a)), Built::Numbers(b)) => {
                a.extend(b);
                Built::Numbers(a)
            }
            (Some(Built::Texts(mut a)), Built::Texts(b)) => {
                a.extend(b);
                Built::Texts(a)
            }
            (Some(a), b) => {
                let mut c = into_cells(a);
                c.extend(into_cells(b));
                Built::Cells(c)
            }
        });
    }
    Ok(out.unwrap_or(Built::Numbers(Vec::new())))
}

fn into_cells(b: Built) -> Vec<Cell> {
    match b {
        Built::Cells(c) => c,
        Built::Numbers(v) => v
            .into_iter()
            .map(|x| {
                if is_missing(x) {
                    Cell::Empty
                } else {
                    Cell::Number(x)
                }
            })
            .collect(),
        Built::Texts(t) => t
            .into_iter()
            .map(|s| {
                if s.is_empty() {
                    Cell::Empty
                } else {
                    Cell::Text(s)
                }
            })
            .collect(),
    }
}

/// The operations that paste `block` with its top-left cell at `top`, `left`. Columns past the
/// last one are added (numeric when every pasted cell of theirs is a number or empty, else Text
/// & Numeric), rows past the end grow the columns. Refused, with nothing changed, when a cell
/// reads as a number in another locale (`1,5`) or none can hold it (`1e309`), text would land
/// in a numeric column, a text is one the file (`.opju` when `opju`) cannot hold, or the sheet
/// would get more rows than the file can hold.
///
/// The block is read column by column straight from the pasted text, never as a grid of
/// strings, and the sheet is not copied: memory goes to the new cells and what undo keeps.
pub fn paste(
    ws: &Worksheet,
    top: usize,
    left: usize,
    block: &Tsv<'_>,
    taken: &BTreeSet<String>,
    opju: bool,
    numeric: bool,
) -> Result<Vec<Op>, String> {
    let (h, width) = (block.height(), block.width());
    if h == 0 || width == 0 {
        return Err("The pasteboard holds no cells".into());
    }
    if let Some(why) = rows_refusal(top + h) {
        return Err(format!("Nothing pasted: {why}"));
    }
    let mut ops = Vec::new();
    let mut taken = taken.clone();
    let mut cols = ws.columns.len();
    // Names of the columns this paste adds, for its messages.
    let mut added: Vec<String> = Vec::new();
    let name_of = |col: usize, added: &[String]| -> String {
        ws.columns
            .get(col)
            .map(|c| c.name.clone())
            .or_else(|| added.get(col - ws.columns.len()).cloned())
            .unwrap_or_else(|| letters(col))
    };
    for j in 0..width {
        let col = left + j;
        let existing = ws.columns.get(col);
        let kind = existing.map(|c| kind(&c.data));
        let built = read_column_all(&block.lines, j, kind, opju).map_err(|(i, why)| {
            let name = name_of(col, &added);
            let cell = format!("{name}[{}]", top + i + 1);
            match why {
                Why::Range(r) => format!("Nothing pasted: {cell} {r}"),
                Why::Locale(t) => format!(
                    "Nothing pasted: {cell} \"{t}\" is not a number here (decimals take a point, no thousands separators)"
                ),
                Why::Text(t) => format!(
                    "Nothing pasted: {cell} \"{t}\" is not a number, and {name} holds numbers. Type text into a cell to store it there."
                ),
                Why::Unwritable(w) => {
                    format!("Nothing pasted: {cell} cannot be saved in this file: {w}")
                }
                Why::Thread => "Nothing pasted: reading the block failed".to_string(),
            }
        })?;
        if let Some(c) = existing {
            let data = match built {
                Built::Numbers(v) => ColumnData::Numeric(v),
                Built::Cells(v) => ColumnData::Mixed(v),
                Built::Texts(v) => ColumnData::Text(v),
            };
            ops.push(splice_op(&c.data, col, top, data));
            continue;
        }
        // Columns past the last one: added, of the kind their cells need, with empty cells
        // above the paste.
        while cols < col {
            let name = next_name(&taken);
            taken.insert(name.clone());
            added.push(name.clone());
            ops.push(Op::InsertColumn {
                at: cols,
                column: new_column_of(name, numeric),
            });
            cols += 1;
        }
        let name = next_name(&taken);
        taken.insert(name.clone());
        added.push(name.clone());
        let mut column = new_column_of(name, numeric);
        column.data = match built {
            Built::Numbers(v) if numeric => {
                let mut d = vec![MISSING; top];
                d.extend(v);
                ColumnData::Numeric(d)
            }
            other => {
                let mut d = vec![Cell::Empty; top];
                d.extend(into_cells(other));
                ColumnData::Mixed(d)
            }
        };
        ops.push(Op::InsertColumn { at: cols, column });
        cols += 1;
    }
    Ok(ops)
}

/// The operation that writes `new` (of the column's kind) into `data`, column `col`, from row
/// `start` down; past the end the column grows, the rows between filled with empty cells.
fn splice_op(data: &ColumnData, col: usize, start: usize, new: ColumnData) -> Op {
    let n = len(data);
    let k = kind(data);
    let count = len(&new);
    let (at, new) = if start > n {
        let mut pad = blanks(k, start - n);
        splice(&mut pad, start - n, 0, &new);
        (n, pad)
    } else {
        (start, new)
    };
    let end = (start + count).min(n);
    // Rows written in place or past the end: no masked row moves.
    Op::Splice {
        col,
        start: at,
        old: slice(data, at.min(n)..end.max(at.min(n))),
        new,
        mask: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet() -> Worksheet {
        let col = |name: &str, data| Column {
            name: name.into(),
            data,
            ..Column::default()
        };
        Worksheet {
            name: "Sheet1".into(),
            columns: vec![
                col("A", ColumnData::Numeric(vec![1.0, 2.0, MISSING, 4.0])),
                col("B", ColumnData::Numeric(vec![0.1 + 0.2, 1.0 / 3.0])),
                col("C", ColumnData::Text(vec!["a".into(), "b".into()])),
            ],
        }
    }

    #[test]
    fn masked_rows_move_with_their_cells_and_come_back_with_undo() {
        // Column A has 4 rows, rows 1 and 3 masked.
        let mut ws = sheet();
        ws.columns[0].mask = Mask::new(vec![1, 3]);
        // Insert two rows before row 2: the masked row 3 becomes row 5, row 1 stays.
        let ops = insert_rows(&ws, 2, 2);
        let mut after = ws.clone();
        apply(&mut after, &ops, true).unwrap();
        assert_eq!(after.columns[0].mask.rows(), &[1, 5]);
        apply(&mut after, &ops, false).unwrap();
        assert_eq!(after, ws);
        // Delete rows 1 and 2: the masked row 1 goes with its cell, row 3 becomes row 1.
        let ops = delete_rows(&ws, 1..3);
        let mut after = ws.clone();
        apply(&mut after, &ops, true).unwrap();
        assert_eq!(after.columns[0].mask.rows(), &[1]);
        // Undo brings the deleted masked row back.
        apply(&mut after, &ops, false).unwrap();
        assert_eq!(after, ws);
        assert_eq!(after.columns[0].mask.rows(), &[1, 3]);
        // Typing in a masked cell moves nothing.
        let ops = set_cells(&ws, 0, 1, &[Value::Number(9.0)], false).unwrap();
        let mut after = ws.clone();
        apply(&mut after, &ops, true).unwrap();
        assert_eq!(after.columns[0].mask.rows(), &[1, 3]);
    }

    fn nums(ws: &Worksheet, col: usize) -> Vec<u64> {
        match &ws.columns[col].data {
            ColumnData::Numeric(v) => v.iter().map(|x| x.to_bits()).collect(),
            _ => panic!("not numeric"),
        }
    }

    #[test]
    fn numbers_are_read_without_locale() {
        assert_eq!(read("1.5"), Value::Number(1.5));
        assert_eq!(read(" 1e-3 "), Value::Number(1e-3));
        assert_eq!(read("-2"), Value::Number(-2.0));
        assert_eq!(read("\u{2212}2.5"), Value::Number(-2.5));
        assert_eq!(read("--"), Value::Missing);
        assert_eq!(read(""), Value::Missing);
        assert_eq!(read("  "), Value::Missing);
        assert_eq!(read("1,5"), Value::Text("1,5".into()));
        assert_eq!(read("NaN"), Value::Text("NaN".into()));
        assert_eq!(read("inf"), Value::Text("inf".into()));
        assert!(locale_number("1,5"));
        assert!(locale_number("1,000.5"));
        assert!(!locale_number("a,b"));
        assert!(!locale_number("1.5"));
    }

    #[test]
    fn a_numeric_column_takes_text_only_when_confirmed() {
        match decide(Kind::Numeric, "B", "1,5") {
            Verdict::Refuse(reason) => {
                assert!(reason.contains("decimals take a point"), "{reason}")
            }
            v => panic!("{v:?}"),
        }
        match decide(Kind::Numeric, "B", "abc") {
            Verdict::Confirm { reason, retype, .. } => {
                assert!(reason.contains("Return again"), "{reason}");
                assert!(retype);
            }
            v => panic!("{v:?}"),
        }
        assert!(matches!(
            decide(Kind::Numeric, "B", "abc"),
            Verdict::Confirm { retype: true, .. }
        ));
        assert_eq!(
            decide(Kind::Numeric, "B", "2.5"),
            Verdict::Store(Value::Number(2.5))
        );
        assert_eq!(
            decide(Kind::Numeric, "B", "--"),
            Verdict::Store(Value::Missing)
        );
        // Text & Numeric takes text, but refuses a number in another locale.
        assert_eq!(
            decide(Kind::Mixed, "B", "peak"),
            Verdict::Store(Value::Text("peak".into()))
        );
        assert!(matches!(
            decide(Kind::Mixed, "B", "1,5"),
            Verdict::Refuse(_)
        ));
        // A Text column keeps what was typed.
        assert_eq!(
            decide(Kind::Text, "C", "1.50"),
            Verdict::Store(Value::Text("1.50".into()))
        );
    }

    #[test]
    fn editing_starts_from_every_digit() {
        let ws = sheet();
        assert_eq!(edit_text(&ws, 1, 0), "0.30000000000000004");
        assert_eq!(edit_text(&ws, 1, 1), "0.3333333333333333");
        assert_eq!(edit_text(&ws, 0, 2), "--");
        assert_eq!(edit_text(&ws, 2, 1), "b");
        assert_eq!(edit_text(&ws, 1, 9), "");
        // What editing shows reads back as the same bits.
        assert_eq!(read(&edit_text(&ws, 1, 0)), Value::Number(0.1 + 0.2));
    }

    #[test]
    fn a_value_typed_again_is_no_change() {
        let ws = sheet();
        assert!(holds(&ws, 1, 0, &read("0.30000000000000004")));
        assert!(!holds(&ws, 1, 0, &read("0.3")));
        assert!(holds(&ws, 0, 2, &Value::Missing));
        assert!(holds(&ws, 0, 9, &Value::Missing));
        assert!(!holds(&ws, 0, 9, &Value::Number(0.0)));
        assert!(holds(&ws, 2, 0, &Value::Text("a".into())));
        assert!(holds(&ws, 2, 5, &Value::Text(String::new())));
    }

    #[test]
    fn a_cell_write_changes_only_that_cell_and_undoes_exactly() {
        let mut ws = sheet();
        let before = ws.clone();
        let ops = set_cells(&ws, 0, 1, &[Value::Number(2.5)], false).unwrap();
        apply(&mut ws, &ops, true).unwrap();
        assert_eq!(
            nums(&ws, 0),
            [1.0, 2.5, MISSING, 4.0].map(f64::to_bits).to_vec()
        );
        assert_eq!(ws.columns[1], before.columns[1]);
        apply(&mut ws, &ops, false).unwrap();
        assert_eq!(ws, before);
        // A missing value written is the exact double.
        let ops = set_cells(&ws, 0, 0, &[Value::Missing], false).unwrap();
        apply(&mut ws, &ops, true).unwrap();
        assert_eq!(nums(&ws, 0)[0], MISSING.to_bits());
    }

    #[test]
    fn writing_past_the_end_grows_the_column_with_missing_values() {
        let mut ws = sheet();
        let before = ws.clone();
        let ops = set_cells(&ws, 1, 4, &[Value::Number(7.0)], false).unwrap();
        apply(&mut ws, &ops, true).unwrap();
        assert_eq!(
            nums(&ws, 1),
            [0.1 + 0.2, 1.0 / 3.0, MISSING, MISSING, 7.0]
                .map(f64::to_bits)
                .to_vec()
        );
        assert_eq!(rows(&ws), 5);
        apply(&mut ws, &ops, false).unwrap();
        assert_eq!(ws, before);
    }

    #[test]
    fn text_makes_a_numeric_column_mixed_only_with_consent() {
        let mut ws = sheet();
        let before = ws.clone();
        let t = [Value::Text("peak".into())];
        assert!(set_cells(&ws, 0, 1, &t, false).is_err());
        let ops = set_cells(&ws, 0, 1, &t, true).unwrap();
        apply(&mut ws, &ops, true).unwrap();
        let ColumnData::Mixed(cells) = &ws.columns[0].data else {
            panic!("not mixed");
        };
        assert_eq!(cells[1], Cell::Text("peak".into()));
        // The other cells keep their bits, the missing value too.
        assert_eq!(cells[0], Cell::Number(1.0));
        assert!(matches!(cells[2], Cell::Number(x) if x.to_bits() == MISSING.to_bits()));
        apply(&mut ws, &ops, false).unwrap();
        assert_eq!(ws, before);
    }

    #[test]
    fn rows_insert_and_delete_in_every_column_that_reaches_them() {
        let mut ws = sheet();
        let before = ws.clone();
        let ops = insert_rows(&ws, 1, 2);
        apply(&mut ws, &ops, true).unwrap();
        assert_eq!(
            nums(&ws, 0),
            [1.0, MISSING, MISSING, 2.0, MISSING, 4.0]
                .map(f64::to_bits)
                .to_vec()
        );
        assert_eq!(len(&ws.columns[2].data), 4);
        apply(&mut ws, &ops, false).unwrap();
        assert_eq!(ws, before);
        // Rows 2 and 3 (indices 1..3) deleted: B and C lose only what they had there.
        let ops = delete_rows(&ws, 1..3);
        apply(&mut ws, &ops, true).unwrap();
        assert_eq!(nums(&ws, 0), [1.0, 4.0].map(f64::to_bits).to_vec());
        assert_eq!(nums(&ws, 1), [(0.1 + 0.2f64).to_bits()].to_vec());
        apply(&mut ws, &ops, false).unwrap();
        assert_eq!(ws, before);
    }

    #[test]
    fn columns_insert_with_free_names_and_delete_with_their_data() {
        let mut ws = sheet();
        let before = ws.clone();
        let mut taken: BTreeSet<String> = ws.columns.iter().map(|c| c.name.clone()).collect();
        // A plot still points at D: the new column must not take its name.
        taken.insert("D".into());
        let ops = insert_columns(1, 2, &taken);
        apply(&mut ws, &ops, true).unwrap();
        let names: Vec<&str> = ws.columns.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["A", "E", "F", "B", "C"]);
        apply(&mut ws, &ops, false).unwrap();
        assert_eq!(ws, before);
        let ops = delete_columns(&ws, 0..2);
        apply(&mut ws, &ops, true).unwrap();
        assert_eq!(ws.columns.len(), 1);
        assert_eq!(ws.columns[0].name, "C");
        apply(&mut ws, &ops, false).unwrap();
        assert_eq!(ws, before);
        assert_eq!(letters(25), "Z");
        assert_eq!(letters(26), "AA");
        assert_eq!(letters(27), "AB");
        assert_eq!(letters(26 * 27), "AAA");
    }

    #[test]
    fn meta_and_clear_are_reversible() {
        let mut ws = sheet();
        let before = ws.clone();
        let m = Meta {
            long_name: "Time".into(),
            units: "ns".into(),
            comments: "run 3".into(),
            designation: Designation::X,
            width: 67,
        };
        let mut ops = set_meta(&ws, 0, m.clone());
        ops.extend(clear(&ws, 1..9, 0..3));
        apply(&mut ws, &ops, true).unwrap();
        assert_eq!(meta(&ws.columns[0]), m);
        assert_eq!(
            nums(&ws, 0),
            [1.0, MISSING, MISSING, MISSING].map(f64::to_bits).to_vec()
        );
        assert_eq!(
            ws.columns[2].data,
            ColumnData::Text(vec!["a".into(), String::new()])
        );
        apply(&mut ws, &ops, false).unwrap();
        assert_eq!(ws, before);
        assert!(set_meta(&ws, 0, meta(&ws.columns[0])).is_empty());
    }

    #[test]
    fn tsv_parses_lines_and_ragged_rows() {
        assert_eq!(
            Tsv::parse("1\t2\r\n3\n").rows(),
            vec![
                vec!["1".to_string(), "2".into()],
                vec!["3".into(), String::new()]
            ]
        );
        assert_eq!(Tsv::parse("").height(), 0);
        assert_eq!(
            Tsv::parse("\t\n").rows(),
            vec![vec![String::new(), String::new()]]
        );
    }

    #[test]
    fn a_copy_pasted_back_is_bit_for_bit_the_same() {
        let ws = sheet();
        let mut taken: BTreeSet<String> = ws.columns.iter().map(|c| c.name.clone()).collect();
        taken.insert("Z".into());
        // What Copy puts on the pasteboard for columns A and B.
        let text = "1\t0.30000000000000004\n2\t0.3333333333333333\n\t\n4\t\n";
        let mut pasted = ws.clone();
        let ops = paste(&ws, 0, 0, &Tsv::parse(text), &taken, true, true).unwrap();
        apply(&mut pasted, &ops, true).unwrap();
        assert_eq!(nums(&pasted, 0), nums(&ws, 0));
        // B grows by two missing values (the pasted empty cells), its numbers unchanged.
        assert_eq!(nums(&pasted, 1)[..2], nums(&ws, 1)[..]);
        assert_eq!(nums(&pasted, 1)[2], MISSING.to_bits());
    }

    #[test]
    fn a_number_no_double_holds_is_refused_not_stored_as_text() {
        for kind in [Kind::Numeric, Kind::Mixed] {
            match decide(kind, "B", "1e309") {
                Verdict::Refuse(r) => assert!(r.contains("largest number"), "{r}"),
                v => panic!("{v:?}"),
            }
            match decide(kind, "B", "-1e-400") {
                Verdict::Refuse(r) => assert!(r.contains("stored as 0"), "{r}"),
                v => panic!("{v:?}"),
            }
        }
        // A Text column holds whatever is typed; words are not numbers written out.
        assert_eq!(
            decide(Kind::Text, "B", "1e309"),
            Verdict::Store(Value::Text("1e309".into()))
        );
        assert_eq!(out_of_range("inf"), None);
        assert_eq!(out_of_range("0e-999"), None);
        let ws = sheet();
        let taken: BTreeSet<String> = ws.columns.iter().map(|c| c.name.clone()).collect();
        let e = paste(&ws, 0, 3, &Tsv::parse("1\n1e309\n"), &taken, true, true).unwrap_err();
        assert!(e.contains("D[2]") && e.contains("largest"), "{e}");
    }

    #[test]
    fn cell_names_keep_the_row_apart_from_a_name_ending_in_a_digit() {
        let mut ws = sheet();
        ws.columns[1].name = "E.Y2".into();
        assert_eq!(cell_name(&ws, 0, 1), "E.Y2[1]");
        assert_eq!(cell_name(&ws, 20, 0), "A[21]");
    }

    #[test]
    fn what_the_writer_refuses_is_refused_at_paste() {
        let ws = sheet();
        let taken: BTreeSet<String> = ws.columns.iter().map(|c| c.name.clone()).collect();
        // Past the rows the reader reads: refused before a cell is read.
        let max = exodus_opj::blob::MAX_ROWS as usize;
        let e = paste(&ws, max, 0, &Tsv::parse("1\n"), &taken, true, true).unwrap_err();
        assert!(e.contains(&max.to_string()), "{e}");
        assert!(paste(&ws, max - 1, 0, &Tsv::parse("1\n"), &taken, true, true).is_ok());
        // Text an .opj cannot hold; an .opju holds it.
        let e = paste(&ws, 0, 2, &Tsv::parse("\u{9577}\n"), &taken, false, true).unwrap_err();
        assert!(e.contains("code page"), "{e}");
        assert!(paste(&ws, 0, 2, &Tsv::parse("\u{9577}\n"), &taken, true, true).is_ok());
        // What a set of operations leaves as the sheet's height.
        let ops = paste(&ws, 9, 0, &Tsv::parse("1\n2\n"), &taken, true, true).unwrap();
        assert_eq!(rows_after(&ws, &ops), 11);
        assert_eq!(rows_refusal(max), None);
        assert!(rows_refusal(max + 1).is_some());
    }

    #[test]
    fn a_large_paste_read_on_threads_matches_one_read_in_order() {
        let ws = sheet();
        let taken: BTreeSet<String> = ws.columns.iter().map(|c| c.name.clone()).collect();
        let n = 120_000;
        let mut text = String::new();
        for i in 0..n {
            text.push_str(&format!(
                "{}\t{}\n",
                i as f64 * 0.5,
                if i == 99_999 { "x" } else { "" }
            ));
        }
        let ops = paste(&ws, 0, 3, &Tsv::parse(&text), &taken, true, true).unwrap();
        let mut out = ws.clone();
        apply(&mut out, &ops, true).unwrap();
        let ColumnData::Numeric(d) = &out.columns[3].data else {
            panic!("D is numeric");
        };
        assert_eq!(d.len(), n);
        assert!(d.iter().enumerate().all(|(i, &x)| x == i as f64 * 0.5));
        // E has one text far down: Text & Numeric, the empty cells empty.
        let ColumnData::Mixed(e) = &out.columns[4].data else {
            panic!("E is Text & Numeric");
        };
        assert_eq!(e[99_999], Cell::Text("x".into()));
        assert_eq!(e[0], Cell::Empty);
        // The first bad cell by row is named, whichever thread read it.
        text.replace_range(0..1, "1,5");
        let mut bad = text.clone();
        bad.push_str("2,5\t\n");
        let e = paste(&ws, 0, 3, &Tsv::parse(&bad), &taken, true, true).unwrap_err();
        assert!(e.contains("D[1]"), "{e}");
    }

    #[test]
    fn paste_past_the_last_column_follows_the_files_new_column_kind() {
        let ws = sheet();
        let taken: BTreeSet<String> = ws.columns.iter().map(|c| c.name.clone()).collect();
        let at = ws.columns.len();
        for numeric in [true, false] {
            let mut out = ws.clone();
            let ops = paste(&ws, 0, at, &Tsv::parse("5\n6\n"), &taken, true, numeric).unwrap();
            apply(&mut out, &ops, true).unwrap();
            assert_eq!(
                matches!(out.columns[at].data, ColumnData::Numeric(_)),
                numeric
            );
        }
    }

    #[test]
    fn paste_grows_the_sheet_and_refuses_what_would_corrupt_it() {
        let ws = sheet();
        let taken: BTreeSet<String> = ws.columns.iter().map(|c| c.name.clone()).collect();
        // Two columns starting at C: C is text and keeps "5" as text, D is added as numeric.
        let mut out = ws.clone();
        let ops = paste(&ws, 3, 2, &Tsv::parse("5\t6\n7\t8\n"), &taken, true, true).unwrap();
        apply(&mut out, &ops, true).unwrap();
        assert_eq!(out.columns.len(), 4);
        assert_eq!(out.columns[3].name, "D");
        assert_eq!(
            out.columns[2].data,
            ColumnData::Text(vec![
                "a".into(),
                "b".into(),
                String::new(),
                "5".into(),
                "7".into()
            ])
        );
        assert_eq!(
            nums(&out, 3),
            [MISSING, MISSING, MISSING, 6.0, 8.0]
                .map(f64::to_bits)
                .to_vec()
        );
        let mut back = out.clone();
        apply(&mut back, &ops, false).unwrap();
        assert_eq!(back, ws);
        // A German decimal is refused, naming the cell.
        let e = paste(&ws, 0, 0, &Tsv::parse("1\n1,5\n"), &taken, true, true).unwrap_err();
        assert!(e.contains("A[2]") && e.contains("1,5"), "{e}");
        // Text into a numeric column is refused; nothing is half done.
        let e = paste(&ws, 0, 1, &Tsv::parse("2\nx\n"), &taken, true, true).unwrap_err();
        assert!(e.contains("B[2]") && e.contains("holds numbers"), "{e}");
        // A new column with text becomes Text & Numeric.
        let ops = paste(&ws, 0, 3, &Tsv::parse("1\nx\n"), &taken, true, true).unwrap();
        let mut out = ws.clone();
        apply(&mut out, &ops, true).unwrap();
        assert!(matches!(out.columns[3].data, ColumnData::Mixed(_)));
    }
}
