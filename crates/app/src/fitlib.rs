//! Origin's most used functions beyond the eight chips, under Origin's names, with Origin's
//! parameter names, order and conventions, so a report compares number for number. Each has an
//! analytic Jacobian (checked against central differences in the tests) and start values read
//! off the data. Voigt needs the Faddeeva function, computed here.

use crate::fitmodel::Unit;
use std::f64::consts::{LN_2, PI};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Func {
    Voigt,
    PsdVoigt1,
    GaussAmp,
    Logistic,
    DoseResp,
    Hill,
    ExpGro1,
    ExpDec3,
    Sine,
    LogNormal,
    Asymptotic1,
    Hyperbl,
}

pub const ALL: [Func; 12] = [
    Func::Voigt,
    Func::PsdVoigt1,
    Func::GaussAmp,
    Func::LogNormal,
    Func::Logistic,
    Func::DoseResp,
    Func::Hill,
    Func::ExpGro1,
    Func::ExpDec3,
    Func::Asymptotic1,
    Func::Hyperbl,
    Func::Sine,
];

impl Func {
    /// Origin's function name.
    pub fn name(self) -> &'static str {
        match self {
            Func::Voigt => "Voigt",
            Func::PsdVoigt1 => "PsdVoigt1",
            Func::GaussAmp => "GaussAmp",
            Func::Logistic => "Logistic",
            Func::DoseResp => "DoseResp",
            Func::Hill => "Hill",
            Func::ExpGro1 => "ExpGro1",
            Func::ExpDec3 => "ExpDec3",
            Func::Sine => "Sine",
            Func::LogNormal => "LogNormal",
            Func::Asymptotic1 => "Asymptotic1",
            Func::Hyperbl => "Hyperbl",
        }
    }

    pub fn from_name(s: &str) -> Option<Func> {
        ALL.into_iter().find(|f| f.name() == s)
    }

    pub fn formula(self) -> &'static str {
        match self {
            Func::Voigt => "y = y0 + A V(x - xc; wG, wL), a unit-area Voigt, wG and wL are FWHM",
            Func::PsdVoigt1 => {
                "y = y0 + A (mu (2/pi) w/(4 (x-xc)^2 + w^2) + (1-mu) sqrt(4 ln2/pi)/w exp(-4 ln2 (x-xc)^2/w^2))"
            }
            Func::GaussAmp => "y = y0 + A exp(-(x - xc)^2/(2 w^2))",
            Func::Logistic => "y = A2 + (A1 - A2)/(1 + (x/x0)^p)",
            Func::DoseResp => "y = A1 + (A2 - A1)/(1 + 10^((LOGx0 - x) p))",
            Func::Hill => "y = Vmax x^n/(k^n + x^n)",
            Func::ExpGro1 => "y = y0 + A1 exp(x/t1)",
            Func::ExpDec3 => "y = y0 + A1 exp(-x/t1) + A2 exp(-x/t2) + A3 exp(-x/t3)",
            Func::Sine => "y = A sin(pi (x - xc)/w)",
            Func::LogNormal => "y = y0 + A/(sqrt(2 pi) w x) exp(-ln(x/xc)^2/(2 w^2))",
            Func::Asymptotic1 => "y = a - b c^x",
            Func::Hyperbl => "y = P1 x/(P2 + x)",
        }
    }

    pub fn params(self) -> &'static [(&'static str, Unit)] {
        use Unit::{Other as O, X, Y};
        match self {
            Func::Voigt => &[("y0", Y), ("xc", X), ("A", O), ("wG", X), ("wL", X)],
            Func::PsdVoigt1 => &[("y0", Y), ("xc", X), ("A", O), ("w", X), ("mu", O)],
            Func::GaussAmp => &[("y0", Y), ("xc", X), ("w", X), ("A", Y)],
            Func::Logistic => &[("A1", Y), ("A2", Y), ("x0", X), ("p", O)],
            Func::DoseResp => &[("A1", Y), ("A2", Y), ("LOGx0", X), ("p", O)],
            Func::Hill => &[("Vmax", Y), ("k", X), ("n", O)],
            Func::ExpGro1 => &[("y0", Y), ("A1", Y), ("t1", X)],
            Func::ExpDec3 => &[
                ("y0", Y),
                ("A1", Y),
                ("t1", X),
                ("A2", Y),
                ("t2", X),
                ("A3", Y),
                ("t3", X),
            ],
            Func::Sine => &[("xc", X), ("w", X), ("A", Y)],
            Func::LogNormal => &[("y0", Y), ("xc", X), ("w", O), ("A", O)],
            Func::Asymptotic1 => &[("a", Y), ("b", Y), ("c", O)],
            Func::Hyperbl => &[("P1", Y), ("P2", X)],
        }
    }

    /// What the function needs of the x values.
    pub fn refuses(self, x: &[f64]) -> Option<String> {
        let any = |f: &dyn Fn(f64) -> bool| x.iter().any(|&v| f(v));
        match self {
            Func::LogNormal if any(&|v| v <= 0.0) => {
                Some("LogNormal needs x > 0 at every point".into())
            }
            Func::Logistic | Func::Hill if any(&|v| v < 0.0) => Some(format!(
                "{} needs x of 0 or more at every point",
                self.name()
            )),
            _ => None,
        }
    }

    pub fn eval(self, x: f64, p: &[f64]) -> f64 {
        match self {
            Func::Voigt => {
                let (v, _, _, _) = voigt(x - p[1], p[3], p[4]);
                p[0] + p[2] * v
            }
            Func::PsdVoigt1 => {
                let (l, g) = psd_parts(x - p[1], p[3]);
                p[0] + p[2] * (p[4] * l + (1.0 - p[4]) * g)
            }
            Func::GaussAmp => {
                let u = (x - p[1]) / p[2];
                p[0] + p[3] * (-0.5 * u * u).exp()
            }
            Func::Logistic => p[1] + (p[0] - p[1]) / (1.0 + (x / p[2]).powf(p[3])),
            Func::DoseResp => p[0] + (p[1] - p[0]) / (1.0 + 10f64.powf((p[2] - x) * p[3])),
            Func::Hill => p[0] * hill_fraction(x, p[1], p[2]),
            Func::ExpGro1 => p[0] + p[1] * (x / p[2]).exp(),
            Func::ExpDec3 => {
                p[0] + p[1] * (-x / p[2]).exp()
                    + p[3] * (-x / p[4]).exp()
                    + p[5] * (-x / p[6]).exp()
            }
            Func::Sine => p[2] * (PI * (x - p[0]) / p[1]).sin(),
            Func::LogNormal => p[0] + p[3] * lognormal(x, p[1], p[2]),
            Func::Asymptotic1 => p[0] - p[1] * p[2].powf(x),
            Func::Hyperbl => p[0] * x / (p[1] + x),
        }
    }

    pub fn jacobian(self, x: f64, p: &[f64], out: &mut [f64]) {
        match self {
            Func::Voigt => {
                let (v, dx, dg, dl) = voigt(x - p[1], p[3], p[4]);
                out[0] = 1.0;
                out[1] = -p[2] * dx;
                out[2] = v;
                out[3] = p[2] * dg;
                out[4] = p[2] * dl;
            }
            Func::PsdVoigt1 => {
                let (a, w, mu) = (p[2], p[3], p[4]);
                let d = x - p[1];
                let (l, g) = psd_parts(d, w);
                let q = 4.0 * d * d + w * w;
                out[0] = 1.0;
                out[1] = a * (mu * l * 8.0 * d / q + (1.0 - mu) * g * 8.0 * LN_2 * d / (w * w));
                out[2] = mu * l + (1.0 - mu) * g;
                out[3] = a
                    * (mu * l * (1.0 / w - 2.0 * w / q)
                        + (1.0 - mu) * g * (8.0 * LN_2 * d * d / (w * w) - 1.0) / w);
                out[4] = a * (l - g);
            }
            Func::GaussAmp => {
                let (w, a) = (p[2], p[3]);
                let u = (x - p[1]) / w;
                let e = (-0.5 * u * u).exp();
                out[0] = 1.0;
                out[1] = a * e * u / w;
                out[2] = a * e * u * u / w;
                out[3] = e;
            }
            Func::Logistic => {
                let (a1, a2, x0, pw) = (p[0], p[1], p[2], p[3]);
                let r = (x / x0).powf(pw);
                // s = 1 / (1 + r); s (1 - s) = r / (1 + r)^2 without overflow.
                let s = 1.0 / (1.0 + r);
                let ss = s * (1.0 - s);
                out[0] = s;
                out[1] = 1.0 - s;
                out[2] = (a1 - a2) * ss * pw / x0;
                out[3] = if x > 0.0 {
                    -(a1 - a2) * ss * (x / x0).ln()
                } else {
                    0.0
                };
            }
            Func::DoseResp => {
                let (a1, a2, x0, pw) = (p[0], p[1], p[2], p[3]);
                let s = 1.0 / (1.0 + 10f64.powf((x0 - x) * pw));
                let k = -(a2 - a1) * s * (1.0 - s) * std::f64::consts::LN_10;
                out[0] = 1.0 - s;
                out[1] = s;
                out[2] = k * pw;
                out[3] = k * (x0 - x);
            }
            Func::Hill => {
                let (v, k, n) = (p[0], p[1], p[2]);
                let f = hill_fraction(x, k, n);
                out[0] = f;
                out[1] = -v * f * (1.0 - f) * n / k;
                out[2] = if x > 0.0 {
                    v * f * (1.0 - f) * (x / k).ln()
                } else {
                    0.0
                };
            }
            Func::ExpGro1 => {
                let e = (x / p[2]).exp();
                out[0] = 1.0;
                out[1] = e;
                out[2] = -p[1] * e * x / (p[2] * p[2]);
            }
            Func::ExpDec3 => {
                out[0] = 1.0;
                for i in [1, 3, 5] {
                    let t = p[i + 1];
                    let e = (-x / t).exp();
                    out[i] = e;
                    out[i + 1] = p[i] * e * x / (t * t);
                }
            }
            Func::Sine => {
                let (xc, w, a) = (p[0], p[1], p[2]);
                let z = PI * (x - xc) / w;
                out[0] = -a * z.cos() * PI / w;
                out[1] = -a * z.cos() * z / w;
                out[2] = z.sin();
            }
            Func::LogNormal => {
                let (xc, w, a) = (p[1], p[2], p[3]);
                let f = lognormal(x, xc, w);
                let l = (x / xc).ln();
                out[0] = 1.0;
                out[1] = a * f * l / (w * w * xc);
                out[2] = a * f * (l * l / (w * w) - 1.0) / w;
                out[3] = f;
            }
            Func::Asymptotic1 => {
                let (b, c) = (p[1], p[2]);
                out[0] = 1.0;
                out[1] = -c.powf(x);
                out[2] = -b * x * c.powf(x - 1.0);
            }
            Func::Hyperbl => {
                let q = p[1] + x;
                out[0] = x / q;
                out[1] = -p[0] * x / (q * q);
            }
        }
    }
}

