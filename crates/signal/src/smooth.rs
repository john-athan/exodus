//! Smoothing. Every function returns one value per point of the [`Curve`]; missing rows stay
//! missing through [`Curve::scatter`] and do not take part.

use crate::calculus::Sum;
use crate::error::parameter;
use crate::spectrum::{Band, Edge, filter};
use crate::{Curve, Error, MISSING};

fn check_window(c: &Curve, window: usize) -> Result<usize, Error> {
    if window.is_multiple_of(2) {
        return parameter("the window must be an odd number of points");
    }
    c.require(window)?;
    Ok(window / 2)
}

/// Savitzky-Golay smoothing and differentiation: at each point a polynomial of degree
/// `order` is fitted by least squares to `window` points, and its value (or its
/// `derivative`th derivative) at the point is returned (Savitzky and Golay, Anal. Chem. 36
/// (1964) 1627; corrections in Steinier et al., Anal. Chem. 44 (1972) 1906).
///
/// * The fit uses the actual X values, so uneven spacing is handled exactly. For even
///   spacing the result is the classic convolution.
/// * Edges: the first and last `window / 2` points are evaluated on the polynomial of the
///   first and last full window (`scipy.signal.savgol_filter(mode="interp")`).
/// * A polynomial of degree `order` or less comes back unchanged, everywhere.
/// * Duplicate X is allowed while every window holds more than `order` distinct values.
pub fn savitzky_golay(
    c: &Curve,
    window: usize,
    order: usize,
    derivative: usize,
) -> Result<Vec<f64>, Error> {
    let half = check_window(c, window)?;
    if order >= window {
        return parameter("the polynomial order must be below the window length");
    }
    if order > 10 {
        return parameter("polynomial orders above 10 are numerically meaningless here");
    }
    if derivative > order {
        return parameter("the derivative order must not exceed the polynomial order");
    }
    let (x, y, n) = (c.x(), c.y(), c.len());
    let mut local = Local::new(window, order);
    let mut out = Vec::with_capacity(n);
    // Weights applied to differences from the centre value, so offsets cancel exactly.
    let apply = |w: &[f64], start: usize, at: usize| {
        let base = y[at];
        let mut s = 0.0;
        for (w, v) in w.iter().zip(&y[start..start + window]) {
            s += w * (v - base);
        }
        if derivative == 0 { base + s } else { s }
    };
    let even = c.step();
    let mut centre = Vec::new();
    if let Some(step) = even {
        let t: Vec<f64> = (0..window).map(|i| i as f64 * step).collect();
        local.weights(&t, half, derivative)?;
        centre = local.w.clone();
    }
    for i in 0..n {
        let start = i.saturating_sub(half).min(n - window);
        if even.is_some() && i == start + half {
            out.push(apply(&centre, start, i));
        } else {
            local.weights(&x[start..start + window], i - start, derivative)?;
            out.push(apply(&local.w, start, i));
        }
    }
    Ok(out)
}

/// Least squares polynomial weights on one window, by the orthogonal polynomials of
/// Forsythe (J. SIAM 5 (1957) 74): no normal equations, stable for uneven X.
struct Local {
    order: usize,
    t: Vec<f64>,
    previous: Vec<f64>,
    current: Vec<f64>,
    /// Derivatives of order `0..=d` of the current and previous polynomial at the point.
    at: Vec<f64>,
    at_previous: Vec<f64>,
    w: Vec<f64>,
}

impl Local {
    fn new(window: usize, order: usize) -> Local {
        Local {
            order,
            t: vec![0.0; window],
            previous: vec![0.0; window],
            current: vec![0.0; window],
            at: Vec::new(),
            at_previous: Vec::new(),
            w: vec![0.0; window],
        }
    }

    /// Fill `w` with the weights that give the `derivative`th derivative at `x[point]`.
    fn weights(&mut self, x: &[f64], point: usize, derivative: usize) -> Result<(), Error> {
        let origin = x[point];
        let scale = (x[x.len() - 1] - x[0]) / 2.0;
        if scale.is_nan() || scale <= 0.0 {
            return Err(Error::Undetermined(
                "all X values of a window are equal".into(),
            ));
        }
        for (t, x) in self.t.iter_mut().zip(x) {
            *t = (x - origin) / scale;
        }
        let count = x.len() as f64;
        self.w.fill(0.0);
        self.previous.fill(0.0);
        self.current.fill(1.0);
        self.at.clear();
        self.at.resize(derivative + 1, 0.0);
        self.at[0] = 1.0;
        self.at_previous.clear();
        self.at_previous.resize(derivative + 1, 0.0);
        let mut gamma_previous = f64::INFINITY;
        for k in 0..=self.order {
            let (mut gamma, mut moment) = (0.0, 0.0);
            for (p, t) in self.current.iter().zip(&self.t) {
                gamma += p * p;
                moment += t * p * p;
            }
            if gamma.is_nan() || gamma <= 1e-24 * count {
                return Err(Error::Undetermined(format!(
                    "a window holds too few distinct X values for a polynomial of order {}",
                    self.order
                )));
            }
            let factor = self.at[derivative] / gamma;
            for (w, p) in self.w.iter_mut().zip(&self.current) {
                *w += factor * p;
            }
            if k == self.order {
                break;
            }
            let alpha = moment / gamma;
            let beta = if k == 0 { 0.0 } else { gamma / gamma_previous };
            gamma_previous = gamma;
            for i in 0..self.t.len() {
                let next = (self.t[i] - alpha) * self.current[i] - beta * self.previous[i];
                self.previous[i] = self.current[i];
                self.current[i] = next;
            }
            // The same recurrence, differentiated, at the point itself (t = 0).
            for d in (0..=derivative).rev() {
                let mut next = -alpha * self.at[d] - beta * self.at_previous[d];
                if d > 0 {
                    next += d as f64 * self.at[d - 1];
                }
                self.at_previous[d] = self.at[d];
                self.at[d] = next;
            }
        }
        let back = scale.powi(-(derivative as i32));
        self.w.iter_mut().for_each(|w| *w *= back);
        Ok(())
    }
}

