//! Compilation to a flat stack program, constant folding, and the one set of
//! value rules (missing values, NaN) that both folding and evaluation use.

use crate::ast::{BinOp, ColumnRef, Expr, Node, Span, UnOp};
use crate::error::{Error, closest};
use crate::func::{Func, pow};
use crate::vector::{Ready, VecFn, interpolate};
use exodus_model::MISSING;

const MISSING_BITS: u64 = MISSING.to_bits();

#[inline(always)]
fn missing(x: f64) -> bool {
    x.to_bits() == MISSING_BITS
}

#[inline(always)]
fn truth(x: bool) -> f64 {
    if x { 1.0 } else { 0.0 }
}

/// The value rules, shared by evaluation and constant folding.
pub(crate) mod sem {
    use super::*;

    #[inline(always)]
    pub fn unary(op: UnOp, a: f64) -> f64 {
        if missing(a) {
            return MISSING;
        }
        match op {
            UnOp::Neg => -a,
            UnOp::Not => {
                if a.is_nan() {
                    f64::NAN
                } else {
                    truth(a == 0.0)
                }
            }
        }
    }

    #[inline(always)]
    pub fn binary(op: BinOp, a: f64, b: f64) -> f64 {
        let any_missing = missing(a) | missing(b);
        if op.is_comparison() {
            if any_missing {
                return 0.0;
            }
            if a.is_nan() || b.is_nan() {
                return f64::NAN;
            }
            return truth(match op {
                BinOp::Lt => a < b,
                BinOp::Le => a <= b,
                BinOp::Gt => a > b,
                BinOp::Ge => a >= b,
                BinOp::Eq => a == b,
                _ => a != b,
            });
        }
        if any_missing {
            return MISSING;
        }
        match op {
            BinOp::Add => a + b,
            BinOp::Sub => a - b,
            BinOp::Mul => a * b,
            BinOp::Div => a / b,
            BinOp::Pow => pow(a, b),
            BinOp::And | BinOp::Or => {
                if a.is_nan() || b.is_nan() {
                    f64::NAN
                } else if op == BinOp::And {
                    truth(a != 0.0 && b != 0.0)
                } else {
                    truth(a != 0.0 || b != 0.0)
                }
            }
            _ => f64::NAN,
        }
    }

    #[inline(always)]
    pub fn call1(f: Func, a: f64) -> f64 {
        if missing(a) && f != Func::IsMissing {
            MISSING
        } else {
            f.apply1(a)
        }
    }

    #[inline(always)]
    pub fn call2(f: Func, a: f64, b: f64) -> f64 {
        if missing(a) | missing(b) {
            MISSING
        } else {
            f.apply2(a, b)
        }
    }

    /// The branch a condition selects: `Some(true)` for then, `Some(false)`
    /// for else, `Err(v)` when the result is `v` (missing or NaN) without
    /// evaluating either branch.
    #[inline(always)]
    pub fn branch(c: f64) -> Result<bool, f64> {
        if missing(c) {
            Err(MISSING)
        } else if c.is_nan() {
            Err(f64::NAN)
        } else {
            Ok(c != 0.0)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Op {
    Const(f64),
    Var(u32),
    Param(u32),
    Col(u32),
    ColAt(u32),
    /// Vector function `k` in this row.
    Vector(u32),
    /// Pop x, push the value of `interp` table `k` there.
    Interp(u32),
    Neg,
    Not,
    Add,
    Sub,
    Mul,
    Div,
    Square,
    PowI(i32),
    Bin(BinOp),
    F1(Func),
    F2(Func),
    /// Pop the condition: missing or NaN pushes that and jumps to `end`;
    /// false jumps to `els`; true falls through to the then-branch.
    Branch {
        els: u32,
        end: u32,
    },
    Jump(u32),
}

/// Where the compiled program finds its inputs.
pub(crate) trait Inputs {
    fn var(&self, i: usize) -> f64;
    fn param(&self, i: usize) -> f64;
    fn col(&self, k: usize) -> f64;
    /// Column `k` at 1-based row `row` (any value; non-integers and rows
    /// outside the column give MISSING).
    fn col_at(&self, k: usize, row: f64) -> f64;
    /// The prepared vector function `k`, and the current row from 0.
    fn vector(&self, k: usize) -> Option<(&Ready, usize)> {
        let _ = k;
        None
    }
}

/// A vector function of a compiled column formula: its arguments as programs, and the columns
/// they read (whose lengths say for how many rows the arguments are evaluated).
#[derive(Clone, Debug)]
pub(crate) struct VectorCall {
    pub f: VecFn,
    pub args: Vec<Vec<Op>>,
    pub columns: Vec<u32>,
    pub stack: usize,
}

struct Slices<'a> {
    vars: &'a [f64],
    params: &'a [f64],
}

impl Inputs for Slices<'_> {
    #[inline(always)]
    fn var(&self, i: usize) -> f64 {
        self.vars[i]
    }
    #[inline(always)]
    fn param(&self, i: usize) -> f64 {
        self.params[i]
    }
    fn col(&self, _: usize) -> f64 {
        f64::NAN
    }
    fn col_at(&self, _: usize, _: f64) -> f64 {
        f64::NAN
    }
}

/// Resolves a `col(...)` reference to the app's column index.
pub type ColumnResolver<'a> = &'a dyn Fn(&ColumnRef) -> Option<usize>;

/// How names in an expression bind.
pub struct Scope<'a> {
    /// Variables, read from the first slice given to [`Program::eval`].
    pub vars: &'a [&'a str],
    /// Parameters, read from the second slice.
    pub params: &'a [&'a str],
    /// Resolves `col(...)` to the index the app's [`crate::Columns`] uses;
    /// `None` means columns are not allowed here.
    pub columns: Option<ColumnResolver<'a>>,
}

