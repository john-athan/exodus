//! Comparing means of one or two samples, and comparing variances.

use crate::dist::{f_cdf, f_quantile, f_sf, noncentral_t_cdf, t_quantile};
use crate::normality::normality_check;
use crate::util::{
    Moments, check_level, clean, complete, largest, median_sorted, need, rounding_unit, solve,
    sorted, sum,
};
use crate::{Alternative, Check, CheckKind, Df, Error, Estimate, Interval, Method, Result, Test};
use exodus_fit::special::{t_cdf, t_two_sided_p};

pub(crate) fn t_p(t: f64, df: f64, alt: Alternative) -> f64 {
    match alt {
        Alternative::TwoSided => t_two_sided_p(t, df),
        Alternative::Less => t_cdf(t, df),
        Alternative::Greater => t_cdf(-t, df),
    }
}

/// Interval of `value` with standard error `se`; one side open for a
/// one-sided alternative.
fn t_interval(value: f64, se: f64, df: f64, alt: Alternative, level: f64) -> Interval {
    let h = match alt {
        Alternative::TwoSided => t_quantile(0.5 + 0.5 * level, df) * se,
        _ => t_quantile(level, df) * se,
    };
    Interval {
        lo: if alt == Alternative::Less {
            f64::NEG_INFINITY
        } else {
            value - h
        },
        hi: if alt == Alternative::Greater {
            f64::INFINITY
        } else {
            value + h
        },
        level,
    }
}

/// A standardized difference `d = t * factor` with the interval that inverts
/// the noncentral t distribution (two-sided). Skipped where |t| is so large
/// that the quadrature loses its accuracy.
fn cohen_d(name: &'static str, t: f64, factor: f64, df: f64, level: f64) -> Estimate {
    let mut e = Estimate::new(name, t * factor);
    if t.abs() <= 37.0 {
        let ncp = |p: f64| solve(t - 2.0, t + 2.0, |d| noncentral_t_cdf(t, df, d) - p);
        if let (Some(lo), Some(hi)) = (ncp(0.5 + 0.5 * level), ncp(0.5 - 0.5 * level)) {
            e.ci = Some(Interval {
                lo: lo * factor,
                hi: hi * factor,
                level,
            });
        }
    }
    e
}

/// One-sample t-test of the mean against `mu`.
pub fn t_test_one(data: &[f64], mu: f64, alt: Alternative, level: f64) -> Result<Test> {
    let s = clean(data)?;
    one_sample(
        "One-sample t-test",
        &s.x,
        s.missing,
        mu,
        alt,
        level,
        "Cohen's d",
    )
}

fn one_sample(
    name: &'static str,
    x: &[f64],
    missing: usize,
    mu: f64,
    alt: Alternative,
    level: f64,
    effect: &'static str,
) -> Result<Test> {
    check_level(level)?;
    let n = x.len();
    need("values", 2, n)?;
    crate::util::in_range(mu)?;
    // Deviations from mu keep the digits of values far from zero.
    let m = Moments::of(&x.iter().map(|v| v - mu).collect::<Vec<_>>());
    if m.ss == 0.0 {
        return Err(Error::NoSpread("The values"));
    }
    let nf = n as f64;
    let se = m.sd() / nf.sqrt();
    let t = m.mean / se;
    let mean = mu + m.mean;
    let df = nf - 1.0;
    Ok(Test {
        name,
        method: Method::Distribution,
        statistic_name: "t",
        statistic: t,
        df: Df::One(df),
        p: t_p(t, df, alt),
        alternative: alt,
        estimate: Some(Estimate::with_ci(
            "mean",
            mean,
            t_interval(mean, se, df, alt, level),
        )),
        effect: Some(cohen_d(effect, t, 1.0 / nf.sqrt(), df, level)),
        n: vec![n],
        missing,
        checks: vec![normality_check(x, None)],
    })
}

/// Paired t-test: a one-sample test of the differences `a - b` row by row.
pub fn t_test_paired(a: &[f64], b: &[f64], alt: Alternative, level: f64) -> Result<Test> {
    let (cols, missing) = complete(&[a, b])?;
    need("complete pairs", 2, cols[0].len())?;
    let d: Vec<f64> = cols[0].iter().zip(&cols[1]).map(|(x, y)| x - y).collect();
    let unit = rounding_unit(largest(&cols[0]).max(largest(&cols[1])));
    if d.iter().all(|v| (v - d[0]).abs() <= unit) {
        return Err(Error::NoSpread("The differences"));
    }
    let mut t = one_sample(
        "Paired t-test",
        &d,
        missing,
        0.0,
        alt,
        level,
        "Cohen's d of the differences",
    )?;
    if let Some(e) = &mut t.estimate {
        e.name = "mean difference";
    }
    Ok(t)
}

