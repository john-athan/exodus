//! Distributions the tests need beyond the t and incomplete beta functions of
//! `exodus_fit::special`: normal, chi-square, F, binomial, the studentized
//! range, Dunnett's many-to-one t and the noncentral t.

use crate::util::quad_nodes;
use exodus_fit::special::{inc_beta_reg, ln_gamma};
pub use exodus_fit::special::{t_quantile, t_two_sided_p};
use std::f64::consts::{PI, SQRT_2};

/// Regularized incomplete gamma functions `(P, Q)`, `P + Q = 1`, each
/// computed directly where it is the small one.
pub fn gamma_pq(a: f64, x: f64) -> (f64, f64) {
    if !(a > 0.0 && x >= 0.0) {
        return (f64::NAN, f64::NAN);
    }
    if x == 0.0 {
        return (0.0, 1.0);
    }
    if x.is_infinite() {
        return (1.0, 0.0);
    }
    let front = (a * x.ln() - x - ln_gamma(a)).exp();
    if x < a + 1.0 {
        let (mut term, mut s, mut n) = (1.0 / a, 1.0 / a, a);
        for _ in 0..1_000_000 {
            n += 1.0;
            term *= x / n;
            s += term;
            if term < s * 1e-17 {
                break;
            }
        }
        let p = front * s;
        (p, 1.0 - p)
    } else {
        // Continued fraction by the modified Lentz method.
        const TINY: f64 = 1e-300;
        let mut b = x + 1.0 - a;
        let mut c = 1.0 / TINY;
        let mut d = 1.0 / b;
        let mut h = d;
        for i in 1..1_000_000 {
            let an = -(i as f64) * (i as f64 - a);
            b += 2.0;
            d = an * d + b;
            if d.abs() < TINY {
                d = TINY;
            }
            c = b + an / c;
            if c.abs() < TINY {
                c = TINY;
            }
            d = 1.0 / d;
            let del = d * c;
            h *= del;
            if (del - 1.0).abs() < 1e-16 {
                break;
            }
        }
        let q = front * h;
        (1.0 - q, q)
    }
}

/// Standard normal `P(Z > z)`, with full relative accuracy in the tail.
pub fn norm_sf(z: f64) -> f64 {
    let (p, q) = gamma_pq(0.5, 0.5 * z * z);
    if z >= 0.0 { 0.5 * q } else { 0.5 + 0.5 * p }
}

/// Standard normal `P(Z <= z)`.
pub fn norm_cdf(z: f64) -> f64 {
    norm_sf(-z)
}

/// Two-sided normal tail `P(|Z| > |z|)`.
pub fn norm_two_sided_p(z: f64) -> f64 {
    gamma_pq(0.5, 0.5 * z * z).1
}

pub fn norm_pdf(z: f64) -> f64 {
    (-0.5 * z * z).exp() / (2.0 * PI).sqrt()
}

/// Inverse of [`norm_cdf`] for `0 < p < 1` (Acklam's start, then Halley).
pub fn norm_quantile(p: f64) -> f64 {
    if !(p > 0.0 && p < 1.0) {
        return f64::NAN;
    }
    const A: [f64; 6] = [
        -3.969_683_028_665_376e1,
        2.209_460_984_245_205e2,
        -2.759_285_104_469_687e2,
        1.383_577_518_672_69e2,
        -3.066_479_806_614_716e1,
        2.506_628_277_459_239,
    ];
    const B: [f64; 5] = [
        -5.447_609_879_822_406e1,
        1.615_858_368_580_409e2,
        -1.556_989_798_598_866e2,
        6.680_131_188_771_972e1,
        -1.328_068_155_288_572e1,
    ];
    const C: [f64; 6] = [
        -7.784_894_002_430_293e-3,
        -3.223_964_580_411_365e-1,
        -2.400_758_277_161_838,
        -2.549_732_539_343_734,
        4.374_664_141_464_968,
        2.938_163_982_698_783,
    ];
    const D: [f64; 4] = [
        7.784_695_709_041_462e-3,
        3.224_671_290_700_398e-1,
        2.445_134_137_142_996,
        3.754_408_661_907_416,
    ];
    let poly = |c: &[f64], x: f64| c.iter().fold(0.0, |s, &k| s * x + k);
    if p > 0.5 {
        return -norm_quantile(1.0 - p);
    }
    let x = if p < 0.02425 {
        let q = (-2.0 * p.ln()).sqrt();
        poly(&C, q) / (poly(&D, q) * q + 1.0)
    } else {
        let q = p - 0.5;
        let r = q * q;
        poly(&A, r) * q / (poly(&B, r) * r + 1.0)
    };
    let e = norm_cdf(x) - p;
    let u = e * (2.0 * PI).sqrt() * (0.5 * x * x).exp();
    x - u / (1.0 + 0.5 * x * u)
}

