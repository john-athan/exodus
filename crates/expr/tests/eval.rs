//! Evaluation against hand-computed values, missing values, column formulas.

use exodus_expr::{ColumnFormula, ColumnRef, Columns, MISSING, Scope, compile, parse};
use std::f64::consts::PI;

const VARS: [&str; 3] = ["x", "y", "z"];
const PARAMS: [&str; 2] = ["a", "b"];

fn scope() -> Scope<'static> {
    Scope {
        vars: &VARS,
        params: &PARAMS,
        columns: None,
    }
}

fn eval_at(src: &str, v: [f64; 3], p: [f64; 2]) -> f64 {
    let e = parse(src).unwrap_or_else(|e| panic!("{src}: {e}"));
    let prog = compile(&e, &scope()).unwrap_or_else(|e| panic!("{src}: {e}"));
    prog.eval(&v, &p)
}

fn ev(src: &str) -> f64 {
    eval_at(src, [2.0, 3.0, -0.5], [10.0, 0.25])
}

#[track_caller]
fn check(src: &str, want: f64) {
    let got = ev(src);
    let tol = 1e-15 * want.abs().max(1.0);
    assert!(
        (got - want).abs() <= tol,
        "{src}: got {got:e}, want {want:e}"
    );
}

fn is_missing(v: f64) -> bool {
    v.to_bits() == MISSING.to_bits()
}

#[test]
fn missing_constant_is_bit_equal_to_the_model() {
    assert_eq!(MISSING.to_bits(), (-1.23456789e-300f64).to_bits());
    assert_eq!(MISSING.to_bits(), exodus_model::MISSING.to_bits());
}

#[test]
fn hand_computed_operators() {
    // x = 2, y = 3, z = -0.5, a = 10, b = 0.25
    check("1 + 2 * 3", 7.0);
    check("-x^2", -4.0);
    check("(-x)^2", 4.0);
    check("2^3^2", 512.0);
    check("2^-1", 0.5);
    check("x^y", 8.0);
    check("x^0.5", 2f64.sqrt());
    check("x^-2", 0.25);
    check("a/x/y", 10.0 / 6.0);
    check("a - x - y", 5.0);
    check("1e-3 * 1000", 1.0);
    check(".5 + 1.", 1.5);
    check("pi", PI);
    check("x < y", 1.0);
    check("x > y", 0.0);
    check("x <= 2", 1.0);
    check("x >= 2.5", 0.0);
    check("x == 2", 1.0);
    check("x != 2", 0.0);
    check("x < y == 1", 1.0);
    check("1 && 0 || 1", 1.0); // 1 && (0 || 1)
    check("0 || 1 && 0", 0.0); // (0 || 1) && 0
    check("!0 + !5", 1.0);
    check("x > 1 ? a : b", 10.0);
    check("x > 5 ? a : b", 0.25);
    check("z < 0 ? -1 : z > 0 ? 1 : 0", -1.0);
    check("x*y - z/b", 8.0);
    check("a*b^2", 0.625);
}