/// `x^n / (k^n + x^n)`.
fn hill_fraction(x: f64, k: f64, n: f64) -> f64 {
    if x == 0.0 {
        return if n > 0.0 { 0.0 } else { 1.0 };
    }
    1.0 / (1.0 + (k / x).powf(n))
}

/// The unit-area Lorentzian and Gaussian of FWHM `w` at distance `d`.
fn psd_parts(d: f64, w: f64) -> (f64, f64) {
    let l = (2.0 / PI) * w / (4.0 * d * d + w * w);
    let g = (4.0 * LN_2 / PI).sqrt() / w * (-4.0 * LN_2 * d * d / (w * w)).exp();
    (l, g)
}

fn lognormal(x: f64, xc: f64, w: f64) -> f64 {
    let l = (x / xc).ln();
    (-l * l / (2.0 * w * w)).exp() / ((2.0 * PI).sqrt() * w * x)
}

// -- Voigt ----------------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct C(f64, f64);

impl std::ops::Add for C {
    type Output = C;
    fn add(self, o: C) -> C {
        C(self.0 + o.0, self.1 + o.1)
    }
}
impl std::ops::Mul for C {
    type Output = C;
    fn mul(self, o: C) -> C {
        C(self.0 * o.0 - self.1 * o.1, self.0 * o.1 + self.1 * o.0)
    }
}
impl C {
    fn inv(self) -> C {
        let n = self.0 * self.0 + self.1 * self.1;
        C(self.0 / n, -self.1 / n)
    }
}

