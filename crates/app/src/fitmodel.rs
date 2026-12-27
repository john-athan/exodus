//! The built-in fit models: their formulas in Origin's form (so a parameter means what it
//! means in an Origin report), analytic Jacobians, and the start values the app proposes.
//! Pure and tested; the fitting itself is `exodus_fit`.
//!
//! `exodus_fit` has no initial-guess logic, so each model has a small heuristic here, read
//! off the data the way a person would (baseline from the ends, height from the extreme,
//! width from the half-height crossings). The heuristics only start the iteration: a fit that
//! does not converge from them says so, and every start value can be typed over.

use crate::customfit::CustomModel;
use crate::fitlib::Func;
use exodus_fit::{Data, FitSettings, Model, Param, Weighting, fit, linear_fit};
use std::sync::Arc;

/// Most significant digits of a polynomial order the card offers.
pub const MAX_ORDER: u8 = 9;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ModelKind {
    /// `y = a + b x`
    Linear,
    /// `y = a0 + a1 x + ... + an x^n`, `n` from 2 to [`MAX_ORDER`].
    Poly(u8),
    /// Origin's ExpDec1: `y = y0 + A exp(-x / t)`.
    ExpDecay1,
    /// Origin's ExpDec2: `y = y0 + A1 exp(-x / t1) + A2 exp(-x / t2)`.
    ExpDecay2,
    /// Origin's Gauss: `y = y0 + A / (w sqrt(pi / 2)) exp(-2 ((x - xc) / w)^2)`; `A` is the
    /// area, `w` twice the standard deviation.
    Gauss,
    /// Origin's Lorentz: `y = y0 + (2 A / pi) w / (4 (x - xc)^2 + w^2)`; `A` is the area, `w`
    /// the full width at half maximum.
    Lorentz,
    /// Origin's Boltzmann: `y = A2 + (A1 - A2) / (1 + exp((x - x0) / dx))`.
    Boltzmann,
    /// Origin's Allometric1: `y = a x^b`.
    Power,
    /// Origin's other most used functions (`fitlib.rs`).
    Lib(Func),
    /// A formula the user typed: `y = y0 + A*exp(-x/t)`.
    Custom(Arc<CustomModel>),
}

/// What a parameter is measured in, for the unit shown beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// The x column's unit (times, positions, widths).
    X,
    /// The y column's unit (offsets, heights).
    Y,
    /// Something else (an area, a slope, an exponent).
    Other,
    /// A name the user typed: shown as typed, no unit.
    Typed,
}

/// The models the card offers, in its order. The polynomial appears once, at order 2.
pub const CATALOGUE: [ModelKind; 8] = [
    ModelKind::Linear,
    ModelKind::Poly(2),
    ModelKind::ExpDecay1,
    ModelKind::ExpDecay2,
    ModelKind::Gauss,
    ModelKind::Lorentz,
    ModelKind::Boltzmann,
    ModelKind::Power,
];

const SQRT_PI_2: f64 = 1.253_314_137_315_500_3;

impl ModelKind {
    /// The name in the card's heading.
    pub fn name(&self) -> String {
        match self {
            ModelKind::Linear => "Linear".into(),
            ModelKind::Poly(n) => format!("Polynomial, order {n}"),
            ModelKind::ExpDecay1 => "One-phase decay".into(),
            ModelKind::ExpDecay2 => "Two-phase decay".into(),
            ModelKind::Gauss => "Gaussian".into(),
            ModelKind::Lorentz => "Lorentzian".into(),
            ModelKind::Boltzmann => "Boltzmann sigmoid".into(),
            ModelKind::Power => "Power".into(),
            ModelKind::Lib(f) => f.name().into(),
            ModelKind::Custom(_) => "Custom model".into(),
        }
    }

