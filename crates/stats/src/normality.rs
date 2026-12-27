//! Tests of a distribution: Shapiro-Wilk, Kolmogorov-Smirnov, Lilliefors,
//! Anderson-Darling and D'Agostino's K squared.

use crate::dist::{chi2_sf, kolmogorov_sf, norm_cdf, norm_quantile, norm_sf};
use crate::util::{Moments, clean, need, sorted};
use crate::{Alternative, Check, CheckKind, Df, Error, Estimate, Method, Result, Test};
use exodus_fit::special::ln_gamma;

fn test(
    name: &'static str,
    method: Method,
    statistic_name: &'static str,
    statistic: f64,
    p: f64,
    n: Vec<usize>,
    missing: usize,
) -> Test {
    Test {
        name,
        method,
        statistic_name,
        statistic,
        df: Df::None,
        p: p.clamp(0.0, 1.0),
        alternative: Alternative::TwoSided,
        estimate: None,
        effect: None,
        n,
        missing,
        checks: Vec::new(),
    }
}

fn poly(c: &[f64], x: f64) -> f64 {
    c.iter().rev().fold(0.0, |s, &k| s * x + k)
}

/// Shapiro-Wilk test of normality (Royston 1995, algorithm AS R94), for 3 to
/// 5000 values.
pub fn shapiro_wilk(data: &[f64]) -> Result<Test> {
    let s = clean(data)?;
    let n = s.x.len();
    need("values", 3, n)?;
    if n > 5000 {
        return crate::undefined(
            "Shapiro-Wilk is defined up to 5000 values; use Anderson-Darling or D'Agostino.",
        );
    }
    let x = sorted(&s.x);
    let m = Moments::of(&x);
    if m.ss == 0.0 {
        return Err(Error::NoSpread("The values"));
    }
    let nf = n as f64;
    // Coefficients for the upper half; a[0] belongs to the largest value.
    let half = n / 2;
    let mut a = vec![0.0; half];
    if n == 3 {
        a[0] = std::f64::consts::FRAC_1_SQRT_2;
    } else {
        for (i, v) in a.iter_mut().enumerate() {
            *v = -norm_quantile((i as f64 + 1.0 - 0.375) / (nf + 0.25));
        }
        let summ2: f64 = 2.0 * a.iter().map(|v| v * v).sum::<f64>();
        let ssumm2 = summ2.sqrt();
        let rsn = 1.0 / nf.sqrt();
        let c1 = [0.0, 0.221157, -0.147981, -2.071190, 4.434685, -2.706056];
        let c2 = [0.0, 0.042981, -0.293762, -1.752461, 5.682633, -3.582633];
        let a1 = poly(&c1, rsn) + a[0] / ssumm2;
        let (first, fac) = if n > 5 {
            let a2 = a[1] / ssumm2 + poly(&c2, rsn);
            let fac = ((summ2 - 2.0 * a[0] * a[0] - 2.0 * a[1] * a[1])
                / (1.0 - 2.0 * a1 * a1 - 2.0 * a2 * a2))
                .sqrt();
            a[1] = a2;
            (2, fac)
        } else {
            let fac = ((summ2 - 2.0 * a[0] * a[0]) / (1.0 - 2.0 * a1 * a1)).sqrt();
            (1, fac)
        };
        a[0] = a1;
        for v in a.iter_mut().skip(first) {
            *v /= fac;
        }
    }
    let b: f64 = crate::util::sum((0..half).map(|i| a[i] * (x[n - 1 - i] - x[i])));
    let w = (b * b / m.ss).min(1.0);
    let p = if n == 3 {
        let pi = std::f64::consts::PI;
        (6.0 / pi * (w.sqrt().asin() - 0.75f64.sqrt().asin())).max(0.0)
    } else {
        let w1 = (1.0 - w).max(1e-300);
        if n <= 11 {
            let gamma = -2.273 + 0.459 * nf;
            let y = w1.ln();
            if y >= gamma {
                1e-99
            } else {
                let y = -(gamma - y).ln();
                let mu = poly(&[0.5440, -0.39978, 0.025054, -6.714e-4], nf);
                let sig = poly(&[1.3822, -0.77857, 0.062767, -0.0020322], nf).exp();
                norm_sf((y - mu) / sig)
            }
        } else {
            let l = nf.ln();
            let mu = poly(&[-1.5861, -0.31082, -0.083751, 0.0038915], l);
            let sig = poly(&[-0.4803, -0.082676, 0.0030302], l).exp();
            norm_sf((w1.ln() - mu) / sig)
        }
    };
    let method = if n == 3 {
        Method::Exact
    } else {
        Method::Approximation
    };
    Ok(test("Shapiro-Wilk", method, "W", w, p, vec![n], s.missing))
}

