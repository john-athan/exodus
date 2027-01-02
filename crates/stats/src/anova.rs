//! Analysis of variance: one-way, Welch, two-way and repeated measures.

use crate::dist::f_sf;
use crate::normality::normality_check;
use crate::ttest::group_checks;
use crate::util::{Moments, clean, complete, in_range, largest, need, rounding_unit, sum};
use crate::{Alternative, Check, CheckKind, Df, Error, Estimate, Method, Result, Test};

/// Between-group and within-group sums of squares, grand mean and count. The
/// values are shifted by one of them first, which keeps the digits of data
/// with a large offset.
pub(crate) fn sums_of_squares(groups: &[Vec<f64>]) -> (f64, f64, f64, usize) {
    let base = groups
        .iter()
        .find_map(|g| g.first())
        .copied()
        .unwrap_or(0.0);
    let n: usize = groups.iter().map(Vec::len).sum();
    let shifted: Vec<Vec<f64>> = groups
        .iter()
        .map(|g| g.iter().map(|v| v - base).collect())
        .collect();
    let grand = sum(shifted.iter().flatten().copied()) / n as f64;
    let moments: Vec<Moments> = shifted.iter().map(|g| Moments::of(g)).collect();
    let between = sum(moments
        .iter()
        .map(|m| m.n as f64 * (m.mean - grand).powi(2)));
    let within = sum(moments.iter().map(|m| m.ss));
    (between, within, base + grand, n)
}

/// One line of an ANOVA table.
#[derive(Clone, Debug, PartialEq)]
pub struct AnovaRow {
    pub source: &'static str,
    pub ss: f64,
    pub df: f64,
    pub ms: Option<f64>,
    pub f: Option<f64>,
    pub p: Option<f64>,
    /// Partial eta squared.
    pub effect: Option<f64>,
}

fn effect_row(source: &'static str, ss: f64, df: f64, ss_error: f64, df_error: f64) -> AnovaRow {
    let f = ss / df / (ss_error / df_error);
    AnovaRow {
        source,
        ss,
        df,
        ms: Some(ss / df),
        f: Some(f),
        p: Some(f_sf(f, df, df_error)),
        effect: Some(ss / (ss + ss_error)),
    }
}

