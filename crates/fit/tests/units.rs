use ordinate_fit::special::{inc_beta_reg, ln_gamma, t_cdf, t_quantile, t_two_sided_p};
use ordinate_fit::{
    AnalyticModel, Data, FitError, FitSettings, GlobalDataset, LinearOptions, Param, ParamState,
    Termination, Weighting, fit, fit_global, linear_fit, polynomial_fit, summarize,
};
use std::f64::consts::PI;

fn close(a: f64, b: f64, rel: f64) {
    assert!((a - b).abs() <= rel * b.abs().max(1e-300), "{a} vs {b}");
}

// -------------------------------------------------------- special functions

#[test]
fn ln_gamma_known_values() {
    assert!(ln_gamma(1.0).abs() < 1e-14);
    assert!(ln_gamma(2.0).abs() < 1e-14);
    close(ln_gamma(0.5), 0.5 * PI.ln(), 1e-14);
    close(ln_gamma(5.0), 24f64.ln(), 1e-14);
    close(ln_gamma(11.0), 3_628_800f64.ln(), 1e-14);
    close(ln_gamma(1.5), (0.5 * PI.sqrt()).ln(), 1e-14);
    assert!(ln_gamma(0.0).is_nan() && ln_gamma(-1.0).is_nan());
}

#[test]
fn incomplete_beta_closed_forms() {
    for &x in &[0.01, 0.2, 0.5, 0.77, 0.999] {
        close(inc_beta_reg(1.0, 1.0, x), x, 1e-13);
        close(inc_beta_reg(3.0, 1.0, x), x.powi(3), 1e-13);
        close(inc_beta_reg(1.0, 4.0, x), 1.0 - (1.0 - x).powi(4), 1e-12);
        close(inc_beta_reg(0.5, 0.5, x), 2.0 / PI * x.sqrt().asin(), 1e-12);
        // symmetry I_x(a,b) = 1 - I_{1-x}(b,a)
        close(
            inc_beta_reg(2.5, 7.0, x),
            1.0 - inc_beta_reg(7.0, 2.5, 1.0 - x),
            1e-12,
        );
    }
    close(inc_beta_reg(2.0, 3.0, 0.5), 0.6875, 1e-13);
    close(inc_beta_reg(40.0, 40.0, 0.5), 0.5, 1e-12);
    close(inc_beta_reg(1000.0, 1000.0, 0.5), 0.5, 1e-9);
    assert_eq!(inc_beta_reg(2.0, 3.0, 0.0), 0.0);
    assert_eq!(inc_beta_reg(2.0, 3.0, 1.0), 1.0);
    assert!(inc_beta_reg(-1.0, 3.0, 0.5).is_nan());
    assert!(inc_beta_reg(2.0, 3.0, 1.5).is_nan());
}

#[test]
fn student_t_exact_cases() {
    // dof 1 is Cauchy, dof 2 has a closed form.
    for &t in &[-7.0, -1.0, -0.2, 0.0, 0.5, 3.0, 40.0] {
        close(t_cdf(t, 1.0), 0.5 + t.atan() / PI, 1e-13);
        close(t_cdf(t, 2.0), 0.5 + t / (2.0 * (2.0 + t * t).sqrt()), 1e-13);
    }
    assert_eq!(t_cdf(0.0, 7.0), 0.5);
    close(t_cdf(-1.3, 9.0) + t_cdf(1.3, 9.0), 1.0, 1e-14);
    close(t_two_sided_p(0.0, 5.0), 1.0, 1e-15);
    assert_eq!(t_two_sided_p(f64::INFINITY, 5.0), 0.0);
}

#[test]
fn student_t_quantile_table() {
    // Textbook critical values, 97.5 % one-sided.
    let table = [
        (1.0, 12.706_204_736_174_694),
        (2.0, 4.302_652_729_749_462),
        (5.0, 2.570_581_835_636_314),
        (10.0, 2.228_138_851_986_274),
        (30.0, 2.042_272_456_301_238),
        (100.0, 1.983_971_518_523_4),
    ];
    for (dof, q) in table {
        // (the dof 100 entry is known to 1e-13 only)
        close(t_quantile(0.975, dof), q, 1e-11);
        close(t_quantile(0.025, dof), -q, 1e-11);
        close(t_cdf(q, dof), 0.975, 1e-11);
    }
    // 99.5 %, dof 10 and 1e6 (normal limit 2.5758293035489)
    close(t_quantile(0.995, 10.0), 3.169_272_672_617_96, 1e-11);
    close(t_quantile(0.975, 1e6), 1.959_966_4, 1e-6);
    // the two-sided p of a critical value is the tail it cuts
    close(t_two_sided_p(2.228_138_851_986_274, 10.0), 0.05, 1e-12);
    // round trip across the range, including far tails
    for &dof in &[0.7, 3.0, 12.0, 250.0] {
        for &p in &[1e-10, 1e-4, 0.01, 0.3, 0.5, 0.9, 0.999] {
            close(t_cdf(t_quantile(p, dof), dof), p, 1e-9);
        }
    }
    assert!(t_quantile(0.0, 5.0).is_nan() && t_quantile(1.0, 5.0).is_nan());
    assert_eq!(t_quantile(0.5, 5.0), 0.0);
}

// ------------------------------------------------------------ nonlinear fit

fn expo(x: &[f64], p: &[f64]) -> f64 {
    p[0] * (-p[1] * x[0]).exp()
}

/// Deterministic wiggle, so the tests need no RNG.
fn wiggle(i: usize) -> f64 {
    ((i as f64 + 1.0) * 12.9898).sin() * 43758.5453 % 1.0
}

