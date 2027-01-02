//! The public nonlinear fit: [`fit`], [`fit_global`] and [`FitReport`].

use crate::lm::{self, LmConfig, Problem};
use crate::qr::{Qr, norm2};
use crate::special::{t_quantile, t_two_sided_p};
use crate::{
    Data, FitError, FitSettings, Matrix, Model, Param, ParamState, Termination, Weighting,
};

/// Everything a fit reports. Quantities that are undefined for a parameter
/// (fixed, at a bound) or for the whole fit (no degrees of freedom, singular
/// Jacobian) are `None`, covariance and correlation rows and columns of such
/// parameters are NaN. Never zero.
#[derive(Clone, Debug)]
pub struct FitReport {
    /// Final parameter values (fixed ones unchanged).
    pub params: Vec<f64>,
    pub state: Vec<ParamState>,
    pub std_errors: Vec<Option<f64>>,
    /// Parameter covariance (see [`FitSettings::scale_errors_by_reduced_chi2`]).
    pub covariance: Option<Matrix>,
    pub correlation: Option<Matrix>,
    pub t_values: Vec<Option<f64>>,
    /// Two-sided p-values of `H0: parameter = 0`, Student's t with `dof`.
    pub p_values: Vec<Option<f64>>,
    /// Confidence interval at `FitSettings::confidence_level` (default 95 %).
    pub conf_int: Vec<Option<(f64, f64)>>,
    pub n_obs: usize,
    /// Number of fitted (non-fixed) parameters, bound-pinned ones included.
    pub n_fitted: usize,
    /// `n_obs - n_fitted`.
    pub dof: usize,
    /// `sum w_i (y_i - f_i)^2` (the weighted residual sum of squares).
    pub chi2: f64,
    /// `chi2 / dof`, `None` without degrees of freedom.
    pub reduced_chi2: Option<f64>,
    /// `sqrt(reduced_chi2)`: NIST's "residual standard deviation" when unweighted.
    pub residual_std_dev: Option<f64>,
    /// Plain `sum (y_i - f_i)^2`, ignoring weights.
    pub rss: f64,
    /// `1 - chi2 / TSS` with the weighted total sum of squares about the
    /// weighted mean (Origin's definition). `None` for global fits and when
    /// the data have no variance.
    pub r_squared: Option<f64>,
    /// `1 - (chi2 / dof) / (TSS / (n - 1))`.
    pub adj_r_squared: Option<f64>,
    /// `y_i - f_i`, unweighted.
    pub residuals: Vec<f64>,
    pub iterations: usize,
    /// Residual-vector evaluations (finite-difference ones not counted).
    pub evaluations: usize,
    pub termination: Termination,
    /// True only for a genuine convergence criterion
    /// ([`Termination::is_converged`]). Read it before using any number here.
    pub converged: bool,
    /// `Some(Termination::NoiseFloor)` when the errors above are `None` on
    /// purpose: the residual is at the rounding noise floor of the data, so
    /// any error estimate would be noise (with a residual of exactly zero,
    /// a scaled error would be exactly 0). This holds for every path,
    /// fixed and bound-pinned parameters and global fits included, and
    /// whatever the termination. The UI can say "exact fit: no error estimates".
    pub errors_withheld: Option<Termination>,
}

struct DataProblem<'a> {
    model: &'a dyn Model,
    data: &'a Data,
    sw: &'a [f64],
    n_par: usize,
}

impl Problem for DataProblem<'_> {
    fn n_res(&self) -> usize {
        self.data.len()
    }
    fn n_par(&self) -> usize {
        self.n_par
    }
    fn residuals(&self, p: &[f64], out: &mut [f64]) {
        for i in 0..self.data.len() {
            out[i] = self.sw[i] * (self.data.y[i] - self.model.eval(self.data.row(i), p));
        }
    }
    fn jacobian(&self, p: &[f64], out: &mut [f64]) -> bool {
        let m = self.data.len();
        let mut buf = vec![0.0; self.n_par];
        for i in 0..m {
            if !self.model.jacobian(self.data.row(i), p, &mut buf) {
                return false;
            }
            for (j, b) in buf.iter().enumerate() {
                out[j * m + i] = -self.sw[i] * b;
            }
        }
        true
    }
}

