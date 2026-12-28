//! Descriptive statistics of a sample, of groups and of rows.

use crate::util::{Moments, check_level, clean, median_sorted, need, sorted, sum};
use crate::{Interval, Result};
use exodus_fit::special::t_quantile;

/// How a quantile between two order statistics is taken. With `n p = j + g`
/// (`j` whole, `g` the fraction) and sorted values `x1..xn`:
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Quantile {
    /// Origin's default, "empirical distribution with averaging" (R type 2):
    /// `x(j+1)` when `g > 0`, else the mean of `x(j)` and `x(j+1)`.
    #[default]
    Origin,
    /// R's default and Excel's `QUARTILE.INC` (type 7): linear interpolation
    /// at position `1 + (n - 1) p`.
    R7,
    /// Origin's "weighted average right" (R type 6): linear interpolation at position
    /// `(n + 1) p`, held at the ends. A box chart may store it.
    R6,
}

/// The `p` quantile (`0..=1`) of sorted, non-empty values.
pub fn quantile_sorted(s: &[f64], p: f64, kind: Quantile) -> f64 {
    let n = s.len();
    let p = p.clamp(0.0, 1.0);
    let at = |i: usize| s[i.min(n - 1)];
    match kind {
        Quantile::Origin => {
            let np = n as f64 * p;
            // `n p` that should be whole may differ from it by rounding.
            let whole = (np - np.round()).abs() <= 1e-9 * np.max(1.0);
            if whole {
                let j = np.round() as usize;
                0.5 * at(j.saturating_sub(1)) + 0.5 * at(j)
            } else {
                at(np as usize)
            }
        }
        Quantile::R6 => {
            let h = ((n + 1) as f64 * p).clamp(1.0, n as f64) - 1.0;
            let j = h as usize;
            at(j) + (h - j as f64) * (at(j + 1) - at(j))
        }
        Quantile::R7 => {
            let h = (n - 1) as f64 * p;
            let j = h as usize;
            let g = h - j as f64;
            at(j) + g * (at(j + 1) - at(j))
        }
    }
}

/// Everything about one sample. `None` marks a quantity the sample does not
/// define (too few values, no spread, or a value outside its domain).
#[derive(Clone, Debug, PartialEq)]
pub struct Describe {
    pub n: usize,
    pub missing: usize,
    pub sum: f64,
    pub mean: f64,
    /// Sample standard deviation (n - 1).
    pub sd: Option<f64>,
    /// Standard error of the mean.
    pub se: Option<f64>,
    /// Confidence interval of the mean (Student t).
    pub ci_mean: Option<Interval>,
    pub min: f64,
    pub max: f64,
    pub range: f64,
    pub median: f64,
    pub q1: f64,
    pub q3: f64,
    pub iqr: f64,
    /// Median absolute deviation from the median, unscaled (as Origin).
    pub mad: f64,
    /// Adjusted Fisher-Pearson skewness, as Origin and Excel; needs 3 values.
    pub skewness: Option<f64>,
    /// Adjusted excess kurtosis, as Origin and Excel; needs 4 values.
    pub kurtosis: Option<f64>,
    /// SD over mean; `None` when the mean is zero.
    pub cv: Option<f64>,
    /// Only when every value is positive.
    pub geometric_mean: Option<f64>,
    /// The most frequent value and its count; the smallest of several, as
    /// Origin. `None` when no value occurs twice.
    pub mode: Option<(f64, usize)>,
}

