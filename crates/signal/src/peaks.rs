//! Peak finding and per peak measurement.
//!
//! Maxima and their prominence follow `scipy.signal.find_peaks`; prominence is computed in
//! one pass with a stack, so noisy data with a hundred thousand maxima stay fast. The
//! measures of one peak are those of chromatography and spectroscopy practice; definitions
//! at [`Peak`].

use crate::error::parameter;
use crate::smooth::savitzky_golay;
use crate::{Curve, Error, is_missing};

/// What heights, widths and areas are measured from.
#[derive(Clone, Copy, Debug)]
pub enum Reference<'a> {
    /// `y = 0`, for data whose baseline has been subtracted.
    Zero,
    /// The straight line between the two limits of the peak.
    Limits,
    /// A baseline with one value per point (see [`crate::baseline`]).
    Baseline(&'a [f64]),
}

/// Which maxima to keep. `None` means no condition.
#[derive(Clone, Copy, Debug, Default)]
pub struct Criteria {
    /// Look for minima instead (the data are negated; heights and areas come out positive).
    pub dips: bool,
    /// Smallest height above the reference.
    pub min_height: Option<f64>,
    /// Smallest prominence: how far one must go down from the top before going higher.
    /// Without it every wiggle of the noise is a peak; [`noise`] gives its size.
    pub min_prominence: Option<f64>,
    /// Smallest X distance between peaks; of two closer ones the higher stays.
    pub min_distance: Option<f64>,
    /// Bounds on the width at half prominence, in X units.
    pub min_width: Option<f64>,
    pub max_width: Option<f64>,
    /// Also report shoulders found in the second derivative.
    pub shoulders: Option<Shoulders>,
}

/// How shoulders are looked for.
#[derive(Clone, Copy, Debug)]
pub struct Shoulders {
    /// Window (odd, points) of the Savitzky-Golay second derivative, order 3.
    pub window: usize,
    /// A shoulder's negative curvature must reach this share of the strongest one.
    pub sensitivity: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Maximum,
    /// A bend without a maximum of its own. It has a position and a height, but no width or
    /// area: fit the peaks ([`crate::peakfit`]) to separate them.
    Shoulder,
}

/// One peak.
///
/// The **limits** of a peak are the lowest points between it and its neighbouring peaks;
/// for the first and last peak, its prominence base on the outer side.
#[derive(Clone, Copy, Debug)]
pub struct Peak {
    pub kind: Kind,
    /// The highest point (the middle of a flat top).
    pub index: usize,
    /// Position: the vertex of the parabola through the highest point and its neighbours.
    pub x: f64,
    /// Height of that vertex above the reference.
    pub height: f64,
    /// Topographic prominence of the highest point (`scipy.signal.peak_prominences`).
    pub prominence: f64,
    /// First and last point of the peak.
    pub left: usize,
    pub right: usize,
    /// Full width at half height above the reference, the crossings interpolated linearly.
    /// `None` when the data do not fall to half height within the limits (overlap).
    pub fwhm: Option<f64>,
    /// Trapezoid area between data and reference from `left` to `right` (drop lines).
    pub area: Option<f64>,
    /// `integral x (y - r) / integral (y - r)` over the same range.
    pub centroid: Option<f64>,
    /// `b / a` at 10 % of the height, `a` and `b` the front and back half widths (Foley and
    /// Dorsey, Anal. Chem. 55 (1983) 730); 1 is symmetric, above 1 tails to higher X.
    pub asymmetry: Option<f64>,
}

/// Standard deviation of point to point noise, estimated from the median absolute second
/// difference (`/ (0.6745 sqrt 6)`), which smooth signal and isolated peaks hardly change.
pub fn noise(c: &Curve) -> Result<f64, Error> {
    c.require(3)?;
    let mut d: Vec<f64> = c
        .y()
        .windows(3)
        .map(|w| (w[0] - 2.0 * w[1] + w[2]).abs())
        .collect();
    let mid = d.len() / 2;
    let m = *d.select_nth_unstable_by(mid, f64::total_cmp).1;
    Ok(m / (0.674_489_750_196_081_7 * 6.0f64.sqrt()))
}

/// Local maxima: a run of equal values with a lower value on each side; returns the runs.
fn maxima(y: &[f64]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 1;
    while i + 1 < y.len() {
        if y[i - 1] < y[i] {
            let mut j = i;
            while j + 1 < y.len() && y[j + 1] == y[i] {
                j += 1;
            }
            if j + 1 < y.len() && y[j + 1] < y[i] {
                out.push((i, j));
            }
            i = j;
        }
        i += 1;
    }
    out
}

/// For every point, the lowest point between it and the nearest higher point before it (in
/// the order of `indices`), found with a monotonic stack.
fn bases(y: &[f64], indices: impl Iterator<Item = usize>) -> Vec<usize> {
    let mut out = vec![0; y.len()];
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for i in indices {
        let mut low = i;
        while let Some(&(top, top_low)) = stack.last() {
            if y[top] > y[i] {
                break;
            }
            if y[top_low] < y[low] {
                low = top_low;
            }
            stack.pop();
        }
        out[i] = low;
        stack.push((i, low));
    }
    out
}

