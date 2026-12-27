//! Derivative and integral of a sampled curve.
//!
//! The Savitzky-Golay derivative (for noisy data) is
//! [`crate::smooth::savitzky_golay`] with `derivative > 0`.

use crate::error::parameter;
use crate::{Curve, Error};

/// First derivative `dy/dx` at every point.
///
/// Inside, the three point formula for uneven grids, exact for a parabola (Fornberg,
/// Math. Comp. 51 (1988) 699), with `h = x[i] - x[i-1]` and `k = x[i+1] - x[i]`:
///
/// `y' = -k/(h(h+k)) y[i-1] + (k-h)/(hk) y[i] + h/(k(h+k)) y[i+1]`
///
/// At the ends the one sided three point formula of the same order (with two points, their
/// slope). This is `numpy.gradient(y, x, edge_order=2)`. Needs one Y per X.
pub fn derivative(c: &Curve) -> Result<Vec<f64>, Error> {
    c.require(2)?;
    c.require_strict()?;
    let (x, y, n) = (c.x(), c.y(), c.len());
    if n == 2 {
        let s = (y[1] - y[0]) / (x[1] - x[0]);
        return Ok(vec![s, s]);
    }
    // All three point formulas are written with differences of y, so that a large constant
    // offset cancels exactly.
    let mut d = Vec::with_capacity(n);
    let (h, k) = (x[1] - x[0], x[2] - x[1]);
    d.push((h + k) / (h * k) * (y[1] - y[0]) - h / (k * (h + k)) * (y[2] - y[0]));
    for i in 1..n - 1 {
        let (h, k) = (x[i] - x[i - 1], x[i + 1] - x[i]);
        let (left, right) = (y[i] - y[i - 1], y[i + 1] - y[i]);
        d.push((k / h * left + h / k * right) / (h + k));
    }
    let (h, k) = (x[n - 2] - x[n - 3], x[n - 1] - x[n - 2]);
    d.push(k / (h * (h + k)) * (y[n - 3] - y[n - 1]) - (h + k) / (h * k) * (y[n - 2] - y[n - 1]));
    Ok(d)
}

/// The integral of the whole curve by the trapezoid rule, `sum (x[i+1]-x[i])(y[i]+y[i+1])/2`.
/// Uneven spacing is exact for piecewise linear data. Kept duplicates add a step of width
/// zero and change nothing else.
pub fn trapezoid(c: &Curve) -> f64 {
    cumulative(c).last().copied().unwrap_or(0.0)
}

/// The running trapezoid integral from the first point: one value per point, the first zero.
/// The sum is compensated (Neumaier), so it does not drift on long curves.
pub fn cumulative(c: &Curve) -> Vec<f64> {
    let (x, y) = (c.x(), c.y());
    let mut out = Vec::with_capacity(c.len());
    let mut sum = Sum::default();
    out.push(0.0);
    for i in 1..c.len() {
        sum.add((x[i] - x[i - 1]) * 0.5 * (y[i] + y[i - 1]));
        out.push(sum.value());
    }
    out
}

/// A compensated sum (Neumaier, Z. Angew. Math. Mech. 54 (1974) 39).
#[derive(Clone, Copy, Default)]
pub(crate) struct Sum {
    s: f64,
    c: f64,
}

impl Sum {
    pub(crate) fn add(&mut self, v: f64) {
        let t = self.s + v;
        self.c += if self.s.abs() >= v.abs() {
            (self.s - t) + v
        } else {
            (v - t) + self.s
        };
        self.s = t;
    }

    pub(crate) fn value(self) -> f64 {
        self.s + self.c
    }
}

/// The reference the area is measured from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reference {
    /// The line `y = 0`.
    Zero,
    /// The straight line between the curve at the lower and at the upper limit.
    Chord,
}

/// The area between two limits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    /// Parts above the reference count positive, parts below negative.
    pub signed: f64,
    /// Every part counts positive: `positive + negative`.
    pub absolute: f64,
    /// Area above the reference.
    pub positive: f64,
    /// Area below the reference, as a positive number.
    pub negative: f64,
}

/// Area between the curve and `reference` from `from` to `to`.
///
/// The curve is taken as piecewise linear: the ends are interpolated linearly, and a segment
/// that crosses the reference is split at the crossing. Limits outside the data are
/// refused ([`Error::Outside`]), never extrapolated. Needs one Y per X.
pub fn area(c: &Curve, from: f64, to: f64, reference: Reference) -> Result<Area, Error> {
    c.require(2)?;
    c.require_strict()?;
    if !(from.is_finite() && to.is_finite() && from < to) {
        return parameter("the lower limit must be below the upper limit");
    }
    let (x, y) = (c.x(), c.y());
    let (first, last) = (x[0], x[c.len() - 1]);
    for v in [from, to] {
        if v < first || v > last {
            return Err(Error::Outside {
                x: v,
                from: first,
                to: last,
            });
        }
    }
    let at = |v: f64| {
        let i = x.partition_point(|&p| p <= v).clamp(1, x.len() - 1);
        y[i - 1] + (y[i] - y[i - 1]) * (v - x[i - 1]) / (x[i] - x[i - 1])
    };
    let (y0, y1) = (at(from), at(to));
    let base = |v: f64| match reference {
        Reference::Zero => 0.0,
        Reference::Chord => y0 + (y1 - y0) * (v - from) / (to - from),
    };
    let (mut positive, mut negative) = (Sum::default(), Sum::default());
    let inner = x.partition_point(|&p| p <= from)..x.partition_point(|&p| p < to);
    let mut prev = (from, y0 - base(from));
    for next in inner
        .map(|i| (x[i], y[i] - base(x[i])))
        .chain([(to, y1 - base(to))])
    {
        let ((xa, a), (xb, b)) = (prev, next);
        let w = xb - xa;
        if a >= 0.0 && b >= 0.0 {
            positive.add(w * 0.5 * (a + b));
        } else if a <= 0.0 && b <= 0.0 {
            negative.add(-w * 0.5 * (a + b));
        } else {
            let cross = w * a / (a - b);
            let (left, right) = (0.5 * cross * a, 0.5 * (w - cross) * b);
            positive.add(left.max(right));
            negative.add(-left.min(right));
        }
        prev = next;
    }
    let (positive, negative) = (positive.value(), negative.value());
    Ok(Area {
        signed: positive - negative,
        absolute: positive + negative,
        positive,
        negative,
    })
}