fn expo_data(n: usize, a: f64, b: f64, noise: f64) -> Data {
    let x: Vec<f64> = (0..n).map(|i| 0.25 * i as f64).collect();
    let y = x
        .iter()
        .enumerate()
        .map(|(i, &x)| a * (-b * x).exp() + noise * wiggle(i))
        .collect();
    Data::new(x, y)
}

#[test]
fn converges_and_reports_everything() {
    let d = expo_data(30, 2.0, 0.5, 0.01);
    let r = fit(
        &expo,
        &d,
        &[Param::new(1.0), Param::new(1.0)],
        &Weighting::None,
        &FitSettings::default(),
    )
    .unwrap();
    assert!(
        r.converged && r.termination.is_converged(),
        "{:?}",
        r.termination
    );
    close(r.params[0], 2.0, 0.02);
    close(r.params[1], 0.5, 0.05);
    assert_eq!(r.dof, 28);
    assert_eq!(r.n_fitted, 2);
    close(r.reduced_chi2.unwrap(), r.chi2 / 28.0, 1e-14);
    close(r.residual_std_dev.unwrap(), (r.chi2 / 28.0).sqrt(), 1e-14);
    assert!(r.r_squared.unwrap() > 0.99 && r.adj_r_squared.unwrap() < r.r_squared.unwrap());
    let cov = r.covariance.as_ref().unwrap();
    let cor = r.correlation.as_ref().unwrap();
    for j in 0..2 {
        close(r.std_errors[j].unwrap(), cov.get(j, j).sqrt(), 1e-13);
        close(cor.get(j, j), 1.0, 1e-13);
        let t = r.t_values[j].unwrap();
        close(r.p_values[j].unwrap(), t_two_sided_p(t, 28.0), 1e-13);
        let (lo, hi) = r.conf_int[j].unwrap();
        let h = t_quantile(0.975, 28.0) * r.std_errors[j].unwrap();
        close(hi - lo, 2.0 * h, 1e-12);
        close(0.5 * (hi + lo), r.params[j], 1e-12);
    }
    close(
        cor.get(0, 1),
        cov.get(0, 1) / (cov.get(0, 0) * cov.get(1, 1)).sqrt(),
        1e-12,
    );
    assert_eq!(r.residuals.len(), 30);
    close(r.rss, r.residuals.iter().map(|v| v * v).sum::<f64>(), 1e-13);
    assert_eq!(r.chi2, r.rss, "unweighted: chi2 == rss up to rounding");
}

#[test]
fn termination_max_iterations() {
    let d = expo_data(30, 2.0, 0.5, 0.01);
    let s = FitSettings {
        max_iterations: 2,
        ..FitSettings::default()
    };
    let r = fit(
        &expo,
        &d,
        &[Param::new(50.0), Param::new(5.0)],
        &Weighting::None,
        &s,
    )
    .unwrap();
    assert_eq!(r.termination, Termination::MaxIterations);
    assert!(!r.converged);
}

#[test]
fn termination_singular_jacobian() {
    // Second parameter never influences the model.
    let d = expo_data(20, 2.0, 0.5, 0.01);
    let m = |x: &[f64], p: &[f64]| p[0] * (-0.5 * x[0]).exp() + 0.0 * p[1];
    let r = fit(
        &m,
        &d,
        &[Param::new(1.0), Param::new(1.0)],
        &Weighting::None,
        &FitSettings::default(),
    )
    .unwrap();
    assert_eq!(r.termination, Termination::SingularJacobian);
    assert!(!r.converged);
    assert!(r.std_errors.iter().all(Option::is_none) && r.covariance.is_none());
    // Two parameters that only appear as their sum.
    let m = |x: &[f64], p: &[f64]| (p[0] + p[1]) * x[0];
    let d = Data::new(vec![1.0, 2.0, 3.0, 4.0], vec![2.1, 3.9, 6.2, 7.9]);
    let r = fit(
        &m,
        &d,
        &[Param::new(0.3), Param::new(0.9)],
        &Weighting::None,
        &FitSettings::default(),
    )
    .unwrap();
    assert_eq!(r.termination, Termination::SingularJacobian);
    assert!(!r.converged);
}

#[test]
fn termination_non_finite() {
    let d = expo_data(10, 2.0, 0.5, 0.01);
    let m = |x: &[f64], p: &[f64]| p[0].ln() * x[0] + p[1];
    let r = fit(
        &m,
        &d,
        &[Param::new(-1.0), Param::new(1.0)],
        &Weighting::None,
        &FitSettings::default(),
    )
    .unwrap();
    assert_eq!(r.termination, Termination::NonFiniteValues);
    assert!(!r.converged);
    // Finite at the start, NaN in its neighbourhood: the Jacobian is not finite.
    let m = |x: &[f64], p: &[f64]| if p[0] > 0.5 { f64::NAN } else { p[0] * x[0] };
    let d = Data::new(vec![1.0, 2.0, 3.0], vec![1.0, 2.0, 3.0]);
    let r = fit(
        &m,
        &d,
        &[Param::new(0.5)],
        &Weighting::None,
        &FitSettings::default(),
    )
    .unwrap();
    assert_eq!(r.termination, Termination::NonFiniteValues);
    assert!(!r.converged);
}

#[test]
fn termination_stalled_when_tolerances_ask_for_too_much() {
    let d = expo_data(30, 2.0, 0.5, 0.05);
    let s = FitSettings {
        ftol: 0.0,
        xtol: 0.0,
        gtol: 0.0,
        ..FitSettings::default()
    };
    let r = fit(
        &expo,
        &d,
        &[Param::new(1.0), Param::new(1.0)],
        &Weighting::None,
        &s,
    )
    .unwrap();
    assert_eq!(r.termination, Termination::Stalled);
    assert!(!r.converged);
    // ... and the parameters are still where they should be.
    close(r.params[0], 2.0, 0.1);
}

