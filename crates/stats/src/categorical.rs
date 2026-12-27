//! Counts: chi-square goodness of fit and independence, Fisher's exact test.

use crate::dist::chi2_sf;
use crate::util::{check_level, need, solve, sum};
use crate::{Alternative, Check, CheckKind, Df, Estimate, Interval, Method, Result, Test};
use exodus_fit::special::ln_gamma;

fn expected_check(min: f64) -> Vec<Check> {
    vec![Check {
        kind: CheckKind::ExpectedCount,
        group: None,
        statistic: Some(min),
        p: None,
        holds: Some(min >= 5.0),
    }]
}

fn check_counts(v: &[f64]) -> Result<()> {
    if v.iter().any(|&c| !(c >= 0.0 && c.is_finite())) {
        return crate::undefined("Counts must be zero or positive numbers; none may be missing.");
    }
    Ok(())
}

/// Chi-square goodness of fit of observed counts to `expected` proportions
/// (any scale; equal shares when `None`). The effect is Cohen's w.
pub fn chi_square_goodness(observed: &[f64], expected: Option<&[f64]>) -> Result<Test> {
    let k = observed.len();
    need("categories", 2, k)?;
    check_counts(observed)?;
    let total = sum(observed.iter().copied());
    if !(total > 0.0) {
        return crate::undefined("All counts are zero.");
    }
    let share: Vec<f64> = match expected {
        None => vec![1.0; k],
        Some(e) => {
            if e.len() != k {
                return crate::undefined("Observed and expected have different lengths.");
            }
            check_counts(e)?;
            if e.contains(&0.0) {
                return crate::undefined("An expected count of zero makes the test undefined.");
            }
            e.to_vec()
        }
    };
    let scale = total / sum(share.iter().copied());
    let x2 = sum((0..k).map(|i| {
        let e = share[i] * scale;
        (observed[i] - e).powi(2) / e
    }));
    let df = (k - 1) as f64;
    let min = share
        .iter()
        .map(|s| s * scale)
        .fold(f64::INFINITY, f64::min);
    Ok(Test {
        name: "Chi-square goodness of fit",
        method: Method::Approximation,
        statistic_name: "chi-square",
        statistic: x2,
        df: Df::One(df),
        p: chi2_sf(x2, df),
        alternative: Alternative::TwoSided,
        estimate: None,
        effect: Some(Estimate::new("Cohen's w", (x2 / total).sqrt())),
        n: vec![total.round() as usize],
        missing: 0,
        checks: expected_check(min),
    })
}

/// Chi-square test of independence of a table of counts given as rows. With
/// `yates` the continuity correction is applied to a 2 by 2 table. The effect
/// is Cramer's V (from the uncorrected statistic).
pub fn chi_square_independence(table: &[&[f64]], yates: bool) -> Result<Test> {
    let r = table.len();
    need("rows", 2, r)?;
    let c = table[0].len();
    need("columns", 2, c)?;
    for row in table {
        if row.len() != c {
            return crate::undefined("The rows of the table have different lengths.");
        }
        check_counts(row)?;
    }
    let rows: Vec<f64> = table.iter().map(|r| sum(r.iter().copied())).collect();
    let cols: Vec<f64> = (0..c).map(|j| sum(table.iter().map(|r| r[j]))).collect();
    let total = sum(rows.iter().copied());
    if rows.iter().chain(&cols).any(|&m| m == 0.0) {
        return crate::undefined("A row or column of the table is all zero.");
    }
    let correct = yates && r == 2 && c == 2;
    let (mut x2, mut plain, mut min) = (0.0, 0.0, f64::INFINITY);
    for i in 0..r {
        for j in 0..c {
            let e = rows[i] * cols[j] / total;
            let d = (table[i][j] - e).abs();
            plain += d * d / e;
            let d = if correct { (d - 0.5).max(0.0) } else { d };
            x2 += d * d / e;
            min = min.min(e);
        }
    }
    let df = ((r - 1) * (c - 1)) as f64;
    Ok(Test {
        name: if correct {
            "Chi-square test of independence (Yates)"
        } else {
            "Chi-square test of independence"
        },
        method: Method::Approximation,
        statistic_name: "chi-square",
        statistic: x2,
        df: Df::One(df),
        p: chi2_sf(x2, df),
        alternative: Alternative::TwoSided,
        estimate: None,
        effect: Some(Estimate::new(
            "Cramer's V",
            (plain / (total * (r.min(c) - 1) as f64)).sqrt(),
        )),
        n: vec![total.round() as usize],
        missing: 0,
        checks: expected_check(min),
    })
}

