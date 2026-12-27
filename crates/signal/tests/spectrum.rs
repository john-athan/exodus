//! Fourier transform, spectra, filters, convolution, correlation.

mod reference;

use std::f64::consts::PI;

use exodus_signal::fft::{Complex, fft, ifft};
use exodus_signal::spectrum::*;
use exodus_signal::{Curve, Duplicates, Error, MISSING};
use reference::*;

fn close(a: &[f64], b: &[f64], tol: f64) {
    assert_eq!(a.len(), b.len());
    for (i, (a, b)) in a.iter().zip(b).enumerate() {
        assert!(
            (a - b).abs() <= tol * b.abs().max(1.0),
            "value {i}: {a} != {b}"
        );
    }
}

fn signal(n: usize) -> Vec<f64> {
    (0..n)
        .map(|i| (i as f64 * 0.7).sin() + ((i * i) % 17) as f64 / 17.0)
        .collect()
}

fn curve(y: &[f64], step: f64) -> Curve {
    let x: Vec<f64> = (0..y.len()).map(|i| i as f64 * step).collect();
    Curve::new(&x, y, Duplicates::Refuse).unwrap()
}

#[test]
fn transform_of_every_kind_of_length() {
    // Powers, mixed radices, primes (Bluestein) and large prime factors.
    for n in [
        1,
        2,
        3,
        4,
        5,
        8,
        12,
        13,
        17,
        26,
        97,
        120,
        169,
        210,
        251,
        1009,
        1024,
        2 * 331,
    ] {
        let y = signal(n);
        let mut got: Vec<Complex> = y.iter().map(|&v| Complex::new(v, -0.5 * v)).collect();
        let original = got.clone();
        fft(&mut got);
        for (k, g) in got.iter().enumerate() {
            let mut want = Complex::default();
            for (j, v) in original.iter().enumerate() {
                want = want + *v * Complex::cis(-2.0 * PI * ((j * k) % n) as f64 / n as f64);
            }
            assert!((*g - want).abs() < 1e-10 * n as f64, "n={n} k={k}");
        }
        ifft(&mut got);
        for (a, b) in got.iter().zip(&original) {
            assert!((*a - *b).abs() < 1e-12, "n={n}");
        }
    }
}

#[test]
fn transform_matches_numpy() {
    let mut d: Vec<Complex> = S[..17].iter().map(|&v| Complex::new(v, 0.0)).collect();
    fft(&mut d);
    close(&d.iter().map(|c| c.re).collect::<Vec<_>>(), FFT17RE, 1e-13);
    close(&d.iter().map(|c| c.im).collect::<Vec<_>>(), FFT17IM, 1e-13);
}

#[test]
fn windows_and_density_match_scipy() {
    for (w, want) in [
        (Window::Hann, WIN_HANN),
        (Window::Hamming, WIN_HAMMING),
        (Window::Blackman, WIN_BLACKMAN),
        (Window::BlackmanHarris, WIN_BLACKMANHARRIS),
        (Window::FlatTop, WIN_FLATTOP),
    ] {
        close(&w.values(7), want, 1e-12);
    }
    let s = spectrum(&curve(&S[..12], 0.25), Window::Hann, Detrend::None).unwrap();
    close(&s.psd, PSD, 1e-13);
    assert_eq!(s.fs, 4.0);
}

#[test]
fn parseval_and_amplitude() {
    for n in [64, 101] {
        let y = signal(n);
        let s = spectrum(&curve(&y, 0.1), Window::Rectangular, Detrend::None).unwrap();
        let power: f64 = s.psd.iter().sum::<f64>() * s.df;
        let mean_square = y.iter().map(|v| v * v).sum::<f64>() / n as f64;
        assert!((power - mean_square).abs() < 1e-12 * mean_square);
    }
    // 2.5 cos at bin 5 with a phase of 0.4, on an offset of 1.5.
    let y: Vec<f64> = (0..100)
        .map(|i| 1.5 + 2.5 * (2.0 * PI * 5.0 * i as f64 / 100.0 + 0.4).cos())
        .collect();
    for w in [Window::Rectangular, Window::Hann, Window::FlatTop] {
        let s = spectrum(&curve(&y, 0.01), w, Detrend::None).unwrap();
        assert!((s.frequency[5] - 5.0).abs() < 1e-12);
        assert!(
            (s.amplitude[5] - 2.5).abs() < 1e-6,
            "{w:?} {}",
            s.amplitude[5]
        );
        assert!((s.phase[5] - 0.4).abs() < 1e-6);
    }
    let s = spectrum(&curve(&y, 0.01), Window::Rectangular, Detrend::None).unwrap();
    assert!((s.amplitude[0] - 1.5).abs() < 1e-12);
    assert_eq!(s.phase[20], MISSING);
    let s = spectrum(&curve(&y, 0.01), Window::Rectangular, Detrend::Mean).unwrap();
    assert!(s.amplitude[0] < 1e-12);
}

