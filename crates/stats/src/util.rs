//! Cleaning input, compensated sums, moments, ranks and quadrature.

use crate::{Error, Result, is_missing};

/// The numbers of one sample and how many cells were missing.
pub(crate) struct Sample {
    pub x: Vec<f64>,
    pub missing: usize,
}

/// Refuse a value whose powers would overflow or underflow `f64`, where a
/// result would silently be wrong.
pub(crate) fn in_range(v: f64) -> Result<()> {
    if v.is_infinite() {
        return Err(Error::Infinite);
    }
    if v != 0.0 && !(1e-70..=1e70).contains(&v.abs()) {
        return crate::undefined(
            "A value lies outside 1e-70 to 1e70; rescale the data before testing it.",
        );
    }
    Ok(())
}

/// A confidence level must lie strictly between 0 and 1.
pub(crate) fn check_level(level: f64) -> Result<()> {
    if !(level > 0.0 && level < 1.0) {
        return crate::undefined("The confidence level must lie between 0 and 1.");
    }
    Ok(())
}

/// The spread below which differences between numbers of size `scale` are
/// rounding and not data.
pub(crate) fn rounding_unit(scale: f64) -> f64 {
    16.0 * f64::EPSILON * scale
}

pub(crate) fn largest(x: &[f64]) -> f64 {
    x.iter().fold(0.0, |m, v| m.max(v.abs()))
}

pub(crate) fn clean(data: &[f64]) -> Result<Sample> {
    let mut x = Vec::with_capacity(data.len());
    for &v in data {
        if is_missing(v) {
            continue;
        }
        in_range(v)?;
        x.push(v);
    }
    let missing = data.len() - x.len();
    Ok(Sample { x, missing })
}

/// Rows of several columns of one length, dropping every row with a missing
/// value. Returns the columns and the number of rows dropped.
pub(crate) fn complete(cols: &[&[f64]]) -> Result<(Vec<Vec<f64>>, usize)> {
    let len = cols.first().map_or(0, |c| c.len());
    if cols.iter().any(|c| c.len() != len) {
        return crate::undefined("The columns that belong together have different lengths.");
    }
    let mut out: Vec<Vec<f64>> = cols.iter().map(|_| Vec::with_capacity(len)).collect();
    let mut missing = 0;
    for i in 0..len {
        if cols.iter().any(|c| is_missing(c[i])) {
            missing += 1;
            continue;
        }
        for (o, c) in out.iter_mut().zip(cols) {
            in_range(c[i])?;
            o.push(c[i]);
        }
    }
    Ok((out, missing))
}

pub(crate) fn need(what: &'static str, need: usize, got: usize) -> Result<()> {
    if got < need {
        return Err(Error::TooFew { what, need, got });
    }
    Ok(())
}

/// Neumaier's compensated sum.
pub(crate) fn sum(values: impl IntoIterator<Item = f64>) -> f64 {
    let (mut s, mut c) = (0.0f64, 0.0f64);
    for x in values {
        let t = s + x;
        if s.abs() >= x.abs() {
            c += (s - t) + x;
        } else {
            c += (x - t) + s;
        }
        s = t;
    }
    s + c
}

/// Mean and central sums of powers, accurate for data far from zero: the mean
/// is refined by the mean of the deviations before the powers are summed.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Moments {
    pub n: usize,
    pub mean: f64,
    /// Sum of squared deviations.
    pub ss: f64,
    pub m3: f64,
    pub m4: f64,
}

impl Moments {
    /// Needs at least one value.
    pub fn of(x: &[f64]) -> Moments {
        let n = x.len();
        let nf = n as f64;
        if x.windows(2).all(|w| w[0] == w[1]) {
            let mean = x.first().copied().unwrap_or(0.0);
            return Moments {
                n,
                mean,
                ss: 0.0,
                m3: 0.0,
                m4: 0.0,
            };
        }
        // Deviations from a nearby value are exact or nearly so, which keeps
        // the digits of data with a large offset.
        let base = sum(x.iter().copied()) / nf;
        let shift = sum(x.iter().map(|&v| v - base)) / nf;
        let dev = |v: f64| (v - base) - shift;
        Moments {
            n,
            mean: base + shift,
            ss: sum(x.iter().map(|&v| dev(v).powi(2))),
            m3: sum(x.iter().map(|&v| dev(v).powi(3))),
            m4: sum(x.iter().map(|&v| dev(v).powi(4))),
        }
    }

    /// Sample variance (n - 1). Needs two values.
    pub fn var(&self) -> f64 {
        self.ss / (self.n - 1) as f64
    }

