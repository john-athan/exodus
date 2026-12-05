//! The fit bridge: NIST models written as formulas give the values of the
//! fit crate's own model closures (copied from `crates/fit/tests/nist.rs`)
//! on the certified parameters, and fit to the certified values.

use ordinate_expr::FitModel;
use ordinate_fit::{Data, FitSettings, Model, Param, Termination, Weighting, fit};
use std::f64::consts::PI;
use std::path::PathBuf;

type F = Box<dyn Fn(&[f64], &[f64]) -> f64>;

/// The NIST models as `crates/fit/tests/nist.rs` writes them, and the same
/// models as an Origin user would type them.
fn models() -> Vec<(&'static str, F, &'static str)> {
    vec![
        (
            "Misra1a",
            Box::new(|x, b| b[0] * (1.0 - (-b[1] * x[0]).exp())),
            "y = b1*(1-exp(-b2*x))",
        ),
        (
            "Chwirut2",
            Box::new(|x, b| (-b[0] * x[0]).exp() / (b[1] + b[2] * x[0])),
            "y = exp(-b1*x)/(b2+b3*x)",
        ),
        (
            "Gauss1",
            Box::new(|x, b| {
                b[0] * (-b[1] * x[0]).exp()
                    + b[2] * (-(x[0] - b[3]).powi(2) / b[4].powi(2)).exp()
                    + b[5] * (-(x[0] - b[6]).powi(2) / b[7].powi(2)).exp()
            }),
            "y = b1*exp(-b2*x) + b3*exp(-(x-b4)^2/b5^2) + b6*exp(-(x-b7)^2/b8^2)",
        ),
        (
            "Eckerle4",
            Box::new(|x, b| (b[0] / b[1]) * (-0.5 * ((x[0] - b[2]) / b[1]).powi(2)).exp()),
            "y = (b1/b2) * exp(-0.5*((x-b3)/b2)^2)",
        ),
        (
            "Rat43",
            Box::new(|x, b| b[0] / (1.0 + (b[1] - b[2] * x[0]).exp()).powf(1.0 / b[3])),
            "y = b1 / ((1+exp(b2-b3*x))^(1/b4))",
        ),
        (
            "Roszman1",
            Box::new(|x, b| b[0] - b[1] * x[0] - (b[2] / (x[0] - b[3])).atan() / PI),
            "y = b1 - b2*x - atan(b3/(x-b4))/pi",
        ),
        (
            "Bennett5",
            Box::new(|x, b| b[0] * (b[1] + x[0]).powf(-1.0 / b[2])),
            "y = b1 * (b2+x)^(-1/b3)",
        ),
        (
            "Nelson",
            Box::new(|x, b| b[0] - b[1] * x[0] * (-b[2] * x[1]).exp()),
            "log_y = b1 - b2*x1 * exp(-b3*x2)",
        ),
    ]
}

struct Nist {
    start1: Vec<f64>,
    certified: Vec<f64>,
    x: Vec<f64>,
    n_x: usize,
    y: Vec<f64>,
}