fn has_analytic(model: &dyn Model, data: &Data, p: &[f64]) -> bool {
    let mut buf = vec![0.0; p.len()];
    model.jacobian(data.row(0), p, &mut buf)
}

fn weighted_tss(y: &[f64], sw: &[f64]) -> Option<f64> {
    let sum_w: f64 = sw.iter().map(|s| s * s).sum();
    let mean = y.iter().zip(sw).map(|(y, s)| s * s * y).sum::<f64>() / sum_w;
    let tss: f64 = y
        .iter()
        .zip(sw)
        .map(|(y, s)| s * s * (y - mean) * (y - mean))
        .sum();
    (tss > 0.0).then_some(tss)
}

/// Fit `model` to `data` by Levenberg-Marquardt.
///
/// `params` gives start values, bounds and fixed flags; the model sees the
/// full parameter vector in that order. Invalid input is an `Err`; any
/// trouble during the iteration is reported in the result: check
/// [`FitReport::converged`] and [`FitReport::termination`].
pub fn fit<M: Model>(
    model: &M,
    data: &Data,
    params: &[Param],
    weighting: &Weighting,
    settings: &FitSettings,
) -> Result<FitReport, FitError> {
    data.validate()?;
    let sw = weighting.sqrt_weights(&data.y)?;
    let x0: Vec<f64> = params.iter().map(|p| p.init).collect();
    let problem = DataProblem {
        model,
        data,
        sw: &sw,
        n_par: params.len(),
    };
    let analytic = has_analytic(model, data, &x0);
    let tss = weighted_tss(&data.y, &sw);
    run_fit(
        &problem,
        analytic,
        params,
        &Obs {
            y: &data.y,
            sw: &sw,
            tss,
            single: true,
        },
        settings,
    )
}

/// What `run_fit` needs to know about the observations.
#[derive(Clone, Copy)]
struct Obs<'a> {
    y: &'a [f64],
    /// `sqrt(w_i)`.
    sw: &'a [f64],
    /// Weighted total sum of squares, `None` if undefined or not wanted.
    tss: Option<f64>,
    /// One dataset (R-squared is reported) rather than a global fit.
    single: bool,
}

