//! Fill Down, Fill Series and Remove Duplicate Rows, each one undo step.

use crate::sheetedit::{self, Op, Value};
use crate::sheetlive;
use crate::view::Viewer;
use exodus_model::{Cell, ColumnData, Worksheet, is_missing};
use std::collections::HashSet;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    /// The first cell of each selected column, repeated down the selection.
    Down,
    /// Numbers counting on from the first cell by the step to the second (by 1 when the second
    /// is empty).
    Series,
}

fn value(d: &ColumnData, r: usize) -> Value {
    let number = |x: f64| {
        if is_missing(x) {
            Value::Missing
        } else {
            Value::Number(x)
        }
    };
    match d {
        ColumnData::Numeric(v) => v.get(r).map_or(Value::Missing, |&x| number(x)),
        ColumnData::Text(v) => v.get(r).map_or(Value::Missing, |t| Value::Text(t.clone())),
        ColumnData::Mixed(v) => match v.get(r) {
            Some(Cell::Number(x)) => number(*x),
            Some(Cell::Text(t)) => Value::Text(t.clone()),
            _ => Value::Missing,
        },
    }
}

/// What `fill` writes into rows `rows` of column `col`, or why it cannot.
pub fn filled(
    ws: &Worksheet,
    col: usize,
    rows: &Range<usize>,
    fill: Fill,
) -> Result<Vec<Value>, String> {
    let c = &ws.columns[col];
    let first = value(&c.data, rows.start);
    match fill {
        Fill::Down => Ok(vec![first; rows.len()]),
        Fill::Series => {
            let Value::Number(a) = first else {
                return Err(format!(
                    "a series starts from a number: {} row {} holds none",
                    c.name,
                    rows.start + 1
                ));
            };
            let step = match value(&c.data, rows.start + 1) {
                Value::Number(b) => b - a,
                Value::Missing => 1.0,
                Value::Text(t) if t.is_empty() => 1.0,
                Value::Text(_) => {
                    return Err(format!(
                        "the second cell of a series in {} is not a number",
                        c.name
                    ));
                }
            };
            // Multiplied, not summed: no error grows down the column.
            Ok((0..rows.len())
                .map(|i| Value::Number(a + step * i as f64))
                .collect())
        }
    }
}

/// The rows that repeat an earlier one in every column, mask included. Live formula columns
/// follow the others and do not count.
pub fn duplicates(ws: &Worksheet) -> Vec<usize> {
    let mut seen = HashSet::new();
    (0..sheetedit::rows(ws))
        .filter(|&r| {
            let key: Vec<(Option<u64>, Option<&str>, bool)> = ws
                .columns
                .iter()
                .enumerate()
                .filter(|&(i, _)| !sheetlive::is_live(ws, i))
                .map(|(_, c)| {
                    let number = |x: f64| (!is_missing(x)).then(|| x.to_bits());
                    let (n, t) = match &c.data {
                        ColumnData::Numeric(v) => (v.get(r).and_then(|&x| number(x)), None),
                        ColumnData::Text(v) => (None, v.get(r).map(String::as_str)),
                        ColumnData::Mixed(v) => match v.get(r) {
                            Some(Cell::Number(x)) => (number(*x), None),
                            Some(Cell::Text(t)) => (None, Some(t.as_str())),
                            _ => (None, None),
                        },
                    };
                    (n, t.filter(|t| !t.is_empty()), c.mask.contains(r))
                })
                .collect();
            // Empty rows are not duplicates of each other.
            key.iter().any(|k| k.0.is_some() || k.1.is_some()) && !seen.insert(key)
        })
        .collect()
}

/// The operations that delete `rows` (ascending), bottom up.
pub fn delete(ws: &Worksheet, rows: &[usize]) -> Vec<Op> {
    let mut work = ws.clone();
    let mut ops = Vec::new();
    let mut end = rows.len();
    while end > 0 {
        let mut start = end - 1;
        while start > 0 && rows[start - 1] + 1 == rows[start] {
            start -= 1;
        }
        let run = sheetedit::delete_rows(&work, rows[start]..rows[end - 1] + 1);
        // Each run is taken from the sheet as the runs below it left it.
        if sheetedit::apply(&mut work, &run, true).is_err() {
            return Vec::new();
        }
        ops.extend(run);
        end = start;
    }
    ops
}

