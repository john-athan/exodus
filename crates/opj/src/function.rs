//! Function datasets (Origin's `F1`, `F2`, ...: data type bits 0x81, no `_` in the name): a
//! formula in `x` that Origin plots by evaluating it, with no values stored. The formula is the
//! dataset's data (`.opj`) or its blob after the two bytes `05 01` (`.opju`), up to the first
//! NUL: `x/2` in `20114138__2026_Nidoped_figures.opju` F1, `1.2*x`, `sqrt(1-x^2)*(x^2*9+1)`,
//! `25.61/sqrt(0.0096)*exp(-4*ln(2)*((x+0.1953)/0.0096)^2)`.
//!
//! The range: the dataset header's u32 0x21 is the number of points, f64 0x25 the first x and
//! f64 0x2D the step (liborigin's `Function`). 194 of the 269 corpus functions store
//! `0e 2c 13 1c fe 74 aa 81` in both doubles instead (about -1e-300, Origin's mark for "span
//! the x axis"): `17568142__Fig1.2.S1.S2.opju` FIG2 draws `x`, `1.1*x` and `0.9*x` from
//! one end of its x axis (4 to 6) to the other. Those are evaluated over the layer's x range.
//!
//! The evaluator is small on purpose: numbers, `x`, `pi`, `+ - * / ^`, parentheses and the
//! functions below; anything else (a fit parameter `a`, a typo `squr`) is refused and the plot
//! is warned, not guessed. Bounded: the formula's length, the nesting depth and the number of
//! points each have a ceiling.

/// Longest formula read, in bytes.
pub(crate) const MAX_FORMULA: usize = 1024;
/// Deepest nesting of parentheses, unary signs and powers.
const MAX_DEPTH: usize = 64;
/// Most points computed for one function plot.
pub(crate) const MAX_POINTS: usize = 100_000;

#[derive(Clone, Debug, PartialEq)]
enum Node {
    Num(f64),
    X,
    Neg(Box<Node>),
    Bin(u8, Box<Node>, Box<Node>),
    Call(Func, Box<Node>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Func {
    Sqrt,
    Exp,
    Ln,
    Log,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Abs,
}

fn func(name: &str) -> Option<Func> {
    Some(match name {
        "sqrt" => Func::Sqrt,
        "exp" => Func::Exp,
        "ln" => Func::Ln,
        "log" => Func::Log,
        "sin" => Func::Sin,
        "cos" => Func::Cos,
        "tan" => Func::Tan,
        "asin" => Func::Asin,
        "acos" => Func::Acos,
        "atan" => Func::Atan,
        "abs" => Func::Abs,
        _ => return None,
    })
}

/// A parsed formula.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Formula(Node);

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    depth: usize,
}

impl Parser<'_> {
    fn skip(&mut self) {
        while self.s.get(self.i).is_some_and(u8::is_ascii_whitespace) {
            self.i += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip();
        self.s.get(self.i).copied()
    }

    fn deeper(&mut self) -> Result<(), String> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(format!("nested more than {MAX_DEPTH} deep"));
        }
        Ok(())
    }

    fn expr(&mut self) -> Result<Node, String> {
        let mut a = self.term()?;
        while let Some(op @ (b'+' | b'-')) = self.peek() {
            self.i += 1;
            let b = self.term()?;
            a = Node::Bin(op, Box::new(a), Box::new(b));
        }
        Ok(a)
    }

    fn term(&mut self) -> Result<Node, String> {
        let mut a = self.unary()?;
        while let Some(op @ (b'*' | b'/')) = self.peek() {
            self.i += 1;
            let b = self.unary()?;
            a = Node::Bin(op, Box::new(a), Box::new(b));
        }
        Ok(a)
    }

    /// A sign binds looser than a power: `-x^2` is `-(x^2)`, and `^-1` is a power of `-1`.
    fn unary(&mut self) -> Result<Node, String> {
        match self.peek() {
            Some(b'-') => {
                self.i += 1;
                self.deeper()?;
                let n = self.unary()?;
                self.depth -= 1;
                Ok(Node::Neg(Box::new(n)))
            }
            Some(b'+') => {
                self.i += 1;
                self.deeper()?;
                let n = self.unary()?;
                self.depth -= 1;
                Ok(n)
            }
            _ => self.power(),
        }
    }

    fn power(&mut self) -> Result<Node, String> {
        let base = self.atom()?;
        if self.peek() == Some(b'^') {
            self.i += 1;
            self.deeper()?;
            let e = self.unary()?;
            self.depth -= 1;
            return Ok(Node::Bin(b'^', Box::new(base), Box::new(e)));
        }
        Ok(base)
    }

    fn atom(&mut self) -> Result<Node, String> {
        match self.peek() {
            Some(b'(') => {
                self.i += 1;
                self.deeper()?;
                let n = self.expr()?;
                self.depth -= 1;
                if self.peek() != Some(b')') {
                    return Err("a parenthesis is not closed".into());
                }
                self.i += 1;
                Ok(n)
            }
            Some(c) if c.is_ascii_digit() || c == b'.' => self.number(),
            Some(c) if c.is_ascii_alphabetic() => {
                let start = self.i;
                while self
                    .s
                    .get(self.i)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
                {
                    self.i += 1;
                }
                let word = String::from_utf8_lossy(&self.s[start..self.i]).to_ascii_lowercase();
                match word.as_str() {
                    "x" => return Ok(Node::X),
                    "pi" => return Ok(Node::Num(std::f64::consts::PI)),
                    _ => {}
                }
                let Some(f) = func(&word) else {
                    return Err(format!("\"{word}\" is not known"));
                };
                if self.peek() != Some(b'(') {
                    return Err(format!("{word} without an argument"));
                }
                self.i += 1;
                self.deeper()?;
                let n = self.expr()?;
                self.depth -= 1;
                if self.peek() != Some(b')') {
                    return Err("a parenthesis is not closed".into());
                }
                self.i += 1;
                Ok(Node::Call(f, Box::new(n)))
            }
            Some(c) => Err(format!("unexpected \"{}\"", c as char)),
            None => Err("the formula ends early".into()),
        }
    }

    fn number(&mut self) -> Result<Node, String> {
        let start = self.i;
        let digits = |p: &mut Self| {
            while p.s.get(p.i).is_some_and(u8::is_ascii_digit) {
                p.i += 1;
            }
        };
        digits(self);
        if self.s.get(self.i) == Some(&b'.') {
            self.i += 1;
            digits(self);
        }
        if matches!(self.s.get(self.i), Some(b'e' | b'E'))
            && (self.s.get(self.i + 1).is_some_and(u8::is_ascii_digit)
                || (matches!(self.s.get(self.i + 1), Some(b'+' | b'-'))
                    && self.s.get(self.i + 2).is_some_and(u8::is_ascii_digit)))
        {
            self.i += 2;
            digits(self);
        }
        let text = std::str::from_utf8(&self.s[start..self.i]).unwrap_or("");
        text.parse::<f64>()
            .map(Node::Num)
            .map_err(|_| format!("\"{text}\" is not a number"))
    }
}

