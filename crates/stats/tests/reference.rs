//! Against SciPy 1.18, statsmodels 0.15, scikit-learn, scikit-posthocs and
//! lifelines 0.30. Each literal was produced by the call named beside it.

use Alternative::{Greater, Less, TwoSided};
use exodus_stats::*;

const A: [f64; 11] = [5.1, 4.9, 6.2, 5.8, 5.5, 6.0, 4.7, 5.9, 6.4, 5.2, 5.6];
const B: [f64; 13] = [
    4.2, 4.8, 4.5, 5.3, 3.9, 4.6, 5.0, 4.1, 4.4, 4.9, 5.4, 3.7, 4.3,
];
const C: [f64; 10] = [6.1, 6.8, 7.2, 5.9, 6.6, 7.0, 6.3, 6.9, 7.4, 6.2];

fn all() -> Vec<f64> {
    [&A[..], &B, &C].concat()
}

#[track_caller]
fn close_to(got: f64, want: f64, rel: f64) {
    assert!(
        (got - want).abs() <= rel * want.abs().max(1e-300),
        "got {got:?}, want {want:?}"
    );
}

#[track_caller]
fn close(got: f64, want: f64) {
    close_to(got, want, 1e-9);
}

#[track_caller]
fn ci_of(e: &Option<Estimate>, lo: f64, hi: f64, rel: f64) {
    let c = e.as_ref().and_then(|e| e.ci).expect("interval");
    close_to(c.lo, lo, rel);
    close_to(c.hi, hi, rel);
}

#[test]
fn distributions() {
    use exodus_stats::dist::*;
    close(norm_sf(1.234), 0.10860145212152433); // st.norm.sf(1.234)
    close(norm_sf(8.0), 6.22096057427174e-16);
    close(norm_quantile(1e-10), -6.361340902404056); // st.norm.ppf
    close(norm_quantile(0.975), 1.959963984540054);
    close(chi2_sf(30.0, 4.0), 4.894437128029217e-06); // st.chi2.sf(30,4)
    close(chi2_quantile(0.025, 17.0), 7.5641864495775675);
    close(f_quantile(0.95, 3.0, 9.0), 3.8625483576247635);
    // st.studentized_range.sf(q,k,df) and .ppf
    close_to(
        studentized_range_sf(3.5, 3, 10.0),
        0.07710331083841038,
        1e-8,
    );
    close_to(studentized_range_sf(5.0, 6, 2.5), 0.19546390585734852, 1e-5);
    close_to(
        studentized_range_sf(2.0, 10, 100.0),
        0.9200115452581175,
        1e-8,
    );
    close_to(
        studentized_range_sf(8.0, 4, 30.0),
        2.0893492473916808e-05,
        1e-6,
    );
    close_to(
        studentized_range_critical(0.05, 3, 12.0),
        3.7729289657270124,
        1e-8,
    );
    close_to(
        studentized_range_critical(0.01, 5, 1000.0),
        4.615315921752706,
        1e-8,
    );
}

#[test]
fn t_tests() {
    // st.ttest_1samp(A, 5)
    let t = t_test_one(&A, 5.0, TwoSided, 0.95).unwrap();
    close(t.statistic, 3.4669854176401773);
    close(t.p, 0.006051562119430693);
    ci_of(&t.estimate, 5.2046507641089095, 5.940803781345637, 1e-9);
    // brentq on st.nct.cdf, divided by sqrt(n)
    ci_of(&t.effect, 0.28527409064740206, 1.7731173800726736, 1e-6);
    close(
        t_test_one(&A, 5.0, Less, 0.95).unwrap().p,
        0.9969742189402847,
    );
    // st.ttest_ind(A, B, equal_var=True / False)
    let t = t_test_two(&A, &B, true, TwoSided, 0.95).unwrap();
    close(t.statistic, 4.707344394561456);
    close(t.p, 0.00010726088685497855);
    ci_of(&t.estimate, 0.5743050554603507, 1.4788417976865036, 1e-9);
    let t = t_test_two(&A, &B, false, TwoSided, 0.95).unwrap();
    close(t.statistic, 4.685197319956804);
    close(t.p, 0.00012779943055751602);
    assert!(matches!(t.df, Df::One(d) if (d - 20.90659367033839).abs() < 1e-9));
    ci_of(&t.estimate, 0.5707853151480542, 1.4823615379988002, 1e-9);
    assert!(t.checks.iter().any(|c| c.kind == CheckKind::VarianceRatio));
    // st.ttest_rel(A, B[:11])
    let t = t_test_paired(&A, &B[..11], TwoSided, 0.95).unwrap();
    close(t.statistic, 3.8199300199930053);
    close(t.p, 0.0033739469179577338);
    ci_of(&t.estimate, 0.386400936635207, 1.4681445179102481, 1e-9);
}

#[test]
fn variances() {
    let g: [&[f64]; 3] = [&A, &B, &C];
    let t = levene(&g, false).unwrap(); // st.levene(center='mean')
    close(t.statistic, 0.041870891668302615);
    close(t.p, 0.9590477255444076);
    let t = levene(&g, true).unwrap(); // center='median'
    close(t.statistic, 0.03894651394615101);
    close(t.p, 0.9618491342439442);
    let t = bartlett(&g).unwrap(); // st.bartlett
    close(t.statistic, 0.07341943377547258);
    close(t.p, 0.9639559148625062);
    // F = var(A)/var(B), p from st.f, interval F / st.f.ppf
    let t = f_test_variances(&A, &B, TwoSided, 0.95).unwrap();
    close(t.statistic, 1.1144303578382588);
    close(t.p, 0.8464043516890973);
    ci_of(&t.estimate, 0.3303432338084357, 4.035291570261934, 1e-8);
}

