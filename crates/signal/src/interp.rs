//! One dimensional interpolation. Nothing here extrapolates: a place outside the data has no
//! value.

use crate::{Curve, Error, MISSING};

/// How values between the points are formed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// Straight lines.
    Linear,
    /// Monotone piecewise cubic Hermite (Fritsch and Carlson, SIAM J. Numer. Anal. 17 (1980)
    /// 238, with the weighted harmonic mean slopes of Fritsch and Butland, SIAM J. Sci. Stat.
    /// Comput. 5 (1984) 300). No overshoot; `scipy.interpolate.PchipInterpolator`.
    Monotone,
    /// Cubic spline with zero second derivative at both ends (de Boor, A Practical Guide to
    /// Splines, 1978). `CubicSpline(bc_type="natural")`.
    NaturalSpline,
    /// Akima's local cubic (J. ACM 17 (1970) 589), little overshoot near steps.
    /// `scipy.interpolate.Akima1DInterpolator`.
    Akima,
}

/// A curve prepared for evaluation between its points.
#[derive(Clone, Debug)]
pub struct Interpolator {
    x: Vec<f64>,
    y: Vec<f64>,
    /// Slope at each point, empty for [`Method::Linear`].
    slope: Vec<f64>,
}

impl Interpolator {
    /// Needs one Y per X and two points (three for [`Method::NaturalSpline`] to differ from
    /// a line, which two points still give).
    pub fn new(c: &Curve, method: Method) -> Result<Interpolator, Error> {
        c.require(2)?;
        c.require_strict()?;
        let (x, y, n) = (c.x(), c.y(), c.len());
        let h: Vec<f64> = x.windows(2).map(|w| w[1] - w[0]).collect();
        let m: Vec<f64> = (0..n - 1).map(|i| (y[i + 1] - y[i]) / h[i]).collect();
        let slope = match method {
            Method::Linear => Vec::new(),
            _ if n == 2 => vec![m[0], m[0]],
            Method::Monotone => monotone_slopes(&h, &m),
            Method::NaturalSpline => spline_slopes(&h, &m),
            Method::Akima => akima_slopes(&m),
        };
        Ok(Interpolator {
            x: x.to_vec(),
            y: y.to_vec(),
            slope,
        })
    }

    /// The value at `at`, `None` outside the data (or for a missing `at`).
    pub fn eval(&self, at: f64) -> Option<f64> {
        let n = self.x.len();
        if !(at >= self.x[0] && at <= self.x[n - 1]) || crate::is_missing(at) {
            return None;
        }
        let i = self.x.partition_point(|&p| p <= at).clamp(1, n - 1) - 1;
        let h = self.x[i + 1] - self.x[i];
        let t = (at - self.x[i]) / h;
        let (a, b) = (self.y[i], self.y[i + 1]);
        if t == 1.0 {
            return Some(b);
        }
        if self.slope.is_empty() {
            return Some(a + t * (b - a));
        }
        // Cubic Hermite, written around the left value.
        let d = b - a;
        let (s0, s1) = (self.slope[i] * h, self.slope[i + 1] * h);
        Some(a + t * (s0 + t * (3.0 * d - 2.0 * s0 - s1 + t * (s0 + s1 - 2.0 * d))))
    }

    /// Values on a grid. Grid places outside the data hold [`MISSING`].
    pub fn onto(&self, grid: &[f64]) -> Vec<f64> {
        grid.iter()
            .map(|&g| self.eval(g).unwrap_or(MISSING))
            .collect()
    }

    /// First and last X of the data.
    pub fn range(&self) -> (f64, f64) {
        (self.x[0], self.x[self.x.len() - 1])
    }
}

fn monotone_slopes(h: &[f64], m: &[f64]) -> Vec<f64> {
    let n = m.len() + 1;
    let mut d = vec![0.0; n];
    for i in 1..n - 1 {
        if m[i - 1] * m[i] > 0.0 {
            let (w1, w2) = (2.0 * h[i] + h[i - 1], h[i] + 2.0 * h[i - 1]);
            d[i] = (w1 + w2) / (w1 / m[i - 1] + w2 / m[i]);
        }
    }
    // Three point end slope, limited so that the first piece stays monotone.
    let end = |h0: f64, h1: f64, m0: f64, m1: f64| {
        let d = ((2.0 * h0 + h1) * m0 - h0 * m1) / (h0 + h1);
        if d * m0 <= 0.0 {
            0.0
        } else if m0 * m1 < 0.0 && d.abs() > 3.0 * m0.abs() {
            3.0 * m0
        } else {
            d
        }
    };
    d[0] = end(h[0], h[1], m[0], m[1]);
    d[n - 1] = end(h[n - 2], h[n - 3], m[n - 2], m[n - 3]);
    d
}

fn spline_slopes(h: &[f64], m: &[f64]) -> Vec<f64> {
    let n = m.len() + 1;
    // Tridiagonal system for the slopes s: continuity of the second derivative inside, zero
    // second derivative at the ends. Diagonally dominant, so plain elimination is stable.
    let mut diag = vec![0.0; n];
    let mut upper = vec![0.0; n];
    let mut rhs = vec![0.0; n];
    diag[0] = 2.0;
    upper[0] = 1.0;
    rhs[0] = 3.0 * m[0];
    for i in 1..n {
        let (lower, d, u, r) = if i < n - 1 {
            (
                h[i],
                2.0 * (h[i - 1] + h[i]),
                h[i - 1],
                3.0 * (h[i] * m[i - 1] + h[i - 1] * m[i]),
            )
        } else {
            (1.0, 2.0, 0.0, 3.0 * m[n - 2])
        };
        let f = lower / diag[i - 1];
        diag[i] = d - f * upper[i - 1];
        upper[i] = u;
        rhs[i] = r - f * rhs[i - 1];
    }
    let mut s = vec![0.0; n];
    s[n - 1] = rhs[n - 1] / diag[n - 1];
    for i in (0..n - 1).rev() {
        s[i] = (rhs[i] - upper[i] * s[i + 1]) / diag[i];
    }
    s
}

fn akima_slopes(m: &[f64]) -> Vec<f64> {
    let n = m.len() + 1;
    // Two secant slopes are extrapolated at each end, as in Akima's paper.
    let mut s = vec![0.0; n + 3];
    s[2..n + 1].copy_from_slice(m);
    s[1] = 2.0 * s[2] - s[3];
    s[0] = 2.0 * s[1] - s[2];
    s[n + 1] = 2.0 * s[n] - s[n - 1];
    s[n + 2] = 2.0 * s[n + 1] - s[n];
    let weights: Vec<(f64, f64)> = (0..n)
        .map(|i| ((s[i + 3] - s[i + 2]).abs(), (s[i + 1] - s[i]).abs()))
        .collect();
    let largest = weights.iter().fold(0.0f64, |a, w| a.max(w.0 + w.1));
    (0..n)
        .map(|i| {
            let (w1, w2) = weights[i];
            if w1 + w2 > 1e-9 * largest {
                (w1 * s[i + 1] + w2 * s[i + 2]) / (w1 + w2)
            } else {
                0.5 * (s[i + 3] + s[i])
            }
        })
        .collect()
}
