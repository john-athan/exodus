//! No input may make the engine panic: tiny, repeated, huge and missing values.

use exodus_signal::baseline::*;
use exodus_signal::calculus::{Reference, area, derivative, trapezoid};
use exodus_signal::interp::*;
use exodus_signal::peakfit::*;
use exodus_signal::peaks::*;
use exodus_signal::smooth::*;
use exodus_signal::spectrum::*;
use exodus_signal::{Curve, Duplicates, MISSING};

#[test]
fn nothing_panics() {
    let mut s = 12345u64;
    let mut r = move |m: u64| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        s % m
    };
    let pool = [
        0.0,
        -0.0,
        1.0,
        1.0,
        2.0,
        -3.0,
        1e300,
        -1e300,
        1e-300,
        MISSING,
        f64::NAN,
        f64::INFINITY,
        5.0,
    ];
    for round in 0..40_000 {
        let n = 1 + r(12) as usize;
        let wild = round % 4 == 0;
        let pick = |i: usize, r: &mut dyn FnMut(u64) -> u64| {
            if wild {
                pool[r(pool.len() as u64) as usize]
            } else {
                i as f64 + r(2) as f64 * 0.5
            }
        };
        let x: Vec<f64> = (0..n).map(|i| pick(i, &mut r)).collect();
        let y: Vec<f64> = (0..n)
            .map(|_| pool[r(if wild { 13 } else { 6 }) as usize])
            .collect();
        for d in [Duplicates::Refuse, Duplicates::Mean, Duplicates::Keep] {
            let Ok(c) = Curve::new(&x, &y, d) else {
                continue;
            };
            let w = 1 + 2 * r(4) as usize;
            let _ = derivative(&c);
            let _ = trapezoid(&c);
            let _ = area(&c, 1.0, 3.0, Reference::Chord);
            for m in [
                Method::Linear,
                Method::Monotone,
                Method::NaturalSpline,
                Method::Akima,
            ] {
                let _ = Interpolator::new(&c, m).map(|f| f.onto(&x));
            }
            let _ = savitzky_golay(&c, w, r(4) as usize, r(3) as usize);
            let _ = moving_average(&c, w);
            let _ = median_filter(&c, w);
            let _ = lowess(
                &c,
                Lowess {
                    delta: Some(r(3) as f64),
                    ..Lowess::default()
                },
            );
            let _ = spectrum(&c, Window::Hann, Detrend::Linear);
            let _ = filter(&c, Band::LowPass(0.2), Edge::Butterworth(2));
            let _ = polynomial(&c, r(3) as usize, 1e-3, 20);
            let _ = als(&c, 10.0, 0.1, 20);
            let _ = arpls(&c, 10.0, 1e-3, 20);
            let _ = rubber_band(&c);
            let _ = shirley(&c, 0.0, 9.0, 2, 1e-6, 20);
            let _ = tougaard(&c, 0.0, 9.0, EnergyAxis::Kinetic, TougaardScale::MatchEnd);
            let crit = Criteria {
                dips: r(2) == 0,
                min_distance: Some(2.0),
                min_width: Some(0.5),
                shoulders: Some(Shoulders {
                    window: 5,
                    sensitivity: 0.1,
                }),
                ..Criteria::default()
            };
            let _ = find_peaks(&c, crit, exodus_signal::peaks::Reference::Limits);
            if round % 20 == 0 {
                let shape = [
                    Shape::Gauss,
                    Shape::Lorentz,
                    Shape::Voigt,
                    Shape::PseudoVoigt,
                ][r(4) as usize];
                let o = PeakFitOptions {
                    baseline_degree: Some(r(2) as usize),
                    ..Default::default()
                };
                let _ = fit_peaks(&c, &[PeakSpec::at(shape, x[0])], &o);
            }
        }
        let _ = correlate(&x, &y, r(2) == 0);
        let _ = deconvolve(&x, &y[..1], 0.0);
    }
}