/// Describe a sample. `level` is the confidence level of the mean's interval.
pub fn describe(data: &[f64], quantile: Quantile, level: f64) -> Result<Describe> {
    check_level(level)?;
    let s = clean(data)?;
    need("values", 1, s.x.len())?;
    let x = sorted(&s.x);
    let n = x.len();
    let nf = n as f64;
    let m = Moments::of(&x);
    let sd = (n >= 2).then(|| m.sd());
    let se = sd.map(|s| s / nf.sqrt());
    let ci_mean = se.map(|se| {
        let h = t_quantile(0.5 + 0.5 * level, nf - 1.0) * se;
        Interval {
            lo: m.mean - h,
            hi: m.mean + h,
            level,
        }
    });
    let median = median_sorted(&x);
    let q1 = quantile_sorted(&x, 0.25, quantile);
    let q3 = quantile_sorted(&x, 0.75, quantile);
    let dev = sorted(&x.iter().map(|v| (v - median).abs()).collect::<Vec<_>>());
    let spread = sd.filter(|&s| s > 0.0);
    let skewness = spread
        .filter(|_| n >= 3)
        .map(|s| nf / ((nf - 1.0) * (nf - 2.0)) * m.m3 / s.powi(3));
    let kurtosis = spread.filter(|_| n >= 4).map(|s| {
        nf * (nf + 1.0) / ((nf - 1.0) * (nf - 2.0) * (nf - 3.0)) * m.m4 / s.powi(4)
            - 3.0 * (nf - 1.0).powi(2) / ((nf - 2.0) * (nf - 3.0))
    });
    let mut mode = None;
    let mut i = 0;
    while i < n {
        let mut j = i + 1;
        while j < n && x[j] == x[i] {
            j += 1;
        }
        if j - i > mode.map_or(1, |(_, c)| c) {
            mode = Some((x[i], j - i));
        }
        i = j;
    }
    Ok(Describe {
        n,
        missing: s.missing,
        sum: sum(x.iter().copied()),
        mean: m.mean,
        sd,
        se,
        ci_mean,
        min: x[0],
        max: x[n - 1],
        range: x[n - 1] - x[0],
        median,
        q1,
        q3,
        iqr: q3 - q1,
        mad: median_sorted(&dev),
        skewness,
        kurtosis,
        cv: sd.filter(|_| m.mean != 0.0).map(|s| s / m.mean),
        geometric_mean: (x[0] > 0.0).then(|| (sum(x.iter().map(|v| v.ln())) / nf).exp()),
        mode,
    })
}

/// Describe `values` split by the label beside each value, in the order the
/// labels first appear. An empty label is a group of its own.
pub fn describe_groups<L: AsRef<str>>(
    values: &[f64],
    labels: &[L],
    quantile: Quantile,
    level: f64,
) -> Result<Vec<(String, Result<Describe>)>> {
    Ok(split_by(values, labels)?
        .into_iter()
        .map(|(name, x)| (name, describe(&x, quantile, level)))
        .collect())
}

/// The groups of a value column and a label column, in the order the labels
/// first appear.
pub fn split_by<L: AsRef<str>>(values: &[f64], labels: &[L]) -> Result<Vec<(String, Vec<f64>)>> {
    if values.len() != labels.len() {
        return crate::undefined("The value and group columns have different lengths.");
    }
    let mut index = std::collections::HashMap::new();
    let mut groups: Vec<(String, Vec<f64>)> = Vec::new();
    for (&v, l) in values.iter().zip(labels) {
        let name = l.as_ref();
        let i = *index.entry(name.to_string()).or_insert_with(|| {
            groups.push((name.to_string(), Vec::new()));
            groups.len() - 1
        });
        groups[i].1.push(v);
    }
    Ok(groups)
}

/// Describe each row across the columns. A column shorter than the others
/// counts as missing there.
pub fn describe_rows(columns: &[&[f64]], quantile: Quantile, level: f64) -> Vec<Result<Describe>> {
    let rows = columns.iter().map(|c| c.len()).max().unwrap_or(0);
    let mut row = Vec::with_capacity(columns.len());
    (0..rows)
        .map(|i| {
            row.clear();
            row.extend(
                columns
                    .iter()
                    .map(|c| c.get(i).copied().unwrap_or(crate::MISSING)),
            );
            describe(&row, quantile, level)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_percentile_rules_differ_on_four_values() {
        let v = [462.0, 754.0, 773.0, 1079.0];
        assert_eq!(quantile_sorted(&v, 0.25, Quantile::Origin), 608.0);
        assert_eq!(quantile_sorted(&v, 0.25, Quantile::R6), 535.0);
        assert_eq!(quantile_sorted(&v, 0.75, Quantile::R6), 1002.5);
    }
}
