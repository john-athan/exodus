//! Comparisons between groups after an omnibus test.

use crate::dist::{
    dunnett_critical, dunnett_sf, f_quantile, f_sf, norm_two_sided_p, studentized_range_critical,
    studentized_range_sf, t_quantile, t_two_sided_p,
};
use crate::util::{Moments, check_level, clean, need, ranks, sum, tie_sum};
use crate::{Df, Error, Interval, Result};

/// Adjustment of a family of p values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adjust {
    None,
    Bonferroni,
    /// Step-down Bonferroni; never weaker than Bonferroni.
    Holm,
    Sidak,
}

/// Adjusted p values, in the order given.
pub fn adjust_p(p: &[f64], how: Adjust) -> Vec<f64> {
    let m = p.len() as f64;
    match how {
        Adjust::None => p.to_vec(),
        Adjust::Bonferroni => p.iter().map(|p| (p * m).min(1.0)).collect(),
        Adjust::Sidak => p.iter().map(|p| -(m * (-p).ln_1p()).exp_m1()).collect(),
        Adjust::Holm => {
            let mut order: Vec<usize> = (0..p.len()).collect();
            order.sort_by(|&a, &b| p[a].total_cmp(&p[b]));
            let mut out = vec![0.0; p.len()];
            let mut highest = 0.0f64;
            for (rank, &i) in order.iter().enumerate() {
                highest = highest.max((m - rank as f64) * p[i]).min(1.0);
                out[i] = highest;
            }
            out
        }
    }
}