struct Found {
    index: usize,
    run: (usize, usize),
    prominence: f64,
    left_base: usize,
    right_base: usize,
}

fn prominent(y: &[f64]) -> Vec<Found> {
    let left = bases(y, 0..y.len());
    let right = bases(y, (0..y.len()).rev());
    maxima(y)
        .into_iter()
        .map(|run| {
            let index = (run.0 + run.1) / 2;
            let (l, r) = (left[index], right[index]);
            Found {
                index,
                run,
                prominence: y[index] - y[l].max(y[r]),
                left_base: l,
                right_base: r,
            }
        })
        .collect()
}

/// Where `v` falls to `level` going from `from` towards `to`, as an X value.
fn crossing(
    x: &[f64],
    v: impl Fn(usize) -> f64,
    from: usize,
    to: usize,
    level: f64,
) -> Option<f64> {
    let mut i = from;
    while i != to {
        let j = if to < from { i - 1 } else { i + 1 };
        if v(j) <= level {
            let (a, b) = (v(i), v(j));
            return Some(x[i] + (x[j] - x[i]) * (a - level) / (a - b));
        }
        i = j;
    }
    None
}

fn vertex(x: &[f64], y: &[f64], i: usize) -> (f64, f64) {
    let (h, k) = (x[i] - x[i - 1], x[i + 1] - x[i]);
    let (s0, s1) = ((y[i] - y[i - 1]) / h, (y[i + 1] - y[i]) / k);
    let curve = (s1 - s0) / (h + k);
    if curve.is_nan() || curve >= 0.0 {
        return (x[i], y[i]);
    }
    let slope = (s0 * k + s1 * h) / (h + k);
    let t = (-slope / (2.0 * curve)).clamp(-h, k);
    (x[i] + t, y[i] + slope * t + curve * t * t)
}

/// Find and measure peaks, in ascending X. Needs one Y per X.
pub fn find_peaks(c: &Curve, criteria: Criteria, reference: Reference) -> Result<Vec<Peak>, Error> {
    c.require(3)?;
    c.require_strict()?;
    let (x, n) = (c.x(), c.len());
    let sign = if criteria.dips { -1.0 } else { 1.0 };
    let y: Vec<f64> = c.y().iter().map(|v| sign * v).collect();
    let base: Option<Vec<f64>> = match reference {
        Reference::Baseline(b) => {
            if b.len() != n {
                return Err(Error::Length {
                    expected: n,
                    found: b.len(),
                });
            }
            if b.iter().any(|&v| is_missing(v)) {
                return parameter("the baseline has no value at some points");
            }
            Some(b.iter().map(|v| sign * v).collect())
        }
        _ => None,
    };
    let approx_base = |i: usize, found: &Found| match &base {
        Some(b) => b[i],
        None => match reference {
            Reference::Limits => y[found.left_base].max(y[found.right_base]),
            _ => 0.0,
        },
    };

    let mut found = prominent(&y);
    found.retain(|f| {
        criteria.min_prominence.is_none_or(|p| f.prominence >= p)
            && criteria
                .min_height
                .is_none_or(|h| y[f.index] - approx_base(f.index, f) >= h)
    });
    if criteria.min_width.is_some() || criteria.max_width.is_some() {
        found.retain(|f| {
            let level = y[f.index] - 0.5 * f.prominence;
            let v = |i: usize| y[i];
            let l = crossing(x, v, f.index, f.left_base, level).unwrap_or(x[f.left_base]);
            let r = crossing(x, v, f.index, f.right_base, level).unwrap_or(x[f.right_base]);
            criteria.min_width.is_none_or(|w| r - l >= w)
                && criteria.max_width.is_none_or(|w| r - l <= w)
        });
    }
    if let Some(distance) = criteria.min_distance {
        let mut order: Vec<usize> = (0..found.len()).collect();
        order.sort_by(|&a, &b| y[found[b].index].total_cmp(&y[found[a].index]));
        let mut kept = std::collections::BTreeSet::new();
        for k in order {
            let at = x[found[k].index];
            let before = kept.range(..k).next_back();
            let after = kept.range(k..).next();
            let close = |o: Option<&usize>| {
                o.is_some_and(|&o: &usize| (x[found[o].index] - at).abs() < distance)
            };
            if !close(before) && !close(after) {
                kept.insert(k);
            }
        }
        let mut i = 0;
        found.retain(|_| {
            i += 1;
            kept.contains(&(i - 1))
        });
    }

    let lowest = |from: usize, to: usize| {
        (from..=to)
            .min_by(|&a, &b| y[a].total_cmp(&y[b]))
            .unwrap_or(from)
    };
    let between: Vec<usize> = found
        .windows(2)
        .map(|w| lowest(w[0].index, w[1].index))
        .collect();

    let mut out = Vec::with_capacity(found.len());
    for (k, f) in found.iter().enumerate() {
        let left = if k == 0 { f.left_base } else { between[k - 1] };
        let right = between.get(k).copied().unwrap_or(f.right_base);
        let chord = |at: f64| {
            y[left]
                + (y[right] - y[left]) * (at - x[left])
                    / (x[right] - x[left]).max(f64::MIN_POSITIVE)
        };
        let base_at = |i: usize| match (&base, reference) {
            (Some(b), _) => b[i],
            (None, Reference::Limits) => chord(x[i]),
            _ => 0.0,
        };
        let above = |i: usize| y[i] - base_at(i);
        let (px, py) = if f.run.0 == f.run.1 {
            vertex(x, &y, f.index)
        } else {
            (0.5 * (x[f.run.0] + x[f.run.1]), y[f.index])
        };
        let height = py - (base_at(f.index) + slope_at(x, &base_at, f.index, px));
        let half = |share: f64| {
            let level = share * height;
            if height.is_nan() || height <= 0.0 || above(f.index) <= level {
                return None;
            }
            let l = crossing(x, above, f.index, left, level)?;
            let r = crossing(x, above, f.index, right, level)?;
            Some((l, r))
        };
        let (mut area, mut moment) = (0.0, 0.0);
        for i in left + 1..=right {
            let (a, b) = (above(i - 1), above(i));
            let h = x[i] - x[i - 1];
            area += 0.5 * h * (a + b);
            // Exact first moment of the linear piece, about the peak position.
            let (u, v) = (x[i - 1] - px, x[i] - px);
            moment += h / 6.0 * (a * (2.0 * u + v) + b * (u + 2.0 * v));
        }
        out.push(Peak {
            kind: Kind::Maximum,
            index: f.index,
            x: px,
            height,
            prominence: f.prominence,
            left,
            right,
            fwhm: half(0.5).map(|(l, r)| r - l),
            area: Some(area),
            centroid: (area > 0.0).then_some(px + moment / area),
            asymmetry: half(0.1).and_then(|(l, r)| (px > l).then_some((r - px) / (px - l))),
        });
    }

    if let Some(s) = criteria.shoulders {
        let base_at = |i: usize| base.as_ref().map_or(0.0, |b| b[i]);
        let maxima: Vec<usize> = out.iter().map(|p| p.index).collect();
        let signed = Curve::new(x, &y, crate::Duplicates::Refuse)?;
        let found = shoulders(&signed, s, &maxima)?;
        for i in found {
            let height = y[i] - base_at(i);
            if criteria.min_height.is_some_and(|h| height < h) {
                continue;
            }
            out.push(Peak {
                kind: Kind::Shoulder,
                index: i,
                x: x[i],
                height,
                prominence: 0.0,
                left: i,
                right: i,
                fwhm: None,
                area: None,
                centroid: None,
                asymmetry: None,
            });
        }
        out.sort_by_key(|p| p.index);
    }
    Ok(out)
}

