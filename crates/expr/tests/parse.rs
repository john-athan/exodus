//! Parser: the precedence table, number syntax, and errors with spans.

use exodus_expr::{Expr, parse, parse_formula};

fn p(src: &str) -> Expr {
    parse(src).unwrap_or_else(|e| panic!("{src}: {e}"))
}

/// Same tree: the printer writes the minimal parentheses, so two sources
/// print alike exactly when they parse to the same tree.
#[track_caller]
fn same(a: &str, b: &str) {
    assert_eq!(p(a).to_string(), p(b).to_string(), "{a}  vs  {b}");
}

#[test]
fn precedence_table() {
    let rows = [
        // ^ binds tighter than unary minus, and is right-associative
        ("-x^2", "-(x^2)"),
        ("2^3^2", "2^(3^2)"),
        ("2^-x", "2^(-x)"),
        ("-2^-x^2", "-(2^(-(x^2)))"),
        ("a*b^c", "a*(b^c)"),
        // unary minus binds tighter than * and /
        ("-a*b", "(-a)*b"),
        ("a/-b", "a/(-b)"),
        // * / over + -, all left-associative
        ("a+b*c", "a+(b*c)"),
        ("a-b-c", "(a-b)-c"),
        ("a/b/c", "(a/b)/c"),
        ("a-b+c", "(a-b)+c"),
        // arithmetic over relational over equality
        ("a+b<c*d", "(a+b)<(c*d)"),
        ("a<b==c>d", "(a<b)==(c>d)"),
        ("a!=b<=c", "a!=(b<=c)"),
        // equality over ||, || over && (LabTalk: "|| is prior to &&")
        ("a==b||c", "(a==b)||c"),
        ("a&&b||c", "a&&(b||c)"),
        ("a||b&&c", "(a||b)&&c"),
        // ternary loosest, right-associative
        ("a&&b?c:d", "(a&&b)?c:d"),
        ("a?b:c?d:e", "a?b:(c?d:e)"),
        ("a?b?c:d:e", "a?(b?c:d):e"),
        ("!a==b", "(!a)==b"),
        ("--x", "-(-x)"),
        ("+x", "x"),
        ("pow(a,b)", "a^b"),
        ("min(a,b,c)", "min(min(a,b),c)"),
        ("round(a)", "round(a,0)"),
    ];
    for (a, b) in rows {
        same(a, b);
    }
}

#[test]
fn numbers_are_locale_free() {
    let cases = [
        ("1e-3", 1e-3),
        (".5", 0.5),
        ("1.", 1.0),
        ("2E+5", 2e5),
        ("0.1", 0.1),
        ("123456789012345678901234567890", 1.2345678901234568e29),
        ("4.9e-324", 4.9e-324),
    ];
    for (src, v) in cases {
        assert_eq!(p(src).as_num_for_test(), Some(v), "{src}");
    }
    assert_eq!(p("PI").to_string(), p("pi").to_string());
}

trait NumForTest {
    fn as_num_for_test(&self) -> Option<f64>;
}
impl NumForTest for Expr {
    fn as_num_for_test(&self) -> Option<f64> {
        match self.node {
            exodus_expr::Node::Num(v) => Some(v),
            _ => None,
        }
    }
}

#[track_caller]
fn err(src: &str, want: &str) {
    match parse(src) {
        Ok(e) => panic!("{src}: parsed as {e}"),
        Err(e) => assert_eq!(e.to_string(), want, "{src}"),
    }
}