/// A method comparing group means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Posthoc {
    /// Tukey's HSD (Tukey-Kramer for unequal sizes).
    Tukey,
    Bonferroni,
    Holm,
    Sidak,
    Scheffe,
    /// Fisher's least significant difference: no family-wise protection.
    FisherLsd,
    /// For unequal variances.
    GamesHowell,
    /// Every group against the control at this index.
    Dunnett(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Comparison {
    /// Group indices; `diff` is mean (or mean rank) of `a` minus that of `b`.
    pub a: usize,
    pub b: usize,
    pub diff: f64,
    pub se: f64,
    /// t, q or z, as `statistic_name` of the family says.
    pub statistic: f64,
    pub df: Df,
    /// Adjusted for the family.
    pub p: f64,
    /// Simultaneous interval of the difference; `None` for step-down and rank
    /// methods, which have none.
    pub ci: Option<Interval>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Comparisons {
    pub method: &'static str,
    pub statistic_name: &'static str,
    pub pairs: Vec<Comparison>,
    pub n: Vec<usize>,
    pub means: Vec<f64>,
    pub missing: usize,
}

fn groups_of(groups: &[&[f64]], each: usize) -> Result<(Vec<Vec<f64>>, usize)> {
    need("groups", 2, groups.len())?;
    if groups.len() > 100 {
        return crate::undefined("More than 100 groups; comparing all pairs is not meaningful.");
    }
    let mut out = Vec::new();
    let mut missing = 0;
    for g in groups {
        let s = clean(g)?;
        need("values in each group", each, s.x.len())?;
        missing += s.missing;
        out.push(s.x);
    }
    Ok((out, missing))
}

/// Compare group means. `level` sets the confidence of the intervals.
pub fn compare_means(groups: &[&[f64]], method: Posthoc, level: f64) -> Result<Comparisons> {
    check_level(level)?;
    let games = method == Posthoc::GamesHowell;
    let (g, missing) = groups_of(groups, if games { 2 } else { 1 })?;
    let k = g.len();
    // Differences of means are taken after removing a common offset.
    let base = g[0][0];
    let m: Vec<Moments> = g
        .iter()
        .map(|x| Moments::of(&x.iter().map(|v| v - base).collect::<Vec<_>>()))
        .collect();
    let total: usize = m.iter().map(|m| m.n).sum();
    let df_error = total as f64 - k as f64;
    let mse = sum(m.iter().map(|m| m.ss)) / df_error;
    if !games {
        need("values", k + 1, total)?;
        if !(mse > 0.0) {
            return Err(Error::NoSpread("The values within each group"));
        }
    }
    let alpha = 1.0 - level;
    let pairs: Vec<(usize, usize)> = match method {
        Posthoc::Dunnett(c) => {
            if c >= k {
                return crate::undefined("The control group does not exist.");
            }
            (0..k).filter(|&i| i != c).map(|i| (i, c)).collect()
        }
        _ => (0..k)
            .flat_map(|i| (i + 1..k).map(move |j| (i, j)))
            .collect(),
    };
    let count = pairs.len() as f64;
    // Lambdas of Dunnett's correlation and the critical values that do not
    // depend on the pair.
    let lambda: Vec<f64> = pairs
        .iter()
        .map(|&(i, c)| (m[i].n as f64 / (m[i].n + m[c].n) as f64).sqrt())
        .collect();
    let critical = match method {
        Posthoc::Tukey => studentized_range_critical(alpha, k, df_error),
        Posthoc::Dunnett(_) => dunnett_critical(alpha, &lambda, df_error),
        Posthoc::Bonferroni => t_quantile(1.0 - alpha / (2.0 * count), df_error),
        Posthoc::Sidak => t_quantile(1.0 - 0.5 * -((-alpha).ln_1p() / count).exp_m1(), df_error),
        Posthoc::Scheffe => ((k - 1) as f64 * f_quantile(level, (k - 1) as f64, df_error)).sqrt(),
        Posthoc::FisherLsd => t_quantile(1.0 - alpha / 2.0, df_error),
        Posthoc::Holm | Posthoc::GamesHowell => 0.0,
    };
    let mut out = Vec::with_capacity(pairs.len());
    for &(a, b) in &pairs {
        let diff = m[a].mean - m[b].mean;
        let (na, nb) = (m[a].n as f64, m[b].n as f64);
        let (se, df) = if games {
            let (u, v) = (m[a].var() / na, m[b].var() / nb);
            if !(u + v > 0.0) {
                return Err(Error::NoSpread("The values of two groups"));
            }
            (
                (u + v).sqrt(),
                (u + v).powi(2) / (u * u / (na - 1.0) + v * v / (nb - 1.0)),
            )
        } else {
            ((mse * (1.0 / na + 1.0 / nb)).sqrt(), df_error)
        };
        let t = diff / se;
        let sqrt2 = std::f64::consts::SQRT_2;
        let (statistic, p, half) = match method {
            Posthoc::Tukey => {
                let q = t.abs() * sqrt2;
                (q, studentized_range_sf(q, k, df), Some(critical / sqrt2))
            }
            Posthoc::GamesHowell => {
                let q = t.abs() * sqrt2;
                let crit = studentized_range_critical(alpha, k, df);
                (q, studentized_range_sf(q, k, df), Some(crit / sqrt2))
            }
            Posthoc::Dunnett(_) => (t, dunnett_sf(t, &lambda, df), Some(critical)),
            Posthoc::Scheffe => {
                let d1 = (k - 1) as f64;
                (t, f_sf(t * t / d1, d1, df), Some(critical))
            }
            Posthoc::Holm => (t, t_two_sided_p(t, df), None),
            Posthoc::Bonferroni | Posthoc::Sidak | Posthoc::FisherLsd => {
                (t, t_two_sided_p(t, df), Some(critical))
            }
        };
        out.push(Comparison {
            a,
            b,
            diff,
            se,
            statistic,
            df: Df::One(df),
            p,
            ci: half.map(|h| Interval {
                lo: diff - h * se,
                hi: diff + h * se,
                level,
            }),
        });
    }
    let how = match method {
        Posthoc::Bonferroni => Adjust::Bonferroni,
        Posthoc::Holm => Adjust::Holm,
        Posthoc::Sidak => Adjust::Sidak,
        _ => Adjust::None,
    };
    let adjusted = adjust_p(&out.iter().map(|c| c.p).collect::<Vec<_>>(), how);
    for (c, p) in out.iter_mut().zip(adjusted) {
        c.p = p;
    }
    let (name, statistic_name) = match method {
        Posthoc::Tukey => ("Tukey HSD", "q"),
        Posthoc::Bonferroni => ("Bonferroni", "t"),
        Posthoc::Holm => ("Holm", "t"),
        Posthoc::Sidak => ("Sidak", "t"),
        Posthoc::Scheffe => ("Scheffe", "t"),
        Posthoc::FisherLsd => ("Fisher LSD", "t"),
        Posthoc::GamesHowell => ("Games-Howell", "q"),
        Posthoc::Dunnett(_) => ("Dunnett", "t"),
    };
    Ok(Comparisons {
        method: name,
        statistic_name,
        pairs: out,
        n: m.iter().map(|m| m.n).collect(),
        means: m.iter().map(|m| base + m.mean).collect(),
        missing,
    })
}

/// Dunn's test of mean ranks after Kruskal-Wallis, with tie correction.
pub fn dunn(groups: &[&[f64]], how: Adjust) -> Result<Comparisons> {
    let (g, missing) = groups_of(groups, 1)?;
    let all: Vec<f64> = g.iter().flatten().copied().collect();
    let n = all.len();
    let (r, ties) = ranks(&all);
    if ties.first() == Some(&n) {
        return Err(Error::NoSpread("All values"));
    }
    let mut at = 0;
    let means: Vec<f64> = g
        .iter()
        .map(|x| {
            at += x.len();
            sum(r[at - x.len()..at].iter().copied()) / x.len() as f64
        })
        .collect();
    let nf = n as f64;
    let var = nf * (nf + 1.0) / 12.0 - tie_sum(&ties) / (12.0 * (nf - 1.0));
    let mut pairs = Vec::new();
    for a in 0..g.len() {
        for b in a + 1..g.len() {
            let diff = means[a] - means[b];
            let se = (var * (1.0 / g[a].len() as f64 + 1.0 / g[b].len() as f64)).sqrt();
            let z = diff / se;
            pairs.push(Comparison {
                a,
                b,
                diff,
                se,
                statistic: z,
                df: Df::None,
                p: norm_two_sided_p(z),
                ci: None,
            });
        }
    }
    let adjusted = adjust_p(&pairs.iter().map(|c| c.p).collect::<Vec<_>>(), how);
    for (c, p) in pairs.iter_mut().zip(adjusted) {
        c.p = p;
    }
    Ok(Comparisons {
        method: match how {
            Adjust::None => "Dunn (unadjusted)",
            Adjust::Bonferroni => "Dunn-Bonferroni",
            Adjust::Holm => "Dunn-Holm",
            Adjust::Sidak => "Dunn-Sidak",
        },
        statistic_name: "z",
        pairs,
        n: g.iter().map(Vec::len).collect(),
        means,
        missing,
    })
}
