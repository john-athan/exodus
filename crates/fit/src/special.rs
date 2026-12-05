//! Special functions behind the p-values and confidence intervals:
//! log-gamma, the regularized incomplete beta function and Student's t.
//!
//! Accuracy: about 1e-14 relative for moderate arguments. The log-gamma
//! prefactor loses roughly one digit per decade of `a + b` above 1e3, so
//! at 1e5 degrees of freedom expect about 1e-10 relative accuracy in a
//! p-value, still far below what a published p-value shows.

use std::f64::consts::PI;

/// Natural log of the gamma function for `x > 0` (Lanczos, g = 671/128).
pub fn ln_gamma(x: f64) -> f64 {
    const COF: [f64; 14] = [
        57.156_235_665_862_92,
        -59.597_960_355_475_49,
        14.136_097_974_741_747,
        -0.491_913_816_097_620_2,
        0.339_946_499_848_118_9e-4,
        0.465_236_289_270_485_8e-4,
        -0.983_744_753_048_795_6e-4,
        0.158_088_703_224_912_5e-3,
        -0.210_264_441_724_104_9e-3,
        0.217_439_618_115_212_6e-3,
        -0.164_318_106_536_763_9e-3,
        0.844_182_239_838_527_4e-4,
        -0.261_908_384_015_814_1e-4,
        0.368_991_826_595_316_2e-5,
    ];
    if x.is_nan() || x <= 0.0 {
        return f64::NAN;
    }
    let mut y = x;
    let tmp = x + 5.242_187_5;
    let tmp = (x + 0.5) * tmp.ln() - tmp;
    let mut ser = 0.999_999_999_999_997_1;
    for c in COF {
        y += 1.0;
        ser += c / y;
    }
    tmp + (2.506_628_274_631_000_5 * ser / x).ln()
}

/// Continued fraction for the incomplete beta function (modified Lentz).
fn beta_cf(a: f64, b: f64, x: f64) -> f64 {
    const TINY: f64 = 1e-300;
    let qab = a + b;
    let qap = a + 1.0;
    let qam = a - 1.0;
    let mut c = 1.0;
    let mut d = 1.0 - qab * x / qap;
    if d.abs() < TINY {
        d = TINY;
    }
    d = 1.0 / d;
    let mut h = d;
    for m in 1..100_000 {
        let m = m as f64;
        let m2 = 2.0 * m;
        let aa = m * (b - m) * x / ((qam + m2) * (a + m2));
        d = 1.0 + aa * d;
        if d.abs() < TINY {
            d = TINY;
        }
        c = 1.0 + aa / c;
        if c.abs() < TINY {
            c = TINY;
        }
        d = 1.0 / d;
        h *= d * c;
        let aa = -(a + m) * (qab + m) * x / ((a + m2) * (qap + m2));
        d = 1.0 + aa * d;
        if d.abs() < TINY {
            d = TINY;
        }
        c = 1.0 + aa / c;
        if c.abs() < TINY {
            c = TINY;
        }
        d = 1.0 / d;
        let del = d * c;
        h *= del;
        if (del - 1.0).abs() < 1e-16 {
            return h;
        }
    }
    h
}

/// Regularized incomplete beta function `I_x(a, b)` for `a, b > 0`,
/// `0 <= x <= 1`. NaN outside the domain.
pub fn inc_beta_reg(a: f64, b: f64, x: f64) -> f64 {
    if !(a > 0.0 && b > 0.0 && (0.0..=1.0).contains(&x)) {
        return f64::NAN;
    }
    if x == 0.0 || x == 1.0 {
        return x;
    }
    let ln_front = ln_gamma(a + b) - ln_gamma(a) - ln_gamma(b) + a * x.ln() + b * (1.0 - x).ln();
    let front = ln_front.exp();
    if x < (a + 1.0) / (a + b + 2.0) {
        front * beta_cf(a, b, x) / a
    } else {
        1.0 - front * beta_cf(b, a, 1.0 - x) / b
    }
}

/// Two-sided tail probability `P(|T| > |t|)` of Student's t with `dof`
/// degrees of freedom.
pub fn t_two_sided_p(t: f64, dof: f64) -> f64 {
    if t.is_nan() || dof.is_nan() || dof <= 0.0 {
        return f64::NAN;
    }
    if t.is_infinite() {
        return 0.0;
    }
    let x = dof / (dof + t * t);
    inc_beta_reg(0.5 * dof, 0.5, x)
}

/// Student's t cumulative distribution function.
pub fn t_cdf(t: f64, dof: f64) -> f64 {
    let p2 = t_two_sided_p(t, dof);
    if p2.is_nan() {
        return f64::NAN;
    }
    if t >= 0.0 { 1.0 - 0.5 * p2 } else { 0.5 * p2 }
}

fn t_pdf(t: f64, dof: f64) -> f64 {
    let ln_c = ln_gamma(0.5 * (dof + 1.0)) - ln_gamma(0.5 * dof) - 0.5 * (dof * PI).ln();
    (ln_c - 0.5 * (dof + 1.0) * (t * t / dof).ln_1p()).exp()
}

/// Quantile (inverse CDF) of Student's t, `0 < p < 1`.
pub fn t_quantile(p: f64, dof: f64) -> f64 {
    if !(p > 0.0 && p < 1.0 && dof > 0.0) {
        return f64::NAN;
    }
    if p == 0.5 {
        return 0.0;
    }
    // Work with the upper tail of |t|: P(|T| > t) = 2 min(p, 1 - p).
    let target = 2.0 * p.min(1.0 - p);
    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    while t_two_sided_p(hi, dof) > target {
        lo = hi;
        hi *= 2.0;
        if hi > 1e300 {
            return f64::NAN;
        }
    }
    let mut t = 0.5 * (lo + hi);
    for _ in 0..200 {
        let f = t_two_sided_p(t, dof) - target;
        if f > 0.0 {
            lo = t;
        } else {
            hi = t;
        }
        let newton = t + f / (2.0 * t_pdf(t, dof));
        let next = if newton > lo && newton < hi {
            newton
        } else {
            0.5 * (lo + hi)
        };
        if (next - t).abs() <= 1e-15 * next.abs() || hi - lo <= 1e-16 * hi {
            t = next;
            break;
        }
        t = next;
    }
    if p < 0.5 { -t } else { t }
}
