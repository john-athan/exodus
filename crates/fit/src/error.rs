use std::fmt;

/// Why a fit could not even be attempted, or why a linear fit has no
/// trustworthy answer. Failures *during* a nonlinear fit are not errors:
/// they come back inside the report as a [`crate::Termination`].
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum FitError {
    /// No observations.
    EmptyData,
    /// Two inputs that must have the same length do not.
    LengthMismatch {
        what: &'static str,
        expected: usize,
        found: usize,
    },
    /// A NaN or infinity in the named input.
    NonFiniteInput(&'static str),
    /// Origin's missing value (`-1.23456789e-300`) in the named input: it is finite, so
    /// without this check an empty cell would count as a measurement of almost zero.
    MissingInput(&'static str),
    /// Fewer observations than fitted parameters.
    InsufficientData { n_obs: usize, n_free_params: usize },
    /// Weights or error values that cannot be used (non-positive, NaN, or
    /// `Statistical` weighting with `y <= 0`).
    InvalidWeights(String),
    /// `lower > upper` or NaN bound for the parameter at this index.
    InvalidBounds { param: usize },
    /// The starting value lies outside its bounds or is not finite.
    InitialOutOfBounds { param: usize },
    /// The analytic Jacobian disagrees with finite differences at the
    /// starting point for the parameter at this index.
    InvalidJacobian { param: usize },
    /// Parameter bookkeeping of a global fit is inconsistent.
    InvalidMapping(String),
    /// The design matrix does not have full column rank. `rank` is the
    /// numerical rank, `dependent` the columns found to depend on others.
    RankDeficient {
        rank: usize,
        n_params: usize,
        dependent: Vec<usize>,
    },
}

impl fmt::Display for FitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FitError::EmptyData => write!(f, "no data"),
            FitError::LengthMismatch {
                what,
                expected,
                found,
            } => {
                write!(f, "{what}: expected length {expected}, found {found}")
            }
            FitError::NonFiniteInput(what) => write!(f, "{what} contains NaN or infinity"),
            FitError::MissingInput(what) => write!(
                f,
                "{what} contains a missing value; leave empty cells out before fitting"
            ),
            FitError::InsufficientData {
                n_obs,
                n_free_params,
            } => {
                write!(
                    f,
                    "{n_obs} observations cannot determine {n_free_params} parameters"
                )
            }
            FitError::InvalidWeights(why) => write!(f, "invalid weights: {why}"),
            FitError::InvalidBounds { param } => write!(f, "invalid bounds for parameter {param}"),
            FitError::InitialOutOfBounds { param } => {
                write!(
                    f,
                    "initial value of parameter {param} is outside its bounds"
                )
            }
            FitError::InvalidJacobian { param } => {
                write!(
                    f,
                    "analytic Jacobian of parameter {param} disagrees with finite differences"
                )
            }
            FitError::InvalidMapping(why) => write!(f, "invalid parameter mapping: {why}"),
            FitError::RankDeficient {
                rank,
                n_params,
                dependent,
            } => write!(
                f,
                "design matrix has rank {rank} for {n_params} parameters (dependent columns {dependent:?})"
            ),
        }
    }
}

impl std::error::Error for FitError {}

/// Dense row-major matrix, used for covariance and correlation. Entries of
/// parameters without a valid standard error (fixed, at a bound) are NaN.
#[derive(Clone, Debug, PartialEq)]
pub struct Matrix {
    pub n_rows: usize,
    pub n_cols: usize,
    pub data: Vec<f64>,
}

impl Matrix {
    pub fn get(&self, i: usize, j: usize) -> f64 {
        self.data[i * self.n_cols + j]
    }
}