/// A compiled expression: a flat stack program. Evaluating it allocates
/// nothing for expressions up to 32 stack slots deep (anything a person
/// writes; deeper ones use one heap buffer per call).
#[derive(Clone, Debug)]
pub struct Program {
    ops: Vec<Op>,
    stack: usize,
    n_vars: usize,
    n_params: usize,
    /// Inner calls come before the ones that read them.
    pub(crate) vectors: Vec<VectorCall>,
    /// The columns the program reads outside and inside vector functions.
    pub(crate) columns: Vec<u32>,
}

impl Program {
    pub(crate) fn reads_one_row(&self) -> bool {
        !self.ops.iter().any(|op| {
            matches!(
                op,
                Op::Var(_) | Op::ColAt(_) | Op::Vector(_) | Op::Interp(_)
            )
        })
    }
}

const INLINE_STACK: usize = 32;

/// Compile `expr` with the names in `scope`. Constant subexpressions are
/// folded under the same value rules as evaluation, so folding never
/// changes a result.
pub fn compile(expr: &Expr, scope: &Scope<'_>) -> Result<Program, Error> {
    for (i, n) in scope.vars.iter().chain(scope.params.iter()).enumerate() {
        if n.eq_ignore_ascii_case("pi") {
            return Err(Error::new(Span::default(), "pi is a constant, not a name"));
        }
        if scope
            .vars
            .iter()
            .chain(scope.params.iter())
            .take(i)
            .any(|m| m == n)
        {
            return Err(Error::new(
                Span::default(),
                format!("name {n} is given twice"),
            ));
        }
    }
    let folded = fold(expr);
    let mut c = Compiler {
        scope,
        ops: Vec::new(),
        depth: 0,
        max: 0,
        vectors: Vec::new(),
        columns: Vec::new(),
    };
    c.emit(&folded)?;
    Ok(Program {
        ops: c.ops,
        stack: c.max.max(1),
        n_vars: scope.vars.len(),
        n_params: scope.params.len(),
        vectors: c.vectors,
        columns: c.columns,
    })
}

struct Compiler<'s, 'a> {
    scope: &'s Scope<'a>,
    ops: Vec<Op>,
    depth: usize,
    max: usize,
    vectors: Vec<VectorCall>,
    columns: Vec<u32>,
}

impl Compiler<'_, '_> {
    fn push(&mut self, op: Op, delta: isize) {
        self.ops.push(op);
        self.depth = self.depth.saturating_add_signed(delta);
        self.max = self.max.max(self.depth);
    }

    fn column(&mut self, c: &ColumnRef, span: Span) -> Result<u32, Error> {
        let Some(resolve) = self.scope.columns else {
            return Err(Error::new(span, format!("col({c}) cannot be used here"))
                .hint("columns are read only in column formulas"));
        };
        let k = resolve(c)
            .map(|k| k as u32)
            .ok_or_else(|| Error::new(span, format!("no column {c}")))?;
        if !self.columns.contains(&k) {
            self.columns.push(k);
        }
        Ok(k)
    }