#[test]
fn rank_tests() {
    // st.mannwhitneyu(A, B, method='exact' / 'asymptotic'). SciPy's exact
    // distribution ignores ties; these samples have few, so the conditional
    // one here differs slightly. Checked without ties below.
    let t = mann_whitney(&A, &B, TwoSided, Compute::Auto, 0.95).unwrap();
    assert_eq!(t.method, Method::Exact);
    close(t.statistic, 130.5);
    close_to(t.p, 0.0002964572556711472, 0.25);
    let t = mann_whitney(&A, &B, TwoSided, Compute::Approximate, 0.95).unwrap();
    assert_eq!(t.method, Method::NormalApproximation);
    close(t.p, 0.0006988625513861973);
    // st.wilcoxon(A - B[:11], method='exact' / 'asymptotic', correction=True)
    let t = wilcoxon_paired(&A, &B[..11], TwoSided, Compute::Auto, 0.95).unwrap();
    assert_eq!(t.method, Method::Exact);
    close_to(t.p, 0.0068359375, 0.25);
    let t = wilcoxon_paired(&A, &B[..11], TwoSided, Compute::Approximate, 0.95).unwrap();
    close(t.p, 0.009888922354075022);
    // st.binomtest(9, 11)
    let t = sign_test(&A, 5.0, TwoSided, 0.95).unwrap();
    close(t.p, 0.0654296875);
    let g: [&[f64]; 3] = [&A, &B, &C];
    let t = kruskal_wallis(&g).unwrap(); // st.kruskal
    close(t.statistic, 24.71983632387179);
    close(t.p, 4.287022328522701e-06);
    let t = friedman(&[&A[..10], &B[..10], &C]).unwrap(); // st.friedmanchisquare
    close(t.statistic, 18.200000000000017);
    close(t.p, 0.00011166580849011372);
}

/// Exact rank distributions against brute force over every arrangement, ties
/// included.
#[test]
fn exact_rank_p_by_enumeration() {
    let a = [1.0, 2.0, 2.0, 5.0, 7.0];
    let b = [2.0, 3.0, 5.0, 8.0, 9.0, 9.0];
    let all: Vec<f64> = a.iter().chain(&b).copied().collect();
    let rank = |v: f64| {
        let below = all.iter().filter(|&&x| x < v).count() as f64;
        let same = all.iter().filter(|&&x| x == v).count() as f64;
        below + (same + 1.0) / 2.0
    };
    let w: f64 = a.iter().map(|&v| rank(v)).sum();
    let (mut less, mut total) = (0, 0);
    for mask in 0u32..1 << 11 {
        if mask.count_ones() != 5 {
            continue;
        }
        let s: f64 = (0..11)
            .filter(|i| mask >> i & 1 == 1)
            .map(|i| rank(all[i]))
            .sum();
        total += 1;
        less += usize::from(s <= w + 1e-9);
    }
    let t = mann_whitney(&a, &b, Less, Compute::Auto, 0.95).unwrap();
    close(t.p, less as f64 / total as f64);
    // Signed rank: every pattern of signs.
    let d = [1.0, -1.0, 2.0, 2.0, 3.0, -4.0, 5.0, 6.0];
    let r = [1.5, 1.5, 3.5, 3.5, 5.0, 6.0, 7.0, 8.0];
    let w: f64 = d
        .iter()
        .zip(r)
        .filter(|(d, _)| **d > 0.0)
        .map(|x| x.1)
        .sum();
    let up = (0u32..256)
        .filter(|m| {
            let s: f64 = (0..8).filter(|i| m >> i & 1 == 1).map(|i| r[i]).sum();
            s >= w - 1e-9
        })
        .count();
    let t = wilcoxon_signed_rank(&d, 0.0, Greater, Compute::Auto, 0.95).unwrap();
    close(t.p, up as f64 / 256.0);
}

#[test]
fn anova() {
    let g: [&[f64]; 3] = [&A, &B, &C];
    let a = anova_one_way(&g).unwrap(); // st.f_oneway
    close(a.test.statistic, 45.38068973903025);
    close(a.test.p, 6.176011252446934e-10);
    let t = anova_welch(&g).unwrap(); // st.f_oneway(equal_var=False)
    close(t.statistic, 46.33125602555636);
    close(t.p, 2.975598591470739e-08);
}

/// statsmodels `anova_lm(ols('y ~ C(A,Sum)*C(B,Sum)'), typ=3)`, unbalanced.
#[test]
fn two_way() {
    let y = [
        4., 5., 6., 7., 8., 6., 7., 9., 5., 5., 6., 8., 9., 11., 10., 12., 13., 3., 4., 4., 7., 8.,
        9., 6.,
    ];
    let cells = [
        ("a", "x", 5),
        ("a", "y", 3),
        ("a", "z", 4),
        ("b", "x", 5),
        ("b", "y", 3),
        ("b", "z", 4),
    ];
    let a: Vec<&str> = cells.iter().flat_map(|c| vec![c.0; c.2]).collect();
    let b: Vec<&str> = cells.iter().flat_map(|c| vec![c.1; c.2]).collect();
    let t = anova_two_way(&y, &a, &b).unwrap();
    assert!(!t.balanced);
    for (row, ss, f, p) in [
        (0, 5.124113, 2.538552, 1.285049e-01),
        (1, 35.833333, 8.876147, 2.078344e-03),
        (2, 70.500000, 17.463303, 6.086760e-05),
    ] {
        close_to(t.table[row].ss, ss, 1e-6);
        close_to(t.table[row].f.unwrap(), f, 1e-6);
        close_to(t.table[row].p.unwrap(), p, 1e-6);
    }
    close_to(t.table[3].ss, 36.333333, 1e-6);
}

