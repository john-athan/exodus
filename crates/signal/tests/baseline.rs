//! Baselines and backgrounds.

mod reference;

use exodus_signal::baseline::*;
use exodus_signal::interp::Method;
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

fn curve(x: &[f64], y: &[f64]) -> Curve {
    Curve::new(x, y, Duplicates::Refuse).unwrap()
}

fn index(n: usize) -> Vec<f64> {
    (0..n).map(|i| i as f64).collect()
}

#[test]
fn asymmetric_least_squares_matches_pybaselines() {
    let c = curve(&index(60), BY);
    let a = als(&c, 1e3, 0.01, 60).unwrap();
    assert!(a.converged);
    close(&a.values, ASLS, 1e-9);
    let r = arpls(&c, 1e4, 1e-6, 200).unwrap();
    assert!(r.converged, "{r:?}");
    close(&r.values, ARPLS, 1e-7);
    assert!(!als(&c, 1e3, 0.01, 1).unwrap().converged);
}

#[test]
fn asymmetric_least_squares_on_uneven_x() {
    let x: Vec<f64> = (0..60).map(|i| i as f64 + 0.3 * (i as f64).sin()).collect();
    let a = als(&curve(&x, BY), 1e3, 0.01, 60).unwrap();
    close(&a.values, ALS_UNEVEN, 1e-9);
}

#[test]
fn a_line_is_its_own_baseline_at_any_stiffness() {
    let x = index(10_000);
    let y: Vec<f64> = x.iter().map(|x| 1e6 - 3.0 * x).collect();
    let c = curve(&x, &y);
    for lambda in [1e2, 1e9, 1e13] {
        close(&als(&c, lambda, 0.01, 20).unwrap().values, &y, 1e-12);
    }
    assert!(als(&c, 0.0, 0.01, 20).is_err());
    assert!(als(&c, 1e3, 1.0, 20).is_err());
}

#[test]
fn a_very_stiff_baseline_stays_accurate() {
    // With equal weights and a huge lambda the answer is the least squares line. Normal
    // equations lose most digits here.
    let n = 100_000;
    let x = index(n);
    let y: Vec<f64> = x.iter().map(|x| (x / n as f64 - 0.5).powi(2)).collect();
    let a = als(&curve(&x, &y), 1e22, 0.5, 2).unwrap();
    let mean = y.iter().sum::<f64>() / n as f64;
    for v in &a.values {
        assert!((v - mean).abs() < 1e-5, "{v} {mean}");
    }
}

#[test]
fn polynomial_baseline_matches_pybaselines() {
    let x = index(200);
    let truth: Vec<f64> = x.iter().map(|x| 3.0 + 0.02 * x - 5e-5 * x * x).collect();
    let y: Vec<f64> = x
        .iter()
        .zip(&truth)
        .map(|(x, b)| b + 10.0 * (-((x - 90.0) / 6.0).powi(2)).exp())
        .collect();
    // pybaselines Baseline(x).modpoly(y, poly_order=2, tol=1e-9, max_iter=2000,
    // mask_initial_peaks=False, use_original=False): 1105 passes. The method ends below the
    // true baseline under a peak this strong; that is its definition, not rounding.
    let b = polynomial(&curve(&x, &y), 2, 1e-9, 2000).unwrap();
    assert!(b.converged, "{} {}", b.iterations, b.change);
    assert_eq!(b.iterations, 1105);
    close(
        &[b.values[0], b.values[90], b.values[199]],
        &[2.412796530987969, 4.419310955403681, 4.113827996807114],
        1e-10,
    );
    assert!(!polynomial(&curve(&x, &y), 2, 1e-9, 2).unwrap().converged);
    // With no peak it is the plain polynomial fit, exact for a parabola.
    let b = polynomial(&curve(&x, &truth), 2, 1e-12, 50).unwrap();
    close(&b.values, &truth, 1e-11);
}

#[test]
fn anchor_points() {
    let c = curve(&index(6), &[9.0; 6]);
    let points = [(3.0, 3.0), (1.0, 1.0), (4.0, 3.0)];
    let b = anchors(&c, &points, Method::Linear, false).unwrap();
    assert_eq!(b, [MISSING, 1.0, 2.0, 3.0, 3.0, MISSING]);
    let b = anchors(&c, &points, Method::Linear, true).unwrap();
    assert_eq!(b, [0.0, 1.0, 2.0, 3.0, 3.0, 3.0]);
    let b = anchors(&c, &points, Method::NaturalSpline, false).unwrap();
    assert!(b[2] > 1.0 && b[2] < 3.5);
    assert!(anchors(&c, &points[..1], Method::Linear, false).is_err());
    assert_eq!(net_area(&c, &[1.0; 6]).unwrap(), 40.0);
}