#[test]
fn uneven_x_is_refused_with_the_place() {
    let c = Curve::new(&[0.0, 1.0, 2.0, 4.0, 5.0], &[0.0; 5], Duplicates::Refuse).unwrap();
    match spectrum(&c, Window::Hann, Detrend::None) {
        Err(Error::Uneven { row, step, .. }) => assert_eq!((row, step), (3, 2.0)),
        other => panic!("{other:?}"),
    }
    assert!(filter(&c, Band::LowPass(0.1), Edge::Sharp).is_err());
}

#[test]
fn filters_separate_two_tones() {
    let n = 2000;
    let tone = |f: f64| -> Vec<f64> {
        (0..n)
            .map(|i| (2.0 * PI * f * i as f64 * 0.001).sin())
            .collect()
    };
    let (slow, fast) = (tone(3.0), tone(80.0));
    let both: Vec<f64> = slow.iter().zip(&fast).map(|(a, b)| a + b).collect();
    let c = curve(&both, 0.001);
    let middle = 200..n - 200;
    for (band, want) in [
        (Band::LowPass(20.0), &slow),
        (Band::HighPass(20.0), &fast),
        (Band::BandPass(40.0, 120.0), &fast),
        (Band::BandStop(40.0, 120.0), &slow),
    ] {
        for edge in [Edge::Sharp, Edge::Butterworth(8)] {
            let got = filter(&c, band, edge).unwrap();
            for i in middle.clone() {
                assert!((got[i] - want[i]).abs() < 0.02, "{band:?} {edge:?} {i}");
            }
        }
    }
    // A straight line passes a low pass unchanged, ends included.
    let line: Vec<f64> = (0..n).map(|i| 4.0 + 0.002 * i as f64).collect();
    let got = filter(
        &curve(&line, 0.001),
        Band::LowPass(20.0),
        Edge::Butterworth(2),
    )
    .unwrap();
    close(&got, &line, 2e-3);
    assert!(filter(&c, Band::LowPass(600.0), Edge::Sharp).is_err());
    assert!(filter(&c, Band::BandPass(30.0, 20.0), Edge::Sharp).is_err());
}

#[test]
fn convolution_deconvolution_correlation() {
    assert_eq!(
        convolve(&[1.0, 2.0], &[1.0, 0.0, -1.0]).unwrap(),
        [1.0, 2.0, -1.0, -2.0]
    );
    assert!(convolve(&[1.0, MISSING], &[1.0]).is_err());
    // The Fourier path agrees with the direct sum.
    let (a, b) = (signal(300), signal(97));
    let fast = convolve(&a, &b).unwrap();
    let k = 150;
    let direct: f64 = (0..b.len()).map(|j| a[k - j] * b[j]).sum();
    assert!((fast[k] - direct).abs() < 1e-11);

    let h = [1.0, 0.6, 0.2];
    let y = convolve(&a, &h).unwrap();
    let back = deconvolve(&y, &h, 0.0).unwrap();
    close(&back.signal, &a, 1e-10);
    assert!(back.residual < 1e-12);
    let rough = deconvolve(&y, &h, 0.1).unwrap();
    assert!(rough.residual > 0.01);
    // [1, 1] removes the Nyquist frequency.
    let y = convolve(&a[..63], &[1.0, 1.0]).unwrap();
    assert!(deconvolve(&y, &[1.0, 1.0], 0.0).is_err());
    // Regularized, it answers, and the residual says that the answer explains the data badly.
    assert!(deconvolve(&y, &[1.0, 1.0], 1e-9).unwrap().residual > 1e-4);
    assert!(deconvolve(&y, &[0.0], 0.1).is_err());

    let r = correlate(&S[..6], &S[10..14], false).unwrap();
    close(&r.value, CORR, 1e-13);
    assert_eq!((r.lag[0], r.lag[8]), (-3, 5));
    let shifted: Vec<f64> = (0..200)
        .map(|i| (-((i as f64 - 90.0) / 5.0).powi(2)).exp())
        .collect();
    let base: Vec<f64> = (0..200)
        .map(|i| (-((i as f64 - 80.0) / 5.0).powi(2)).exp())
        .collect();
    let r = correlate(&shifted, &base, true).unwrap();
    let best = (0..r.value.len())
        .max_by(|&a, &b| r.value[a].total_cmp(&r.value[b]))
        .unwrap();
    assert_eq!(r.lag[best], 10);
    let auto = autocorrelate(&a, true).unwrap();
    assert_eq!(auto.lag[0], 0);
    assert!((auto.value[0] - 1.0).abs() < 1e-12);
    assert!(correlate(&[1.0, 1.0], &[1.0, 2.0], true).is_err());
}