#[test]
fn hand_computed_functions() {
    check("abs(z)", 0.5);
    check("sqrt(16)", 4.0);
    check("exp(0)", 1.0);
    check("ln(exp(y))", 3.0);
    check("log(1000)", 3.0);
    check("LOG10(0.01)", -2.0);
    check("sin(pi/2)", 1.0);
    check("cos(0)", 1.0);
    check("tan(pi/4)", (PI / 4.0).tan());
    check("asin(1)", PI / 2.0);
    check("acos(1)", 0.0);
    check("atan(1)", PI / 4.0);
    check("atan2(1, -1)", 3.0 * PI / 4.0);
    check("sinh(0) + cosh(0) + tanh(0)", 1.0);
    check("pow(x, 10)", 1024.0);
    check("min(y, x, a)", 2.0);
    check("max(y, x, a)", 10.0);
    check("floor(-2.5)", -3.0);
    check("ceil(-2.5)", -2.0);
    check("round(2.5)", 3.0);
    check("round(-2.5)", -3.0);
    check("round(1.156, 1)", 1.2);
    check("round(1.156, 0)", 1.0);
    check("round(1234.5, -2)", 1200.0);
    check("int(-2.7)", -2.0);
    check("mod(5, 3)", 2.0);
    check("mod(5, -3)", 2.0);
    check("mod(-5, 3)", -2.0);
    check("mod(5.9, 3.2)", 2.0);
    check("rmod(5.5, 2)", 1.5);
    check("rmod(-5.5, 2)", -1.5);
    check("sign(z) + sign(0) + sign(4)", 0.0);
    check("erf(1)", 0.842_700_792_949_714_9);
    check("erfc(1)", 0.157_299_207_050_285_1);
    check("gamma(5)", 24.0);
    check("lgamma(1)", 0.0);
    assert!(ev("sqrt(-1)").is_nan());
    assert!(ev("mod(5, 0)").is_nan());
    assert!(ev("round(x, 0.5)").is_nan());
    assert_eq!(ev("1/0"), f64::INFINITY);
}

#[test]
fn nan_propagates_through_comparisons_and_branches() {
    assert!(ev("sqrt(-1) > 0").is_nan());
    assert!(ev("sqrt(-1) ? 1 : 2").is_nan());
    assert!(ev("!sqrt(-1)").is_nan());
    assert!(ev("sqrt(-1) && 0").is_nan());
}

#[test]
fn missing_propagates() {
    let m = MISSING;
    let at = |src: &str, x: f64| eval_at(src, [x, 3.0, -0.5], [10.0, 0.25]);
    for src in [
        "x",
        "x + 1",
        "1 - x",
        "x * 0",
        "0 * x",
        "x / y",
        "x ^ 0",
        "1 ^ x",
        "x^2",
        "x^3",
        "-x",
        "!x",
        "x && 1",
        "0 && x",
        "1 || x",
        "sin(x)",
        "exp(x)",
        "abs(x)",
        "round(x, 2)",
        "round(1, x)",
        "min(x, y)",
        "max(y, x)",
        "atan2(x, 1)",
        "pow(x, y)",
        "mod(x, 2)",
        "erf(x)",
        "gamma(x)",
        "x ? 1 : 2",
        "y > 0 ? x : 2",
        "sqrt(x) + exp(-x^2/2)",
    ] {
        let v = at(src, m);
        assert!(is_missing(v), "{src}: got {v:e}, want MISSING");
    }
    // Comparisons with a missing side are false, != included.
    for src in [
        "x < 1", "x > 1", "x <= 1", "x >= 1", "x == x", "x != 1", "x != x",
    ] {
        assert_eq!(at(src, m), 0.0, "{src}");
    }
    assert_eq!(at("!(x < 1)", m), 1.0);
    // Only the branch taken is evaluated.
    assert_eq!(at("y > 0 ? 2 : x", m), 2.0);
    assert_eq!(at("x > 0 ? 1 : 0", m), 0.0);
    // ismissing looks at the value itself.
    assert_eq!(at("ismissing(x)", m), 1.0);
    assert_eq!(at("ismissing(x)", 1.0), 0.0);
    assert_eq!(at("ismissing(x) ? -1 : x", m), -1.0);
    // A literal MISSING is missing too and is never folded into a number.
    assert!(is_missing(ev("-1.23456789e-300 + 1")));
    // Nearby values are ordinary numbers.
    let near = f64::from_bits(MISSING.to_bits() + 1);
    assert!(!is_missing(at("x + 0", near)));
}

