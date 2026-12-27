//! Curve input rules, derivative, integral, interpolation, curve arithmetic.

mod reference;

use exodus_signal::calculus::{Reference, area, cumulative, derivative, trapezoid};
use exodus_signal::curves::{Normalization, Operation, average, combine, common_grid, normalize};
use exodus_signal::interp::{Interpolator, Method};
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

#[test]
fn input_rules() {
    let x = [3.0, 1.0, MISSING, 2.0, 1.0, 4.0];
    let y = [30.0, 10.0, 5.0, f64::NAN, 14.0, 40.0];
    assert_eq!(
        Curve::new(&x, &y, Duplicates::Refuse).unwrap_err(),
        Error::Duplicate { x: 1.0, row: 4 }
    );
    let c = Curve::new(&x, &y, Duplicates::Mean).unwrap();
    assert_eq!(c.x(), [1.0, 3.0, 4.0]);
    assert_eq!(c.y(), [12.0, 30.0, 40.0]);
    assert_eq!(
        (c.n_missing(), c.n_merged(), c.was_unsorted()),
        (2, 1, true)
    );
    assert_eq!(
        c.scatter(&[1.0, 2.0, 3.0]),
        [2.0, 1.0, MISSING, MISSING, 1.0, 3.0]
    );
    let kept = Curve::new(&x, &y, Duplicates::Keep).unwrap();
    assert_eq!(kept.len(), 4);
    assert!(matches!(derivative(&kept), Err(Error::Duplicate { .. })));
    assert!(Curve::new(&[1.0], &[], Duplicates::Keep).is_err());
    assert!(Curve::new(&[MISSING], &[1.0], Duplicates::Keep).is_err());
    assert_eq!(
        curve(&[0.0, 0.1, 0.2, 0.3], &[0.0; 4]).step(),
        Some(0.3 / 3.0)
    );
    assert_eq!(curve(&[0.0, 1.0, 3.0], &[0.0; 3]).step(), None);
}

#[test]
fn derivative_matches_numpy_and_is_exact_for_a_parabola() {
    close(&derivative(&curve(X, Y)).unwrap(), GRAD, 1e-13);
    let x = [0.0, 0.3, 1.0, 1.1, 4.0];
    let y: Vec<f64> = x.iter().map(|x| 3.0 * x * x - 2.0 * x + 1e9).collect();
    let want: Vec<f64> = x.iter().map(|x| 6.0 * x - 2.0).collect();
    close(
        &derivative(&curve(&x, &y)).unwrap()[1..4],
        &want[1..4],
        1e-6,
    );
}

#[test]
fn integrals() {
    let c = curve(&[0.0, 1.0, 3.0, 4.0], &[0.0, 2.0, -2.0, 0.0]);
    assert_eq!(cumulative(&c), [0.0, 1.0, 1.0, 0.0]);
    assert_eq!(trapezoid(&c), 0.0);
    let a = area(&c, 0.0, 4.0, Reference::Zero).unwrap();
    assert_eq!(
        (a.signed, a.absolute, a.positive, a.negative),
        (0.0, 4.0, 2.0, 2.0)
    );
    // Ends between points are interpolated: y(0.5) = 1, y(1.5) = 1.
    let a = area(&c, 0.5, 1.5, Reference::Zero).unwrap();
    assert!((a.signed - 1.5).abs() < 1e-15);
    let a = area(&c, 0.5, 1.5, Reference::Chord).unwrap();
    assert!((a.signed - 0.5).abs() < 1e-15);
    // A range inside one segment.
    let a = area(&c, 1.5, 2.5, Reference::Zero).unwrap();
    assert!((a.signed, a.absolute) == (0.0, 0.5), "{a:?}");
    assert!(matches!(
        area(&c, -1.0, 2.0, Reference::Zero),
        Err(Error::Outside { .. })
    ));
    assert!(area(&c, 2.0, 1.0, Reference::Zero).is_err());
}