fn run_fit(
    problem: &dyn Problem,
    analytic: bool,
    params: &[Param],
    obs: &Obs,
    s: &FitSettings,
) -> Result<FitReport, FitError> {
    let Obs { y, sw, tss, single } = *obs;
    let m = problem.n_res();
    let yw: Vec<f64> = y.iter().zip(sw).map(|(y, s)| y * s).collect();
    let yw_norm = norm2(&yw);
    let n = params.len();
    for (i, p) in params.iter().enumerate() {
        p.validate(i)?;
    }
    let free: Vec<usize> = (0..n).filter(|&j| !params[j].fixed).collect();
    let n_fitted = free.len();
    if n_fitted == 0 || m < n_fitted {
        return Err(FitError::InsufficientData {
            n_obs: m,
            n_free_params: n_fitted,
        });
    }
    let lower: Vec<f64> = params
        .iter()
        .map(|p| if p.fixed { p.init } else { p.lower })
        .collect();
    let upper: Vec<f64> = params
        .iter()
        .map(|p| if p.fixed { p.init } else { p.upper })
        .collect();
    let cfg = LmConfig {
        lower: &lower,
        upper: &upper,
        free: &free,
        ftol: s.ftol,
        xtol: s.xtol,
        gtol: s.gtol,
        max_iterations: s.max_iterations,
        step_factor: s.initial_step_factor,
        fd_rel_step: s.fd_rel_step,
        fd_richardson: s.fd_richardson,
        data_norm: yw_norm,
        stationarity_tol: s.stationarity_tol,
        singular_rcond: s.singular_rcond,
    };
    let x0: Vec<f64> = params.iter().map(|p| p.init).collect();
    if analytic && s.check_jacobian {
        check_jacobian(problem, &x0, &cfg)?;
    }
    let out = lm::lm(problem, &x0, &cfg, analytic);

    let x = &out.x;
    let state: Vec<ParamState> = (0..n)
        .map(|j| {
            if params[j].fixed {
                ParamState::Fixed
            } else if x[j] <= lower[j] {
                ParamState::AtLowerBound
            } else if x[j] >= upper[j] {
                ParamState::AtUpperBound
            } else {
                ParamState::Free
            }
        })
        .collect();
    let dof = m - n_fitted;
    let chi2: f64 = out.fvec.iter().map(|v| v * v).sum();
    let reduced = (dof > 0).then_some(chi2 / dof as f64);
    let residuals: Vec<f64> = out.fvec.iter().zip(sw).map(|(r, s)| r / s).collect();
    let rss: f64 = residuals.iter().map(|r| r * r).sum();
    let r_squared = if single {
        tss.map(|t| 1.0 - chi2 / t)
    } else {
        None
    };
    let adj_r_squared = match (single, tss, reduced) {
        (true, Some(t), Some(red)) if m > 1 => Some(1.0 - red / (t / (m - 1) as f64)),
        _ => None,
    };

    // Covariance over the parameters that are free and not pinned at a bound.
    let cols: Vec<usize> = (0..n).filter(|&j| state[j] == ParamState::Free).collect();
    let nc = cols.len();
    let mut std_errors = vec![None; n];
    let mut covariance = None;
    let mut correlation = None;
    let mut t_values = vec![None; n];
    let mut p_values = vec![None; n];
    let mut conf_int = vec![None; n];
    let scale = if s.scale_errors_by_reduced_chi2 {
        reduced
    } else {
        Some(1.0)
    };
    // One rule for every path: a residual at the noise floor gets no errors,
    // whatever stopped the iteration (a criterion, the budget, a stall).
    let withheld =
        out.termination == Termination::NoiseFloor || lm::at_noise_floor(&out.fvec, yw_norm);
    let rank_ok =
        !withheld && nc > 0 && m >= nc && lm::full_rank(&out.jac, m, &cols, s.singular_rcond);
    if let (true, Some(scale)) = (rank_ok, scale) {
        let mut a = Vec::with_capacity(m * nc);
        let mut cn = Vec::with_capacity(nc);
        for &j in &cols {
            let col = &out.jac[j * m..(j + 1) * m];
            let c = norm2(col);
            cn.push(c);
            a.extend(col.iter().map(|v| v / c));
        }
        let qr = Qr::factor(m, nc, a);
        let c = qr.inv_rtr(nc);
        let mut cov = vec![f64::NAN; n * n];
        for p in 0..nc {
            for q in 0..nc {
                let (i, j) = (qr.perm[p], qr.perm[q]);
                cov[cols[i] * n + cols[j]] = c[p * nc + q] / (cn[i] * cn[j]) * scale;
            }
        }
        let mut cor = vec![f64::NAN; n * n];
        for &i in &cols {
            for &j in &cols {
                cor[i * n + j] = cov[i * n + j] / (cov[i * n + i] * cov[j * n + j]).sqrt();
            }
            std_errors[i] = Some(cov[i * n + i].sqrt());
        }
        covariance = Some(Matrix {
            n_rows: n,
            n_cols: n,
            data: cov,
        });
        correlation = Some(Matrix {
            n_rows: n,
            n_cols: n,
            data: cor,
        });
        if dof > 0 {
            let tq = t_quantile(0.5 + 0.5 * s.confidence_level, dof as f64);
            for &j in &cols {
                if let Some(se) = std_errors[j] {
                    conf_int[j] = Some((x[j] - tq * se, x[j] + tq * se));
                    if se > 0.0 {
                        let t = x[j] / se;
                        t_values[j] = Some(t);
                        p_values[j] = Some(t_two_sided_p(t, dof as f64));
                    }
                }
            }
        }
    }
    let termination = out.termination;
    Ok(FitReport {
        params: out.x,
        state,
        std_errors,
        covariance,
        correlation,
        t_values,
        p_values,
        conf_int,
        n_obs: m,
        n_fitted,
        dof,
        chi2,
        reduced_chi2: reduced,
        residual_std_dev: reduced.map(f64::sqrt),
        rss,
        r_squared,
        adj_r_squared,
        residuals,
        iterations: out.iterations,
        evaluations: out.evaluations,
        termination,
        converged: termination.is_converged(),
        errors_withheld: withheld.then_some(Termination::NoiseFloor),
    })
}

