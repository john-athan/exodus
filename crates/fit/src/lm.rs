//! Levenberg-Marquardt after Moré (MINPACK `lmder`/`lmpar`/`qrsolv`):
//! scaled trust region, the damped step solved through the QR factorisation
//! of the Jacobian (never through the normal equations), bounds by an active
//! set and projection, fixed parameters by exclusion.

use crate::Termination;
use crate::qr::{Qr, norm2};

/// A least-squares problem in residual form.
pub(crate) trait Problem {
    fn n_res(&self) -> usize;
    fn n_par(&self) -> usize;
    /// Weighted residuals at `p` into `out`.
    fn residuals(&self, p: &[f64], out: &mut [f64]);
    /// Analytic Jacobian of the residuals into `out` (column-major `m x n_par`);
    /// `false` if not available.
    fn jacobian(&self, p: &[f64], out: &mut [f64]) -> bool;
}

pub(crate) struct LmConfig<'a> {
    pub lower: &'a [f64],
    pub upper: &'a [f64],
    /// Indices of the parameters that take part in the fit.
    pub free: &'a [usize],
    pub ftol: f64,
    pub xtol: f64,
    pub gtol: f64,
    pub max_iterations: usize,
    pub step_factor: f64,
    pub fd_rel_step: f64,
    pub fd_richardson: bool,
    /// `|sqrt(w) y|`, to recognise residuals at the rounding noise floor.
    pub data_norm: f64,
    pub stationarity_tol: f64,
    pub singular_rcond: f64,
}

pub(crate) struct LmOutcome {
    pub x: Vec<f64>,
    pub fvec: Vec<f64>,
    pub iterations: usize,
    pub evaluations: usize,
    pub termination: Termination,
    /// Jacobian at `x`, column-major `m x n_par`; only free columns are filled.
    pub jac: Vec<f64>,
}

/// Jacobian at `x` for the free columns. Analytic if the problem has one,
/// otherwise central differences with a relative step, shortened at bounds.
/// Returns whether every entry is finite.
pub(crate) fn jacobian_at(
    problem: &dyn Problem,
    x: &[f64],
    cfg: &LmConfig,
    analytic: bool,
    out: &mut [f64],
) -> bool {
    let m = problem.n_res();
    let n = problem.n_par();
    out.iter_mut().for_each(|v| *v = 0.0);
    if analytic && problem.jacobian(x, out) {
        // Zero the columns that are not free so they cannot leak in.
        let mut is_free = vec![false; n];
        for &j in cfg.free {
            is_free[j] = true;
        }
        for j in 0..n {
            if !is_free[j] {
                out[j * m..(j + 1) * m].iter_mut().for_each(|v| *v = 0.0);
            }
        }
        return cfg
            .free
            .iter()
            .all(|&j| out[j * m..(j + 1) * m].iter().all(|v| v.is_finite()));
    }
    fd_jacobian(problem, x, cfg, out)
}

/// Central differences for every free column at the regular step
/// ([`fd_step`]). Returns whether every entry is finite.
pub(crate) fn fd_jacobian(
    problem: &dyn Problem,
    x: &[f64],
    cfg: &LmConfig,
    out: &mut [f64],
) -> bool {
    let m = problem.n_res();
    let mut fd = FdScratch::new(x, m);
    let mut finite = true;
    for &j in cfg.free {
        let h = fd_step(x[j], cfg.fd_rel_step);
        finite &= fd.column(problem, x, j, h, cfg, &mut out[j * m..(j + 1) * m]);
    }
    finite
}

/// The finite-difference step of one parameter: relative to that parameter's
/// own magnitude, `rel * |p|` (MINPACK's `fdjac2` rule, `sqrt(epsfcn) * |p|`,
/// with the larger `rel` the Richardson stencil wants), and `rel` itself for
/// `p = 0` or a magnitude below 1e-150, where a relative step would vanish
/// into the subnormal range.
pub(crate) fn fd_step(p: f64, rel: f64) -> f64 {
    let a = p.abs();
    if a >= 1e-150 { rel * a } else { rel }
}

/// Buffers for one central-difference column.
pub(crate) struct FdScratch {
    xp: Vec<f64>,
    fp: Vec<f64>,
    fm: Vec<f64>,
    fp2: Vec<f64>,
    fm2: Vec<f64>,
}

