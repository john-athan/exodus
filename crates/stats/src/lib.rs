//! The statistics engine: pure functions over slices and groups.
//!
//! Every test returns a [`Test`] that says what was computed: its name, the
//! statistic, the degrees of freedom, the p value as a number (never only
//! "p < 0.05"), how that p value was obtained, an effect size, a confidence
//! interval, the values used and left out, and the assumptions of the test as
//! checked facts. A case where a test is undefined (too few values, no
//! spread, all ties) is an [`Error`] with a reason, never NaN.
//!
//! Inputs may hold missing values: NaN, or Origin's missing value
//! [`MISSING`]. They are left out and counted. Infinite values are refused.
//! The definitions and references are in `docs/statistics.md`.

// Index loops mirror the published algorithms. `!(x > 0.0)` is meant: it is
// also true for NaN.
#![allow(clippy::needless_range_loop, clippy::neg_cmp_op_on_partial_ord)]

mod anova;
mod categorical;
mod corr;
mod density;
mod describe;
pub mod dist;
mod multivariate;
mod normality;
mod outlier;
mod posthoc;
mod qc;
mod rank;
mod roc;
mod survival;
mod ttest;
mod util;

pub use anova::*;
pub use categorical::*;
pub use corr::*;
pub use density::*;
pub use describe::*;
pub use multivariate::*;
pub use normality::*;
pub use outlier::*;
pub use posthoc::*;
pub use qc::*;
pub use rank::*;
pub use roc::*;
pub use survival::*;
pub use ttest::*;

use std::fmt;

/// Origin's missing value, the same double as `exodus_model::MISSING`.
pub const MISSING: f64 = -1.23456789e-300;

/// Whether a value is missing: NaN or [`MISSING`].
pub fn is_missing(v: f64) -> bool {
    v.is_nan() || v.to_bits() == MISSING.to_bits()
}

/// Why a result does not exist.
#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// Fewer values (or groups, pairs, events) than the method needs.
    TooFew {
        what: &'static str,
        need: usize,
        got: usize,
    },
    /// The values are all the same, so there is no spread to judge against.
    NoSpread(&'static str),
    /// An infinite value.
    Infinite,
    /// Anything else that makes the result undefined, as a sentence.
    Undefined(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::TooFew { what, need, got } => {
                write!(f, "Needs at least {need} {what}; there are {got}.")
            }
            Error::NoSpread(what) => {
                write!(f, "{what} are all the same, so the result is undefined.")
            }
            Error::Infinite => f.write_str("The data hold an infinite value."),
            Error::Undefined(s) => f.write_str(s),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn undefined<T>(s: impl Into<String>) -> Result<T> {
    Err(Error::Undefined(s.into()))
}

/// Which tail the p value is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Alternative {
    #[default]
    TwoSided,
    /// The first sample (or the estimate) is smaller.
    Less,
    /// The first sample (or the estimate) is larger.
    Greater,
}

/// How a p value was obtained.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// From the exact null distribution of the statistic.
    Exact,
    /// Normal approximation, corrected for ties and continuity.
    NormalApproximation,
    /// From the t, F or chi-square distribution the statistic follows when the
    /// assumptions hold (exactly or for large samples).
    Distribution,
    /// A published approximation (Royston, Dallal and Wilkinson, ...).
    Approximation,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Df {
    None,
    One(f64),
    /// Numerator and denominator.
    Two(f64, f64),
}

/// A confidence interval. An open side is infinite.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Interval {
    pub lo: f64,
    pub hi: f64,
    /// For example 0.95.
    pub level: f64,
}

/// A named quantity, with its confidence interval where one is defined.
#[derive(Clone, Debug, PartialEq)]
pub struct Estimate {
    pub name: &'static str,
    pub value: f64,
    pub ci: Option<Interval>,
}

impl Estimate {
    pub(crate) fn new(name: &'static str, value: f64) -> Estimate {
        Estimate {
            name,
            value,
            ci: None,
        }
    }

    pub(crate) fn with_ci(name: &'static str, value: f64, ci: Interval) -> Estimate {
        Estimate {
            name,
            value,
            ci: Some(ci),
        }
    }
}

/// An assumption of a test, or a fact a reader needs to judge it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckKind {
    /// Shapiro-Wilk W and its p (D'Agostino K squared above 5000 values).
    Normality,
    /// Brown-Forsythe F and its p.
    EqualVariance,
    /// Largest group variance over smallest.
    VarianceRatio,
    /// Greenhouse-Geisser epsilon; 1 means spherical.
    Sphericity,
    /// Smallest expected cell count; holds when at least 5.
    ExpectedCount,
    /// Number of values that are tied with another.
    Ties,
    /// Number of zero differences that were dropped.
    ZeroDifferences,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub kind: CheckKind,
    /// Index of the group it is about, if it is about one.
    pub group: Option<usize>,
    /// `None` when it could not be computed (too few values, no spread).
    pub statistic: Option<f64>,
    pub p: Option<f64>,
    /// At the 0.05 level (or the kind's own rule). `None` when it could not be
    /// checked or has no pass rule.
    pub holds: Option<bool>,
}

/// The result of a hypothesis test.
#[derive(Clone, Debug, PartialEq)]
pub struct Test {
    pub name: &'static str,
    pub method: Method,
    pub statistic_name: &'static str,
    pub statistic: f64,
    pub df: Df,
    pub p: f64,
    pub alternative: Alternative,
    /// The quantity the test is about (a mean difference, a shift, ...).
    pub estimate: Option<Estimate>,
    pub effect: Option<Estimate>,
    /// Values used, per group (or one entry: rows or pairs).
    pub n: Vec<usize>,
    /// Values (or rows) left out as missing.
    pub missing: usize,
    pub checks: Vec<Check>,
}