#[test]
fn termination_noise_floor() {
    // Data that equal the model up to 1e-14: below what stationarity can be judged.
    let mut d = expo_data(30, 2.0, 0.5, 0.0);
    for (i, y) in d.y.iter_mut().enumerate() {
        *y += 1e-14 * wiggle(i);
    }
    let r = fit(
        &expo,
        &d,
        &[Param::new(1.0), Param::new(1.0)],
        &Weighting::None,
        &FitSettings::default(),
    )
    .unwrap();
    assert!(r.converged, "{:?}", r.termination);
    if r.termination == Termination::NoiseFloor {
        assert_eq!(r.errors_withheld, Some(Termination::NoiseFloor));
        assert!(
            r.std_errors.iter().all(Option::is_none)
                && r.covariance.is_none()
                && r.correlation.is_none()
        );
        assert!(
            r.t_values.iter().chain(&r.p_values).all(Option::is_none)
                && r.conf_int.iter().all(Option::is_none)
        );
    }
    close(r.params[0], 2.0, 1e-8);
    close(r.params[1], 0.5, 1e-8);
}

#[test]
fn termination_converged_variants_are_converged() {
    for t in [
        Termination::ConvergedChi2,
        Termination::ConvergedParameters,
        Termination::ConvergedChi2AndParameters,
        Termination::ConvergedGradient,
        Termination::NoiseFloor,
    ] {
        assert!(t.is_converged());
    }
    for t in [
        Termination::MaxIterations,
        Termination::SingularJacobian,
        Termination::NonFiniteValues,
        Termination::Stalled,
    ] {
        assert!(!t.is_converged());
    }
}

#[test]
fn exact_fit_converges_by_gradient() {
    let d = expo_data(12, 2.0, 0.5, 0.0);
    let r = fit(
        &expo,
        &d,
        &[Param::new(1.5), Param::new(0.7)],
        &Weighting::None,
        &FitSettings::default(),
    )
    .unwrap();
    assert!(r.converged, "{:?}", r.termination);
    close(r.params[0], 2.0, 1e-9);
}

#[test]
fn bounds_pin_a_parameter_and_hide_its_error() {
    // y = a x + b with b >= 1 required but the data want b ~ 0.
    let x: Vec<f64> = (1..=10).map(f64::from).collect();
    let y: Vec<f64> = x
        .iter()
        .enumerate()
        .map(|(i, &x)| 2.0 * x + 0.02 * wiggle(i))
        .collect();
    let m = |x: &[f64], p: &[f64]| p[0] * x[0] + p[1];
    let d = Data::new(x, y);
    let ps = [Param::new(1.0), Param::bounded(2.0, 1.0, 5.0)];
    let r = fit(&m, &d, &ps, &Weighting::None, &FitSettings::default()).unwrap();
    assert!(r.converged, "{:?}", r.termination);
    assert_eq!(r.params[1], 1.0);
    assert_eq!(r.state, vec![ParamState::Free, ParamState::AtLowerBound]);
    assert!(r.std_errors[1].is_none() && r.t_values[1].is_none() && r.p_values[1].is_none());
    assert!(r.conf_int[1].is_none());
    assert!(r.std_errors[0].unwrap() > 0.0);
    let cov = r.covariance.unwrap();
    assert!(cov.get(1, 1).is_nan() && cov.get(0, 1).is_nan() && cov.get(0, 0).is_finite());
    // The pinned parameter still costs a degree of freedom.
    assert_eq!(r.dof, 8);
    // With the bound moved out of the way the same fit is unconstrained.
    let free = [Param::new(1.0), Param::bounded(2.0, -5.0, 5.0)];
    let r2 = fit(&m, &d, &free, &Weighting::None, &FitSettings::default()).unwrap();
    assert_eq!(r2.state[1], ParamState::Free);
    assert!(r2.std_errors[1].is_some());
    assert!(r2.params[1].abs() < 0.1);
    assert!(r2.chi2 < r.chi2);
}

#[test]
fn upper_bound_and_inactive_bounds() {
    let d = expo_data(30, 2.0, 0.5, 0.01);
    let ps = [
        Param::bounded(1.0, 0.0, 1.5),
        Param::bounded(1.0, 0.0, 10.0),
    ];
    let r = fit(&expo, &d, &ps, &Weighting::None, &FitSettings::default()).unwrap();
    assert_eq!(r.state[0], ParamState::AtUpperBound);
    assert_eq!(r.params[0], 1.5);
    assert!(r.std_errors[0].is_none() && r.std_errors[1].is_some());
    assert!(
        r.params[1] < 0.5,
        "decay rate compensates for the capped amplitude"
    );
}

#[test]
fn fixed_parameter() {
    let d = expo_data(30, 2.0, 0.5, 0.01);
    let r = fit(
        &expo,
        &d,
        &[Param::new(1.0), Param::fixed(0.5)],
        &Weighting::None,
        &FitSettings::default(),
    )
    .unwrap();
    assert!(r.converged);
    assert_eq!(r.params[1], 0.5);
    assert_eq!(r.state[1], ParamState::Fixed);
    assert!(r.std_errors[1].is_none() && r.conf_int[1].is_none());
    assert_eq!(r.n_fitted, 1);
    assert_eq!(r.dof, 29);
    let cov = r.covariance.unwrap();
    assert!(cov.get(1, 1).is_nan());
    close(r.params[0], 2.0, 0.01);
}

