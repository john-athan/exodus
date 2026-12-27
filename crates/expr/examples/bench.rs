//! Throughput of compiled expressions, in release mode:
//! `cargo run --release -p exodus-expr --example bench`.

use exodus_expr::{ColumnFormula, ColumnRef, Columns, FitModel, Scope, compile, parse};
use exodus_fit::Model;
use std::hint::black_box;
use std::time::Instant;

const N: usize = 10_000_000;

fn rate(label: &str, n: usize, f: impl FnOnce() -> f64) {
    let t = Instant::now();
    let sum = black_box(f());
    let s = t.elapsed().as_secs_f64();
    println!(
        "{label:<44} {:>7.1} M/s  {:>6.1} ns each  (checksum {sum:.6e})",
        n as f64 / s / 1e6,
        s / n as f64 * 1e9
    );
}

struct Sheet(Vec<Vec<f64>>);
impl Columns for Sheet {
    fn find(&self, c: &ColumnRef) -> Option<usize> {
        match c {
            ColumnRef::Name(n) if n == "A" => Some(0),
            ColumnRef::Name(n) if n == "B" => Some(1),
            _ => None,
        }
    }
    fn value(&self, col: usize, row: usize) -> Option<f64> {
        self.0.get(col)?.get(row).copied()
    }
    fn rows(&self, col: usize) -> usize {
        self.0.get(col).map_or(0, Vec::len)
    }
}

fn main() {
    let src = "y0 + A*exp(-(x-xc)^2/(2*w^2))";
    let params = ["y0", "A", "xc", "w"];
    let p = [0.5, 3.0, 1.2, 0.7];
    let e = parse(src).unwrap();
    let scope = Scope {
        vars: &["x"],
        params: &params,
        columns: None,
    };
    let prog = compile(&e, &scope).unwrap();
    println!("Gaussian {src}: {} instructions", prog.len());
    let xs: Vec<f64> = (0..1024).map(|k| -2.0 + 4.0 * k as f64 / 1024.0).collect();

    rate("native closure", N, || {
        let mut s = 0.0;
        for k in 0..N {
            let x = black_box(xs[k & 1023]);
            let p = black_box(&p);
            s += p[0] + p[1] * (-(x - p[2]).powi(2) / (2.0 * p[3] * p[3])).exp();
        }
        s
    });
    rate("compiled expression, Program::eval", N, || {
        let mut s = 0.0;
        for k in 0..N {
            s += prog.eval(&[xs[k & 1023]], black_box(&p));
        }
        s
    });
    let model = FitModel::new(src, &["x"], &params).unwrap();
    rate("FitModel::eval (missing check included)", N, || {
        let mut s = 0.0;
        for k in 0..N {
            s += model.eval(&[xs[k & 1023]], black_box(&p));
        }
        s
    });
    let n = N / 4;
    let mut jac = [0.0; 4];
    rate("FitModel::jacobian (4 partials per call)", n, || {
        let mut s = 0.0;
        for k in 0..n {
            model.jacobian(&[xs[k & 1023]], black_box(&p), &mut jac);
            s += jac[0] + jac[1] + jac[2] + jac[3];
        }
        s
    });
    for (j, name) in params.iter().enumerate() {
        println!("  d/d{name} = {}", model.derivative(j));
    }

    let rows = 1_000_000;
    let sheet = Sheet(vec![
        (0..rows).map(|k| k as f64 * 0.001).collect(),
        (0..rows).map(|k| (k % 97) as f64).collect(),
    ]);
    let f = ColumnFormula::new("col(A)*2 + sin(col(B))", &sheet).unwrap();
    rate("column formula col(A)*2 + sin(col(B)), rows", rows, || {
        f.eval_rows(&sheet, 1, rows).unwrap().iter().sum()
    });
}
