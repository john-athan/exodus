//! Symbolic differentiation and algebraic simplification.
//!
//! The simplifier applies `x + 0 = x`, `x * 1 = x`, `x * 0 = 0`, `x ^ 1 = x`,
//! `x ^ 0 = 1`, `--x = x` and folds constants. `x * 0 = 0` is true for every
//! finite, non-missing `x`; that is what a derivative needs, but it would
//! hide a missing value in a column formula, which is why [`crate::compile`]
//! only folds constants and never applies these rules on its own.

use crate::ast::{BinOp, Expr, Node, Span, UnOp};
use crate::compile::fold;
use crate::error::Error;
use crate::func::Func;

/// Largest derivative, in nodes, before differentiation gives up.
pub const MAX_DERIVATIVE_NODES: usize = 1_000_000;

impl Expr {
    /// The partial derivative with respect to the variable or parameter
    /// `var`, simplified. Comparisons, `floor`, `round`, `sign`, `mod` and
    /// the like are piecewise constant and differentiate to 0; `abs`, `min`,
    /// `max` and `?:` differentiate piecewise.
    pub fn derivative(&self, var: &str) -> Result<Expr, Error> {
        let mut d = Diff {
            var,
            budget: MAX_DERIVATIVE_NODES,
        };
        d.d(self)
    }

    /// Fold constants and apply the identities above.
    pub fn simplify(&self) -> Expr {
        let span = self.span;
        match &self.node {
            Node::Num(_) | Node::Var(_) | Node::Col(_) => self.clone(),
            Node::ColAt(c, r) => Expr::new(Node::ColAt(c.clone(), Box::new(r.simplify())), span),
            Node::Unary(UnOp::Neg, a) => neg(a.simplify(), span),
            Node::Unary(op, a) => fold(&Expr::unary(*op, a.simplify(), span)),
            Node::Binary(op, a, b) => bin(*op, a.simplify(), b.simplify(), span),
            Node::Call(f, args) => call(*f, args.iter().map(Expr::simplify).collect(), span),
            Node::Cond(c, a, b) => cond(c.simplify(), a.simplify(), b.simplify(), span),
            Node::Vector(f, args) => Expr::new(
                Node::Vector(*f, args.iter().map(Expr::simplify).collect()),
                span,
            ),
        }
    }
}

fn is(e: &Expr, v: f64) -> bool {
    e.as_num() == Some(v)
}

fn num(v: f64, span: Span) -> Expr {
    Expr::num(v, span)
}

fn neg(a: Expr, span: Span) -> Expr {
    match a.node {
        Node::Num(v) => num(-v, span),
        Node::Unary(UnOp::Neg, inner) => *inner,
        Node::Binary(BinOp::Sub, x, y) => Expr::new(Node::Binary(BinOp::Sub, y, x), span),
        _ => Expr::unary(UnOp::Neg, a, span),
    }
}

