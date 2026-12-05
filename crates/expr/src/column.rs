//! Column formulas: Origin's "Set Column Values".

use crate::ast::{ColumnRef, Span};
use crate::compile::{Inputs, Program, Scope, compile};
use crate::error::Error;
use crate::parse::parse;
use ordinate_model::MISSING;

/// The worksheet a column formula reads. The app implements this.
pub trait Columns {
    /// The column `col(...)` names, as an index the app chooses, or `None`
    /// if the sheet has no such column. Called once per reference when the
    /// formula is compiled.
    fn find(&self, col: &ColumnRef) -> Option<usize>;

    /// The value of column `col` at 0-based `row`, or `None` past the
    /// column's end (which reads as missing). A missing cell returns
    /// [`MISSING`].
    fn value(&self, col: usize, row: usize) -> Option<f64>;
}

/// A compiled column formula, e.g. `col(A)*2 + sin(col(B))`.
///
/// Names: `i` is the 1-based row number; `col(A)` is column A in the same
/// row and `col(A)[k]` column A in row `k`. Any other name is an error.
#[derive(Clone, Debug)]
pub struct ColumnFormula {
    program: Program,
}

impl ColumnFormula {
    /// Parse and compile `src` against the columns `sheet` has now.
    pub fn new(src: &str, sheet: &dyn Columns) -> Result<ColumnFormula, Error> {
        let expr = parse(src)?;
        let resolve = |c: &ColumnRef| sheet.find(c);
        let scope = Scope {
            vars: &["i"],
            params: &[],
            columns: Some(&resolve),
        };
        Ok(ColumnFormula {
            program: compile(&expr, &scope)?,
        })
    }

    /// Values for the 1-based rows `first..=last`. A result that is missing,
    /// NaN or infinite (any missing input, `sqrt(-1)`, `1/0`) is stored as
    /// [`MISSING`], as Origin shows `--` for each.
    pub fn eval_rows(
        &self,
        sheet: &dyn Columns,
        first: usize,
        last: usize,
    ) -> Result<Vec<f64>, Error> {
        if first == 0 {
            return Err(Error::new(Span::default(), "rows are numbered from 1"));
        }
        if last < first {
            return Ok(Vec::new());
        }
        let mut out = Vec::with_capacity(last - first + 1);
        for row in first..=last {
            let ctx = Row {
                sheet,
                row: row - 1,
                i: [row as f64],
            };
            let v = self.program.run(&ctx);
            out.push(if v.is_finite() { v } else { MISSING });
        }
        Ok(out)
    }

    /// The value at one 1-based row, under the rules of [`Self::eval_rows`].
    pub fn eval_row(&self, sheet: &dyn Columns, row: usize) -> Result<f64, Error> {
        Ok(self
            .eval_rows(sheet, row, row)?
            .first()
            .copied()
            .unwrap_or(MISSING))
    }
}

struct Row<'a> {
    sheet: &'a dyn Columns,
    /// 0-based.
    row: usize,
    i: [f64; 1],
}

impl Inputs for Row<'_> {
    fn var(&self, k: usize) -> f64 {
        self.i[k]
    }
    fn param(&self, _: usize) -> f64 {
        f64::NAN
    }
    fn col(&self, k: usize) -> f64 {
        self.sheet.value(k, self.row).unwrap_or(MISSING)
    }
    fn col_at(&self, k: usize, row: f64) -> f64 {
        if row >= 1.0 && row == row.trunc() && row <= usize::MAX as f64 / 2.0 {
            self.sheet.value(k, row as usize - 1).unwrap_or(MISSING)
        } else {
            MISSING
        }
    }
}