    /// A column written without `col(...)`, as Origin allows: `B-D`, `This/2`.
    fn named_column(&self, name: &str) -> Option<u32> {
        let resolve = self.scope.columns?;
        let c = if name.eq_ignore_ascii_case("this") {
            ColumnRef::This
        } else {
            ColumnRef::Name(name.to_string())
        };
        resolve(&c).map(|k| k as u32)
    }

    fn vector(&mut self, f: VecFn, args: &[Expr], span: Span) -> Result<(), Error> {
        if self.scope.columns.is_none() {
            return Err(Error::new(
                span,
                format!("{} reads a column and cannot be used here", f.name()),
            ));
        }
        // `interp` evaluates its x in each row; the rest of its arguments are whole columns.
        let (row_args, whole) = args.split_at(usize::from(f == VecFn::Interp).min(args.len()));
        for a in row_args {
            self.emit(a)?;
        }
        let mut programs = Vec::new();
        let mut columns = Vec::new();
        let mut stack = 1;
        for a in whole {
            let outer = (
                std::mem::take(&mut self.ops),
                self.depth,
                self.max,
                std::mem::take(&mut self.columns),
            );
            (self.depth, self.max) = (0, 0);
            self.emit(a)?;
            programs.push(std::mem::replace(&mut self.ops, outer.0));
            stack = stack.max(self.max);
            let read = std::mem::replace(&mut self.columns, outer.3);
            for k in read {
                if !columns.contains(&k) {
                    columns.push(k);
                }
                if !self.columns.contains(&k) {
                    self.columns.push(k);
                }
            }
            (self.depth, self.max) = (outer.1, outer.2);
        }
        if columns.is_empty() && f != VecFn::Data {
            return Err(Error::new(span, format!("{} needs a column", f.name())));
        }
        let k = self.vectors.len() as u32;
        self.vectors.push(VectorCall {
            f,
            args: programs,
            columns,
            stack,
        });
        if f == VecFn::Interp {
            self.push(Op::Interp(k), 0);
        } else {
            self.push(Op::Vector(k), 1);
        }
        Ok(())
    }

    fn emit(&mut self, e: &Expr) -> Result<(), Error> {
        match &e.node {
            Node::Num(v) => self.push(Op::Const(*v), 1),
            Node::Var(n) => {
                if let Some(i) = self.scope.vars.iter().position(|v| v == n) {
                    self.push(Op::Var(i as u32), 1);
                } else if let Some(i) = self.scope.params.iter().position(|v| v == n) {
                    self.push(Op::Param(i as u32), 1);
                } else if let Some(k) = self.named_column(n) {
                    if !self.columns.contains(&k) {
                        self.columns.push(k);
                    }
                    self.push(Op::Col(k), 1);
                } else {
                    let names = self.scope.vars.iter().chain(self.scope.params.iter());
                    let mut err = Error::new(e.span, format!("unknown name {n}"));
                    if let Some(c) = closest(n, names.clone().copied()) {
                        err = err.hint(format!("did you mean {c}?"));
                    } else if self.scope.columns.is_some() {
                        err = err.hint(format!("there is no column {n} either"));
                    } else {
                        let all: Vec<&str> = names.copied().collect();
                        if !all.is_empty() && all.len() <= 12 {
                            err = err.hint(format!("the names here are {}", all.join(", ")));
                        }
                    }
                    return Err(err);
                }
            }
            Node::Col(c) => {
                let k = self.column(c, e.span)?;
                self.push(Op::Col(k), 1);
            }
            Node::ColAt(c, row) => {
                let k = self.column(c, e.span)?;
                self.emit(row)?;
                self.push(Op::ColAt(k), 0);
            }
            Node::Unary(op, a) => {
                self.emit(a)?;
                self.push(
                    match op {
                        UnOp::Neg => Op::Neg,
                        UnOp::Not => Op::Not,
                    },
                    0,
                );
            }
            Node::Binary(BinOp::Pow, a, b) if b.as_num().is_some() => {
                let y = b.as_num().unwrap_or(f64::NAN);
                self.emit(a)?;
                if y == 2.0 {
                    self.push(Op::Square, 0);
                } else if y == y.trunc() && y.abs() <= 16.0 {
                    self.push(Op::PowI(y as i32), 0);
                } else {
                    self.push(Op::Const(y), 1);
                    self.push(Op::Bin(BinOp::Pow), -1);
                }
            }
            Node::Binary(op, a, b) => {
                self.emit(a)?;
                self.emit(b)?;
                let op = match op {
                    BinOp::Add => Op::Add,
                    BinOp::Sub => Op::Sub,
                    BinOp::Mul => Op::Mul,
                    BinOp::Div => Op::Div,
                    other => Op::Bin(*other),
                };
                self.push(op, -1);
            }
            Node::Call(f, args) => {
                for a in args {
                    self.emit(a)?;
                }
                match args.len() {
                    1 => self.push(Op::F1(*f), 0),
                    2 => self.push(Op::F2(*f), -1),
                    n => {
                        return Err(Error::new(
                            e.span,
                            format!("{} with {n} arguments cannot be compiled", f.name()),
                        ));
                    }
                }
            }
            Node::Vector(f, args) => self.vector(*f, args, e.span)?,
            Node::Cond(c, a, b) => {
                self.emit(c)?;
                let at = self.ops.len();
                self.push(Op::Branch { els: 0, end: 0 }, -1);
                self.emit(a)?;
                let jump = self.ops.len();
                self.push(Op::Jump(0), -1);
                let els = self.ops.len() as u32;
                self.emit(b)?;
                let end = self.ops.len() as u32;
                self.ops[at] = Op::Branch { els, end };
                self.ops[jump] = Op::Jump(end);
            }
        }
        Ok(())
    }
}