impl FdScratch {
    pub(crate) fn new(x: &[f64], m: usize) -> FdScratch {
        FdScratch {
            xp: x.to_vec(),
            fp: vec![0.0; m],
            fm: vec![0.0; m],
            fp2: vec![0.0; m],
            fm2: vec![0.0; m],
        }
    }

    /// Column `j` of the residual Jacobian at `x` by central differences of
    /// step `h`, shortened at the bounds (one-sided there), into `out`.
    /// Leaves `out` untouched for a parameter pinned between equal bounds.
    /// Returns whether every entry is finite.
    pub(crate) fn column(
        &mut self,
        problem: &dyn Problem,
        x: &[f64],
        j: usize,
        h: f64,
        cfg: &LmConfig,
        out: &mut [f64],
    ) -> bool {
        let m = out.len();
        let hi = (x[j] + h).min(cfg.upper[j]);
        let lo = (x[j] - h).max(cfg.lower[j]);
        let width = hi - lo;
        if width <= 0.0 {
            return true;
        }
        let mut finite = true;
        self.xp[j] = hi;
        problem.residuals(&self.xp, &mut self.fp);
        self.xp[j] = lo;
        problem.residuals(&self.xp, &mut self.fm);
        // Richardson needs the symmetric stencil; at a bound use the plain difference.
        let symmetric = hi - x[j] == x[j] - lo;
        if cfg.fd_richardson && symmetric {
            self.xp[j] = x[j] + 0.5 * (hi - x[j]);
            problem.residuals(&self.xp, &mut self.fp2);
            self.xp[j] = x[j] - 0.5 * (x[j] - lo);
            problem.residuals(&self.xp, &mut self.fm2);
            let half = 0.5 * width;
            for i in 0..m {
                let d1 = (self.fp[i] - self.fm[i]) / width;
                let d2 = (self.fp2[i] - self.fm2[i]) / half;
                let d = (4.0 * d2 - d1) / 3.0;
                finite &= d.is_finite();
                out[i] = d;
            }
        } else {
            for i in 0..m {
                let d = (self.fp[i] - self.fm[i]) / width;
                finite &= d.is_finite();
                out[i] = d;
            }
        }
        self.xp[j] = x[j];
        finite
    }
}

fn clamp(v: f64, lo: f64, hi: f64) -> f64 {
    v.max(lo).min(hi)
}

/// Active free columns (those not pinned at a bound by the gradient `g = J'f`).
pub(crate) fn active_set(
    x: &[f64],
    jac: &[f64],
    fvec: &[f64],
    cfg: &LmConfig,
    m: usize,
) -> Vec<usize> {
    cfg.free
        .iter()
        .copied()
        .filter(|&j| {
            let g: f64 = (0..m).map(|i| jac[j * m + i] * fvec[i]).sum();
            !((x[j] <= cfg.lower[j] && g > 0.0) || (x[j] >= cfg.upper[j] && g < 0.0))
        })
        .collect()
}

/// Largest cosine between `fvec` and a Jacobian column of `cols`.
pub(crate) fn gradient_cosine(jac: &[f64], fvec: &[f64], cols: &[usize], m: usize) -> f64 {
    let fnorm = norm2(fvec);
    if fnorm == 0.0 {
        return 0.0;
    }
    let mut gmax = 0.0_f64;
    for &j in cols {
        let col = &jac[j * m..(j + 1) * m];
        let cn = norm2(col);
        if cn != 0.0 {
            let g: f64 = col.iter().zip(fvec).map(|(a, b)| a * b).sum();
            gmax = gmax.max((g / (cn * fnorm)).abs());
        }
    }
    gmax
}

/// Solve `R z = rhs` style pieces of MINPACK on a dense row-major `R`.
struct Rmat {
    n: usize,
    /// Row-major `n x n`, upper triangle (with diagonal) valid.
    a: Vec<f64>,
}

impl Rmat {
    fn at(&self, i: usize, j: usize) -> f64 {
        self.a[i * self.n + j]
    }
}