impl Formula {
    /// Parses a formula; the reason when it is not one this evaluator knows.
    pub(crate) fn parse(text: &str) -> Result<Formula, String> {
        if text.len() > MAX_FORMULA {
            return Err(format!("longer than {MAX_FORMULA} bytes"));
        }
        let mut p = Parser {
            s: text.as_bytes(),
            i: 0,
            depth: 0,
        };
        let n = p.expr()?;
        if let Some(c) = p.peek() {
            return Err(format!("unexpected \"{}\"", c as char));
        }
        Ok(Formula(n))
    }

    /// The value at `x`; NaN where the formula is not defined.
    pub(crate) fn eval(&self, x: f64) -> f64 {
        fn go(n: &Node, x: f64) -> f64 {
            match n {
                Node::Num(v) => *v,
                Node::X => x,
                Node::Neg(a) => -go(a, x),
                Node::Bin(op, a, b) => {
                    let (a, b) = (go(a, x), go(b, x));
                    match op {
                        b'+' => a + b,
                        b'-' => a - b,
                        b'*' => a * b,
                        b'/' => a / b,
                        _ => a.powf(b),
                    }
                }
                Node::Call(f, a) => {
                    let a = go(a, x);
                    match f {
                        Func::Sqrt => a.sqrt(),
                        Func::Exp => a.exp(),
                        Func::Ln => a.ln(),
                        Func::Log => a.log10(),
                        Func::Sin => a.sin(),
                        Func::Cos => a.cos(),
                        Func::Tan => a.tan(),
                        Func::Asin => a.asin(),
                        Func::Acos => a.acos(),
                        Func::Atan => a.atan(),
                        Func::Abs => a.abs(),
                    }
                }
            }
        }
        go(&self.0, x)
    }
}

/// The formula text of a function dataset's data: up to the first NUL, at most
/// [`MAX_FORMULA`] bytes. `None` when it is empty, too long or not text.
pub(crate) fn formula_text(data: &[u8]) -> Option<String> {
    let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
    if end == 0 || end > MAX_FORMULA {
        return None;
    }
    // Some end in `\r\n` (`22065770__Yang_et_al_PRC_Source_Data_v1` F16).
    let s = std::str::from_utf8(&data[..end]).ok()?.trim();
    (!s.is_empty() && s.chars().all(|c| c.is_ascii_graphic() || c == ' ')).then(|| s.to_string())
}