/// Chi-square `P(X > x)`.
pub fn chi2_sf(x: f64, df: f64) -> f64 {
    gamma_pq(0.5 * df, 0.5 * x.max(0.0)).1
}

/// Chi-square quantile (inverse CDF).
pub fn chi2_quantile(p: f64, df: f64) -> f64 {
    bisect_positive(df, |x| gamma_pq(0.5 * df, 0.5 * x).0 < p)
}

/// F distribution `P(F > f)`.
pub fn f_sf(f: f64, df1: f64, df2: f64) -> f64 {
    if f <= 0.0 {
        return 1.0;
    }
    if f.is_infinite() {
        return 0.0;
    }
    inc_beta_reg(0.5 * df2, 0.5 * df1, df2 / (df2 + df1 * f))
}

/// F distribution `P(F <= f)`.
pub fn f_cdf(f: f64, df1: f64, df2: f64) -> f64 {
    if f <= 0.0 {
        return 0.0;
    }
    inc_beta_reg(0.5 * df1, 0.5 * df2, df1 * f / (df2 + df1 * f))
}

/// F quantile (inverse CDF).
pub fn f_quantile(p: f64, df1: f64, df2: f64) -> f64 {
    bisect_positive(1.0, |x| f_cdf(x, df1, df2) < p)
}

