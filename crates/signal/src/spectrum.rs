//! Spectra, frequency filters, convolution and correlation.
//!
//! The Fourier methods need evenly spaced X and refuse anything else ([`Error::Uneven`]).
//! Frequencies are in cycles per X unit. The functions on plain slices (convolution,
//! correlation) refuse missing values, because dropping one would shift everything after it.
//!
//! References: Oppenheim and Schafer, Discrete-Time Signal Processing (3rd ed. 2010);
//! Harris, Proc. IEEE 66 (1978) 51 (windows); Welch, IEEE Trans. Audio Electroacoust. 15
//! (1967) 70 (periodogram scaling).

use std::f64::consts::PI;

use crate::calculus::Sum;
use crate::error::parameter;
use crate::fft::{Complex, fft, fft_real, good_length, ifft};
use crate::{Curve, Error, MISSING, is_missing};

/// A window, in its periodic form `w[n] = sum_k (-1)^k a_k cos(2 pi k n / N)`
/// (`scipy.signal.get_window`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    Rectangular,
    Hann,
    Hamming,
    Blackman,
    BlackmanHarris,
    /// For reading amplitudes: a tone between two frequency bins loses less than 0.01 dB.
    FlatTop,
}

impl Window {
    fn coefficients(self) -> &'static [f64] {
        match self {
            Window::Rectangular => &[1.0],
            Window::Hann => &[0.5, 0.5],
            Window::Hamming => &[0.54, 0.46],
            Window::Blackman => &[0.42, 0.5, 0.08],
            Window::BlackmanHarris => &[0.35875, 0.48829, 0.14128, 0.01168],
            Window::FlatTop => &[
                0.21557895,
                0.41663158,
                0.277263158,
                0.083578947,
                0.006947368,
            ],
        }
    }

    pub fn values(self, n: usize) -> Vec<f64> {
        if n < 2 {
            return vec![1.0; n];
        }
        (0..n)
            .map(|i| {
                let t = 2.0 * PI * i as f64 / n as f64;
                self.coefficients()
                    .iter()
                    .enumerate()
                    .map(|(k, a)| {
                        let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
                        sign * a * (k as f64 * t).cos()
                    })
                    .sum()
            })
            .collect()
    }
}

/// What is subtracted before the transform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detrend {
    None,
    /// The mean.
    Mean,
    /// The least squares straight line.
    Linear,
}

fn detrend(y: &[f64], how: Detrend) -> Vec<f64> {
    let n = y.len() as f64;
    let mut s = Sum::default();
    y.iter().for_each(|&v| s.add(v));
    let mean = s.value() / n;
    let slope = match how {
        Detrend::None => return y.to_vec(),
        Detrend::Mean => 0.0,
        Detrend::Linear => {
            let mid = (n - 1.0) / 2.0;
            let (mut sxy, mut sxx) = (Sum::default(), Sum::default());
            for (i, v) in y.iter().enumerate() {
                let t = i as f64 - mid;
                sxy.add(t * (v - mean));
                sxx.add(t * t);
            }
            if sxx.value() > 0.0 {
                sxy.value() / sxx.value()
            } else {
                0.0
            }
        }
    };
    let mid = (n - 1.0) / 2.0;
    y.iter()
        .enumerate()
        .map(|(i, v)| v - mean - slope * (i as f64 - mid))
        .collect()
}

/// The one sided spectrum of a real signal: frequencies `k / (N step)` for `k` in `0..=N/2`.
#[derive(Clone, Debug)]
pub struct Spectrum {
    pub frequency: Vec<f64>,
    /// Peak amplitude `2 |X[k]| / sum(w)` (without the 2 at zero and at the Nyquist
    /// frequency): a sine of amplitude `a` at a bin frequency reads `a`.
    pub amplitude: Vec<f64>,
    /// Phase in radians, of a cosine, relative to the first sample. [`MISSING`] where the
    /// amplitude is below `1e-12` of the largest: the phase of rounding noise means nothing.
    pub phase: Vec<f64>,
    /// Power spectral density `2 |X[k]|^2 / (fs sum(w^2))` (without the 2 at zero and
    /// Nyquist), in Y units squared per frequency unit: `sum(psd) * df` is the mean square
    /// of the windowed signal, weighted by `w^2` (Parseval).
    pub psd: Vec<f64>,
    /// Frequency step.
    pub df: f64,
    /// Sampling frequency `1 / step`.
    pub fs: f64,
}