#[test]
fn errors_carry_span_and_reason() {
    err(
        "y + sinn(x)",
        "unknown function sinn at 4..8; did you mean sin?",
    );
    err("ezp(x)", "unknown function ezp at 0..3; did you mean exp?");
    err("frobnicate(x)", "unknown function frobnicate at 0..10");
    err(
        "1,5",
        "expected an operator or the end, found ',' at 1..2; ',' separates arguments, the decimal point is '.'",
    );
    err(
        "2x",
        "unexpected 'x' after number at 0..2; write the operator, e.g. 2*x",
    );
    err("1e", "exponent has no digits at 0..2");
    err("1e+", "exponent has no digits at 0..2");
    err(
        "1.2.3",
        "unexpected '.' after number at 0..4; write the operator, e.g. 2*x",
    );
    err("1e999", "number 1e999 is too large at 0..5");
    err(
        "1e-999",
        "number 1e-999 is too small, it rounds to 0 at 0..6",
    );
    err("(a+b", "expected ')', found end of input at 4..4");
    err(
        "a+",
        "expected a number, name or '(', found end of input at 2..2",
    );
    err(
        "a b",
        "expected an operator or the end, found name b at 2..3",
    );
    err(
        "a = b",
        "expected an operator or the end, found '=' at 2..3; use == to compare",
    );
    err("a & b", "unexpected '&' at 2..3; use && for logical and");
    err("a | b", "unexpected '|' at 2..3; use || for logical or");
    err(
        "a ? b",
        "expected ':' of the conditional, found end of input at 5..5",
    );
    err("sin(a, b)", "sin takes 1 argument, got 2 arguments at 0..9");
    err(
        "atan2(a)",
        "atan2 takes 2 arguments, got 1 argument at 0..8",
    );
    // One argument is the smallest value of a column, so it parses (see `tests/eval.rs`).
    assert!(parse("min(a)").is_ok());
    err("diff(a, b)", "diff: this takes one column at 0..10");
    err(
        "x \u{2212} 1",
        "unexpected character '\u{2212}' at 2..5; the minus sign is '-'",
    );
    err("x * \u{e9}", "unexpected character '\u{e9}' at 4..6");
    err(
        "col()",
        "col needs a column name or a position from 1 at 4..5; e.g. col(A), col(\"Long Name\") or col(2)",
    );
    err(
        "col(0)",
        "col needs a column name or a position from 1 at 4..5; e.g. col(A), col(\"Long Name\") or col(2)",
    );
    err("col(A)[1", "expected ']', found end of input at 8..8");
    err("\"abc", "unterminated text at 0..4");
    err(
        "",
        "expected a number, name or '(', found end of input at 0..0",
    );
}

#[test]
fn limits_are_enforced() {
    let deep = format!("{}x{}", "(".repeat(200), ")".repeat(200));
    let e = parse(&deep).unwrap_err();
    assert!(e.reason.contains("nests deeper"), "{e}");
    let unary = format!("{}x", "-".repeat(200));
    assert!(parse(&unary).unwrap_err().reason.contains("nests deeper"));
    let chain = format!("x{}", "+x".repeat(5000));
    assert!(parse(&chain).unwrap_err().reason.contains("nests deeper"));
    let pow = format!("x{}", "^x".repeat(200));
    assert!(parse(&pow).unwrap_err().reason.contains("nests deeper"));
    let long = "1".repeat(70_000);
    let e = parse(&long).unwrap_err();
    assert!(e.reason.contains("limit is 65536"), "{e}");
    // within the limits
    let ok = format!("{}x{}", "(".repeat(100), ")".repeat(100));
    assert!(parse(&ok).is_ok());
    assert!(parse(&format!("x{}", "+x".repeat(100))).is_ok());
}

#[test]
fn columns_and_formulas() {
    assert_eq!(
        p("col(A)*2 + sin(col(B))").to_string(),
        "col(A) * 2.0 + sin(col(B))"
    );
    assert_eq!(
        p("col(\"Long Name\")[i-1]").to_string(),
        "col(\"Long Name\")[i - 1.0]"
    );
    assert_eq!(p("COL(3)").to_string(), "col(3)");
    let f = parse_formula("y = a*x + b").unwrap();
    assert_eq!(f.lhs.as_ref().map(|(n, _)| n.as_str()), Some("y"));
    assert_eq!(f.expr.to_string(), "a * x + b");
    assert!(parse_formula("a*x + b").unwrap().lhs.is_none());
}

#[test]
fn printing_round_trips() {
    let sources = [
        "y0 + A*exp(-(x-xc)^2/(2*w^2))",
        "-x^2 + (-x)^2 - -3 + 2^-1",
        "a ? b : c ? d : e",
        "(a ? b : c) ? d : e",
        "a < b == (c > d) && !e || f",
        "col(A)[i - 1] * col(\"B c\")",
        "round(x, -2) + mod(7, 3) / atan2(y, x)",
        "(a+b)*(c-d)/(e/f)",
        "a - (b - c) - (d + e)",
        "-(a*b)",
        "x^(y^z) + (x^y)^z",
    ];
    for s in sources {
        let e = p(s);
        let printed = e.to_string();
        assert_eq!(p(&printed).to_string(), printed, "{s}");
    }
}
