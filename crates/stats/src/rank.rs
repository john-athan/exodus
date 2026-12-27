//! Tests on ranks and signs: Mann-Whitney, Wilcoxon signed rank, sign test,
//! Kruskal-Wallis and Friedman.
//!
//! The exact p value counts every arrangement of the observed midranks, so it
//! stays exact with ties (conditional on them). Above the size limit the
//! normal approximation with tie and continuity corrections is used, and the
//! result says so.

use crate::dist::{binom_cdf, chi2_sf, norm_quantile, norm_sf, norm_two_sided_p};
use crate::util::{
    check_level, clean, complete, in_range, largest, median_sorted, need, ranks, rounding_unit,
    sorted, sum, tie_sum,
};
use crate::{Alternative, Check, CheckKind, Df, Error, Estimate, Interval, Method, Result, Test};

/// Largest group size for the exact Mann-Whitney distribution, and largest
/// number of differences for the exact signed rank distribution.
pub const EXACT_LIMIT: usize = 50;
/// Largest number of pairwise differences for a Hodges-Lehmann estimate.
const PAIR_LIMIT: usize = 4_000_000;

/// How to compute the p value of a rank test.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Compute {
    /// Exact up to [`EXACT_LIMIT`], else the normal approximation.
    #[default]
    Auto,
    Approximate,
}

/// Probability of each value of the sum of doubled ranks in a random subset of
/// `take` of the given doubled ranks.
fn subset_sum(doubled: &[usize], take: usize) -> Vec<f64> {
    let total: usize = doubled.iter().sum();
    let mut ways = vec![vec![0.0f64; total + 1]; take + 1];
    ways[0][0] = 1.0;
    let mut reach = 0;
    for (i, &r) in doubled.iter().enumerate() {
        reach += r;
        for k in (1..=take.min(i + 1)).rev() {
            let (lower, upper) = ways.split_at_mut(k);
            let (from, to) = (&lower[k - 1], &mut upper[0]);
            for s in r..=reach {
                to[s] += from[s - r];
            }
        }
    }
    let mut out = ways.swap_remove(take);
    let n: f64 = out.iter().sum();
    out.iter_mut().for_each(|v| *v /= n);
    out
}

/// The p value of an exact distribution over 0.. for the observed value `w`.
fn tail_p(dist: &[f64], w: usize, alt: Alternative) -> f64 {
    let below = sum(dist[..=w].iter().copied());
    let above = sum(dist[w..].iter().copied());
    let p = match alt {
        Alternative::Less => below,
        Alternative::Greater => above,
        Alternative::TwoSided => 2.0 * below.min(above),
    };
    p.min(1.0)
}

/// Normal approximation of a statistic with mean `mu` and variance `var`,
/// corrected for continuity. Returns `(z, p)`.
fn normal_p(stat: f64, mu: f64, var: f64, alt: Alternative) -> (f64, f64) {
    let d = stat - mu;
    let sd = var.sqrt();
    match alt {
        Alternative::Greater => {
            let z = (d - 0.5) / sd;
            (z, norm_sf(z))
        }
        Alternative::Less => {
            let z = (d + 0.5) / sd;
            (z, norm_sf(-z))
        }
        Alternative::TwoSided => {
            let z = d.signum() * (d.abs() - 0.5).max(0.0) / sd;
            (z, norm_two_sided_p(z))
        }
    }
}

/// Hodges-Lehmann estimate (median of the pairwise values) with the
/// distribution-free interval between two order statistics. `rank_of(tail)`
/// is how many of the smallest to cut off.
fn hodges_lehmann(
    name: &'static str,
    mut pairs: Vec<f64>,
    cut: usize,
    level: f64,
) -> Option<Estimate> {
    pairs.sort_unstable_by(f64::total_cmp);
    let n = pairs.len();
    let mut e = Estimate::new(name, median_sorted(&pairs));
    if cut >= 1 && 2 * cut <= n {
        e.ci = Some(Interval {
            lo: pairs[cut - 1],
            hi: pairs[n - cut],
            level,
        });
    }
    Some(e)
}

/// The largest `k` with `P(U <= k - 1) <= tail` (0: none, so no finite
/// interval at this level).
fn exact_cut(dist: &[f64], tail: f64) -> usize {
    let mut acc = 0.0;
    let mut k = 0;
    for &p in dist {
        acc += p;
        if acc > tail * (1.0 + 1e-12) {
            break;
        }
        k += 1;
    }
    k
}

fn normal_cut(mu: f64, var: f64, level: f64) -> usize {
    let z = norm_quantile(0.5 + 0.5 * level);
    (mu - z * var.sqrt()).round().max(0.0) as usize
}

