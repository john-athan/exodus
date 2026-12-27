//! Line shapes and multi peak fitting.

mod reference;

use exodus_signal::peakfit::*;
use exodus_signal::shapes::{gauss, lorentz, voigt, voigt_fwhm};
use exodus_signal::{Curve, Duplicates};
use reference::*;

fn curve(x: &[f64], y: &[f64]) -> Curve {
    Curve::new(x, y, Duplicates::Keep).unwrap()
}

#[test]
fn voigt_matches_scipy() {
    for &[x, g, l, want] in VOIGT {
        let got = voigt(x, g, l).0;
        assert!(
            (got - want).abs() < 1e-13 * want.max(1.0),
            "{x} {g} {l}: {got} {want}"
        );
        assert!(
            (got - want).abs() < 1e-9 * want,
            "relative: {x} {g} {l}: {got} {want}"
        );
    }
    // The limits.
    assert!((voigt(0.7, 1.3, 0.0).0 - gauss(0.7, 1.3).0).abs() < 1e-14);
    assert!((voigt(0.7, 1e-7, 1.3).0 - lorentz(0.7, 1.3).0).abs() < 1e-7);
    assert!((voigt_fwhm(1.3, 0.0).0 - 1.3).abs() < 1e-12);
    assert!((voigt_fwhm(1e-6, 1.3).0 - 1.3).abs() < 1e-6);
    // Olivero and Longbothum within their stated 0.02 %.
    let f = voigt_fwhm(1.0, 0.7).0;
    let approx = 0.5346 * 0.7 + (0.2166f64 * 0.49 + 1.0).sqrt();
    assert!((f - approx).abs() < 3e-4 * f);
}

#[test]
fn derivatives_of_the_shapes() {
    let h = 1e-6;
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-7 * a.abs().max(1.0), "{a} {b}");
    // The last places lie on the asymptotic branch.
    for (d, g, l) in [
        (0.3, 1.0, 0.5),
        (-2.0, 0.4, 1.5),
        (0.0, 1.0, 0.0),
        (50.0, 1.0, 1.0),
        (0.4, 0.01, 1.0),
    ] {
        let v = voigt(d, g, l);
        near(
            v.1,
            (voigt(d + h, g, l).0 - voigt(d - h, g, l).0) / (2.0 * h),
        );
        near(
            v.2,
            (voigt(d, g + h, l).0 - voigt(d, g - h, l).0) / (2.0 * h),
        );
        let by_l = if l > 0.0 {
            (voigt(d, g, l + h).0 - voigt(d, g, l - h).0) / (2.0 * h)
        } else {
            // One sided, second order: the width cannot go below zero.
            (4.0 * voigt(d, g, h).0 - voigt(d, g, 2.0 * h).0 - 3.0 * voigt(d, g, 0.0).0) / (2.0 * h)
        };
        near(v.3, by_l);
        for f in [gauss, lorentz] {
            let v = f(d, g.max(0.5));
            near(
                v.1,
                (f(d + h, g.max(0.5)).0 - f(d - h, g.max(0.5)).0) / (2.0 * h),
            );
            near(
                v.2,
                (f(d, g.max(0.5) + h).0 - f(d, g.max(0.5) - h).0) / (2.0 * h),
            );
        }
    }
    let f = voigt_fwhm(1.0, 0.7);
    near(
        f.1,
        (voigt_fwhm(1.0 + h, 0.7).0 - voigt_fwhm(1.0 - h, 0.7).0) / (2.0 * h),
    );
    near(
        f.2,
        (voigt_fwhm(1.0, 0.7 + h).0 - voigt_fwhm(1.0, 0.7 - h).0) / (2.0 * h),
    );
}

fn reference_fit() -> (Curve, PeakFit) {
    let x: Vec<f64> = (0..81).map(|i| i as f64 * 0.25).collect();
    let c = curve(&x, PY);
    let specs = [
        PeakSpec::at(Shape::Voigt, 8.2),
        PeakSpec::at(Shape::PseudoVoigt, 11.2),
    ];
    let o = PeakFitOptions {
        baseline_degree: Some(1),
        ..PeakFitOptions::default()
    };
    let f = fit_peaks(&c, &specs, &o).unwrap();
    (c, f)
}