/// Mean of `window` neighbouring points (by count, not by X distance). Towards the ends the
/// window shrinks symmetrically, so the first and last points are unchanged and a straight
/// line on even X stays a straight line.
pub fn moving_average(c: &Curve, window: usize) -> Result<Vec<f64>, Error> {
    let half = check_window(c, window)?;
    let (y, n) = (c.y(), c.len());
    let mut sum = Sum::default();
    let (mut from, mut to) = (0, 0);
    Ok((0..n)
        .map(|i| {
            let h = half.min(i).min(n - 1 - i);
            while to < i + h + 1 {
                sum.add(y[to]);
                to += 1;
            }
            while from < i - h {
                sum.add(-y[from]);
                from += 1;
            }
            while from > i - h {
                from -= 1;
                sum.add(y[from]);
            }
            while to > i + h + 1 {
                to -= 1;
                sum.add(-y[to]);
            }
            sum.value() / (2 * h + 1) as f64
        })
        .collect())
}

/// Running percentile (`0..=100`, linear interpolation between order statistics as in
/// `numpy.percentile`). Beyond the ends the data are mirrored (`d c b a | a b c d`,
/// `scipy.ndimage` mode "reflect").
pub fn percentile_filter(c: &Curve, window: usize, percent: f64) -> Result<Vec<f64>, Error> {
    let half = check_window(c, window)?;
    if !(0.0..=100.0).contains(&percent) {
        return parameter("a percentile lies between 0 and 100");
    }
    let (y, n) = (c.y(), c.len());
    let at = |i: isize| {
        let j = if i < 0 {
            -i - 1
        } else if i >= n as isize {
            2 * n as isize - 1 - i
        } else {
            i
        };
        y[j as usize]
    };
    let h = half as isize;
    let mut sorted: Vec<f64> = (-h..=h).map(at).collect();
    sorted.sort_by(f64::total_cmp);
    let rank = percent / 100.0 * (window - 1) as f64;
    let (low, part) = (rank.floor() as usize, rank.fract());
    let mut out = Vec::with_capacity(n);
    for i in 0..n as isize {
        if i > 0 {
            let old = at(i - 1 - h);
            let new = at(i + h);
            let gone = sorted.partition_point(|v| v.total_cmp(&old).is_lt());
            sorted.remove(gone);
            let here = sorted.partition_point(|v| v.total_cmp(&new).is_lt());
            sorted.insert(here, new);
        }
        let v = sorted[low];
        out.push(if part > 0.0 {
            v + part * (sorted[low + 1] - v)
        } else {
            v
        });
    }
    Ok(out)
}

/// The running median, [`percentile_filter`] at 50. Removes isolated spikes.
pub fn median_filter(c: &Curve, window: usize) -> Result<Vec<f64>, Error> {
    percentile_filter(c, window, 50.0)
}

/// Settings of [`lowess`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lowess {
    /// Share of the points that each local line is fitted to, in `(0, 1]`.
    pub fraction: f64,
    /// Robustness passes that down weight outliers; 0 is plain LOESS of degree 1.
    pub iterations: usize,
    /// Points closer than this in X to the last fitted one are filled by linear
    /// interpolation (Cleveland's speed device). `None`: 0 up to 5000 points, else 0.1 % of
    /// the X range.
    pub delta: Option<f64>,
}

impl Default for Lowess {
    fn default() -> Self {
        Lowess {
            fraction: 2.0 / 3.0,
            iterations: 3,
            delta: None,
        }
    }
}

