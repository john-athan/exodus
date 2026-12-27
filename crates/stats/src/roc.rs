//! Receiver operating characteristic: curve, area and DeLong's interval.

use crate::dist::norm_quantile;
use crate::rank::{Compute, mann_whitney};
use crate::util::{Moments, check_level, need, ranks, sum};
use crate::{Alternative, Error, Interval, Result};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RocPoint {
    /// A case is called positive when its score is at least this (at most, when
    /// lower scores mean positive). The first point has an unreachable one.
    pub threshold: f64,
    pub false_positive_rate: f64,
    pub true_positive_rate: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Roc {
    pub points: Vec<RocPoint>,
    pub auc: f64,
    /// DeLong's standard error; `None` when each class has too few cases or
    /// the classes separate perfectly (the estimate of the variance is then
    /// zero and an interval of no width would mislead).
    pub se: Option<f64>,
    /// `auc` plus and minus z standard errors, cut to [0, 1].
    pub ci: Option<Interval>,
    /// Mann-Whitney test of AUC = 0.5, two-sided.
    pub p: f64,
    /// The point with the largest sensitivity + specificity - 1.
    pub youden: RocPoint,
    pub positives: usize,
    pub negatives: usize,
    pub missing: usize,
}

/// ROC of `scores` against the truth in `positive`. `higher_is_positive` gives
/// the direction of the score.
pub fn roc(scores: &[f64], positive: &[bool], higher_is_positive: bool, level: f64) -> Result<Roc> {
    check_level(level)?;
    if scores.len() != positive.len() {
        return crate::undefined("The score and class columns have different lengths.");
    }
    let sign = if higher_is_positive { 1.0 } else { -1.0 };
    let (mut pos, mut neg) = (Vec::new(), Vec::new());
    let mut missing = 0;
    for (&s, &p) in scores.iter().zip(positive) {
        if crate::is_missing(s) {
            missing += 1;
        } else if s.is_infinite() {
            return Err(Error::Infinite);
        } else if p {
            pos.push(sign * s);
        } else {
            neg.push(sign * s);
        }
    }
    let (m, n) = (pos.len(), neg.len());
    need("positive cases", 1, m)?;
    need("negative cases", 1, n)?;
    let test = mann_whitney(&pos, &neg, Alternative::TwoSided, Compute::Auto, level)?;
    let (mf, nf) = (m as f64, n as f64);
    let auc = test.statistic / (mf * nf);
    // DeLong: the share of the other class each case beats, from midranks.
    let mut all = pos.clone();
    all.extend_from_slice(&neg);
    let (r, _) = ranks(&all);
    let (own_pos, own_neg) = (ranks(&pos).0, ranks(&neg).0);
    let v10: Vec<f64> = (0..m).map(|i| (r[i] - own_pos[i]) / nf).collect();
    let v01: Vec<f64> = (0..n).map(|j| 1.0 - (r[m + j] - own_neg[j]) / mf).collect();
    let se = (m >= 2 && n >= 2)
        .then(|| (Moments::of(&v10).var() / mf + Moments::of(&v01).var() / nf).sqrt())
        .filter(|&se| se > 0.0);
    let ci = se.map(|se| {
        let h = norm_quantile(0.5 + 0.5 * level) * se;
        Interval {
            lo: (auc - h).max(0.0),
            hi: (auc + h).min(1.0),
            level,
        }
    });
    let mut cases: Vec<(f64, bool)> = pos
        .iter()
        .map(|&v| (v, true))
        .chain(neg.iter().map(|&v| (v, false)))
        .collect();
    cases.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut points = vec![RocPoint {
        threshold: sign * f64::INFINITY,
        false_positive_rate: 0.0,
        true_positive_rate: 0.0,
    }];
    let (mut tp, mut fp) = (0usize, 0usize);
    for (i, &(v, is_pos)) in cases.iter().enumerate() {
        if is_pos {
            tp += 1;
        } else {
            fp += 1;
        }
        if cases.get(i + 1).is_none_or(|next| next.0 != v) {
            points.push(RocPoint {
                threshold: sign * v,
                false_positive_rate: fp as f64 / nf,
                true_positive_rate: tp as f64 / mf,
            });
        }
    }
    let gain = |p: &RocPoint| p.true_positive_rate - p.false_positive_rate;
    let mut youden = points[0];
    for p in &points {
        if gain(p) > gain(&youden) {
            youden = *p;
        }
    }
    debug_assert!(
        (auc - sum(points.windows(2).map(|w| {
            (w[1].false_positive_rate - w[0].false_positive_rate)
                * 0.5
                * (w[1].true_positive_rate + w[0].true_positive_rate)
        })))
        .abs()
            < 1e-9
    );
    Ok(Roc {
        points,
        auc,
        se,
        ci,
        p: test.p,
        youden,
        positives: m,
        negatives: n,
        missing,
    })
}