const WN: usize = 40;

/// Coefficients of Weideman's rational approximation (SIAM J. Numer. Anal. 31, 1994).
fn weideman() -> &'static (f64, [f64; WN]) {
    static A: OnceLock<(f64, [f64; WN])> = OnceLock::new();
    A.get_or_init(|| {
        let l = (WN as f64 / std::f64::consts::SQRT_2).sqrt();
        let m = 2 * WN;
        let mut a = [0.0; WN];
        for (n, an) in a.iter_mut().enumerate() {
            // The Fourier coefficient n+1 of exp(-t^2) (L^2 + t^2), t = L tan(theta/2);
            // the function is even in theta.
            let mut sum = l * l; // theta = 0
            for k in 1..m {
                let th = k as f64 * PI / m as f64;
                let t = l * (th / 2.0).tan();
                sum += 2.0 * (-t * t).exp() * (l * l + t * t) * ((n + 1) as f64 * th).cos();
            }
            *an = sum / (2 * m) as f64;
        }
        (l, a)
    })
}

/// The Faddeeva function `w(z) = exp(-z^2) erfc(-i z)` for `Im z >= 0`.
fn faddeeva(z: C) -> C {
    let sqrt_pi = PI.sqrt();
    if z.0.abs() + z.1 > 12.0 {
        // Laplace's continued fraction, converged far from the origin.
        let mut f = C(0.0, 0.0);
        for k in (1..=24).rev() {
            let q = C(z.0 + f.0, z.1 + f.1).inv();
            f = C(-0.5 * k as f64 * q.0, -0.5 * k as f64 * q.1);
        }
        let q = C(z.0 + f.0, z.1 + f.1).inv();
        return C(0.0, 1.0 / sqrt_pi) * q;
    }
    let (l, a) = weideman();
    let num = C(l - z.1, z.0); // L + i z
    let den = C(l + z.1, -z.0).inv(); // 1 / (L - i z)
    let zz = num * den;
    let mut p = C(0.0, 0.0);
    for &c in a.iter().rev() {
        p = p * zz + C(c, 0.0);
    }
    let t = p * den * den;
    C(2.0 * t.0, 2.0 * t.1) + C(den.0 / sqrt_pi, den.1 / sqrt_pi)
}

