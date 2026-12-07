//! Formulas of one variable as Origin's tick label formulas write them: `(10^7)/x`,
//! `x/60*7`, `1000*x`, `exp(x)`. Numbers (`1.5`, `2e-3`), `x`, `pi`, `+ - * / ^`, parentheses
//! and the functions `sqrt exp ln log sin cos tan asin acos atan abs`. A comma is no decimal
//! separator here: `x+2,93` does not parse.

/// Deepest nesting of parentheses, unary signs and powers read before giving up.
pub const MAX_DEPTH: usize = 64;
/// Longest formula read, in bytes.
pub const MAX_LEN: usize = 256;

/// The value of `formula` at `x`; `None` when it does not parse or its value is not finite.
pub fn eval(formula: &str, x: f64) -> Option<f64> {
    if formula.len() > MAX_LEN {
        return None;
    }
    let mut p = Parser {
        s: formula.as_bytes(),
        i: 0,
        x,
        depth: 0,
    };
    let v = p.expr()?;
    p.ws();
    (p.i == p.s.len() && v.is_finite()).then_some(v)
}

/// Whether `formula` parses (its value at 1 may still be undefined).
pub fn parses(formula: &str) -> bool {
    if formula.len() > MAX_LEN {
        return false;
    }
    let mut p = Parser {
        s: formula.as_bytes(),
        i: 0,
        x: 1.0,
        depth: 0,
    };
    p.expr().is_some() && {
        p.ws();
        p.i == p.s.len()
    }
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    x: f64,
    depth: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.s.get(self.i).is_some_and(|b| b.is_ascii_whitespace()) {
            self.i += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.ws();
        self.s.get(self.i).copied()
    }

    fn enter(&mut self) -> Option<()> {
        self.depth += 1;
        (self.depth <= MAX_DEPTH).then_some(())
    }

    fn expr(&mut self) -> Option<f64> {
        self.enter()?;
        let mut v = self.term()?;
        while let Some(op @ (b'+' | b'-')) = self.peek() {
            self.i += 1;
            let r = self.term()?;
            v = if op == b'+' { v + r } else { v - r };
        }
        self.depth -= 1;
        Some(v)
    }

    fn term(&mut self) -> Option<f64> {
        let mut v = self.unary()?;
        while let Some(op @ (b'*' | b'/')) = self.peek() {
            self.i += 1;
            let r = self.unary()?;
            v = if op == b'*' { v * r } else { v / r };
        }
        Some(v)
    }

    fn unary(&mut self) -> Option<f64> {
        self.enter()?;
        let v = match self.peek()? {
            b'-' => {
                self.i += 1;
                -self.unary()?
            }
            b'+' => {
                self.i += 1;
                self.unary()?
            }
            _ => self.power()?,
        };
        self.depth -= 1;
        Some(v)
    }

    fn power(&mut self) -> Option<f64> {
        let base = self.atom()?;
        if self.peek() == Some(b'^') {
            self.i += 1;
            // Right associative: 2^3^2 is 2^9.
            let e = self.unary()?;
            return Some(base.powf(e));
        }
        Some(base)
    }

    fn atom(&mut self) -> Option<f64> {
        match self.peek()? {
            b'(' => {
                self.i += 1;
                let v = self.expr()?;
                (self.peek()? == b')').then_some(())?;
                self.i += 1;
                Some(v)
            }
            b'0'..=b'9' | b'.' => self.number(),
            c if c.is_ascii_alphabetic() => {
                let start = self.i;
                while self.s.get(self.i).is_some_and(u8::is_ascii_alphanumeric) {
                    self.i += 1;
                }
                let name = std::str::from_utf8(&self.s[start..self.i])
                    .ok()?
                    .to_ascii_lowercase();
                match name.as_str() {
                    "x" => Some(self.x),
                    "pi" => Some(std::f64::consts::PI),
                    f => {
                        let func: fn(f64) -> f64 = match f {
                            "sqrt" => f64::sqrt,
                            "exp" => f64::exp,
                            "ln" => f64::ln,
                            "log" => f64::log10,
                            "sin" => f64::sin,
                            "cos" => f64::cos,
                            "tan" => f64::tan,
                            "asin" => f64::asin,
                            "acos" => f64::acos,
                            "atan" => f64::atan,
                            "abs" => f64::abs,
                            _ => return None,
                        };
                        (self.peek()? == b'(').then_some(())?;
                        self.i += 1;
                        let v = self.expr()?;
                        (self.peek()? == b')').then_some(())?;
                        self.i += 1;
                        Some(func(v))
                    }
                }
            }
            _ => None,
        }
    }

    fn number(&mut self) -> Option<f64> {
        let start = self.i;
        while self
            .s
            .get(self.i)
            .is_some_and(|b| b.is_ascii_digit() || *b == b'.')
        {
            self.i += 1;
        }
        if matches!(self.s.get(self.i), Some(b'e' | b'E'))
            && self.s.get(self.i + 1).is_some_and(|b| {
                b.is_ascii_digit()
                    || (matches!(b, b'+' | b'-')
                        && self.s.get(self.i + 2).is_some_and(u8::is_ascii_digit))
            })
        {
            self.i += 2;
            while self.s.get(self.i).is_some_and(u8::is_ascii_digit) {
                self.i += 1;
            }
        }
        std::str::from_utf8(&self.s[start..self.i])
            .ok()?
            .parse()
            .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corpus_formulas() {
        // `18667820__HBC-Naph-Anth_repository` Graph44: 425 nm is 23529 cm-1.
        assert!((eval("(10^7)/x", 425.0).unwrap() - 23529.411764).abs() < 1e-3);
        // `6623361` Graph6a: 300 s is 35 nm.
        assert_eq!(eval("x/60*7", 300.0), Some(35.0));
        assert_eq!(eval("1000*x", 0.5), Some(500.0));
        assert_eq!(eval("x*10^20", 2.0), Some(2e20));
        assert_eq!(eval("X-5", 7.0), Some(2.0));
        assert_eq!(eval("x - 1.70543479", 2.0), Some(2.0 - 1.70543479));
        assert_eq!(eval("1239.8/x", 2.0), Some(619.9));
        assert_eq!(eval("exp(x)", 0.0), Some(1.0));
        assert_eq!(eval("-x", 3.0), Some(-3.0));
        assert_eq!(eval("2^3^2", 0.0), Some(512.0));
        assert_eq!(eval("1.5e-3*x", 2.0), Some(3e-3));
    }

    #[test]
    fn what_does_not_parse() {
        for f in [
            "x+2,93", "", "x+", "(x", "foo(x)", "x x", "1/0*x", "sqrt(-x)",
        ] {
            assert_eq!(eval(f, 1.0), None, "{f}");
        }
        assert!(!parses("x+2,93"));
        assert!(parses("1/x"));
        // Bounded: deep nesting and long text are refused, never a stack overflow.
        let deep = "(".repeat(100) + "x" + &")".repeat(100);
        assert!(deep.len() <= MAX_LEN);
        assert_eq!(eval(&deep, 1.0), None);
        let long = "(".repeat(10_000) + "x" + &")".repeat(10_000);
        assert_eq!(eval(&long, 1.0), None);
        let signs = "-".repeat(MAX_LEN - 1) + "x";
        assert_eq!(eval(&signs, 1.0), None);
        let ok = "(".repeat(20) + "x" + &")".repeat(20);
        assert_eq!(eval(&ok, 2.0), Some(2.0));
    }
}