#[test]
fn interpolation_matches_scipy() {
    let c = curve(X, Y);
    for (method, want) in [
        (Method::Monotone, PCHIP),
        (Method::NaturalSpline, SPLINE),
        (Method::Akima, AKIMA),
    ] {
        let f = Interpolator::new(&c, method).unwrap();
        close(&f.onto(G), want, 1e-13);
        // Through the points, and no further.
        close(&f.onto(X), Y, 1e-13);
        assert_eq!(f.eval(-0.001), None);
        assert_eq!(f.eval(9.001), None);
        assert_eq!(f.onto(&[10.0]), [MISSING]);
    }
    let f = Interpolator::new(&c, Method::Linear).unwrap();
    assert_eq!(f.eval(0.25), Some(1.5));
    let two = curve(&[0.0, 2.0], &[1.0, 3.0]);
    for m in [Method::Monotone, Method::NaturalSpline, Method::Akima] {
        assert_eq!(Interpolator::new(&two, m).unwrap().eval(1.0), Some(2.0));
    }
}

#[test]
fn curve_arithmetic() {
    let a = curve(&[0.0, 1.0, 2.0, 3.0], &[10.0, 11.0, 12.0, 13.0]);
    let b = curve(&[0.5, 2.5], &[1.0, 5.0]);
    let s = combine(&a, &b, Operation::Subtract, Method::Linear).unwrap();
    assert_eq!(s.y, [MISSING, 9.0, 8.0, MISSING]);
    assert_eq!((s.n_outside, s.n_zero_divisor), (2, 0));
    let z = curve(&[0.0, 1.0, 3.0], &[1.0, 0.0, 2.0]);
    let d = combine(&a, &z, Operation::Divide, Method::Linear).unwrap();
    assert_eq!(d.y, [10.0, MISSING, 12.0, 6.5]);
    assert_eq!(d.n_zero_divisor, 1);
    let far = curve(&[7.0, 8.0], &[1.0, 1.0]);
    assert!(combine(&a, &far, Operation::Add, Method::Linear).is_err());
    assert!(common_grid(&[a.clone(), far]).is_err());
    let grid = common_grid(&[a.clone(), b.clone()]).unwrap();
    assert_eq!(grid, [0.5, 1.5, 2.5]);

    let c = curve(&[0.0, 1.0, 2.0], &[12.0, 13.0, 14.0]);
    let all = average(
        &[a.clone(), c.clone()],
        &[0.0, 2.0, 3.0],
        Method::Linear,
        true,
    )
    .unwrap();
    assert_eq!(all.mean, [11.0, 13.0, MISSING]);
    assert_eq!(all.n, [2, 2, 1]);
    assert!((all.sd[0] - 2.0f64.sqrt()).abs() < 1e-15);
    assert!((all.se[0] - 1.0).abs() < 1e-15);
    let any = average(&[a, c], &[3.0], Method::Linear, false).unwrap();
    assert_eq!((any.mean[0], any.sd[0]), (13.0, MISSING));
}

#[test]
fn normalization() {
    let c = curve(&[0.0, 1.0, 2.0], &[2.0, 4.0, 6.0]);
    assert_eq!(
        normalize(&c, Normalization::Maximum).unwrap(),
        [1.0 / 3.0, 2.0 / 3.0, 1.0]
    );
    assert_eq!(
        normalize(&c, Normalization::Range).unwrap(),
        [0.0, 0.5, 1.0]
    );
    assert_eq!(
        normalize(&c, Normalization::Area).unwrap(),
        [0.25, 0.5, 0.75]
    );
    assert_eq!(
        normalize(&c, Normalization::ValueAt(0.5)).unwrap(),
        [2.0 / 3.0, 4.0 / 3.0, 2.0]
    );
    assert_eq!(
        normalize(&c, Normalization::ZScore).unwrap(),
        [-1.0, 0.0, 1.0]
    );
    assert!(normalize(&c, Normalization::ValueAt(5.0)).is_err());
    let flat = curve(&[0.0, 1.0], &[0.0, 0.0]);
    for how in [
        Normalization::Maximum,
        Normalization::Range,
        Normalization::Area,
        Normalization::ZScore,
    ] {
        assert!(normalize(&flat, how).is_err(), "{how:?}");
    }
}