/// The unit-area Voigt profile at distance `d` for Gaussian and Lorentzian FWHM `wg`, `wl`,
/// with its derivatives by `d`, `wg` and `wl`. A width's sign is ignored.
fn voigt(d: f64, wg: f64, wl: f64) -> (f64, f64, f64, f64) {
    let (sg, sl) = (wg.signum(), if wl < 0.0 { -1.0 } else { 1.0 });
    let s = wg.abs() / (2.0 * (2.0 * LN_2).sqrt());
    let g = wl.abs() / 2.0;
    if s == 0.0 {
        return (f64::NAN, f64::NAN, f64::NAN, f64::NAN);
    }
    let k = 1.0 / (s * std::f64::consts::SQRT_2);
    let z = C(d * k, g * k);
    let w = faddeeva(z);
    // w'(z) = -2 z w + 2 i / sqrt(pi)
    let zw = z * w;
    let dw = C(-2.0 * zw.0, -2.0 * zw.1 + 2.0 / PI.sqrt());
    let norm = k / PI.sqrt();
    let v = w.0 * norm;
    // V = Re w(z) / (s sqrt(2 pi))
    let dv_d = dw.0 * k * norm;
    let dv_g = -dw.1 * k * norm;
    // dV/ds = -V/s - Re(w' z) / s * norm
    let dwz = dw * z;
    let dv_s = -(v + dwz.0 * norm) / s;
    (
        v,
        dv_d,
        sg * dv_s / (2.0 * (2.0 * LN_2).sqrt()),
        sl * dv_g / 2.0,
    )
}

// -- start values ---------------------------------------------------------------------------

/// The extreme that stands out from the ends: centre, full width at half height, height, base.
fn peak(x: &[f64], y: &[f64]) -> Result<(f64, f64, f64, f64), String> {
    let p = crate::fitmodel::peak(x, y)?;
    Ok((p.xc, p.fwhm, p.height, p.base))
}

fn ends(y: &[f64]) -> (f64, f64) {
    (
        crate::fitmodel::end_mean(y, false),
        crate::fitmodel::end_mean(y, true),
    )
}

/// The first x where `y` crosses the fraction `f` of the way from `a` to `b`.
fn at(x: &[f64], y: &[f64], a: f64, b: f64, f: f64) -> Option<f64> {
    crate::fitmodel::crossing(x, y, 0, 1, a + f * (b - a))
}