/// Amplitude, phase and power spectral density of an evenly sampled curve. Zero padding is
/// not applied. Equals `scipy.signal.periodogram(..., scaling="density")` for the density.
pub fn spectrum(c: &Curve, window: Window, how: Detrend) -> Result<Spectrum, Error> {
    let step = c.require_even()?;
    let n = c.len();
    let w = window.values(n);
    let data: Vec<f64> = detrend(c.y(), how)
        .iter()
        .zip(&w)
        .map(|(y, w)| y * w)
        .collect();
    let x = fft_real(&data);
    let sum_w: f64 = w.iter().sum();
    let sum_w2: f64 = w.iter().map(|w| w * w).sum();
    let fs = 1.0 / step;
    let df = fs / n as f64;
    let half = n / 2 + 1;
    let sides = |k: usize| {
        if k == 0 || (n.is_multiple_of(2) && k == n / 2) {
            1.0
        } else {
            2.0
        }
    };
    let amplitude: Vec<f64> = (0..half).map(|k| sides(k) * x[k].abs() / sum_w).collect();
    let floor = amplitude.iter().fold(0.0f64, |a, &v| a.max(v)) * 1e-12;
    Ok(Spectrum {
        frequency: (0..half).map(|k| k as f64 * df).collect(),
        phase: (0..half)
            .map(|k| {
                if amplitude[k] > floor {
                    x[k].arg()
                } else {
                    MISSING
                }
            })
            .collect(),
        psd: (0..half)
            .map(|k| sides(k) * x[k].norm_sqr() / (fs * sum_w2))
            .collect(),
        amplitude,
        df,
        fs,
    })
}

/// Which frequencies a filter keeps, in cycles per X unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Band {
    LowPass(f64),
    HighPass(f64),
    BandPass(f64, f64),
    BandStop(f64, f64),
}

/// The shape of a filter's edge. Both have zero phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// Brick wall: rings near steps (Gibbs).
    Sharp,
    /// The magnitude of a Butterworth filter of this order, `1 / sqrt(1 + (f/fc)^(2n))`,
    /// half power at the cutoff. A band stop is one minus the band pass.
    Butterworth(u32),
}

impl Edge {
    fn low(self, f: f64, cut: f64) -> f64 {
        match self {
            Edge::Sharp => f64::from(f <= cut),
            Edge::Butterworth(n) => 1.0 / (1.0 + (f / cut).powi(2 * n as i32)).sqrt(),
        }
    }

    fn high(self, f: f64, cut: f64) -> f64 {
        match self {
            Edge::Sharp => f64::from(f >= cut),
            Edge::Butterworth(n) => {
                if f == 0.0 {
                    0.0
                } else {
                    1.0 / (1.0 + (cut / f).powi(2 * n as i32)).sqrt()
                }
            }
        }
    }
}

