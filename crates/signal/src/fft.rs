//! Discrete Fourier transform of any length.
//!
//! `X[k] = sum_n x[n] exp(-2 pi i k n / N)`, the inverse with `+` and a factor `1/N` (the
//! convention of `numpy.fft`). Lengths whose prime factors are at most 13 use a mixed radix
//! Stockham transform (Cooley and Tukey, Math. Comp. 19 (1965) 297); every other length uses
//! Bluestein's chirp transform (IEEE Trans. Audio Electroacoust. 18 (1970) 451) over a power
//! of two. Both are `O(N log N)`. Twiddle factors are computed one by one, not by recurrence.

use std::f64::consts::PI;

/// A complex number.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Complex {
    pub re: f64,
    pub im: f64,
}

impl Complex {
    pub const fn new(re: f64, im: f64) -> Complex {
        Complex { re, im }
    }

    /// `exp(i phase)`.
    pub fn cis(phase: f64) -> Complex {
        let (s, c) = phase.sin_cos();
        Complex::new(c, s)
    }

    pub fn conj(self) -> Complex {
        Complex::new(self.re, -self.im)
    }

    pub fn norm_sqr(self) -> f64 {
        self.re * self.re + self.im * self.im
    }

    pub fn abs(self) -> f64 {
        self.re.hypot(self.im)
    }

    pub fn arg(self) -> f64 {
        self.im.atan2(self.re)
    }

    pub fn scale(self, f: f64) -> Complex {
        Complex::new(self.re * f, self.im * f)
    }

    /// Multiplication by `-i`.
    fn turn(self) -> Complex {
        Complex::new(self.im, -self.re)
    }
}

impl std::ops::Add for Complex {
    type Output = Complex;
    #[inline]
    fn add(self, o: Complex) -> Complex {
        Complex::new(self.re + o.re, self.im + o.im)
    }
}

impl std::ops::Sub for Complex {
    type Output = Complex;
    #[inline]
    fn sub(self, o: Complex) -> Complex {
        Complex::new(self.re - o.re, self.im - o.im)
    }
}

impl std::ops::Mul for Complex {
    type Output = Complex;
    #[inline]
    fn mul(self, o: Complex) -> Complex {
        Complex::new(
            self.re * o.re - self.im * o.im,
            self.re * o.im + self.im * o.re,
        )
    }
}

/// Largest prime handled directly.
const MAX_RADIX: usize = 13;

/// `exp(-2 pi i t / n)` for `t` in `0..n`.
fn twiddles(n: usize) -> Vec<Complex> {
    (0..n)
        .map(|t| Complex::cis(-2.0 * PI * t as f64 / n as f64))
        .collect()
}

/// The radices of `n`, or `None` when a prime factor above [`MAX_RADIX`] remains.
fn radices(mut n: usize) -> Option<Vec<usize>> {
    let mut out = Vec::new();
    for p in [4, 2, 3, 5, 7, 11, MAX_RADIX] {
        while n.is_multiple_of(p) && n > 1 {
            out.push(p);
            n /= p;
        }
    }
    (n == 1).then_some(out)
}

/// Stockham autosort, decimation in frequency. `data` is replaced by its transform.
fn mixed_radix(data: &mut Vec<Complex>, factors: &[usize]) {
    let n = data.len();
    let tw = twiddles(n);
    let mut work = vec![Complex::default(); n];
    let (mut len, mut stride) = (n, 1);
    for &p in factors {
        let m = len / p;
        for q in 0..m {
            for r in 0..stride {
                let from = |j: usize| data[r + stride * (q + j * m)];
                let to = r + stride * p * q;
                match p {
                    2 => {
                        let (a, b) = (from(0), from(1));
                        work[to] = a + b;
                        work[to + stride] = (a - b) * tw[q * stride];
                    }
                    4 => {
                        let (a, b, c, d) = (from(0), from(1), from(2), from(3));
                        let (s0, d0, s1, d1) = (a + c, a - c, b + d, (b - d).turn());
                        work[to] = s0 + s1;
                        work[to + stride] = (d0 + d1) * tw[q * stride];
                        work[to + 2 * stride] = (s0 - s1) * tw[2 * q * stride];
                        work[to + 3 * stride] = (d0 - d1) * tw[3 * q * stride];
                    }
                    _ => {
                        let mut a = [Complex::default(); MAX_RADIX];
                        for (j, a) in a.iter_mut().enumerate().take(p) {
                            *a = from(j);
                        }
                        for k in 0..p {
                            let mut b = a[0];
                            for j in 1..p {
                                b = b + a[j] * tw[(j * k % p) * (n / p)];
                            }
                            work[to + stride * k] = b * tw[q * k * stride];
                        }
                    }
                }
            }
        }
        std::mem::swap(data, &mut work);
        len = m;
        stride *= p;
    }
}

fn bluestein(data: &mut [Complex]) {
    let n = data.len();
    let m = (2 * n - 1).next_power_of_two();
    let factors = radices(m).expect("a power of two");
    // exp(-i pi k^2 / n), with k^2 reduced mod 2n so that the angle stays accurate.
    let chirp: Vec<Complex> = (0..n)
        .map(|k| {
            let r = (k as u128 * k as u128 % (2 * n as u128)) as f64;
            Complex::cis(-PI * r / n as f64)
        })
        .collect();
    let mut a = vec![Complex::default(); m];
    let mut b = vec![Complex::default(); m];
    for k in 0..n {
        a[k] = data[k] * chirp[k];
        b[k] = chirp[k].conj();
        if k > 0 {
            b[m - k] = b[k];
        }
    }
    mixed_radix(&mut a, &factors);
    mixed_radix(&mut b, &factors);
    for (a, b) in a.iter_mut().zip(&b) {
        *a = (*a * *b).conj();
    }
    mixed_radix(&mut a, &factors);
    for k in 0..n {
        data[k] = a[k].conj().scale(1.0 / m as f64) * chirp[k];
    }
}

/// The forward transform, in place.
pub fn fft(data: &mut Vec<Complex>) {
    if data.len() < 2 {
        return;
    }
    match radices(data.len()) {
        Some(f) => mixed_radix(data, &f),
        None => bluestein(data),
    }
}

/// The inverse transform (with the factor `1/N`), in place.
pub fn ifft(data: &mut Vec<Complex>) {
    for v in data.iter_mut() {
        *v = v.conj();
    }
    fft(data);
    let f = 1.0 / data.len().max(1) as f64;
    for v in data.iter_mut() {
        *v = v.conj().scale(f);
    }
}

/// The transform of real values (all `N` terms).
pub fn fft_real(values: &[f64]) -> Vec<Complex> {
    let mut d: Vec<Complex> = values.iter().map(|&v| Complex::new(v, 0.0)).collect();
    fft(&mut d);
    d
}

/// The smallest length of at least `n` whose prime factors are 2, 3 and 5.
pub fn good_length(n: usize) -> usize {
    let mut best = n.max(1).next_power_of_two();
    let mut five = 1;
    while five < best {
        let mut three = five;
        while three < best {
            let mut v = three;
            while v < n {
                v *= 2;
            }
            best = best.min(v);
            three *= 3;
        }
        five *= 5;
    }
    best
}
