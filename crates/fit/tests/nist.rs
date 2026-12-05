//! NIST Statistical Reference Datasets: every certified value of the 27
//! nonlinear, 11 linear and 9 univariate datasets, as log relative error.
//! Run with `-- --nocapture` to see the tables.

use ordinate_fit::{
    Data, FitSettings, LinearOptions, Param, Precision, Termination, Weighting, fit, linear_fit,
    summarize, summarize_wide,
};
use std::f64::consts::PI;
use std::path::PathBuf;

fn read(name: &str) -> (Vec<String>, Vec<Vec<f64>>) {
    let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    path.push("tests/data/nist");
    path.push(format!("{name}.dat"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let lines: Vec<String> = text.lines().map(str::to_string).collect();
    // The header is 60 lines; everything after it that is all numbers is data.
    let rows = lines
        .iter()
        .skip(60)
        .filter_map(|l| {
            let v: Option<Vec<f64>> = l.split_whitespace().map(|t| t.parse().ok()).collect();
            v.filter(|v| !v.is_empty())
        })
        .collect();
    (lines, rows)
}

fn num(tok: &str) -> f64 {
    tok.parse().unwrap_or_else(|_| panic!("bad number {tok:?}"))
}

/// Log relative error, capped at 15; absolute error when the certified value is 0.
fn lre(est: f64, cert: f64) -> f64 {
    if !est.is_finite() {
        return 0.0;
    }
    let e = if cert == 0.0 {
        est.abs()
    } else {
        ((est - cert) / cert).abs()
    };
    if e == 0.0 {
        15.0
    } else {
        (-e.log10()).clamp(0.0, 15.0)
    }
}

// ---------------------------------------------------------------- nonlinear

type F = Box<dyn Fn(&[f64], &[f64]) -> f64>;

fn nl_model(name: &str) -> F {
    match name {
        "Misra1a" | "BoxBOD" => Box::new(|x, b| b[0] * (1.0 - (-b[1] * x[0]).exp())),
        "Chwirut1" | "Chwirut2" => Box::new(|x, b| (-b[0] * x[0]).exp() / (b[1] + b[2] * x[0])),
        "Lanczos1" | "Lanczos2" | "Lanczos3" => Box::new(|x, b| {
            b[0] * (-b[1] * x[0]).exp() + b[2] * (-b[3] * x[0]).exp() + b[4] * (-b[5] * x[0]).exp()
        }),
        "Gauss1" | "Gauss2" | "Gauss3" => Box::new(|x, b| {
            b[0] * (-b[1] * x[0]).exp()
                + b[2] * (-(x[0] - b[3]).powi(2) / b[4].powi(2)).exp()
                + b[5] * (-(x[0] - b[6]).powi(2) / b[7].powi(2)).exp()
        }),
        "DanWood" => Box::new(|x, b| b[0] * x[0].powf(b[1])),
        "Misra1b" => Box::new(|x, b| b[0] * (1.0 - (1.0 + b[1] * x[0] / 2.0).powi(-2))),
        "Misra1c" => Box::new(|x, b| b[0] * (1.0 - (1.0 + 2.0 * b[1] * x[0]).powf(-0.5))),
        "Misra1d" => Box::new(|x, b| b[0] * b[1] * x[0] / (1.0 + b[1] * x[0])),
        "Kirby2" => Box::new(|x, b| {
            (b[0] + b[1] * x[0] + b[2] * x[0] * x[0]) / (1.0 + b[3] * x[0] + b[4] * x[0] * x[0])
        }),
        "Hahn1" | "Thurber" => Box::new(|x, b| {
            let x = x[0];
            (b[0] + b[1] * x + b[2] * x * x + b[3] * x.powi(3))
                / (1.0 + b[4] * x + b[5] * x * x + b[6] * x.powi(3))
        }),
        // Fitted to log(y); the test takes the log of the data.
        "Nelson" => Box::new(|x, b| b[0] - b[1] * x[0] * (-b[2] * x[1]).exp()),
        "MGH17" => {
            Box::new(|x, b| b[0] + b[1] * (-x[0] * b[3]).exp() + b[2] * (-x[0] * b[4]).exp())
        }
        "Roszman1" => Box::new(|x, b| b[0] - b[1] * x[0] - (b[2] / (x[0] - b[3])).atan() / PI),
        "ENSO" => Box::new(|x, b| {
            let x = x[0];
            b[0] + b[1] * (2.0 * PI * x / 12.0).cos()
                + b[2] * (2.0 * PI * x / 12.0).sin()
                + b[4] * (2.0 * PI * x / b[3]).cos()
                + b[5] * (2.0 * PI * x / b[3]).sin()
                + b[7] * (2.0 * PI * x / b[6]).cos()
                + b[8] * (2.0 * PI * x / b[6]).sin()
        }),
        "MGH09" => {
            Box::new(|x, b| b[0] * (x[0] * x[0] + x[0] * b[1]) / (x[0] * x[0] + x[0] * b[2] + b[3]))
        }
        "Rat42" => Box::new(|x, b| b[0] / (1.0 + (b[1] - b[2] * x[0]).exp())),
        "MGH10" => Box::new(|x, b| b[0] * (b[1] / (x[0] + b[2])).exp()),
        "Eckerle4" => {
            Box::new(|x, b| (b[0] / b[1]) * (-0.5 * ((x[0] - b[2]) / b[1]).powi(2)).exp())
        }
        "Rat43" => Box::new(|x, b| b[0] / (1.0 + (b[1] - b[2] * x[0]).exp()).powf(1.0 / b[3])),
        "Bennett5" => Box::new(|x, b| b[0] * (b[1] + x[0]).powf(-1.0 / b[2])),
        _ => panic!("no model for {name}"),
    }
}

const NONLINEAR: [&str; 27] = [
    "Misra1a", "Chwirut2", "Chwirut1", "Lanczos3", "Gauss1", "Gauss2", "DanWood", "Misra1b",
    "Kirby2", "Hahn1", "Nelson", "MGH17", "Lanczos1", "Lanczos2", "Gauss3", "Misra1c", "Misra1d",
    "Roszman1", "ENSO", "MGH09", "Thurber", "BoxBOD", "Rat42", "MGH10", "Eckerle4", "Rat43",
    "Bennett5",
];

struct NlCert {
    start1: Vec<f64>,
    start2: Vec<f64>,
    value: Vec<f64>,
    sd: Vec<f64>,
    rss: f64,
    rsd: f64,
    dof: usize,
}

fn nl_cert(lines: &[String]) -> NlCert {
    let mut c = NlCert {
        start1: vec![],
        start2: vec![],
        value: vec![],
        sd: vec![],
        rss: 0.0,
        rsd: 0.0,
        dof: 0,
    };
    for l in lines.iter().take(60) {
        let t = l.trim();
        if let Some((lhs, rhs)) = t.split_once('=') {
            let lhs = lhs.trim();
            if lhs.len() >= 2
                && lhs.starts_with('b')
                && lhs[1..].chars().all(|ch| ch.is_ascii_digit())
            {
                let v: Vec<f64> = rhs.split_whitespace().map(num).collect();
                assert_eq!(v.len(), 4, "{t}");
                c.start1.push(v[0]);
                c.start2.push(v[1]);
                c.value.push(v[2]);
                c.sd.push(v[3]);
            }
        } else if let Some(r) = t.strip_prefix("Residual Sum of Squares:") {
            c.rss = num(r.trim());
        } else if let Some(r) = t.strip_prefix("Residual Standard Deviation:") {
            c.rsd = num(r.trim());
        } else if let Some(r) = t.strip_prefix("Degrees of Freedom:") {
            c.dof = r.trim().parse().unwrap();
        }
    }
    c
}

struct NlRow {
    name: &'static str,
    start: u8,
    converged: bool,
    termination: Termination,
    lre_par: f64,
    lre_se: f64,
    lre_rsd: f64,
    lre_rss: f64,
    iterations: usize,
    errors_withheld: bool,
}

impl NlRow {
    fn worst(&self) -> f64 {
        self.lre_par
            .min(self.lre_se)
            .min(self.lre_rsd)
            .min(self.lre_rss)
    }
}

fn run_nl(name: &'static str, start: u8) -> NlRow {
    let (lines, rows) = read(name);
    let cert = nl_cert(&lines);
    let n_x = rows[0].len() - 1;
    let ln_y = name == "Nelson";
    let y: Vec<f64> = rows
        .iter()
        .map(|r| if ln_y { r[0].ln() } else { r[0] })
        .collect();
    let x: Vec<f64> = rows.iter().flat_map(|r| r[1..].to_vec()).collect();
    // (NIST prints 9 as the degrees of freedom of Rat43; 15 - 4 = 11 is what its RSD uses.)
    let _ = cert.dof;
    let data = Data::multi(x, n_x, y);
    let model = nl_model(name);
    let init = if start == 1 {
        &cert.start1
    } else {
        &cert.start2
    };
    let params: Vec<Param> = init.iter().map(|&v| Param::new(v)).collect();
    let r = fit(
        &model,
        &data,
        &params,
        &Weighting::None,
        &FitSettings::default(),
    )
    .unwrap();
    let lre_par = (0..params.len())
        .map(|j| lre(r.params[j], cert.value[j]))
        .fold(15.0, f64::min);
    let lre_se = (0..params.len())
        .map(|j| r.std_errors[j].map_or(0.0, |s| lre(s, cert.sd[j])))
        .fold(15.0, f64::min);
    NlRow {
        name,
        start,
        converged: r.converged,
        termination: r.termination,
        lre_par,
        lre_se,
        lre_rsd: r.residual_std_dev.map_or(0.0, |s| lre(s, cert.rsd)),
        lre_rss: lre(r.chi2, cert.rss),
        iterations: r.iterations,
        errors_withheld: r.errors_withheld.is_some()
            && r.std_errors.iter().all(Option::is_none)
            && r.covariance.is_none(),
    }
}

#[test]
fn nonlinear_suite() {
    let mut rows = Vec::new();
    for name in NONLINEAR {
        for start in [1, 2] {
            rows.push(run_nl(name, start));
        }
    }
    println!("\nNIST nonlinear: LRE of parameters / std errors / residual SD / RSS");
    println!(
        "{:<10} {:>5} {:<28} {:>5} {:>6} {:>6} {:>6} {:>6}",
        "dataset", "start", "termination", "iter", "par", "se", "rsd", "rss"
    );
    let mut failures = Vec::new();
    for r in &rows {
        println!(
            "{:<10} {:>5} {:<28} {:>5} {:>6.2} {:>6.2} {:>6.2} {:>6.2}",
            r.name,
            r.start,
            format!("{:?}", r.termination),
            r.iterations,
            r.lre_par,
            r.lre_se,
            r.lre_rsd,
            r.lre_rss
        );
        if r.name == "Lanczos1" {
            // Residuals of 1e-13 on data of size 1 are at the f64 noise floor:
            // RSS and standard errors cannot reach LRE 6. The fit says so
            // (NoiseFloor: converged, errors withheld); parameters are exact.
            let ok = if r.start == 2 { r.converged } else { true };
            let withheld_ok =
                !r.converged || (r.termination == Termination::NoiseFloor && r.errors_withheld);
            if !ok || !withheld_ok || (r.converged && r.lre_par < 6.0) {
                failures.push(format!(
                    "Lanczos1 start {}: {:?}, par LRE {:.2}",
                    r.start, r.termination, r.lre_par
                ));
            }
        } else if r.start == 2 && !(r.converged && r.worst() >= 6.0) {
            failures.push(format!(
                "{} start 2: converged={} worst LRE {:.2} ({:?})",
                r.name,
                r.converged,
                r.worst(),
                r.termination
            ));
        }
        if r.start == 1 && r.name != "Lanczos1" && r.converged && r.worst() < 6.0 {
            failures.push(format!(
                "{} start 1: CONVERGED with worst LRE {:.2} ({:?})",
                r.name,
                r.worst(),
                r.termination
            ));
        }
    }
    let s1: Vec<_> = rows.iter().filter(|r| r.start == 1).collect();
    let s2: Vec<_> = rows.iter().filter(|r| r.start == 2).collect();
    let ok1 = s1
        .iter()
        .filter(|r| r.converged && r.worst() >= 6.0)
        .count();
    println!(
        "start 1: {ok1}/27 reach LRE>=6, {} honestly non-converged; start 2: worst LRE {:.2}",
        s1.iter().filter(|r| !r.converged).count(),
        s2.iter().map(|r| r.worst()).fold(15.0, f64::min)
    );
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

// ------------------------------------------------------------------- linear

struct LinCert {
    b: Vec<f64>,
    sd: Vec<f64>,
    rsd: f64,
    r2: f64,
}

fn lin_cert(lines: &[String]) -> LinCert {
    let mut c = LinCert {
        b: vec![],
        sd: vec![],
        rsd: 0.0,
        r2: 0.0,
    };
    for l in lines.iter().take(60) {
        let t: Vec<&str> = l.split_whitespace().collect();
        if t.len() == 3
            && t[0].starts_with('B')
            && t[0].len() > 1
            && t[0][1..].chars().all(|c| c.is_ascii_digit())
        {
            c.b.push(num(t[1]));
            c.sd.push(num(t[2]));
        } else if l.trim_start().starts_with("Standard Deviation") && t.len() == 3 {
            c.rsd = num(t[2]);
        } else if t.first() == Some(&"R-Squared") {
            c.r2 = num(t[1]);
        }
    }
    c
}

const LINEAR: [&str; 11] = [
    "Norris", "Pontius", "NoInt1", "NoInt2", "Filip", "Longley", "Wampler1", "Wampler2",
    "Wampler3", "Wampler4", "Wampler5",
];

#[test]
fn linear_suite() {
    println!("\nNIST linear: LRE of coefficients / std errors / residual SD / R^2");
    println!(
        "{:<10} {:>9} {:>6} {:>6} {:>6} {:>6}  cond",
        "dataset", "precision", "coef", "se", "rsd", "r2"
    );
    let mut failures = Vec::new();
    for name in LINEAR {
        let (lines, rows) = read(name);
        let c = lin_cert(&lines);
        let y: Vec<f64> = rows.iter().map(|r| r[0]).collect();
        let n_x = rows[0].len() - 1;
        let mut cols: Vec<Vec<f64>> = (0..n_x)
            .map(|k| rows.iter().map(|r| r[1 + k]).collect())
            .collect();
        let mut opts = LinearOptions::default();
        match name {
            "NoInt1" | "NoInt2" => opts.intercept = false,
            "Pontius" => {
                let x = cols[0].clone();
                cols = vec![x.clone(), x.iter().map(|v| v * v).collect()];
            }
            "Filip" => {
                let x = cols[0].clone();
                cols = (1..=10)
                    .map(|k| x.iter().map(|v| v.powi(k)).collect())
                    .collect();
            }
            n if n.starts_with("Wampler") => {
                let x = cols[0].clone();
                cols = (1..=5)
                    .map(|k| x.iter().map(|v| v.powi(k)).collect())
                    .collect();
            }
            _ => {}
        }
        let refs: Vec<&[f64]> = cols.iter().map(|v| v.as_slice()).collect();
        let r = match linear_fit(&refs, &y, &opts) {
            Ok(r) => r,
            Err(e) => {
                println!("{name:<10} ERROR {e}");
                failures.push(format!("{name}: {e}"));
                continue;
            }
        };
        assert_eq!(r.coefficients.len(), c.b.len(), "{name}");
        let l_b = (0..c.b.len())
            .map(|j| lre(r.coefficients[j], c.b[j]))
            .fold(15.0, f64::min);
        let l_se = (0..c.b.len())
            .map(|j| r.std_errors[j].map_or(0.0, |s| lre(s, c.sd[j])))
            .fold(15.0, f64::min);
        let l_rsd = r.residual_std_dev.map_or(0.0, |s| lre(s, c.rsd));
        let l_r2 = r.r_squared.map_or(0.0, |v| lre(v, c.r2));
        println!(
            "{:<10} {:>9} {:>6.2} {:>6.2} {:>6.2} {:>6.2}  {:.1e}{}",
            name,
            format!("{:?}", r.precision),
            l_b,
            l_se,
            l_rsd,
            l_r2,
            r.condition_estimate,
            if r.ill_conditioned {
                "  ILL-CONDITIONED flagged"
            } else {
                ""
            }
        );
        let worst = l_b.min(l_se).min(l_rsd).min(l_r2);
        if worst < 7.0 && !(name == "Filip" && r.ill_conditioned) {
            failures.push(format!("{name}: worst LRE {worst:.2}"));
        }
        if name == "Filip" {
            assert!(r.ill_conditioned, "Filip must be flagged ill-conditioned");
            assert_eq!(r.precision, Precision::DoubleDouble);
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

// --------------------------------------------------------------- univariate

const UNIVARIATE: [&str; 9] = [
    "PiDigits", "Lottery", "Lew", "Mavro", "Michelso", "NumAcc1", "NumAcc2", "NumAcc3", "NumAcc4",
];

/// Decimal text to an unevaluated `[hi, lo]` sum, rounding only at 1e-32.
fn exact(tok: &str) -> [f64; 2] {
    let (neg, t) = match tok.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, tok),
    };
    let (int_part, frac) = t.split_once('.').unwrap_or((t, ""));
    let digits = format!("{int_part}{frac}");
    assert!(
        digits.len() <= 15 && digits.chars().all(|c| c.is_ascii_digit()),
        "{tok}"
    );
    let n: f64 = digits.parse().unwrap(); // exact below 2^53
    let p = 10f64.powi(frac.len() as i32); // exact up to 1e22
    let hi = n / p;
    let lo = (-hi).mul_add(p, n) / p;
    if neg { [-hi, -lo] } else { [hi, lo] }
}

#[test]
fn univariate_suite() {
    println!(
        "\nNIST univariate: LRE of mean / sd / lag-1 autocorrelation, f64 input | exact decimal input"
    );
    let mut failures = Vec::new();
    for name in UNIVARIATE {
        let (lines, rows) = read(name);
        let data: Vec<f64> = rows.iter().map(|r| r[0]).collect();
        let wide: Vec<[f64; 2]> = lines
            .iter()
            .skip(60)
            .filter_map(|l| l.split_whitespace().next())
            .filter(|t| t.parse::<f64>().is_ok())
            .map(exact)
            .collect();
        assert_eq!(wide.len(), data.len(), "{name}");
        let mut cert = [f64::NAN; 3];
        for l in lines.iter().take(60) {
            if let Some((lhs, rhs)) = l.rsplit_once(':') {
                let v = rhs
                    .split_whitespace()
                    .next()
                    .and_then(|t| t.parse::<f64>().ok());
                if let Some(v) = v {
                    if lhs.contains("Sample Mean") {
                        cert[0] = v;
                    } else if lhs.contains("Sample Standard Deviation") {
                        cert[1] = v;
                    } else if lhs.contains("Autocorrelation") {
                        cert[2] = v;
                    }
                }
            }
        }
        assert!(cert.iter().all(|v| v.is_finite()), "{name}: {cert:?}");
        let lres = |s: ordinate_fit::Summary| {
            [
                lre(s.mean, cert[0]),
                lre(s.std_dev.unwrap(), cert[1]),
                lre(s.autocorrelation_lag1.unwrap(), cert[2]),
            ]
        };
        let a = lres(summarize(&data).unwrap());
        let b = lres(summarize_wide(&wide).unwrap());
        println!(
            "{name:<10} n={:<5} {:>6.2} {:>6.2} {:>6.2} | {:>6.2} {:>6.2} {:>6.2}",
            data.len(),
            a[0],
            a[1],
            a[2],
            b[0],
            b[1],
            b[2]
        );
        // The algorithm must be exact on exact input. With f64 input the
        // data themselves are rounded (NumAcc3/4 differ in the 9th digit),
        // so we only require what the rounding permits.
        if b.iter().any(|&v| v < 9.0) {
            failures.push(format!("{name} (exact input): {b:?}"));
        }
        if a[0] < 9.0 || a[1] < 8.0 {
            failures.push(format!("{name} (f64 input): {a:?}"));
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}