/// statsmodels `AnovaRM` and `pingouin.rm_anova(correction=True)`.
#[test]
fn repeated_measures() {
    let r = anova_repeated(&[&A[..10], &B[..10], &C]).unwrap();
    close_to(r.test.statistic, 42.795592, 1e-7);
    close_to(r.p_uncorrected, 1.443934e-07, 1e-6);
    close_to(r.epsilon_greenhouse_geisser, 0.754736, 1e-5);
    close_to(r.table[0].ss, 21.432667, 1e-6);
    close_to(r.table[2].ss, 4.507333, 1e-6);
    close_to(r.test.p, 0.000004, 0.5);
}

#[test]
fn comparisons() {
    let g: [&[f64]; 3] = [&A, &B, &C];
    // st.tukey_hsd(A, B, C), and equal_var=False for Games-Howell
    for (method, want) in [
        (
            Posthoc::Tukey,
            [
                [0.0001147598376274317, 0.4986593087376, 1.5544875444092545],
                [
                    0.00016157331582911105,
                    -1.630312376617518,
                    -0.5042330779279331,
                ],
                [
                    3.1416658163863076e-10,
                    -2.635869404039453,
                    -1.5518229036528528,
                ],
            ],
        ),
        (
            Posthoc::GamesHowell,
            [
                [
                    0.0003613810590923361,
                    0.4741075753552202,
                    1.5790392777916342,
                ],
                [
                    0.0004786284433195842,
                    -1.6490638260892077,
                    -0.48548162845624365,
                ],
                [
                    1.464067023171367e-08,
                    -2.636078914110218,
                    -1.5516133935820875,
                ],
            ],
        ),
    ] {
        let c = compare_means(&g, method, 0.95).unwrap();
        for (pair, [p, lo, hi]) in c.pairs.iter().zip(want) {
            close_to(pair.p, p, 1e-4);
            close_to(pair.ci.unwrap().lo, lo, 1e-7);
            close_to(pair.ci.unwrap().hi, hi, 1e-7);
        }
    }
    // The p values by scipy.integrate.quad over the same double integral to
    // 1e-10; st.dunnett (quasi Monte Carlo, 7 % off at p = 7e-5) gives the
    // intervals.
    let c = compare_means(&g, Posthoc::Dunnett(0), 0.95).unwrap();
    for (pair, (p, lo, hi)) in c.pairs.iter().zip([
        (
            7.781096270154675e-05,
            -1.5233557807196303,
            -0.5297910724272241,
        ),
        (
            0.00010967948105150837,
            0.5374362386676919,
            1.5971092158777593,
        ),
    ]) {
        close_to(pair.p, p, 1e-7);
        close_to(pair.ci.unwrap().lo, lo, 2e-3);
        close_to(pair.ci.unwrap().hi, hi, 2e-3);
    }
    // scikit_posthocs.posthoc_dunn([A, B, C])
    let d = dunn(&g, Adjust::None).unwrap();
    close(d.pairs[0].p, 0.009158682824055124);
    close(d.pairs[1].p, 0.020131411002674262);
    close(d.pairs[2].p, 7.336701942388832e-07);
    // statsmodels multipletests
    let p = [0.01, 0.04, 0.03, 0.005];
    for (how, want) in [
        (Adjust::Bonferroni, [0.04, 0.16, 0.12, 0.02]),
        (Adjust::Holm, [0.03, 0.06, 0.06, 0.02]),
        (
            Adjust::Sidak,
            [0.03940399, 0.15065344, 0.11470719, 0.019850499375],
        ),
    ] {
        for (got, want) in adjust_p(&p, how).into_iter().zip(want) {
            close(got, want);
        }
    }
    for m in [
        Posthoc::Bonferroni,
        Posthoc::Holm,
        Posthoc::Sidak,
        Posthoc::Scheffe,
        Posthoc::FisherLsd,
    ] {
        assert_eq!(compare_means(&g, m, 0.95).unwrap().pairs.len(), 3);
    }
}

#[test]
fn normality() {
    // st.shapiro
    let x = all();
    let bc = [&B[..], &C].concat();
    for (data, w, p) in [
        (&A[..], 0.971415838377428, 0.9004511526251697),
        (&bc, 0.9336507292250334, 0.13114456701436605),
        (&C[..3], 0.9758064516129036, 0.7017241478457664),
        (&C[..7], 0.9658757590628976, 0.8672685661189481),
        (&x, 0.9757672168623287, 0.6361288151333064),
    ] {
        let t = shapiro_wilk(data).unwrap();
        close_to(t.statistic, w, 1e-6);
        close_to(t.p, p, 1e-5);
    }
    // st.kstest(x, st.norm(mean, 1).cdf)
    let t = kolmogorov_smirnov_normal(&x, 5.5, 1.0).unwrap();
    close(t.statistic, 0.0786880587205146);
    close_to(t.p, 0.9734912474124066, 1e-8);
    let t = kolmogorov_smirnov_normal(&x, 6.3, 1.0).unwrap();
    close(t.statistic, 0.3175563661224856);
    close_to(t.p, 0.0015081279944881842, 1e-4);
    // st.ks_2samp(A, B, method='exact')
    let t = kolmogorov_smirnov_two(&A, &B).unwrap();
    close(t.statistic, 0.6643356643356644);
    close(t.p, 0.00575447570332481);
    // statsmodels lilliefors(pvalmethod='approx') and normal_ad
    let t = lilliefors(&x).unwrap();
    close(t.statistic, 0.0755927300072658);
    close_to(t.p, 0.8976377357891463, 0.03);
    let t = anderson_darling(&x).unwrap();
    close(t.statistic, 0.22301509239147066);
    close_to(t.p, 0.8118727752961831, 1e-6);
    // st.normaltest
    let t = dagostino(&x).unwrap();
    close(t.statistic, 2.734914438656002);
    close(t.p, 0.2547539200088537);
}