/// The change of the reference from point `i` to the position `at` nearby.
fn slope_at(x: &[f64], base: &impl Fn(usize) -> f64, i: usize, at: f64) -> f64 {
    let j = if at >= x[i] { i + 1 } else { i - 1 };
    if j >= x.len() {
        return 0.0;
    }
    (base(j) - base(i)) * (at - x[i]) / (x[j] - x[i])
}

/// Shoulders: maxima of the negated second derivative that no maximum of the data claims.
/// Each maximum claims the strongest bend of the concave stretch it stands in that lies
/// nearest to it.
fn shoulders(c: &Curve, s: Shoulders, maxima: &[usize]) -> Result<Vec<usize>, Error> {
    if !(s.sensitivity > 0.0 && s.sensitivity <= 1.0) {
        return parameter("the shoulder sensitivity must be above 0 and at most 1");
    }
    let bend: Vec<f64> = savitzky_golay(c, s.window, 3.min(s.window.saturating_sub(1)), 2)?
        .into_iter()
        .map(|v| -v)
        .collect();
    let strongest = bend.iter().fold(0.0f64, |a, &v| a.max(v));
    let floor = s.sensitivity * strongest;
    let mut bends: Vec<usize> = prominent(&bend)
        .into_iter()
        .filter(|f| bend[f.index] >= floor && f.prominence >= floor && floor > 0.0)
        .map(|f| f.index)
        .collect();
    for &m in maxima {
        let same_stretch = |&b: &usize| bend[b.min(m)..=b.max(m)].iter().all(|&v| v > 0.0);
        let nearest = bends
            .iter()
            .enumerate()
            .filter(|(_, b)| same_stretch(b))
            .min_by_key(|(_, b)| b.abs_diff(m))
            .map(|(i, _)| i);
        if let Some(i) = nearest {
            bends.remove(i);
        }
    }
    // A bend within half a window of a maximum belongs to it.
    bends.retain(|&b| maxima.iter().all(|&m| b.abs_diff(m) > s.window / 2));
    Ok(bends)
}