/// MINPACK `qrsolv`: solve `[R; sqrt(par) D] x ~ [qtb; 0]` in the least-squares
/// sense with `P' x` order handled through `ipvt`. Returns `(x, sdiag)`;
/// `diag` here is `sqrt(par) * D` in pivoted order access through `ipvt`.
fn qrsolv(r: &Rmat, ipvt: &[usize], diag: &[f64], qtb: &[f64]) -> (Vec<f64>, Vec<f64>, Vec<f64>) {
    let n = r.n;
    let mut a = r.a.clone();
    let mut x = vec![0.0; n];
    let mut sdiag = vec![0.0; n];
    let mut wa = qtb[..n].to_vec();
    for j in 0..n {
        for i in j..n {
            a[i * n + j] = a[j * n + i];
        }
        x[j] = a[j * n + j];
    }
    for j in 0..n {
        let l = ipvt[j];
        if diag[l] != 0.0 {
            for s in sdiag.iter_mut().skip(j) {
                *s = 0.0;
            }
            sdiag[j] = diag[l];
            let mut qtbpj = 0.0;
            for k in j..n {
                if sdiag[k] == 0.0 {
                    continue;
                }
                let (sin, cos);
                if a[k * n + k].abs() < sdiag[k].abs() {
                    let cotan = a[k * n + k] / sdiag[k];
                    sin = 0.5 / (0.25 + 0.25 * cotan * cotan).sqrt();
                    cos = sin * cotan;
                } else {
                    let tan = sdiag[k] / a[k * n + k];
                    cos = 0.5 / (0.25 + 0.25 * tan * tan).sqrt();
                    sin = cos * tan;
                }
                a[k * n + k] = cos * a[k * n + k] + sin * sdiag[k];
                let temp = cos * wa[k] + sin * qtbpj;
                qtbpj = -sin * wa[k] + cos * qtbpj;
                wa[k] = temp;
                for i in k + 1..n {
                    let temp = cos * a[i * n + k] + sin * sdiag[i];
                    sdiag[i] = -sin * a[i * n + k] + cos * sdiag[i];
                    a[i * n + k] = temp;
                }
            }
        }
        sdiag[j] = a[j * n + j];
        a[j * n + j] = x[j];
    }
    let mut nsing = n;
    for j in 0..n {
        if sdiag[j] == 0.0 && nsing == n {
            nsing = j;
        }
        if nsing < n {
            wa[j] = 0.0;
        }
    }
    for k in 0..nsing {
        let j = nsing - 1 - k;
        let mut sum = 0.0;
        for i in j + 1..nsing {
            sum += a[i * n + j] * wa[i];
        }
        wa[j] = (wa[j] - sum) / sdiag[j];
    }
    for j in 0..n {
        x[ipvt[j]] = wa[j];
    }
    // `a`: upper triangle of R untouched, strict lower triangle holds S^T.
    (x, sdiag, a)
}