fn ties_check(count: usize) -> Vec<Check> {
    vec![Check {
        kind: CheckKind::Ties,
        group: None,
        statistic: Some(count as f64),
        p: None,
        holds: None,
    }]
}

/// Mann-Whitney U test (Wilcoxon rank sum) of two independent samples. The
/// statistic is U of the first sample; the effect is the rank-biserial
/// correlation `2 U / (n1 n2) - 1`.
pub fn mann_whitney(
    a: &[f64],
    b: &[f64],
    alt: Alternative,
    compute: Compute,
    level: f64,
) -> Result<Test> {
    check_level(level)?;
    let (a, b) = (clean(a)?, clean(b)?);
    let (n1, n2) = (a.x.len(), b.x.len());
    need("values in each group", 1, n1.min(n2))?;
    let mut all = a.x.clone();
    all.extend_from_slice(&b.x);
    let (r, ties) = ranks(&all);
    let n = n1 + n2;
    if ties.first() == Some(&n) {
        return Err(Error::NoSpread("All values of both groups"));
    }
    let w = sum(r[..n1].iter().copied());
    let u = w - (n1 * (n1 + 1)) as f64 / 2.0;
    let (f1, f2) = (n1 as f64, n2 as f64);
    let mu = f1 * f2 / 2.0;
    let var = f1 * f2 / 12.0 * ((n + 1) as f64 - tie_sum(&ties) / (n as f64 * (n - 1) as f64));
    let exact = compute == Compute::Auto && n1.max(n2) <= EXACT_LIMIT;
    let (p, method) = if exact {
        let doubled: Vec<usize> = r.iter().map(|&v| (2.0 * v).round() as usize).collect();
        let dist = subset_sum(&doubled, n1);
        (
            tail_p(&dist, (2.0 * w).round() as usize, alt),
            Method::Exact,
        )
    } else {
        (normal_p(u, mu, var, alt).1, Method::NormalApproximation)
    };
    let estimate = (n1.saturating_mul(n2) <= PAIR_LIMIT)
        .then(|| {
            let pairs: Vec<f64> =
                a.x.iter()
                    .flat_map(|&x| b.x.iter().map(move |&y| x - y))
                    .collect();
            let cut = if exact {
                // The interval uses the distribution without ties.
                let dist = subset_sum(&(1..=n).map(|i| 2 * i).collect::<Vec<_>>(), n1);
                let shift = n1 * (n1 + 1);
                let u_dist: Vec<f64> = (0..=n1 * n2).map(|u| dist[shift + 2 * u]).collect();
                exact_cut(&u_dist, 0.5 * (1.0 - level))
            } else {
                normal_cut(mu, var, level)
            };
            hodges_lehmann("Hodges-Lehmann shift", pairs, cut, level)
        })
        .flatten();
    let tied: usize = ties.iter().sum();
    Ok(Test {
        name: "Mann-Whitney U",
        method,
        statistic_name: "U",
        statistic: u,
        df: Df::None,
        p,
        alternative: alt,
        estimate,
        effect: Some(Estimate::new(
            "rank-biserial correlation",
            2.0 * u / (f1 * f2) - 1.0,
        )),
        n: vec![n1, n2],
        missing: a.missing + b.missing,
        checks: ties_check(tied),
    })
}

/// Wilcoxon signed rank test of the values against `mu` (zero differences are
/// dropped and counted). The statistic is the sum of the positive ranks.
pub fn wilcoxon_signed_rank(
    data: &[f64],
    mu: f64,
    alt: Alternative,
    compute: Compute,
    level: f64,
) -> Result<Test> {
    let s = clean(data)?;
    in_range(mu)?;
    let unit = rounding_unit(largest(&s.x).max(mu.abs()));
    signed_rank(
        "Wilcoxon signed rank",
        &snap(s.x.iter().map(|v| v - mu), unit),
        mu,
        s.missing,
        alt,
        compute,
        level,
    )
}

/// Wilcoxon signed rank test of the paired differences `a - b`.
pub fn wilcoxon_paired(
    a: &[f64],
    b: &[f64],
    alt: Alternative,
    compute: Compute,
    level: f64,
) -> Result<Test> {
    let (cols, missing) = complete(&[a, b])?;
    let unit = rounding_unit(largest(&cols[0]).max(largest(&cols[1])));
    let d = snap(cols[0].iter().zip(&cols[1]).map(|(x, y)| x - y), unit);
    signed_rank(
        "Wilcoxon signed rank (paired)",
        &d,
        0.0,
        missing,
        alt,
        compute,
        level,
    )
}

