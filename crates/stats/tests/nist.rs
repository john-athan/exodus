//! NIST Statistical Reference Datasets: univariate summaries and one-way
//! ANOVA, against the certified values.
//! https://www.itl.nist.gov/div898/strd/

use exodus_stats::*;
use std::fs;
use std::path::PathBuf;

/// Lines of a dataset file, from the crate's own data or from `fit`'s.
fn lines(rel: &str) -> Vec<String> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel);
    fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .lines()
        .map(str::to_string)
        .collect()
}

/// Digits of agreement.
fn digits(got: f64, certified: f64) -> f64 {
    if got == certified {
        return 15.0;
    }
    -((got - certified) / certified).abs().log10()
}

#[test]
fn univariate() {
    // (name, certified mean, certified SD, digits the f64 input allows for SD)
    let sets = [
        ("PiDigits", 4.53480000000000, 2.86733906028871, 14.0),
        ("Lottery", 518.958715596330, 291.699727470969, 14.0),
        ("Lew", -177.435000000000, 277.332168044316, 14.0),
        ("Mavro", 2.00185600000000, 0.000429123454003053, 12.0),
        ("Michelso", 299.852400000000, 0.0790105478190518, 12.0),
        ("NumAcc1", 10000002.0, 1.0, 14.0),
        ("NumAcc2", 1.2, 0.1, 14.0),
        // The values differ in their last places only, which f64 rounds.
        ("NumAcc3", 1000000.2, 0.1, 9.0),
        ("NumAcc4", 10000000.2, 0.1, 8.0),
    ];
    for (name, mean, sd, need) in sets {
        let x: Vec<f64> = lines(&format!("../fit/tests/data/nist/{name}.dat"))
            .iter()
            .skip(60)
            .filter_map(|l| l.split_whitespace().next()?.parse().ok())
            .collect();
        let d = describe(&x, Quantile::Origin, 0.95).unwrap();
        assert!(
            digits(d.mean, mean) >= 14.0,
            "{name} mean {} {mean}",
            d.mean
        );
        assert!(
            digits(d.sd.unwrap(), sd) >= need,
            "{name} sd {:?} {sd}",
            d.sd
        );
    }
}

struct Certified {
    between: f64,
    within: f64,
    f: f64,
    r_squared: f64,
    residual_sd: f64,
}

fn check(name: &str, groups: &[Vec<f64>], c: Certified, need: f64) {
    let refs: Vec<&[f64]> = groups.iter().map(Vec::as_slice).collect();
    let a = anova_one_way(&refs).unwrap();
    for (what, got, cert) in [
        ("between SS", a.table[0].ss, c.between),
        ("within SS", a.table[1].ss, c.within),
        ("F", a.test.statistic, c.f),
        ("R squared", a.r_squared, c.r_squared),
        ("residual SD", a.residual_sd, c.residual_sd),
    ] {
        let d = digits(got, cert);
        assert!(d >= need, "{name} {what}: {got} vs {cert} ({d:.1} digits)");
    }
}

/// The `group value` rows after line 60.
fn grouped(rel: &str) -> Vec<Vec<f64>> {
    let mut groups: Vec<Vec<f64>> = Vec::new();
    for l in lines(rel).iter().skip(60) {
        let mut it = l.split_whitespace();
        let (Some(g), Some(v)) = (it.next(), it.next()) else {
            continue;
        };
        let g: usize = g.parse().unwrap();
        groups.resize(groups.len().max(g), Vec::new());
        groups[g - 1].push(v.parse().unwrap());
    }
    groups
}

#[test]
fn anova_observed() {
    check(
        "SiRstv",
        &grouped("tests/data/SiRstv.dat"),
        Certified {
            between: 5.11462616000000E-02,
            within: 2.16636560000000E-01,
            f: 1.18046237440255,
            r_squared: 1.90999039051129E-01,
            residual_sd: 1.04076068334656E-01,
        },
        12.0,
    );
    // Ten digit values that differ in the last three: f64 keeps about 9.
    check(
        "AtmWtAg",
        &grouped("tests/data/AtmWtAg.dat"),
        Certified {
            between: 3.63834187500000E-09,
            within: 1.04951729166667E-08,
            f: 1.59467335677930E+01,
            r_squared: 2.57426544538321E-01,
            residual_sd: 1.51048314446410E-05,
        },
        8.0,
    );
}

/// SmLs01 to SmLs09 are generated data with a fixed pattern (nine groups of
/// 21, 201 or 2001 values after 1, 7 or 13 constant digits), rebuilt here
/// from the decimal text so that the values round as they do from the files.
#[test]
fn anova_simon_lesage() {
    for (set, (lead, need)) in [("", 13.0), ("100000", 9.0), ("100000000000", 3.0)]
        .into_iter()
        .enumerate()
    {
        for (size, (n, between, within, f, r2)) in [
            (21, 1.68, 1.8, 21.0, 4.82758620689655E-01),
            (201, 16.08, 18.0, 201.0, 4.71830985915493E-01),
            (2001, 160.08, 180.0, 2001.0, 4.70712773465067E-01),
        ]
        .into_iter()
        .enumerate()
        {
            let value = |tenth: u32| -> f64 {
                let int = if lead.is_empty() {
                    "1".to_string()
                } else {
                    format!("{lead}0")
                };
                format!("{int}.{tenth}").parse().unwrap()
            };
            let groups: Vec<Vec<f64>> = (0..9)
                .map(|g| {
                    let mid = [4, 3, 5, 3, 5, 3, 5, 3, 5][g];
                    (0..n)
                        .map(|i| match i {
                            0 => value(mid),
                            i if i % 2 == 1 => value(mid - 1),
                            _ => value(mid + 1),
                        })
                        .collect()
                })
                .collect();
            check(
                &format!("SmLs0{}", set * 3 + size + 1),
                &groups,
                Certified {
                    between,
                    within,
                    f,
                    r_squared: r2,
                    residual_sd: 0.1,
                },
                need,
            );
        }
    }
}