fn read(name: &str) -> Nist {
    let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    path.push("../fit/tests/data/nist");
    path.push(format!("{name}.dat"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let lines: Vec<&str> = text.lines().collect();
    let (mut start1, mut certified) = (vec![], vec![]);
    for l in lines.iter().take(60) {
        if let Some((lhs, rhs)) = l.trim().split_once('=') {
            let lhs = lhs.trim();
            if lhs.len() >= 2
                && lhs.starts_with('b')
                && lhs[1..].bytes().all(|c| c.is_ascii_digit())
            {
                let v: Vec<f64> = rhs.split_whitespace().map(|t| t.parse().unwrap()).collect();
                start1.push(v[0]);
                certified.push(v[2]);
            }
        }
    }
    let rows: Vec<Vec<f64>> = lines
        .iter()
        .skip(60)
        .filter_map(|l| {
            let v: Option<Vec<f64>> = l.split_whitespace().map(|t| t.parse().ok()).collect();
            v.filter(|v| !v.is_empty())
        })
        .collect();
    let n_x = rows[0].len() - 1;
    Nist {
        start1,
        certified,
        x: rows.iter().flat_map(|r| r[1..].to_vec()).collect(),
        n_x,
        y: rows.iter().map(|r| r[0]).collect(),
    }
}

fn names(n: usize, prefix: &str) -> Vec<String> {
    (1..=n).map(|k| format!("{prefix}{k}")).collect()
}

fn build(src: &str, n_x: usize, n_p: usize) -> FitModel {
    let xs = if n_x == 1 {
        vec!["x".to_string()]
    } else {
        names(n_x, "x")
    };
    let ps = names(n_p, "b");
    let xs: Vec<&str> = xs.iter().map(String::as_str).collect();
    let ps: Vec<&str> = ps.iter().map(String::as_str).collect();
    FitModel::new(src, &xs, &ps).unwrap_or_else(|e| panic!("{src}: {e}"))
}

#[test]
fn nist_models_as_formulas_match_the_built_in_closures() {
    for (name, closure, src) in models() {
        let d = read(name);
        let m = build(src, d.n_x, d.certified.len());
        let mut worst: f64 = 0.0;
        for row in d.x.chunks(d.n_x) {
            let want = closure(row, &d.certified);
            let got = m.eval(row, &d.certified);
            let rel = ((got - want) / want).abs();
            worst = worst.max(rel);
            assert!(
                rel <= 4.0 * f64::EPSILON,
                "{name} at {row:?}: {got:e} vs {want:e}"
            );
        }
        println!(
            "{name}: {} rows, worst relative difference {worst:e}",
            d.y.len()
        );
    }
}

#[test]
fn nist_jacobians_match_finite_differences() {
    for (name, _, src) in models() {
        let d = read(name);
        let m = build(src, d.n_x, d.certified.len());
        let p = &d.certified;
        let mut jac = vec![0.0; p.len()];
        for row in d.x.chunks(d.n_x).step_by(7) {
            assert!(m.jacobian(row, p, &mut jac));
            for j in 0..p.len() {
                let h = 1e-6 * p[j].abs().max(1e-3);
                let mut q = p.clone();
                q[j] = p[j] + h;
                let up = m.eval(row, &q);
                q[j] = p[j] - h;
                let down = m.eval(row, &q);
                let fd = (up - down) / (2.0 * h);
                let scale = jac[j]
                    .abs()
                    .max(m.eval(row, p).abs() / p[j].abs().max(1e-3));
                assert!(
                    (jac[j] - fd).abs() <= 1e-5 * scale,
                    "{name} d/d{} at {row:?}: {} vs {fd}",
                    j + 1,
                    jac[j]
                );
            }
        }
    }
}

#[test]
fn fits_through_the_bridge_reach_the_certified_values() {
    for (name, _, src) in models() {
        if name == "Bennett5" {
            continue; // takes thousands of iterations from start 1 in any solver
        }
        let d = read(name);
        let m = build(src, d.n_x, d.certified.len());
        let y = if name == "Nelson" {
            d.y.iter().map(|v| v.ln()).collect()
        } else {
            d.y.clone()
        };
        let data = Data::multi(d.x.clone(), d.n_x, y);
        let params: Vec<Param> = d.start1.iter().map(|&v| Param::new(v)).collect();
        let r = fit(
            &m,
            &data,
            &params,
            &Weighting::None,
            &FitSettings::default(),
        )
        .unwrap();
        assert!(r.converged, "{name}: {:?}", r.termination);
        for (j, (got, want)) in r.params.iter().zip(&d.certified).enumerate() {
            let rel = ((got - want) / want).abs();
            assert!(rel < 1e-6, "{name} b{}: {got} vs certified {want}", j + 1);
        }
    }
}

#[test]
fn bridge_errors() {
    let err = |src: &str, ps: &[&str]| FitModel::new(src, &["x"], ps).unwrap_err().to_string();
    assert_eq!(
        err("y = a*x + c", &["a", "b"]),
        "unknown name c at 10..11; the names here are x, a, b"
    );
    assert_eq!(
        err("y = a*x", &["a", "b"]),
        "parameter b does not occur in the model at 0..7"
    );
    assert_eq!(
        err("x = a*x", &["a"]),
        "x is assigned, but it is also an input of the model at 0..1"
    );
    assert!(err("a*col(A)", &["a"]).contains("cannot be used here"));
    assert!(FitModel::new("a*trigamma(a*x)", &["x"], &["a"]).is_err());
}

#[test]
fn missing_becomes_nan_in_a_fit() {
    let m = FitModel::new("a*ismissing(x) + a", &["x"], &["a"]).unwrap();
    assert_eq!(m.eval(&[1.0], &[2.0]), 2.0);
    let m = FitModel::new("a*x", &["x"], &["a"]).unwrap();
    assert!(m.eval(&[ordinate_expr::MISSING], &[2.0]).is_nan());
    let mut j = [0.0];
    m.jacobian(&[ordinate_expr::MISSING], &[2.0], &mut j);
    assert!(j[0].is_nan());
    // A model that is NaN at the start stops loudly.
    let data = Data::new(vec![1.0, 2.0, 3.0], vec![1.0, 2.0, 3.0]);
    let m = FitModel::new("sqrt(-a)*x", &["x"], &["a"]).unwrap();
    let r = fit(
        &m,
        &data,
        &[Param::new(1.0)],
        &Weighting::None,
        &FitSettings::default(),
    )
    .unwrap();
    assert_eq!(r.termination, Termination::NonFiniteValues);
}