#[test]
fn a_voigt_and_a_pseudo_voigt_on_a_line_match_scipy() {
    let (c, f) = reference_fit();
    assert!(f.converged, "{:?} {:?}", f.termination, f.warnings);
    let (a, b) = (&f.peaks[0], &f.peaks[1]);
    // SciPy's order: b0 b1 a1 c1 g1 l1 a2 c2 w2 e2, with x_ref = 10 as here.
    let got = [
        f.baseline[0],
        f.baseline[1],
        a.area,
        a.center,
        a.fwhm_gauss.unwrap(),
        a.fwhm_lorentz.unwrap(),
        b.area,
        b.center,
        b.fwhm,
        b.eta.unwrap(),
    ];
    for (i, v) in got.iter().enumerate() {
        let (want, error) = (POPT[i], PERR[i]);
        assert!(
            (v.value - want).abs() < 1e-5 * error,
            "{i}: {} {want}",
            v.value
        );
        assert!(
            (v.error.unwrap() - error).abs() < 1e-5 * error,
            "{i}: {:?} {error}",
            v.error
        );
    }
    // Derived values agree with the model.
    assert!((a.height.value - f.peak_at(0, a.center.value)).abs() < 1e-12);
    assert!(a.height.error.unwrap() > 0.0 && a.fwhm.error.unwrap() > 0.0);
    for (i, &x) in c.x().iter().enumerate() {
        let sum = f.baseline_at(x) + f.peak_at(0, x) + f.peak_at(1, x);
        assert!((sum - f.fitted[i]).abs() < 1e-9);
    }
}

#[test]
fn shared_fixed_and_bounded() {
    let x: Vec<f64> = (0..201).map(|i| i as f64 * 0.1).collect();
    let y: Vec<f64> = x
        .iter()
        .enumerate()
        .map(|(i, &x)| {
            0.5 + 6.0 * gauss(x - 7.0, 1.2).0
                + 3.0 * gauss(x - 9.0, 1.2).0
                + 0.002 * (i as f64 * 2.3).sin()
        })
        .collect();
    let c = curve(&x, &y);
    let o = PeakFitOptions {
        baseline_degree: Some(0),
        ..PeakFitOptions::default()
    };
    let mut specs = [
        PeakSpec::at(Shape::Gauss, 6.8),
        PeakSpec::at(Shape::Gauss, 9.3),
    ];
    specs[1].width = Setting::SharedWith(0);
    let f = fit_peaks(&c, &specs, &o).unwrap();
    assert!(f.converged);
    assert_eq!(f.peaks[0].fwhm, f.peaks[1].fwhm);
    assert!((f.peaks[0].area.value - 6.0).abs() < 0.01);
    assert!((f.peaks[1].fwhm.value - 1.2).abs() < 0.01);
    assert_eq!(f.report.n_fitted, 6);

    specs[1].width = Setting::Fixed(1.2);
    specs[1].center = Setting::Fixed(9.0);
    let f = fit_peaks(&c, &specs, &o).unwrap();
    assert_eq!(f.peaks[1].fwhm.error, Some(0.0));
    assert_eq!(f.peaks[1].center.error, Some(0.0));

    specs[0].width = Setting::bounded(2.0, 1.5, 3.0);
    let f = fit_peaks(&c, &specs, &o).unwrap();
    assert_eq!(f.peaks[0].fwhm.error, None);
    assert!(
        f.warnings.iter().any(|w| w.contains("bound")),
        "{:?}",
        f.warnings
    );

    specs[0].width = Setting::SharedWith(1);
    assert!(
        fit_peaks(&c, &specs, &o).is_err(),
        "shares with a later peak"
    );
    assert!(fit_peaks(&c, &[], &o).is_err());
    let mut lost = PeakSpec::at(Shape::Lorentz, 1.0);
    lost.center = Setting::AUTO;
    assert!(fit_peaks(&c, &[lost], &o).is_err());
}

