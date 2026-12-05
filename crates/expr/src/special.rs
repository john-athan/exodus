//! Special functions: erf, erfc, gamma, log-gamma, digamma, trigamma.
//!
//! Log-gamma for `x > 0` is `ordinate_fit::special::ln_gamma` (Lanczos,
//! about 1e-14 relative); everything else is here. Accuracy is checked in the
//! unit tests against tabulated values to 1e-13 relative or better.

use ordinate_fit::special::ln_gamma;
use std::f64::consts::PI;

const FRAC_2_SQRT_PI: f64 = std::f64::consts::FRAC_2_SQRT_PI;

/// `sin(pi x)` with the argument reduced exactly first, so it is 0 at the
/// integers and accurate for large `|x|`.
fn sin_pi(x: f64) -> f64 {
    let r = x - 2.0 * (0.5 * x).round();
    if r == 0.0 || r.abs() == 1.0 {
        return 0.0;
    }
    (PI * r).sin()
}

fn cos_pi(x: f64) -> f64 {
    let r = x - 2.0 * (0.5 * x).round();
    if r.abs() == 0.5 {
        return 0.0;
    }
    (PI * r).cos()
}

/// `erf(x) = 2/sqrt(pi) exp(-x^2) sum 2^n x^(2n+1) / (1*3*...*(2n+1))`:
/// every term positive, so no cancellation. Used for `|x| < 1.5`.
fn erf_series(x: f64) -> f64 {
    let x2 = x * x;
    let mut term = x;
    let mut sum = x;
    let mut n = 0.0;
    loop {
        n += 1.0;
        term *= 2.0 * x2 / (2.0 * n + 1.0);
        sum += term;
        if term.abs() <= 1e-17 * sum.abs() || n > 200.0 {
            break;
        }
    }
    FRAC_2_SQRT_PI * (-x2).exp() * sum
}

/// `erfc(x)` for `x >= 1.5` by the continued fraction
/// `exp(-x^2)/sqrt(pi) / (x + (1/2)/(x + 1/(x + (3/2)/(x + ...))))`
/// (modified Lentz).
fn erfc_cf(x: f64) -> f64 {
    const TINY: f64 = 1e-300;
    let mut f = x;
    let mut c = f;
    let mut d = 0.0;
    for n in 1..10_000 {
        let a = 0.5 * f64::from(n);
        d = x + a * d;
        if d.abs() < TINY {
            d = TINY;
        }
        d = 1.0 / d;
        c = x + a / c;
        if c.abs() < TINY {
            c = TINY;
        }
        let delta = c * d;
        f *= delta;
        if (delta - 1.0).abs() < 1e-16 {
            break;
        }
    }
    (-x * x).exp() / (PI.sqrt() * f)
}

pub fn erf(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    let a = x.abs();
    let v = if a < 1.5 {
        erf_series(a)
    } else if a < 6.0 {
        1.0 - erfc_cf(a)
    } else {
        1.0
    };
    if x < 0.0 { -v } else { v }
}

pub fn erfc(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x >= 1.5 {
        if x > 27.3 { 0.0 } else { erfc_cf(x) }
    } else if x > -1.5 {
        1.0 - erf(x)
    } else if x > -6.0 {
        2.0 - erfc_cf(-x)
    } else {
        2.0
    }
}

/// Natural log of `|gamma(x)|`. `+inf` at the poles (0, -1, -2, ...).
pub fn lgamma(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x > 0.0 {
        return ln_gamma(x);
    }
    if x == x.floor() || x == f64::NEG_INFINITY {
        return f64::INFINITY;
    }
    // Reflection: |gamma(x)| = pi / (|sin(pi x)| gamma(1 - x)).
    (PI / sin_pi(x).abs()).ln() - ln_gamma(1.0 - x)
}

/// The gamma function. NaN at the poles (0, -1, -2, ...), where its sign is
/// undefined; exact factorials for the integers 1..=23 and a running product
/// up to 171.
pub fn gamma(x: f64) -> f64 {
    if x.is_nan() || x == f64::NEG_INFINITY {
        return f64::NAN;
    }
    if x > 171.7 {
        return f64::INFINITY;
    }
    if x == x.floor() {
        if x <= 0.0 {
            return f64::NAN;
        }
        let mut p = 1.0;
        let mut k = 2.0;
        while k < x {
            p *= k;
            k += 1.0;
        }
        return p;
    }
    if x > 0.0 {
        return ln_gamma(x).exp();
    }
    // Reflection: gamma(x) = pi / (sin(pi x) gamma(1 - x)).
    PI / (sin_pi(x) * gamma(1.0 - x))
}

