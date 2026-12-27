//! Spectral line shapes, parameterised by **area**, centre and full width at half maximum,
//! with analytic derivatives.
//!
//! * Gauss: `A 2 sqrt(ln 2 / pi) / w * exp(-4 ln 2 (x-c)^2 / w^2)`
//! * Lorentz: `A 2 / (pi w) / (1 + 4 (x-c)^2 / w^2)`
//! * Pseudo-Voigt: `eta * Lorentz + (1 - eta) * Gauss`, both with area `A` and width `w`
//!   (Thompson, Cox and Hastings, J. Appl. Cryst. 20 (1987) 79).
//! * Voigt: the convolution of a Gauss of width `wG` with a Lorentz of width `wL`,
//!   `A Re w(z) / (sigma sqrt(2 pi))`, `z = (x - c + i gamma) / (sigma sqrt 2)`,
//!   `sigma = wG / (2 sqrt(2 ln 2))`, `gamma = wL / 2`, `w` the Faddeeva function
//!   (Armstrong, J. Quant. Spectrosc. Radiat. Transfer 7 (1967) 61).

use std::f64::consts::{LN_2, PI};
use std::sync::OnceLock;

use crate::fft::Complex;

const TERMS: usize = 40;

/// Coefficients of Weideman's rational approximation (SIAM J. Numer. Anal. 31 (1994) 1497).
fn weideman() -> &'static (f64, [f64; TERMS]) {
    static TABLE: OnceLock<(f64, [f64; TERMS])> = OnceLock::new();
    TABLE.get_or_init(|| {
        let m = 2 * TERMS as i64;
        let l = (TERMS as f64 / std::f64::consts::SQRT_2).sqrt();
        let mut a = [0.0; TERMS];
        for k in -m + 1..m {
            let theta = k as f64 * PI / m as f64;
            let t = l * (theta / 2.0).tan();
            let f = (-t * t).exp() * (l * l + t * t);
            for (n, a) in a.iter_mut().enumerate() {
                *a += f * ((n + 1) as f64 * theta).cos() / (2 * m) as f64;
            }
        }
        (l, a)
    })
}

/// The Faddeeva function `w(z) = exp(-z^2) erfc(-i z)` and its derivative, for `Im z >= 0`.
/// Absolute error about `1e-14`.
pub fn faddeeva(z: Complex) -> (Complex, Complex) {
    let one = Complex::new(1.0, 0.0);
    let inverse = |v: Complex| v.conj().scale(1.0 / v.norm_sqr());
    let root = PI.sqrt();
    if z.norm_sqr() > 900.0 {
        // The asymptotic series, where the derivative formula would cancel.
        let u = inverse(z);
        let q = (u * u).scale(0.5);
        let (mut term, mut sum, mut slope) = (one, one, one);
        for k in 1..8 {
            term = (term * q).scale((2 * k - 1) as f64);
            sum = sum + term;
            slope = slope + term.scale((2 * k + 1) as f64);
        }
        let i = Complex::new(0.0, 1.0);
        let w = (i * u * sum).scale(1.0 / root);
        let d = (i * u * u * slope).scale(-1.0 / root);
        return (w, d);
    }
    let (l, a) = weideman();
    let iz = Complex::new(-z.im, z.re);
    let down = inverse(Complex::new(*l, 0.0) - iz);
    let big = (Complex::new(*l, 0.0) + iz) * down;
    let p = a
        .iter()
        .rev()
        .fold(Complex::default(), |p, &a| p * big + Complex::new(a, 0.0));
    let w = (p * down * down).scale(2.0) + down.scale(1.0 / root);
    let d = (z * w).scale(-2.0) + Complex::new(0.0, 2.0 / root);
    (w, d)
}

/// `FWHM / sigma` of a Gauss.
fn gauss_ratio() -> f64 {
    2.0 * (2.0 * LN_2).sqrt()
}

/// Unit area Gauss at offset `d`, width `w`: value, `d/dd`, `d/dw`.
pub fn gauss(d: f64, w: f64) -> (f64, f64, f64) {
    let k = 4.0 * LN_2 / (w * w);
    let v = 2.0 * (LN_2 / PI).sqrt() / w * (-k * d * d).exp();
    (v, -2.0 * k * d * v, v * (2.0 * k * d * d - 1.0) / w)
}

/// Unit area Lorentz at offset `d`, width `w`: value, `d/dd`, `d/dw`.
pub fn lorentz(d: f64, w: f64) -> (f64, f64, f64) {
    let t = d / w;
    let q = 1.0 + 4.0 * t * t;
    let v = 2.0 / (PI * w) / q;
    (v, -v * 8.0 * t / (w * q), v * (8.0 * t * t / q - 1.0) / w)
}

/// Unit area Voigt at offset `d`, Gauss width `wg > 0`, Lorentz width `wl >= 0`: value,
/// `d/dd`, `d/dwg`, `d/dwl`.
pub fn voigt(d: f64, wg: f64, wl: f64) -> (f64, f64, f64, f64) {
    let sigma = wg / gauss_ratio();
    let s2 = sigma * std::f64::consts::SQRT_2;
    let z = Complex::new(d / s2, 0.5 * wl / s2);
    let (w, dw) = faddeeva(z);
    let v = w.re / (sigma * (2.0 * PI).sqrt());
    let k = 1.0 / (2.0 * sigma * sigma * PI.sqrt());
    let by_d = dw.re * k;
    let by_gamma = -dw.im * k;
    let by_sigma = -(w.re + (z * dw).re) / (sigma * sigma * (2.0 * PI).sqrt());
    (v, by_d, by_sigma / gauss_ratio(), by_gamma * 0.5)
}

/// Full width at half maximum of a Voigt, exact (found by bisection, not the Olivero and
/// Longbothum formula, which is off by up to 0.02 %), with its derivatives by `wg`, `wl`.
pub fn voigt_fwhm(wg: f64, wl: f64) -> (f64, f64, f64) {
    let top = voigt(0.0, wg, wl);
    // The half width lies between that of the wider part and the sum of both.
    let (mut lo, mut hi) = (0.5 * wg.max(wl) * 0.999, 0.5 * (wg + wl) * 1.001);
    for _ in 0..80 {
        let mid = 0.5 * (lo + hi);
        if mid <= lo || mid >= hi {
            break;
        }
        if voigt(mid, wg, wl).0 > 0.5 * top.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let half = 0.5 * (lo + hi);
    let at = voigt(half, wg, wl);
    // Implicit differentiation of V(half) - V(0) / 2 = 0.
    let by = |edge: f64, centre: f64| -2.0 * (edge - 0.5 * centre) / at.1;
    (2.0 * half, by(at.2, top.2), by(at.3, top.3))
}
