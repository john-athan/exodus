//! The parsed expression tree and its printer.

use crate::func::Func;
use crate::vector::VecFn;
use std::fmt;

/// Byte range `start..end` in the source text. Derived nodes (derivatives,
/// simplification) carry the span of the source node they came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Span {
        Span { start, end }
    }

    pub(crate) fn to(self, other: Span) -> Span {
        Span::new(self.start.min(other.start), self.end.max(other.end))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Pow,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    And,
    Or,
}

impl BinOp {
    pub fn symbol(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Pow => "^",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::And => "&&",
            BinOp::Or => "||",
        }
    }

    /// Binding strength, higher binds tighter (see the table in the crate docs).
    pub(crate) fn prec(self) -> u8 {
        match self {
            BinOp::And => 2,
            BinOp::Or => 3,
            BinOp::Eq | BinOp::Ne => 4,
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => 5,
            BinOp::Add | BinOp::Sub => 6,
            BinOp::Mul | BinOp::Div => 7,
            BinOp::Pow => 9,
        }
    }

    /// True for the operators whose result is 0 or 1.
    pub fn is_comparison(self) -> bool {
        matches!(
            self,
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne
        )
    }
}

const PREC_TERNARY: u8 = 1;
const PREC_UNARY: u8 = 8;
const PREC_ATOM: u8 = 10;

/// A worksheet column as written in `col(...)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColumnRef {
    /// `col(A)` (short name) or `col("Long Name")`.
    Name(String),
    /// `col(2)`: 1-based position in the sheet.
    Index(usize),
    /// `This`: the column the formula fills.
    This,
}

impl fmt::Display for ColumnRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ColumnRef::Index(i) => write!(f, "{i}"),
            ColumnRef::This => f.write_str("This"),
            ColumnRef::Name(n) if is_identifier(n) => f.write_str(n),
            ColumnRef::Name(n) => write!(f, "\"{n}\""),
        }
    }
}

pub(crate) fn is_identifier(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Num(f64),
    /// A variable or parameter, resolved by name at compile time.
    Var(String),
    /// The value of a column in the current row.
    Col(ColumnRef),
    /// `col(A)[k]`: the value of a column in row `k` (1-based).
    ColAt(ColumnRef, Box<Expr>),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Call(Func, Vec<Expr>),
    /// A function of whole columns: `mean(col(A))`, `sum(A)`.
    Vector(VecFn, Vec<Expr>),
    /// `cond ? then : else`.
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
}

/// An expression: a node and the source bytes it was parsed from.
///
/// `Display` prints source text that parses back to the same tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Expr {
    pub node: Node,
    pub span: Span,
}

impl Expr {
    pub fn new(node: Node, span: Span) -> Expr {
        Expr { node, span }
    }

    pub(crate) fn num(v: f64, span: Span) -> Expr {
        Expr::new(Node::Num(v), span)
    }

    pub(crate) fn binary(op: BinOp, a: Expr, b: Expr) -> Expr {
        let span = a.span.to(b.span);
        Expr::new(Node::Binary(op, Box::new(a), Box::new(b)), span)
    }

    pub(crate) fn unary(op: UnOp, a: Expr, span: Span) -> Expr {
        Expr::new(Node::Unary(op, Box::new(a)), span)
    }

    pub(crate) fn call(f: Func, args: Vec<Expr>, span: Span) -> Expr {
        Expr::new(Node::Call(f, args), span)
    }

    /// Every variable or parameter name the expression reads, sorted, once each.
    pub fn variables(&self) -> Vec<String> {
        let mut out = Vec::new();
        self.walk(&mut |e| {
            if let Node::Var(n) = &e.node {
                out.push(n.clone());
            }
        });
        out.sort();
        out.dedup();
        out
    }

