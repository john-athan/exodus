//! Hard cases: undefined results are errors with a reason, missing values are
//! counted, large offsets and large samples keep their digits.

use Alternative::TwoSided;
use exodus_stats::*;

#[test]
fn undefined_is_an_error() {
    let same = [3.0; 5];
    let x = [1.0, 2.0, 4.0];
    let empty: [f64; 0] = [];
    assert!(matches!(
        describe(&empty, Quantile::Origin, 0.95),
        Err(Error::TooFew { .. })
    ));
    assert!(t_test_one(&[1.0], 0.0, TwoSided, 0.95).is_err());
    assert!(matches!(
        t_test_one(&same, 0.0, TwoSided, 0.95),
        Err(Error::NoSpread(_))
    ));
    assert!(t_test_two(&same, &same, false, TwoSided, 0.95).is_err());
    assert!(t_test_paired(&x, &x, TwoSided, 0.95).is_err());
    assert!(t_test_paired(&x, &same, TwoSided, 0.95).is_err());
    assert!(mann_whitney(&same, &same, TwoSided, Compute::Auto, 0.95).is_err());
    assert!(wilcoxon_paired(&x, &x, TwoSided, Compute::Auto, 0.95).is_err());
    assert!(sign_test(&same, 3.0, TwoSided, 0.95).is_err());
    assert!(anova_one_way(&[&same, &same]).is_err());
    assert!(anova_one_way(&[&x]).is_err());
    assert!(kruskal_wallis(&[&same, &same]).is_err());
    assert!(friedman(&[&same, &same, &same]).is_err());
    assert!(shapiro_wilk(&same).is_err());
    assert!(shapiro_wilk(&x[..2]).is_err());
    assert!(grubbs(&same).is_err());
    assert!(dixon_q(&same).is_err());
    assert!(correlation(&x, &same[..3], Correlation::Pearson, 0.95).is_err());
    assert!(correlation(&x, &same[..3], Correlation::Kendall, 0.95).is_err());
    assert!(histogram(&same, Binning::Scott).is_err());
    assert!(histogram(&[0.0, 1e12], Binning::Width(1.0)).is_err());
    assert!(kernel_density(&same, Bandwidth::Scott, 10).is_err());
    assert!(i_mr_chart(&same, &[]).is_err());
    assert!(capability(&[&x], None, None, 0.95).is_err());
    assert!(fisher_exact([[0, 0], [1, 2]], TwoSided, 0.95).is_err());
    assert!(kmeans(&[&same], 2, 1).is_err());
    let e = anova_two_way(&[1.0, 2.0, 3.0], &["a", "a", "b"], &["x", "y", "x"]).unwrap_err();
    assert_eq!(
        e.to_string(),
        "No values for b with y; a two-way ANOVA with interaction needs every combination."
    );
    assert_eq!(
        t_test_one(&[f64::INFINITY, 1.0], 0.0, TwoSided, 0.95),
        Err(Error::Infinite)
    );
}

#[test]
fn missing_values_are_left_out_and_counted() {
    assert_eq!(MISSING.to_bits(), exodus_model::MISSING.to_bits());
    let x = [1.0, MISSING, 3.0, f64::NAN, 5.0];
    let y = [2.0, 2.5, MISSING, 4.0, 7.0];
    let d = describe(&x, Quantile::Origin, 0.95).unwrap();
    assert_eq!((d.n, d.missing, d.mean), (3, 2, 3.0));
    let t = t_test_paired(&x, &y, TwoSided, 0.95).unwrap();
    assert_eq!((t.n, t.missing), (vec![2], 3));
}

#[test]
fn groups_and_rows() {
    let v = [1.0, 10.0, 3.0, MISSING];
    let l = ["a", "b", "a", "b"];
    let g = describe_groups(&v, &l, Quantile::Origin, 0.95).unwrap();
    assert_eq!(g[0].0, "a");
    assert_eq!(g[0].1.as_ref().unwrap().mean, 2.0);
    assert_eq!(g[1].1.as_ref().unwrap().missing, 1);
    let rows = describe_rows(&[&v, &[3.0, 4.0]], Quantile::Origin, 0.95);
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].as_ref().unwrap().mean, 2.0);
    assert!(rows[3].is_err());
}

#[test]
fn large_offset_and_tiny_variance() {
    let small = [1.0, 2.0, 3.0, 4.0, 6.0];
    let far: Vec<f64> = small.iter().map(|v| 1e12 + v / 1024.0).collect();
    let d = describe(&far, Quantile::Origin, 0.95).unwrap();
    let e = describe(&small, Quantile::Origin, 0.95).unwrap();
    // 1/1024 steps are exact near 1e12, so the spread survives exactly.
    assert!((d.sd.unwrap() * 1024.0 / e.sd.unwrap() - 1.0).abs() < 1e-12);
    assert!((d.skewness.unwrap() - e.skewness.unwrap()).abs() < 1e-10);
    assert!((d.kurtosis.unwrap() - e.kurtosis.unwrap()).abs() < 1e-10);
    let a = t_test_one(&small, 3.0, TwoSided, 0.95).unwrap();
    let b = t_test_one(&far, 1e12 + 3.0 / 1024.0, TwoSided, 0.95).unwrap();
    assert!((a.statistic - b.statistic).abs() < 1e-10);
    assert_eq!(
        describe(&[1e12; 3], Quantile::R7, 0.95).unwrap().sd,
        Some(0.0)
    );
}