    pub fn sd(&self) -> f64 {
        self.var().sqrt()
    }
}

pub(crate) fn sorted(x: &[f64]) -> Vec<f64> {
    let mut v = x.to_vec();
    v.sort_unstable_by(f64::total_cmp);
    v
}

/// Median of sorted, non-empty data.
pub(crate) fn median_sorted(s: &[f64]) -> f64 {
    let n = s.len();
    if n % 2 == 1 {
        s[n / 2]
    } else {
        0.5 * s[n / 2 - 1] + 0.5 * s[n / 2]
    }
}

/// Midranks (1 based) and the sizes of the tied runs longer than one.
pub(crate) fn ranks(x: &[f64]) -> (Vec<f64>, Vec<usize>) {
    let mut order: Vec<usize> = (0..x.len()).collect();
    order.sort_unstable_by(|&a, &b| x[a].total_cmp(&x[b]));
    let mut r = vec![0.0; x.len()];
    let mut ties = Vec::new();
    let mut i = 0;
    while i < order.len() {
        let mut j = i + 1;
        while j < order.len() && x[order[j]] == x[order[i]] {
            j += 1;
        }
        let mid = (i + j + 1) as f64 / 2.0;
        for &k in &order[i..j] {
            r[k] = mid;
        }
        if j - i > 1 {
            ties.push(j - i);
        }
        i = j;
    }
    (r, ties)
}

/// Sum of `t^3 - t` over tied runs.
pub(crate) fn tie_sum(ties: &[usize]) -> f64 {
    ties.iter()
        .map(|&t| {
            let t = t as f64;
            t * t * t - t
        })
        .sum()
}

/// 16-point Gauss-Legendre nodes and weights on [-1, 1] (positive half).
const GL: [(f64, f64); 8] = [
    (0.095_012_509_837_637_44, 0.189_450_610_455_068_5),
    (0.281_603_550_779_258_9, 0.182_603_415_044_923_6),
    (0.458_016_777_657_227_4, 0.169_156_519_395_002_54),
    (0.617_876_244_402_643_8, 0.149_595_988_816_576_73),
    (0.755_404_408_355_003, 0.124_628_971_255_533_88),
    (0.865_631_202_387_831_8, 0.095_158_511_682_492_78),
    (0.944_575_023_073_232_6, 0.062_253_523_938_647_89),
    (0.989_400_934_991_649_9, 0.027_152_459_411_754_095),
];

/// Nodes and weights of composite Gauss-Legendre quadrature over `[a, b]`.
pub(crate) fn quad_nodes(a: f64, b: f64, panels: usize) -> Vec<(f64, f64)> {
    let h = (b - a) / panels as f64;
    let mut out = Vec::with_capacity(panels * 16);
    for p in 0..panels {
        let mid = a + h * (p as f64 + 0.5);
        for (x, w) in GL {
            out.push((mid - 0.5 * h * x, 0.5 * h * w));
            out.push((mid + 0.5 * h * x, 0.5 * h * w));
        }
    }
    out
}

/// Root of a monotone function by bisection on a bracket that is widened until
/// it holds the root.
pub(crate) fn solve(mut lo: f64, mut hi: f64, f: impl Fn(f64) -> f64) -> Option<f64> {
    let (mut flo, mut fhi) = (f(lo), f(hi));
    let mut step = (hi - lo).abs().max(1.0);
    for _ in 0..200 {
        if flo * fhi <= 0.0 {
            break;
        }
        if flo.abs() < fhi.abs() {
            lo -= step;
            flo = f(lo);
        } else {
            hi += step;
            fhi = f(hi);
        }
        step *= 2.0;
    }
    if !(flo * fhi <= 0.0) {
        return None;
    }
    // Secant steps kept inside the bracket (Illinois method).
    let mut side = 0;
    for _ in 0..200 {
        let mut x = (lo * fhi - hi * flo) / (fhi - flo);
        if !(x > lo && x < hi) {
            x = 0.5 * (lo + hi);
        }
        let fx = f(x);
        if fx.abs() <= 1e-13 || (hi - lo).abs() <= 1e-11 * (1.0 + x.abs()) {
            return Some(x);
        }
        if fx * flo > 0.0 {
            lo = x;
            flo = fx;
            if side == -1 {
                fhi *= 0.5;
            }
            side = -1;
        } else {
            hi = x;
            fhi = fx;
            if side == 1 {
                flo *= 0.5;
            }
            side = 1;
        }
    }
    Some(0.5 * (lo + hi))
}
