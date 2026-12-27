//! Sorting rows: by one or more columns, ascending or descending, stable, with missing values
//! last in both directions. Numbers come before texts when ascending, texts ignore case. A
//! masked row keeps its mask where it goes. Pure and tested; `sheettools.rs` joins it to the
//! window and says when rows cannot move.

use crate::sheetedit::{Op, len};
use exodus_model::{Cell, ColumnData, MISSING, Mask, Worksheet, is_missing};
use std::cmp::Ordering;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub col: usize,
    pub descending: bool,
}

fn text(t: &str) -> Val<'_> {
    if t.is_empty() {
        Val::Nothing
    } else {
        Val::Text(t.to_lowercase(), t)
    }
}

/// What a row holds in a key column. The order of the variants is the ascending order.
#[derive(PartialEq)]
enum Val<'a> {
    Number(f64),
    Text(String, &'a str),
    /// Missing, empty, not a number, or past the column's end.
    Nothing,
}

fn val(d: &ColumnData, r: usize) -> Val<'_> {
    let num = |x: f64| {
        if is_missing(x) || x.is_nan() {
            Val::Nothing
        } else {
            Val::Number(x)
        }
    };
    match d {
        ColumnData::Numeric(v) => v.get(r).map_or(Val::Nothing, |&x| num(x)),
        ColumnData::Text(v) => v.get(r).map_or(Val::Nothing, |t| text(t)),
        ColumnData::Mixed(v) => match v.get(r) {
            Some(Cell::Number(x)) => num(*x),
            Some(Cell::Text(t)) => text(t),
            Some(Cell::Empty) | None => Val::Nothing,
        },
    }
}

