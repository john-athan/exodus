//! The built-in functions: names, arity and values.

use crate::special;

/// A built-in function. Names are matched without regard to case, as in
/// Origin (`SIN(x)` is `sin(x)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Func {
    Abs,
    Sqrt,
    Exp,
    Ln,
    /// Base 10, as in LabTalk.
    Log,
    Log10,
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    /// `atan2(y, x)`.
    Atan2,
    Sinh,
    Cosh,
    Tanh,
    Pow,
    Min,
    Max,
    Floor,
    Ceil,
    /// `round(x, n)`: `n` decimal places, halves away from zero (Origin's
    /// default `@RNA=1`). `round(x)` is `round(x, 0)`.
    Round,
    /// Truncation toward zero.
    Int,
    /// Origin's integer modulus: both arguments truncated to integers,
    /// `n - trunc(n/m) m`, sign of `n`. `mod(5, 0)` is NaN.
    Mod,
    /// Real remainder `x - trunc(x/y) y`, sign of `x`.
    Rmod,
    /// -1, 0 or 1.
    Sign,
    Erf,
    Erfc,
    Gamma,
    /// `ln |gamma(x)|`.
    Lgamma,
    Digamma,
    Trigamma,
    /// 1 if the argument is Origin's missing value, else 0. The one function
    /// a missing argument does not make missing.
    IsMissing,
}

pub(crate) const ALL: [Func; 33] = [
    Func::Abs,
    Func::Sqrt,
    Func::Exp,
    Func::Ln,
    Func::Log,
    Func::Log10,
    Func::Sin,
    Func::Cos,
    Func::Tan,
    Func::Asin,
    Func::Acos,
    Func::Atan,
    Func::Atan2,
    Func::Sinh,
    Func::Cosh,
    Func::Tanh,
    Func::Pow,
    Func::Min,
    Func::Max,
    Func::Floor,
    Func::Ceil,
    Func::Round,
    Func::Int,
    Func::Mod,
    Func::Rmod,
    Func::Sign,
    Func::Erf,
    Func::Erfc,
    Func::Gamma,
    Func::Lgamma,
    Func::Digamma,
    Func::Trigamma,
    Func::IsMissing,
];

impl Func {
    pub fn name(self) -> &'static str {
        match self {
            Func::Abs => "abs",
            Func::Sqrt => "sqrt",
            Func::Exp => "exp",
            Func::Ln => "ln",
            Func::Log => "log",
            Func::Log10 => "log10",
            Func::Sin => "sin",
            Func::Cos => "cos",
            Func::Tan => "tan",
            Func::Asin => "asin",
            Func::Acos => "acos",
            Func::Atan => "atan",
            Func::Atan2 => "atan2",
            Func::Sinh => "sinh",
            Func::Cosh => "cosh",
            Func::Tanh => "tanh",
            Func::Pow => "pow",
            Func::Min => "min",
            Func::Max => "max",
            Func::Floor => "floor",
            Func::Ceil => "ceil",
            Func::Round => "round",
            Func::Int => "int",
            Func::Mod => "mod",
            Func::Rmod => "rmod",
            Func::Sign => "sign",
            Func::Erf => "erf",
            Func::Erfc => "erfc",
            Func::Gamma => "gamma",
            Func::Lgamma => "lgamma",
            Func::Digamma => "digamma",
            Func::Trigamma => "trigamma",
            Func::IsMissing => "ismissing",
        }
    }

    pub fn by_name(name: &str) -> Option<Func> {
        ALL.iter()
            .copied()
            .find(|f| f.name().eq_ignore_ascii_case(name))
    }

    /// Number of arguments after parsing (`round(x)` becomes `round(x, 0)`;
    /// `min(a, b, c)` becomes `min(min(a, b), c)`).
    pub fn arity(self) -> usize {
        match self {
            Func::Atan2
            | Func::Pow
            | Func::Min
            | Func::Max
            | Func::Round
            | Func::Mod
            | Func::Rmod => 2,
            _ => 1,
        }
    }

    /// Value for non-missing arguments.
    pub(crate) fn apply1(self, x: f64) -> f64 {
        match self {
            Func::Abs => x.abs(),
            Func::Sqrt => x.sqrt(),
            Func::Exp => x.exp(),
            Func::Ln => x.ln(),
            Func::Log | Func::Log10 => x.log10(),
            Func::Sin => x.sin(),
            Func::Cos => x.cos(),
            Func::Tan => x.tan(),
            Func::Asin => x.asin(),
            Func::Acos => x.acos(),
            Func::Atan => x.atan(),
            Func::Sinh => x.sinh(),
            Func::Cosh => x.cosh(),
            Func::Tanh => x.tanh(),
            Func::Floor => x.floor(),
            Func::Ceil => x.ceil(),
            Func::Int => x.trunc(),
            Func::Sign => {
                if x > 0.0 {
                    1.0
                } else if x < 0.0 {
                    -1.0
                } else if x == 0.0 {
                    0.0
                } else {
                    f64::NAN
                }
            }
            Func::Erf => special::erf(x),
            Func::Erfc => special::erfc(x),
            Func::Gamma => special::gamma(x),
            Func::Lgamma => special::lgamma(x),
            Func::Digamma => special::digamma(x),
            Func::Trigamma => special::trigamma(x),
            Func::IsMissing => f64::from(u8::from(ordinate_model::is_missing(x))),
            Func::Atan2
            | Func::Pow
            | Func::Min
            | Func::Max
            | Func::Round
            | Func::Mod
            | Func::Rmod => f64::NAN,
        }
    }

    /// Value for non-missing arguments.
    pub(crate) fn apply2(self, x: f64, y: f64) -> f64 {
        match self {
            Func::Atan2 => x.atan2(y),
            Func::Pow => pow(x, y),
            Func::Min => {
                if x.is_nan() || y.is_nan() {
                    f64::NAN
                } else {
                    x.min(y)
                }
            }
            Func::Max => {
                if x.is_nan() || y.is_nan() {
                    f64::NAN
                } else {
                    x.max(y)
                }
            }
            Func::Round => round(x, y),
            Func::Mod => {
                let (n, m) = (x.trunc(), y.trunc());
                if m == 0.0 { f64::NAN } else { n % m }
            }
            Func::Rmod => x % y,
            _ => f64::NAN,
        }
    }
}

/// `x^y`. Small integer exponents multiply (exactly `x*x` for 2), others
/// use `powf`; the choice depends only on `y`, so it is deterministic.
#[inline]
pub(crate) fn pow(x: f64, y: f64) -> f64 {
    if y == 2.0 {
        x * x
    } else if y == y.trunc() && y.abs() <= 16.0 {
        x.powi(y as i32)
    } else {
        x.powf(y)
    }
}

/// `round(x, n)`: `n` decimal places (negative: tens, hundreds, ...),
/// halves away from zero. NaN for a non-integer `n`.
fn round(x: f64, n: f64) -> f64 {
    if n != n.trunc() {
        return f64::NAN;
    }
    if !x.is_finite() {
        return x;
    }
    if n == 0.0 {
        return x.round();
    }
    if n > 0.0 {
        if n > 330.0 {
            return x;
        }
        let s = 10f64.powi(n as i32);
        let r = (x * s).round() / s;
        if r.is_finite() { r } else { x }
    } else {
        let s = if n < -330.0 {
            f64::INFINITY
        } else {
            10f64.powi(-n as i32)
        };
        if s.is_infinite() {
            return 0.0f64.copysign(x);
        }
        (x / s).round() * s
    }
}