impl Viewer {
    /// The book, sheet, rows and columns of a selection of two rows or more.
    pub(crate) fn fill_area(&mut self) -> Option<(usize, usize, Range<usize>, Range<usize>)> {
        let (book_row, sheet) = self.focused_sheet()?;
        let (b, s, sel) = self.cells_sel()?;
        if (b, s) != (book_row, sheet) {
            return None;
        }
        let ws = self.worksheet(book_row, sheet)?;
        let (nr, nc) = (sheetedit::rows(ws), ws.columns.len());
        let block = sel.block(nr, nc);
        let cols = block.cols.start..block.cols.end.min(nc);
        (block.rows.len() > 1 && !cols.is_empty()).then_some((book_row, sheet, block.rows, cols))
    }

    pub(crate) fn fill(&mut self, fill: Fill) {
        let Some((book_row, sheet, rows, cols)) = self.fill_area() else {
            return;
        };
        let label = match fill {
            Fill::Down => "Fill Down",
            Fill::Series => "Fill Series",
        };
        let Some(ws) = self.worksheet(book_row, sheet) else {
            return;
        };
        let (computed, cols): (Vec<usize>, Vec<usize>) =
            cols.partition(|&c| sheetlive::is_live(ws, c));
        let computed = sheetlive::computed_note(ws, &computed);
        let mut ops = Vec::new();
        for col in cols {
            let done = filled(ws, col, &rows, fill)
                .and_then(|v| sheetedit::set_cells(ws, col, rows.start, &v, false));
            match done {
                Ok(o) => ops.extend(o),
                Err(why) => {
                    self.sheet_warning = Some(format!("{label}: not done, {why}"));
                    return;
                }
            }
        }
        let done = !ops.is_empty() && self.run_sheet(book_row, sheet, ops, label);
        if let Some(why) = computed {
            self.sheet_warning = Some(if done {
                format!("{label}: left out, {why}")
            } else {
                format!("{label}: not done, {why}")
            });
        }
    }

    pub(crate) fn remove_duplicate_rows(&mut self) {
        let Some((book_row, sheet)) = self.focused_sheet() else {
            return;
        };
        let Some(ws) = self.worksheet(book_row, sheet) else {
            return;
        };
        let rows = duplicates(ws);
        let n = rows.len();
        if n == 0 {
            self.flash = Some("No duplicate rows".into());
            return;
        }
        let why = sheetlive::move_refusal(ws, 0..ws.columns.len());
        let ops = sheetlive::shorten(ws, delete(ws, &rows), &rows);
        let label = format!(
            "Remove {n} duplicate {}",
            if n == 1 { "row" } else { "rows" }
        );
        if let Some(why) = why.or_else(|| self.row_move_refusal(book_row, sheet, &ops)) {
            self.sheet_warning = Some(format!("{label}: not done, {why}"));
            return;
        }
        self.run_sheet(book_row, sheet, ops, &label);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_model::{Column, MISSING, Mask};

    fn sheet() -> Worksheet {
        let col = |v: &[f64]| Column {
            data: ColumnData::Numeric(v.to_vec()),
            ..Column::default()
        };
        Worksheet {
            name: "S".into(),
            columns: vec![
                col(&[1.0, 1.5, 1.0, 1.0, MISSING, MISSING]),
                col(&[2.0, 0.0, 2.0, 2.0]),
            ],
        }
    }

    #[test]
    fn a_series_continues_the_first_step() {
        let ws = sheet();
        let n = |v: &[f64]| v.iter().map(|&x| Value::Number(x)).collect::<Vec<_>>();
        assert_eq!(
            filled(&ws, 0, &(0..3), Fill::Series),
            Ok(n(&[1.0, 1.5, 2.0]))
        );
        assert_eq!(filled(&ws, 0, &(1..3), Fill::Down), Ok(n(&[1.5, 1.5])));
        assert!(filled(&ws, 0, &(4..6), Fill::Series).is_err());
    }

    #[test]
    fn duplicate_rows_go_and_undo_brings_them_back() {
        let mut ws = sheet();
        assert_eq!(duplicates(&ws), [2, 3]);
        ws.columns[0].mask = Mask::new(vec![3]);
        assert_eq!(duplicates(&ws), [2]);
        let before = ws.clone();
        let ops = delete(&ws, &[0, 2]);
        sheetedit::apply(&mut ws, &ops, true).unwrap();
        assert_eq!(ws.columns[1].data, ColumnData::Numeric(vec![0.0, 2.0]));
        assert_eq!(ws.columns[0].mask.rows(), [1]);
        sheetedit::apply(&mut ws, &ops, false).unwrap();
        assert_eq!(ws, before);
    }
}
