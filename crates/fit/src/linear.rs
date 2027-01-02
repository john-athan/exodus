//! Linear least squares (polynomial and general linear models) by
//! Householder QR with column pivoting.
//!
//! The columns are first scaled to unit length. The factorisation runs in
//! `f64`; if rounding could cost more than about 10 digits (estimated as
//! `eps * (cond + cond^2 tan(theta))`, theta the angle between `y` and the
//! column space) the whole solve is repeated in double-double arithmetic (about 32 digits),
//! so an ill-conditioned fit such as NIST Filip is answered correctly for the
//! data as given instead of with the digits the conditioning ate. A design
//! whose scaled condition number exceeds `1 / rank_tolerance` is reported as
//! rank deficient, never fitted.

use crate::qr::Qr;
use crate::real::{Dd, Real};
use crate::special::{t_quantile, t_two_sided_p};
use crate::{FitError, Matrix};

/// Arithmetic used for the solve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Precision {
    Double,
    DoubleDouble,
}

/// Options for [`linear_fit`] and [`polynomial_fit`].
#[derive(Clone, Debug)]
pub struct LinearOptions {
    /// Fit an intercept (a leading column of ones). For [`linear_fit`] it is
    /// added in front of the supplied columns, for [`polynomial_fit`] it is
    /// the `x^0` term. Default `true`.
    pub intercept: bool,
    /// Direct weights `w_i > 0` (minimise `sum w_i r_i^2`). `None` = unweighted.
    pub weights: Option<Vec<f64>>,
    /// Multiply the covariance by the reduced chi-square, as Origin does by
    /// default. With `false` the covariance is `(X' W X)^-1` as it stands,
    /// right when the weights are exactly `1/sigma^2`. Default `true`.
    pub scale_errors_by_reduced_chi2: bool,
    /// A column is dependent when its pivot falls below
    /// `rank_tolerance * pivot_1` after column scaling. Default `f64::EPSILON`:
    /// below that the data cannot tell the columns apart.
    pub rank_tolerance: f64,
    /// Two-sided confidence level of the intervals. Default 0.95.
    pub confidence_level: f64,
}

impl Default for LinearOptions {
    fn default() -> Self {
        LinearOptions {
            intercept: true,
            weights: None,
            scale_errors_by_reduced_chi2: true,
            rank_tolerance: f64::EPSILON,
            confidence_level: 0.95,
        }
    }
}

/// Result of a linear fit. Coefficient order: intercept first (if any), then
/// the supplied columns (or ascending powers).
#[derive(Clone, Debug)]
pub struct LinearFit {
    pub coefficients: Vec<f64>,
    /// `None` when the covariance scale is undefined (zero degrees of
    /// freedom with `scale_errors_by_reduced_chi2`).
    pub std_errors: Vec<Option<f64>>,
    pub covariance: Option<Matrix>,
    pub t_values: Vec<Option<f64>>,
    pub p_values: Vec<Option<f64>>,
    pub conf_int: Vec<Option<(f64, f64)>>,
    pub n_obs: usize,
    pub n_params: usize,
    /// `n_obs - n_params`.
    pub dof: usize,
    /// Numerical rank (always `n_params`: rank deficiency is an error).
    pub rank: usize,
    /// Residuals `y - X b`, unweighted.
    pub residuals: Vec<f64>,
    /// Weighted residual sum of squares.
    pub chi2: f64,
    /// `sqrt(chi2 / dof)`; this is NIST's "residual standard deviation".
    pub residual_std_dev: Option<f64>,
    /// `1 - chi2 / TSS`. TSS is centred on the (weighted) mean when there is
    /// an intercept and uncentred (`sum w y^2`) without one (NIST and R convention).
    pub r_squared: Option<f64>,
    pub adj_r_squared: Option<f64>,
    /// Estimated condition number of the column-scaled design matrix.
    pub condition_estimate: f64,
    /// True when `condition_estimate > 1e8`: the coefficients are right for
    /// the data as given, but rounding the data to `f64` (1e-16) can already
    /// move the 8th digit, so do not quote more digits than that.
    pub ill_conditioned: bool,
    pub precision: Precision,
}