/// Fold constant subexpressions. A fold happens only when every operand is
/// a number and the result is finite and not missing, so the folded program
/// gives bit for bit what the unfolded one would.
pub(crate) fn fold(e: &Expr) -> Expr {
    let span = e.span;
    let node = match &e.node {
        Node::Num(_) | Node::Var(_) | Node::Col(_) => return e.clone(),
        Node::ColAt(c, r) => Node::ColAt(c.clone(), Box::new(fold(r))),
        Node::Unary(op, a) => {
            let a = fold(a);
            if let Some(v) = a.as_num().map(|x| sem::unary(*op, x)).filter(|v| ok(*v)) {
                return Expr::num(v, span);
            }
            Node::Unary(*op, Box::new(a))
        }
        Node::Binary(op, a, b) => {
            let (a, b) = (fold(a), fold(b));
            if let (Some(x), Some(y)) = (a.as_num(), b.as_num()) {
                let v = sem::binary(*op, x, y);
                if ok(v) {
                    return Expr::num(v, span);
                }
            }
            Node::Binary(*op, Box::new(a), Box::new(b))
        }
        Node::Call(f, args) => {
            let args: Vec<Expr> = args.iter().map(fold).collect();
            let nums: Vec<f64> = args.iter().filter_map(Expr::as_num).collect();
            if nums.len() == args.len() {
                let v = match nums[..] {
                    [x] => sem::call1(*f, x),
                    [x, y] => sem::call2(*f, x, y),
                    _ => f64::NAN,
                };
                if ok(v) {
                    return Expr::num(v, span);
                }
            }
            Node::Call(*f, args)
        }
        Node::Vector(f, args) => Node::Vector(*f, args.iter().map(fold).collect()),
        Node::Cond(c, a, b) => {
            let c = fold(c);
            if let Some(Ok(t)) = c.as_num().map(sem::branch) {
                return fold(if t { a } else { b });
            }
            Node::Cond(Box::new(c), Box::new(fold(a)), Box::new(fold(b)))
        }
    };
    Expr::new(node, span)
}

fn ok(v: f64) -> bool {
    v.is_finite() && !missing(v)
}

impl Program {
    /// Evaluate with `vars` and `params` bound in the order of the
    /// [`Scope`]. Panics if either slice is shorter than its scope.
    #[inline]
    pub fn eval(&self, vars: &[f64], params: &[f64]) -> f64 {
        assert!(
            vars.len() >= self.n_vars && params.len() >= self.n_params,
            "Program::eval needs {} variables and {} parameters, got {} and {}",
            self.n_vars,
            self.n_params,
            vars.len(),
            params.len()
        );
        self.run(&Slices { vars, params })
    }

    pub(crate) fn n_vars(&self) -> usize {
        self.n_vars
    }