/// Filter in the frequency domain: transform, multiply by the gain, transform back.
///
/// The signal is first extended at both ends by its odd reflection (`2 y[0] - y[i]`), by up
/// to its own length, so that a trend does not wrap around from one end to the other.
/// Values within a few periods of the cutoff from either end are still less certain.
pub fn filter(c: &Curve, band: Band, edge: Edge) -> Result<Vec<f64>, Error> {
    let step = c.require_even()?;
    let nyquist = 0.5 / step;
    let ok = |f: f64| f > 0.0 && f < nyquist;
    let valid = match band {
        Band::LowPass(f) | Band::HighPass(f) => ok(f),
        Band::BandPass(a, b) | Band::BandStop(a, b) => ok(a) && ok(b) && a < b,
    };
    if !valid {
        return parameter(format!(
            "cutoff frequencies must be above 0 and below the Nyquist frequency {nyquist}"
        ));
    }
    if edge == Edge::Butterworth(0) {
        return parameter("a Butterworth edge needs an order of at least 1");
    }
    let (y, n) = (c.y(), c.len());
    // The largest smooth length up to 3n - 2; a length with large factors is only slower.
    let longest = 3 * n - 2;
    let len = (0..longest - n)
        .map(|back| longest - back)
        .find(|&l| good_length(l) == l)
        .unwrap_or(longest);
    let left = (len - n) / 2;
    let right = len - n - left;
    let mut data = Vec::with_capacity(len);
    data.extend((1..=left).rev().map(|i| 2.0 * y[0] - y[i]));
    data.extend_from_slice(y);
    data.extend((1..=right).map(|i| 2.0 * y[n - 1] - y[n - 1 - i]));
    let mut x = fft_real(&data);
    for (k, v) in x.iter_mut().enumerate() {
        let f = k.min(len - k) as f64 / (len as f64 * step);
        let gain = match band {
            Band::LowPass(cut) => edge.low(f, cut),
            Band::HighPass(cut) => edge.high(f, cut),
            Band::BandPass(a, b) => edge.high(f, a) * edge.low(f, b),
            Band::BandStop(a, b) => 1.0 - edge.high(f, a) * edge.low(f, b),
        };
        *v = v.scale(gain);
    }
    ifft(&mut x);
    Ok(x[left..left + n].iter().map(|v| v.re).collect())
}

fn finite(v: &[f64]) -> Result<(), Error> {
    if v.is_empty() {
        return Err(Error::TooFew { need: 1, have: 0 });
    }
    match v.iter().position(|&x| is_missing(x)) {
        Some(i) => parameter(format!(
            "row {} holds no value; convolution and correlation need every sample",
            i + 1
        )),
        None => Ok(()),
    }
}

/// Full linear convolution `c[k] = sum_i a[i] b[k-i]`, `a.len() + b.len() - 1` values. Short
/// inputs are summed directly, long ones go through the Fourier transform (rounding error of
/// the order `1e-16 * |a| |b|` in every value).
pub fn convolve(a: &[f64], b: &[f64]) -> Result<Vec<f64>, Error> {
    finite(a)?;
    finite(b)?;
    let n = a.len() + b.len() - 1;
    if a.len().min(b.len()) <= 64 {
        let mut out = vec![0.0; n];
        for (i, a) in a.iter().enumerate() {
            for (j, b) in b.iter().enumerate() {
                out[i + j] += a * b;
            }
        }
        return Ok(out);
    }
    let len = good_length(n);
    let pad = |v: &[f64]| {
        let mut p: Vec<Complex> = v.iter().map(|&v| Complex::new(v, 0.0)).collect();
        p.resize(len, Complex::default());
        fft(&mut p);
        p
    };
    let (mut x, y) = (pad(a), pad(b));
    for (x, y) in x.iter_mut().zip(&y) {
        *x = *x * *y;
    }
    ifft(&mut x);
    Ok(x[..n].iter().map(|v| v.re).collect())
}

/// Result of [`deconvolve`].
#[derive(Clone, Debug)]
pub struct Deconvolution {
    /// The recovered signal, `y.len() - response.len() + 1` values.
    pub signal: Vec<f64>,
    /// `|response * signal - y| / |y|`: how much of the data the answer does not explain.
    /// A large value means the data are not this response convolved with anything, or the
    /// regularization is too strong.
    pub residual: f64,
}