/// The x values of a function plot: `points` values from `begin` in steps of `step` when they
/// are a usable range, else `points` values across `axis` (both ends included). The count is
/// at least 2 and at most [`MAX_POINTS`]; the second value says whether it was cut.
pub(crate) fn sample_x(points: u32, begin: f64, step: f64, axis: (f64, f64)) -> (Vec<f64>, bool) {
    let n = usize::try_from(points).unwrap_or(usize::MAX);
    let cut = n > MAX_POINTS;
    let n = n.clamp(2, MAX_POINTS);
    // Origin's "span the axis" mark is about -1e-300; a usable range is two finite doubles that
    // are zero or of a plausible size, with a positive step.
    let usable = |v: f64| v.is_finite() && (v == 0.0 || v.abs() >= 1e-200);
    let (a, d) = if usable(begin) && usable(step) && step > 0.0 {
        (begin, step)
    } else {
        let (lo, hi) = (axis.0.min(axis.1), axis.0.max(axis.1));
        (lo, (hi - lo) / (n - 1) as f64)
    };
    ((0..n).map(|i| a + d * i as f64).collect(), cut)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(f: &str, x: f64) -> f64 {
        Formula::parse(f).unwrap().eval(x)
    }

    #[test]
    fn corpus_formulas_evaluate() {
        assert_eq!(at("x/2", 3.0), 1.5);
        assert_eq!(at("X+0.5", 1.0), 1.5);
        assert_eq!(at("1.2*x", 10.0), 12.0);
        assert!((at("0.00102+0.00299*x", 2.0) - 0.007).abs() < 1e-12);
        assert!((at("8.34*10^3*Ln(2)", 0.0) - 8340.0 * 2f64.ln()).abs() < 1e-9);
        // A double minus and a negative power: 1 / (14.35 / (x + 30.15) - 0.005).
        let v = at("(14.35/(x--30.15)+-0.005)^-1", 0.0);
        assert!((v - 1.0 / (14.35 / 30.15 - 0.005)).abs() < 1e-12);
        assert!((at("sqrt(1-x^2)*(x^2*9+1)", 0.5) - 0.75f64.sqrt() * 3.25).abs() < 1e-12);
        let g = at(
            "25.61/sqrt(0.0096)*exp(-4*ln(2)*((x+0.1953)/0.0096)^2)",
            -0.1953,
        );
        assert!((g - 25.61 / 0.0096f64.sqrt()).abs() < 1e-9);
        assert_eq!(at("9.685E-6", 1.0), 9.685e-6);
        assert_eq!(at("-x^2", 3.0), -9.0);
        assert_eq!(at("2^-1", 0.0), 0.5);
        assert_eq!(at("(2.e-3)*x + 0.000034", 0.0), 0.000034);
    }

    #[test]
    fn unknown_names_and_bad_syntax_are_refused() {
        assert!(Formula::parse("squr(1-x^2)").is_err());
        assert!(Formula::parse("(a/((b*exp(c*X))+3))").is_err());
        assert!(Formula::parse("sqrt(1-x^2)(x^2*9+1)").is_err());
        assert!(Formula::parse("(x").is_err());
        assert!(Formula::parse("x+").is_err());
        assert!(Formula::parse("").is_err());
    }

    #[test]
    fn nesting_is_bounded() {
        let deep = format!(
            "{}x{}",
            "(".repeat(MAX_DEPTH + 1),
            ")".repeat(MAX_DEPTH + 1)
        );
        assert!(Formula::parse(&deep).unwrap_err().contains("nested"));
        let ok = format!(
            "{}x{}",
            "(".repeat(MAX_DEPTH - 1),
            ")".repeat(MAX_DEPTH - 1)
        );
        assert!(Formula::parse(&ok).is_ok());
        let signs = format!("{}x", "-".repeat(MAX_DEPTH + 1));
        assert!(Formula::parse(&signs).is_err());
    }

    #[test]
    fn formula_length_is_bounded() {
        let long = "x+".repeat(MAX_FORMULA) + "x";
        assert!(Formula::parse(&long).unwrap_err().contains("longer"));
        let mut data = vec![b'x'; MAX_FORMULA + 1];
        data.push(0);
        assert_eq!(formula_text(&data), None);
        assert_eq!(formula_text(b"x/2\0\0\0,\x01"), Some("x/2".to_string()));
        assert_eq!(formula_text(b"\0x"), None);
    }

    #[test]
    fn points_are_bounded_and_the_mark_spans_the_axis() {
        let (x, cut) = sample_x(u32::MAX, 0.0, 1.0, (0.0, 1.0));
        assert!(cut);
        assert_eq!(x.len(), MAX_POINTS);
        let (x, cut) = sample_x(10, -25.0, 350.0 / 9.0, (0.0, 0.6));
        assert!(!cut);
        assert_eq!(x.len(), 10);
        assert_eq!(x[0], -25.0);
        // 0e 2c 13 1c fe 74 aa 81: Origin's mark, about -1e-300.
        let mark = f64::from_le_bytes([0x0e, 0x2c, 0x13, 0x1c, 0xfe, 0x74, 0xaa, 0x81]);
        let (x, _) = sample_x(100, mark, mark, (4.0, 6.0));
        assert_eq!(x.len(), 100);
        assert_eq!(x[0], 4.0);
        assert!((x[99] - 6.0).abs() < 1e-12);
        let (x, _) = sample_x(0, 1.0, 0.0, (6.0, 4.0));
        assert_eq!(x, vec![4.0, 6.0]);
    }
}
