//! Arithmetic between curves whose X values differ, and normalization.
//!
//! The other curve is interpolated onto the grid with a [`Method`]; where it has no data the
//! result is [`MISSING`], never an extrapolation.

use crate::error::parameter;
use crate::interp::{Interpolator, Method};
use crate::{Curve, Error, MISSING, calculus, is_missing};

/// Operation of [`combine`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Add,
    Subtract,
    Multiply,
    Divide,
}

/// A curve computed from two others, on the X of the first.
#[derive(Clone, Debug, PartialEq)]
pub struct Combined {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    /// Points where `b` has no data.
    pub n_outside: usize,
    /// Points where the divisor was zero.
    pub n_zero_divisor: usize,
}

/// `a (op) b`, on the X of `a`. Both need one Y per X. The curves must overlap.
pub fn combine(a: &Curve, b: &Curve, op: Operation, method: Method) -> Result<Combined, Error> {
    a.require_strict()?;
    let other = Interpolator::new(b, method)?;
    let (mut n_outside, mut n_zero_divisor) = (0, 0);
    let y: Vec<f64> = a
        .x()
        .iter()
        .zip(a.y())
        .map(|(&x, &ya)| {
            let Some(yb) = other.eval(x) else {
                n_outside += 1;
                return MISSING;
            };
            let v = match op {
                Operation::Add => ya + yb,
                Operation::Subtract => ya - yb,
                Operation::Multiply => ya * yb,
                Operation::Divide if yb == 0.0 => {
                    n_zero_divisor += 1;
                    return MISSING;
                }
                Operation::Divide => ya / yb,
            };
            if v.is_finite() { v } else { MISSING }
        })
        .collect();
    if n_outside == a.len() {
        return Err(Error::Undetermined(
            "the two curves have no X range in common".into(),
        ));
    }
    Ok(Combined {
        x: a.x().to_vec(),
        y,
        n_outside,
        n_zero_divisor,
    })
}

/// An even grid over the X range that all curves share, with the finest median step of any
/// of them. Refused when they share no range or the grid would exceed 10 million points.
pub fn common_grid(curves: &[Curve]) -> Result<Vec<f64>, Error> {
    let mut from = f64::NEG_INFINITY;
    let mut to = f64::INFINITY;
    let mut step = f64::INFINITY;
    for c in curves {
        c.require(2)?;
        c.require_strict()?;
        from = from.max(c.x()[0]);
        to = to.min(c.x()[c.len() - 1]);
        let mut d: Vec<f64> = c.x().windows(2).map(|w| w[1] - w[0]).collect();
        let mid = d.len() / 2;
        step = step.min(*d.select_nth_unstable_by(mid, f64::total_cmp).1);
    }
    if curves.is_empty() || from >= to {
        return Err(Error::Undetermined(
            "the curves have no X range in common".into(),
        ));
    }
    let n = ((to - from) / step).round().max(1.0);
    if n > 1e7 {
        return parameter("the common grid would have more than 10 million points; give a grid");
    }
    let n = n as usize;
    Ok((0..=n)
        .map(|i| {
            if i == n {
                to
            } else {
                from + (to - from) * i as f64 / n as f64
            }
        })
        .collect())
}

/// Point by point statistics of several curves on one grid.
#[derive(Clone, Debug, PartialEq)]
pub struct Average {
    /// Mean of the curves that have data there, [`MISSING`] where too few have.
    pub mean: Vec<f64>,
    /// Sample standard deviation (divisor `n - 1`), [`MISSING`] where `n < 2`.
    pub sd: Vec<f64>,
    /// Standard error of the mean, `sd / sqrt(n)`, [`MISSING`] where `n < 2`.
    pub se: Vec<f64>,
    /// Curves that have data at each grid place.
    pub n: Vec<usize>,
}

/// Average curves on a grid. With `require_all` a place has a mean only when every curve has
/// data there; without it, the mean of those that do (see [`Average::n`], it changes along
/// the grid and can make steps).
pub fn average(
    curves: &[Curve],
    grid: &[f64],
    method: Method,
    require_all: bool,
) -> Result<Average, Error> {
    if curves.is_empty() {
        return Err(Error::TooFew { need: 1, have: 0 });
    }
    let all: Vec<Interpolator> = curves
        .iter()
        .map(|c| Interpolator::new(c, method))
        .collect::<Result<_, _>>()?;
    let mut out = Average {
        mean: Vec::with_capacity(grid.len()),
        sd: Vec::with_capacity(grid.len()),
        se: Vec::with_capacity(grid.len()),
        n: Vec::with_capacity(grid.len()),
    };
    for &g in grid {
        // Welford's running mean and sum of squares (Technometrics 4 (1962) 419).
        let (mut n, mut mean, mut m2) = (0usize, 0.0, 0.0);
        for v in all.iter().filter_map(|i| i.eval(g)) {
            n += 1;
            let d = v - mean;
            mean += d / n as f64;
            m2 += d * (v - mean);
        }
        let enough = n > 0 && (!require_all || n == all.len());
        let sd = (enough && n > 1).then(|| (m2 / (n - 1) as f64).sqrt());
        out.mean.push(if enough { mean } else { MISSING });
        out.sd.push(sd.unwrap_or(MISSING));
        out.se.push(sd.map_or(MISSING, |s| s / (n as f64).sqrt()));
        out.n.push(n);
    }
    Ok(out)
}

/// What [`normalize`] scales to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Normalization {
    /// `y / max(y)`; refused when the maximum is not positive.
    Maximum,
    /// `(y - min) / (max - min)`.
    Range,
    /// `y / integral(y)` (trapezoid rule over X); refused when the integral is not positive.
    Area,
    /// `y / y(x0)`, `y(x0)` by linear interpolation.
    ValueAt(f64),
    /// `(y - mean) / sd`, sample standard deviation.
    ZScore,
}

/// The normalized Y of every point. Missing rows stay missing through [`Curve::scatter`].
pub fn normalize(c: &Curve, how: Normalization) -> Result<Vec<f64>, Error> {
    let y = c.y();
    let flat = || Error::Undetermined("cannot normalize: the divisor is zero or negative".into());
    let max = y.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let min = y.iter().copied().fold(f64::INFINITY, f64::min);
    let (shift, scale) = match how {
        Normalization::Maximum => (0.0, max),
        Normalization::Range => (min, max - min),
        Normalization::Area => {
            c.require(2)?;
            (0.0, calculus::trapezoid(c))
        }
        Normalization::ValueAt(x0) => {
            if is_missing(x0) {
                return parameter("the reference X is missing");
            }
            let at = Interpolator::new(c, Method::Linear)?;
            let (from, to) = at.range();
            let v = at.eval(x0).ok_or(Error::Outside { x: x0, from, to })?;
            (0.0, v)
        }
        Normalization::ZScore => {
            c.require(2)?;
            let s = exodus_fit::summarize(y)?;
            (s.mean, s.std_dev.unwrap_or(0.0))
        }
    };
    // A negative reference value is a legitimate divisor, zero is not.
    let ok = match how {
        Normalization::ValueAt(_) => scale != 0.0,
        _ => scale > 0.0,
    };
    if !ok || !scale.is_finite() {
        return Err(flat());
    }
    Ok(y.iter().map(|v| (v - shift) / scale).collect())
}
