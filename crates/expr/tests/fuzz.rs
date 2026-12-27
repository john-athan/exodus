//! Random input must never panic: raw bytes, and token soup that often
//! parses. Whatever parses must print, reparse, compile, differentiate and
//! evaluate without a panic, and print back to the same value.

use exodus_expr::{
    ColumnFormula, ColumnRef, Columns, MISSING, Scope, compile, parse, parse_formula,
};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

const PIECES: [&str; 64] = [
    "x",
    "y",
    "a",
    "b",
    "i",
    "q",
    "pi",
    "1",
    "0",
    "2.5",
    ".5",
    "1e-3",
    "1e308",
    "-",
    "+",
    "*",
    "/",
    "^",
    "(",
    ")",
    "(",
    ")",
    ",",
    "?",
    ":",
    "<",
    "<=",
    ">",
    ">=",
    "==",
    "!=",
    "&&",
    "||",
    "!",
    "=",
    "sin(",
    "exp(",
    "ln(",
    "sqrt(",
    "atan2(",
    "min(",
    "max(",
    "round(",
    "mod(",
    "gamma(",
    "erf(",
    "pow(",
    "abs(",
    "ismissing(",
    "col(A)",
    "col(B)",
    "col(\"A\")",
    "col(2)",
    "[",
    "]",
    " ",
    "e",
    ".",
    "&",
    "|",
    "\"",
    "trigamma(",
    "-1.23456789e-300",
    "1e-320",
];

struct Sheet;
impl Columns for Sheet {
    fn find(&self, c: &ColumnRef) -> Option<usize> {
        match c {
            ColumnRef::Name(n) if n == "A" => Some(0),
            ColumnRef::Name(n) if n == "B" => Some(1),
            ColumnRef::Index(k) if *k <= 2 => Some(k - 1),
            _ => None,
        }
    }
    fn value(&self, col: usize, row: usize) -> Option<f64> {
        let a = [1.0, -2.0, MISSING, 0.0];
        let b = [0.5, MISSING, 3.0];
        if col == 0 {
            a.get(row).copied()
        } else {
            b.get(row).copied()
        }
    }
    fn rows(&self, col: usize) -> usize {
        [4, 3][col]
    }
}

fn same_value(a: f64, b: f64) -> bool {
    a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan())
}

fn exercise(src: &str, stats: &mut [usize; 3]) {
    let _ = parse_formula(src);
    if let Ok(f) = ColumnFormula::new(src, &Sheet) {
        let _ = f.eval_rows(&Sheet, 1, 5);
    }
    let Ok(e) = parse(src) else { return };
    stats[0] += 1;
    let printed = e.to_string();
    let again =
        parse(&printed).unwrap_or_else(|err| panic!("{src:?} printed as {printed:?}: {err}"));
    assert_eq!(again.to_string(), printed, "{src:?}");
    let scope = Scope {
        vars: &["x", "y", "i"],
        params: &["a", "b"],
        columns: None,
    };
    let Ok(prog) = compile(&e, &scope) else {
        return;
    };
    stats[1] += 1;
    let points = [[0.7, -1.3, 2.0], [MISSING, 0.0, 1.0], [1e300, -1e-300, 3.0]];
    for v in points {
        let r = prog.eval(&v, &[1.5, -0.25]);
        let r2 = compile(&again, &scope).unwrap().eval(&v, &[1.5, -0.25]);
        assert!(same_value(r, r2), "{src:?}: {r} vs reprinted {r2}");
    }
    for var in ["x", "a"] {
        if let Ok(d) = e.derivative(var) {
            stats[2] += 1;
            let p = d.to_string();
            let d2 = match parse(&p) {
                Ok(d2) => d2,
                // A derivative may nest deeper than source text may.
                Err(err)
                    if err.reason.contains("nests deeper") || err.reason.contains("limit is") =>
                {
                    continue;
                }
                Err(err) => panic!("{src:?} d/d{var} printed {p:?}: {err}"),
            };
            if let (Ok(c1), Ok(c2)) = (compile(&d, &scope), compile(&d2, &scope)) {
                for v in points {
                    let (r1, r2) = (c1.eval(&v, &[1.5, -0.25]), c2.eval(&v, &[1.5, -0.25]));
                    assert!(same_value(r1, r2), "{src:?} d/d{var} = {p}: {r1} vs {r2}");
                }
            }
        }
    }
}