/// The point where `below` turns false, for a positive quantity.
fn bisect_positive(start: f64, below: impl Fn(f64) -> bool) -> f64 {
    let (mut lo, mut hi) = (0.0f64, start.max(1.0));
    while below(hi) && hi < 1e300 {
        lo = hi;
        hi *= 2.0;
    }
    for _ in 0..200 {
        let mid = 0.5 * (lo + hi);
        if mid <= lo || mid >= hi || hi - lo <= 1e-14 * hi {
            break;
        }
        if below(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

/// Binomial `P(X <= k)` for `n` trials of probability `p`.
pub fn binom_cdf(k: u64, n: u64, p: f64) -> f64 {
    if k >= n {
        return 1.0;
    }
    inc_beta_reg((n - k) as f64, k as f64 + 1.0, 1.0 - p)
}

/// Nodes of `s = sqrt(chi2_df / df)` with their probability weights.
fn scale_nodes(df: f64) -> Vec<(f64, f64)> {
    if df > 1e6 {
        return vec![(1.0, 1.0)];
    }
    // The density of s is concentrated around 1 with width 1/sqrt(2 df).
    let width = 1.0 / (2.0 * df).sqrt();
    let lo = (1.0 - 12.0 * width).max(0.0);
    let hi = if df < 30.0 {
        ((df + 2.0 * (df * 40.0).sqrt() + 80.0) / df).sqrt()
    } else {
        1.0 + 12.0 * width
    };
    let ln_c = std::f64::consts::LN_2 + 0.5 * df * (0.5 * df).ln() - ln_gamma(0.5 * df);
    let panels = if df < 8.0 { 12 } else { 5 };
    quad_nodes(lo, hi, panels)
        .into_iter()
        .map(|(s, w)| {
            let ln_d = ln_c + (df - 1.0) * s.ln() - 0.5 * df * s * s;
            (s, w * ln_d.exp())
        })
        .filter(|&(_, w)| w > 1e-18)
        .collect()
}

/// Normal CDF, fast enough for the inner loop of a double integral (West's
/// form of Hart's approximation, about 1e-15), with the exact one in the tails.
fn phi(x: f64) -> f64 {
    let a = x.abs();
    if a >= 7.0 {
        return norm_cdf(x);
    }
    let e = (-0.5 * a * a).exp();
    let num = [
        3.526_249_659_989_11e-2,
        0.700_383_064_443_688,
        6.373_962_203_531_65,
        33.912_866_078_383,
        112.079_291_497_871,
        221.213_596_169_931,
        220.206_867_912_376,
    ]
    .iter()
    .fold(0.0, |s, &k| s * a + k);
    let den = [
        8.838_834_764_831_84e-2,
        1.755_667_163_182_64,
        16.064_177_579_207,
        86.780_732_202_946_1,
        296.564_248_779_674,
        637.333_633_378_831,
        793.826_512_519_948,
        440.413_735_824_752,
    ]
    .iter()
    .fold(0.0, |s, &k| s * a + k);
    let tail = e * num / den;
    if x > 0.0 { 1.0 - tail } else { tail }
}

/// `P(W > w)` for the range W of `k` standard normals.
pub(crate) fn range_sf(w: f64, k: usize) -> f64 {
    if w <= 0.0 {
        return 1.0;
    }
    let hi = (0.5 * w + 9.0).clamp(9.0, 40.0);
    let n = (k - 1) as f64;
    let total: f64 = quad_nodes(-9.0, hi, ((hi + 9.0) / 1.6).ceil().min(60.0) as usize)
        .into_iter()
        .map(|(z, wt)| {
            let a = phi(z);
            if a <= 0.0 {
                return 0.0;
            }
            let b = phi(z - w);
            // a^n - (a - b)^n without cancellation.
            wt * norm_pdf(z) * a.powf(n) * -(n * (-b / a).ln_1p()).exp_m1()
        })
        .sum();
    (k as f64 * total).clamp(0.0, 1.0)
}

/// Studentized range `P(Q > q)` for `k` means and `df` error degrees of freedom.
pub fn studentized_range_sf(q: f64, k: usize, df: f64) -> f64 {
    if q <= 0.0 {
        return 1.0;
    }
    scale_nodes(df)
        .iter()
        .map(|&(s, w)| w * range_sf(q * s, k))
        .sum::<f64>()
        .clamp(0.0, 1.0)
}

/// The `q` with `P(Q > q) = alpha`.
pub fn studentized_range_critical(alpha: f64, k: usize, df: f64) -> f64 {
    crate::util::solve(1.0, 6.0, |q| {
        studentized_range_sf(q.max(0.0), k, df) - alpha
    })
    .unwrap_or(f64::NAN)
}

/// Two-sided `P(max |T_i| > d)` of Dunnett's comparisons with one control,
/// where `lambda[i] = sqrt(n_i / (n_i + n_control))`.
pub fn dunnett_sf(d: f64, lambda: &[f64], df: f64) -> f64 {
    let d = d.abs();
    if d == 0.0 {
        return 1.0;
    }
    let z_nodes = quad_nodes(-8.5, 8.5, 12);
    scale_nodes(df)
        .iter()
        .map(|&(s, w)| {
            let inner: f64 = z_nodes
                .iter()
                .map(|&(z, wz)| {
                    let mut ln_in = 0.0;
                    for &l in lambda {
                        let r = (1.0 - l * l).sqrt();
                        let out = phi(-(l * z + d * s) / r) + phi((l * z - d * s) / r);
                        ln_in += (-out.min(1.0)).ln_1p();
                    }
                    wz * norm_pdf(z) * -ln_in.exp_m1()
                })
                .sum();
            w * inner
        })
        .sum::<f64>()
        .clamp(0.0, 1.0)
}

/// The `d` with `dunnett_sf(d) = alpha`.
pub fn dunnett_critical(alpha: f64, lambda: &[f64], df: f64) -> f64 {
    crate::util::solve(1.0, 4.0, |d| dunnett_sf(d.max(0.0), lambda, df) - alpha).unwrap_or(f64::NAN)
}

/// Noncentral t CDF `P(T <= t)` with noncentrality `ncp`.
pub fn noncentral_t_cdf(t: f64, df: f64, ncp: f64) -> f64 {
    scale_nodes(df)
        .iter()
        .map(|&(s, w)| w * norm_cdf(t * s - ncp))
        .sum::<f64>()
        .clamp(0.0, 1.0)
}

/// Kolmogorov's limit distribution `P(sqrt(n) D > x)`.
pub(crate) fn kolmogorov_sf(x: f64) -> f64 {
    if x <= 0.0 {
        return 1.0;
    }
    if x < 1.0 {
        // The theta-function form converges fast for small x.
        let s: f64 = (0..20)
            .map(|k| (-(((2 * k + 1) as f64 * PI).powi(2)) / (8.0 * x * x)).exp())
            .sum();
        return 1.0 - (2.0 * PI).sqrt() / x * s;
    }
    let s: f64 = (1..100)
        .map(|k| {
            let k = k as f64;
            let sign = if k as u64 % 2 == 1 { 1.0 } else { -1.0 };
            sign * (-2.0 * k * k * x * x).exp()
        })
        .sum();
    (SQRT_2 * SQRT_2 * s).clamp(0.0, 1.0)
}