#[test]
fn exact_fit_with_a_fixed_parameter_withholds_errors() {
    // An exact line with the intercept locked: the residual is zero, so any error estimate
    // is rounding noise. It must come back withheld (None, with the reason), never as 0.
    let x: Vec<f64> = (1..=10).map(f64::from).collect();
    let y: Vec<f64> = x.iter().map(|x| 2.0 * x + 1.0).collect();
    let d = Data::new(x, y);
    let line = |x: &[f64], p: &[f64]| p[0] * x[0] + p[1];
    let analytic = AnalyticModel {
        f: line,
        jac: |x: &[f64], _p: &[f64], out: &mut [f64]| {
            out[0] = x[0];
            out[1] = 1.0;
        },
    };
    let start = [Param::new(1.5), Param::fixed(1.0)];
    for scale in [true, false] {
        let s = FitSettings {
            scale_errors_by_reduced_chi2: scale,
            ..FitSettings::default()
        };
        for r in [
            fit(&line, &d, &start, &Weighting::None, &s).unwrap(),
            fit(&analytic, &d, &start, &Weighting::None, &s).unwrap(),
        ] {
            assert!(r.converged, "{:?}", r.termination);
            close(r.params[0], 2.0, 1e-12);
            assert_eq!(r.termination, Termination::NoiseFloor);
            assert_eq!(r.errors_withheld, Some(Termination::NoiseFloor));
            assert!(
                r.std_errors.iter().all(Option::is_none),
                "{:?}",
                r.std_errors
            );
            assert!(r.covariance.is_none() && r.correlation.is_none());
            assert!(r.t_values.iter().chain(&r.p_values).all(Option::is_none));
            assert!(r.conf_int.iter().all(Option::is_none));
        }
    }
    // The same rule in a global fit: two exact lines sharing the slope.
    let x2: Vec<f64> = (1..=8).map(f64::from).collect();
    let sets = [
        GlobalDataset {
            model: &line,
            data: d.clone(),
            weighting: Weighting::None,
            param_map: vec![0, 1],
        },
        GlobalDataset {
            model: &line,
            data: Data::new(x2.clone(), x2.iter().map(|x| 2.0 * x - 3.0).collect()),
            weighting: Weighting::None,
            param_map: vec![0, 2],
        },
    ];
    let g = fit_global(
        &sets,
        &[Param::new(1.0), Param::fixed(1.0), Param::new(0.0)],
        &FitSettings::default(),
    )
    .unwrap();
    assert!(g.fit.converged, "{:?}", g.fit.termination);
    assert_eq!(g.fit.errors_withheld, Some(Termination::NoiseFloor));
    assert!(g.fit.std_errors.iter().all(Option::is_none));
}

#[test]
fn invalid_inputs_are_errors() {
    let d = expo_data(10, 2.0, 0.5, 0.0);
    let s = FitSettings::default();
    let w = Weighting::None;
    assert!(matches!(
        fit(
            &expo,
            &d,
            &[Param::bounded(1.0, 2.0, 3.0), Param::new(1.0)],
            &w,
            &s
        ),
        Err(FitError::InitialOutOfBounds { param: 0 })
    ));
    assert!(matches!(
        fit(
            &expo,
            &d,
            &[Param::bounded(1.0, 3.0, 2.0), Param::new(1.0)],
            &w,
            &s
        ),
        Err(FitError::InvalidBounds { param: 0 })
    ));
    assert!(matches!(
        fit(&expo, &d, &[Param::fixed(1.0), Param::fixed(1.0)], &w, &s),
        Err(FitError::InsufficientData { .. })
    ));
    let tiny = Data::new(vec![1.0], vec![1.0]);
    assert!(matches!(
        fit(&expo, &tiny, &[Param::new(1.0), Param::new(1.0)], &w, &s),
        Err(FitError::InsufficientData {
            n_obs: 1,
            n_free_params: 2
        })
    ));
    // Origin's missing value is finite; it must be refused, not fitted as almost zero.
    let mut gap = d.clone();
    gap.y[2] = -1.23456789e-300;
    assert!(matches!(
        fit(&expo, &gap, &[Param::new(1.0), Param::new(1.0)], &w, &s),
        Err(FitError::MissingInput("y"))
    ));
    let mut gap_x = d.clone();
    gap_x.x[0] = -1.23456789e-300;
    assert!(matches!(
        fit(&expo, &gap_x, &[Param::new(1.0), Param::new(1.0)], &w, &s),
        Err(FitError::MissingInput("x"))
    ));
    let mut bad = d.clone();
    bad.y[3] = f64::NAN;
    assert!(matches!(
        fit(&expo, &bad, &[Param::new(1.0), Param::new(1.0)], &w, &s),
        Err(FitError::NonFiniteInput("y"))
    ));
    let short = Data {
        x: vec![1.0, 2.0],
        n_x: 1,
        y: vec![1.0],
    };
    assert!(matches!(
        fit(&expo, &short, &[Param::new(1.0)], &w, &s),
        Err(FitError::LengthMismatch { .. })
    ));
    let neg = Weighting::Instrumental(vec![0.0; 10]);
    assert!(matches!(
        fit(&expo, &d, &[Param::new(1.0), Param::new(1.0)], &neg, &s),
        Err(FitError::InvalidWeights(_))
    ));
    let mut dneg = d.clone();
    dneg.y[0] = -1.0;
    assert!(matches!(
        fit(
            &expo,
            &dneg,
            &[Param::new(1.0), Param::new(1.0)],
            &Weighting::Statistical,
            &s
        ),
        Err(FitError::InvalidWeights(_))
    ));
}

// -------------------------------------------------------- weights and scaling

fn line_data() -> Data {
    Data::new(
        vec![1.0, 2.0, 3.0, 4.0, 5.0],
        vec![2.2, 3.8, 6.3, 7.9, 10.1],
    )
}