    /// The short label of its chip.
    pub fn chip(&self) -> &'static str {
        match self {
            ModelKind::Linear => "Linear",
            ModelKind::Poly(_) => "Poly",
            ModelKind::ExpDecay1 => "Exp 1",
            ModelKind::ExpDecay2 => "Exp 2",
            ModelKind::Gauss => "Gauss",
            ModelKind::Lorentz => "Lorentz",
            ModelKind::Boltzmann => "Sigmoid",
            ModelKind::Power => "Power",
            ModelKind::Lib(f) => f.name(),
            ModelKind::Custom(_) => "Custom",
        }
    }

    /// Whether two kinds share a chip (polynomials of any order do).
    pub fn same_chip(&self, other: &ModelKind) -> bool {
        matches!(
            (self, other),
            (ModelKind::Poly(_), ModelKind::Poly(_)) | (ModelKind::Custom(_), ModelKind::Custom(_))
        ) || self == other
    }

    /// The formula, as the report prints it.
    pub fn formula(&self) -> String {
        match self {
            ModelKind::Linear => "y = a + b x".into(),
            ModelKind::Poly(n) => {
                let mut s = "y = a0 + a1 x".to_string();
                for k in 2..=*n {
                    s.push_str(&format!(" + a{k} x^{k}"));
                }
                s
            }
            ModelKind::ExpDecay1 => "y = y0 + A exp(-x/t)".into(),
            ModelKind::ExpDecay2 => "y = y0 + A1 exp(-x/t1) + A2 exp(-x/t2)".into(),
            ModelKind::Gauss => "y = y0 + A/(w sqrt(pi/2)) exp(-2 ((x - xc)/w)^2)".into(),
            ModelKind::Lorentz => "y = y0 + (2A/pi) w/(4 (x - xc)^2 + w^2)".into(),
            ModelKind::Boltzmann => "y = A2 + (A1 - A2)/(1 + exp((x - x0)/dx))".into(),
            ModelKind::Power => "y = a x^b".into(),
            ModelKind::Lib(f) => f.formula().into(),
            ModelKind::Custom(c) => c.formula(),
        }
    }

    /// Whether the model is linear in its parameters (solved by QR, not iterated).
    pub fn is_linear(&self) -> bool {
        matches!(self, ModelKind::Linear | ModelKind::Poly(_))
    }

    /// Parameter names, ASCII (the card subscripts the digits), with their units.
    pub fn params(&self) -> Vec<(String, Unit)> {
        let p = |n: &str, u: Unit| (n.to_string(), u);
        match self {
            ModelKind::Linear => vec![p("a", Unit::Y), p("b", Unit::Other)],
            ModelKind::Poly(n) => (0..=*n)
                .map(|k| (format!("a{k}"), if k == 0 { Unit::Y } else { Unit::Other }))
                .collect(),
            ModelKind::ExpDecay1 => vec![p("A", Unit::Y), p("t", Unit::X), p("y0", Unit::Y)],
            ModelKind::ExpDecay2 => vec![
                p("A1", Unit::Y),
                p("t1", Unit::X),
                p("A2", Unit::Y),
                p("t2", Unit::X),
                p("y0", Unit::Y),
            ],
            ModelKind::Gauss | ModelKind::Lorentz => vec![
                p("xc", Unit::X),
                p("w", Unit::X),
                p("A", Unit::Other),
                p("y0", Unit::Y),
            ],
            ModelKind::Boltzmann => vec![
                p("A1", Unit::Y),
                p("A2", Unit::Y),
                p("x0", Unit::X),
                p("dx", Unit::X),
            ],
            ModelKind::Power => vec![p("a", Unit::Other), p("b", Unit::Other)],
            ModelKind::Lib(f) => f.params().iter().map(|&(n, u)| p(n, u)).collect(),
            ModelKind::Custom(c) => c.params().iter().map(|n| p(n, Unit::Typed)).collect(),
        }
    }

    pub fn n_params(&self) -> usize {
        self.params().len()
    }

    /// `y` at `x` for parameters `p` (in the order of [`ModelKind::params`]).
    pub fn eval(&self, x: f64, p: &[f64]) -> f64 {
        match self {
            ModelKind::Linear => p[0] + p[1] * x,
            ModelKind::Poly(_) => p.iter().rev().fold(0.0, |acc, c| acc * x + c),
            ModelKind::ExpDecay1 => p[2] + p[0] * (-x / p[1]).exp(),
            ModelKind::ExpDecay2 => p[4] + p[0] * (-x / p[1]).exp() + p[2] * (-x / p[3]).exp(),
            ModelKind::Gauss => {
                let (xc, w, a, y0) = (p[0], p[1], p[2], p[3]);
                let u = (x - xc) / w;
                y0 + a / (w * SQRT_PI_2) * (-2.0 * u * u).exp()
            }
            ModelKind::Lorentz => {
                let (xc, w, a, y0) = (p[0], p[1], p[2], p[3]);
                let d = 4.0 * (x - xc) * (x - xc) + w * w;
                y0 + 2.0 * a / std::f64::consts::PI * w / d
            }
            ModelKind::Boltzmann => {
                let (a1, a2, x0, dx) = (p[0], p[1], p[2], p[3]);
                a2 + (a1 - a2) * logistic((x - x0) / dx)
            }
            ModelKind::Power => p[0] * x.powf(p[1]),
            ModelKind::Lib(f) => f.eval(x, p),
            ModelKind::Custom(c) => c.eval(x, p),
        }
    }

    /// `df/dp_j` at `x` into `out`.
    pub fn jacobian(&self, x: f64, p: &[f64], out: &mut [f64]) {
        match self {
            ModelKind::Linear => {
                out[0] = 1.0;
                out[1] = x;
            }
            ModelKind::Poly(_) => {
                let mut v = 1.0;
                for o in out.iter_mut() {
                    *o = v;
                    v *= x;
                }
            }
            ModelKind::ExpDecay1 => {
                let e = (-x / p[1]).exp();
                out[0] = e;
                out[1] = p[0] * e * x / (p[1] * p[1]);
                out[2] = 1.0;
            }
            ModelKind::ExpDecay2 => {
                let e1 = (-x / p[1]).exp();
                let e2 = (-x / p[3]).exp();
                out[0] = e1;
                out[1] = p[0] * e1 * x / (p[1] * p[1]);
                out[2] = e2;
                out[3] = p[2] * e2 * x / (p[3] * p[3]);
                out[4] = 1.0;
            }
            ModelKind::Gauss => {
                let (xc, w, a) = (p[0], p[1], p[2]);
                let u = (x - xc) / w;
                let e = (-2.0 * u * u).exp();
                let k = a / (w * SQRT_PI_2) * e;
                out[0] = k * 4.0 * u / w;
                out[1] = k * (4.0 * u * u - 1.0) / w;
                out[2] = e / (w * SQRT_PI_2);
                out[3] = 1.0;
            }
            ModelKind::Lorentz => {
                let (xc, w, a) = (p[0], p[1], p[2]);
                let d = 4.0 * (x - xc) * (x - xc) + w * w;
                let c = 2.0 / std::f64::consts::PI;
                out[0] = c * a * w * 8.0 * (x - xc) / (d * d);
                out[1] = c * a * (d - 2.0 * w * w) / (d * d);
                out[2] = c * w / d;
                out[3] = 1.0;
            }
            ModelKind::Boltzmann => {
                let (a1, a2, x0, dx) = (p[0], p[1], p[2], p[3]);
                let s = logistic((x - x0) / dx);
                let ds = s * (1.0 - s);
                out[0] = s;
                out[1] = 1.0 - s;
                out[2] = (a1 - a2) * ds / dx;
                out[3] = (a1 - a2) * ds * (x - x0) / (dx * dx);
            }
            ModelKind::Power => {
                let v = x.powf(p[1]);
                out[0] = v;
                out[1] = p[0] * v * x.ln();
            }
            ModelKind::Lib(f) => f.jacobian(x, p, out),
            ModelKind::Custom(c) => c.jacobian(x, p, out),
        }
    }

    /// Start values for data `x`, `y` (any order, finite), or why there are none.
    pub fn guess(&self, x: &[f64], y: &[f64]) -> Result<Vec<f64>, String> {
        let n = self.n_params();
        if x.len() < n {
            return Err(format!(
                "{} points cannot determine {n} parameters",
                x.len()
            ));
        }
        let (x, y) = sorted(x, y);
        match self {
            ModelKind::Linear | ModelKind::Poly(_) => {
                let order = n - 1;
                let fit = exodus_fit::polynomial_fit(&x, &y, order, &Default::default())
                    .map_err(|e| format!("no starting line: {e}"))?;
                Ok(fit.coefficients)
            }
            ModelKind::ExpDecay1 => guess_exp1(&x, &y),
            ModelKind::ExpDecay2 => guess_exp2(&x, &y),
            ModelKind::Gauss | ModelKind::Lorentz => {
                let pk = peak(&x, &y)?;
                Ok(if *self == ModelKind::Gauss {
                    // FWHM = w sqrt(ln 4); height = A / (w sqrt(pi/2)).
                    let w = pk.fwhm / 4f64.ln().sqrt();
                    vec![pk.xc, w, pk.height * w * SQRT_PI_2, pk.base]
                } else {
                    // Height = 2A / (pi w).
                    let w = pk.fwhm;
                    vec![
                        pk.xc,
                        w,
                        pk.height * std::f64::consts::PI * w / 2.0,
                        pk.base,
                    ]
                })
            }
            ModelKind::Boltzmann => guess_sigmoid(&x, &y),
            ModelKind::Power => guess_power(&x, &y),
            ModelKind::Lib(f) => f.guess(&x, &y),
            // Nothing is known of a typed formula: every parameter starts at 1, as in Origin.
            ModelKind::Custom(_) => Ok(vec![1.0; n]),
        }
    }

    /// What the model needs of the data, checked before fitting: `None` when it can be fitted.
    pub fn refuses(&self, x: &[f64]) -> Option<String> {
        if let ModelKind::Lib(f) = self {
            return f.refuses(x);
        }
        if *self == ModelKind::Power && x.iter().any(|&v| v <= 0.0) {
            return Some("A power law needs x > 0 at every point".into());
        }
        None
    }
}

