//! Times on a million points: `cargo run --release -p exodus-signal --example bench`.

use std::time::Instant;

use exodus_signal::baseline::{als, arpls, rubber_band};
use exodus_signal::fft::fft_real;
use exodus_signal::peaks::{Criteria, Reference, find_peaks};
use exodus_signal::smooth::{Lowess, lowess, median_filter, moving_average, savitzky_golay};
use exodus_signal::spectrum::{Band, Detrend, Edge, Window, filter, spectrum};
use exodus_signal::{Curve, Duplicates};

fn time<T>(name: &str, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let out = std::hint::black_box(f());
    println!("{:9.1} ms  {name}", t.elapsed().as_secs_f64() * 1e3);
    out
}

fn main() {
    let n = 1_000_000;
    let x: Vec<f64> = (0..n).map(|i| i as f64 * 1e-3).collect();
    let y: Vec<f64> = x
        .iter()
        .enumerate()
        .map(|(i, &x)| {
            let peak = 20.0 * (-((x % 97.0 - 40.0) / 3.0).powi(2)).exp();
            5.0 + 1e-3 * x + peak + ((i * 7919) % 101) as f64 / 101.0
        })
        .collect();
    let uneven: Vec<f64> = x
        .iter()
        .enumerate()
        .map(|(i, x)| x + 3e-4 * (i as f64).sin())
        .collect();
    let c = time("build a curve", || {
        Curve::new(&x, &y, Duplicates::Refuse).unwrap()
    });
    let u = Curve::new(&uneven, &y, Duplicates::Refuse).unwrap();
    time("Savitzky-Golay 21/3, even X", || {
        savitzky_golay(&c, 21, 3, 0).unwrap()
    });
    time("Savitzky-Golay 21/3, uneven X", || {
        savitzky_golay(&u, 21, 3, 0).unwrap()
    });
    time("moving average 101", || moving_average(&c, 101).unwrap());
    time("median 101", || median_filter(&c, 101).unwrap());
    time("LOWESS 0.1, 3 passes, default delta", || {
        lowess(
            &c,
            Lowess {
                fraction: 0.1,
                ..Lowess::default()
            },
        )
        .unwrap()
    });
    time("FFT 1 000 000 (mixed radix)", || fft_real(&y));
    time("FFT 999 983 (prime, Bluestein)", || fft_real(&y[..999_983]));
    time("spectrum, Hann", || {
        spectrum(&c, Window::Hann, Detrend::Mean).unwrap()
    });
    time("FFT low pass", || {
        filter(&c, Band::LowPass(5.0), Edge::Butterworth(4)).unwrap()
    });
    let a = time("ALS lambda 1e7, p 0.01", || als(&c, 1e7, 0.01, 50).unwrap());
    println!(
        "             {} passes, converged {}",
        a.iterations, a.converged
    );
    let a = time("arPLS lambda 1e7", || arpls(&c, 1e7, 1e-3, 100).unwrap());
    println!(
        "             {} passes, converged {}",
        a.iterations, a.converged
    );
    time("rubber band", || rubber_band(&c).unwrap());
    let p = time("find all peaks (noisy)", || {
        find_peaks(&c, Criteria::default(), Reference::Zero).unwrap()
    });
    println!("             {} peaks", p.len());
}