/// Rorabacher (1991), two-sided 95 % critical values of Q (r10), and the
/// printed Grubbs table (two-sided 5 %: n = 10 is 2.290).
#[test]
fn outliers() {
    for (n, q) in [
        (3, 0.970),
        (4, 0.829),
        (5, 0.710),
        (6, 0.625),
        (7, 0.568),
        (8, 0.526),
        (9, 0.493),
        (10, 0.466),
    ] {
        // A sample whose largest value sits `q` of the range above the next.
        let mut x: Vec<f64> = (0..n - 1)
            .map(|i| (1.0 - q) * i as f64 / (n - 2).max(1) as f64)
            .collect();
        x.push(1.0);
        let o = dixon_q(&x).unwrap();
        close_to(o.statistic, q, 1e-12);
        // The printed values carry three digits (at n = 6 a little low:
        // simulation gives p = 0.0515 there, as computed here).
        close_to(o.p, 0.05, if n == 6 { 0.035 } else { 0.015 });
        assert_eq!(o.index, n - 1);
    }
    let mut x = vec![-1.0; 4];
    x.extend([1.0; 5]);
    // Solve for the tenth value that gives G = 2.290.
    let mut lo = 1.0;
    let mut hi = 100.0;
    for _ in 0..100 {
        let mid = 0.5 * (lo + hi);
        x.truncate(9);
        x.push(mid);
        if grubbs(&x).unwrap().statistic < 2.290 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    close_to(grubbs(&x).unwrap().p, 0.05, 0.01);
}

#[test]
fn descriptive() {
    let x = [2.5, 3.1, 4.7, 4.7, 5.0, 6.2, 8.9, 12.4, 13.0];
    let d = describe(&x, Quantile::Origin, 0.95).unwrap();
    close(d.mean, 6.722222222222222);
    close(d.sd.unwrap(), 3.852848873813304);
    close(d.skewness.unwrap(), 0.8322950001864599); // st.skew(bias=False)
    close(d.kurtosis.unwrap(), -0.7458423207850768); // st.kurtosis(bias=False)
    close(d.geometric_mean.unwrap(), 5.815991928697856);
    assert_eq!(d.mode, Some((4.7, 2)));
    assert_eq!((d.q1, d.median, d.q3, d.mad), (4.7, 5.0, 8.9, 1.9));
    // np.percentile(method='averaged_inverted_cdf') and the default
    let d = describe(&x[..8], Quantile::Origin, 0.95).unwrap();
    close(d.q1, 3.9000000000000004);
    close(d.median, 4.85);
    close(d.q3, 7.550000000000001);
    let d = describe(&x[..8], Quantile::R7, 0.95).unwrap();
    close(d.q1, 4.3);
    close(d.q3, 6.875);
}

#[test]
fn pictures() {
    let x = all();
    // np.histogram(x, bins='sturges' / 'scott' / 'fd')
    for (rule, counts) in [
        (Binning::Sturges, vec![4, 5, 6, 5, 7, 3, 4]),
        (Binning::Scott, vec![8, 10, 10, 6]),
        (Binning::FreedmanDiaconis, vec![6, 8, 8, 7, 5]),
    ] {
        let h = histogram(&x, rule).unwrap();
        assert_eq!(h.counts, counts, "{rule:?}");
        close(h.edges[0], 3.7);
        close(h.edges[h.edges.len() - 1], 7.4);
    }
    let h = histogram(&[0.0, 0.5, 1.0, 2.0], Binning::Width(1.0)).unwrap();
    assert_eq!((h.edges, h.counts), (vec![0.0, 1.0, 2.0], vec![2, 2]));
    // st.gaussian_kde(A, bw_method=...) at 4.5, 5.5, 6.5
    for (bw, want) in [
        (
            Bandwidth::Scott,
            [0.18032025575619218, 0.5415560467253837, 0.25048185749101903],
        ),
        (
            Bandwidth::Silverman,
            [0.18416827757091958, 0.5404837655594331, 0.2535061414343843],
        ),
    ] {
        let d = kernel_density(&A, bw, 3).unwrap();
        for (i, at) in [4.5, 5.5, 6.5].into_iter().enumerate() {
            let h = d.bandwidth;
            let y: f64 = A
                .iter()
                .map(|&v| (-0.5 * ((at - v) / h as f64).powi(2)).exp())
                .sum::<f64>()
                / (11.0 * h * (2.0 * std::f64::consts::PI).sqrt());
            close(y, want[i]);
        }
    }
    let q = qq_normal(&A).unwrap();
    close(q.theoretical[5], 0.0);
    assert_eq!(q.sample[0], 4.7);
}

#[test]
fn relations() {
    let (x, y) = (&A[..], &B[..11]);
    let t = correlation(x, y, Correlation::Pearson, 0.95).unwrap(); // st.pearsonr
    close(t.estimate.as_ref().unwrap().value, -0.21336412214488537);
    close(t.p, 0.5287409338799888);
    ci_of(&t.estimate, -0.7209619180276379, 0.4432422699242968, 1e-9);
    let t = correlation(x, y, Correlation::Spearman, 0.95).unwrap(); // st.spearmanr
    close(t.effect.unwrap().value, -0.24545454545454545);
    close(t.p, 0.46692236698201633);
    let t = correlation(x, y, Correlation::Kendall, 0.95).unwrap(); // method='exact'
    assert_eq!(t.method, Method::Exact);
    close(t.effect.unwrap().value, -0.2);
    close(t.p, 0.4453821448613115);
    let x = [1., 2., 2., 3., 4., 5., 5., 5., 6., 7.];
    let y = [2., 1., 3., 3., 5., 4., 6., 6., 8., 7.];
    let t = correlation(&x, &y, Correlation::Kendall, 0.95).unwrap(); // 'asymptotic'
    close(t.effect.unwrap().value, 0.8097533639902196);
    close(t.p, 0.0017889794722248033);
    let m = correlation_matrix(&[&A[..10], &B[..10], &C], Correlation::Pearson, 0.95).unwrap();
    assert!(m[0][0].is_none() && m[0][2] == m[2][0]);

    let t = chi_square_goodness(&[18., 22., 30., 30.], None).unwrap(); // st.chisquare
    close(t.statistic, 4.32);
    close(t.p, 0.2289188643361048);
    let t = chi_square_independence(&[&[12., 7., 9.], &[5., 14., 11.]], false).unwrap();
    close(t.statistic, 5.353085901027075); // st.chi2_contingency(correction=False)
    close(t.p, 0.06880059054935045);
    close(t.effect.unwrap().value, 0.30380023782161003);
    let t = chi_square_independence(&[&[12., 7.], &[5., 14.]], true).unwrap();
    close(t.statistic, 3.831932773109244);
    close(t.p, 0.050284916060494296);
    // st.fisher_exact, and odds_ratio(kind='conditional') with its interval
    for (alt, p) in [
        (TwoSided, 0.034965034965034975),
        (Less, 0.9991258741258742),
        (Greater, 0.024475524475524483),
    ] {
        close(fisher_exact([[8, 2], [1, 5]], alt, 0.95).unwrap().p, p);
    }
    let t = fisher_exact([[8, 2], [1, 5]], TwoSided, 0.95).unwrap();
    close_to(t.estimate.as_ref().unwrap().value, 15.465819716920997, 1e-5);
    ci_of(&t.estimate, 1.0088492079476723, 1059.6394950862782, 1e-4);
}

/// scikit-learn `PCA` (signs fixed to the largest loading positive).
#[test]
fn multivariate() {
    let cols: [&[f64]; 3] = [&A[..10], &B[..10], &C];
    for (kind, values, first) in [
        (
            PcaMatrix::Covariance,
            [0.5188791770620693, 0.16872256496601104, 0.08862048019414158],
            [0.7228133751633536, -0.32043461715027804, 0.6122601414568121],
        ),
        (
            PcaMatrix::Correlation,
            [1.9030583536373082, 0.7644556607872982, 0.33248598557539505],
            [0.5939971583182715, -0.47821683019041206, 0.646897240087213],
        ),
    ] {
        let p = pca(&cols, kind).unwrap();
        for i in 0..3 {
            close(p.eigenvalues[i], values[i]);
            close(p.loadings[0][i], first[i]);
        }
        close(p.explained.iter().sum(), 1.0);
    }
    let x = [0.0, 0.1, 0.2, 10.0, 10.1, 10.2, f64::NAN];
    let y = [0.0, 0.1, 0.0, 5.0, 5.1, 5.0, 1.0];
    let k = kmeans(&[&x, &y], 2, 7).unwrap();
    assert_eq!(k.labels, [0, 0, 0, 1, 1, 1]);
    assert_eq!((k.sizes, k.missing, k.converged), (vec![3, 3], 1, true));
    close(k.centres[1][0], 10.1);
    assert_eq!(
        kmeans(&[&x, &y], 2, 7).unwrap(),
        kmeans(&[&x, &y], 2, 7).unwrap()
    );
}

/// Published constants (Montgomery, Table VI) and Nelson's rules.
#[test]
fn quality() {
    for (n, d2, d3, c) in [
        (2, 1.128, 0.853, 0.7979),
        (5, 2.326, 0.864, 0.9400),
        (10, 3.078, 0.797, 0.9727),
        (25, 3.931, 0.708, 0.9896),
    ] {
        let (m, s) = range_constants(n);
        assert!(
            (m - d2).abs() < 6e-4 && (s - d3).abs() < 6e-4,
            "{n} {m} {s}"
        );
        assert!((c4(n) - c).abs() < 6e-5);
    }
    let x = [10., 12., 11., 13., 12., MISSING, 11., 30.];
    let c = i_mr_chart(&x, &Rule::ALL).unwrap();
    // Moving ranges 2 1 2 1 and 19; none across the gap.
    close(c.dispersion.center, 5.0);
    close(c.sigma_within, 5.0 / range_constants(2).0);
    assert_eq!(c.location.points[5], None);
    assert_eq!(
        c.location.violations,
        [Violation {
            point: 7,
            rule: Rule::BeyondLimits
        }]
    );
    let run: Vec<Option<f64>> = (0..9).map(|i| Some(0.5 + 0.01 * i as f64)).collect();
    let v = check_rules(&run, 0.0, 1.0, &Rule::ALL);
    assert!(v.contains(&Violation {
        point: 8,
        rule: Rule::NineOneSide
    }));
    assert!(v.contains(&Violation {
        point: 5,
        rule: Rule::SixTrend
    }));
    let groups: [&[f64]; 3] = [&[1., 2., 3.], &[2., 3., 4.], &[3., 4., 5.]];
    let r = xbar_r_chart(&groups, &Rule::ALL).unwrap();
    let (d2, _) = range_constants(3);
    close(r.sigma_within, 2.0 / d2);
    close(r.location.ucl, 3.0 + 3.0 * 2.0 / d2 / 3f64.sqrt());
    let s = xbar_s_chart(&groups, &Rule::ALL).unwrap();
    close(s.sigma_within, 1.0 / c4(3));
    assert!(xbar_r_chart(&[&[1., 2.], &[1.]], &[]).is_err());

    let c = capability(&groups, Some(0.0), Some(9.0), 0.95).unwrap();
    // Pooled SD 1; overall SD sqrt(12 / 8).
    close(c.sigma_within, 1.0);
    close(c.sigma_overall, 1.5f64.sqrt());
    close(c.cp.unwrap().value, 1.5);
    close(c.cpk.value, 1.0);
    close(c.pp.unwrap().value, 1.5 / 1.5f64.sqrt());
    // Cp * sqrt(chi2.ppf(p, 6) / 6), st.chi2.ppf([.025, .975], 6)
    close_to(
        c.cp.unwrap().ci.lo,
        1.5 * (1.237344245791203f64 / 6.0).sqrt(),
        1e-9,
    );
    close_to(
        c.cp.unwrap().ci.hi,
        1.5 * (14.449375335447922f64 / 6.0).sqrt(),
        1e-9,
    );
    let one = capability(&groups, None, Some(9.0), 0.95).unwrap();
    assert!(one.cp.is_none());
    close(one.cpk.value, 2.0);
}

/// Nelson's "k of n" rules hold as soon as k points are there, also at the start of the
/// data and after a gap, where fewer than n points have been seen.
#[test]
fn zone_rules_at_the_start_and_after_a_gap() {
    let pts = [
        Some(2.5),
        Some(2.5),
        None,
        Some(-1.5),
        Some(-1.5),
        Some(-1.5),
        Some(-1.5),
    ];
    let v = check_rules(
        &pts,
        0.0,
        1.0,
        &[Rule::TwoOfThreeBeyond2, Rule::FourOfFiveBeyond1],
    );
    let at = |point, rule| Violation { point, rule };
    assert_eq!(
        v,
        [
            at(1, Rule::TwoOfThreeBeyond2),
            at(6, Rule::FourOfFiveBeyond1)
        ]
    );
}

/// AUC and DeLong's variance by the pairwise definition in NumPy.
#[test]
fn roc_curve() {
    let s = [
        0.1, 0.4, 0.35, 0.8, 0.65, 0.9, 0.2, 0.55, 0.55, 0.7, 0.3, 0.6,
    ];
    let l = [0, 0, 1, 1, 1, 1, 0, 0, 1, 1, 0, 0].map(|v| v == 1);
    let r = roc(&s, &l, true, 0.95).unwrap();
    close(r.auc, 0.875);
    close(r.se.unwrap(), 0.10430546308621437);
    assert_eq!(r.ci.unwrap().hi, 1.0);
    let flipped = s.map(|v| -v);
    close(roc(&flipped, &l, false, 0.95).unwrap().auc, 0.875);
    let perfect = roc(&[1., 2., 3., 4.], &[false, false, true, true], true, 0.95).unwrap();
    assert_eq!((perfect.auc, perfect.se, perfect.ci), (1.0, None, None));
}

/// lifelines `KaplanMeierFitter`, `logrank_test`, `multivariate_logrank_test`
/// on the leukaemia remission data of Freireich et al. (1963).
#[test]
fn survival() {
    let t1 = [
        6., 6., 6., 6., 7., 9., 10., 10., 11., 13., 16., 17., 19., 20., 22., 23., 25., 32., 32.,
        34., 35.,
    ];
    let e1 = [
        1, 1, 1, 0, 1, 0, 1, 0, 0, 1, 1, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0,
    ]
    .map(|v| v == 1);
    let t2 = [
        1., 1., 2., 2., 3., 4., 4., 5., 5., 8., 8., 8., 8., 11., 11., 12., 12., 15., 17., 22., 23.,
    ];
    let e2 = [true; 21];
    let k = kaplan_meier(&t1, &e1, 0.95).unwrap();
    assert_eq!((k.median, k.n, k.events), (Some(23.0), 21, 9));
    let at = |t: f64| *k.steps.iter().find(|s| s.time == t).unwrap();
    close_to(at(6.0).survival, 0.857143, 1e-6);
    close_to(at(23.0).survival, 0.448179, 1e-6);
    close_to(at(6.0).ci.unwrap().lo, 0.619718, 1e-6);
    close_to(at(6.0).ci.unwrap().hi, 0.951552, 1e-6);
    close_to(at(22.0).ci.unwrap().lo, 0.267779, 1e-5);
    let t = log_rank(&[(&t1, &e1), (&t2, &e2)], 0.95).unwrap();
    close(t.statistic, 16.79294098921654);
    close(t.p, 4.1688091093345315e-05);
    let e3 = [true; 10];
    let t = log_rank(&[(&t1, &e1), (&t2, &e2), (&C, &e3)], 0.95).unwrap();
    close(t.statistic, 24.5150591302895);
    close(t.p, 4.749222843754542e-06);
}

/// The Hodges-Lehmann interval is the set of shifts the exact test does not
/// reject: just inside its ends p is above 0.05, just outside it is not.
#[test]
fn hodges_lehmann_intervals_invert_the_tests() {
    let e = 1e-6;
    let t = mann_whitney(&A, &C, TwoSided, Compute::Auto, 0.95).unwrap();
    // Irrational offsets keep the shifted values free of ties.
    let a: Vec<f64> = (0..A.len())
        .map(|i| A[i] + (i as f64 * 0.7).sin() * 1e-3)
        .collect();
    let c: Vec<f64> = (0..C.len())
        .map(|i| C[i] + (i as f64 * 1.3).cos() * 1e-3)
        .collect();
    let u = mann_whitney(&a, &c, TwoSided, Compute::Auto, 0.95).unwrap();
    let ci = u.estimate.unwrap().ci.unwrap();
    assert!((ci.lo - t.estimate.unwrap().ci.unwrap().lo).abs() < 0.01);
    let p = |shift: f64| {
        let moved: Vec<f64> = a.iter().map(|v| v - shift).collect();
        mann_whitney(&moved, &c, TwoSided, Compute::Auto, 0.95)
            .unwrap()
            .p
    };
    assert!(p(ci.lo + e) > 0.05 && p(ci.hi - e) > 0.05);
    assert!(p(ci.lo - e) <= 0.05 && p(ci.hi + e) <= 0.05);
    let w = wilcoxon_signed_rank(&a, 5.0, TwoSided, Compute::Auto, 0.95).unwrap();
    let ci = w.estimate.unwrap().ci.unwrap();
    let p = |mu: f64| {
        wilcoxon_signed_rank(&a, mu, TwoSided, Compute::Auto, 0.95)
            .unwrap()
            .p
    };
    assert!(p(ci.lo + e) > 0.05 && p(ci.hi - e) > 0.05);
    assert!(p(ci.lo - e) <= 0.05 && p(ci.hi + e) <= 0.05);
}

/// Every branch of the Kolmogorov distribution against `st.kstwo.sf(d, n)`.
#[test]
fn kolmogorov_large_n() {
    for (n, d, want, rel) in [
        (10, 0.35, 0.1339605462624991, 1e-8),
        (100, 0.06, 0.8428847956274123, 1e-8),
        (100, 0.2, 0.0005551927327982487, 1e-5),
        (1000, 0.02, 0.8108971656895577, 1e-6),
        (1000, 0.06, 0.001428597887952891, 1e-4),
        (3000, 0.02, 0.17889813623188966, 1e-3),
        (3000, 0.04, 0.0001315351297447678, 1e-3),
    ] {
        // A sample whose largest distance from the normal CDF is d: the
        // quantiles of the uniform grid, shifted down by d.
        let x: Vec<f64> = (0..n)
            .map(|i| {
                let u = ((i as f64 + 0.5) / n as f64 - (d - 0.5 / n as f64)).clamp(1e-12, 1.0);
                exodus_stats::dist::norm_quantile(u.min(1.0 - 1e-12))
            })
            .collect();
        let t = kolmogorov_smirnov_normal(&x, 0.0, 1.0).unwrap();
        close_to(t.statistic, d, 1e-9);
        close_to(t.p, want, rel);
    }
}

/// Constants of the control charts as NIST/SEMATECH e-Handbook 6.3.2.1 tables them
/// (A2, D3, D4 for subgroups of 2 to 10), and d2, c4 by numerical integration in SciPy
/// (`integrate.quad` of the range's distribution; `special.gammaln`).
#[test]
fn control_chart_constants_against_nist_and_scipy() {
    #[rustfmt::skip]
    let table = [
        (2, 1.880, 0.0, 3.267, std::f64::consts::FRAC_2_SQRT_PI, 0.7978845608),
        (3, 1.023, 0.0, 2.575, 1.6925687506, 0.8862269255),
        (4, 0.729, 0.0, 2.282, 2.0587507460, 0.9213177319),
        (5, 0.577, 0.0, 2.115, 2.3259289473, 0.9399856030),
        (6, 0.483, 0.0, 2.004, 2.5344127212, 0.9515328619),
        (7, 0.419, 0.076, 1.924, 2.7043567512, 0.9593687887),
        (8, 0.373, 0.136, 1.864, 2.8472006121, 0.9650304561),
        (9, 0.337, 0.184, 1.816, 2.9700263244, 0.9693106997),
        (10, 0.308, 0.223, 1.777, 3.0775054617, 0.9726592741),
    ];
    for (n, a2, d3_low, d4_high, d2, c) in table {
        let (m, s) = range_constants(n);
        close_to(m, d2, 1e-8);
        close_to(c4(n), c, 1e-9);
        let got = [
            3.0 / (m * (n as f64).sqrt()),
            (1.0 - 3.0 * s / m).max(0.0),
            1.0 + 3.0 * s / m,
        ];
        for (got, want) in got.into_iter().zip([a2, d3_low, d4_high]) {
            // The table rounds to three decimals.
            assert!((got - want).abs() < 6e-4, "{n}: {got} {want}");
        }
    }
}

/// The generator of the reference script: a linear congruential sequence, twelve of its
/// values summed for one roughly normal value. Exact in both languages.
fn normal_like(seed: u64, count: usize) -> Vec<f64> {
    let mut state = seed;
    (0..count)
        .map(|_| {
            let sum: u64 = (0..12)
                .map(|_| {
                    state = (state * 1_103_515_245 + 12_345) % (1 << 31);
                    state
                })
                .sum();
            sum as f64 / (1u64 << 31) as f64 - 6.0
        })
        .collect()
}

/// Limits and capability of twelve subgroups of five, computed from the handbook's formulas
/// with NumPy and SciPy (`stats.chi2.ppf`, `stats.norm.ppf`, Bissell 1990 for Cpk).
#[test]
fn subgroup_charts_and_capability_against_scipy() {
    let x: Vec<f64> = normal_like(7, 60).iter().map(|v| 10.0 + 0.2 * v).collect();
    let groups: Vec<&[f64]> = x.chunks(5).collect();
    let r = xbar_r_chart(&groups, &Rule::ALL).unwrap();
    close(r.location.center, 10.004584190485378);
    close(r.location.ucl, 10.266660870926836);
    close(r.dispersion.center, 0.45434794736405193);
    close(r.dispersion.ucl, 0.9607183462773612);
    let s = xbar_s_chart(&groups, &Rule::ALL).unwrap();
    close(s.location.ucl, 10.278877829613851);
    close(s.dispersion.center, 0.19217667975361463);
    close(s.dispersion.ucl, 0.40145667440574556);
    let c = capability(&groups, Some(9.4), Some(10.5), 0.95).unwrap();
    let check = |i: Index, value: f64, lo: f64, hi: f64| {
        close(i.value, value);
        close(i.ci.lo, lo);
        close(i.ci.hi, hi);
    };
    close(c.sigma_within, 0.20092028348207192);
    close(c.sigma_overall, 0.20929186195920657);
    check(
        c.cp.unwrap(),
        0.9124680204310586,
        0.7303842668649169,
        1.0941897608707303,
    );
    check(
        c.cpk,
        0.8219110599964713,
        0.6371258069106448,
        1.0066963130822977,
    );
    check(
        c.pp.unwrap(),
        0.8759697181587839,
        0.7182069812411417,
        1.0334291275366707,
    );
    check(
        c.ppk,
        0.7890349946035106,
        0.6235610780576851,
        0.954508911149336,
    );
}

/// Nelson's eight rules against a second implementation written from their wording in
/// NumPy, on 6000 points with stretches that hug, shift, alternate and trend: the number of
/// points each rule marks, and the sum of their positions.
#[test]
fn nelson_rules_against_a_second_implementation() {
    let z: Vec<Option<f64>> = normal_like(11, 6000)
        .into_iter()
        .enumerate()
        .map(|(i, v)| {
            Some(match (i / 200) % 5 {
                1 => v * 0.4,
                2 => v + 1.2,
                3 => v * 0.3 + if i % 2 == 1 { 1.6 } else { -1.6 },
                4 => v * 0.1 + (i % 12) as f64 * 0.25 - 1.4,
                _ => v,
            })
        })
        .collect();
    let found = check_rules(&z, 0.0, 1.0, &Rule::ALL);
    let want = [
        (46, 132178),
        (342, 1065089),
        (580, 1982265),
        (1177, 3725332),
        (91, 306349),
        (272, 850186),
        (975, 2748718),
        (982, 3055037),
    ];
    for (rule, want) in Rule::ALL.into_iter().zip(want) {
        let at = found.iter().filter(|v| v.rule == rule).map(|v| v.point);
        assert_eq!((at.clone().count(), at.sum::<usize>()), want, "{rule:?}");
    }
}

/// SciPy `stats.gaussian_kde` with Scott's, Silverman's and a given bandwidth, on the grid
/// of `kernel_density`; above 20000 values the engine bins first.
#[test]
fn kernel_density_against_scipy() {
    let mut x: Vec<f64> = normal_like(3, 50).iter().map(|v| 5.0 + v).collect();
    for v in &mut x[25..] {
        *v += 4.0;
    }
    #[rustfmt::skip]
    let cases = [
        (Bandwidth::Scott, 0.9774781648849656, [0.00010978323718657325, 0.0690776335419739, 0.13536111569028852, 0.07739409491265938, 0.0001628942418159342]),
        (Bandwidth::Silverman, 1.0353681763507976, [0.00010666751553553955, 0.0651302250515309, 0.13636021911148588, 0.07358130600521076, 0.00016080320372556119]),
        (Bandwidth::Given(0.3), 0.3, [0.00029573523448682567, 0.1948439283128366, 0.07979528407748195, 0.11497465566647701, 0.00030296385760318]),
    ];
    for (bandwidth, h, want) in cases {
        let d = kernel_density(&x, bandwidth, 256).unwrap();
        close(d.bandwidth, h);
        for (i, want) in [0, 64, 128, 190, 255].into_iter().zip(want) {
            close_to(d.y[i], want, 1e-9);
        }
    }
    let big = normal_like(5, 30_000);
    let d = kernel_density(&big, Bandwidth::Scott, 256).unwrap();
    close(d.bandwidth, 0.1276734024097562);
    for (i, want) in [
        (100, 0.2207517880591639),
        (128, 0.3796263702123516),
        (160, 0.2510344613047966),
    ] {
        close_to(d.y[i], want, 1e-4);
    }
}