/// Undo a convolution: given `y = response * signal`, find `signal` by Tikhonov
/// regularization in the frequency domain (Tikhonov and Arsenin, Solutions of Ill-Posed
/// Problems, 1977):
///
/// `S = conj(H) Y / (|H|^2 + lambda max|H|^2)`
///
/// `lambda >= 0` is relative to the strongest frequency of the response; `1e-6` suits mild
/// noise. With `lambda = 0` a response that removes some frequency (`|H| < 1e-10 max|H|`)
/// is refused, because the answer there would be rounding noise divided by nearly zero.
pub fn deconvolve(y: &[f64], response: &[f64], lambda: f64) -> Result<Deconvolution, Error> {
    finite(y)?;
    finite(response)?;
    if !(lambda >= 0.0 && lambda.is_finite()) {
        return parameter("lambda must be zero or positive");
    }
    if response.len() > y.len() {
        return parameter("the response is longer than the data");
    }
    let n = y.len() - response.len() + 1;
    let len = good_length(y.len());
    let pad = |v: &[f64]| {
        let mut p: Vec<Complex> = v.iter().map(|&v| Complex::new(v, 0.0)).collect();
        p.resize(len, Complex::default());
        fft(&mut p);
        p
    };
    let (mut s, h) = (pad(y), pad(response));
    let largest = h.iter().fold(0.0f64, |a, v| a.max(v.norm_sqr()));
    if largest == 0.0 {
        return Err(Error::Undetermined("the response is zero".into()));
    }
    if lambda == 0.0 && h.iter().any(|v| v.norm_sqr() < 1e-20 * largest) {
        return Err(Error::Undetermined(
            "the response removes some frequencies entirely; set a regularization above zero"
                .into(),
        ));
    }
    for (s, h) in s.iter_mut().zip(&h) {
        *s = (h.conj() * *s).scale(1.0 / (h.norm_sqr() + lambda * largest));
    }
    ifft(&mut s);
    let signal: Vec<f64> = s[..n].iter().map(|v| v.re).collect();
    let back = convolve(&signal, response)?;
    let off: f64 = back.iter().zip(y).map(|(a, b)| (a - b) * (a - b)).sum();
    let norm: f64 = y.iter().map(|v| v * v).sum();
    Ok(Deconvolution {
        signal,
        residual: if norm > 0.0 { (off / norm).sqrt() } else { 0.0 },
    })
}

/// A correlation and the lag of each value, in samples.
#[derive(Clone, Debug)]
pub struct Correlation {
    pub lag: Vec<isize>,
    pub value: Vec<f64>,
}

/// Cross correlation `r[l] = sum_i a[i + l] b[i]` for every lag from `-(b.len()-1)` to
/// `a.len()-1` (`scipy.signal.correlate(a, b)`): a positive peak lag means `a` is delayed
/// against `b`.
///
/// With `normalize`, both means are subtracted and the result divided by
/// `sqrt(sum (a-ma)^2 sum (b-mb)^2)`, so that equal shapes reach 1 at lag zero.
pub fn correlate(a: &[f64], b: &[f64], normalize: bool) -> Result<Correlation, Error> {
    finite(a)?;
    finite(b)?;
    let centred = |v: &[f64]| {
        if normalize {
            detrend(v, Detrend::Mean)
        } else {
            v.to_vec()
        }
    };
    let (a, b) = (centred(a), centred(b));
    let reversed: Vec<f64> = b.iter().rev().copied().collect();
    let mut value = convolve(&a, &reversed)?;
    if normalize {
        let power = |v: &[f64]| v.iter().map(|v| v * v).sum::<f64>();
        let d = (power(&a) * power(&b)).sqrt();
        if d.is_nan() || d <= 0.0 {
            return Err(Error::Undetermined(
                "a constant signal has no correlation coefficient".into(),
            ));
        }
        value.iter_mut().for_each(|v| *v /= d);
    }
    let first = -(b.len() as isize - 1);
    Ok(Correlation {
        lag: (0..value.len()).map(|i| first + i as isize).collect(),
        value,
    })
}

/// Autocorrelation at lags `0..n`: [`correlate`] of a signal with itself.
pub fn autocorrelate(a: &[f64], normalize: bool) -> Result<Correlation, Error> {
    let mut r = correlate(a, a, normalize)?;
    r.lag.drain(..a.len() - 1);
    r.value.drain(..a.len() - 1);
    Ok(r)
}