/// Fisher's exact test of the 2 by 2 table `[[a, b], [c, d]]`. The estimate is
/// the conditional maximum likelihood odds ratio with its exact interval (as
/// R's `fisher.test`).
pub fn fisher_exact(table: [[u64; 2]; 2], alt: Alternative, level: f64) -> Result<Test> {
    check_level(level)?;
    let [[a, b], [c, d]] = table;
    let total = [a, b, c, d].iter().try_fold(0u64, |s, &v| s.checked_add(v));
    let Some(total) = total.filter(|&t| t <= 10_000_000) else {
        return crate::undefined("More than ten million observations.");
    };
    let (row1, row2, col1) = (a + b, c + d, a + c);
    if row1 == 0 || row2 == 0 || col1 == 0 || col1 == total {
        return crate::undefined("A row or column of the table is all zero.");
    }
    let lo = col1.saturating_sub(row2);
    let hi = col1.min(row1);
    let lf = |n: u64| ln_gamma(n as f64 + 1.0);
    // Log of the hypergeometric weight of each possible a.
    let logs: Vec<f64> = (lo..=hi)
        .map(|k| lf(row1) - lf(k) - lf(row1 - k) + lf(row2) - lf(col1 - k) - lf(row2 + k - col1))
        .collect();
    // The distribution of a when the odds ratio is e^t.
    let dist = |t: f64| -> Vec<f64> {
        let w: Vec<f64> = logs
            .iter()
            .enumerate()
            .map(|(i, l)| l + t * i as f64)
            .collect();
        let top = w.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let mut p: Vec<f64> = w.iter().map(|v| (v - top).exp()).collect();
        let s = sum(p.iter().copied());
        p.iter_mut().for_each(|v| *v /= s);
        p
    };
    let at = (a - lo) as usize;
    let null = dist(0.0);
    let below = sum(null[..=at].iter().copied()).min(1.0);
    let above = sum(null[at..].iter().copied()).min(1.0);
    let p = match alt {
        Alternative::Less => below,
        Alternative::Greater => above,
        // All tables no more likely than the observed one.
        Alternative::TwoSided => sum(null
            .iter()
            .copied()
            .filter(|&q| q <= null[at] * (1.0 + 1e-7)))
        .min(1.0),
    };
    let mean = |t: f64| sum(dist(t).iter().enumerate().map(|(i, p)| i as f64 * p));
    let odds = if at == 0 {
        0.0
    } else if a == hi {
        f64::INFINITY
    } else {
        solve(-5.0, 5.0, |t| mean(t) - at as f64).map_or(f64::NAN, f64::exp)
    };
    let tail = if alt == Alternative::TwoSided {
        0.5 * (1.0 - level)
    } else {
        1.0 - level
    };
    let ci_lo = if at == 0 || alt == Alternative::Less {
        0.0
    } else {
        solve(-5.0, 5.0, |t| sum(dist(t)[at..].iter().copied()) - tail).map_or(0.0, f64::exp)
    };
    let ci_hi = if a == hi || alt == Alternative::Greater {
        f64::INFINITY
    } else {
        solve(-5.0, 5.0, |t| sum(dist(t)[..=at].iter().copied()) - tail)
            .map_or(f64::INFINITY, f64::exp)
    };
    let estimate = Estimate::with_ci(
        "odds ratio",
        odds,
        Interval {
            lo: ci_lo,
            hi: ci_hi,
            level,
        },
    );
    Ok(Test {
        name: "Fisher's exact test",
        method: Method::Exact,
        statistic_name: "top left count",
        statistic: a as f64,
        df: Df::None,
        p,
        alternative: alt,
        estimate: Some(estimate.clone()),
        effect: Some(estimate),
        n: vec![total as usize],
        missing: 0,
        checks: Vec::new(),
    })
}