/// A binary node with the identities applied; constants fold through
/// [`fold`], so they follow the evaluation rules exactly.
fn bin(op: BinOp, a: Expr, b: Expr, span: Span) -> Expr {
    if a.as_num().is_some() && b.as_num().is_some() {
        return fold(&Expr::new(Node::Binary(op, Box::new(a), Box::new(b)), span));
    }
    match op {
        BinOp::Add => {
            if is(&a, 0.0) {
                return b;
            }
            if is(&b, 0.0) {
                return a;
            }
            if let Node::Unary(UnOp::Neg, y) = b.node {
                return bin(BinOp::Sub, a, *y, span);
            }
            if let Some(v) = b.as_num().filter(|v| *v < 0.0) {
                return bin(BinOp::Sub, a, num(-v, b.span), span);
            }
        }
        BinOp::Sub => {
            if is(&b, 0.0) {
                return a;
            }
            if is(&a, 0.0) {
                return neg(b, span);
            }
            if let Node::Unary(UnOp::Neg, y) = b.node {
                return bin(BinOp::Add, a, *y, span);
            }
        }
        BinOp::Mul => {
            if is(&a, 0.0) || is(&b, 0.0) {
                return num(0.0, span);
            }
            if is(&a, 1.0) {
                return b;
            }
            if is(&b, 1.0) {
                return a;
            }
            if is(&a, -1.0) {
                return neg(b, span);
            }
            if is(&b, -1.0) {
                return neg(a, span);
            }
            // Constants to the left, and merged: c1 * (c2 * u) = (c1 c2) * u.
            if b.as_num().is_some() {
                return bin(BinOp::Mul, b, a, span);
            }
            if let (Some(c1), Node::Binary(BinOp::Mul, l, r)) = (a.as_num(), &b.node)
                && let Some(c2) = l.as_num()
            {
                let c = bin(BinOp::Mul, num(c1, a.span), num(c2, l.span), span);
                return bin(BinOp::Mul, c, (**r).clone(), span);
            }
            if let Node::Unary(UnOp::Neg, x) = a.node {
                return neg(bin(BinOp::Mul, *x, b, span), span);
            }
            if let Node::Unary(UnOp::Neg, y) = b.node {
                return neg(bin(BinOp::Mul, a, *y, span), span);
            }
        }
        BinOp::Div => {
            if is(&a, 0.0) {
                return num(0.0, span);
            }
            if is(&b, 1.0) {
                return a;
            }
            if is(&b, -1.0) {
                return neg(a, span);
            }
        }
        BinOp::Pow => {
            if is(&b, 1.0) {
                return a;
            }
            if is(&b, 0.0) {
                return num(1.0, span);
            }
        }
        _ => {}
    }
    Expr::new(Node::Binary(op, Box::new(a), Box::new(b)), span)
}

fn call(f: Func, args: Vec<Expr>, span: Span) -> Expr {
    fold(&Expr::call(f, args, span))
}

fn cond(c: Expr, a: Expr, b: Expr, span: Span) -> Expr {
    if a == b {
        return a;
    }
    fold(&Expr::new(
        Node::Cond(Box::new(c), Box::new(a), Box::new(b)),
        span,
    ))
}

struct Diff<'a> {
    var: &'a str,
    budget: usize,
}