#[test]
fn two_values() {
    let d = describe(&[1.0, 3.0], Quantile::Origin, 0.95).unwrap();
    assert_eq!(
        (d.median, d.q1, d.q3, d.skewness, d.mode),
        (2.0, 1.0, 3.0, None, None)
    );
    let t = t_test_two(&[1.0, 2.0], &[4.0, 6.0], false, TwoSided, 0.95).unwrap();
    assert!(t.p > 0.0 && t.p < 1.0);
    let t = mann_whitney(&[1.0, 2.0], &[4.0, 6.0], TwoSided, Compute::Auto, 0.95).unwrap();
    assert!((t.p - 1.0 / 3.0).abs() < 1e-12);
    assert_eq!(t.estimate.unwrap().ci, None);
}

/// A million values: every quantity that should take time linear in n or
/// n log n does.
#[test]
fn a_million_values() {
    let n = 1_000_000usize;
    let x: Vec<f64> = (0..n).map(|i| 1e9 + (i % 1000) as f64).collect();
    let y: Vec<f64> = (0..n).map(|i| ((i * 7919) % 1009) as f64).collect();
    let d = describe(&x, Quantile::Origin, 0.95).unwrap();
    assert_eq!(d.mean, 1e9 + 499.5);
    let want = (83333.25 * n as f64 / (n - 1) as f64).sqrt();
    assert!((d.sd.unwrap() / want - 1.0).abs() < 1e-12);
    for t in [
        t_test_two(&x, &y, false, TwoSided, 0.95).unwrap(),
        mann_whitney(&x, &y, TwoSided, Compute::Auto, 0.95).unwrap(),
        correlation(&x, &y, Correlation::Kendall, 0.95).unwrap(),
        anderson_darling(&x).unwrap(),
        lilliefors(&y).unwrap(),
        kolmogorov_smirnov_two(&x, &y).unwrap(),
    ] {
        assert!(t.p >= 0.0 && t.p <= 1.0 && t.statistic.is_finite(), "{t:?}");
    }
    histogram(&y, Binning::FreedmanDiaconis).unwrap();
    kernel_density(&y, Bandwidth::Silverman, 512).unwrap();
}

#[test]
fn rounding_is_not_data() {
    // Every difference is 0.1 on paper and a little off in binary.
    let a = [5.1, 4.9, 6.2, 5.8];
    let b = [5.0, 4.8, 6.1, 5.7];
    assert!(matches!(
        t_test_paired(&a, &b, TwoSided, 0.95),
        Err(Error::NoSpread(_))
    ));
    let t = wilcoxon_paired(&a, &b, TwoSided, Compute::Auto, 0.95).unwrap();
    assert_eq!(t.checks[0].statistic, Some(4.0), "all four tie");
    // Perfectly additive repeated measures have no error term.
    let first = [1.1, 2.2, 3.7, 4.1];
    let second = first.map(|v| v + 0.3);
    assert!(anova_repeated(&[&first, &second]).is_err());
}

#[test]
fn bad_arguments_and_extreme_values_are_refused() {
    let x = [1.0, 2.0, 4.0, 7.0];
    assert!(describe(&x, Quantile::Origin, 95.0).is_err());
    assert!(t_test_one(&x, f64::NAN, TwoSided, 0.95).is_err());
    assert!(t_test_one(&x, 0.0, TwoSided, 1.0).is_err());
    assert!(correlation(&x, &x, Correlation::Pearson, 0.0).is_err());
    assert!(describe(&[1e200, -1e200], Quantile::Origin, 0.95).is_err());
    assert!(t_test_one(&[1e-200, 2e-200], 0.0, TwoSided, 0.95).is_err());
    // A constant group cannot be checked for normality; that is said, not NaN.
    let t = t_test_two(&[2.0; 4], &x, false, TwoSided, 0.95).unwrap();
    let c = &t.checks[0];
    assert_eq!((c.statistic, c.p, c.holds), (None, None, None));
    assert!(t.p.is_finite());
}

#[test]
fn small_spearman_is_exact() {
    let t = correlation(&[1., 2., 3.], &[4., 5., 9.], Correlation::Spearman, 0.95).unwrap();
    assert_eq!(t.method, Method::Exact);
    assert!((t.p - 1.0 / 3.0).abs() < 1e-12);
}
