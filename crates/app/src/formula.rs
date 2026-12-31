//! Formulas on the worksheet: "Set Column Values". Pure: no drawing, no window.
//!
//! The expression engine (`exodus_expr`) compiles the text and evaluates it row by row; this
//! file joins it to the sheet: the sheet as the engine's [`Columns`], the row range, the values
//! as [`Value`]s for [`sheetedit::set_cells`] (so a formula writes with the same rules as a
//! paste, as one undoable command), and the engine's errors as a message plus the characters
//! to underline.
//!
//! What a formula reads: `col(A)` is column A (by short name, by long name in quotes
//! `col("Time")`, or by position `col(2)`) in the same row, `col(A)[k]` row `k`, `i` the
//! 1-based row. A result that is missing, NaN or infinite is stored as missing, as the cell
//! shows `--`. A text cell of a Text & Numeric column reads as missing; a Text column cannot be
//! read at all.

use crate::sheetedit::{self, Op, Value};
use exodus_expr::{ColumnFormula, ColumnRef, Columns, Error};
use exodus_model::{Cell, ColumnData, MISSING, Worksheet, is_missing};
use std::ops::Range;

/// Most rows a formula writes at once: the one limit of the reader and writer
/// ([`exodus_opj::blob::MAX_ROWS`]), so a typo of an extra zero is caught here with the same
/// number the editor names.
pub const MAX_ROWS: usize = exodus_opj::blob::MAX_ROWS as usize;

/// What is wrong with a formula's text and which part of it to underline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diag {
    /// Byte range in the source the engine refers to (empty: the whole text).
    pub span: Range<usize>,
    /// A plain sentence.
    pub message: String,
}

impl Diag {
    pub fn whole(src: &str, message: impl Into<String>) -> Diag {
        Diag {
            span: 0..src.len(),
            message: message.into(),
        }
    }

    /// The engine's error as a sentence (its reason, then its hint) and the span.
    pub fn from_error(src: &str, e: &Error) -> Diag {
        let start = e.span.start.min(src.len());
        let end = e.span.end.clamp(start, src.len());
        let mut message = sentence(&e.reason);
        if let Some(h) = &e.hint {
            message.push(' ');
            message.push_str(&sentence(h));
        }
        Diag {
            span: start..end,
            message,
        }
    }

    /// The span as character positions of `src`, widened to one character where the engine
    /// pointed at nothing (the end of the text, for "expected an operand"), so something is
    /// always underlined. `None` for an empty text.
    pub fn chars(&self, src: &str) -> Option<Range<usize>> {
        let n = src.chars().count();
        if n == 0 {
            return None;
        }
        let at = |b: usize| {
            let b = b.min(src.len());
            src.char_indices().take_while(|(i, _)| *i < b).count()
        };
        let (a, z) = (at(self.span.start), at(self.span.end));
        Some(if z > a {
            a..z
        } else if a < n {
            a..a + 1
        } else {
            n - 1..n
        })
    }
}

/// `text` with a capital and a full stop.
fn sentence(text: &str) -> String {
    let mut c = text.trim().chars();
    let Some(first) = c.next() else {
        return String::new();
    };
    let mut s: String = first.to_uppercase().collect();
    s.push_str(c.as_str());
    if !s.ends_with(['.', '!', '?']) {
        s.push('.');
    }
    s
}

/// The sheet as the engine's [`Columns`], for a formula of column `this`. Column indices are
/// the sheet's.
pub struct SheetColumns<'a> {
    pub ws: &'a Worksheet,
    pub this: usize,
}