/// `1 / (1 + exp(z))` without overflow.
fn logistic(z: f64) -> f64 {
    if z > 0.0 {
        let e = (-z).exp();
        e / (1.0 + e)
    } else {
        1.0 / (1.0 + z.exp())
    }
}

/// The model in the form `exodus_fit` takes, with its analytic Jacobian.
pub struct FitModel<'a>(pub &'a ModelKind);

impl Model for FitModel<'_> {
    fn eval(&self, x: &[f64], p: &[f64]) -> f64 {
        self.0.eval(x[0], p)
    }
    fn jacobian(&self, x: &[f64], p: &[f64], out: &mut [f64]) -> bool {
        self.0.jacobian(x[0], p, out);
        true
    }
}

fn sorted(x: &[f64], y: &[f64]) -> (Vec<f64>, Vec<f64>) {
    let mut idx: Vec<usize> = (0..x.len().min(y.len())).collect();
    idx.sort_by(|&a, &b| x[a].total_cmp(&x[b]));
    (
        idx.iter().map(|&i| x[i]).collect(),
        idx.iter().map(|&i| y[i]).collect(),
    )
}

/// Mean of the first (or last) tenth of `y`, at least one point and at most a third.
pub(crate) fn end_mean(y: &[f64], last: bool) -> f64 {
    let k = (y.len() / 10).clamp(1, (y.len() / 3).max(1));
    let s = if last { &y[y.len() - k..] } else { &y[..k] };
    s.iter().sum::<f64>() / k as f64
}