/// The normality check attached to another test's result.
pub(crate) fn normality_check(x: &[f64], group: Option<usize>) -> Check {
    let r = if x.len() <= 5000 {
        shapiro_wilk(x)
    } else {
        dagostino(x)
    };
    Check {
        kind: CheckKind::Normality,
        group,
        statistic: r.as_ref().ok().map(|t| t.statistic),
        p: r.as_ref().ok().map(|t| t.p),
        holds: r.ok().map(|t| t.p >= 0.05),
    }
}

/// Largest distances of the empirical CDF above and below the given CDF
/// values of the sorted sample.
fn d_statistic(f: &[f64]) -> f64 {
    let n = f.len() as f64;
    f.iter()
        .enumerate()
        .map(|(i, &f)| ((i as f64 + 1.0) / n - f).max(f - i as f64 / n))
        .fold(0.0, f64::max)
}

/// `P(D_n > d)`: Marsaglia, Tsang and Wang's matrix method for the body, twice
/// the exact one-sided tail for the tail, Kolmogorov's limit for huge n.
fn kolmogorov_exact_sf(n: usize, d: f64) -> (f64, Method) {
    let nf = n as f64;
    if d <= 0.5 / nf {
        return (1.0, Method::Exact);
    }
    if d >= 1.0 {
        return (0.0, Method::Exact);
    }
    let s = nf * d * d;
    if n > 100_000 {
        return (kolmogorov_sf(d * nf.sqrt()), Method::Approximation);
    }
    if s > 3.0 || (n > 1000 && s > 1.0) {
        // Birnbaum-Tingey: exact one-sided tail; the two tails overlap only
        // by a negligible amount here (and not at all for d >= 0.5).
        let jmax = (nf * (1.0 - d)).floor() as usize;
        let ln_n = ln_gamma(nf + 1.0);
        let one: f64 = (0..=jmax)
            .map(|j| {
                let jf = j as f64;
                let a = d + jf / nf;
                let b = 1.0 - d - jf / nf;
                if b <= 0.0 {
                    return 0.0;
                }
                (ln_n - ln_gamma(jf + 1.0) - ln_gamma(nf - jf + 1.0)
                    + (nf - jf) * b.ln()
                    + (jf - 1.0) * a.ln())
                .exp()
            })
            .sum();
        return (2.0 * d * one, Method::Approximation);
    }
    if n > 1000 && d * nf > 250.0 {
        return (kolmogorov_sf(d * nf.sqrt()), Method::Approximation);
    }
    (1.0 - mtw_cdf(n, d), Method::Exact)
}