#[test]
fn weighting_modes_match_closed_forms() {
    let prop = |x: &[f64], p: &[f64]| p[0] * x[0];
    let d = line_data();
    let s = FitSettings::default();
    let start = [Param::new(1.0)];
    let slope = |w: &dyn Fn(usize) -> f64| {
        let (mut sxy, mut sxx) = (0.0, 0.0);
        for i in 0..5 {
            sxy += w(i) * d.x[i] * d.y[i];
            sxx += w(i) * d.x[i] * d.x[i];
        }
        sxy / sxx
    };
    let none = fit(&prop, &d, &start, &Weighting::None, &s).unwrap();
    close(none.params[0], slope(&|_| 1.0), 1e-10);
    let stat = fit(&prop, &d, &start, &Weighting::Statistical, &s).unwrap();
    close(stat.params[0], slope(&|i| 1.0 / d.y[i]), 1e-10);
    let sigma = vec![0.1, 0.2, 0.1, 0.4, 0.2];
    let inst = fit(
        &prop,
        &d,
        &start,
        &Weighting::Instrumental(sigma.clone()),
        &s,
    )
    .unwrap();
    close(
        inst.params[0],
        slope(&|i| 1.0 / (sigma[i] * sigma[i])),
        1e-10,
    );
    let w: Vec<f64> = sigma.iter().map(|s| 1.0 / (s * s)).collect();
    let direct = fit(&prop, &d, &start, &Weighting::Direct(w), &s).unwrap();
    close(direct.params[0], inst.params[0], 1e-12);
    close(direct.chi2, inst.chi2, 1e-12);
    // chi2 is the weighted sum of squares
    let a = inst.params[0];
    let chi2: f64 = (0..5)
        .map(|i| ((d.y[i] - a * d.x[i]) / sigma[i]).powi(2))
        .sum();
    close(inst.chi2, chi2, 1e-12);
    close(
        inst.rss,
        (0..5).map(|i| (d.y[i] - a * d.x[i]).powi(2)).sum::<f64>(),
        1e-12,
    );
}

#[test]
fn error_scaling_switch() {
    let prop = |x: &[f64], p: &[f64]| p[0] * x[0];
    let d = line_data();
    let sigma = vec![0.5; 5];
    let w = Weighting::Instrumental(sigma);
    let on = fit(&prop, &d, &[Param::new(1.0)], &w, &FitSettings::default()).unwrap();
    let off_settings = FitSettings {
        scale_errors_by_reduced_chi2: false,
        ..FitSettings::default()
    };
    let off = fit(&prop, &d, &[Param::new(1.0)], &w, &off_settings).unwrap();
    // Everything but the errors is identical.
    assert_eq!(on.params, off.params);
    assert_eq!(on.chi2, off.chi2);
    assert_eq!(on.reduced_chi2, off.reduced_chi2);
    assert_eq!(on.r_squared, off.r_squared);
    // Unscaled: sigma / sqrt(sum x^2). Scaled: times sqrt(reduced chi2).
    close(off.std_errors[0].unwrap(), 0.5 / 55f64.sqrt(), 1e-9);
    close(
        on.std_errors[0].unwrap(),
        off.std_errors[0].unwrap() * on.reduced_chi2.unwrap().sqrt(),
        1e-9,
    );
    // t and p follow the errors.
    assert!(on.t_values[0] != off.t_values[0]);
    // Rescaling all sigma changes nothing when errors are scaled ...
    let w2 = Weighting::Instrumental(vec![5.0; 5]);
    let on2 = fit(&prop, &d, &[Param::new(1.0)], &w2, &FitSettings::default()).unwrap();
    close(on2.std_errors[0].unwrap(), on.std_errors[0].unwrap(), 1e-9);
    // ... and everything when they are not.
    let off2 = fit(&prop, &d, &[Param::new(1.0)], &w2, &off_settings).unwrap();
    close(
        off2.std_errors[0].unwrap(),
        10.0 * off.std_errors[0].unwrap(),
        1e-9,
    );
}

#[test]
fn zero_dof_has_no_scaled_errors() {
    let prop = |x: &[f64], p: &[f64]| p[0] * x[0] + p[1];
    let d = Data::new(vec![1.0, 2.0], vec![3.0, 5.0]);
    let r = fit(
        &prop,
        &d,
        &[Param::new(0.0), Param::new(0.0)],
        &Weighting::None,
        &FitSettings::default(),
    )
    .unwrap();
    assert_eq!(r.dof, 0);
    assert!(
        r.std_errors.iter().all(Option::is_none),
        "no dof, no scaled error bars"
    );
    assert!(r.reduced_chi2.is_none() && r.adj_r_squared.is_none());
    close(r.params[0], 2.0, 1e-9);
}

// ------------------------------------------------- analytic Jacobian, global

#[test]
fn analytic_jacobian_agrees_and_bad_one_is_refused() {
    let d = expo_data(30, 2.0, 0.5, 0.01);
    let start = [Param::new(1.0), Param::new(1.0)];
    let num = fit(&expo, &d, &start, &Weighting::None, &FitSettings::default()).unwrap();
    let good = AnalyticModel {
        f: expo,
        jac: |x: &[f64], p: &[f64], out: &mut [f64]| {
            let e = (-p[1] * x[0]).exp();
            out[0] = e;
            out[1] = -p[0] * x[0] * e;
        },
    };
    let ana = fit(&good, &d, &start, &Weighting::None, &FitSettings::default()).unwrap();
    assert!(ana.converged);
    for j in 0..2 {
        close(ana.params[j], num.params[j], 1e-9);
        close(ana.std_errors[j].unwrap(), num.std_errors[j].unwrap(), 1e-7);
    }
    let bad = AnalyticModel {
        f: expo,
        jac: |x: &[f64], p: &[f64], out: &mut [f64]| {
            let e = (-p[1] * x[0]).exp();
            out[0] = e;
            out[1] = p[0] * x[0] * e; // sign error
        },
    };
    assert!(matches!(
        fit(&bad, &d, &start, &Weighting::None, &FitSettings::default()),
        Err(FitError::InvalidJacobian { param: 1 })
    ));
}