/// The checks of a two-sample comparison of means.
pub(crate) fn group_checks(groups: &[Vec<f64>]) -> Vec<Check> {
    let mut checks: Vec<Check> = groups
        .iter()
        .enumerate()
        .map(|(i, g)| normality_check(g, Some(i)))
        .collect();
    let vars: Vec<f64> = groups
        .iter()
        .filter(|g| g.len() >= 2)
        .map(|g| Moments::of(g).var())
        .collect();
    let max = vars.iter().copied().fold(0.0, f64::max);
    let min = vars.iter().copied().fold(f64::INFINITY, f64::min);
    if vars.len() == groups.len() && min > 0.0 {
        checks.push(Check {
            kind: CheckKind::VarianceRatio,
            group: None,
            statistic: Some(max / min),
            p: None,
            holds: None,
        });
    }
    if let Some((f, _, _, p)) = levene_f(groups, true) {
        checks.push(Check {
            kind: CheckKind::EqualVariance,
            group: None,
            statistic: Some(f),
            p: Some(p),
            holds: Some(p >= 0.05),
        });
    }
    checks
}

/// Two-sample t-test of `mean(a) - mean(b)`. `equal_variance` chooses
/// Student's pooled test; otherwise Welch's.
pub fn t_test_two(
    a: &[f64],
    b: &[f64],
    equal_variance: bool,
    alt: Alternative,
    level: f64,
) -> Result<Test> {
    check_level(level)?;
    let (a, b) = (clean(a)?, clean(b)?);
    let (n1, n2) = (a.x.len(), b.x.len());
    need("values in each group", 2, n1.min(n2))?;
    let base = a.x[0];
    let shifted = |x: &[f64]| Moments::of(&x.iter().map(|v| v - base).collect::<Vec<_>>());
    let (m1, m2) = (shifted(&a.x), shifted(&b.x));
    let (f1, f2) = (n1 as f64, n2 as f64);
    let diff = m1.mean - m2.mean;
    let pooled = (m1.ss + m2.ss) / (f1 + f2 - 2.0);
    let (se, df) = if equal_variance {
        ((pooled * (1.0 / f1 + 1.0 / f2)).sqrt(), f1 + f2 - 2.0)
    } else {
        let (u, v) = (m1.var() / f1, m2.var() / f2);
        (
            (u + v).sqrt(),
            (u + v).powi(2) / (u * u / (f1 - 1.0) + v * v / (f2 - 1.0)),
        )
    };
    if !(se > 0.0) {
        return Err(Error::NoSpread("The values within each group"));
    }
    let t = diff / se;
    // Cohen's d uses the pooled SD; its interval is exact for Student's test.
    let factor = (1.0 / f1 + 1.0 / f2).sqrt();
    let effect = if equal_variance {
        cohen_d("Cohen's d", t, factor, df, level)
    } else {
        Estimate::new("Cohen's d", diff / pooled.sqrt())
    };
    Ok(Test {
        name: if equal_variance {
            "Student's two-sample t-test"
        } else {
            "Welch's two-sample t-test"
        },
        method: Method::Distribution,
        statistic_name: "t",
        statistic: t,
        df: Df::One(df),
        p: t_p(t, df, alt),
        alternative: alt,
        estimate: Some(Estimate::with_ci(
            "difference of means",
            diff,
            t_interval(diff, se, df, alt, level),
        )),
        effect: Some(effect),
        n: vec![n1, n2],
        missing: a.missing + b.missing,
        checks: group_checks(&[a.x, b.x]),
    })
}

/// F test of the ratio of two variances. Sensitive to departures from
/// normality, which its checks report.
pub fn f_test_variances(a: &[f64], b: &[f64], alt: Alternative, level: f64) -> Result<Test> {
    check_level(level)?;
    let (a, b) = (clean(a)?, clean(b)?);
    let (n1, n2) = (a.x.len(), b.x.len());
    need("values in each group", 2, n1.min(n2))?;
    let (v1, v2) = (Moments::of(&a.x).var(), Moments::of(&b.x).var());
    if !(v1 > 0.0 && v2 > 0.0) {
        return Err(Error::NoSpread("The values of a group"));
    }
    let f = v1 / v2;
    let (d1, d2) = ((n1 - 1) as f64, (n2 - 1) as f64);
    let p = match alt {
        Alternative::TwoSided => (2.0 * f_cdf(f, d1, d2).min(f_sf(f, d1, d2))).min(1.0),
        Alternative::Less => f_cdf(f, d1, d2),
        Alternative::Greater => f_sf(f, d1, d2),
    };
    let tail = if alt == Alternative::TwoSided {
        0.5 * (1.0 - level)
    } else {
        1.0 - level
    };
    let ci = Interval {
        lo: if alt == Alternative::Less {
            0.0
        } else {
            f / f_quantile(1.0 - tail, d1, d2)
        },
        hi: if alt == Alternative::Greater {
            f64::INFINITY
        } else {
            f / f_quantile(tail, d1, d2)
        },
        level,
    };
    Ok(Test {
        name: "F test of variances",
        method: Method::Distribution,
        statistic_name: "F",
        statistic: f,
        df: Df::Two(d1, d2),
        p,
        alternative: alt,
        estimate: Some(Estimate::with_ci("ratio of variances", f, ci)),
        effect: Some(Estimate::with_ci("ratio of variances", f, ci)),
        n: vec![n1, n2],
        missing: a.missing + b.missing,
        checks: vec![
            normality_check(&a.x, Some(0)),
            normality_check(&b.x, Some(1)),
        ],
    })
}

