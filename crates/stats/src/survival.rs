//! Survival analysis: the Kaplan-Meier estimate and the log-rank test.

use crate::anova::cholesky;
use crate::dist::{chi2_sf, norm_quantile};
use crate::util::{check_level, need, sum};
use crate::{Alternative, Df, Error, Estimate, Interval, Method, Result, Test};

/// The curve just after one observed time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurvivalStep {
    pub time: f64,
    /// Subjects still under observation just before this time.
    pub at_risk: usize,
    pub events: usize,
    pub censored: usize,
    pub survival: f64,
    /// Greenwood's standard error; `None` once the curve reaches zero.
    pub se: Option<f64>,
    /// Log-log interval, which stays within [0, 1].
    pub ci: Option<Interval>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct KaplanMeier {
    pub steps: Vec<SurvivalStep>,
    /// First time the curve is at or below one half; `None` if it never is.
    pub median: Option<f64>,
    /// The times where the interval of the curve crosses one half.
    pub median_lo: Option<f64>,
    pub median_hi: Option<f64>,
    pub n: usize,
    pub events: usize,
    pub missing: usize,
}

/// `(time, event)` sorted by time; `event` false means censored.
fn subjects(time: &[f64], event: &[bool]) -> Result<(Vec<(f64, bool)>, usize)> {
    if time.len() != event.len() {
        return crate::undefined("The time and event columns have different lengths.");
    }
    let mut out = Vec::new();
    for (&t, &e) in time.iter().zip(event) {
        if crate::is_missing(t) {
            continue;
        }
        if t.is_infinite() {
            return Err(Error::Infinite);
        }
        if t < 0.0 {
            return crate::undefined("A survival time is negative.");
        }
        out.push((t, e));
    }
    let missing = time.len() - out.len();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok((out, missing))
}

/// Kaplan-Meier estimate of the survival curve.
pub fn kaplan_meier(time: &[f64], event: &[bool], level: f64) -> Result<KaplanMeier> {
    check_level(level)?;
    let (s, missing) = subjects(time, event)?;
    let n = s.len();
    need("subjects", 1, n)?;
    let z = norm_quantile(0.5 + 0.5 * level);
    let mut steps = Vec::new();
    let (mut surv, mut greenwood) = (1.0f64, 0.0f64);
    let mut i = 0;
    while i < n {
        let t = s[i].0;
        let at_risk = n - i;
        let (mut d, mut c) = (0, 0);
        while i < n && s[i].0 == t {
            if s[i].1 {
                d += 1;
            } else {
                c += 1;
            }
            i += 1;
        }
        if d > 0 {
            surv *= 1.0 - d as f64 / at_risk as f64;
            if at_risk > d {
                greenwood += d as f64 / (at_risk as f64 * (at_risk - d) as f64);
            }
        }
        let inside = surv > 0.0 && surv < 1.0;
        let ci = inside.then(|| {
            let v = greenwood.sqrt() / -surv.ln();
            Interval {
                lo: surv.powf((z * v).exp()),
                hi: surv.powf((-z * v).exp()),
                level,
            }
        });
        steps.push(SurvivalStep {
            time: t,
            at_risk,
            events: d,
            censored: c,
            survival: surv,
            se: (surv > 0.0).then(|| surv * greenwood.sqrt()),
            ci,
        });
    }
    // Products of fractions that equal one half may miss it by a rounding.
    let first = |f: &dyn Fn(&SurvivalStep) -> f64| {
        steps.iter().find(|s| f(s) <= 0.5 + 1e-12).map(|s| s.time)
    };
    Ok(KaplanMeier {
        median: first(&|s| s.survival),
        median_lo: first(&|s| s.ci.map_or(s.survival, |c| c.lo)),
        median_hi: first(&|s| s.ci.map_or(s.survival, |c| c.hi)),
        events: s.iter().filter(|s| s.1).count(),
        n,
        steps,
        missing,
    })
}

/// Log-rank test that the groups, each `(times, events)`, share one survival
/// curve. For two groups the effect is Peto's hazard ratio of the first to the
/// second, `exp((O - E) / V)`.
pub fn log_rank(groups: &[(&[f64], &[bool])], level: f64) -> Result<Test> {
    check_level(level)?;
    let k = groups.len();
    need("groups", 2, k)?;
    if k > 100 {
        return crate::undefined("More than 100 groups.");
    }
    let mut all: Vec<(f64, bool, usize)> = Vec::new();
    let mut at_risk = vec![0usize; k];
    let mut missing = 0;
    for (g, &(time, event)) in groups.iter().enumerate() {
        let (s, m) = subjects(time, event)?;
        need("subjects in each group", 1, s.len())?;
        missing += m;
        at_risk[g] = s.len();
        all.extend(s.into_iter().map(|(t, e)| (t, e, g)));
    }
    let sizes = at_risk.clone();
    need("events", 1, all.iter().filter(|s| s.1).count())?;
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut oe = vec![0.0; k];
    let mut v = vec![0.0; k * k];
    let mut i = 0;
    while i < all.len() {
        let t = all[i].0;
        let n: usize = at_risk.iter().sum();
        let mut d = vec![0usize; k];
        let mut out = vec![0usize; k];
        while i < all.len() && all[i].0 == t {
            out[all[i].2] += 1;
            d[all[i].2] += usize::from(all[i].1);
            i += 1;
        }
        let total_d: usize = d.iter().sum();
        if total_d > 0 {
            let (nf, df) = (n as f64, total_d as f64);
            for a in 0..k {
                let pa = at_risk[a] as f64 / nf;
                oe[a] += d[a] as f64 - df * pa;
                if n > 1 {
                    for b in 0..k {
                        let pb = at_risk[b] as f64 / nf;
                        let delta = if a == b { 1.0 } else { 0.0 };
                        v[a * k + b] += df * (nf - df) / (nf - 1.0) * pa * (delta - pb);
                    }
                }
            }
        }
        for g in 0..k {
            at_risk[g] -= out[g];
        }
    }
    // The last group follows from the others.
    let r = k - 1;
    let reduced: Vec<f64> = (0..r * r).map(|i| v[(i / r) * k + i % r]).collect();
    let l = cholesky(&reduced, r).map_err(|_| {
        Error::Undefined(
            "The groups are never at risk together, so they cannot be compared.".into(),
        )
    })?;
    let mut y = oe[..r].to_vec();
    for i in 0..r {
        for j in 0..i {
            y[i] -= l[i * r + j] * y[j];
        }
        y[i] /= l[i * r + i];
    }
    let x2 = sum(y.iter().map(|v| v * v));
    let effect = (k == 2).then(|| {
        let ln = oe[0] / v[0];
        let h = norm_quantile(0.5 + 0.5 * level) / v[0].sqrt();
        Estimate::with_ci(
            "hazard ratio (Peto)",
            ln.exp(),
            Interval {
                lo: (ln - h).exp(),
                hi: (ln + h).exp(),
                level,
            },
        )
    });
    Ok(Test {
        name: "Log-rank",
        method: Method::Approximation,
        statistic_name: "chi-square",
        statistic: x2,
        df: Df::One(r as f64),
        p: chi2_sf(x2, r as f64),
        alternative: Alternative::TwoSided,
        estimate: effect.clone(),
        effect,
        n: sizes,
        missing,
        checks: Vec::new(),
    })
}