impl Diff<'_> {
    /// A copy of `e` for the result, charged against the size budget.
    fn take(&mut self, e: &Expr) -> Result<Expr, Error> {
        let n = e.size();
        if n > self.budget {
            return Err(Error::new(
                e.span,
                format!(
                    "the derivative by {} grows past {MAX_DERIVATIVE_NODES} nodes",
                    self.var
                ),
            ));
        }
        self.budget -= n;
        Ok(e.simplify())
    }

    fn d(&mut self, e: &Expr) -> Result<Expr, Error> {
        let s = e.span;
        if !e.depends_on(self.var) {
            return Ok(num(0.0, s));
        }
        Ok(match &e.node {
            // Columns are not parameters: nothing that reads one varies with them.
            Node::Num(_) | Node::Col(_) | Node::ColAt(..) | Node::Vector(..) => num(0.0, s),
            Node::Var(n) => num(if n == self.var { 1.0 } else { 0.0 }, s),
            Node::Unary(UnOp::Neg, a) => neg(self.d(a)?, s),
            Node::Unary(UnOp::Not, _) => num(0.0, s),
            Node::Binary(op, ..) if op.is_comparison() || matches!(op, BinOp::And | BinOp::Or) => {
                num(0.0, s)
            }
            Node::Binary(BinOp::Add, a, b) => bin(BinOp::Add, self.d(a)?, self.d(b)?, s),
            Node::Binary(BinOp::Sub, a, b) => bin(BinOp::Sub, self.d(a)?, self.d(b)?, s),
            Node::Binary(BinOp::Mul, a, b) => self.mul(a, b, s)?,
            Node::Binary(BinOp::Div, a, b) => self.div(a, b, s)?,
            Node::Binary(BinOp::Pow, a, b) => self.pow(a, b, s)?,
            Node::Binary(..) => num(0.0, s),
            Node::Cond(c, a, b) => self.cond(c, a, b, s)?,
            Node::Call(f, args) if args.len() == 2 => self.call2(*f, &args[0], &args[1], s)?,
            Node::Call(f, args) => match args.first() {
                Some(u) => self.call1(*f, u, s)?,
                None => num(0.0, s),
            },
        })
    }

    // Each rule is its own small function so the recursion through `d`
    // carries one small frame per level, not the locals of every rule.

    #[inline(never)]
    fn mul(&mut self, a: &Expr, b: &Expr, s: Span) -> Result<Expr, Error> {
        let (da, db) = (self.d(a)?, self.d(b)?);
        let l = bin(BinOp::Mul, da, self.take(b)?, s);
        let r = bin(BinOp::Mul, self.take(a)?, db, s);
        Ok(bin(BinOp::Add, l, r, s))
    }

    #[inline(never)]
    fn div(&mut self, a: &Expr, b: &Expr, s: Span) -> Result<Expr, Error> {
        let da = self.d(a)?;
        if !b.depends_on(self.var) {
            return Ok(bin(BinOp::Div, da, self.take(b)?, s));
        }
        // (a' b - a b') / b^2
        let db = self.d(b)?;
        let top = bin(
            BinOp::Sub,
            bin(BinOp::Mul, da, self.take(b)?, s),
            bin(BinOp::Mul, self.take(a)?, db, s),
            s,
        );
        Ok(bin(
            BinOp::Div,
            top,
            bin(BinOp::Pow, self.take(b)?, num(2.0, s), s),
            s,
        ))
    }

    #[inline(never)]
    fn cond(&mut self, c: &Expr, a: &Expr, b: &Expr, s: Span) -> Result<Expr, Error> {
        let (da, db) = (self.d(a)?, self.d(b)?);
        Ok(cond(self.take(c)?, da, db, s))
    }

    fn pow(&mut self, a: &Expr, b: &Expr, s: Span) -> Result<Expr, Error> {
        let da = self.d(a)?;
        if !b.depends_on(self.var) {
            // b a^(b-1) a'
            let b1 = bin(BinOp::Sub, self.take(b)?, num(1.0, s), s);
            let p = bin(BinOp::Pow, self.take(a)?, b1, s);
            return Ok(bin(BinOp::Mul, bin(BinOp::Mul, self.take(b)?, p, s), da, s));
        }
        let db = self.d(b)?;
        let ab = bin(BinOp::Pow, self.take(a)?, self.take(b)?, s);
        let ln_a = call(Func::Ln, vec![self.take(a)?], s);
        if !a.depends_on(self.var) {
            // a^b ln(a) b'
            return Ok(bin(BinOp::Mul, bin(BinOp::Mul, ab, ln_a, s), db, s));
        }
        // a^b (b' ln(a) + b a' / a)
        let t1 = bin(BinOp::Mul, db, ln_a, s);
        let t2 = bin(
            BinOp::Div,
            bin(BinOp::Mul, self.take(b)?, da, s),
            self.take(a)?,
            s,
        );
        Ok(bin(BinOp::Mul, ab, bin(BinOp::Add, t1, t2, s), s))
    }

    #[inline(never)]
    fn call2(&mut self, f: Func, u: &Expr, v: &Expr, s: Span) -> Result<Expr, Error> {
        let mul = |a, b| bin(BinOp::Mul, a, b, s);
        let div = |a, b| bin(BinOp::Div, a, b, s);
        let sq = |a| bin(BinOp::Pow, a, num(2.0, s), s);
        Ok(match f {
            Func::Pow => self.pow(u, v, s)?,
            Func::Min | Func::Max => {
                let op = if f == Func::Min { BinOp::Le } else { BinOp::Ge };
                let c = bin(op, self.take(u)?, self.take(v)?, s);
                let (du, dv) = (self.d(u)?, self.d(v)?);
                cond(c, du, dv, s)
            }
            Func::Atan2 => {
                // atan2(y, x)' = (x y' - y x') / (x^2 + y^2)
                let (dy, dx) = (self.d(u)?, self.d(v)?);
                let top = bin(
                    BinOp::Sub,
                    mul(self.take(v)?, dy),
                    mul(self.take(u)?, dx),
                    s,
                );
                let bottom = bin(BinOp::Add, sq(self.take(v)?), sq(self.take(u)?), s);
                div(top, bottom)
            }
            Func::Rmod => {
                // x - int(x/y) y: x' - int(x/y) y'
                let (du, dv) = (self.d(u)?, self.d(v)?);
                let q = call(Func::Int, vec![div(self.take(u)?, self.take(v)?)], s);
                bin(BinOp::Sub, du, mul(q, dv), s)
            }
            _ => num(0.0, s), // round, mod: piecewise constant
        })
    }

    #[inline(never)]
    fn call1(&mut self, f: Func, u: &Expr, s: Span) -> Result<Expr, Error> {
        let du = self.d(u)?;
        let u = self.take(u)?;
        chain(f, u, du, s)
    }
}