    /// Runs one argument program of a vector call.
    pub(crate) fn run_ops<I: Inputs>(ops: &[Op], stack: usize, inp: &I) -> f64 {
        let mut s = vec![0.0; stack.max(1)];
        exec(ops, &mut s, inp)
    }

    #[inline]
    pub(crate) fn run<I: Inputs>(&self, inp: &I) -> f64 {
        if self.stack <= INLINE_STACK {
            let mut s = [0.0; INLINE_STACK];
            exec(&self.ops, &mut s, inp)
        } else {
            let mut s = vec![0.0; self.stack];
            exec(&self.ops, &mut s, inp)
        }
    }

    /// Number of instructions.
    pub fn len(&self) -> usize {
        self.ops.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ops.is_empty()
    }
}

#[inline(always)]
fn arith(a: f64, b: f64, f: impl Fn(f64, f64) -> f64) -> f64 {
    if missing(a) | missing(b) {
        MISSING
    } else {
        f(a, b)
    }
}

#[inline(always)]
fn exec<I: Inputs>(ops: &[Op], s: &mut [f64], inp: &I) -> f64 {
    let mut sp = 0usize;
    let mut pc = 0usize;
    while pc < ops.len() {
        match ops[pc] {
            Op::Const(v) => {
                s[sp] = v;
                sp += 1;
            }
            Op::Var(i) => {
                s[sp] = inp.var(i as usize);
                sp += 1;
            }
            Op::Param(i) => {
                s[sp] = inp.param(i as usize);
                sp += 1;
            }
            Op::Col(k) => {
                s[sp] = inp.col(k as usize);
                sp += 1;
            }
            Op::ColAt(k) => {
                let r = s[sp - 1];
                s[sp - 1] = if missing(r) {
                    MISSING
                } else {
                    inp.col_at(k as usize, r)
                };
            }
            Op::Vector(k) => {
                s[sp] = match inp.vector(k as usize) {
                    Some((Ready::Scalar(v), _)) => *v,
                    Some((Ready::Rows(v), row)) => v.get(row).copied().unwrap_or(MISSING),
                    _ => f64::NAN,
                };
                sp += 1;
            }
            Op::Interp(k) => {
                s[sp - 1] = match inp.vector(k as usize) {
                    Some((Ready::Table(t), _)) => interpolate(t, s[sp - 1]),
                    _ => f64::NAN,
                };
            }
            Op::Neg => s[sp - 1] = sem::unary(UnOp::Neg, s[sp - 1]),
            Op::Not => s[sp - 1] = sem::unary(UnOp::Not, s[sp - 1]),
            Op::Add => {
                sp -= 1;
                s[sp - 1] = arith(s[sp - 1], s[sp], |a, b| a + b);
            }
            Op::Sub => {
                sp -= 1;
                s[sp - 1] = arith(s[sp - 1], s[sp], |a, b| a - b);
            }
            Op::Mul => {
                sp -= 1;
                s[sp - 1] = arith(s[sp - 1], s[sp], |a, b| a * b);
            }
            Op::Div => {
                sp -= 1;
                s[sp - 1] = arith(s[sp - 1], s[sp], |a, b| a / b);
            }
            Op::Square => {
                let a = s[sp - 1];
                s[sp - 1] = if missing(a) { MISSING } else { a * a };
            }
            Op::PowI(n) => {
                let a = s[sp - 1];
                s[sp - 1] = if missing(a) { MISSING } else { a.powi(n) };
            }
            Op::Bin(op) => {
                sp -= 1;
                s[sp - 1] = sem::binary(op, s[sp - 1], s[sp]);
            }
            Op::F1(f) => s[sp - 1] = sem::call1(f, s[sp - 1]),
            Op::F2(f) => {
                sp -= 1;
                s[sp - 1] = sem::call2(f, s[sp - 1], s[sp]);
            }
            Op::Branch { els, end } => {
                sp -= 1;
                match sem::branch(s[sp]) {
                    Ok(true) => {}
                    Ok(false) => {
                        pc = els as usize;
                        continue;
                    }
                    Err(v) => {
                        s[sp] = v;
                        sp += 1;
                        pc = end as usize;
                        continue;
                    }
                }
            }
            Op::Jump(to) => {
                pc = to as usize;
                continue;
            }
        }
        pc += 1;
    }
    s[0]
}