/// Round differences to a grid fine enough to be invisible, so that 5.1 - 5.0
/// and 4.9 - 4.8 tie as they do on paper.
fn snap(d: impl Iterator<Item = f64>, unit: f64) -> Vec<f64> {
    if unit > 0.0 {
        let grid = 2f64.powi(unit.log2().ceil() as i32);
        d.map(|v| (v / grid).round() * grid).collect()
    } else {
        d.collect()
    }
}

fn signed_rank(
    name: &'static str,
    all: &[f64],
    mu0: f64,
    missing: usize,
    alt: Alternative,
    compute: Compute,
    level: f64,
) -> Result<Test> {
    check_level(level)?;
    let d: Vec<f64> = all.iter().copied().filter(|&v| v != 0.0).collect();
    let zeros = all.len() - d.len();
    let n = d.len();
    need("non-zero differences", 1, n)?;
    let abs: Vec<f64> = d.iter().map(|v| v.abs()).collect();
    let (r, ties) = ranks(&abs);
    let w = sum(r.iter().zip(&d).filter(|(_, d)| **d > 0.0).map(|(r, _)| *r));
    let nf = n as f64;
    let total = nf * (nf + 1.0) / 2.0;
    let mu = total / 2.0;
    let var = nf * (nf + 1.0) * (2.0 * nf + 1.0) / 24.0 - tie_sum(&ties) / 48.0;
    let exact = compute == Compute::Auto && n <= EXACT_LIMIT;
    // Probability of each sum of doubled ranks under random signs.
    let signs = |doubled: &[usize]| {
        let mut dist = vec![0.0f64; doubled.iter().sum::<usize>() + 1];
        dist[0] = 1.0;
        let mut reach = 0;
        for &r in doubled {
            reach += r;
            for s in (0..=reach).rev() {
                let with = if s >= r { dist[s - r] } else { 0.0 };
                dist[s] = 0.5 * (dist[s] + with);
            }
        }
        dist
    };
    let (p, method) = if exact {
        let doubled: Vec<usize> = r.iter().map(|&v| (2.0 * v).round() as usize).collect();
        (
            tail_p(&signs(&doubled), (2.0 * w).round() as usize, alt),
            Method::Exact,
        )
    } else {
        (normal_p(w, mu, var, alt).1, Method::NormalApproximation)
    };
    let estimate = (all.len().saturating_mul(all.len() + 1) / 2 <= PAIR_LIMIT)
        .then(|| {
            let mut pairs = Vec::with_capacity(n * (n + 1) / 2);
            for i in 0..n {
                for j in i..n {
                    pairs.push(mu0 + 0.5 * (d[i] + d[j]));
                }
            }
            let cut = if exact {
                let dist = signs(&(1..=n).map(|i| 2 * i).collect::<Vec<_>>());
                let w_dist: Vec<f64> = (0..=n * (n + 1) / 2).map(|w| dist[2 * w]).collect();
                exact_cut(&w_dist, 0.5 * (1.0 - level))
            } else {
                normal_cut(mu, var, level)
            };
            hodges_lehmann("pseudomedian", pairs, cut, level)
        })
        .flatten();
    let mut checks = ties_check(ties.iter().sum());
    checks.push(Check {
        kind: CheckKind::ZeroDifferences,
        group: None,
        statistic: Some(zeros as f64),
        p: None,
        holds: None,
    });
    Ok(Test {
        name,
        method,
        statistic_name: "W+",
        statistic: w,
        df: Df::None,
        p,
        alternative: alt,
        estimate,
        effect: Some(Estimate::new(
            "matched-pairs rank-biserial correlation",
            2.0 * w / total - 1.0,
        )),
        n: vec![n],
        missing,
        checks,
    })
}