/// Refuse an analytic Jacobian that central differences show to be wrong.
///
/// A column is compared at the regular step first. A mismatch there is not
/// yet proof: a feature narrower than the step (a peak of width 1e-7 at
/// `xc = 437`, where the step is 1e-4 * 437) makes the differences miss what
/// the analytic slope sees. So the step of that parameter shrinks by decades
/// down to [`CHECK_FLOOR`] relative to the parameter's magnitude, and the
/// column passes if any step agrees. It is refused only when no step does: a
/// wrong slope (a sign error, a parameter the model ignores, so a difference
/// of exactly zero) disagrees at every step.
fn check_jacobian(problem: &dyn Problem, x0: &[f64], cfg: &LmConfig) -> Result<(), FitError> {
    let m = problem.n_res();
    let n = problem.n_par();
    let mut ana = vec![0.0; m * n];
    let mut f0 = vec![0.0; m];
    problem.residuals(x0, &mut f0);
    if !problem.jacobian(x0, &mut ana) || ana.iter().any(|v| !v.is_finite()) {
        return Ok(()); // non-finite values are reported by the fit itself
    }
    let floor = 1e-8 * (norm2(&f0) + 1.0);
    let mut fd = lm::FdScratch::new(x0, m);
    let mut d = vec![0.0; m];
    for &j in cfg.free {
        let a = &ana[j * m..(j + 1) * m];
        let agrees = |d: &[f64]| {
            let diff: Vec<f64> = a.iter().zip(d).map(|(a, b)| a - b).collect();
            norm2(&diff) <= 1e-3 * norm2(a).max(norm2(d)) + floor
        };
        let h0 = lm::fd_step(x0[j], cfg.fd_rel_step);
        let smallest = lm::fd_step(x0[j], CHECK_FLOOR);
        let mut h = h0;
        let mut ok = false;
        let mut any_finite = false;
        while h >= smallest && !ok {
            d.iter_mut().for_each(|v| *v = 0.0);
            if fd.column(problem, x0, j, h, cfg, &mut d) {
                any_finite = true;
                ok = agrees(&d);
            }
            h *= 0.1;
        }
        // Differences that are never finite prove nothing either way.
        if !ok && any_finite {
            return Err(FitError::InvalidJacobian { param: j });
        }
    }
    Ok(())
}

/// Smallest relative step of the Jacobian check: about a thousand units in the
/// last place of the parameter, where central differences still carry
/// several digits of a slope.
const CHECK_FLOOR: f64 = 1e3 * f64::EPSILON;

/// One dataset of a global fit.
pub struct GlobalDataset<'a> {
    pub model: &'a dyn Model,
    pub data: Data,
    pub weighting: Weighting,
    /// `param_map[k]` is the index in the global parameter list of the
    /// model's `k`-th parameter. Sharing a parameter between datasets means
    /// giving it the same global index in both maps. The model of this
    /// dataset sees `param_map.len()` parameters.
    pub param_map: Vec<usize>,
}

/// Per-dataset statistics of a global fit.
#[derive(Clone, Debug)]
pub struct DatasetStats {
    pub n_obs: usize,
    pub chi2: f64,
    pub rss: f64,
    pub r_squared: Option<f64>,
}

/// Result of [`fit_global`]: one joint report plus per-dataset statistics.
#[derive(Clone, Debug)]
pub struct GlobalFitReport {
    /// Joint fit: `n_obs`, `chi2`, `dof` are totals; `residuals` are the
    /// datasets' residuals concatenated in order; `r_squared` is `None`.
    pub fit: FitReport,
    pub datasets: Vec<DatasetStats>,
}

struct GlobalProblem<'a> {
    sets: &'a [GlobalDataset<'a>],
    sw: Vec<Vec<f64>>,
    offsets: Vec<usize>,
    m: usize,
    n_par: usize,
}

