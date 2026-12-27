//! Smoothing filters.

mod reference;

use exodus_signal::smooth::{
    Lowess, lowess, median_filter, moving_average, percentile_filter, savitzky_golay,
};
use exodus_signal::{Curve, Duplicates, Error};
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
    Curve::new(x, y, Duplicates::Keep).unwrap()
}

fn even(n: usize, step: f64) -> Vec<f64> {
    (0..n).map(|i| i as f64 * step).collect()
}

#[test]
fn savitzky_golay_matches_scipy() {
    let c = curve(&even(40, 0.25), S);
    close(&savitzky_golay(&c, 9, 3, 0).unwrap(), SG, 1e-12);
    close(&savitzky_golay(&c, 9, 3, 1).unwrap(), SGD1, 1e-12);
    close(&savitzky_golay(&c, 9, 3, 2).unwrap(), SGD2, 1e-11);
}

#[test]
fn a_polynomial_of_the_window_degree_is_unchanged_even_on_uneven_x() {
    let p = |x: f64| 2.0 - x + 0.5 * x * x - 0.1 * x * x * x;
    let slope = |x: f64| -1.0 + x - 0.3 * x * x;
    let uneven: Vec<f64> = (0..50)
        .map(|i| i as f64 * 0.2 + 0.07 * (i as f64).sin())
        .collect();
    for x in [even(50, 0.2), uneven] {
        let y: Vec<f64> = x.iter().map(|&x| p(x)).collect();
        let c = curve(&x, &y);
        close(&savitzky_golay(&c, 11, 3, 0).unwrap(), &y, 1e-11);
        let d: Vec<f64> = x.iter().map(|&x| slope(x)).collect();
        close(&savitzky_golay(&c, 11, 3, 1).unwrap(), &d, 1e-10);
    }
}

#[test]
fn savitzky_golay_refuses() {
    let c = curve(&even(10, 1.0), &[0.0; 10]);
    assert!(savitzky_golay(&c, 4, 2, 0).is_err(), "even window");
    assert!(
        savitzky_golay(&c, 11, 2, 0).is_err(),
        "longer than the data"
    );
    assert!(savitzky_golay(&c, 5, 5, 0).is_err(), "order");
    assert!(savitzky_golay(&c, 5, 2, 3).is_err(), "derivative");
    let same = curve(&[1.0; 5], &[0.0; 5]);
    assert!(matches!(
        savitzky_golay(&same, 5, 2, 0),
        Err(Error::Undetermined(_))
    ));
}

#[test]
fn moving_average_keeps_a_line_and_is_linear() {
    let y: Vec<f64> = (0..20).map(|i| 1e12 + 3.0 * i as f64).collect();
    let c = curve(&even(20, 1.0), &y);
    close(&moving_average(&c, 7).unwrap(), &y, 1e-15);
    let c = curve(&even(5, 1.0), &[0.0, 3.0, 0.0, 6.0, 0.0]);
    assert_eq!(moving_average(&c, 5).unwrap(), [0.0, 1.0, 1.8, 2.0, 0.0]);
    assert_eq!(moving_average(&c, 1).unwrap(), c.y());
}

#[test]
fn median_and_percentile() {
    let c = curve(&even(40, 0.25), S);
    assert_eq!(median_filter(&c, 5).unwrap(), MED);
    let c = curve(&even(5, 1.0), &[5.0, 1.0, 9.0, 3.0, 7.0]);
    assert_eq!(
        percentile_filter(&c, 3, 0.0).unwrap(),
        [1.0, 1.0, 1.0, 3.0, 3.0]
    );
    assert_eq!(
        percentile_filter(&c, 3, 100.0).unwrap(),
        [5.0, 9.0, 9.0, 9.0, 7.0]
    );
    assert_eq!(percentile_filter(&c, 3, 25.0).unwrap()[1], 3.0);
    assert!(percentile_filter(&c, 3, 101.0).is_err());
    // A window longer than half the data still mirrors inside the data.
    assert_eq!(median_filter(&c, 5).unwrap(), [5.0, 5.0, 5.0, 7.0, 7.0]);
}

#[test]
fn lowess_matches_statsmodels() {
    let c = curve(LX, LY);
    for (iterations, delta, want) in [(0, 0.0, LOW0), (3, 0.0, LOW3), (2, 0.6, LOWD)] {
        let o = Lowess {
            fraction: 0.4,
            iterations,
            delta: Some(delta),
        };
        close(&lowess(&c, o).unwrap(), want, 1e-10);
    }
    assert!(
        lowess(
            &c,
            Lowess {
                fraction: 0.0,
                ..Lowess::default()
            }
        )
        .is_err()
    );
}

#[test]
fn lowess_with_repeated_x() {
    let c = curve(
        &[0.0, 0.0, 1.0, 1.0, 2.0, 2.0],
        &[0.0, 2.0, 2.0, 4.0, 4.0, 6.0],
    );
    let o = Lowess {
        fraction: 1.0,
        iterations: 0,
        delta: None,
    };
    let f = lowess(&c, o).unwrap();
    assert_eq!(f[0], f[1]);
    assert!((f[2] - 3.0).abs() < 1e-12, "{f:?}");
}