impl Columns for SheetColumns<'_> {
    fn find(&self, col: &ColumnRef) -> Option<usize> {
        let columns = &self.ws.columns;
        let i = match col {
            ColumnRef::Index(k) => k.checked_sub(1)?,
            ColumnRef::This => self.this,
            // A short name first (Origin reads them in any case), then a long name:
            // `col(Time)` and `col("Time")` both work.
            ColumnRef::Name(n) => columns
                .iter()
                .position(|c| c.name == *n)
                .or_else(|| columns.iter().position(|c| c.name.eq_ignore_ascii_case(n)))
                .or_else(|| columns.iter().position(|c| c.long_name == *n))?,
        };
        match &columns.get(i)?.data {
            ColumnData::Text(_) => None,
            _ => Some(i),
        }
    }

    fn value(&self, col: usize, row: usize) -> Option<f64> {
        match &self.ws.columns.get(col)?.data {
            ColumnData::Numeric(v) => v.get(row).copied(),
            ColumnData::Mixed(v) => match v.get(row)? {
                Cell::Number(x) => Some(*x),
                Cell::Text(_) | Cell::Empty => Some(MISSING),
            },
            ColumnData::Text(_) => None,
        }
    }

    fn rows(&self, col: usize) -> usize {
        self.ws.columns.get(col).map_or(0, |c| match &c.data {
            ColumnData::Numeric(v) => v.len(),
            ColumnData::Mixed(v) => v.len(),
            ColumnData::Text(v) => v.len(),
        })
    }
}

/// Compiles `src`, a formula of column `col`, against the columns the sheet has now.
pub fn compile(ws: &Worksheet, col: usize, src: &str) -> Result<ColumnFormula, Diag> {
    if src.trim().is_empty() {
        return Err(Diag::whole(src, "Type a formula, for example col(A)*2."));
    }
    ColumnFormula::new(src, &SheetColumns { ws, this: col }).map_err(|e| {
        let mut d = Diag::from_error(src, &e);
        // The engine says "no column B" for a Text column too; the sheet knows better.
        if let Some(name) = e.reason.strip_prefix("no column ")
            && let Some(c) = ws.columns.iter().find(|c| {
                matches!(c.data, ColumnData::Text(_)) && (c.name == name || c.long_name == name)
            })
        {
            d.message = format!("Column {} holds text, not numbers.", c.name);
        }
        d
    })
}

/// The rows to write, 1-based and inclusive, from the two fields of the panel. An empty first
/// field is row 1, an empty last field is the sheet's last row (`total`).
pub fn parse_rows(from: &str, to: &str, total: usize) -> Result<(usize, usize), String> {
    let read = |s: &str, what: &str, default: usize| -> Result<usize, String> {
        let t = s.trim();
        if t.is_empty() {
            return Ok(default);
        }
        t.parse::<usize>()
            .ok()
            .filter(|&n| n >= 1)
            .ok_or_else(|| format!("{what} row is a whole number from 1 (or empty), not \"{t}\""))
    };
    let first = read(from, "The first", 1)?;
    let last = read(to, "The last", total.max(first))?;
    if last < first {
        return Err(format!(
            "The last row ({last}) is above the first ({first})"
        ));
    }
    if last > MAX_ROWS {
        return Err(format!("At most {MAX_ROWS} rows at once"));
    }
    Ok((first, last))
}

/// What applying a formula to a column does: the values it computed and the command's label.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// 0-based first row.
    pub start: usize,
    pub values: Vec<Value>,
    pub label: String,
}

fn value_of(v: f64) -> Value {
    if is_missing(v) {
        Value::Missing
    } else {
        Value::Number(v)
    }
}

/// Evaluates `src` for rows `first..=last` (1-based) of column `col`.
pub fn plan(
    ws: &Worksheet,
    col: usize,
    src: &str,
    first: usize,
    last: usize,
) -> Result<Plan, String> {
    let c = ws
        .columns
        .get(col)
        .ok_or_else(|| format!("There is no column {}", col + 1))?;
    if matches!(c.data, ColumnData::Text(_)) {
        return Err(format!(
            "{} holds text: a formula needs a numeric column",
            c.name
        ));
    }
    let f = compile(ws, col, src).map_err(|d| d.message)?;
    let values = f
        .eval_rows(&SheetColumns { ws, this: col }, first, last)
        .map_err(|e| Diag::from_error(src, &e).message)?
        .into_iter()
        .map(value_of)
        .collect();
    let total = sheetedit::rows(ws);
    let which = if first == 1 && last == total.max(1) {
        String::new()
    } else if first == last {
        format!(" (row {first})")
    } else {
        format!(" (rows {first} to {last})")
    };
    Ok(Plan {
        start: first - 1,
        values,
        label: format!("Set values of {}{which}", c.name),
    })
}

