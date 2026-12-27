//! Quality control: control charts with their rule checks and process
//! capability.

use crate::dist::{chi2_quantile, norm_quantile, range_sf};
use crate::util::{Moments, check_level, clean, need, quad_nodes, sum};
use crate::{Error, Interval, Result, is_missing};
use exodus_fit::special::ln_gamma;

/// The mean range of `n` standard normals (d2) and its SD (d3).
pub fn range_constants(n: usize) -> (f64, f64) {
    // E[W] and E[W^2] from the tail probability of the range.
    let (mut m1, mut m2) = (0.0, 0.0);
    for (w, wt) in quad_nodes(0.0, 16.0, 16) {
        let sf = range_sf(w, n);
        m1 += wt * sf;
        m2 += wt * 2.0 * w * sf;
    }
    (m1, (m2 - m1 * m1).max(0.0).sqrt())
}

/// The mean of the SD of `n` standard normals.
pub fn c4(n: usize) -> f64 {
    let n = n as f64;
    (2.0 / (n - 1.0)).sqrt() * (ln_gamma(0.5 * n) - ln_gamma(0.5 * (n - 1.0))).exp()
}

/// The eight rules of Nelson (1984). Rule 1 is the only one of a plain
/// Shewhart chart; 1, 2 (with 8 in a row), 5 and 6 are Western Electric's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// A point beyond 3 sigma.
    BeyondLimits,
    /// Nine in a row on one side of the centre.
    NineOneSide,
    /// Six in a row rising or falling.
    SixTrend,
    /// Fourteen in a row alternating up and down.
    FourteenAlternating,
    /// Two of three beyond 2 sigma on one side.
    TwoOfThreeBeyond2,
    /// Four of five beyond 1 sigma on one side.
    FourOfFiveBeyond1,
    /// Fifteen in a row within 1 sigma.
    FifteenWithin1,
    /// Eight in a row beyond 1 sigma, either side.
    EightBeyond1,
}

impl Rule {
    pub const ALL: [Rule; 8] = [
        Rule::BeyondLimits,
        Rule::NineOneSide,
        Rule::SixTrend,
        Rule::FourteenAlternating,
        Rule::TwoOfThreeBeyond2,
        Rule::FourOfFiveBeyond1,
        Rule::FifteenWithin1,
        Rule::EightBeyond1,
    ];
}

/// A rule broken at a point (the last point of the pattern).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Violation {
    pub point: usize,
    pub rule: Rule,
}