/// MINPACK `lmpar`: find `par` and the step `x` (in original column order)
/// with `|D x|` close to `delta`.
fn lmpar(
    r: &Rmat,
    ipvt: &[usize],
    diag: &[f64],
    qtb: &[f64],
    delta: f64,
    par_in: f64,
) -> (f64, Vec<f64>) {
    let n = r.n;
    let dwarf = f64::MIN_POSITIVE;
    let mut wa1 = qtb[..n].to_vec();
    let mut nsing = n;
    for j in 0..n {
        if r.at(j, j) == 0.0 && nsing == n {
            nsing = j;
        }
        if nsing < n {
            wa1[j] = 0.0;
        }
    }
    for k in 0..nsing {
        let j = nsing - 1 - k;
        wa1[j] /= r.at(j, j);
        let temp = wa1[j];
        for i in 0..j {
            wa1[i] -= r.at(i, j) * temp;
        }
    }
    let mut x = vec![0.0; n];
    for j in 0..n {
        x[ipvt[j]] = wa1[j];
    }
    let mut wa2: Vec<f64> = (0..n).map(|j| diag[j] * x[j]).collect();
    let mut dxnorm = norm2(&wa2);
    let mut fp = dxnorm - delta;
    if fp <= 0.1 * delta {
        return (0.0, x);
    }
    let mut parl = 0.0;
    if nsing >= n {
        for j in 0..n {
            let l = ipvt[j];
            wa1[j] = diag[l] * (wa2[l] / dxnorm);
        }
        for j in 0..n {
            let mut sum = 0.0;
            for i in 0..j {
                sum += r.at(i, j) * wa1[i];
            }
            wa1[j] = (wa1[j] - sum) / r.at(j, j);
        }
        let temp = norm2(&wa1);
        parl = ((fp / delta) / temp) / temp;
    }
    for j in 0..n {
        let mut sum = 0.0;
        for i in 0..=j {
            sum += r.at(i, j) * qtb[i];
        }
        wa1[j] = sum / diag[ipvt[j]];
    }
    let gnorm = norm2(&wa1);
    let mut paru = gnorm / delta;
    if paru == 0.0 {
        paru = dwarf / delta.min(0.1);
    }
    let mut par = par_in.max(parl).min(paru);
    if par == 0.0 {
        par = gnorm / dxnorm;
    }
    for iter in 1..=10 {
        if par == 0.0 {
            par = dwarf.max(0.001 * paru);
        }
        let sp = par.sqrt();
        let d: Vec<f64> = diag.iter().map(|v| sp * v).collect();
        let (xs, sdiag, s_work) = qrsolv(r, ipvt, &d, qtb);
        x = xs;
        wa2 = (0..n).map(|j| diag[j] * x[j]).collect();
        dxnorm = norm2(&wa2);
        let temp = fp;
        fp = dxnorm - delta;
        if fp.abs() <= 0.1 * delta || (parl == 0.0 && fp <= temp && temp < 0.0) || iter == 10 {
            break;
        }
        for j in 0..n {
            let l = ipvt[j];
            wa1[j] = diag[l] * (wa2[l] / dxnorm);
        }
        for j in 0..n {
            wa1[j] /= sdiag[j];
            let temp = wa1[j];
            for i in j + 1..n {
                wa1[i] -= s_work[i * n + j] * temp;
            }
        }
        let temp = norm2(&wa1);
        let parc = ((fp / delta) / temp) / temp;
        if fp > 0.0 {
            parl = parl.max(par);
        }
        if fp < 0.0 {
            paru = paru.min(par);
        }
        par = parl.max(par + parc);
    }
    (par, x)
}