fn plain_row(source: &'static str, ss: f64, df: f64) -> AnovaRow {
    AnovaRow {
        source,
        ss,
        df,
        ms: (source != "total").then_some(ss / df),
        f: None,
        p: None,
        effect: None,
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Anova {
    /// The omnibus test. Its effect is eta squared.
    pub test: Test,
    /// Between, within, total.
    pub table: Vec<AnovaRow>,
    pub omega_squared: f64,
    pub means: Vec<f64>,
    pub r_squared: f64,
    pub residual_sd: f64,
}

fn clean_groups(groups: &[&[f64]], each: usize) -> Result<(Vec<Vec<f64>>, usize)> {
    need("groups", 2, groups.len())?;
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

/// One-way ANOVA of independent groups.
pub fn anova_one_way(groups: &[&[f64]]) -> Result<Anova> {
    let (g, missing) = clean_groups(groups, 1)?;
    let k = g.len();
    let n: usize = g.iter().map(Vec::len).sum();
    need("values", k + 1, n)?;
    let (between, within, _, _) = sums_of_squares(&g);
    if !(within > 0.0) {
        return Err(Error::NoSpread("The values within each group"));
    }
    let (d1, d2) = ((k - 1) as f64, (n - k) as f64);
    let ms_within = within / d2;
    let f = between / d1 / ms_within;
    let total = between + within;
    let omega = (between - d1 * ms_within) / (total + ms_within);
    let test = Test {
        name: "One-way ANOVA",
        method: Method::Distribution,
        statistic_name: "F",
        statistic: f,
        df: Df::Two(d1, d2),
        p: f_sf(f, d1, d2),
        alternative: Alternative::TwoSided,
        estimate: None,
        effect: Some(Estimate::new("eta squared", between / total)),
        n: g.iter().map(Vec::len).collect(),
        missing,
        checks: group_checks(&g),
    };
    Ok(Anova {
        table: vec![
            effect_row("between groups", between, d1, within, d2),
            plain_row("within groups", within, d2),
            plain_row("total", total, d1 + d2),
        ],
        omega_squared: omega,
        means: g.iter().map(|x| Moments::of(x).mean).collect(),
        r_squared: between / total,
        residual_sd: ms_within.sqrt(),
        test,
    })
}

/// Welch's one-way ANOVA, which does not assume equal variances.
pub fn anova_welch(groups: &[&[f64]]) -> Result<Test> {
    let (g, missing) = clean_groups(groups, 2)?;
    let k = g.len() as f64;
    let m: Vec<Moments> = g.iter().map(|x| Moments::of(x)).collect();
    if m.iter().any(|m| m.ss == 0.0) {
        return Err(Error::NoSpread("The values of a group"));
    }
    let w: Vec<f64> = m.iter().map(|m| m.n as f64 / m.var()).collect();
    let total_w = sum(w.iter().copied());
    let base = m[0].mean;
    let mean = sum(w.iter().zip(&m).map(|(w, m)| w * (m.mean - base))) / total_w;
    let a = sum(w
        .iter()
        .zip(&m)
        .map(|(w, m)| w * (m.mean - base - mean).powi(2)))
        / (k - 1.0);
    let lambda = sum(w
        .iter()
        .zip(&m)
        .map(|(w, m)| (1.0 - w / total_w).powi(2) / (m.n - 1) as f64));
    let f = a / (1.0 + 2.0 * (k - 2.0) / (k * k - 1.0) * lambda);
    let (d1, d2) = (k - 1.0, (k * k - 1.0) / (3.0 * lambda));
    let mut checks = group_checks(&g);
    // Welch's test does not assume equal variances.
    checks.retain(|c| c.kind != CheckKind::EqualVariance);
    Ok(Test {
        name: "Welch's one-way ANOVA",
        method: Method::Approximation,
        statistic_name: "F",
        statistic: f,
        df: Df::Two(d1, d2),
        p: f_sf(f, d1, d2),
        alternative: Alternative::TwoSided,
        estimate: None,
        effect: Some(Estimate::new(
            "approximate omega squared",
            d1 * (f - 1.0) / (d1 * (f - 1.0) + m.iter().map(|m| m.n as f64).sum::<f64>()),
        )),
        n: g.iter().map(Vec::len).collect(),
        missing,
        checks,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct TwoWay {
    /// Factor A, factor B, interaction, error, total.
    pub table: Vec<AnovaRow>,
    pub levels_a: Vec<String>,
    pub levels_b: Vec<String>,
    /// Cell means and counts, `[a][b]`.
    pub means: Vec<Vec<f64>>,
    pub counts: Vec<Vec<usize>>,
    /// False when the cells differ in size. The sums of squares are type III
    /// either way, but then they do not add up to the total.
    pub balanced: bool,
    pub missing: usize,
    pub checks: Vec<Check>,
}

/// `(L m)' (L D L')^-1 (L m)`: the sum of squares of the hypothesis `L m = 0`
/// about cell means `m` with variances proportional to `D = diag(d)`.
fn hypothesis_ss(l: &[Vec<f64>], m: &[f64], d: &[f64]) -> Result<f64> {
    let r = l.len();
    let v: Vec<f64> = l
        .iter()
        .map(|row| sum(row.iter().zip(m).map(|(a, b)| a * b)))
        .collect();
    let mut s = vec![0.0; r * r];
    for i in 0..r {
        for j in 0..r {
            s[i * r + j] = (0..m.len()).map(|c| l[i][c] * d[c] * l[j][c]).sum();
        }
    }
    let ch = cholesky(&s, r)?;
    let mut y = v;
    for i in 0..r {
        for j in 0..i {
            y[i] -= ch[i * r + j] * y[j];
        }
        y[i] /= ch[i * r + i];
    }
    Ok(sum(y.iter().map(|v| v * v)))
}

/// Lower triangular factor of a symmetric positive definite matrix.
pub(crate) fn cholesky(a: &[f64], n: usize) -> Result<Vec<f64>> {
    let mut l = vec![0.0; n * n];
    for i in 0..n {
        for j in 0..=i {
            let s: f64 = (0..j).map(|k| l[i * n + k] * l[j * n + k]).sum();
            if i == j {
                let v = a[i * n + i] - s;
                if !(v > 1e-12 * a[i * n + i].abs()) {
                    return crate::undefined("The data cannot tell these effects apart.");
                }
                l[i * n + i] = v.sqrt();
            } else {
                l[i * n + j] = (a[i * n + j] - s) / l[j * n + j];
            }
        }
    }
    Ok(l)
}

/// Two-way ANOVA with interaction and type III sums of squares, from a value
/// column and two factor columns. An empty cell is refused: type III effects
/// are not defined there. A row with a missing value or an empty label is left
/// out.
pub fn anova_two_way<L: AsRef<str>>(values: &[f64], a: &[L], b: &[L]) -> Result<TwoWay> {
    if values.len() != a.len() || values.len() != b.len() {
        return crate::undefined("The value and factor columns have different lengths.");
    }
    let mut levels_a: Vec<String> = Vec::new();
    let mut levels_b: Vec<String> = Vec::new();
    let level = |levels: &mut Vec<String>, name: &str| {
        levels.iter().position(|l| l == name).unwrap_or_else(|| {
            levels.push(name.to_string());
            levels.len() - 1
        })
    };
    let mut rows = Vec::new();
    let mut missing = 0;
    for i in 0..values.len() {
        let (v, x, y) = (values[i], a[i].as_ref(), b[i].as_ref());
        if crate::is_missing(v) || x.is_empty() || y.is_empty() {
            missing += 1;
            continue;
        }
        in_range(v)?;
        let ia = level(&mut levels_a, x);
        let ib = level(&mut levels_b, y);
        if levels_a.len() > 100 || levels_b.len() > 100 {
            return crate::undefined("A factor has more than 100 levels.");
        }
        rows.push((ia, ib, v));
    }
    let (na, nb) = (levels_a.len(), levels_b.len());
    need("levels of each factor", 2, na.min(nb))?;
    let mut cells = vec![Vec::new(); na * nb];
    for &(i, j, v) in &rows {
        cells[i * nb + j].push(v);
    }
    if let Some(c) = cells.iter().position(Vec::is_empty) {
        return crate::undefined(format!(
            "No values for {} with {}; a two-way ANOVA with interaction needs every combination.",
            levels_a[c / nb],
            levels_b[c % nb]
        ));
    }
    let n = rows.len();
    need("values", na * nb + 1, n)?;
    let base = rows[0].2;
    let m: Vec<Moments> = cells
        .iter()
        .map(|c| Moments::of(&c.iter().map(|v| v - base).collect::<Vec<_>>()))
        .collect();
    let means: Vec<f64> = m.iter().map(|m| m.mean).collect();
    let d: Vec<f64> = m.iter().map(|m| 1.0 / m.n as f64).collect();
    let error = sum(m.iter().map(|m| m.ss));
    if !(error > 0.0) {
        return Err(Error::NoSpread("The values within each cell"));
    }
    let df_error = (n - na * nb) as f64;
    let cell = |f: &dyn Fn(usize, usize) -> f64| -> Vec<f64> {
        (0..na * nb).map(|c| f(c / nb, c % nb)).collect()
    };
    let eq = |x: usize, y: usize| f64::from(u8::from(x == y));
    let la: Vec<Vec<f64>> = (0..na - 1)
        .map(|r| cell(&|i, _| (eq(i, r) - eq(i, na - 1)) / nb as f64))
        .collect();
    let lb: Vec<Vec<f64>> = (0..nb - 1)
        .map(|r| cell(&|_, j| (eq(j, r) - eq(j, nb - 1)) / na as f64))
        .collect();
    if (na - 1) * (nb - 1) > 500 {
        return crate::undefined("The interaction has more than 500 degrees of freedom.");
    }
    let lab: Vec<Vec<f64>> = (0..na - 1)
        .flat_map(|r| (0..nb - 1).map(move |s| (r, s)))
        .map(|(r, s)| cell(&|i, j| (eq(i, r) - eq(i, na - 1)) * (eq(j, s) - eq(j, nb - 1))))
        .collect();
    let all: Vec<f64> = rows.iter().map(|r| r.2 - base).collect();
    let total = Moments::of(&all).ss;
    let table = vec![
        effect_row(
            "factor A",
            hypothesis_ss(&la, &means, &d)?,
            (na - 1) as f64,
            error,
            df_error,
        ),
        effect_row(
            "factor B",
            hypothesis_ss(&lb, &means, &d)?,
            (nb - 1) as f64,
            error,
            df_error,
        ),
        effect_row(
            "interaction",
            hypothesis_ss(&lab, &means, &d)?,
            ((na - 1) * (nb - 1)) as f64,
            error,
            df_error,
        ),
        plain_row("error", error, df_error),
        plain_row("total", total, (n - 1) as f64),
    ];
    let residuals: Vec<f64> = rows
        .iter()
        .map(|&(i, j, v)| (v - base) - means[i * nb + j])
        .collect();
    let mut checks = vec![normality_check(&residuals, None)];
    checks.extend(
        group_checks(&cells)
            .into_iter()
            .filter(|c| c.group.is_none()),
    );
    Ok(TwoWay {
        table,
        balanced: m.iter().all(|c| c.n == m[0].n),
        means: (0..na)
            .map(|i| (0..nb).map(|j| base + means[i * nb + j]).collect())
            .collect(),
        counts: (0..na)
            .map(|i| (0..nb).map(|j| m[i * nb + j].n).collect())
            .collect(),
        levels_a,
        levels_b,
        missing,
        checks,
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct RmAnova {
    /// F and effect (partial eta squared); df and p are Greenhouse-Geisser
    /// corrected, which is safe whether or not sphericity holds.
    pub test: Test,
    /// Conditions, subjects, error, total.
    pub table: Vec<AnovaRow>,
    pub epsilon_greenhouse_geisser: f64,
    pub epsilon_huynh_feldt: f64,
    pub p_uncorrected: f64,
    pub p_huynh_feldt: f64,
    pub means: Vec<f64>,
}

/// One-way repeated measures ANOVA: one column per condition, one row per
/// subject. Rows with a missing value are left out.
pub fn anova_repeated(columns: &[&[f64]]) -> Result<RmAnova> {
    let k = columns.len();
    need("conditions", 2, k)?;
    let (cols, missing) = complete(columns)?;
    let n = cols[0].len();
    need("complete rows", 2, n)?;
    if k > 500 {
        return crate::undefined("More than 500 conditions.");
    }
    let base = cols[0][0];
    let x: Vec<Vec<f64>> = cols
        .iter()
        .map(|c| c.iter().map(|v| v - base).collect())
        .collect();
    let (nf, kf) = (n as f64, k as f64);
    let means: Vec<f64> = x.iter().map(|c| Moments::of(c).mean).collect();
    let grand = sum(means.iter().copied()) / kf;
    let subject: Vec<f64> = (0..n).map(|i| sum(x.iter().map(|c| c[i])) / kf).collect();
    let ss_cond = nf * sum(means.iter().map(|m| (m - grand).powi(2)));
    let ss_subj = kf * sum(subject.iter().map(|m| (m - grand).powi(2)));
    let ss_error = sum((0..k).flat_map(|j| {
        let (x, subject, m) = (&x[j], &subject, means[j]);
        (0..n).map(move |i| (x[i] - subject[i] - m + grand).powi(2))
    }));
    // Perfectly additive data leave rounding noise, not an error term.
    let noise = rounding_unit(cols.iter().map(|c| largest(c)).fold(0.0, f64::max));
    if !(ss_error > noise * noise * (n * k) as f64) {
        return Err(Error::NoSpread("The differences between conditions"));
    }
    let (d1, d2) = (kf - 1.0, (kf - 1.0) * (nf - 1.0));
    // Covariance of the conditions, then double centred.
    let mut c = vec![0.0; k * k];
    for a in 0..k {
        for b in 0..=a {
            let v = sum((0..n).map(|i| (x[a][i] - means[a]) * (x[b][i] - means[b]))) / (nf - 1.0);
            c[a * k + b] = v;
            c[b * k + a] = v;
        }
    }
    let row: Vec<f64> = (0..k)
        .map(|a| sum(c[a * k..(a + 1) * k].iter().copied()) / kf)
        .collect();
    let all = sum(row.iter().copied()) / kf;
    let (mut trace, mut frob) = (0.0, 0.0);
    for a in 0..k {
        for b in 0..k {
            let v = c[a * k + b] - row[a] - row[b] + all;
            frob += v * v;
            if a == b {
                trace += v;
            }
        }
    }
    let gg = (trace * trace / (d1 * frob)).clamp(1.0 / d1, 1.0);
    let hf_den = d1 * (nf - 1.0 - d1 * gg);
    let hf = if hf_den > 0.0 {
        ((nf * d1 * gg - 2.0) / hf_den).clamp(gg, 1.0)
    } else {
        1.0
    };
    let f = ss_cond / d1 / (ss_error / d2);
    let total = ss_cond + ss_subj + ss_error;
    let test = Test {
        name: "Repeated measures ANOVA",
        method: Method::Approximation,
        statistic_name: "F",
        statistic: f,
        df: Df::Two(d1 * gg, d2 * gg),
        p: f_sf(f, d1 * gg, d2 * gg),
        alternative: Alternative::TwoSided,
        estimate: None,
        effect: Some(Estimate::new(
            "partial eta squared",
            ss_cond / (ss_cond + ss_error),
        )),
        n: vec![n; k],
        missing,
        checks: vec![
            Check {
                kind: CheckKind::Sphericity,
                group: None,
                statistic: Some(gg),
                p: None,
                holds: None,
            },
            normality_check(
                &(0..k)
                    .flat_map(|j| {
                        let (x, subject, m) = (&x[j], &subject, means[j]);
                        (0..n).map(move |i| x[i] - subject[i] - m + grand)
                    })
                    .collect::<Vec<_>>(),
                None,
            ),
        ],
    };
    Ok(RmAnova {
        table: vec![
            effect_row("conditions", ss_cond, d1, ss_error, d2),
            plain_row("subjects", ss_subj, nf - 1.0),
            plain_row("error", ss_error, d2),
            plain_row("total", total, nf * kf - 1.0),
        ],
        test,
        epsilon_greenhouse_geisser: gg,
        epsilon_huynh_feldt: hf,
        p_uncorrected: f_sf(f, d1, d2),
        p_huynh_feldt: f_sf(f, d1 * hf, d2 * hf),
        means: means.iter().map(|m| m + base).collect(),
    })
}
