//! Univariate summary statistics, computed in double-double arithmetic so
//! that 9-digit data differing in the last place (NIST NumAcc4) keeps all
//! its digits.

use crate::FitError;
use crate::real::{Dd, Real};

/// Result of [`summarize`].
#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    /// Number of observations.
    pub n: usize,
    /// Arithmetic mean.
    pub mean: f64,
    /// Sample variance (denominator `n - 1`). `None` for `n < 2`.
    pub variance: Option<f64>,
    /// Sample standard deviation (denominator `n - 1`). `None` for `n < 2`.
    pub std_dev: Option<f64>,
    /// Lag-1 autocorrelation
    /// `sum_{i>=2} (y_i - m)(y_{i-1} - m) / sum (y_i - m)^2` (NIST definition).
    /// `None` for `n < 2` or constant data.
    pub autocorrelation_lag1: Option<f64>,
}

/// Mean, sample standard deviation and lag-1 autocorrelation of `data`.
///
/// Two passes in double-double arithmetic: the mean is accumulated exactly
/// enough that the deviations carry no cancellation error. Errors on empty
/// or non-finite input rather than returning NaN.
///
/// The data are `f64`, so each value carries its own rounding (half an ulp,
/// about 1e-9 absolute at 1e7). That sets the floor of what any program can
/// recover from nine-digit data differing in the last place; use
/// [`summarize_wide`] when the values are known more exactly.
pub fn summarize(data: &[f64]) -> Result<Summary, FitError> {
    let wide: Vec<[f64; 2]> = data.iter().map(|&v| [v, 0.0]).collect();
    summarize_wide(&wide)
}

/// [`summarize`] for values given as unevaluated sums `[hi, lo]` (about 32
/// digits), e.g. decimal text parsed without rounding to `f64`.
pub fn summarize_wide(data: &[[f64; 2]]) -> Result<Summary, FitError> {
    if data.is_empty() {
        return Err(FitError::EmptyData);
    }
    if data.iter().any(|v| !v[0].is_finite() || !v[1].is_finite()) {
        return Err(FitError::NonFiniteInput("data"));
    }
    let n = data.len();
    let nd = Dd::new(n as f64);
    let value = |v: &[f64; 2]| Dd { hi: v[0], lo: v[1] };
    let mut sum = Dd::zero();
    for v in data {
        sum = sum + value(v);
    }
    let mean = sum / nd;
    let dev: Vec<Dd> = data.iter().map(|v| value(v) - mean).collect();
    let mut ss = Dd::zero();
    for &d in &dev {
        ss = ss + d * d;
    }
    let (variance, std_dev) = if n >= 2 {
        let var = ss / Dd::new((n - 1) as f64);
        (Some(var.to_f64()), Some(var.sqrt().to_f64()))
    } else {
        (None, None)
    };
    let autocorrelation_lag1 = if n >= 2 && ss > Dd::zero() {
        let mut cross = Dd::zero();
        for i in 1..n {
            cross = cross + dev[i] * dev[i - 1];
        }
        Some((cross / ss).to_f64())
    } else {
        None
    };
    Ok(Summary {
        n,
        mean: mean.to_f64(),
        variance,
        std_dev,
        autocorrelation_lag1,
    })
}
