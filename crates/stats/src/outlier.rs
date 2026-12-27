//! Grubbs' and Dixon's tests for a single outlier in a normal sample.

use crate::dist::{norm_cdf, norm_pdf};
use crate::util::{Moments, clean, need, quad_nodes, sorted};
use crate::{Error, Result};
use exodus_fit::special::t_two_sided_p;

/// The verdict on the value farthest from the rest.
#[derive(Clone, Debug, PartialEq)]
pub struct Outlier {
    pub test: &'static str,
    /// Position of the suspect in the input.
    pub index: usize,
    pub value: f64,
    /// Grubbs' G or Dixon's Q.
    pub statistic: f64,
    /// Two-sided: the suspect was picked because it is the most extreme.
    pub p: f64,
    pub n: usize,
    pub missing: usize,
}

fn index_of(data: &[f64], v: f64) -> usize {
    data.iter().position(|&x| x == v).unwrap_or(0)
}

/// Grubbs' test: `G = max |x - mean| / SD`, p by the Bonferroni bound on the t
/// distribution (Grubbs 1969), which is exact for large G. Needs 3 values.
pub fn grubbs(data: &[f64]) -> Result<Outlier> {
    let s = clean(data)?;
    let n = s.x.len();
    need("values", 3, n)?;
    let m = Moments::of(&s.x);
    if m.ss == 0.0 {
        return Err(Error::NoSpread("The values"));
    }
    let mut value = s.x[0];
    for &v in &s.x {
        if (v - m.mean).abs() > (value - m.mean).abs() {
            value = v;
        }
    }
    let nf = n as f64;
    let g = (value - m.mean).abs() / m.sd();
    let rest = (nf - 1.0).powi(2) - nf * g * g;
    let p = if rest <= 0.0 {
        0.0
    } else {
        let t = (nf * (nf - 2.0) * g * g / rest).sqrt();
        (nf * t_two_sided_p(t, nf - 2.0)).min(1.0)
    };
    Ok(Outlier {
        test: "Grubbs",
        index: index_of(data, value),
        value,
        statistic: g,
        p,
        n,
        missing: s.missing,
    })
}

/// Dixon's Q test (the ratio gap over range, r10): p from the exact
/// distribution of the ratio in a normal sample. For 3 to 30 values.
pub fn dixon_q(data: &[f64]) -> Result<Outlier> {
    let s = clean(data)?;
    let n = s.x.len();
    need("values", 3, n)?;
    if n > 30 {
        return crate::undefined("Dixon's Q is meant for 3 to 30 values; use Grubbs' test.");
    }
    let x = sorted(&s.x);
    let range = x[n - 1] - x[0];
    if range == 0.0 {
        return Err(Error::NoSpread("The values"));
    }
    let (low, high) = (x[1] - x[0], x[n - 1] - x[n - 2]);
    let (value, gap) = if low > high {
        (x[0], low)
    } else {
        (x[n - 1], high)
    };
    let q = gap / range;
    // P(one side's ratio > q) = n (n-1) over the smallest u and the range r:
    // every other value lies in (u, u + (1 - q) r).
    let ranges = quad_nodes(0.0, 14.0, 28);
    let mut one = 0.0;
    for (u, wu) in quad_nodes(-9.0, 9.0, 36) {
        let (du, cu) = (norm_pdf(u), norm_cdf(u));
        for &(r, wr) in &ranges {
            let inside = (norm_cdf(u + (1.0 - q) * r) - cu).max(0.0);
            one += wu * wr * du * norm_pdf(u + r) * inside.powi(n as i32 - 2);
        }
    }
    let p = (2.0 * one * (n * (n - 1)) as f64).min(1.0);
    Ok(Outlier {
        test: "Dixon Q",
        index: index_of(data, value),
        value,
        statistic: q,
        p,
        n,
        missing: s.missing,
    })
}