#[test]
fn random_bytes_never_panic() {
    let mut rng = Rng(7);
    let mut stats = [0; 3];
    for _ in 0..20_000 {
        let n = rng.below(24);
        let bytes: Vec<u8> = (0..n).map(|_| rng.next() as u8).collect();
        let src = String::from_utf8_lossy(&bytes);
        exercise(&src, &mut stats);
    }
    // Printable ASCII only: more of it lexes.
    for _ in 0..20_000 {
        let n = rng.below(16);
        let src: String = (0..n)
            .map(|_| char::from(32 + rng.below(95) as u8))
            .collect();
        exercise(&src, &mut stats);
    }
}

#[test]
fn token_soup_never_panics() {
    let mut rng = Rng(11);
    let mut stats = [0; 3];
    for _ in 0..60_000 {
        let n = 1 + rng.below(20);
        let src: String = (0..n).map(|_| PIECES[rng.below(PIECES.len())]).collect();
        exercise(&src, &mut stats);
    }
    println!(
        "token soup: {} parsed, {} compiled, {} derivatives",
        stats[0], stats[1], stats[2]
    );
    assert!(stats[1] > 500, "too little of the soup compiled: {stats:?}");
}

#[test]
fn deep_and_long_inputs_never_panic() {
    for n in [127, 128, 129, 1000, 100_000] {
        for s in [
            format!("{}x{}", "(".repeat(n), ")".repeat(n)),
            "-".repeat(n) + "x",
            "!".repeat(n) + "x",
            format!("x{}", "^x".repeat(n)),
            format!("x{}", "+x".repeat(n)),
            format!("{}x", "sin(".repeat(n)) + &")".repeat(n),
            format!("{}1", "x?".repeat(n)) + &":2".repeat(n),
            "(".repeat(n),
        ] {
            let mut stats = [0; 3];
            exercise(&s, &mut stats);
        }
    }
}

/// A random well-formed expression, `depth` levels at most.
fn generate(rng: &mut Rng, depth: usize) -> String {
    const ATOMS: [&str; 10] = ["x", "y", "a", "b", "i", "0", "1", "2.5", "1e-3", "pi"];
    const BIN: [&str; 13] = [
        "+", "-", "*", "/", "^", "<", "<=", ">", ">=", "==", "!=", "&&", "||",
    ];
    const F1: [&str; 16] = [
        "abs",
        "sqrt",
        "exp",
        "ln",
        "log",
        "sin",
        "cos",
        "tan",
        "atan",
        "tanh",
        "floor",
        "sign",
        "erf",
        "erfc",
        "lgamma",
        "ismissing",
    ];
    const F2: [&str; 7] = ["atan2", "pow", "min", "max", "round", "mod", "rmod"];
    if depth == 0 {
        return ATOMS[rng.below(ATOMS.len())].to_string();
    }
    let d = depth - 1;
    match rng.below(8) {
        0 => ATOMS[rng.below(ATOMS.len())].to_string(),
        1 => format!("-{}", generate(rng, d)),
        2 => format!("!{}", generate(rng, d)),
        3 | 4 => format!(
            "{} {} {}",
            generate(rng, d),
            BIN[rng.below(BIN.len())],
            generate(rng, d)
        ),
        5 => format!("{}({})", F1[rng.below(F1.len())], generate(rng, d)),
        6 => format!(
            "{}({}, {})",
            F2[rng.below(F2.len())],
            generate(rng, d),
            generate(rng, d)
        ),
        _ => format!(
            "({} ? {} : {})",
            generate(rng, d),
            generate(rng, d),
            generate(rng, d)
        ),
    }
}

#[test]
fn generated_expressions_never_panic() {
    let mut rng = Rng(23);
    let mut stats = [0; 3];
    for k in 0..20_000 {
        let depth = 1 + rng.below(6);
        let mut src = generate(&mut rng, depth);
        // Every other one gets one byte flipped, deleted or inserted.
        if k % 2 == 1 && !src.is_empty() {
            let at = rng.below(src.len());
            let mut bytes = src.into_bytes();
            match rng.below(3) {
                0 => bytes[at] = PIECES[rng.below(PIECES.len())].as_bytes()[0],
                1 => {
                    bytes.remove(at);
                }
                _ => bytes.insert(at, b"()+-*^?:,.e"[rng.below(11)]),
            }
            src = String::from_utf8_lossy(&bytes).into_owned();
        }
        exercise(&src, &mut stats);
    }
    println!(
        "generated: {} parsed, {} compiled, {} derivatives",
        stats[0], stats[1], stats[2]
    );
    assert!(stats[1] > 10_000, "{stats:?}");
}
