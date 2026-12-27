//! Column formulas: Origin's "Set Column Values".

use crate::ast::{ColumnRef, Node, Span};
use crate::compile::{Inputs, Program, Scope, compile};
use crate::error::Error;
use crate::parse::parse;
use crate::vector::{Ready, VecFn, prepare};
use exodus_model::MISSING;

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

    /// How many rows column `col` has.
    fn rows(&self, col: usize) -> usize;
}

/// A compiled column formula, e.g. `col(A)*2 + sin(col(B))`.
///
/// Names: `i` is the 1-based row number; `col(A)`, `wcol(2)` or plain `A` is a column in the
/// same row and `col(A)[k]` column A in row `k` (`cell(k, 2)` by position); `This` is the
/// column the formula fills. Functions of whole columns (`mean`, `total`, `sum`, `diff`,
/// `interp`, `data`, ...) are Origin's; see [`crate::VecFn`].
#[derive(Clone, Debug)]
pub struct ColumnFormula {
    program: Program,
    /// The text refers to a column by its position (`col(2)`, `wcol(2)`).
    positional: bool,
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
        let mut positional = false;
        expr.walk(&mut |e| {
            if let Node::Col(c) | Node::ColAt(c, _) = &e.node {
                positional |= matches!(c, ColumnRef::Index(_));
            }
        });
        Ok(ColumnFormula {
            program: compile(&expr, &scope)?,
            positional,
        })
    }

    /// The columns the formula reads, as [`Columns::find`] numbered them.
    pub fn columns(&self) -> impl Iterator<Item = usize> + '_ {
        self.program.columns.iter().map(|&k| k as usize)
    }

    /// Whether a column is named by position, so that inserting or deleting a column changes
    /// what the formula reads.
    pub fn positional(&self) -> bool {
        self.positional
    }

    /// Whether a row's value depends on that row's cells alone: no `i`, no other row, no
    /// function of a whole column.
    pub fn row_local(&self) -> bool {
        self.program.reads_one_row()
    }

    /// How many rows the formula's inputs have: the longest column it reads, or the values
    /// `data(...)` makes. 0 when it reads nothing.
    pub fn input_rows(&self, sheet: &dyn Columns) -> usize {
        let made = self.prepare(sheet);
        let data = self
            .program
            .vectors
            .iter()
            .zip(&made)
            .filter_map(|(v, r)| match (v.f, r) {
                (VecFn::Data, Ready::Rows(x)) => Some(x.len()),
                _ => None,
            });
        self.columns()
            .map(|k| sheet.rows(k))
            .chain(data)
            .max()
            .unwrap_or(0)
    }

    /// Evaluates the arguments of every function of whole columns.
    fn prepare(&self, sheet: &dyn Columns) -> Vec<Ready> {
        let mut made: Vec<Ready> = Vec::with_capacity(self.program.vectors.len());
        for v in &self.program.vectors {
            // `data` takes single values, the others every row of what they read.
            let rows = if v.f == VecFn::Data {
                1
            } else {
                v.columns
                    .iter()
                    .map(|&k| sheet.rows(k as usize))
                    .max()
                    .unwrap_or(0)
            };
            let args = v
                .args
                .iter()
                .map(|ops| {
                    (0..rows)
                        .map(|row| {
                            let ctx = Row {
                                sheet,
                                row,
                                i: [(row + 1) as f64],
                                made: &made,
                            };
                            let x = Program::run_ops(ops, v.stack, &ctx);
                            if x.is_finite() { x } else { MISSING }
                        })
                        .collect()
                })
                .collect();
            let ready = prepare(v.f, args);
            made.push(ready);
        }
        made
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
        let made = self.prepare(sheet);
        let mut out = Vec::with_capacity(last - first + 1);
        for row in first..=last {
            let ctx = Row {
                sheet,
                row: row - 1,
                i: [row as f64],
                made: &made,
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
    made: &'a [Ready],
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
    fn vector(&self, k: usize) -> Option<(&Ready, usize)> {
        Some((self.made.get(k)?, self.row))
    }
}