type Eval = fn(&[f64], &[f64]) -> f64;
type Jac = fn(&[f64], &[f64], &mut [f64]);

/// Origin's Gauss in area form, `p = [xc, w, A, y0]`, with its analytic Jacobian.
fn gauss_model() -> AnalyticModel<Eval, Jac> {
    const C: f64 = 1.253_314_137_315_500_3; // sqrt(pi / 2)
    fn f(x: &[f64], p: &[f64]) -> f64 {
        let u = (x[0] - p[0]) / p[1];
        p[3] + p[2] / (p[1] * C) * (-2.0 * u * u).exp()
    }
    fn jac(x: &[f64], p: &[f64], out: &mut [f64]) {
        let u = (x[0] - p[0]) / p[1];
        let e = (-2.0 * u * u).exp();
        let k = p[2] / (p[1] * C) * e;
        out[0] = k * 4.0 * u / p[1];
        out[1] = k * (4.0 * u * u - 1.0) / p[1];
        out[2] = e / (p[1] * C);
        out[3] = 1.0;
    }
    AnalyticModel { f, jac }
}

/// A Raman-like band: 101 points over 400..450, a peak at 437.3 of width 2 on a base of 10.
fn raman_band() -> Data {
    let m = gauss_model();
    let x: Vec<f64> = (0..101).map(|i| 400.0 + 0.5 * f64::from(i)).collect();
    let truth = [437.3, 2.0, 60.0, 10.0];
    let y = x
        .iter()
        .enumerate()
        .map(|(i, &x)| ordinate_fit::Model::eval(&m, &[x], &truth) + 0.05 * wiggle(i))
        .collect();
    Data::new(x, y)
}

#[test]
fn narrow_peak_at_large_x_is_not_refused() {
    // A start width of 1e-7 at xc ~ 437: a finite-difference step of 1e-4 |xc| = 0.04 is
    // far wider than the peak, so central differences there miss it entirely while the
    // analytic slope is huge. That is not an invalid Jacobian, only a step too coarse to
    // see it: the check must not refuse, and the fit must end with an honest reason.
    let d = raman_band();
    let m = gauss_model();
    // A data point (437.0) sits within the start width, so the columns are not all zero.
    for start_xc in [437.0 + 5e-8, 437.0 - 1.2e-7, 437.0] {
        let start = [
            Param::new(start_xc),
            Param::new(1e-7),
            Param::new(60.0),
            Param::new(10.0),
        ];
        let r = fit(&m, &d, &start, &Weighting::None, &FitSettings::default())
            .unwrap_or_else(|e| panic!("start xc {start_xc}: refused: {e}"));
        if r.converged {
            // Converged means the real band, with errors.
            assert!(r.chi2 < 1.0, "{start_xc}: chi2 {}", r.chi2);
            close(r.params[0], 437.3, 1e-3);
            close(r.params[1].abs(), 2.0, 0.05);
            assert!(r.std_errors.iter().all(Option::is_some));
        } else {
            // Otherwise a reason that says the numbers are not a result.
            assert!(
                matches!(
                    r.termination,
                    Termination::SingularJacobian
                        | Termination::Stalled
                        | Termination::MaxIterations
                ),
                "{start_xc}: {:?}",
                r.termination
            );
        }
    }
    // From a sensible start the same model fits the band.
    let ok = fit(
        &m,
        &d,
        &[
            Param::new(437.0),
            Param::new(1.5),
            Param::new(50.0),
            Param::new(9.0),
        ],
        &Weighting::None,
        &FitSettings::default(),
    )
    .unwrap();
    assert!(ok.converged, "{:?}", ok.termination);
    close(ok.params[0], 437.3, 1e-4);
}

#[test]
fn degenerate_and_wrong_jacobians_are_still_refused() {
    // Two parameters that only appear as their sum, with a correct analytic Jacobian:
    // identical columns. The fit must not report a result.
    let sum = AnalyticModel {
        f: |x: &[f64], p: &[f64]| (p[0] + p[1]) * x[0],
        jac: |x: &[f64], _p: &[f64], out: &mut [f64]| {
            out[0] = x[0];
            out[1] = x[0];
        },
    };
    let d = Data::new(vec![1.0, 2.0, 3.0, 4.0], vec![2.1, 3.9, 6.2, 7.9]);
    let r = fit(
        &sum,
        &d,
        &[Param::new(0.3), Param::new(0.9)],
        &Weighting::None,
        &FitSettings::default(),
    )
    .unwrap();
    assert_eq!(r.termination, Termination::SingularJacobian);
    assert!(!r.converged && r.std_errors.iter().all(Option::is_none));
    // A parameter the analytic Jacobian claims to matter but the model ignores.
    let ghost = AnalyticModel {
        f: |x: &[f64], p: &[f64]| p[0] * x[0],
        jac: |x: &[f64], _p: &[f64], out: &mut [f64]| {
            out[0] = x[0];
            out[1] = 1.0;
        },
    };
    assert!(matches!(
        fit(
            &ghost,
            &d,
            &[Param::new(1.0), Param::new(1.0)],
            &Weighting::None,
            &FitSettings::default()
        ),
        Err(FitError::InvalidJacobian { param: 1 })
    ));
    // A wrong slope on the narrow Gaussian is refused too: the smaller steps that let a
    // right slope through do not let a wrong one through.
    let bad = AnalyticModel {
        f: gauss_model().f,
        jac: |x: &[f64], p: &[f64], out: &mut [f64]| {
            (gauss_model().jac)(x, p, out);
            out[0] = -out[0]; // sign error
        },
    };
    let start = [
        Param::new(437.0 + 5e-8),
        Param::new(1e-7),
        Param::new(60.0),
        Param::new(10.0),
    ];
    assert!(matches!(
        fit(
            &bad,
            &raman_band(),
            &start,
            &Weighting::None,
            &FitSettings::default()
        ),
        Err(FitError::InvalidJacobian { param: 0 })
    ));
}

