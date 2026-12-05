//! Model, data, parameter and weighting types of the nonlinear fit.

use crate::FitError;

/// A model `y = f(x, p)`. `x` is the row of independent variables of one
/// observation (length 1 for the usual single-x curve).
///
/// Any `Fn(&[f64], &[f64]) -> f64` is a `Model` without an analytic
/// Jacobian. Implement the trait (or use [`AnalyticModel`]) to supply one.
pub trait Model {
    /// Predicted `y` at `x` for parameters `p`.
    fn eval(&self, x: &[f64], p: &[f64]) -> f64;

    /// Partial derivatives `df/dp_j` at `x` into `out` (`out.len() == p.len()`).
    /// Return `false` (the default) if no analytic Jacobian is available;
    /// the fit then uses central differences.
    fn jacobian(&self, _x: &[f64], _p: &[f64], _out: &mut [f64]) -> bool {
        false
    }
}

impl<F: Fn(&[f64], &[f64]) -> f64> Model for F {
    fn eval(&self, x: &[f64], p: &[f64]) -> f64 {
        self(x, p)
    }
}

/// A model with an analytic Jacobian built from two closures.
pub struct AnalyticModel<F, J> {
    pub f: F,
    pub jac: J,
}

impl<F, J> Model for AnalyticModel<F, J>
where
    F: Fn(&[f64], &[f64]) -> f64,
    J: Fn(&[f64], &[f64], &mut [f64]),
{
    fn eval(&self, x: &[f64], p: &[f64]) -> f64 {
        (self.f)(x, p)
    }
    fn jacobian(&self, x: &[f64], p: &[f64], out: &mut [f64]) -> bool {
        (self.jac)(x, p, out);
        true
    }
}

/// Observations: `n` rows of `n_x` independent variables and one response.
#[derive(Clone, Debug)]
pub struct Data {
    /// Row-major, `y.len() * n_x` values.
    pub x: Vec<f64>,
    pub n_x: usize,
    pub y: Vec<f64>,
}

impl Data {
    /// One independent variable.
    pub fn new(x: Vec<f64>, y: Vec<f64>) -> Data {
        Data { x, n_x: 1, y }
    }

    /// `n_x` independent variables, `x` row-major.
    pub fn multi(x: Vec<f64>, n_x: usize, y: Vec<f64>) -> Data {
        Data { x, n_x, y }
    }

    pub fn len(&self) -> usize {
        self.y.len()
    }

    pub fn is_empty(&self) -> bool {
        self.y.is_empty()
    }

    pub(crate) fn row(&self, i: usize) -> &[f64] {
        &self.x[i * self.n_x..(i + 1) * self.n_x]
    }

    pub(crate) fn validate(&self) -> Result<(), FitError> {
        if self.y.is_empty() {
            return Err(FitError::EmptyData);
        }
        if self.n_x == 0 || self.x.len() != self.y.len() * self.n_x {
            return Err(FitError::LengthMismatch {
                what: "x",
                expected: self.y.len() * self.n_x,
                found: self.x.len(),
            });
        }
        if self.x.iter().any(|v| is_origin_missing(*v)) {
            return Err(FitError::MissingInput("x"));
        }
        if self.y.iter().any(|v| is_origin_missing(*v)) {
            return Err(FitError::MissingInput("y"));
        }
        if self.x.iter().any(|v| !v.is_finite()) {
            return Err(FitError::NonFiniteInput("x"));
        }
        if self.y.iter().any(|v| !v.is_finite()) {
            return Err(FitError::NonFiniteInput("y"));
        }
        Ok(())
    }
}

/// Origin's missing value, compared bitwise. The fit crate depends on nothing, so the
/// constant is repeated here; a test pins it to the bits of `-1.23456789e-300`.
const ORIGIN_MISSING_BITS: u64 = 0x81AA_74FE_1C13_2C0E;

fn is_origin_missing(v: f64) -> bool {
    v.to_bits() == ORIGIN_MISSING_BITS
}

/// One model parameter: start value, bounds, fixed flag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Param {
    pub init: f64,
    pub lower: f64,
    pub upper: f64,
    /// A fixed parameter keeps `init`, takes no part in the fit, costs no
    /// degree of freedom and has no standard error.
    pub fixed: bool,
}