#[test]
fn rubber_band_is_the_lower_hull() {
    let c = curve(&index(7), &[2.0, 5.0, 1.0, 4.0, 1.5, 6.0, 3.0]);
    assert_eq!(
        rubber_band(&c).unwrap(),
        [2.0, 1.5, 1.0, 1.25, 1.5, 2.25, 3.0]
    );
    let c = Curve::new(
        &[0.0, 0.0, 1.0, 1.0],
        &[3.0, 1.0, 2.0, 5.0],
        Duplicates::Keep,
    )
    .unwrap();
    assert_eq!(rubber_band(&c).unwrap(), [1.0, 1.0, 2.0, 2.0]);
}

#[test]
fn shirley_recovers_its_own_background() {
    // A peak on a step that is, by construction, a Shirley background.
    let x: Vec<f64> = (0..=400).map(|i| i as f64 * 0.05).collect();
    let peak: Vec<f64> = x
        .iter()
        .map(|x| 100.0 * (-((x - 10.0) / 1.2).powi(2)).exp())
        .collect();
    let mut sum = vec![0.0; x.len()];
    for i in 1..x.len() {
        sum[i] = sum[i - 1] + 0.5 * (x[i] - x[i - 1]) * (peak[i] + peak[i - 1]);
    }
    let truth: Vec<f64> = sum
        .iter()
        .map(|s| 5.0 + 20.0 * s / sum[x.len() - 1])
        .collect();
    let y: Vec<f64> = peak.iter().zip(&truth).map(|(p, b)| p + b).collect();
    let c = curve(&x, &y);
    let s = shirley(&c, 0.0, 20.0, 1, 1e-10, 100).unwrap();
    assert!(s.baseline.converged);
    assert_eq!(s.n_below, 0);
    close(&s.baseline.values, &truth, 1e-8);
    // The same on a reversed axis.
    let back: Vec<f64> = x.iter().map(|x| -x).collect();
    let r = shirley(&curve(&back, &y), -20.0, 0.0, 1, 1e-10, 100).unwrap();
    let mut got = r.baseline.values.clone();
    got.reverse();
    close(&got, &truth, 1e-8);
    let part = shirley(&c, 5.0, 15.0, 3, 1e-8, 100)
        .unwrap()
        .baseline
        .values;
    assert_eq!((part[0], part[400]), (MISSING, MISSING));
    assert!(
        !shirley(&c, 0.0, 20.0, 1, 1e-10, 1)
            .unwrap()
            .baseline
            .converged
    );
    let below: Vec<f64> = x.iter().map(|x| -(x - 10.0).powi(2)).collect();
    let flipped: Vec<f64> = below.iter().map(|v| -v).collect();
    assert!(matches!(
        shirley(&curve(&x, &flipped), 0.0, 20.0, 1, 1e-8, 50),
        Err(Error::Undetermined(_))
    ));
}

#[test]
fn tougaard_matches_the_sum_written_out() {
    let e = index(30);
    let c = curve(&e, J);
    let t = tougaard(
        &c,
        0.0,
        29.0,
        EnergyAxis::Binding,
        TougaardScale::Fixed(2866.0),
    )
    .unwrap();
    close(&t.values, TOUGAARD, 1e-13);
    // Kinetic energy is the mirror image.
    let back: Vec<f64> = e.iter().map(|e| -e).collect();
    let k = tougaard(
        &curve(&back, J),
        -29.0,
        0.0,
        EnergyAxis::Kinetic,
        TougaardScale::Fixed(2866.0),
    )
    .unwrap();
    let mut got = k.values.clone();
    got.reverse();
    close(&got, TOUGAARD, 1e-13);
    let m = tougaard(&c, 0.0, 29.0, EnergyAxis::Binding, TougaardScale::MatchEnd).unwrap();
    assert!((m.values[29] - J[29]).abs() < 1e-12);
}

#[test]
fn rubber_band_of_a_convex_curve_is_the_curve_and_quick() {
    let x = index(300_000);
    let y: Vec<f64> = x.iter().map(|x| (x - 150_000.0).powi(2)).collect();
    assert_eq!(rubber_band(&curve(&x, &y)).unwrap(), y);
}
