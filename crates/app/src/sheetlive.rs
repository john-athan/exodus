//! Sorting, removing duplicates, filling, replacing and pasting over columns with formulas.
//!
//! A live formula column is never moved or written by these: it is computed again after the
//! step, in the same undo step (`colcalc.rs`), so `col(A)*2` follows its row and `i*10` stays
//! 10, 20, 30. Its mask still moves with the rows. A formula column that is not live holds
//! Origin's values: they move with their row only when the formula reads nothing but that row.

use crate::colcalc;
use crate::sheetedit::{self, Op};
use exodus_model::{Mask, Worksheet, is_missing};

/// Whether column `col` is computed by Exodus.
pub fn is_live(ws: &Worksheet, col: usize) -> bool {
    ws.columns
        .get(col)
        .and_then(|c| c.formula.as_deref())
        .is_some_and(|f| f.live)
}

/// "column K is computed from its formula", naming every one of `cols`.
pub fn computed_note(ws: &Worksheet, cols: &[usize]) -> Option<String> {
    let names: Vec<&str> = cols
        .iter()
        .filter_map(|&c| ws.columns.get(c))
        .map(|c| c.name.as_str())
        .collect();
    match names.as_slice() {
        [] => None,
        [one] => Some(format!("column {one} is computed from its formula")),
        many => Some(format!(
            "columns {} are computed from their formulas",
            many.join(", ")
        )),
    }
}

/// Why the cells of columns `cols` cannot change their rows.
pub fn move_refusal(ws: &Worksheet, cols: impl Iterator<Item = usize>) -> Option<String> {
    for col in cols {
        let Some(c) = ws.columns.get(col) else {
            continue;
        };
        let Some(f) = c.formula.as_deref() else {
            continue;
        };
        if f.live {
            // Cells outside the formula's rows are typed data that would stay behind.
            let Some((first, last)) = f.rows else {
                continue;
            };
            let outside = (0..sheetedit::len(&c.data))
                .filter(|&r| r + 1 < first || (last > 0 && r + 1 > last))
                .any(|r| sheetedit::number_at(ws, col, r).is_some_and(|v| !is_missing(v)));
            if outside {
                return Some(format!(
                    "the formula of column {} fills only some rows and the others hold values",
                    c.name
                ));
            }
        } else if !colcalc::compiled(ws, col).is_ok_and(|(f, _)| f.row_local()) {
            return Some(format!(
                "column {} holds Origin's values of a formula that does not read only its own row",
                c.name
            ));
        }
    }
    None
}

/// `ops` that move rows, with the live columns left where they are: only their masks move.
pub fn keep_still(ws: &Worksheet, ops: Vec<Op>) -> Vec<Op> {
    ops.into_iter()
        .filter_map(|op| match op {
            Op::Splice { col, mask, .. } if is_live(ws, col) => {
                let empty = sheetedit::slice(&ws.columns[col].data, 0..0);
                mask.map(|m| Op::Splice {
                    col,
                    start: 0,
                    old: empty.clone(),
                    new: empty,
                    mask: Some(m),
                })
            }
            other => Some(other),
        })
        .collect()
}

/// `ops` that delete `rows` (ascending), with each live column losing as many rows at its end
/// instead, to be computed again.
pub fn shorten(ws: &Worksheet, ops: Vec<Op>, rows: &[usize]) -> Vec<Op> {
    let mut out: Vec<Op> = ops
        .into_iter()
        .filter(|op| !matches!(op, Op::Splice { col, .. } if is_live(ws, *col)))
        .collect();
    for (col, c) in ws.columns.iter().enumerate() {
        if !is_live(ws, col) {
            continue;
        }
        let n = sheetedit::len(&c.data);
        let gone = rows.iter().filter(|&&r| r < n).count();
        if gone == 0 {
            continue;
        }
        let mask = Mask::new(
            c.mask
                .rows()
                .iter()
                .filter(|&&r| rows.binary_search(&(r as usize)).is_err())
                .map(|&r| r - rows.partition_point(|&d| d < r as usize) as u32)
                .collect(),
        );
        out.push(Op::Splice {
            col,
            start: n - gone,
            old: sheetedit::slice(&c.data, n - gone..n),
            new: sheetedit::slice(&c.data, 0..0),
            mask: (mask != c.mask).then(|| (c.mask.clone(), mask)),
        });
    }
    out
}