impl Param {
    /// Free, unbounded.
    pub fn new(init: f64) -> Param {
        Param {
            init,
            lower: f64::NEG_INFINITY,
            upper: f64::INFINITY,
            fixed: false,
        }
    }

    pub fn fixed(value: f64) -> Param {
        Param {
            fixed: true,
            ..Param::new(value)
        }
    }

    pub fn bounded(init: f64, lower: f64, upper: f64) -> Param {
        Param {
            init,
            lower,
            upper,
            fixed: false,
        }
    }

    pub fn with_lower(mut self, lower: f64) -> Param {
        self.lower = lower;
        self
    }

    pub fn with_upper(mut self, upper: f64) -> Param {
        self.upper = upper;
        self
    }

    pub(crate) fn validate(&self, index: usize) -> Result<(), FitError> {
        if self.lower.is_nan() || self.upper.is_nan() || self.lower > self.upper {
            return Err(FitError::InvalidBounds { param: index });
        }
        if !self.init.is_finite() || self.init < self.lower || self.init > self.upper {
            return Err(FitError::InitialOutOfBounds { param: index });
        }
        Ok(())
    }
}

/// Weighting of the residuals, named after Origin's. The fit minimises
/// `chi2 = sum w_i (y_i - f_i)^2`.
#[derive(Clone, Debug, PartialEq)]
pub enum Weighting {
    /// `w = 1`.
    None,
    /// `w = 1 / sigma^2`, with `sigma` from an error column (all `> 0`).
    Instrumental(Vec<f64>),
    /// `w = 1 / y` (all `y > 0`).
    Statistical,
    /// The weights themselves (all `> 0`).
    Direct(Vec<f64>),
}

impl Weighting {
    /// `sqrt(w_i)` for each observation.
    pub(crate) fn sqrt_weights(&self, y: &[f64]) -> Result<Vec<f64>, FitError> {
        let check = |v: &[f64], what: &'static str| -> Result<(), FitError> {
            if v.len() != y.len() {
                return Err(FitError::LengthMismatch {
                    what,
                    expected: y.len(),
                    found: v.len(),
                });
            }
            if v.iter().any(|s| !(s.is_finite() && *s > 0.0)) {
                return Err(FitError::InvalidWeights(format!(
                    "{what} must be finite and > 0"
                )));
            }
            Ok(())
        };
        match self {
            Weighting::None => Ok(vec![1.0; y.len()]),
            Weighting::Instrumental(sigma) => {
                check(sigma, "sigma")?;
                Ok(sigma.iter().map(|s| 1.0 / s).collect())
            }
            Weighting::Statistical => {
                if y.iter().any(|v| v.is_nan() || *v <= 0.0) {
                    return Err(FitError::InvalidWeights(
                        "statistical weighting needs y > 0".into(),
                    ));
                }
                Ok(y.iter().map(|v| 1.0 / v.sqrt()).collect())
            }
            Weighting::Direct(w) => {
                check(w, "weights")?;
                Ok(w.iter().map(|v| v.sqrt()).collect())
            }
        }
    }
}

/// Why the fit stopped. Only the `Converged*` variants mean success.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Termination {
    /// Relative reduction of chi-square (actual and predicted) below `ftol`,
    /// at a stationary point.
    ConvergedChi2,
    /// Trust-region size (step) below `xtol` relative to the parameters, at
    /// a stationary point.
    ConvergedParameters,
    /// Both of the above.
    ConvergedChi2AndParameters,
    /// The residual is orthogonal to every free Jacobian column to within
    /// `gtol` (also: every free parameter is pinned at a bound by the gradient).
    ConvergedGradient,
    /// The data are fit exactly: the residual is within rounding noise of the
    /// data (`|r|` below about `1e4 * eps * |y|`) and the Jacobian has full
    /// rank. The parameters are right and this counts as converged, but
    /// stationarity cannot be checked at that scale and `chi2`,
    /// `reduced_chi2`, `residual_std_dev` and `r_squared` reflect rounding
    /// noise. No standard errors, covariance, t-values, p-values or
    /// confidence intervals are reported (see `FitReport::errors_withheld`).
    NoiseFloor,
    /// The iteration budget ran out.
    MaxIterations,
    /// The Jacobian at the final point is rank deficient (a parameter has no
    /// effect or is a combination of others): the fit is not determined and
    /// no errors are reported.
    SingularJacobian,
    /// The model or its Jacobian returned NaN or infinity at the start
    /// point or Jacobian evaluation.
    NonFiniteValues,
    /// No further progress is possible: the tolerances ask for more than
    /// machine precision, or the step collapsed away from a stationary point.
    Stalled,
}