/// Check the standard rules on points with a centre line and the SD of a
/// point. A missing point (`None`) ends every run.
pub fn check_rules(
    points: &[Option<f64>],
    center: f64,
    sigma: f64,
    rules: &[Rule],
) -> Vec<Violation> {
    let z: Vec<f64> = points
        .iter()
        .map(|p| p.map_or(f64::NAN, |v| (v - center) / sigma))
        .collect();
    let mut out = Vec::new();
    // Where the points after the last gap start.
    let mut since = 0;
    for i in 0..z.len() {
        if z[i].is_nan() {
            since = i + 1;
            continue;
        }
        // The last `n` points, if there are that many and none is missing.
        let last = |n: usize| {
            (i + 1 >= n)
                .then(|| &z[i + 1 - n..=i])
                .filter(|w| w.iter().all(|v| !v.is_nan()))
        };
        // "k of n" holds as soon as k points are there: two of the first two points beyond
        // 2 sigma are two of three whatever the third is. The window starts after a gap.
        let of = |n: usize, need: usize, limit: f64| {
            let from = since.max((i + 1).saturating_sub(n));
            let w = &z[from..=i];
            [1.0, -1.0]
                .iter()
                .any(|s| z[i] * s > limit && w.iter().filter(|&&v| v * s > limit).count() >= need)
        };
        for &rule in rules {
            let broken = match rule {
                Rule::BeyondLimits => z[i].abs() > 3.0,
                Rule::NineOneSide => last(9)
                    .is_some_and(|w| w.iter().all(|&v| v > 0.0) || w.iter().all(|&v| v < 0.0)),
                Rule::SixTrend => last(6).is_some_and(|w| {
                    w.windows(2).all(|p| p[1] > p[0]) || w.windows(2).all(|p| p[1] < p[0])
                }),
                Rule::FourteenAlternating => last(14)
                    .is_some_and(|w| w.windows(3).all(|p| (p[1] - p[0]) * (p[2] - p[1]) < 0.0)),
                Rule::TwoOfThreeBeyond2 => of(3, 2, 2.0),
                Rule::FourOfFiveBeyond1 => of(5, 4, 1.0),
                Rule::FifteenWithin1 => last(15).is_some_and(|w| w.iter().all(|v| v.abs() < 1.0)),
                Rule::EightBeyond1 => last(8).is_some_and(|w| w.iter().all(|v| v.abs() > 1.0)),
            };
            if broken {
                out.push(Violation { point: i, rule });
            }
        }
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct Chart {
    pub name: &'static str,
    /// `None` where there is nothing to plot.
    pub points: Vec<Option<f64>>,
    pub center: f64,
    pub lcl: f64,
    pub ucl: f64,
    pub violations: Vec<Violation>,
}

/// A location chart and its dispersion chart, with the within sigma they use.
#[derive(Clone, Debug, PartialEq)]
pub struct ControlCharts {
    pub location: Chart,
    pub dispersion: Chart,
    pub sigma_within: f64,
    pub missing: usize,
}

fn chart(
    name: &'static str,
    points: Vec<Option<f64>>,
    center: f64,
    lcl: f64,
    ucl: f64,
    rules: &[Rule],
) -> Chart {
    // The rules about zones assume a symmetric chart; a dispersion chart is
    // only checked against its limits.
    let violations = if rules.is_empty() {
        points
            .iter()
            .enumerate()
            .filter(|(_, p)| p.is_some_and(|v| v > ucl || v < lcl))
            .map(|(point, _)| Violation {
                point,
                rule: Rule::BeyondLimits,
            })
            .collect()
    } else {
        check_rules(&points, center, (ucl - center) / 3.0, rules)
    };
    Chart {
        name,
        points,
        center,
        lcl,
        ucl,
        violations,
    }
}

/// Individuals and moving range chart. Sigma is the mean moving range over
/// 1.128. A missing value leaves a gap; no range is taken across it.
pub fn i_mr_chart(data: &[f64], rules: &[Rule]) -> Result<ControlCharts> {
    let s = clean(data)?;
    need("values", 2, s.x.len())?;
    let points: Vec<Option<f64>> = data
        .iter()
        .map(|&v| (!is_missing(v)).then_some(v))
        .collect();
    let ranges: Vec<Option<f64>> = (0..points.len())
        .map(|i| {
            let prev = points[i.checked_sub(1)?]?;
            Some((points[i]? - prev).abs())
        })
        .collect();
    let present: Vec<f64> = ranges.iter().flatten().copied().collect();
    need("neighbouring values", 1, present.len())?;
    let mr = sum(present.iter().copied()) / present.len() as f64;
    let (d2, d3) = range_constants(2);
    let sigma = mr / d2;
    if !(sigma > 0.0) {
        return Err(Error::NoSpread("The neighbouring values"));
    }
    let mean = Moments::of(&s.x).mean;
    Ok(ControlCharts {
        location: chart(
            "Individuals",
            points,
            mean,
            mean - 3.0 * sigma,
            mean + 3.0 * sigma,
            rules,
        ),
        dispersion: chart(
            "Moving range",
            ranges,
            mr,
            0.0,
            mr * (1.0 + 3.0 * d3 / d2),
            &[],
        ),
        sigma_within: sigma,
        missing: s.missing,
    })
}

/// The subgroups of equal size; a subgroup with a missing value is refused,
/// because its limits would differ from the others'.
fn subgroups(groups: &[&[f64]]) -> Result<usize> {
    need("subgroups", 2, groups.len())?;
    let n = groups[0].len();
    need("values in each subgroup", 2, n)?;
    if n > 100 {
        return crate::undefined("Subgroups of more than 100 values are not supported.");
    }
    for (i, g) in groups.iter().enumerate() {
        if g.len() != n || g.iter().any(|&v| is_missing(v)) {
            return crate::undefined(format!(
                "Subgroup {} differs in size from the first; control limits need equal, complete subgroups.",
                i + 1
            ));
        }
        if g.iter().any(|v| v.is_infinite()) {
            return Err(Error::Infinite);
        }
    }
    Ok(n)
}

fn xbar(
    groups: &[&[f64]],
    rules: &[Rule],
    spread: &dyn Fn(&[f64]) -> f64,
    name: &'static str,
    unbias: f64,
    sd_of_spread: f64,
) -> Result<ControlCharts> {
    let n = groups[0].len();
    let means: Vec<f64> = groups.iter().map(|g| Moments::of(g).mean).collect();
    let spreads: Vec<f64> = groups.iter().map(|g| spread(g)).collect();
    let k = groups.len() as f64;
    let center = Moments::of(&means).mean;
    let bar = sum(spreads.iter().copied()) / k;
    let sigma = bar / unbias;
    if !(sigma > 0.0) {
        return Err(Error::NoSpread("The values within every subgroup"));
    }
    let h = 3.0 * sigma / (n as f64).sqrt();
    let w = 3.0 * sd_of_spread / unbias * bar;
    Ok(ControlCharts {
        location: chart(
            "Subgroup means",
            means.into_iter().map(Some).collect(),
            center,
            center - h,
            center + h,
            rules,
        ),
        dispersion: chart(
            name,
            spreads.into_iter().map(Some).collect(),
            bar,
            (bar - w).max(0.0),
            bar + w,
            &[],
        ),
        sigma_within: sigma,
        missing: 0,
    })
}

/// X-bar and R chart of equal subgroups; sigma is `Rbar / d2`.
pub fn xbar_r_chart(groups: &[&[f64]], rules: &[Rule]) -> Result<ControlCharts> {
    let n = subgroups(groups)?;
    let (d2, d3) = range_constants(n);
    let range = |g: &[f64]| {
        g.iter().copied().fold(f64::NEG_INFINITY, f64::max)
            - g.iter().copied().fold(f64::INFINITY, f64::min)
    };
    xbar(groups, rules, &range, "Ranges", d2, d3)
}

/// X-bar and S chart of equal subgroups; sigma is `Sbar / c4`.
pub fn xbar_s_chart(groups: &[&[f64]], rules: &[Rule]) -> Result<ControlCharts> {
    let n = subgroups(groups)?;
    let c = c4(n);
    let sd = |g: &[f64]| Moments::of(g).sd();
    xbar(
        groups,
        rules,
        &sd,
        "Standard deviations",
        c,
        (1.0 - c * c).sqrt(),
    )
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Index {
    pub value: f64,
    pub ci: Interval,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Capability {
    pub mean: f64,
    pub sigma_within: f64,
    pub sigma_overall: f64,
    /// With the within sigma; needs both limits.
    pub cp: Option<Index>,
    pub cpk: Index,
    /// With the overall sigma.
    pub pp: Option<Index>,
    pub ppk: Index,
    pub n: usize,
    pub missing: usize,
}

/// Process capability of subgroups against specification limits. With
/// subgroups of one value the within sigma is the mean moving range over
/// 1.128; else it is the pooled SD (not unbiased by c4). The intervals are
/// chi-square for Cp and Pp and Bissell's for Cpk and Ppk.
pub fn capability(
    groups: &[&[f64]],
    lsl: Option<f64>,
    usl: Option<f64>,
    level: f64,
) -> Result<Capability> {
    check_level(level)?;
    if lsl.is_none() && usl.is_none() {
        return crate::undefined("Give at least one specification limit.");
    }
    if lsl.is_some_and(|v| !v.is_finite())
        || usl.is_some_and(|v| !v.is_finite())
        || lsl.zip(usl).is_some_and(|(l, u)| l >= u)
    {
        return crate::undefined("The lower specification limit must lie below the upper one.");
    }
    let individual = groups.iter().all(|g| g.len() <= 1);
    let mut all = Vec::new();
    let (mut ss_within, mut df_within) = (0.0, 0usize);
    let mut missing = 0;
    for g in groups {
        let s = clean(g)?;
        missing += s.missing;
        if s.x.len() > 1 {
            ss_within += Moments::of(&s.x).ss;
            df_within += s.x.len() - 1;
        }
        all.extend(s.x);
    }
    let n = all.len();
    need("values", 2, n)?;
    let m = Moments::of(&all);
    let sigma_overall = m.sd();
    let sigma_within = if individual {
        let flat: Vec<f64> = groups
            .iter()
            .map(|g| g.first().copied().unwrap_or(crate::MISSING))
            .collect();
        let charts = i_mr_chart(&flat, &[])?;
        df_within = n - 1;
        charts.sigma_within
    } else {
        (ss_within / df_within as f64).sqrt()
    };
    if !(sigma_within > 0.0 && sigma_overall > 0.0) {
        return Err(Error::NoSpread("The values"));
    }
    let tail = 0.5 * (1.0 - level);
    let z = norm_quantile(1.0 - tail);
    let indices = |sigma: f64, df: f64| {
        let spread = lsl.zip(usl).map(|(l, u)| {
            let value = (u - l) / (6.0 * sigma);
            Index {
                value,
                ci: Interval {
                    lo: value * (chi2_quantile(tail, df) / df).sqrt(),
                    hi: value * (chi2_quantile(1.0 - tail, df) / df).sqrt(),
                    level,
                },
            }
        });
        let low = lsl.map(|l| (m.mean - l) / (3.0 * sigma));
        let high = usl.map(|u| (u - m.mean) / (3.0 * sigma));
        let value = low.into_iter().chain(high).fold(f64::INFINITY, f64::min);
        let h = z * (1.0 / (9.0 * n as f64) + value * value / (2.0 * df)).sqrt();
        let k = Index {
            value,
            ci: Interval {
                lo: value - h,
                hi: value + h,
                level,
            },
        };
        (spread, k)
    };
    let (cp, cpk) = indices(sigma_within, df_within as f64);
    let (pp, ppk) = indices(sigma_overall, (n - 1) as f64);
    Ok(Capability {
        mean: m.mean,
        sigma_within,
        sigma_overall,
        cp,
        cpk,
        pp,
        ppk,
        n,
        missing,
    })
}