impl Func {
    /// Start values for data sorted by x.
    pub fn guess(self, x: &[f64], y: &[f64]) -> Result<Vec<f64>, String> {
        let n = x.len();
        let span = x[n - 1] - x[0];
        if span <= 0.0 {
            return Err("all points have the same x".into());
        }
        Ok(match self {
            Func::Voigt => {
                let (xc, fwhm, h, base) = peak(x, y)?;
                let w = fwhm / 1.6376;
                let a = h / voigt(0.0, w, w).0;
                vec![base, xc, a, w, w]
            }
            Func::PsdVoigt1 => {
                let (xc, w, h, base) = peak(x, y)?;
                let (l, g) = psd_parts(0.0, w);
                vec![base, xc, h / (0.5 * (l + g)), w, 0.5]
            }
            Func::GaussAmp => {
                let (xc, fwhm, h, base) = peak(x, y)?;
                vec![base, xc, fwhm / (8.0 * LN_2).sqrt(), h]
            }
            Func::LogNormal => {
                let (mode, fwhm, h, base) = peak(x, y)?;
                if mode <= 0.0 {
                    return Err("LogNormal needs the peak at x > 0".into());
                }
                let half = fwhm / 2.0;
                let w = (((mode + half) / (mode - half).max(mode * 0.05)).ln()
                    / (8.0 * LN_2).sqrt())
                .max(0.02);
                let xc = mode * (w * w).exp();
                vec![base, xc, w, h / lognormal(mode, xc, w)]
            }
            Func::Logistic => {
                let (a1, a2) = ends(y);
                if a1 == a2 {
                    return Err("the data have no step: both ends have the same level".into());
                }
                let x0 = at(x, y, a1, a2, 0.5)
                    .filter(|v| *v > 0.0)
                    .unwrap_or(x[0] + span / 2.0);
                let pw = match (at(x, y, a1, a2, 0.25), at(x, y, a1, a2, 0.75)) {
                    (Some(a), Some(b)) if a > 0.0 && b > a => 9f64.ln() / (b / a).ln(),
                    _ => 2.0,
                };
                vec![a1, a2, x0, pw]
            }
            Func::DoseResp => {
                let (l, r) = ends(y);
                if l == r {
                    return Err("the data have no step: both ends have the same level".into());
                }
                let x0 = at(x, y, l, r, 0.5).unwrap_or(x[0] + span / 2.0);
                let w = match (at(x, y, l, r, 0.25), at(x, y, l, r, 0.75)) {
                    (Some(a), Some(b)) if b > a => b - a,
                    _ => span / 5.0,
                };
                let pw = 9f64.log10() / w;
                // A1 is the bottom; a falling curve has a negative slope.
                vec![l.min(r), l.max(r), x0, if r > l { pw } else { -pw }]
            }
            Func::Hill => {
                let top = y.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                if top <= 0.0 {
                    return Err("a Hill curve needs positive y".into());
                }
                let k = crate::fitmodel::crossing(x, y, 0, 1, top / 2.0)
                    .filter(|v| *v > 0.0)
                    .unwrap_or(x[0] + span / 2.0);
                vec![top * 1.05, k, 1.5]
            }
            Func::ExpGro1 => {
                // A decay in -x.
                let rx: Vec<f64> = x.iter().rev().map(|v| -v).collect();
                let ry: Vec<f64> = y.iter().rev().copied().collect();
                let g = crate::fitmodel::ModelKind::ExpDecay1.guess(&rx, &ry)?;
                vec![g[2], g[0], g[1]]
            }
            Func::ExpDec3 => {
                let g = crate::fitmodel::ModelKind::ExpDecay2.guess(x, y)?;
                // Two phases, the slower split once more.
                vec![
                    g[4],
                    g[0],
                    g[1] / 2.0,
                    g[2] * 0.6,
                    g[3] / 2.0,
                    g[2] * 0.4,
                    g[3] * 2.0,
                ]
            }
            Func::Sine => guess_sine(x, y)?,
            Func::Asymptotic1 => guess_asymptotic(x, y)?,
            Func::Hyperbl => {
                // x / y = P2 / P1 + x / P1
                let (lx, ly): (Vec<f64>, Vec<f64>) = x
                    .iter()
                    .zip(y)
                    .filter(|(a, b)| **a != 0.0 && **b != 0.0)
                    .map(|(a, b)| (*a, a / b))
                    .unzip();
                let line = exodus_fit::linear_fit(&[&lx], &ly, &Default::default())
                    .map_err(|e| format!("no starting hyperbola: {e}"))?;
                let (b, m) = (line.coefficients[0], line.coefficients[1]);
                if m == 0.0 {
                    return Err("the data show no hyperbola".into());
                }
                vec![1.0 / m, b / m]
            }
        })
    }
}

