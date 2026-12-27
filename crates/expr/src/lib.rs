//! Expression engine of exodus: Origin-compatible formulas, compiled to a
//! flat stack program, with symbolic derivatives.
//!
//! Two users: fit models ([`FitModel`], an `exodus_fit::Model` with an
//! analytic Jacobian) and column formulas ([`ColumnFormula`], Origin's "Set
//! Column Values").
//!
//! # Grammar
//!
//! Loosest first; every binary level is left-associative except `^`.
//!
//! | Level | Operators | Notes |
//! |---|---|---|
//! | 1 | `c ? a : b` | right-associative |
//! | 2 | `&&` | |
//! | 3 | `\|\|` | binds tighter than `&&`, as LabTalk's guide states ("`\|\|` is prior to `&&`") |
//! | 4 | `==` `!=` | |
//! | 5 | `<` `<=` `>` `>=` | |
//! | 6 | `+` `-` | |
//! | 7 | `*` `/` | |
//! | 8 | unary `-` `+` `!` | `-x^2` is `-(x^2)` |
//! | 9 | `^` | right-associative; `2^3^2` is `2^9`, `2^-1` is `0.5` |
//! | 10 | numbers, names, `f(...)`, `col(A)`, `col(A)[k]`, `( )` | |
//!
//! Numbers: `12`, `1.5`, `.5`, `1.`, `1e-3`, `2E+5`; `.` is the only decimal
//! point, whatever the machine's locale. `pi` is the constant. Function names
//! ignore case; variable names do not. Input is at most [`MAX_LEN`] bytes and
//! [`MAX_DEPTH`] levels deep. Every error carries the byte span it refers to.
//!
//! # Missing values
//!
//! Origin's missing value [`MISSING`] (`-1.23456789e-300`, compared bit for
//! bit) is never treated as a number:
//!
//! * Arithmetic, unary minus, `!`, `&&`, `||` and every function: any missing
//!   operand gives MISSING.
//! * Comparisons (`<` ... `!=`): false (0) if either side is missing.
//! * `c ? a : b` with a missing `c` gives MISSING; only the chosen branch is
//!   evaluated, so a missing value in the other branch does not matter.
//! * `ismissing(x)` is the one function that looks at a missing argument.
//!
//! NaN (from `sqrt(-1)`, `0/0`, ...) propagates through everything,
//! comparisons included. A column formula stores every missing, NaN or
//! infinite result as MISSING; a fit model turns MISSING into NaN so the fit
//! stops loudly.

#![allow(clippy::needless_range_loop)]

mod ast;
mod column;
mod compile;
mod deriv;
mod error;
mod fitmodel;
mod func;
mod parse;
pub mod special;
mod vector;

pub use ast::{BinOp, ColumnRef, Expr, Node, Span, UnOp};
pub use column::{ColumnFormula, Columns};
pub use compile::{ColumnResolver, Program, Scope, compile};
pub use deriv::MAX_DERIVATIVE_NODES;
pub use error::Error;
pub use exodus_model::MISSING;
pub use fitmodel::FitModel;
pub use func::Func;
pub use parse::{Formula, MAX_DEPTH, MAX_LEN, parse, parse_formula};
pub use vector::VecFn;