fn mtw_cdf(n: usize, d: f64) -> f64 {
    let k = (n as f64 * d) as usize + 1;
    let m = 2 * k - 1;
    let h = k as f64 - n as f64 * d;
    let mut q = vec![0.0; m * m];
    for i in 0..m {
        for j in 0..m {
            if i as isize - j as isize + 1 >= 0 {
                q[i * m + j] = 1.0;
            }
        }
    }
    for i in 0..m {
        q[i * m] -= h.powi(i as i32 + 1);
        q[(m - 1) * m + i] -= h.powi((m - i) as i32);
    }
    q[(m - 1) * m] += if 2.0 * h - 1.0 > 0.0 {
        (2.0 * h - 1.0).powi(m as i32)
    } else {
        0.0
    };
    for i in 0..m {
        for j in 0..m {
            if i + 1 > j {
                for g in 1..=(i + 1 - j) {
                    q[i * m + j] /= g as f64;
                }
            }
        }
    }
    // Matrix power with the scale kept in a separate decimal exponent.
    let mul = |a: &[f64], b: &[f64]| {
        let mut c = vec![0.0; m * m];
        for i in 0..m {
            for l in 0..m {
                let v = a[i * m + l];
                if v != 0.0 {
                    for j in 0..m {
                        c[i * m + j] += v * b[l * m + j];
                    }
                }
            }
        }
        c
    };
    let scale = |a: &mut Vec<f64>, e: &mut i32| {
        if a[(k - 1) * m + k - 1] > 1e140 {
            a.iter_mut().for_each(|v| *v *= 1e-140);
            *e += 140;
        }
    };
    let mut result: Vec<f64> = (0..m * m)
        .map(|i| if i % (m + 1) == 0 { 1.0 } else { 0.0 })
        .collect();
    let (mut base, mut e_base, mut e_res) = (q, 0, 0);
    let mut p = n;
    while p > 0 {
        if p & 1 == 1 {
            result = mul(&result, &base);
            e_res += e_base;
            scale(&mut result, &mut e_res);
        }
        p >>= 1;
        if p > 0 {
            base = mul(&base, &base);
            e_base *= 2;
            scale(&mut base, &mut e_base);
        }
    }
    let mut s = result[(k - 1) * m + k - 1];
    for i in 1..=n {
        s *= i as f64 / n as f64;
        if s < 1e-140 {
            s *= 1e140;
            e_res -= 140;
        }
    }
    s * 10f64.powi(e_res)
}

/// One-sample Kolmogorov-Smirnov test against a normal distribution whose mean
/// and SD were known beforehand. If they are estimated from the same data, use
/// [`lilliefors`].
pub fn kolmogorov_smirnov_normal(data: &[f64], mean: f64, sd: f64) -> Result<Test> {
    let s = clean(data)?;
    let n = s.x.len();
    need("values", 1, n)?;
    if !(sd > 0.0 && sd.is_finite() && mean.is_finite()) {
        return crate::undefined("The given standard deviation must be positive.");
    }
    let f: Vec<f64> = sorted(&s.x)
        .iter()
        .map(|&v| norm_cdf((v - mean) / sd))
        .collect();
    let d = d_statistic(&f);
    let (p, method) = kolmogorov_exact_sf(n, d);
    Ok(test(
        "Kolmogorov-Smirnov",
        method,
        "D",
        d,
        p,
        vec![n],
        s.missing,
    ))
}

