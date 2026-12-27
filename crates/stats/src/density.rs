//! Pictures of a distribution: Q-Q points, histogram bins, kernel density.

use crate::describe::{Quantile, quantile_sorted};
use crate::dist::norm_quantile;
use crate::util::{Moments, clean, need, sorted};
use crate::{Error, Result};

/// Points of a normal Q-Q plot, with Blom's plotting positions
/// `(i - 3/8) / (n + 1/4)`, and the reference line `mean + sd z`.
#[derive(Clone, Debug, PartialEq)]
pub struct QQ {
    pub theoretical: Vec<f64>,
    pub sample: Vec<f64>,
    pub mean: f64,
    pub sd: f64,
    pub missing: usize,
}

pub fn qq_normal(data: &[f64]) -> Result<QQ> {
    let s = clean(data)?;
    let n = s.x.len();
    need("values", 2, n)?;
    let sample = sorted(&s.x);
    let m = Moments::of(&sample);
    if m.ss == 0.0 {
        return Err(Error::NoSpread("The values"));
    }
    let theoretical = (0..n)
        .map(|i| norm_quantile((i as f64 + 0.625) / (n as f64 + 0.25)))
        .collect();
    Ok(QQ {
        theoretical,
        sample,
        mean: m.mean,
        sd: m.sd(),
        missing: s.missing,
    })
}

/// How the bin count or width of a histogram is chosen. The automatic rules
/// follow NumPy's definitions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Binning {
    /// Width = range / (log2 n + 1).
    Sturges,
    /// Width = `(24 sqrt(pi) / n)^(1/3)` times the SD (n in the divisor).
    Scott,
    /// Width = `2 IQR / n^(1/3)`, IQR by R type 7.
    FreedmanDiaconis,
    /// Bins of this width, edges at multiples of it.
    Width(f64),
    Count(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Histogram {
    /// One more than the counts. Bins hold `[lo, hi)`, the last also `hi`.
    pub edges: Vec<f64>,
    pub counts: Vec<usize>,
    pub missing: usize,
}

const MAX_BINS: usize = 100_000;

pub fn histogram(data: &[f64], rule: Binning) -> Result<Histogram> {
    let s = clean(data)?;
    let n = s.x.len();
    need("values", 1, n)?;
    let x = sorted(&s.x);
    let (min, max) = (x[0], x[n - 1]);
    let range = max - min;
    let nf = n as f64;
    let automatic = |width: f64| -> Result<usize> {
        if range == 0.0 {
            return Err(Error::NoSpread("The values"));
        }
        if !(width > 0.0) {
            return crate::undefined(
                "This rule gives a bin width of zero for these values; choose a width.",
            );
        }
        Ok((range / width).ceil().clamp(1.0, 1e18) as usize)
    };
    let (start, width, bins) = match rule {
        Binning::Width(w) => {
            if !(w > 0.0 && w.is_finite()) {
                return crate::undefined("The bin width must be positive.");
            }
            let start = (min / w).floor() * w;
            let bins = ((max - start) / w).floor().min(1e18) as usize + 1;
            // A largest value on an edge belongs to the last bin.
            let exact = bins > 1 && start + (bins - 1) as f64 * w >= max;
            (start, w, bins - usize::from(exact))
        }
        rule => {
            let bins = match rule {
                Binning::Sturges => automatic(range / (nf.log2() + 1.0))?,
                Binning::Scott => {
                    let sd0 = (Moments::of(&x).ss / nf).sqrt();
                    automatic((24.0 * std::f64::consts::PI.sqrt() / nf).cbrt() * sd0)?
                }
                Binning::FreedmanDiaconis => {
                    let iqr = quantile_sorted(&x, 0.75, Quantile::R7)
                        - quantile_sorted(&x, 0.25, Quantile::R7);
                    automatic(2.0 * iqr / nf.cbrt())?
                }
                Binning::Count(0) => return crate::undefined("There must be at least one bin."),
                Binning::Count(k) => k,
                Binning::Width(_) => unreachable!("handled above"),
            };
            if range == 0.0 {
                (min - 0.5, 1.0 / bins as f64, bins)
            } else {
                (min, range / bins as f64, bins)
            }
        }
    };
    if bins > MAX_BINS {
        return crate::undefined(format!(
            "This would make {bins} bins; the limit is {MAX_BINS}."
        ));
    }
    let edges: Vec<f64> = (0..=bins).map(|i| start + i as f64 * width).collect();
    let mut counts = vec![0; bins];
    let mut i = 0;
    for &v in &x {
        while i + 1 < bins && v >= edges[i + 1] {
            i += 1;
        }
        counts[i] += 1;
    }
    Ok(Histogram {
        edges,
        counts,
        missing: s.missing,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bandwidth {
    /// `SD n^(-1/5)`.
    Scott,
    /// `SD (3 n / 4)^(-1/5)`.
    Silverman,
    Given(f64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Density {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub bandwidth: f64,
    pub n: usize,
    pub missing: usize,
}

/// Gaussian kernel density on `points` positions from three bandwidths below
/// the minimum to three above the maximum. Above 20000 values the data are
/// first binned on a fine grid (error far below a line width).
pub fn kernel_density(data: &[f64], bandwidth: Bandwidth, points: usize) -> Result<Density> {
    let s = clean(data)?;
    let n = s.x.len();
    need("values", 2, n)?;
    need("points of the curve", 2, points)?;
    let x = sorted(&s.x);
    let sd = Moments::of(&x).sd();
    let h = match bandwidth {
        Bandwidth::Scott => sd * (n as f64).powf(-0.2),
        Bandwidth::Silverman => sd * (0.75 * n as f64).powf(-0.2),
        Bandwidth::Given(h) => h,
    };
    if !(h > 0.0 && h.is_finite()) {
        return Err(Error::NoSpread("The values"));
    }
    let (lo, hi) = (x[0] - 3.0 * h, x[n - 1] + 3.0 * h);
    let weighted: Vec<(f64, f64)> = if n <= 20_000 {
        x.iter().map(|&v| (v, 1.0)).collect()
    } else {
        const CELLS: usize = 8192;
        let step = (x[n - 1] - x[0]) / (CELLS - 1) as f64;
        let mut w = vec![0.0; CELLS];
        for &v in &x {
            let at = (v - x[0]) / step;
            let i = (at as usize).min(CELLS - 2);
            let f = at - i as f64;
            w[i] += 1.0 - f;
            w[i + 1] += f;
        }
        w.into_iter()
            .enumerate()
            .filter(|&(_, w)| w > 0.0)
            .map(|(i, w)| (x[0] + i as f64 * step, w))
            .collect()
    };
    let norm = 1.0 / (n as f64 * h * (2.0 * std::f64::consts::PI).sqrt());
    let grid: Vec<f64> = (0..points)
        .map(|i| lo + (hi - lo) * i as f64 / (points - 1) as f64)
        .collect();
    let y = grid
        .iter()
        .map(|&g| {
            // Kernels more than 9 bandwidths away add nothing.
            let from = weighted.partition_point(|&(v, _)| v < g - 9.0 * h);
            weighted[from..]
                .iter()
                .take_while(|&&(v, _)| v <= g + 9.0 * h)
                .map(|&(v, w)| w * (-0.5 * ((g - v) / h).powi(2)).exp())
                .sum::<f64>()
                * norm
        })
        .collect();
    Ok(Density {
        x: grid,
        y,
        bandwidth: h,
        n,
        missing: s.missing,
    })
}