/// Minimise `|f(x)|^2` over the free parameters of `x0` within the bounds.
pub(crate) fn lm(problem: &dyn Problem, x0: &[f64], cfg: &LmConfig, analytic: bool) -> LmOutcome {
    let m = problem.n_res();
    let n = problem.n_par();
    let eps = f64::EPSILON;
    let maxfev = 50 * cfg.max_iterations.max(1) + 50;
    let mut x = x0.to_vec();
    let mut fvec = vec![0.0; m];
    problem.residuals(&x, &mut fvec);
    let mut nfev = 1usize;
    let mut jac = vec![0.0; m * n];
    let outcome = |x: Vec<f64>, fvec: Vec<f64>, iterations, nfev, termination, jac| LmOutcome {
        x,
        fvec,
        iterations,
        evaluations: nfev,
        termination,
        jac,
    };
    if fvec.iter().any(|v| !v.is_finite()) {
        return outcome(x, fvec, 0, nfev, Termination::NonFiniteValues, jac);
    }
    let mut fnorm = norm2(&fvec);
    let mut par = 0.0_f64;
    let mut delta = 0.0_f64;
    let mut xnorm = 0.0_f64;
    let mut diag = vec![0.0_f64; n];
    let mut iter = 0usize;
    // 0 = running, otherwise the MINPACK info code.
    let mut info = 0u8;
    let mut non_finite_jac = false;
    let mut ftry = vec![0.0; m];

    'outer: while info == 0 {
        if iter >= cfg.max_iterations {
            info = 5;
            break;
        }
        iter += 1;
        if !jacobian_at(problem, &x, cfg, analytic, &mut jac) {
            non_finite_jac = true;
            break;
        }
        let act = active_set(&x, &jac, &fvec, cfg, m);
        let na = act.len();
        if na == 0 {
            info = 4;
            break;
        }
        let mut jc = Vec::with_capacity(m * na);
        for &j in &act {
            jc.extend_from_slice(&jac[j * m..(j + 1) * m]);
        }
        let qr = Qr::factor(m, na, jc.clone());
        if iter == 1 {
            for &j in cfg.free {
                let cn = norm2(&jac[j * m..(j + 1) * m]);
                diag[j] = if cn == 0.0 { 1.0 } else { cn };
            }
            let dx: Vec<f64> = cfg.free.iter().map(|&j| diag[j] * x[j]).collect();
            xnorm = norm2(&dx);
            delta = cfg.step_factor * xnorm;
            if delta == 0.0 {
                delta = cfg.step_factor;
            }
        }
        for (k, &j) in act.iter().enumerate() {
            diag[j] = diag[j].max(qr.colnorm[k]);
        }
        let mut qtf = fvec.clone();
        qr.apply_qt(&mut qtf);
        let gnorm = gradient_cosine(&jc, &fvec, &(0..na).collect::<Vec<_>>(), m);
        if gnorm <= cfg.gtol {
            info = 4;
            break;
        }
        let mut r = Rmat {
            n: na,
            a: vec![0.0; na * na],
        };
        for j in 0..na {
            for i in 0..j {
                r.a[i * na + j] = qr.r(i, j);
            }
            r.a[j * na + j] = qr.rdiag[j];
        }
        let dcompact: Vec<f64> = act.iter().map(|&j| diag[j]).collect();

        loop {
            let (npar, wa1) = lmpar(&r, &qr.perm, &dcompact, &qtf, delta, par);
            par = npar;
            let mut xtry = x.clone();
            let mut s = vec![0.0; na];
            let mut clamped = false;
            for (k, &j) in act.iter().enumerate() {
                let want = x[j] - wa1[k];
                let got = clamp(want, cfg.lower[j], cfg.upper[j]);
                clamped |= got != want;
                xtry[j] = got;
                s[k] = got - x[j];
            }
            let sd: Vec<f64> = s.iter().zip(&dcompact).map(|(a, b)| a * b).collect();
            let pnorm = norm2(&sd);
            if iter == 1 {
                delta = delta.min(pnorm);
            }
            problem.residuals(&xtry, &mut ftry);
            nfev += 1;
            let finite = ftry.iter().all(|v| v.is_finite());
            let fnorm1 = if finite { norm2(&ftry) } else { f64::INFINITY };
            let actred = if 0.1 * fnorm1 < fnorm {
                1.0 - (fnorm1 / fnorm).powi(2)
            } else {
                -1.0
            };
            let (prered, dirder);
            if !clamped {
                // MINPACK's closed form: no cancellation near the solution.
                let mut wa3 = vec![0.0; na];
                for j in 0..na {
                    let t = wa1[qr.perm[j]];
                    for (i, w) in wa3.iter_mut().enumerate().take(j + 1) {
                        *w += r.at(i, j) * t;
                    }
                }
                let temp1 = norm2(&wa3) / fnorm;
                let temp2 = par.sqrt() * pnorm / fnorm;
                prered = temp1 * temp1 + temp2 * temp2 / 0.5;
                dirder = -(temp1 * temp1 + temp2 * temp2);
            } else {
                let mut js = vec![0.0; m];
                for (k, &sk) in s.iter().enumerate() {
                    for i in 0..m {
                        js[i] += jc[k * m + i] * sk;
                    }
                }
                let fjs: f64 = js.iter().zip(&fvec).map(|(a, b)| a * b).sum();
                let jsn = norm2(&js);
                prered = -(2.0 * fjs + jsn * jsn) / (fnorm * fnorm);
                dirder = fjs / (fnorm * fnorm);
            }
            let ratio = if prered > 0.0 && finite {
                actred / prered
            } else {
                0.0
            };
            if ratio <= 0.25 {
                let mut temp = if actred >= 0.0 {
                    0.5
                } else {
                    0.5 * dirder / (dirder + 0.5 * actred)
                };
                if 0.1 * fnorm1 >= fnorm || temp < 0.1 || temp.is_nan() {
                    temp = 0.1;
                }
                delta = temp * delta.min(pnorm / 0.1);
                par /= temp;
            } else if par == 0.0 || ratio >= 0.75 {
                delta = pnorm / 0.5;
                par *= 0.5;
            }
            if ratio >= 1e-4 {
                x = xtry;
                std::mem::swap(&mut fvec, &mut ftry);
                fnorm = fnorm1;
                let dx: Vec<f64> = cfg.free.iter().map(|&j| diag[j] * x[j]).collect();
                xnorm = norm2(&dx);
            }
            if actred.abs() <= cfg.ftol && prered <= cfg.ftol && 0.5 * ratio <= 1.0 {
                info = 1;
            }
            if delta <= cfg.xtol * xnorm {
                info = if info == 1 { 3 } else { 2 };
            }
            if info != 0 {
                break 'outer;
            }
            if nfev >= maxfev {
                info = 5;
                break 'outer;
            }
            if actred.abs() <= eps && prered <= eps && 0.5 * ratio <= 1.0 {
                info = 6;
            }
            if delta <= eps * xnorm {
                info = 7;
            }
            if gnorm <= eps {
                info = 8;
            }
            if info != 0 {
                break 'outer;
            }
            if ratio >= 1e-4 {
                break;
            }
        }
    }

    if non_finite_jac {
        return outcome(x, fvec, iter, nfev, Termination::NonFiniteValues, jac);
    }
    // Final Jacobian at the accepted point, for the stationarity and rank checks.
    if !jacobian_at(problem, &x, cfg, analytic, &mut jac) {
        return outcome(x, fvec, iter, nfev, Termination::NonFiniteValues, jac);
    }
    let at_noise = at_noise_floor(&fvec, cfg.data_norm);
    let interior: Vec<usize> = cfg
        .free
        .iter()
        .copied()
        .filter(|&j| x[j] > cfg.lower[j] && x[j] < cfg.upper[j])
        .collect();
    let ranked = || full_rank(&jac, m, &interior, cfg.singular_rcond);
    // No further progress: at the rounding noise floor of an exact fit that
    // is a result (if the Jacobian has full rank), elsewhere it is a stall.
    let no_progress = || {
        if !at_noise {
            Termination::Stalled
        } else if ranked() {
            Termination::NoiseFloor
        } else {
            Termination::SingularJacobian
        }
    };
    let termination = match info {
        5 => Termination::MaxIterations,
        6..=8 => no_progress(),
        _ => {
            // A convergence criterion fired. Accept it only at a stationary
            // point and with a Jacobian of full column rank. An exact fit is
            // the noise floor whichever criterion noticed it first: its
            // errors would be rounding noise (zero, for a residual of zero).
            let act = active_set(&x, &jac, &fvec, cfg, m);
            if !ranked() {
                Termination::SingularJacobian
            } else if at_noise {
                Termination::NoiseFloor
            } else if gradient_cosine(&jac, &fvec, &act, m) > cfg.stationarity_tol.max(cfg.gtol) {
                no_progress()
            } else {
                match info {
                    1 => Termination::ConvergedChi2,
                    2 => Termination::ConvergedParameters,
                    3 => Termination::ConvergedChi2AndParameters,
                    _ => Termination::ConvergedGradient,
                }
            }
        }
    };
    outcome(x, fvec, iter, nfev, termination, jac)
}

/// The residual `fvec` (weighted) is within rounding noise of the weighted
/// data, whose norm is `data_norm`: an exact fit, whose error estimates would
/// be noise. The one definition of the noise floor.
pub(crate) fn at_noise_floor(fvec: &[f64], data_norm: f64) -> bool {
    norm2(fvec) <= 1e4 * f64::EPSILON * data_norm
}

/// True if the column-scaled Jacobian columns `cols` have full rank
/// (smallest pivot above `rcond` times the largest).
pub(crate) fn full_rank(jac: &[f64], m: usize, cols: &[usize], rcond: f64) -> bool {
    if cols.is_empty() {
        return true;
    }
    if m < cols.len() {
        return false;
    }
    let mut a = Vec::with_capacity(m * cols.len());
    for &j in cols {
        let col = &jac[j * m..(j + 1) * m];
        let cn = norm2(col);
        if cn == 0.0 {
            return false;
        }
        a.extend(col.iter().map(|v| v / cn));
    }
    Qr::factor(m, cols.len(), a).rcond() >= rcond
}