#[test]
fn global_fit_shares_a_parameter() {
    // Two decays with their own amplitude and one shared rate.
    let d1 = expo_data(25, 2.0, 0.5, 0.01);
    let d2 = expo_data(18, 5.0, 0.5, 0.02);
    let m1 = |x: &[f64], p: &[f64]| p[0] * (-p[1] * x[0]).exp();
    let sets = [
        GlobalDataset {
            model: &m1,
            data: d1.clone(),
            weighting: Weighting::None,
            param_map: vec![0, 2],
        },
        GlobalDataset {
            model: &m1,
            data: d2.clone(),
            weighting: Weighting::None,
            param_map: vec![1, 2],
        },
    ];
    let ps = [Param::new(1.0), Param::new(1.0), Param::new(1.0)];
    let g = fit_global(&sets, &ps, &FitSettings::default()).unwrap();
    assert!(g.fit.converged, "{:?}", g.fit.termination);
    assert_eq!(g.fit.n_obs, 43);
    assert_eq!(g.fit.dof, 40);
    close(g.fit.params[0], 2.0, 0.02);
    close(g.fit.params[1], 5.0, 0.02);
    close(g.fit.params[2], 0.5, 0.02);
    assert!(g.fit.std_errors.iter().all(Option::is_some));
    assert_eq!(g.datasets.len(), 2);
    close(g.datasets[0].chi2 + g.datasets[1].chi2, g.fit.chi2, 1e-10);
    assert!(g.datasets.iter().all(|s| s.r_squared.unwrap() > 0.99));
    // The shared rate is better determined than from either set alone.
    let alone = fit(
        &m1,
        &d1,
        &[Param::new(1.0), Param::new(1.0)],
        &Weighting::None,
        &FitSettings::default(),
    )
    .unwrap();
    assert!(g.fit.std_errors[2].unwrap() < alone.std_errors[1].unwrap());
    // Same answer with analytic Jacobians.
    let j1 = AnalyticModel {
        f: m1,
        jac: |x: &[f64], p: &[f64], out: &mut [f64]| {
            let e = (-p[1] * x[0]).exp();
            out[0] = e;
            out[1] = -p[0] * x[0] * e;
        },
    };
    let sets = [
        GlobalDataset {
            model: &j1,
            data: d1,
            weighting: Weighting::None,
            param_map: vec![0, 2],
        },
        GlobalDataset {
            model: &j1,
            data: d2,
            weighting: Weighting::None,
            param_map: vec![1, 2],
        },
    ];
    let ga = fit_global(&sets, &ps, &FitSettings::default()).unwrap();
    for j in 0..3 {
        close(ga.fit.params[j], g.fit.params[j], 1e-8);
    }
    // A fixed shared parameter drops out of both.
    let fixed = [Param::new(1.0), Param::new(1.0), Param::fixed(0.5)];
    let gf = fit_global(&sets, &fixed, &FitSettings::default()).unwrap();
    assert_eq!(gf.fit.dof, 41);
    assert!(gf.fit.std_errors[2].is_none());
}

#[test]
fn global_fit_rejects_bad_mapping() {
    let d = expo_data(10, 2.0, 0.5, 0.0);
    let m1 = |x: &[f64], p: &[f64]| p[0] * (-p[1] * x[0]).exp();
    let sets = [GlobalDataset {
        model: &m1,
        data: d,
        weighting: Weighting::None,
        param_map: vec![0, 5],
    }];
    let ps = [Param::new(1.0), Param::new(1.0)];
    assert!(matches!(
        fit_global(&sets, &ps, &FitSettings::default()),
        Err(FitError::InvalidMapping(_))
    ));
    let d = expo_data(10, 2.0, 0.5, 0.0);
    let sets = [GlobalDataset {
        model: &m1,
        data: d,
        weighting: Weighting::None,
        param_map: vec![0, 1],
    }];
    let ps = [Param::new(1.0), Param::new(1.0), Param::new(1.0)];
    assert!(matches!(
        fit_global(&sets, &ps, &FitSettings::default()),
        Err(FitError::InvalidMapping(_))
    ));
}

// ------------------------------------------------------------------- linear

#[test]
fn linear_fit_basics() {
    let x = [1.0, 2.0, 3.0, 4.0, 5.0];
    let y = [2.2, 3.8, 6.3, 7.9, 10.1];
    let r = polynomial_fit(&x, &y, 1, &LinearOptions::default()).unwrap();
    // sums by hand: slope = Sxy / Sxx
    let (mx, my) = (3.0, y.iter().sum::<f64>() / 5.0);
    let sxy: f64 = x.iter().zip(&y).map(|(a, b)| (a - mx) * (b - my)).sum();
    close(r.coefficients[1], sxy / 10.0, 1e-13);
    close(r.coefficients[0], my - sxy / 10.0 * mx, 1e-13);
    assert_eq!((r.dof, r.rank, r.n_params), (3, 2, 2));
    assert!(!r.ill_conditioned);
    assert!(r.r_squared.unwrap() > 0.99);
    assert!(r.p_values[1].unwrap() < 0.01);
    // no intercept
    let o = LinearOptions {
        intercept: false,
        ..LinearOptions::default()
    };
    let r0 = polynomial_fit(&x, &y, 1, &o).unwrap();
    let sxx: f64 = x.iter().map(|a| a * a).sum();
    let sxy0: f64 = x.iter().zip(&y).map(|(a, b)| a * b).sum();
    close(r0.coefficients[0], sxy0 / sxx, 1e-13);
    assert_eq!(r0.n_params, 1);
    // general linear with two columns and intercept
    let c1: Vec<f64> = x.to_vec();
    let c2: Vec<f64> = x.iter().map(|v| v * v).collect();
    let rg = linear_fit(&[&c1, &c2], &y, &LinearOptions::default()).unwrap();
    let rp = polynomial_fit(&x, &y, 2, &LinearOptions::default()).unwrap();
    for j in 0..3 {
        close(rg.coefficients[j], rp.coefficients[j], 1e-12);
    }
}