#[test]
fn unknown_names_and_columns_fail_at_compile() {
    let compile_err = |src: &str| {
        compile(&parse(src).unwrap(), &scope())
            .unwrap_err()
            .to_string()
    };
    assert_eq!(
        compile_err("x + aa"),
        "unknown name aa at 4..6; did you mean a?"
    );
    assert_eq!(
        compile_err("x + qqq"),
        "unknown name qqq at 4..7; the names here are x, y, z, a, b"
    );
    assert_eq!(
        compile_err("col(A) + x"),
        "col(A) cannot be used here at 0..6; columns are read only in column formulas"
    );
    let bad = Scope {
        vars: &["x", "pi"],
        params: &[],
        columns: None,
    };
    assert!(compile(&parse("x").unwrap(), &bad).is_err());
    let dup = Scope {
        vars: &["x"],
        params: &["x"],
        columns: None,
    };
    assert!(compile(&parse("x").unwrap(), &dup).is_err());
}

#[test]
fn deep_programs_evaluate() {
    // Right-nested sums need a stack deeper than the inline 32 slots.
    let mut src = String::from("x");
    for _ in 0..50 {
        src = format!("x + ({src})");
    }
    assert_eq!(ev(&src), 102.0);
}

// ------------------------------------------------------------ column formulas

struct Sheet {
    names: Vec<&'static str>,
    cols: Vec<Vec<f64>>,
}

impl Columns for Sheet {
    fn find(&self, col: &ColumnRef) -> Option<usize> {
        match col {
            ColumnRef::Name(n) => self.names.iter().position(|m| m == n),
            ColumnRef::Index(i) => (*i >= 1 && *i <= self.cols.len()).then(|| i - 1),
            ColumnRef::This => Some(1),
        }
    }
    fn rows(&self, col: usize) -> usize {
        self.cols.get(col).map_or(0, Vec::len)
    }
    fn value(&self, col: usize, row: usize) -> Option<f64> {
        self.cols.get(col)?.get(row).copied()
    }
}

fn sheet() -> Sheet {
    Sheet {
        names: vec!["A", "B", "Long Name"],
        cols: vec![
            vec![1.0, 2.0, MISSING, 4.0, 5.0],
            vec![0.0, PI / 2.0, 1.0, MISSING],
            vec![10.0, 20.0, 30.0, 40.0, 50.0, 60.0],
        ],
    }
}

fn run(src: &str, first: usize, last: usize) -> Vec<f64> {
    let s = sheet();
    let f = ColumnFormula::new(src, &s).unwrap_or_else(|e| panic!("{src}: {e}"));
    f.eval_rows(&s, first, last).unwrap()
}

#[test]
fn column_formula_values() {
    let v = run("col(A)*2 + sin(col(B))", 1, 6);
    assert_eq!(v[0], 2.0);
    assert_eq!(v[1], 5.0);
    assert!(is_missing(v[2]), "missing A");
    assert!(is_missing(v[3]), "missing B");
    assert!(is_missing(v[4]), "B shorter than the range");
    assert!(is_missing(v[5]), "both past the end");
    assert_eq!(run("i", 1, 4), vec![1.0, 2.0, 3.0, 4.0]);
    assert_eq!(run("i^2", 3, 4), vec![9.0, 16.0]);
    assert_eq!(run("col(\"Long Name\") / 10", 2, 2), vec![2.0]);
    assert_eq!(run("col(3) - col(\"Long Name\")", 1, 2), vec![0.0, 0.0]);
    // A difference column: row 1 has no previous row.
    let d = run("col(3) - col(3)[i-1]", 1, 3);
    assert!(is_missing(d[0]));
    assert_eq!(&d[1..], &[10.0, 10.0]);
    assert!(is_missing(run("col(A)[1.5]", 1, 1)[0]));
    assert!(is_missing(run("col(A)[0]", 1, 1)[0]));
    // NaN and infinity are stored as missing, as Origin shows "--".
    let v = run("sqrt(i - 2) + 1/(i - 2)", 1, 3);
    assert!(is_missing(v[0]) && is_missing(v[1]));
    assert_eq!(v[2], 2.0);
    // Missing-aware branches.
    let v = run("ismissing(col(A)) ? 0 : col(A)", 1, 4);
    assert_eq!(v, vec![1.0, 2.0, 0.0, 4.0]);
    assert!(run("i", 3, 2).is_empty());
}

