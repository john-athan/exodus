//! Numerics core of ordinate.
//!
//! The one thing this crate must never do is return a wrong number that
//! looks right. Hence:
//!
//! * [`fit`] and [`fit_global`] (Levenberg-Marquardt) report *why* they
//!   stopped in [`Termination`]; `converged` is true only for a genuine
//!   convergence criterion at a stationary point of full rank. Standard
//!   errors of fixed or bound-pinned parameters are `None`, never 0.
//! * [`linear_fit`] and [`polynomial_fit`] (Householder QR with column
//!   pivoting) return `Err(RankDeficient)` instead of numbers for a design
//!   that the data cannot determine, and fall back to double-double
//!   arithmetic for ill-conditioned but determined ones.
//! * [`summarize`] computes mean, standard deviation and lag-1
//!   autocorrelation in double-double arithmetic.
//!
//! Validated against the NIST Statistical Reference Datasets
//! (`tests/nist.rs`). No dependencies.

// Index loops mirror the published algorithms (MINPACK, Householder QR) and
// are clearer than iterator chains over several parallel arrays.
#![allow(clippy::needless_range_loop)]

mod error;
mod fit;
mod linear;
mod lm;
mod model;
mod qr;
mod real;
pub mod special;
mod summary;

pub use error::{FitError, Matrix};
pub use fit::{DatasetStats, FitReport, GlobalDataset, GlobalFitReport, fit, fit_global};
pub use linear::{LinearFit, LinearOptions, Precision, linear_fit, polynomial_fit};
pub use model::{
    AnalyticModel, Data, FitSettings, Model, Param, ParamState, Termination, Weighting,
};
pub use summary::{Summary, summarize, summarize_wide};