/// Two-sample Kolmogorov-Smirnov test: exact (counting lattice paths) when the
/// product of the sizes is at most a million, else the limit distribution.
pub fn kolmogorov_smirnov_two(a: &[f64], b: &[f64]) -> Result<Test> {
    let (a, b) = (clean(a)?, clean(b)?);
    let (n, m) = (a.x.len(), b.x.len());
    need("values in each group", 1, n.min(m))?;
    let (x, y) = (sorted(&a.x), sorted(&b.x));
    // The largest gap, kept as the whole number |i m - j n|.
    let (mut i, mut j, mut best) = (0, 0, 0u64);
    while i < n || j < m {
        let v = match (x.get(i), y.get(j)) {
            (Some(&u), Some(&w)) => u.min(w),
            (Some(&u), None) => u,
            (None, Some(&w)) => w,
            (None, None) => break,
        };
        while i < n && x[i] <= v {
            i += 1;
        }
        while j < m && y[j] <= v {
            j += 1;
        }
        best = best.max((i as u64 * m as u64).abs_diff(j as u64 * n as u64));
    }
    let d = best as f64 / (n as f64 * m as f64);
    let (p, method) = if best == 0 {
        (1.0, Method::Exact)
    } else if n * m <= 1_000_000 {
        // Probability that a random ordering never reaches the gap.
        let mut row = vec![0.0f64; m + 1];
        for i in 0..=n {
            for j in 0..=m {
                let inside = (i as u64 * m as u64).abs_diff(j as u64 * n as u64) < best;
                row[j] = if !inside {
                    0.0
                } else if i == 0 && j == 0 {
                    1.0
                } else {
                    let total = (i + j) as f64;
                    let from_a = if i > 0 {
                        row[j] * i as f64 / total
                    } else {
                        0.0
                    };
                    let from_b = if j > 0 {
                        row[j - 1] * j as f64 / total
                    } else {
                        0.0
                    };
                    from_a + from_b
                };
            }
        }
        (1.0 - row[m], Method::Exact)
    } else {
        let en = (n as f64 * m as f64 / (n + m) as f64).sqrt();
        (kolmogorov_sf(d * en), Method::Approximation)
    };
    Ok(test(
        "Two-sample Kolmogorov-Smirnov",
        method,
        "D",
        d,
        p,
        vec![n, m],
        a.missing + b.missing,
    ))
}

/// The sorted sample as z scores with estimated mean and SD.
fn z_scores(data: &[f64], at_least: usize) -> Result<(Vec<f64>, usize)> {
    let s = clean(data)?;
    need("values", at_least, s.x.len())?;
    let x = sorted(&s.x);
    let m = Moments::of(&x);
    if m.ss == 0.0 {
        return Err(Error::NoSpread("The values"));
    }
    let sd = m.sd();
    Ok((x.iter().map(|v| (v - m.mean) / sd).collect(), s.missing))
}

/// Lilliefors test of normality: the Kolmogorov distance with the mean and SD
/// estimated from the data; p by Dallal and Wilkinson's approximation with
/// Stephens' for large p (as R's `nortest::lillie.test`). Needs 5 values.
pub fn lilliefors(data: &[f64]) -> Result<Test> {
    let (z, missing) = z_scores(data, 5)?;
    let n = z.len();
    let nf = n as f64;
    let d = d_statistic(&z.iter().map(|&z| norm_cdf(z)).collect::<Vec<_>>());
    let (kd, nd) = if n <= 100 {
        (d, nf)
    } else {
        (d * (nf / 100.0).powf(0.49), 100.0)
    };
    let mut p = (-7.01256 * kd * kd * (nd + 2.78019) + 2.99587 * kd * (nd + 2.78019).sqrt()
        - 0.122119
        + 0.974598 / nd.sqrt()
        + 1.67997 / nd)
        .exp();
    if p > 0.1 {
        let k = (nf.sqrt() - 0.01 + 0.85 / nf.sqrt()) * d;
        p = if k <= 0.302 {
            1.0
        } else if k <= 0.5 {
            poly(&[2.76773, -19.828315, 80.709644, -138.55152, 81.218052], k)
        } else if k <= 0.9 {
            poly(
                &[-4.901232, 40.662806, -97.490286, 94.029866, -32.355711],
                k,
            )
        } else if k <= 1.31 {
            poly(&[6.198765, -19.558097, 23.186922, -12.234627, 2.423045], k)
        } else {
            0.0
        };
    }
    Ok(test(
        "Lilliefors",
        Method::Approximation,
        "D",
        d,
        p,
        vec![n],
        missing,
    ))
}