#[test]
fn linear_fit_exact_polynomial_and_weights() {
    let x: Vec<f64> = (0..8).map(f64::from).collect();
    let y: Vec<f64> = x.iter().map(|v| 1.0 - 2.0 * v + 0.5 * v * v).collect();
    let r = polynomial_fit(&x, &y, 2, &LinearOptions::default()).unwrap();
    for (c, t) in r.coefficients.iter().zip([1.0, -2.0, 0.5]) {
        close(*c, t, 1e-12);
    }
    assert!(r.chi2 < 1e-20);
    // weights: huge weight on one point pulls the line through it
    let x = [1.0, 2.0, 3.0, 4.0];
    let y = [1.0, 2.5, 2.9, 4.2];
    let mut w = vec![1.0; 4];
    w[0] = 1e9;
    let o = LinearOptions {
        weights: Some(w),
        ..LinearOptions::default()
    };
    let r = polynomial_fit(&x, &y, 1, &o).unwrap();
    close(r.coefficients[0] + r.coefficients[1], 1.0, 1e-6);
    // scaling switch: unscaled errors with unit weights are (X'X)^-1
    let o = LinearOptions {
        scale_errors_by_reduced_chi2: false,
        ..LinearOptions::default()
    };
    let r = polynomial_fit(&x, &y, 1, &o).unwrap();
    close(r.std_errors[1].unwrap(), (1.0f64 / 5.0).sqrt(), 1e-12);
}

#[test]
fn linear_fit_reports_rank_deficiency() {
    let x = [1.0, 2.0, 3.0, 4.0, 5.0];
    let y = [1.0, 2.0, 4.0, 3.0, 5.0];
    let twice: Vec<f64> = x.iter().map(|v| 2.0 * v).collect();
    match linear_fit(&[&x, &twice], &y, &LinearOptions::default()) {
        Err(FitError::RankDeficient {
            rank,
            n_params,
            dependent,
        }) => {
            assert_eq!((rank, n_params), (2, 3));
            assert_eq!(dependent.len(), 1);
            assert!(dependent[0] == 1 || dependent[0] == 2);
        }
        other => panic!("expected RankDeficient, got {other:?}"),
    }
    // constant column next to the intercept
    let ones = [1.0; 5];
    assert!(matches!(
        linear_fit(&[&ones], &y, &LinearOptions::default()),
        Err(FitError::RankDeficient { .. })
    ));
    // zero column
    let zeros = [0.0; 5];
    assert!(matches!(
        linear_fit(&[&zeros], &y, &LinearOptions::default()),
        Err(FitError::RankDeficient { rank: 1, .. })
    ));
    // degree too high for the data
    assert!(matches!(
        polynomial_fit(&x, &y, 5, &LinearOptions::default()),
        Err(FitError::InsufficientData { .. })
    ));
    // polynomial on two distinct x values is rank deficient from degree 2 up
    let x2 = [1.0, 1.0, 2.0, 2.0, 2.0];
    assert!(matches!(
        polynomial_fit(&x2, &y, 2, &LinearOptions::default()),
        Err(FitError::RankDeficient { .. })
    ));
}

#[test]
fn linear_fit_ill_conditioned_is_flagged_not_hidden() {
    // Degree-9 polynomial on x in [100, 101]: monomials are almost collinear.
    let x: Vec<f64> = (0..40).map(|i| 100.0 + i as f64 / 40.0).collect();
    let y: Vec<f64> = x
        .iter()
        .enumerate()
        .map(|(i, v)| (v - 100.0).sin() + 1e-3 * wiggle(i))
        .collect();
    match polynomial_fit(&x, &y, 9, &LinearOptions::default()) {
        Ok(r) => assert!(r.ill_conditioned && r.condition_estimate > 1e8),
        Err(FitError::RankDeficient { .. }) => {}
        Err(e) => panic!("{e}"),
    }
}

// ------------------------------------------------------------------ summary

#[test]
fn summary_basics() {
    let s = summarize(&[1.0, 2.0, 3.0, 4.0, 10.0]).unwrap();
    assert_eq!(s.n, 5);
    assert_eq!(s.mean, 4.0);
    close(s.variance.unwrap(), 50.0 / 4.0, 1e-15);
    close(s.std_dev.unwrap(), 12.5f64.sqrt(), 1e-15);
    // lag-1: dev = [-3,-2,-1,0,6]; cross = 6+2+0+0 = 8; ss = 50
    close(s.autocorrelation_lag1.unwrap(), 8.0 / 50.0, 1e-15);
    let one = summarize(&[7.0]).unwrap();
    assert!(one.std_dev.is_none() && one.autocorrelation_lag1.is_none());
    let flat = summarize(&[3.0, 3.0, 3.0]).unwrap();
    assert_eq!(flat.std_dev, Some(0.0));
    assert!(flat.autocorrelation_lag1.is_none());
    assert_eq!(summarize(&[]), Err(FitError::EmptyData));
    assert_eq!(
        summarize(&[1.0, f64::NAN]),
        Err(FitError::NonFiniteInput("data"))
    );
    // A naive sum-of-squares formula returns 0 or garbage here.
    let big = [1e9 + 4.0, 1e9 + 7.0, 1e9 + 13.0, 1e9 + 16.0];
    close(
        summarize(&big).unwrap().std_dev.unwrap(),
        30f64.sqrt(),
        1e-12,
    );
}
