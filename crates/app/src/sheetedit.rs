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
use ordinate_model::{Cell, Column, ColumnData, Designation, MISSING, Worksheet, is_missing};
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
fn slice(d: &ColumnData, r: Range<usize>) -> ColumnData {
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
}

pub fn meta(c: &Column) -> Meta {
    Meta {
        long_name: c.long_name.clone(),
        units: c.units.clone(),
        comments: c.comments.clone(),
        designation: c.designation,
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
    InsertColumn {
        at: usize,
        column: Column,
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
    pub book: String,
    pub sheet_name: String,
    pub ops: Vec<Op>,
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
        } => {
            let (rm, ins) = if forward { (old, new) } else { (new, old) };
            let c = ws.columns.get_mut(*col).ok_or_else(gone)?;
            if !splice(&mut c.data, *start, len(rm), ins) {
                return Err(gone());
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
    let mut data = c.data.clone();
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
        data = new;
        k = Kind::Mixed;
    }
    let n = len(&data);
    let encoded = encode(k, values).ok_or_else(|| format!("{} holds numbers", c.name))?;
    let (at, new) = if start > n {
        let mut pad = blanks(k, start - n);
        splice(&mut pad, start - n, 0, &encoded);
        (n, pad)
    } else {
        (start, encoded)
    };
    let end = (start + values.len()).min(n);
    ops.push(Op::Splice {
        col,
        start: at,
        old: slice(&data, at.min(n)..end.max(at.min(n))),
        new,
    });
    Ok(ops)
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
        });
    }
    ops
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
        });
    }
    ops
}