impl Problem for GlobalProblem<'_> {
    fn n_res(&self) -> usize {
        self.m
    }
    fn n_par(&self) -> usize {
        self.n_par
    }
    fn residuals(&self, p: &[f64], out: &mut [f64]) {
        for (d, set) in self.sets.iter().enumerate() {
            let local: Vec<f64> = set.param_map.iter().map(|&g| p[g]).collect();
            for i in 0..set.data.len() {
                out[self.offsets[d] + i] =
                    self.sw[d][i] * (set.data.y[i] - set.model.eval(set.data.row(i), &local));
            }
        }
    }
    fn jacobian(&self, p: &[f64], out: &mut [f64]) -> bool {
        for (d, set) in self.sets.iter().enumerate() {
            let local: Vec<f64> = set.param_map.iter().map(|&g| p[g]).collect();
            let mut buf = vec![0.0; local.len()];
            for i in 0..set.data.len() {
                if !set.model.jacobian(set.data.row(i), &local, &mut buf) {
                    return false;
                }
                for (k, &g) in set.param_map.iter().enumerate() {
                    out[g * self.m + self.offsets[d] + i] += -self.sw[d][i] * buf[k];
                }
            }
        }
        true
    }
}

/// Fit several datasets at once. Each dataset has its own model, data and
/// weighting, and a mapping from its parameters to the shared global
/// parameter list `params`; parameters that several datasets map to the same
/// global index are shared. The residuals of all datasets are stacked into one
/// least-squares problem, so everything about bounds, fixed parameters and
/// termination works as in [`fit`]. The statistics (`dof`, covariance, ...)
/// are those of the joint problem.
pub fn fit_global(
    datasets: &[GlobalDataset<'_>],
    params: &[Param],
    settings: &FitSettings,
) -> Result<GlobalFitReport, FitError> {
    if datasets.is_empty() {
        return Err(FitError::EmptyData);
    }
    let mut sw = Vec::new();
    let mut offsets = Vec::new();
    let mut m = 0;
    let mut used = vec![false; params.len()];
    for set in datasets {
        set.data.validate()?;
        for &g in &set.param_map {
            if g >= params.len() {
                return Err(FitError::InvalidMapping(format!(
                    "global index {g} out of range"
                )));
            }
            used[g] = true;
        }
        sw.push(set.weighting.sqrt_weights(&set.data.y)?);
        offsets.push(m);
        m += set.data.len();
    }
    if let Some(g) = (0..params.len()).find(|&g| !used[g] && !params[g].fixed) {
        return Err(FitError::InvalidMapping(format!(
            "free global parameter {g} is used by no dataset"
        )));
    }
    let x0: Vec<f64> = params.iter().map(|p| p.init).collect();
    let analytic = datasets.iter().all(|set| {
        let local: Vec<f64> = set.param_map.iter().map(|&g| x0[g]).collect();
        has_analytic(set.model, &set.data, &local)
    });
    let all_sw: Vec<f64> = sw.iter().flatten().copied().collect();
    let problem = GlobalProblem {
        sets: datasets,
        sw,
        offsets: offsets.clone(),
        m,
        n_par: params.len(),
    };
    let all_y: Vec<f64> = datasets
        .iter()
        .flat_map(|d| d.data.y.iter().copied())
        .collect();
    let report = run_fit(
        &problem,
        analytic,
        params,
        &Obs {
            y: &all_y,
            sw: &all_sw,
            tss: None,
            single: false,
        },
        settings,
    )?;
    let stats = datasets
        .iter()
        .enumerate()
        .map(|(d, set)| {
            let n = set.data.len();
            let r = &report.residuals[offsets[d]..offsets[d] + n];
            let sws = &problem.sw[d];
            let chi2: f64 = r.iter().zip(sws).map(|(r, s)| (r * s) * (r * s)).sum();
            let rss: f64 = r.iter().map(|r| r * r).sum();
            let r_squared = weighted_tss(&set.data.y, sws).map(|t| 1.0 - chi2 / t);
            DatasetStats {
                n_obs: n,
                chi2,
                rss,
                r_squared,
            }
        })
        .collect();
    Ok(GlobalFitReport {
        fit: report,
        datasets: stats,
    })
}