impl Termination {
    /// True for a genuine convergence criterion, or an exact fit at the
    /// rounding noise floor ([`Termination::NoiseFloor`]).
    pub fn is_converged(self) -> bool {
        matches!(
            self,
            Termination::ConvergedChi2
                | Termination::ConvergedParameters
                | Termination::ConvergedChi2AndParameters
                | Termination::ConvergedGradient
                | Termination::NoiseFloor
        )
    }
}

/// Status of each parameter in a report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamState {
    Free,
    Fixed,
    AtLowerBound,
    AtUpperBound,
}

/// Settings of the Levenberg-Marquardt fit.
#[derive(Clone, Debug)]
pub struct FitSettings {
    /// Scale the parameter covariance by the reduced chi-square (Origin's
    /// default). With `true`, `cov = s^2 (J'WJ)^-1`, `s^2 = chi2 / dof`: the
    /// standard errors, t-values, p-values and confidence intervals then do
    /// not depend on the absolute size of the weights or error column, only
    /// on their relative sizes, and the fit's own scatter sets the error bars.
    /// With `false`, `cov = (J'WJ)^-1`: the weights are taken as exact
    /// (`Instrumental` sigma are true standard deviations) and the errors
    /// come from them alone; with `Weighting::None` that means `sigma = 1`.
    /// The parameters, chi-square, reduced chi-square and R-squared never
    /// change with this switch. t-values and p-values always use Student's t
    /// with `dof` degrees of freedom, as Origin does.
    pub scale_errors_by_reduced_chi2: bool,
    /// Outer iteration limit (Jacobian evaluations). Default 500.
    pub max_iterations: usize,
    /// Relative chi-square tolerance. Default 1e-14.
    pub ftol: f64,
    /// Relative step tolerance. Default 1e-14.
    pub xtol: f64,
    /// Orthogonality (cosine) tolerance. Default 1e-12.
    pub gtol: f64,
    /// Initial trust-region radius as a multiple of `|D x|`. Default 100.
    pub initial_step_factor: f64,
    /// Relative step of the central differences (`h = step * |p|`, `step`
    /// itself for `p = 0`). Default 1e-4 with Richardson extrapolation
    /// (error `O(h^4)`).
    pub fd_rel_step: f64,
    /// Extrapolate the central differences once (two differences, four
    /// model evaluations per parameter). Default `true`.
    pub fd_richardson: bool,
    /// A step or chi-square convergence is only accepted as success when the
    /// gradient cosine is below this. Default 1e-5.
    pub stationarity_tol: f64,
    /// Jacobian rank test: smallest/largest pivot of the column-scaled
    /// Jacobian below this means singular. Default 1e-12.
    pub singular_rcond: f64,
    /// Compare an analytic Jacobian against finite differences at the start
    /// and refuse a gross mismatch. Default `true`.
    pub check_jacobian: bool,
    /// Two-sided confidence level of the intervals. Default 0.95.
    pub confidence_level: f64,
}

impl Default for FitSettings {
    fn default() -> Self {
        FitSettings {
            scale_errors_by_reduced_chi2: true,
            max_iterations: 500,
            ftol: 1e-15,
            xtol: 1e-14,
            gtol: 1e-12,
            initial_step_factor: 100.0,
            fd_rel_step: 1e-4,
            fd_richardson: true,
            stationarity_tol: 1e-5,
            singular_rcond: 1e-12,
            check_jacobian: true,
            confidence_level: 0.95,
        }
    }
}