/// Locally weighted regression lines with tricube weights and bisquare robustness weights
/// (Cleveland, J. Am. Stat. Assoc. 74 (1979) 829); the algorithm of
/// `statsmodels.nonparametric.lowess`. Uses the actual X, keeps duplicates as repeated
/// observations. A point to which the robustness weights leave no neighbour is [`MISSING`].
pub fn lowess(c: &Curve, o: Lowess) -> Result<Vec<f64>, Error> {
    c.require(2)?;
    let (x, y, n) = (c.x(), c.y(), c.len());
    if !(o.fraction > 0.0 && o.fraction <= 1.0) {
        return parameter("the fraction must be above 0 and at most 1");
    }
    let k = ((o.fraction * n as f64 + 1e-10) as usize).clamp(2, n);
    let range = x[n - 1] - x[0];
    let delta = o
        .delta
        .unwrap_or(if n > 5000 { 0.001 * range } else { 0.0 });
    if !(delta >= 0.0 && delta.is_finite()) {
        return parameter("delta must be zero or positive");
    }
    let lines = if delta > 0.0 {
        (range / delta + 1.0).min(n as f64)
    } else {
        n as f64
    };
    if lines * k as f64 * (o.iterations + 1) as f64 > 3e10 {
        return parameter("this would take minutes: use a larger delta or a smaller fraction");
    }
    let mut robust = vec![1.0; n];
    let mut fitted = vec![0.0; n];
    let mut weight = vec![0.0; k];
    for pass in 0..=o.iterations {
        let mut left = 0;
        let mut i = 0;
        let mut last: Option<usize> = None;
        loop {
            while left + k < n && x[i] - x[left] > x[left + k] - x[i] {
                left += 1;
            }
            fitted[i] = local_line(x, y, &robust, i, left, &mut weight).unwrap_or(MISSING);
            if let Some(l) = last {
                // Fill the points skipped over.
                for j in l + 1..i {
                    fitted[j] = if fitted[i] == MISSING || fitted[l] == MISSING {
                        MISSING
                    } else {
                        fitted[l] + (fitted[i] - fitted[l]) * (x[j] - x[l]) / (x[i] - x[l])
                    };
                }
            }
            last = Some(i);
            if i == n - 1 {
                break;
            }
            // The next point to fit: the furthest within delta, at least the next one.
            let cut = x[i] + delta;
            let mut next = i + 1;
            while next < n - 1 && x[next + 1] <= cut {
                next += 1;
            }
            // Repeats of the same X share the fit.
            let mut j = i + 1;
            while j < n && x[j] == x[i] {
                fitted[j] = fitted[i];
                last = Some(j);
                j += 1;
            }
            if j >= n {
                break;
            }
            i = next.max(j);
        }
        if pass == o.iterations {
            break;
        }
        let mut r: Vec<f64> = (0..n)
            .map(|i| {
                if fitted[i] == MISSING {
                    f64::INFINITY
                } else {
                    (y[i] - fitted[i]).abs()
                }
            })
            .collect();
        let all = r.clone();
        r.sort_by(f64::total_cmp);
        let median = 0.5 * (r[(n - 1) / 2] + r[n / 2]);
        for i in 0..n {
            let u = if median > 0.0 {
                all[i] / (6.0 * median)
            } else if all[i] > 0.0 {
                1.0
            } else {
                0.0
            };
            robust[i] = if u >= 1.0 {
                0.0
            } else {
                (1.0 - u * u) * (1.0 - u * u)
            };
        }
    }
    Ok(fitted)
}

/// The weighted line through the `weight.len()` points from `left`, evaluated at `x[i]`.
fn local_line(
    x: &[f64],
    y: &[f64],
    robust: &[f64],
    i: usize,
    left: usize,
    weight: &mut [f64],
) -> Option<f64> {
    let k = weight.len();
    let span = left..left + k;
    let h = (x[i] - x[left]).max(x[left + k - 1] - x[i]);
    let (mut total, mut mean_x, mut mean_y) = (0.0, 0.0, 0.0);
    for (w, j) in weight.iter_mut().zip(span.clone()) {
        let d = (x[j] - x[i]).abs();
        let u = if h > 0.0 { d / h } else { 0.0 };
        let t = 1.0 - u * u * u;
        *w = t.max(0.0).powi(3) * robust[j];
        total += *w;
        mean_x += *w * (x[j] - x[i]);
        mean_y += *w * (y[j] - y[i]);
    }
    if total.is_nan() || total <= 0.0 {
        return None;
    }
    mean_x /= total;
    mean_y /= total;
    let (mut sxx, mut sxy) = (0.0, 0.0);
    for (w, j) in weight.iter().zip(span) {
        let dx = x[j] - x[i] - mean_x;
        sxx += w * dx * dx;
        sxy += w * dx * (y[j] - y[i] - mean_y);
    }
    // With all weight on one X there is no slope: the weighted mean.
    let slope = if sxx > 1e-20 * total * h * h {
        sxy / sxx
    } else {
        0.0
    };
    Some(y[i] + mean_y - slope * mean_x)
}

/// Smoothing by a zero phase low pass filter in the frequency domain
/// ([`crate::spectrum::filter`]), cutoff in cycles per X unit. Needs even spacing.
pub fn fft_low_pass(c: &Curve, cutoff: f64, edge: Edge) -> Result<Vec<f64>, Error> {
    filter(c, Band::LowPass(cutoff), edge)
}