/// Where `y` first crosses `level` walking from index `from` in steps of `dir`, linearly
/// interpolated.
pub(crate) fn crossing(x: &[f64], y: &[f64], from: usize, dir: isize, level: f64) -> Option<f64> {
    let mut i = from as isize;
    let above = y[from] >= level;
    loop {
        let j = i + dir;
        if j < 0 || j as usize >= y.len() {
            return None;
        }
        let (a, b) = (i as usize, j as usize);
        if (y[b] >= level) != above {
            let t = (level - y[a]) / (y[b] - y[a]);
            return Some(x[a] + t * (x[b] - x[a]));
        }
        i = j;
    }
}

fn guess_exp1(x: &[f64], y: &[f64]) -> Result<Vec<f64>, String> {
    let y0 = end_mean(y, true);
    let a0 = end_mean(y, false) - y0;
    if a0 == 0.0 {
        return Err("the data do not decay: both ends have the same level".into());
    }
    let span = x[x.len() - 1] - x[0];
    if span <= 0.0 {
        return Err("all points have the same x".into());
    }
    // The time constant: where the excess over the tail has fallen to 1/e.
    let level = y0 + a0 / std::f64::consts::E;
    let t = crossing(x, y, 0, 1, level)
        .map(|xc| xc - x[0])
        .filter(|t| *t > 0.0)
        .unwrap_or(span / 3.0);
    // Origin's form has no x shift: the amplitude is the one at x = 0.
    let a = a0 * (x[0] / t).exp();
    if !a.is_finite() {
        return Err(format!(
            "x starts at {} which is too far from 0 for a time constant near {}: the amplitude at x = 0 overflows",
            crate::numfmt::value(x[0]),
            crate::numfmt::value(t)
        ));
    }
    Ok(vec![a, t, y0])
}