/// General linear least squares `y ~ sum_j b_j * columns[j]`.
pub fn linear_fit(
    columns: &[&[f64]],
    y: &[f64],
    opts: &LinearOptions,
) -> Result<LinearFit, FitError> {
    let m = y.len();
    if m == 0 {
        return Err(FitError::EmptyData);
    }
    for c in columns {
        if c.len() != m {
            return Err(FitError::LengthMismatch {
                what: "column",
                expected: m,
                found: c.len(),
            });
        }
        if c.iter().any(|v| !v.is_finite()) {
            return Err(FitError::NonFiniteInput("column"));
        }
    }
    if y.iter().any(|v| !v.is_finite()) {
        return Err(FitError::NonFiniteInput("y"));
    }
    if let Some(w) = &opts.weights {
        if w.len() != m {
            return Err(FitError::LengthMismatch {
                what: "weights",
                expected: m,
                found: w.len(),
            });
        }
        if w.iter().any(|v| !(v.is_finite() && *v > 0.0)) {
            return Err(FitError::InvalidWeights(
                "weights must be finite and > 0".into(),
            ));
        }
    }
    let ones = vec![1.0; m];
    let mut cols: Vec<&[f64]> = Vec::with_capacity(columns.len() + 1);
    if opts.intercept {
        cols.push(&ones);
    }
    cols.extend_from_slice(columns);
    let n = cols.len();
    if n == 0 {
        return Err(FitError::InsufficientData {
            n_obs: m,
            n_free_params: 0,
        });
    }
    if m < n {
        return Err(FitError::InsufficientData {
            n_obs: m,
            n_free_params: n,
        });
    }

    let w = opts.weights.as_deref();
    // Double precision when it is safely conditioned. Anything else (a
    // rank failure in f64 included) is decided in double-double, which has
    // the headroom to tell "hard" from "dependent".
    let (sol, precision) = match solve::<f64>(&cols, y, w, opts) {
        Ok(s) if s.error_bound <= 1e-10 => (s, Precision::Double),
        _ => (solve::<Dd>(&cols, y, w, opts)?, Precision::DoubleDouble),
    };
    Ok(assemble(&cols, y, w, opts, sol, precision))
}

/// Polynomial least squares of the given degree: `b_0 + b_1 x + ... + b_d x^d`
/// (`b_0` dropped when `opts.intercept` is false).
pub fn polynomial_fit(
    x: &[f64],
    y: &[f64],
    degree: usize,
    opts: &LinearOptions,
) -> Result<LinearFit, FitError> {
    if x.len() != y.len() {
        return Err(FitError::LengthMismatch {
            what: "x",
            expected: y.len(),
            found: x.len(),
        });
    }
    // The intercept is the x^0 column, added by linear_fit.
    let powers: Vec<Vec<f64>> = (1..=degree)
        .map(|k| x.iter().map(|&v| v.powi(k as i32)).collect())
        .collect();
    let refs: Vec<&[f64]> = powers.iter().map(|v| v.as_slice()).collect();
    linear_fit(&refs, y, opts)
}

struct Solved {
    beta: Vec<Dd>,
    /// Unscaled `(X' W X)^-1`, row-major `n*n`, original column order.
    cov: Vec<f64>,
    rcond: f64,
    /// First-order relative error of the coefficients from rounding in this
    /// arithmetic: `eps * (cond + cond^2 * tan(theta))`.
    error_bound: f64,
}

fn solve<T: Real>(
    cols: &[&[f64]],
    y: &[f64],
    w: Option<&[f64]>,
    opts: &LinearOptions,
) -> Result<Solved, FitError> {
    let m = y.len();
    let n = cols.len();
    let sw: Option<Vec<T>> = w.map(|w| w.iter().map(|&v| T::from_f64(v).sqrt()).collect());
    let mut a = Vec::with_capacity(m * n);
    for c in cols {
        for i in 0..m {
            let v = T::from_f64(c[i]);
            a.push(match &sw {
                Some(s) => v * s[i],
                None => v,
            });
        }
    }
    let mut scale = vec![T::zero(); n];
    let mut zero_cols = Vec::new();
    for j in 0..n {
        let nj = crate::qr::norm2(&a[j * m..(j + 1) * m]);
        scale[j] = nj;
        if nj == T::zero() {
            zero_cols.push(j);
        } else {
            for i in 0..m {
                a[i + j * m] = a[i + j * m] / nj;
            }
        }
    }
    if !zero_cols.is_empty() {
        return Err(FitError::RankDeficient {
            rank: n - zero_cols.len(),
            n_params: n,
            dependent: zero_cols,
        });
    }
    let qr = Qr::factor(m, n, a);
    let rank = qr.rank(opts.rank_tolerance);
    if rank < n {
        let mut dep: Vec<usize> = qr.perm[rank..].to_vec();
        dep.sort_unstable();
        return Err(FitError::RankDeficient {
            rank,
            n_params: n,
            dependent: dep,
        });
    }
    let mut qty: Vec<T> = (0..m)
        .map(|i| match &sw {
            Some(s) => T::from_f64(y[i]) * s[i],
            None => T::from_f64(y[i]),
        })
        .collect();
    qr.apply_qt(&mut qty);
    let rho = crate::qr::norm2(&qty[n..]).to_f64();
    let proj = crate::qr::norm2(&qty[..n]).to_f64();
    let z = qr.solve_r(n, &qty);
    let mut beta = vec![Dd::new(0.0); n];
    for k in 0..n {
        let j = qr.perm[k];
        beta[j] = (z[k] / scale[j]).to_dd();
    }
    let c = qr.inv_rtr(n);
    let mut cov = vec![0.0; n * n];
    for p in 0..n {
        for q in 0..n {
            let (i, j) = (qr.perm[p], qr.perm[q]);
            cov[i * n + j] = (c[p * n + q] / (scale[i] * scale[j])).to_f64();
        }
    }
    let rcond = qr.rcond();
    let cond = 1.0 / rcond;
    let tan_theta = if proj > 0.0 {
        rho / proj
    } else {
        f64::INFINITY
    };
    let error_bound = T::EPS * (cond + cond * cond * tan_theta);
    Ok(Solved {
        beta,
        cov,
        rcond,
        error_bound,
    })
}