/// The best sinusoid without offset over a scan of half periods, each solved linearly.
fn guess_sine(x: &[f64], y: &[f64]) -> Result<Vec<f64>, String> {
    let span = x[x.len() - 1] - x[0];
    let cycles_max = (x.len() as f64 / 2.0).clamp(1.0, 400.0);
    let mut best: Option<(f64, f64, f64, f64)> = None;
    let steps = (cycles_max * 8.0) as usize;
    for i in 1..=steps {
        let w = span / (2.0 * i as f64 / 8.0);
        let k = PI / w;
        let (mut ss, mut cc, mut sc, mut sy, mut cy) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (&xv, &yv) in x.iter().zip(y) {
            let (s, c) = (k * xv).sin_cos();
            ss += s * s;
            cc += c * c;
            sc += s * c;
            sy += s * yv;
            cy += c * yv;
        }
        let det = ss * cc - sc * sc;
        if det.is_nan() || det <= 1e-9 * ss * cc {
            continue;
        }
        let a = (sy * cc - cy * sc) / det;
        let b = (cy * ss - sy * sc) / det;
        // The residual falls by what the two terms explain.
        let explained = a * sy + b * cy;
        if best.is_none_or(|p| explained > p.0) {
            best = Some((explained, w, a, b));
        }
    }
    let (_, w, a, b) = best.ok_or("no periodic part found")?;
    // a sin(kx) + b cos(kx) = A sin(k (x - xc))
    let amp = a.hypot(b);
    let xc = -b.atan2(a) * w / PI;
    Ok(vec![xc, w, amp])
}

/// `y = a - b c^x` from the means of the three thirds.
fn guess_asymptotic(x: &[f64], y: &[f64]) -> Result<Vec<f64>, String> {
    let t = x.len() / 3;
    if t == 0 {
        return Err("too few points".into());
    }
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    let n = x.len();
    let (x1, x2) = (mean(&x[..t]), mean(&x[(n - t) / 2..(n - t) / 2 + t]));
    let (y1, y2, y3) = (
        mean(&y[..t]),
        mean(&y[(n - t) / 2..(n - t) / 2 + t]),
        mean(&y[n - t..]),
    );
    let h = x2 - x1;
    let q = (y3 - y2) / (y2 - y1);
    let c = if q > 0.0 && q != 1.0 && h > 0.0 {
        q.powf(1.0 / h)
    } else {
        (-3.0 / (x[n - 1] - x[0])).exp()
    };
    // With c known, a and b are linear.
    let cx: Vec<f64> = x.iter().map(|&v| c.powf(v)).collect();
    let line = exodus_fit::linear_fit(&[&cx], y, &Default::default())
        .map_err(|e| format!("no starting curve: {e}"))?;
    Ok(vec![line.coefficients[0], -line.coefficients[1], c])
}

#[cfg(test)]
mod tests {
    use super::*;

    const CASES: [(Func, &[f64], (f64, f64)); 12] = [
        (Func::Voigt, &[0.2, 2.0, 3.0, 0.7, 0.4], (-2.0, 6.0)),
        (Func::PsdVoigt1, &[0.2, 2.0, 3.0, 0.8, 0.4], (-2.0, 6.0)),
        (Func::GaussAmp, &[0.2, 2.0, 0.6, 3.0], (-2.0, 6.0)),
        (Func::Logistic, &[1.0, 4.0, 3.0, 4.0], (0.1, 8.0)),
        (Func::DoseResp, &[1.0, 4.0, 3.0, -0.8], (0.0, 7.0)),
        (Func::Hill, &[5.0, 2.0, 2.5], (0.05, 10.0)),
        (Func::ExpGro1, &[1.0, 0.5, 2.0], (0.0, 8.0)),
        (
            Func::ExpDec3,
            &[0.1, 2.0, 0.3, 1.5, 2.0, 1.0, 12.0],
            (0.0, 30.0),
        ),
        (Func::Sine, &[0.7, 1.3, 2.0], (0.0, 10.0)),
        (Func::LogNormal, &[0.2, 2.0, 0.4, 3.0], (0.2, 8.0)),
        (Func::Asymptotic1, &[5.0, 3.0, 0.6], (0.0, 10.0)),
        (Func::Hyperbl, &[5.0, 2.0], (0.1, 12.0)),
    ];