    /// Every column the expression reads, in order of first appearance.
    pub fn columns(&self) -> Vec<ColumnRef> {
        let mut out: Vec<ColumnRef> = Vec::new();
        self.walk(&mut |e| {
            if let Node::Col(c) | Node::ColAt(c, _) = &e.node
                && !out.contains(c)
            {
                out.push(c.clone());
            }
        });
        out
    }

    /// True if the expression reads `name`.
    pub fn depends_on(&self, name: &str) -> bool {
        let mut found = false;
        self.walk(&mut |e| {
            if let Node::Var(n) = &e.node {
                found |= n == name;
            }
        });
        found
    }

    /// Number of nodes.
    pub fn size(&self) -> usize {
        let mut n = 0;
        self.walk(&mut |_| n += 1);
        n
    }

    pub(crate) fn walk(&self, f: &mut dyn FnMut(&Expr)) {
        f(self);
        match &self.node {
            Node::Num(_) | Node::Var(_) | Node::Col(_) => {}
            Node::ColAt(_, a) | Node::Unary(_, a) => a.walk(f),
            Node::Binary(_, a, b) => {
                a.walk(f);
                b.walk(f);
            }
            Node::Call(_, args) | Node::Vector(_, args) => args.iter().for_each(|a| a.walk(f)),
            Node::Cond(c, a, b) => {
                c.walk(f);
                a.walk(f);
                b.walk(f);
            }
        }
    }

    pub(crate) fn as_num(&self) -> Option<f64> {
        match self.node {
            Node::Num(v) => Some(v),
            _ => None,
        }
    }

    fn prec(&self) -> u8 {
        match &self.node {
            Node::Num(v) if v.is_sign_negative() => PREC_UNARY,
            Node::Num(_)
            | Node::Var(_)
            | Node::Col(_)
            | Node::ColAt(..)
            | Node::Call(..)
            | Node::Vector(..) => PREC_ATOM,
            Node::Unary(..) => PREC_UNARY,
            Node::Binary(op, ..) => op.prec(),
            Node::Cond(..) => PREC_TERNARY,
        }
    }

    fn write(&self, f: &mut fmt::Formatter<'_>, min: u8) -> fmt::Result {
        let paren = self.prec() < min;
        if paren {
            f.write_str("(")?;
        }
        match &self.node {
            Node::Num(v) => write!(f, "{v:?}")?,
            Node::Var(n) => f.write_str(n)?,
            Node::Col(ColumnRef::This) => f.write_str("This")?,
            Node::Col(c) => write!(f, "col({c})")?,
            Node::ColAt(c, k) => {
                write!(f, "col({c})[")?;
                k.write(f, 0)?;
                f.write_str("]")?;
            }
            Node::Unary(op, a) => {
                f.write_str(match op {
                    UnOp::Neg => "-",
                    UnOp::Not => "!",
                })?;
                a.write(f, PREC_UNARY)?;
            }
            Node::Binary(BinOp::Pow, a, b) => {
                a.write(f, PREC_ATOM)?;
                f.write_str("^")?;
                b.write(f, PREC_UNARY)?;
            }
            Node::Binary(op, a, b) => {
                let p = op.prec();
                a.write(f, p)?;
                write!(f, " {} ", op.symbol())?;
                b.write(f, p + 1)?;
            }
            Node::Call(func, args) => {
                write!(f, "{}(", func.name())?;
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    a.write(f, 0)?;
                }
                f.write_str(")")?;
            }
            Node::Vector(func, args) => {
                write!(f, "{}(", func.name())?;
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    a.write(f, 0)?;
                }
                f.write_str(")")?;
            }
            Node::Cond(c, a, b) => {
                c.write(f, PREC_TERNARY + 1)?;
                f.write_str(" ? ")?;
                a.write(f, PREC_TERNARY)?;
                f.write_str(" : ")?;
                b.write(f, PREC_TERNARY)?;
            }
        }
        if paren {
            f.write_str(")")?;
        }
        Ok(())
    }
}

impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write(f, 0)
    }
}