/// `d/dv f(u)` from `u` and `du = d/dv u`: no recursion here.
fn chain(f: Func, u: Expr, du: Expr, s: Span) -> Result<Expr, Error> {
    let zero = num(0.0, s);
    let mul = |a, b| bin(BinOp::Mul, a, b, s);
    let div = |a, b| bin(BinOp::Div, a, b, s);
    let sq = |a| bin(BinOp::Pow, a, num(2.0, s), s);
    let f1 = |g: Func, a: Expr| call(g, vec![a], s);
    let outer = match f {
        Func::Abs => f1(Func::Sign, u),
        Func::Sqrt => return Ok(div(du, mul(num(2.0, s), f1(Func::Sqrt, u)))),
        Func::Exp => f1(Func::Exp, u),
        Func::Ln => return Ok(div(du, u)),
        Func::Log | Func::Log10 => return Ok(div(du, mul(u, num(std::f64::consts::LN_10, s)))),
        Func::Sin => f1(Func::Cos, u),
        Func::Cos => neg(f1(Func::Sin, u), s),
        Func::Tan => return Ok(div(du, sq(f1(Func::Cos, u)))),
        Func::Asin | Func::Acos => {
            let r = div(du, f1(Func::Sqrt, bin(BinOp::Sub, num(1.0, s), sq(u), s)));
            return Ok(if f == Func::Asin { r } else { neg(r, s) });
        }
        Func::Atan => return Ok(div(du, bin(BinOp::Add, num(1.0, s), sq(u), s))),
        Func::Sinh => f1(Func::Cosh, u),
        Func::Cosh => f1(Func::Sinh, u),
        Func::Tanh => return Ok(div(du, sq(f1(Func::Cosh, u)))),
        Func::Erf | Func::Erfc => {
            let g = mul(
                num(std::f64::consts::FRAC_2_SQRT_PI, s),
                f1(Func::Exp, neg(sq(u), s)),
            );
            if f == Func::Erf { g } else { neg(g, s) }
        }
        Func::Gamma => mul(f1(Func::Gamma, u.clone()), f1(Func::Digamma, u)),
        Func::Lgamma => f1(Func::Digamma, u),
        Func::Digamma => f1(Func::Trigamma, u),
        Func::Trigamma => {
            return Err(Error::new(s, "trigamma has no derivative here"));
        }
        // floor, ceil, int, sign, ismissing: piecewise constant
        _ => return Ok(zero),
    };
    Ok(mul(outer, du))
}