fn compare(a: &Val<'_>, b: &Val<'_>, descending: bool) -> Ordering {
    let ascending = match (a, b) {
        (Val::Nothing, Val::Nothing) => return Ordering::Equal,
        // Last whichever way the sort runs.
        (Val::Nothing, _) => return Ordering::Greater,
        (_, Val::Nothing) => return Ordering::Less,
        (Val::Number(x), Val::Number(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        (Val::Number(_), Val::Text(..)) => Ordering::Less,
        (Val::Text(..), Val::Number(_)) => Ordering::Greater,
        (Val::Text(x, x0), Val::Text(y, y0)) => x.cmp(y).then_with(|| x0.cmp(y0)),
    };
    if descending {
        ascending.reverse()
    } else {
        ascending
    }
}

/// The rows `rows` of the sheet in their sorted order: `out[i]` is the row that goes to
/// `rows.start + i`. The first key decides, the next where it ties; rows that tie in all keep
/// their order.
pub fn order(ws: &Worksheet, rows: Range<usize>, keys: &[Key]) -> Vec<usize> {
    let columns: Vec<(Vec<Val<'_>>, bool)> = keys
        .iter()
        .filter_map(|k| {
            let c = ws.columns.get(k.col)?;
            Some((
                rows.clone().map(|r| val(&c.data, r)).collect(),
                k.descending,
            ))
        })
        .collect();
    let mut at: Vec<usize> = (0..rows.len()).collect();
    at.sort_by(|&a, &b| {
        columns
            .iter()
            .map(|(v, down)| compare(&v[a], &v[b], *down))
            .find(|o| *o != Ordering::Equal)
            .unwrap_or(Ordering::Equal)
    });
    at.into_iter().map(|i| rows.start + i).collect()
}

/// A column's cells for the rows `rows.start..end` after the move, padded where the source row
/// is past the column's end.
fn gather<T: Clone>(v: &[T], order: &[usize], n: usize, blank: T) -> Vec<T> {
    order[..n]
        .iter()
        .map(|&r| v.get(r).cloned().unwrap_or_else(|| blank.clone()))
        .collect()
}

/// The operations that put the cells of columns `cols` into `order` (from [`order`], for
/// `rows`). Columns that stay as they are get none. A column shorter than the rows grows only
/// as far as its last cell moves.
pub fn ops(ws: &Worksheet, rows: Range<usize>, cols: Range<usize>, order: &[usize]) -> Vec<Op> {
    let mut out = Vec::new();
    for col in cols {
        let Some(c) = ws.columns.get(col) else {
            continue;
        };
        let have = len(&c.data);
        if rows.start >= have && order.iter().all(|&r| r >= have) {
            continue;
        }
        // Rows of the range the column has afterwards.
        let last = order.iter().rposition(|&r| r < have).map_or(0, |i| i + 1);
        let old_n = have.min(rows.end).saturating_sub(rows.start);
        let n = last.max(old_n);
        let start = rows.start.min(have);
        let (old, new) = match &c.data {
            ColumnData::Numeric(v) => (
                ColumnData::Numeric(v[start..start + old_n].to_vec()),
                ColumnData::Numeric(gather(v, order, n, MISSING)),
            ),
            ColumnData::Text(v) => (
                ColumnData::Text(v[start..start + old_n].to_vec()),
                ColumnData::Text(gather(v, order, n, String::new())),
            ),
            ColumnData::Mixed(v) => (
                ColumnData::Mixed(v[start..start + old_n].to_vec()),
                ColumnData::Mixed(gather(v, order, n, Cell::Empty)),
            ),
        };
        let mask = (!c.mask.is_empty()).then(|| {
            let outside = c
                .mask
                .rows()
                .iter()
                .copied()
                .filter(|&r| !rows.contains(&(r as usize)));
            let moved = order
                .iter()
                .enumerate()
                .filter(|&(_, &from)| c.mask.contains(from))
                .filter_map(|(i, _)| u32::try_from(rows.start + i).ok());
            (c.mask.clone(), Mask::new(outside.chain(moved).collect()))
        });
        let mask = mask.filter(|(a, b)| a != b);
        if same(&old, &new) && mask.is_none() {
            continue;
        }
        out.push(Op::Splice {
            col,
            start,
            old,
            new,
            mask,
        });
    }
    out
}

/// Bit for bit (`-0` differs from `0`, a NaN equals itself).
fn same(a: &ColumnData, b: &ColumnData) -> bool {
    let cell = |x: &Cell, y: &Cell| match (x, y) {
        (Cell::Number(x), Cell::Number(y)) => x.to_bits() == y.to_bits(),
        _ => x == y,
    };
    match (a, b) {
        (ColumnData::Numeric(x), ColumnData::Numeric(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| p.to_bits() == q.to_bits())
        }
        (ColumnData::Mixed(x), ColumnData::Mixed(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| cell(p, q))
        }
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheetedit::apply;
    use exodus_model::Column;

    fn num(v: &[f64]) -> ColumnData {
        ColumnData::Numeric(v.to_vec())
    }

    fn sheet(columns: Vec<ColumnData>) -> Worksheet {
        Worksheet {
            name: "S".into(),
            columns: columns
                .into_iter()
                .enumerate()
                .map(|(i, data)| Column {
                    name: ((b'A' + i as u8) as char).to_string(),
                    data,
                    ..Column::default()
                })
                .collect(),
        }
    }

    fn key(col: usize, descending: bool) -> Key {
        Key { col, descending }
    }

    #[test]
    fn missing_values_go_last_both_ways_and_ties_keep_their_order() {
        let ws = sheet(vec![num(&[2.0, MISSING, 1.0, 2.0, f64::NAN, 3.0])]);
        assert_eq!(order(&ws, 0..6, &[key(0, false)]), [2, 0, 3, 5, 1, 4]);
        assert_eq!(order(&ws, 0..6, &[key(0, true)]), [5, 0, 3, 2, 1, 4]);
        assert_eq!(order(&ws, 2..4, &[key(0, false)]), [2, 3]);
    }

    #[test]
    fn a_second_key_decides_ties_and_numbers_come_before_texts() {
        let ws = sheet(vec![
            ColumnData::Mixed(vec![
                Cell::Text("b".into()),
                Cell::Number(5.0),
                Cell::Empty,
                Cell::Text("A".into()),
                Cell::Text("b".into()),
            ]),
            num(&[2.0, 0.0, 0.0, 0.0, 1.0]),
        ]);
        assert_eq!(
            order(&ws, 0..5, &[key(0, false), key(1, false)]),
            [1, 3, 4, 0, 2]
        );
    }

    #[test]
    fn rows_and_masks_move_together_and_undo_gives_every_bit_back() {
        let mut ws = sheet(vec![num(&[3.0, 1.0, 2.0]), num(&[-0.0, 10.0])]);
        ws.columns[0].mask = Mask::new(vec![0]);
        let before = ws.clone();
        let o = order(&ws, 0..3, &[key(0, false)]);
        let ops = ops(&ws, 0..3, 0..2, &o);
        apply(&mut ws, &ops, true).unwrap();
        assert_eq!(ws.columns[0].data, num(&[1.0, 2.0, 3.0]));
        assert_eq!(ws.columns[0].mask.rows(), [2]);
        // B held two rows; its -0 moves to the third, so it grows by one.
        assert!(same(&ws.columns[1].data, &num(&[10.0, MISSING, -0.0])));
        apply(&mut ws, &ops, false).unwrap();
        assert_eq!(ws, before);
    }

    #[test]
    fn a_sorted_sheet_gives_no_operations() {
        let ws = sheet(vec![num(&[1.0, 2.0])]);
        let o = order(&ws, 0..2, &[key(0, false)]);
        assert!(ops(&ws, 0..2, 0..1, &o).is_empty());
    }
}