    #[test]
    fn jacobians_match_finite_differences() {
        for (f, p, (a, b)) in CASES {
            for i in 0..9 {
                let x = a + (b - a) * (i as f64 + 0.37) / 9.0;
                let mut j = vec![0.0; p.len()];
                f.jacobian(x, p, &mut j);
                for k in 0..p.len() {
                    let h = 1e-5 * p[k].abs().max(1.0);
                    let at = |d: f64| {
                        let mut q = p.to_vec();
                        q[k] += d;
                        f.eval(x, &q)
                    };
                    let fd = (8.0 * (at(h) - at(-h)) - (at(2.0 * h) - at(-2.0 * h))) / (12.0 * h);
                    assert!(
                        (fd - j[k]).abs() <= 1e-6 * fd.abs().max(1.0),
                        "{f:?} param {k} at x = {x}: analytic {} vs {fd}",
                        j[k]
                    );
                }
            }
        }
    }

    #[test]
    fn faddeeva_matches_known_values() {
        // w(0) = 1; w(i) = e erfc(1); the real axis is exp(-x^2) in its real part.
        let close = |a: f64, b: f64| (a - b).abs() <= 2e-13 * b.abs().max(1e-3);
        assert!(close(faddeeva(C(0.0, 0.0)).0, 1.0));
        assert!(close(faddeeva(C(0.0, 1.0)).0, 0.427_583_576_155_807));
        for x in [0.5, 1.0, 3.0] {
            let w = faddeeva(C(x, 0.0));
            assert!((w.0 - (-x * x).exp()).abs() < 1e-13, "{x}: {}", w.0);
        }
        // Both sides of the switch to the continued fraction agree.
        let (a, b) = (faddeeva(C(11.999999, 0.0)), faddeeva(C(12.000001, 0.0)));
        assert!((a.1 - b.1).abs() < 1e-8, "{} {}", a.1, b.1);
    }

    #[test]
    fn voigt_has_unit_area_and_its_limits() {
        // Area over a wide range: the Lorentzian tails beyond it are 2 g / (pi R).
        let (wg, wl) = (1.0, 0.5);
        let (r, n) = (400.0, 400_000);
        let dx = 2.0 * r / n as f64;
        let area: f64 = (0..n)
            .map(|i| voigt(-r + (i as f64 + 0.5) * dx, wg, wl).0 * dx)
            .sum();
        assert!((area + wl / (PI * r) - 1.0).abs() < 1e-6, "{area}");
        // wL = 0 is the Gaussian.
        let (_, g) = psd_parts(0.3, 1.0);
        assert!((voigt(0.3, 1.0, 0.0).0 - g).abs() < 1e-12);
    }

    #[test]
    fn start_values_lead_every_function_home() {
        use exodus_fit::{Data, FitSettings, Param, Weighting, fit};
        for (f, truth, (a, b)) in CASES {
            let x: Vec<f64> = (0..200).map(|i| a + (b - a) * i as f64 / 199.0).collect();
            let y: Vec<f64> = x
                .iter()
                .enumerate()
                .map(|(i, &v)| f.eval(v, truth) + 2e-4 * ((i * 7919 % 101) as f64 / 50.0 - 1.0))
                .collect();
            let g = f.guess(&x, &y).unwrap_or_else(|e| panic!("{f:?}: {e}"));
            let m = crate::fitmodel::ModelKind::Lib(f);
            let r = fit(
                &crate::fitmodel::FitModel(&m),
                &Data::new(x.clone(), y),
                &g.iter().map(|&v| Param::new(v)).collect::<Vec<_>>(),
                &Weighting::None,
                &FitSettings::default(),
            )
            .unwrap_or_else(|e| panic!("{f:?}: {e} from {g:?}"));
            assert!(r.converged, "{f:?}: {:?} from {g:?}", r.termination);
            assert!(
                r.chi2 < 200.0 * 4e-8,
                "{f:?}: chi2 {} {:?}",
                r.chi2,
                r.params
            );
        }
    }
}