/// Sign test of the median against `mu`: exact binomial for every n. Values
/// equal to `mu` are dropped and counted.
pub fn sign_test(data: &[f64], mu: f64, alt: Alternative, level: f64) -> Result<Test> {
    check_level(level)?;
    let s = clean(data)?;
    in_range(mu)?;
    let x = sorted(&s.x);
    let n_all = x.len();
    let plus = x.iter().filter(|&&v| v > mu).count() as u64;
    let minus = x.iter().filter(|&&v| v < mu).count() as u64;
    let n = plus + minus;
    need(
        "values different from the hypothesised median",
        1,
        n as usize,
    )?;
    let below = binom_cdf(plus, n, 0.5);
    let above = binom_cdf(minus, n, 0.5);
    let p = match alt {
        Alternative::Less => below,
        Alternative::Greater => above,
        Alternative::TwoSided => (2.0 * below.min(above)).min(1.0),
    };
    // Interval between order statistics of all values.
    let tail = 0.5 * (1.0 - level);
    let mut cut = 0;
    while cut < n_all / 2 && binom_cdf(cut as u64, n_all as u64, 0.5) <= tail {
        cut += 1;
    }
    let mut median = Estimate::new("median", median_sorted(&x));
    if cut >= 1 {
        median.ci = Some(Interval {
            lo: x[cut - 1],
            hi: x[n_all - cut],
            level,
        });
    }
    Ok(Test {
        name: "Sign test",
        method: Method::Exact,
        statistic_name: "values above",
        statistic: plus as f64,
        df: Df::None,
        p,
        alternative: alt,
        estimate: Some(median),
        effect: Some(Estimate::new("share above", plus as f64 / n as f64)),
        n: vec![n as usize],
        missing: s.missing,
        checks: vec![Check {
            kind: CheckKind::ZeroDifferences,
            group: None,
            statistic: Some((n_all as u64 - n) as f64),
            p: None,
            holds: None,
        }],
    })
}

/// Kruskal-Wallis H test of independent groups, corrected for ties; p from the
/// chi-square approximation. The effect is epsilon squared, `H / (N - 1)`.
pub fn kruskal_wallis(groups: &[&[f64]]) -> Result<Test> {
    need("groups", 2, groups.len())?;
    let mut all = Vec::new();
    let mut sizes = Vec::new();
    let mut missing = 0;
    for g in groups {
        let s = clean(g)?;
        need("values in each group", 1, s.x.len())?;
        missing += s.missing;
        sizes.push(s.x.len());
        all.extend(s.x);
    }
    let n = all.len();
    let nf = n as f64;
    let (r, ties) = ranks(&all);
    if ties.first() == Some(&n) {
        return Err(Error::NoSpread("All values"));
    }
    let mut at = 0;
    let mut h = 0.0;
    for &len in &sizes {
        let mean = sum(r[at..at + len].iter().copied()) / len as f64;
        h += len as f64 * (mean - (nf + 1.0) / 2.0).powi(2);
        at += len;
    }
    h *= 12.0 / (nf * (nf + 1.0));
    h /= 1.0 - tie_sum(&ties) / (nf * nf * nf - nf);
    let df = (groups.len() - 1) as f64;
    Ok(Test {
        name: "Kruskal-Wallis",
        method: Method::Approximation,
        statistic_name: "H",
        statistic: h,
        df: Df::One(df),
        p: chi2_sf(h, df),
        alternative: Alternative::TwoSided,
        estimate: None,
        effect: Some(Estimate::new("epsilon squared", h / (nf - 1.0))),
        n: sizes,
        missing,
        checks: ties_check(ties.iter().sum()),
    })
}

/// Friedman test of related columns (one row per subject), corrected for ties;
/// rows with a missing value are left out. The effect is Kendall's W.
pub fn friedman(columns: &[&[f64]]) -> Result<Test> {
    let k = columns.len();
    need("conditions", 3, k)?;
    let (cols, missing) = complete(columns)?;
    let n = cols[0].len();
    need("complete rows", 2, n)?;
    let mut rank_sum = vec![0.0; k];
    let mut ties = 0.0;
    let mut tied = 0;
    let mut row = vec![0.0; k];
    for i in 0..n {
        for j in 0..k {
            row[j] = cols[j][i];
        }
        let (r, t) = ranks(&row);
        ties += tie_sum(&t);
        tied += t.iter().sum::<usize>();
        for j in 0..k {
            rank_sum[j] += r[j];
        }
    }
    let (nf, kf) = (n as f64, k as f64);
    let correction = 1.0 - ties / (nf * (kf * kf * kf - kf));
    if correction <= 0.0 {
        return Err(Error::NoSpread("The values within every row"));
    }
    let between: f64 = rank_sum
        .iter()
        .map(|&s| (s - nf * (kf + 1.0) / 2.0).powi(2))
        .sum();
    let q = 12.0 * between / (nf * kf * (kf + 1.0)) / correction;
    Ok(Test {
        name: "Friedman",
        method: Method::Approximation,
        statistic_name: "chi-square",
        statistic: q,
        df: Df::One(kf - 1.0),
        p: chi2_sf(q, kf - 1.0),
        alternative: Alternative::TwoSided,
        estimate: None,
        effect: Some(Estimate::new("Kendall's W", q / (nf * (kf - 1.0)))),
        n: vec![n; k],
        missing,
        checks: ties_check(tied),
    })
}