/// One-way ANOVA F of the absolute deviations from each group's centre:
/// `(F, df1, df2, p)`, `None` where it is undefined.
fn levene_f(groups: &[Vec<f64>], median: bool) -> Option<(f64, f64, f64, f64)> {
    let k = groups.len();
    if k < 2 || groups.iter().any(|g| g.len() < 2) {
        return None;
    }
    let dev: Vec<Vec<f64>> = groups
        .iter()
        .map(|g| {
            let c = if median {
                median_sorted(&sorted(g))
            } else {
                Moments::of(g).mean
            };
            g.iter().map(|v| (v - c).abs()).collect()
        })
        .collect();
    let (between, within, _, n) = crate::anova::sums_of_squares(&dev);
    let (d1, d2) = ((k - 1) as f64, (n - k) as f64);
    let f = between / d1 / (within / d2);
    (within > 0.0).then(|| (f, d1, d2, f_sf(f, d1, d2)))
}

fn clean_groups(groups: &[&[f64]], at_least: usize) -> Result<(Vec<Vec<f64>>, usize)> {
    need("groups", 2, groups.len())?;
    let mut out = Vec::new();
    let mut missing = 0;
    for g in groups {
        let s = clean(g)?;
        need("values in each group", at_least, s.x.len())?;
        missing += s.missing;
        out.push(s.x);
    }
    Ok((out, missing))
}

fn variance_test(
    name: &'static str,
    statistic_name: &'static str,
    (stat, df, p): (f64, Df, f64),
    groups: &[Vec<f64>],
    missing: usize,
) -> Test {
    let vars: Vec<f64> = groups.iter().map(|g| Moments::of(g).var()).collect();
    let max = vars.iter().copied().fold(0.0, f64::max);
    let min = vars.iter().copied().fold(f64::INFINITY, f64::min);
    Test {
        name,
        method: Method::Distribution,
        statistic_name,
        statistic: stat,
        df,
        p,
        alternative: Alternative::TwoSided,
        estimate: None,
        effect: (min > 0.0).then(|| Estimate::new("largest over smallest variance", max / min)),
        n: groups.iter().map(Vec::len).collect(),
        missing,
        checks: groups
            .iter()
            .enumerate()
            .map(|(i, g)| normality_check(g, Some(i)))
            .collect(),
    }
}

/// Levene's test of equal variances (deviations from the group mean), or
/// Brown and Forsythe's (from the median) with `median`.
pub fn levene(groups: &[&[f64]], median: bool) -> Result<Test> {
    let (g, missing) = clean_groups(groups, 2)?;
    let Some((f, d1, d2, p)) = levene_f(&g, median) else {
        return Err(Error::NoSpread("The deviations within each group"));
    };
    let name = if median { "Brown-Forsythe" } else { "Levene" };
    Ok(variance_test(
        name,
        "F",
        (f, Df::Two(d1, d2), p),
        &g,
        missing,
    ))
}

/// Bartlett's test of equal variances; needs normal groups.
pub fn bartlett(groups: &[&[f64]]) -> Result<Test> {
    let (g, missing) = clean_groups(groups, 2)?;
    let k = g.len() as f64;
    let mut pooled = 0.0;
    let mut logs = Vec::new();
    let mut inv = Vec::new();
    let mut df_total = 0.0;
    for x in &g {
        let m = Moments::of(x);
        if m.ss == 0.0 {
            return Err(Error::NoSpread("The values of a group"));
        }
        let df = (x.len() - 1) as f64;
        pooled += m.ss;
        logs.push(df * m.var().ln());
        inv.push(1.0 / df);
        df_total += df;
    }
    pooled /= df_total;
    let t = (df_total * pooled.ln() - sum(logs))
        / (1.0 + (sum(inv) - 1.0 / df_total) / (3.0 * (k - 1.0)));
    let p = crate::dist::chi2_sf(t, k - 1.0);
    Ok(variance_test(
        "Bartlett",
        "chi-square",
        (t, Df::One(k - 1.0), p),
        &g,
        missing,
    ))
}