/// Two phases from one: the one-phase fit's time constant split a factor of three either way,
/// its amplitude shared.
fn guess_exp2(x: &[f64], y: &[f64]) -> Result<Vec<f64>, String> {
    let g = guess_exp1(x, y)?;
    let one = fit(
        &FitModel(&ModelKind::ExpDecay1),
        &Data::new(x.to_vec(), y.to_vec()),
        &g.iter().map(|&v| Param::new(v)).collect::<Vec<_>>(),
        &Weighting::None,
        &FitSettings::default(),
    )
    .ok()
    .filter(|r| r.converged && r.params[1] > 0.0);
    let (a, t, y0) = match one {
        Some(r) => (r.params[0], r.params[1], r.params[2]),
        None => (g[0], g[1], g[2]),
    };
    Ok(vec![a / 2.0, t / 3.0, a / 2.0, t * 3.0, y0])
}

pub(crate) struct Peak {
    pub xc: f64,
    pub fwhm: f64,
    pub height: f64,
    pub base: f64,
}

pub(crate) fn peak(x: &[f64], y: &[f64]) -> Result<Peak, String> {
    let (l, r) = (end_mean(y, false), end_mean(y, true));
    let (imax, imin) = (0..y.len()).fold((0, 0), |(a, b), i| {
        (
            if y[i] > y[a] { i } else { a },
            if y[i] < y[b] { i } else { b },
        )
    });
    // A peak up stands above the lower end, a dip below the upper end.
    let up = y[imax] - l.min(r) >= l.max(r) - y[imin];
    let (i, base) = if up {
        (imax, l.min(r))
    } else {
        (imin, l.max(r))
    };
    let height = y[i] - base;
    if height == 0.0 {
        return Err("the data have no peak: they are flat".into());
    }
    let half = base + height / 2.0;
    let left = crossing(x, y, i, -1, half);
    let right = crossing(x, y, i, 1, half);
    let span = x[x.len() - 1] - x[0];
    let fwhm = match (left, right) {
        (Some(a), Some(b)) => b - a,
        (Some(a), None) => 2.0 * (x[i] - a),
        (None, Some(b)) => 2.0 * (b - x[i]),
        (None, None) => span / 4.0,
    };
    if fwhm.is_nan() || fwhm <= 0.0 {
        return Err("the peak has no width: all points have the same x".into());
    }
    Ok(Peak {
        xc: x[i],
        fwhm,
        height,
        base,
    })
}

fn guess_sigmoid(x: &[f64], y: &[f64]) -> Result<Vec<f64>, String> {
    let (a1, a2) = (end_mean(y, false), end_mean(y, true));
    if a1 == a2 {
        return Err("the data have no step: both ends have the same level".into());
    }
    let at = |f: f64| crossing(x, y, 0, 1, a1 + f * (a2 - a1));
    let span = x[x.len() - 1] - x[0];
    let x0 = at(0.5).unwrap_or((x[0] + x[x.len() - 1]) / 2.0);
    // Between a quarter and three quarters of the step the logistic covers 2 ln 3 widths.
    let dx = match (at(0.25), at(0.75)) {
        (Some(a), Some(b)) if b > a => (b - a) / (2.0 * 3f64.ln()),
        _ => span / 10.0,
    };
    if dx.is_nan() || dx <= 0.0 {
        return Err("all points have the same x".into());
    }
    Ok(vec![a1, a2, x0, dx])
}