/// Anderson-Darling test of normality with estimated mean and SD; the small
/// sample correction and p formulas of D'Agostino and Stephens (1986). Needs
/// 8 values. The statistic is the uncorrected A squared.
pub fn anderson_darling(data: &[f64]) -> Result<Test> {
    let (z, missing) = z_scores(data, 8)?;
    let n = z.len();
    let nf = n as f64;
    let ln_cdf = |z: f64| norm_cdf(z).max(1e-300).ln();
    let s = crate::util::sum(
        (0..n).map(|i| (2 * i + 1) as f64 * (ln_cdf(z[i]) + ln_cdf(-z[n - 1 - i]))),
    );
    let a2 = -nf - s / nf;
    let c = a2 * (1.0 + 0.75 / nf + 2.25 / (nf * nf));
    let p = if c < 0.2 {
        1.0 - (-13.436 + 101.14 * c - 223.73 * c * c).exp()
    } else if c < 0.34 {
        1.0 - (-8.318 + 42.796 * c - 59.938 * c * c).exp()
    } else if c < 0.6 {
        (0.9177 - 4.279 * c - 1.38 * c * c).exp()
    } else if c < 10.0 {
        (1.2937 - 5.709 * c + 0.0186 * c * c).exp()
    } else {
        3.7e-24
    };
    Ok(test(
        "Anderson-Darling",
        Method::Approximation,
        "A squared",
        a2,
        p,
        vec![n],
        missing,
    ))
}

/// D'Agostino and Pearson's K squared (skewness and kurtosis together), as
/// SciPy's `normaltest`. Needs 8 values; the approximation is good from 20.
pub fn dagostino(data: &[f64]) -> Result<Test> {
    let s = clean(data)?;
    let n = s.x.len();
    need("values", 8, n)?;
    let m = Moments::of(&s.x);
    if m.ss == 0.0 {
        return Err(Error::NoSpread("The values"));
    }
    let nf = n as f64;
    let m2 = m.ss / nf;
    // Skewness (D'Agostino 1970).
    let g1 = m.m3 / nf / m2.powf(1.5);
    let y = g1 * ((nf + 1.0) * (nf + 3.0) / (6.0 * (nf - 2.0))).sqrt();
    let beta2 = 3.0 * (nf * nf + 27.0 * nf - 70.0) * (nf + 1.0) * (nf + 3.0)
        / ((nf - 2.0) * (nf + 5.0) * (nf + 7.0) * (nf + 9.0));
    let w2 = -1.0 + (2.0 * (beta2 - 1.0)).sqrt();
    let delta = 1.0 / (0.5 * w2.ln()).sqrt();
    let alpha = (2.0 / (w2 - 1.0)).sqrt();
    let zs = delta * (y / alpha).asinh();
    // Kurtosis (Anscombe and Glynn 1983).
    let b2 = m.m4 / nf / (m2 * m2);
    let e = 3.0 * (nf - 1.0) / (nf + 1.0);
    let var = 24.0 * nf * (nf - 2.0) * (nf - 3.0) / ((nf + 1.0).powi(2) * (nf + 3.0) * (nf + 5.0));
    let x = (b2 - e) / var.sqrt();
    let sb1 = 6.0 * (nf * nf - 5.0 * nf + 2.0) / ((nf + 7.0) * (nf + 9.0))
        * (6.0 * (nf + 3.0) * (nf + 5.0) / (nf * (nf - 2.0) * (nf - 3.0))).sqrt();
    let a = 6.0 + 8.0 / sb1 * (2.0 / sb1 + (1.0 + 4.0 / (sb1 * sb1)).sqrt());
    let term1 = 1.0 - 2.0 / (9.0 * a);
    let denom = 1.0 + x * (2.0 / (a - 4.0)).sqrt();
    if denom == 0.0 {
        return crate::undefined("D'Agostino's kurtosis transform is undefined for these values.");
    }
    let term2 = denom.signum() * ((1.0 - 2.0 / a) / denom.abs()).cbrt();
    let zk = (term1 - term2) / (2.0 / (9.0 * a)).sqrt();
    let k2 = zs * zs + zk * zk;
    let mut t = test(
        "D'Agostino K squared",
        Method::Approximation,
        "K squared",
        k2,
        chi2_sf(k2, 2.0),
        vec![n],
        s.missing,
    );
    t.df = Df::One(2.0);
    t.estimate = Some(Estimate::new("skewness", g1));
    Ok(t)
}