#[test]
fn column_formula_errors() {
    let s = sheet();
    let e = ColumnFormula::new("col(Q) + 1", &s).unwrap_err();
    assert_eq!(e.to_string(), "no column Q at 0..6");
    let e = ColumnFormula::new("length + 1", &s).unwrap_err();
    assert_eq!(
        e.to_string(),
        "unknown name length at 0..6; there is no column length either"
    );
    let f = ColumnFormula::new("i", &s).unwrap();
    assert!(f.eval_rows(&s, 0, 3).is_err());
}

fn eval(src: &str, first: usize, last: usize) -> Vec<f64> {
    let s = sheet();
    ColumnFormula::new(src, &s)
        .unwrap_or_else(|e| panic!("{src}: {e:?}"))
        .eval_rows(&s, first, last)
        .unwrap()
}

// A = 1, 2, --, 4, 5: four numbers, total 12, mean 3, squared deviations 4+1+1+4 = 10.
#[test]
fn column_statistics_leave_missing_values_out() {
    for (src, want) in [
        ("total(col(A))", 12.0),
        ("mean(A)", 3.0),
        ("average(A)", 3.0),
        ("sd(A)", (10.0f64 / 3.0).sqrt()),
        ("StdDev(A)", (10.0f64 / 3.0).sqrt()),
        ("min(A)", 1.0),
        ("Max(col(A))", 5.0),
        ("median(A)", 3.0),
        // The argument is a whole expression: the numbers of 2*A are 2, 4, 8, 10.
        ("total(2*A)", 24.0),
        ("mean(A - mean(A))", 0.0),
    ] {
        assert_eq!(eval(src, 1, 2), vec![want, want], "{src}");
    }
    // Two values are the row by row smallest, as before.
    assert_eq!(eval("min(A, 2)", 1, 2), vec![1.0, 2.0]);
    assert_eq!(eval("A - min(A)", 4, 5), vec![3.0, 4.0]);
}

#[test]
fn running_sum_differences_data_and_interpolation() {
    assert_eq!(eval("sum(A)", 1, 5), vec![1.0, 3.0, MISSING, 7.0, 12.0]);
    assert_eq!(
        eval("diff(A)", 1, 5),
        vec![1.0, MISSING, MISSING, 1.0, MISSING]
    );
    assert_eq!(eval("data(1, 2, 0.5)", 1, 4), vec![1.0, 1.5, 2.0, MISSING]);
    assert_eq!(eval("data(2, 4)", 1, 3), vec![2.0, 3.0, 4.0]);
    // Through (1, 10), (2, 20), (4, 40), (5, 50): linear, also beyond the ends.
    let c = "col(\"Long Name\")";
    assert_eq!(
        eval(&format!("interp(i*3, A, {c})"), 1, 2),
        vec![30.0, 60.0]
    );
    assert_eq!(eval(&format!("interp(0, A, {c})"), 1, 1), vec![0.0]);
}

#[test]
fn origins_ways_to_name_a_column() {
    assert_eq!(eval("A*2", 1, 2), vec![2.0, 4.0]);
    assert_eq!(eval("wcol(1)+cell(2, 1)", 1, 1), vec![3.0]);
    // `This` is the column the formula fills (here B = 0, pi/2, ...).
    assert_eq!(eval("This*0 + 1", 1, 1), vec![1.0]);
    let s = sheet();
    let f = ColumnFormula::new("A + B", &s).unwrap();
    assert_eq!(f.columns().collect::<Vec<_>>(), vec![0, 1]);
    assert_eq!(f.input_rows(&s), 5);
    assert!(!f.positional());
    assert!(ColumnFormula::new("wcol(1)", &s).unwrap().positional());
    assert_eq!(
        ColumnFormula::new("data(1, 9)", &s).unwrap().input_rows(&s),
        9
    );
    for bad in ["sum(1)", "diff(A, B)", "Q + 1", "wcol(0)"] {
        assert!(ColumnFormula::new(bad, &s).is_err(), "{bad}");
    }
}
