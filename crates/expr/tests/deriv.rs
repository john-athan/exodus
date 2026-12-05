//! Symbolic derivatives against central finite differences on random points.

use ordinate_expr::{Scope, compile, parse};

const VARS: [&str; 1] = ["x"];
const PARAMS: [&str; 4] = ["a", "b", "c", "d"];

/// Deterministic uniform numbers (splitmix64).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^= z >> 31;
        (z >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next()
    }
}

const EXPRESSIONS: [&str; 22] = [
    "a*exp(-b*x)",
    "a + b*exp(-(x-c)^2/(2*d^2))",
    "a*x^b",
    "x^x + a^x + x^(a*x)",
    "sin(a*x)*cos(b*x) + tan(x/3)",
    "asin(x/3) + acos(x/4) + atan(a*x)",
    "atan2(a*x, b - x) + atan2(c, x)",
    "sinh(a*x) + cosh(b*x) + tanh(c*x)",
    "sqrt(a*x + b) + ln(a*x) + log(b*x) + log10(c + x)",
    "erf(a*x - b) + erfc(c*x)",
    "gamma(a + x) + lgamma(b*x + 1) + digamma(c + x)",
    "abs(x - a) + min(x, b) + max(a*x, c, d)",
    "x > a ? b*x^2 : c*sin(x)",
    "a/(b + x) - c/x^2 + (a*x)/(b*x + c)",
    "pow(a, x) * pow(x, 3) - x^-2 + 2^-x",
    "rmod(a*x, 0.37) + round(x, 2) + floor(x) + sign(x - 1)",
    "-x^2*a + -(b*x)^3",
    "exp(-a*x)/(b + c*x)",
    "a / (1 + exp(b - c*x))^(1/d)",
    "a*(b + x)^(-1/c)",
    "(x < a && x > 0.1) ? exp(b*x) : ln(c*x) * d",
    "a*b*c*d*x - (a - x)*(b - x)*(c - x)*(d - x) / (1 + x^2)^2",
];

fn eval_with(prog: &ordinate_expr::Program, point: &[f64; 5]) -> f64 {
    prog.eval(&point[..1], &point[1..])
}

#[test]
fn derivatives_match_finite_differences() {
    let scope = Scope {
        vars: &VARS,
        params: &PARAMS,
        columns: None,
    };
    let mut rng = Rng(42);
    let names = ["x", "a", "b", "c", "d"];
    let (mut checked, mut skipped) = (0, 0);
    let mut worst: f64 = 0.0;
    for src in EXPRESSIONS {
        let e = parse(src).unwrap();
        let f = compile(&e, &scope).unwrap();
        for (k, name) in names.iter().enumerate() {
            if !e.depends_on(name) {
                assert_eq!(e.derivative(name).unwrap().to_string(), "0.0");
                continue;
            }
            let de = e
                .derivative(name)
                .unwrap_or_else(|err| panic!("{src} by {name}: {err}"));
            let df = compile(&de, &scope).unwrap();
            for _ in 0..50 {
                let mut p = [
                    rng.range(0.3, 2.0),
                    rng.range(0.5, 1.5),
                    rng.range(0.5, 1.5),
                    rng.range(0.5, 1.5),
                    rng.range(0.5, 1.5),
                ];
                let an = eval_with(&df, &p);
                let f0 = eval_with(&f, &p);
                assert!(
                    an.is_finite() && f0.is_finite(),
                    "{src} by {name} at {p:?}: {an}"
                );
                // Richardson-extrapolated central difference, at two steps:
                // if they disagree the point is next to a kink or jump.
                let fd = |h: f64, p: &mut [f64; 5]| {
                    let v = p[k];
                    let mut at = |t: f64| {
                        p[k] = v + t;
                        let r = eval_with(&f, p);
                        p[k] = v;
                        r
                    };
                    let d1 = at(h) - at(-h);
                    let d2 = at(2.0 * h) - at(-2.0 * h);
                    (8.0 * d1 - d2) / (12.0 * h)
                };
                let h = 1e-3 * p[k].abs().max(1.0);
                let (n1, n2) = (fd(h, &mut p), fd(0.5 * h, &mut p));
                let scale = an.abs().max(f0.abs()).max(1.0);
                if (n1 - n2).abs() > 1e-8 * scale {
                    skipped += 1;
                    continue;
                }
                let err = (an - n2).abs() / scale;
                worst = worst.max(err);
                assert!(
                    err < 1e-8,
                    "{src} by {name} at {p:?}: analytic {an:e}, numeric {n2:e}, derivative {de}"
                );
                checked += 1;
            }
        }
    }
    println!("checked {checked} derivatives, skipped {skipped} next to kinks, worst {worst:e}");
    assert!(
        skipped * 20 < checked,
        "too many skipped: {skipped} of {checked}"
    );
}

#[test]
fn derivatives_are_simplified() {
    let d = |src: &str, v: &str| parse(src).unwrap().derivative(v).unwrap().to_string();
    assert_eq!(d("a*x + b", "x"), "a");
    assert_eq!(d("a*x + b", "b"), "1.0");
    assert_eq!(d("x^2", "x"), "2.0 * x");
    assert_eq!(d("x^3", "x"), "3.0 * x^2.0");
    assert_eq!(d("3*x*2", "x"), "6.0");
    assert_eq!(d("exp(-x)", "x"), "-exp(-x)");
    assert_eq!(d("a*exp(-b*x)", "a"), "exp(-(b * x))");
    assert_eq!(d("sin(x) + 5", "x"), "cos(x)");
    assert_eq!(d("x > 0 ? x : 0", "x"), "x > 0.0 ? 1.0 : 0.0");
    assert_eq!(d("floor(x) + col(A)", "x"), "0.0");
    assert_eq!(d("a + b", "x"), "0.0");
}

#[test]
fn derivative_limits() {
    assert!(parse("trigamma(x)").unwrap().derivative("x").is_err());
    assert!(parse("trigamma(a) * x").unwrap().derivative("x").is_ok());
    // A deeply nested product grows quadratically, not without bound.
    let mut src = String::from("x");
    for _ in 0..30 {
        src = format!("sin(x * ({src}))");
    }
    let e = parse(&src).unwrap();
    let d = e.derivative("x").unwrap();
    assert!(d.size() < ordinate_expr::MAX_DERIVATIVE_NODES);
}