/// The undoable operations of a plan: the same as a paste of those values. Empty when the
/// column already holds every one of them, bit for bit.
pub fn ops(ws: &Worksheet, col: usize, p: &Plan) -> Result<Vec<Op>, String> {
    let same = p
        .values
        .iter()
        .enumerate()
        .all(|(k, v)| sheetedit::holds(ws, col, p.start + k, v));
    if same {
        return Ok(Vec::new());
    }
    sheetedit::set_cells(ws, col, p.start, &p.values, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_model::{Column, Designation};

    fn col(name: &str, long: &str, data: ColumnData) -> Column {
        Column {
            name: name.into(),
            long_name: long.into(),
            units: String::new(),
            comments: String::new(),
            designation: Designation::Y,
            data,
            mask: Default::default(),
            formula: None,
            width: 0,
            hidden: false,
            sampling: None,
        }
    }

    fn sheet() -> Worksheet {
        Worksheet {
            name: "Sheet1".into(),
            columns: vec![
                col(
                    "A",
                    "Time",
                    ColumnData::Numeric(vec![1.0, 2.0, MISSING, 4.0]),
                ),
                col("B", "", ColumnData::Numeric(vec![0.0; 4])),
                col("C", "Label", ColumnData::Text(vec!["a".into(); 4])),
                col(
                    "D",
                    "",
                    ColumnData::Mixed(vec![
                        Cell::Number(10.0),
                        Cell::Text("x".into()),
                        Cell::Empty,
                        Cell::Number(40.0),
                    ]),
                ),
            ],
        }
    }

    fn run(ws: &Worksheet, src: &str, first: usize, last: usize) -> Vec<Value> {
        plan(ws, 1, src, first, last).unwrap().values
    }

    #[test]
    fn a_formula_reads_columns_by_short_name_long_name_and_position() {
        let ws = sheet();
        let n = |x: f64| Value::Number(x);
        assert_eq!(
            run(&ws, "col(A)*2", 1, 4),
            vec![n(2.0), n(4.0), Value::Missing, n(8.0)]
        );
        assert_eq!(run(&ws, "col(\"Time\")+1", 1, 2), vec![n(2.0), n(3.0)]);
        assert_eq!(run(&ws, "col(1)+i", 1, 2), vec![n(2.0), n(4.0)]);
        // `col(A)[k]` reads another row; past the end it is missing.
        assert_eq!(run(&ws, "col(A)[2]", 1, 2), vec![n(2.0), n(2.0)]);
        assert_eq!(run(&ws, "col(A)[9]", 1, 1), vec![Value::Missing]);
    }

    #[test]
    fn missing_and_text_cells_give_missing_never_a_number() {
        let ws = sheet();
        // A is missing in row 3; D holds text in row 2 and an empty cell in row 3.
        assert_eq!(run(&ws, "col(A)+1", 3, 3), vec![Value::Missing]);
        assert_eq!(
            run(&ws, "col(D)", 1, 4),
            vec![
                Value::Number(10.0),
                Value::Missing,
                Value::Missing,
                Value::Number(40.0)
            ]
        );
        // NaN and infinity are stored as missing too.
        assert_eq!(run(&ws, "sqrt(-1)", 1, 1), vec![Value::Missing]);
        assert_eq!(run(&ws, "1/0", 1, 1), vec![Value::Missing]);
    }

    #[test]
    fn a_text_column_cannot_be_read_or_written() {
        let ws = sheet();
        let d = compile(&ws, 1, "col(C)").unwrap_err();
        assert_eq!(d.message, "Column C holds text, not numbers.");
        let e = plan(&ws, 2, "1", 1, 2).unwrap_err();
        assert!(e.contains("holds text"), "{e}");
        let d = compile(&ws, 1, "col(Z)").unwrap_err();
        assert_eq!(d.message, "No column Z.");
    }

    #[test]
    fn an_error_names_its_span_in_characters() {
        let ws = sheet();
        let src = "col(A) + sinn(2)";
        let d = compile(&ws, 1, src).unwrap_err();
        assert_eq!(src.get(d.span.clone()), Some("sinn"));
        assert_eq!(d.chars(src), Some(9..13));
        assert!(
            d.message.starts_with("Unknown function sinn"),
            "{}",
            d.message
        );
        assert!(d.message.contains("sin"), "{}", d.message);
        assert!(d.message.ends_with(['.', '?']));
        // A span past the text (an operand missing at the end) still underlines something.
        let end = Diag {
            span: 6..6,
            message: String::new(),
        };
        assert_eq!(end.chars("col(A)"), Some(5..6));
        // Characters, not bytes: the greek letter counts once.
        let g = Diag {
            span: 3..4,
            message: String::new(),
        };
        assert_eq!(g.chars("\u{3b1}+x+"), Some(2..3));
        assert_eq!(Diag::whole("", "x").chars(""), None);
    }

    #[test]
    fn an_empty_formula_asks_for_one() {
        let ws = sheet();
        assert!(
            compile(&ws, 1, "  ")
                .unwrap_err()
                .message
                .contains("Type a formula")
        );
    }

    #[test]
    fn the_row_range_defaults_to_every_row() {
        assert_eq!(parse_rows("", "", 20), Ok((1, 20)));
        assert_eq!(parse_rows("5", "", 20), Ok((5, 20)));
        assert_eq!(parse_rows(" 3 ", "7", 20), Ok((3, 7)));
        // An empty sheet still takes one row.
        assert_eq!(parse_rows("", "", 0), Ok((1, 1)));
        assert!(parse_rows("0", "", 20).is_err());
        assert!(parse_rows("1.5", "", 20).is_err());
        assert!(parse_rows("x", "", 20).is_err());
        assert!(parse_rows("9", "3", 20).unwrap_err().contains("above"));
        assert!(parse_rows("1", "99999999999", 20).is_err());
        // Past the end is allowed: the column grows.
        assert_eq!(parse_rows("1", "30", 20), Ok((1, 30)));
    }

    #[test]
    fn applying_is_one_set_cells_command_that_undoes_bit_for_bit() {
        let ws = sheet();
        let p = plan(&ws, 1, "col(A)*2", 1, 4).unwrap();
        assert_eq!(p.label, "Set values of B");
        let ops = ops(&ws, 1, &p).unwrap();
        let mut after = ws.clone();
        sheetedit::apply(&mut after, &ops, true).unwrap();
        assert_eq!(
            after.columns[1].data,
            ColumnData::Numeric(vec![2.0, 4.0, MISSING, 8.0])
        );
        sheetedit::apply(&mut after, &ops, false).unwrap();
        assert_eq!(after, ws);
    }

    #[test]
    fn a_range_writes_only_those_rows_and_may_grow_the_column() {
        let ws = sheet();
        let p = plan(&ws, 1, "100+i", 2, 3).unwrap();
        assert_eq!(p.label, "Set values of B (rows 2 to 3)");
        let mut after = ws.clone();
        sheetedit::apply(&mut after, &ops(&ws, 1, &p).unwrap(), true).unwrap();
        assert_eq!(
            after.columns[1].data,
            ColumnData::Numeric(vec![0.0, 102.0, 103.0, 0.0])
        );
        let p = plan(&ws, 1, "i", 3, 6).unwrap();
        let mut after = ws.clone();
        let o = ops(&ws, 1, &p).unwrap();
        sheetedit::apply(&mut after, &o, true).unwrap();
        assert_eq!(
            after.columns[1].data,
            ColumnData::Numeric(vec![0.0, 0.0, 3.0, 4.0, 5.0, 6.0])
        );
        sheetedit::apply(&mut after, &o, false).unwrap();
        assert_eq!(after, ws);
    }

    #[test]
    fn a_formula_that_changes_nothing_makes_no_command() {
        let ws = sheet();
        let p = plan(&ws, 1, "0*i", 1, 4).unwrap();
        assert!(ops(&ws, 1, &p).unwrap().is_empty());
    }

    #[test]
    fn a_column_may_read_itself() {
        let ws = sheet();
        let p = plan(&ws, 0, "col(A)*10", 1, 4).unwrap();
        // Every row is computed from the old values before anything is written.
        assert_eq!(
            p.values,
            vec![
                Value::Number(10.0),
                Value::Number(20.0),
                Value::Missing,
                Value::Number(40.0)
            ]
        );
    }
}