/// Origin's column names in order: A..Z, AA, AB, ...
fn letters(mut i: usize) -> String {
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

/// A new, empty numeric Y column.
pub fn new_column(name: String) -> Column {
    Column {
        name,
        designation: Designation::Y,
        data: ColumnData::Numeric(Vec::new()),
        ..Column::default()
    }
}

/// Inserts `n` new columns before column `at`, named from `taken` on.
pub fn insert_columns(at: usize, n: usize, taken: &BTreeSet<String>) -> Vec<Op> {
    let mut taken = taken.clone();
    (0..n)
        .map(|k| {
            let name = next_name(&taken);
            taken.insert(name.clone());
            Op::InsertColumn {
                at: at + k,
                column: new_column(name),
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

/// Tab-separated text as rows of cells: lines end at `\n` (a `\r` before it is dropped), the
/// last line break is not a row, short rows are filled with empty cells.
pub fn parse_tsv(text: &str) -> Vec<Vec<String>> {
    let body = text.strip_suffix('\n').unwrap_or(text);
    let body = body.strip_suffix('\r').unwrap_or(body);
    if body.is_empty() {
        return Vec::new();
    }
    let mut rows: Vec<Vec<String>> = body
        .split('\n')
        .map(|l| {
            l.strip_suffix('\r')
                .unwrap_or(l)
                .split('\t')
                .map(str::to_string)
                .collect()
        })
        .collect();
    let w = rows.iter().map(Vec::len).max().unwrap_or(0);
    for r in &mut rows {
        r.resize(w, String::new());
    }
    rows
}

/// Spreadsheet-style name of a cell: column name and row number (`B7`).
pub fn cell_name(ws: &Worksheet, row: usize, col: usize) -> String {
    let c = ws
        .columns
        .get(col)
        .map_or_else(|| letters(col), |c| c.name.clone());
    format!("{c}{}", row + 1)
}

/// The operations that paste `block` with its top-left cell at `top`, `left`. Columns past the
/// last one are added (numeric when every pasted cell of theirs is a number or empty, else Text
/// & Numeric), rows past the end grow the columns. Refused, with nothing changed, when a cell
/// reads as a number in another locale (`1,5`) or text would land in a numeric column.
pub fn paste(
    ws: &Worksheet,
    top: usize,
    left: usize,
    block: &[Vec<String>],
    taken: &BTreeSet<String>,
) -> Result<Vec<Op>, String> {
    let width = block.first().map_or(0, Vec::len);
    if block.is_empty() || width == 0 {
        return Err("The pasteboard holds no cells".into());
    }
    let mut ops = Vec::new();
    let mut taken = taken.clone();
    let mut sheet = ws.clone();
    for j in 0..width {
        let col = left + j;
        let cells: Vec<&str> = block.iter().map(|r| r[j].as_str()).collect();
        if let Some((i, s)) = cells.iter().enumerate().find(|(_, s)| locale_number(s)) {
            return Err(format!(
                "Nothing pasted: {} \"{}\" is not a number here (decimals take a point, no thousands separators)",
                cell_name(&sheet, top + i, col),
                s.trim()
            ));
        }
        let k = match sheet.columns.get(col) {
            Some(c) => kind(&c.data),
            None => Kind::Numeric,
        };
        let values: Vec<Value> = cells
            .iter()
            .map(|s| match k {
                Kind::Text => Value::Text((*s).to_string()),
                _ => read(s),
            })
            .collect();
        if col >= sheet.columns.len() {
            // Columns past the last one: added, of the kind their cells need.
            while sheet.columns.len() <= col {
                let name = next_name(&taken);
                taken.insert(name.clone());
                let mut c = new_column(name);
                if sheet.columns.len() == col && values.iter().any(|v| matches!(v, Value::Text(_)))
                {
                    c.data = ColumnData::Mixed(Vec::new());
                }
                let op = Op::InsertColumn {
                    at: sheet.columns.len(),
                    column: c,
                };
                apply_op(&mut sheet, &op, true)?;
                ops.push(op);
            }
        } else if k == Kind::Numeric
            && let Some((i, Value::Text(s))) = values
                .iter()
                .enumerate()
                .find(|(_, v)| matches!(v, Value::Text(_)))
        {
            return Err(format!(
                "Nothing pasted: {} \"{}\" is not a number, and {} holds numbers. Type text into a cell to store it there.",
                cell_name(&sheet, top + i, col),
                s.trim(),
                sheet.columns[col].name
            ));
        }
        let col_ops = set_cells(&sheet, col, top, &values, false)?;
        apply(&mut sheet, &col_ops, true)?;
        ops.extend(col_ops);
    }
    Ok(ops)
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
            parse_tsv("1\t2\r\n3\n"),
            vec![
                vec!["1".to_string(), "2".into()],
                vec!["3".into(), String::new()]
            ]
        );
        assert!(parse_tsv("").is_empty());
        assert_eq!(parse_tsv("\t\n"), vec![vec![String::new(), String::new()]]);
    }

    #[test]
    fn a_copy_pasted_back_is_bit_for_bit_the_same() {
        let ws = sheet();
        let mut taken: BTreeSet<String> = ws.columns.iter().map(|c| c.name.clone()).collect();
        taken.insert("Z".into());
        // What Copy puts on the pasteboard for columns A and B.
        let text = "1\t0.30000000000000004\n2\t0.3333333333333333\n\t\n4\t\n";
        let mut pasted = ws.clone();
        let ops = paste(&ws, 0, 0, &parse_tsv(text), &taken).unwrap();
        apply(&mut pasted, &ops, true).unwrap();
        assert_eq!(nums(&pasted, 0), nums(&ws, 0));
        // B grows by two missing values (the pasted empty cells), its numbers unchanged.
        assert_eq!(nums(&pasted, 1)[..2], nums(&ws, 1)[..]);
        assert_eq!(nums(&pasted, 1)[2], MISSING.to_bits());
    }

    #[test]
    fn paste_grows_the_sheet_and_refuses_what_would_corrupt_it() {
        let ws = sheet();
        let taken: BTreeSet<String> = ws.columns.iter().map(|c| c.name.clone()).collect();
        // Two columns starting at C: C is text and keeps "5" as text, D is added as numeric.
        let mut out = ws.clone();
        let ops = paste(&ws, 3, 2, &parse_tsv("5\t6\n7\t8\n"), &taken).unwrap();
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
        let e = paste(&ws, 0, 0, &parse_tsv("1\n1,5\n"), &taken).unwrap_err();
        assert!(e.contains("A2") && e.contains("1,5"), "{e}");
        // Text into a numeric column is refused; nothing is half done.
        let e = paste(&ws, 0, 1, &parse_tsv("2\nx\n"), &taken).unwrap_err();
        assert!(e.contains("B2") && e.contains("holds numbers"), "{e}");
        // A new column with text becomes Text & Numeric.
        let ops = paste(&ws, 0, 3, &parse_tsv("1\nx\n"), &taken).unwrap();
        let mut out = ws.clone();
        apply(&mut out, &ops, true).unwrap();
        assert!(matches!(out.columns[3].data, ColumnData::Mixed(_)));
    }
}