#[test]
fn an_unconverged_fit_carries_no_errors() {
    let x: Vec<f64> = (0..101).map(|i| i as f64 * 0.1).collect();
    let y: Vec<f64> = x
        .iter()
        .map(|&x| lorentz(x - 5.0, 1.0).0 + 0.01 * (7.0 * x).sin())
        .collect();
    let mut o = PeakFitOptions::default();
    o.settings.max_iterations = 1;
    let f = fit_peaks(&curve(&x, &y), &[PeakSpec::at(Shape::Lorentz, 3.5)], &o).unwrap();
    assert!(!f.converged);
    assert_eq!(f.peaks[0].area.error, None);
    assert!(f.warnings[0].contains("did not converge"));
}

#[test]
fn exact_data_give_values_without_errors() {
    let x: Vec<f64> = (0..101).map(|i| i as f64 * 0.1).collect();
    let y: Vec<f64> = x.iter().map(|&x| 4.0 * lorentz(x - 5.0, 1.0).0).collect();
    let f = fit_peaks(
        &curve(&x, &y),
        &[PeakSpec::at(Shape::Lorentz, 4.6)],
        &PeakFitOptions::default(),
    )
    .unwrap();
    assert!(f.converged);
    assert!((f.peaks[0].area.value - 4.0).abs() < 1e-10);
    assert_eq!(f.peaks[0].area.error, None);
    assert!(f.warnings.iter().any(|w| w.contains("exact")));
}

#[test]
fn dips_and_bad_starts() {
    let x: Vec<f64> = (0..201).map(|i| i as f64 * 0.1).collect();
    let y: Vec<f64> = x
        .iter()
        .map(|&x| 10.0 - 4.0 * gauss(x - 12.0, 2.0).0 + 0.001 * (5.0 * x).sin())
        .collect();
    let c = curve(&x, &y);
    let o = PeakFitOptions {
        baseline_degree: Some(0),
        ..PeakFitOptions::default()
    };
    let f = fit_peaks(&c, &[PeakSpec::at(Shape::Gauss, 11.5)], &o).unwrap();
    assert!(f.converged);
    assert!(
        (f.peaks[0].area.value + 4.0).abs() < 0.01,
        "{:?}",
        f.peaks[0].area
    );
    let e = fit_peaks(&c, &[PeakSpec::at(Shape::Gauss, 40.0)], &o).unwrap_err();
    assert!(e.to_string().contains("starting centre"), "{e}");
}

#[test]
fn error_values_follow_their_rows() {
    let x: Vec<f64> = (0..101).map(|i| i as f64 * 0.1).collect();
    let y: Vec<f64> = x
        .iter()
        .map(|&x| 4.0 * gauss(x - 5.0, 1.0).0 + 0.05 * (7.0 * x).sin())
        .collect();
    let sigma: Vec<f64> = x.iter().map(|x| 0.01 + 0.02 * x).collect();
    let run = |x: &[f64], y: &[f64], sigma: Vec<f64>| {
        let o = PeakFitOptions {
            weights: Weights::SigmaByRow(sigma),
            ..PeakFitOptions::default()
        };
        fit_peaks(&curve(x, y), &[PeakSpec::at(Shape::Gauss, 4.8)], &o)
    };
    let a = run(&x, &y, sigma.clone()).unwrap();
    // The same rows backwards, with a row without a value in front.
    let back = |v: &[f64], extra: f64| {
        let mut out = vec![extra];
        out.extend(v.iter().rev());
        out
    };
    let b = run(
        &back(&x, 0.0),
        &back(&y, exodus_signal::MISSING),
        back(&sigma, exodus_signal::MISSING),
    )
    .unwrap();
    assert_eq!(a.peaks[0].area, b.peaks[0].area);
    let mut bad = sigma.clone();
    bad[3] = 0.0;
    assert!(run(&x, &y, bad).is_err());
    assert!(run(&x, &y, sigma[1..].to_vec()).is_err());
}