/// The digamma function `psi(x) = d/dx ln gamma(x)`. NaN at the poles.
pub fn digamma(x: f64) -> f64 {
    if x.is_nan() || x == f64::NEG_INFINITY {
        return f64::NAN;
    }
    if x == f64::INFINITY {
        return f64::INFINITY;
    }
    if x <= 0.0 {
        if x == x.floor() {
            return f64::NAN;
        }
        // psi(x) = psi(1 - x) - pi cot(pi x)
        return digamma(1.0 - x) - PI * cos_pi(x) / sin_pi(x);
    }
    let mut x = x;
    let mut acc = 0.0;
    while x < 10.0 {
        acc -= 1.0 / x;
        x += 1.0;
    }
    let r = 1.0 / (x * x);
    let series = r
        * (1.0 / 12.0
            - r * (1.0 / 120.0
                - r * (1.0 / 252.0 - r * (1.0 / 240.0 - r * (1.0 / 132.0 - r * 691.0 / 32760.0)))));
    acc + x.ln() - 0.5 / x - series
}

/// The trigamma function `psi'(x)`. NaN at the poles.
pub fn trigamma(x: f64) -> f64 {
    if x.is_nan() || x == f64::NEG_INFINITY {
        return f64::NAN;
    }
    if x == f64::INFINITY {
        return 0.0;
    }
    if x <= 0.0 {
        if x == x.floor() {
            return f64::NAN;
        }
        // psi'(1 - x) + psi'(x) = pi^2 / sin^2(pi x)
        let s = sin_pi(x);
        return PI * PI / (s * s) - trigamma(1.0 - x);
    }
    let mut x = x;
    let mut acc = 0.0;
    while x < 10.0 {
        acc += 1.0 / (x * x);
        x += 1.0;
    }
    let r = 1.0 / (x * x);
    let series = (1.0 / 6.0
        - r * (1.0 / 30.0
            - r * (1.0 / 42.0 - r * (1.0 / 30.0 - r * (5.0 / 66.0 - r * 691.0 / 2730.0)))))
        * r
        / x;
    acc + 1.0 / x + 0.5 * r + series
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rel(a: f64, b: f64) -> f64 {
        if b == 0.0 {
            a.abs()
        } else {
            ((a - b) / b).abs()
        }
    }

    #[track_caller]
    fn close(got: f64, want: f64, tol: f64) {
        assert!(rel(got, want) <= tol, "got {got:e}, want {want:e}");
    }

    #[test]
    fn erf_known_values() {
        close(erf(0.0), 0.0, 0.0);
        close(erf(0.1), 0.112_462_916_018_284_9, 1e-15);
        close(erf(0.5), 0.520_499_877_813_046_5, 1e-15);
        close(erf(1.0), 0.842_700_792_949_714_9, 1e-15);
        close(erf(1.5), 0.966_105_146_475_310_7, 1e-15);
        close(erf(2.0), 0.995_322_265_018_952_7, 1e-15);
        close(erf(-1.0), -0.842_700_792_949_714_9, 1e-15);
        close(erf(10.0), 1.0, 0.0);
    }

    #[test]
    fn erfc_known_values() {
        close(erfc(0.5), 0.479_500_122_186_953_5, 1e-15);
        close(erfc(1.0), 0.157_299_207_050_285_1, 1e-14);
        close(erfc(1.5), 0.033_894_853_524_689_27, 1e-14);
        close(erfc(3.0), 2.209_049_699_858_544e-5, 1e-14);
        close(erfc(5.0), 1.537_459_794_428_035e-12, 1e-14);
        close(erfc(10.0), 2.088_487_583_762_545e-45, 1e-13);
        close(erfc(-1.0), 1.842_700_792_949_715, 1e-15);
        close(erfc(-10.0), 2.0, 0.0);
        close(erfc(30.0), 0.0, 0.0);
    }

    #[test]
    fn gamma_known_values() {
        close(gamma(5.0), 24.0, 0.0);
        close(gamma(1.0), 1.0, 0.0);
        close(gamma(0.5), PI.sqrt(), 1e-14);
        close(gamma(1.5), 0.886_226_925_452_758, 1e-14);
        close(gamma(-0.5), -3.544_907_701_811_032, 1e-14);
        close(gamma(10.5), 1_133_278.388_948_785_5, 1e-13);
        close(gamma(171.0), 7.257_415_615_307_999e306, 1e-13);
        assert!(gamma(0.0).is_nan() && gamma(-3.0).is_nan());
        close(lgamma(100.0), 359.134_205_369_575_4, 1e-14);
        close(lgamma(0.5), 0.5 * PI.ln(), 1e-14);
        close(lgamma(-0.5), (2.0 * PI.sqrt()).ln(), 1e-14);
        assert_eq!(lgamma(-2.0), f64::INFINITY);
    }

    #[test]
    fn digamma_trigamma_known_values() {
        close(digamma(1.0), -std::f64::consts::EULER_GAMMA, 1e-14);
        close(digamma(0.5), -1.963_510_026_021_423_5, 1e-14);
        close(digamma(10.0), 2.251_752_589_066_721, 1e-14);
        close(digamma(-0.5), 0.036_489_973_978_576_52, 1e-13);
        close(trigamma(1.0), PI * PI / 6.0, 1e-14);
        close(trigamma(0.5), PI * PI / 2.0, 1e-14);
        close(trigamma(-0.5), PI * PI / 2.0 + 4.0, 1e-14);
        assert!(digamma(0.0).is_nan() && trigamma(-1.0).is_nan());
    }
}