fn guess_power(x: &[f64], y: &[f64]) -> Result<Vec<f64>, String> {
    let sign = if y.iter().filter(|v| **v < 0.0).count() * 2 > y.len() {
        -1.0
    } else {
        1.0
    };
    let (lx, ly): (Vec<f64>, Vec<f64>) = x
        .iter()
        .zip(y)
        .filter(|(xv, yv)| **xv > 0.0 && **yv * sign > 0.0)
        .map(|(xv, yv)| (xv.ln(), (yv * sign).ln()))
        .unzip();
    if lx.len() < 2 {
        return Err("a power law needs at least two points with x > 0 and y of one sign".into());
    }
    let line = linear_fit(&[&lx], &ly, &Default::default())
        .map_err(|e| format!("no starting power law: {e}"))?;
    Ok(vec![
        sign * line.coefficients[0].exp(),
        line.coefficients[1],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(n: usize, a: f64, b: f64) -> Vec<f64> {
        (0..n)
            .map(|i| a + (b - a) * i as f64 / (n - 1) as f64)
            .collect()
    }

    /// The Jacobian agrees with central differences at an ordinary point of every model.
    #[test]
    fn jacobians_match_finite_differences() {
        let cases: Vec<(ModelKind, Vec<f64>)> = vec![
            (ModelKind::Linear, vec![1.5, -0.3]),
            (ModelKind::Poly(3), vec![1.0, -2.0, 0.5, 0.1]),
            (ModelKind::ExpDecay1, vec![2.0, 1.6, 0.05]),
            (ModelKind::ExpDecay2, vec![2.1, 1.6, 0.4, 6.5, 0.05]),
            (ModelKind::Gauss, vec![1.2, 0.8, 3.0, 0.1]),
            (ModelKind::Lorentz, vec![1.2, 0.8, 3.0, 0.1]),
            (ModelKind::Boltzmann, vec![1.0, 5.0, 0.7, 0.4]),
            (ModelKind::Power, vec![2.0, 1.7]),
        ];
        for (m, p) in cases {
            for x in [0.3, 1.1, 2.4] {
                let mut j = vec![0.0; p.len()];
                m.jacobian(x, &p, &mut j);
                for k in 0..p.len() {
                    let h = 1e-6 * p[k].abs().max(1.0);
                    let mut a = p.clone();
                    let mut b = p.clone();
                    a[k] += h;
                    b[k] -= h;
                    let fd = (m.eval(x, &a) - m.eval(x, &b)) / (2.0 * h);
                    assert!(
                        (fd - j[k]).abs() <= 1e-6 * fd.abs().max(1.0),
                        "{m:?} param {k} at x = {x}: analytic {} vs {fd}",
                        j[k]
                    );
                }
            }
        }
    }

    #[test]
    fn origin_forms_have_their_documented_meaning() {
        // Gauss: the area under the peak is A, the height A / (w sqrt(pi/2)).
        let p = [2.0, 0.5, 3.0, 0.0];
        let xs = grid(20001, -3.0, 7.0);
        let dx = xs[1] - xs[0];
        let area: f64 = xs
            .iter()
            .map(|&x| ModelKind::Gauss.eval(x, &p))
            .sum::<f64>()
            * dx;
        assert!((area - 3.0).abs() < 1e-6);
        // Lorentz: height 2A / (pi w), half of it at xc +- w/2.
        let p = [1.0, 0.4, 2.0, 0.0];
        let h = ModelKind::Lorentz.eval(1.0, &p);
        assert!((h - 2.0 * 2.0 / (std::f64::consts::PI * 0.4)).abs() < 1e-12);
        assert!((ModelKind::Lorentz.eval(1.2, &p) - h / 2.0).abs() < 1e-12);
        // Boltzmann: half way at x0, A1 on the left.
        let p = [1.0, 5.0, 0.7, 0.4];
        assert!((ModelKind::Boltzmann.eval(0.7, &p) - 3.0).abs() < 1e-12);
        assert!((ModelKind::Boltzmann.eval(-30.0, &p) - 1.0).abs() < 1e-12);
        assert!((ModelKind::Boltzmann.eval(1e6, &p) - 5.0).abs() < 1e-12);
    }

    fn close(got: &[f64], want: &[f64], rel: f64) -> bool {
        got.iter()
            .zip(want)
            .all(|(g, w)| (g - w).abs() <= rel * w.abs().max(0.05))
    }

    #[test]
    fn start_values_land_near_the_truth() {
        let x = grid(60, 0.0, 12.0);
        let truth = [2.0, 1.6, 0.05];
        let y: Vec<f64> = x
            .iter()
            .map(|&v| ModelKind::ExpDecay1.eval(v, &truth))
            .collect();
        let g = ModelKind::ExpDecay1.guess(&x, &y).unwrap();
        assert!(close(&g, &truth, 0.35), "{g:?}");

        let x = grid(80, -2.0, 6.0);
        let truth = [2.0, 0.8, 3.0, 0.1];
        for m in [ModelKind::Gauss, ModelKind::Lorentz] {
            let y: Vec<f64> = x.iter().map(|&v| m.eval(v, &truth)).collect();
            let g = m.guess(&x, &y).unwrap();
            assert!(close(&g[..2], &truth[..2], 0.25), "{m:?} {g:?}");
            assert!(close(&g[2..3], &truth[2..3], 0.5), "{m:?} {g:?}");
        }

        let truth = [1.0, 5.0, 0.7, 0.4];
        let y: Vec<f64> = x
            .iter()
            .map(|&v| ModelKind::Boltzmann.eval(v, &truth))
            .collect();
        let g = ModelKind::Boltzmann.guess(&x, &y).unwrap();
        assert!(close(&g, &truth, 0.25), "{g:?}");

        let x = grid(30, 0.5, 9.0);
        let truth = [2.0, 1.7];
        let y: Vec<f64> = x
            .iter()
            .map(|&v| ModelKind::Power.eval(v, &truth))
            .collect();
        let g = ModelKind::Power.guess(&x, &y).unwrap();
        assert!(close(&g, &truth, 1e-9), "{g:?}");
    }

    #[test]
    fn a_dip_is_found_as_well_as_a_peak() {
        let x = grid(80, -2.0, 6.0);
        let truth = [2.0, 0.8, -3.0, 5.0];
        let y: Vec<f64> = x
            .iter()
            .map(|&v| ModelKind::Gauss.eval(v, &truth))
            .collect();
        let g = ModelKind::Gauss.guess(&x, &y).unwrap();
        assert!(g[2] < 0.0 && (g[0] - 2.0).abs() < 0.2, "{g:?}");
    }

    #[test]
    fn guesses_refuse_data_they_cannot_read() {
        let x = grid(10, 0.0, 1.0);
        let flat = vec![3.0; 10];
        assert!(ModelKind::Gauss.guess(&x, &flat).is_err());
        assert!(ModelKind::ExpDecay1.guess(&x, &flat).is_err());
        assert!(ModelKind::Boltzmann.guess(&x, &flat).is_err());
        assert!(ModelKind::ExpDecay2.guess(&x[..3], &flat[..3]).is_err());
        assert!(ModelKind::Power.refuses(&[0.0, 1.0]).is_some());
        assert!(ModelKind::Power.refuses(&[0.5, 1.0]).is_none());
    }

    #[test]
    fn names_and_parameters_line_up() {
        for m in CATALOGUE {
            assert!(!m.name().is_empty());
            assert!(m.formula().starts_with("y = "));
        }
        assert_eq!(ModelKind::Poly(4).n_params(), 5);
        assert!(ModelKind::Poly(4).same_chip(&ModelKind::Poly(2)));
        assert!(!ModelKind::Gauss.same_chip(&ModelKind::Lorentz));
        assert_eq!(ModelKind::Poly(2).eval(2.0, &[1.0, 2.0, 3.0]), 17.0);
    }
}