fn assemble(
    cols: &[&[f64]],
    y: &[f64],
    w: Option<&[f64]>,
    opts: &LinearOptions,
    sol: Solved,
    precision: Precision,
) -> LinearFit {
    let m = y.len();
    let n = cols.len();
    let wi = |i: usize| w.map_or(1.0, |w| w[i]);
    // Residuals and sums in double-double from the double-double coefficients.
    let mut residuals = Vec::with_capacity(m);
    let mut chi2 = Dd::new(0.0);
    let mut sw = Dd::new(0.0);
    let mut swy = Dd::new(0.0);
    for i in 0..m {
        let mut fit = Dd::new(0.0);
        for j in 0..n {
            fit = fit + Dd::new(cols[j][i]) * sol.beta[j];
        }
        let r = Dd::new(y[i]) - fit;
        residuals.push(r.to_f64());
        chi2 = chi2 + Dd::new(wi(i)) * r * r;
        sw = sw + Dd::new(wi(i));
        swy = swy + Dd::new(wi(i)) * Dd::new(y[i]);
    }
    let tss = if opts.intercept {
        let mean = swy / sw;
        let mut t = Dd::new(0.0);
        for i in 0..m {
            let d = Dd::new(y[i]) - mean;
            t = t + Dd::new(wi(i)) * d * d;
        }
        t
    } else {
        let mut t = Dd::new(0.0);
        for i in 0..m {
            t = t + Dd::new(wi(i)) * Dd::new(y[i]) * Dd::new(y[i]);
        }
        t
    };
    let dof = m - n;
    let chi2f = chi2.to_f64();
    let reduced = (dof > 0).then_some(chi2f / dof as f64);
    let r_squared = (tss > Dd::new(0.0)).then(|| (Dd::new(1.0) - chi2 / tss).to_f64());
    let df_total = if opts.intercept { m - 1 } else { m };
    let adj_r_squared = match (r_squared, dof > 0, tss > Dd::new(0.0)) {
        (Some(_), true, true) => Some(
            (Dd::new(1.0) - (chi2 / Dd::new(dof as f64)) / (tss / Dd::new(df_total as f64)))
                .to_f64(),
        ),
        _ => None,
    };
    let scale = if opts.scale_errors_by_reduced_chi2 {
        reduced
    } else {
        Some(1.0)
    };
    let coefficients: Vec<f64> = sol.beta.iter().map(|b| b.to_f64()).collect();
    let mut std_errors = vec![None; n];
    let mut covariance = None;
    if let Some(s) = scale {
        let data: Vec<f64> = sol.cov.iter().map(|c| c * s).collect();
        for j in 0..n {
            std_errors[j] = Some(data[j * n + j].sqrt());
        }
        covariance = Some(Matrix {
            n_rows: n,
            n_cols: n,
            data,
        });
    }
    let mut t_values = vec![None; n];
    let mut p_values = vec![None; n];
    let mut conf_int = vec![None; n];
    if dof > 0 {
        let tq = t_quantile(0.5 + 0.5 * opts.confidence_level, dof as f64);
        for j in 0..n {
            if let Some(se) = std_errors[j] {
                conf_int[j] = Some((coefficients[j] - tq * se, coefficients[j] + tq * se));
                if se > 0.0 {
                    let t = coefficients[j] / se;
                    t_values[j] = Some(t);
                    p_values[j] = Some(t_two_sided_p(t, dof as f64));
                }
            }
        }
    }
    let cond = 1.0 / sol.rcond;
    LinearFit {
        coefficients,
        std_errors,
        covariance,
        t_values,
        p_values,
        conf_int,
        n_obs: m,
        n_params: n,
        dof,
        rank: n,
        residuals,
        chi2: chi2f,
        residual_std_dev: reduced.map(f64::sqrt),
        r_squared,
        adj_r_squared,
        condition_estimate: cond,
        ill_conditioned: cond > 1e8,
        precision,
    }
}
