//! Lexer and recursive-descent parser.

use crate::ast::{BinOp, ColumnRef, Expr, Node, Span, UnOp};
use crate::error::{Error, closest};
use crate::func::{ALL, Func};
use crate::vector::{self, VecFn};

/// Longest accepted source, in bytes.
pub const MAX_LEN: usize = 65_536;
/// Deepest accepted nesting (parentheses, calls, unary chains, operator chains).
pub const MAX_DEPTH: usize = 128;

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Str(String),
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    Lt,
    Le,
    Gt,
    Ge,
    EqEq,
    Ne,
    AndAnd,
    OrOr,
    Bang,
    Question,
    Colon,
    Assign,
    End,
}

fn describe(t: &Tok) -> String {
    match t {
        Tok::Num(v) => format!("number {v:?}"),
        Tok::Ident(n) => format!("name {n}"),
        Tok::Str(s) => format!("text \"{s}\""),
        Tok::End => "end of input".into(),
        Tok::LParen => "'('".into(),
        Tok::RParen => "')'".into(),
        Tok::LBracket => "'['".into(),
        Tok::RBracket => "']'".into(),
        Tok::Comma => "','".into(),
        Tok::Plus => "'+'".into(),
        Tok::Minus => "'-'".into(),
        Tok::Star => "'*'".into(),
        Tok::Slash => "'/'".into(),
        Tok::Caret => "'^'".into(),
        Tok::Lt => "'<'".into(),
        Tok::Le => "'<='".into(),
        Tok::Gt => "'>'".into(),
        Tok::Ge => "'>='".into(),
        Tok::EqEq => "'=='".into(),
        Tok::Ne => "'!='".into(),
        Tok::AndAnd => "'&&'".into(),
        Tok::OrOr => "'||'".into(),
        Tok::Bang => "'!'".into(),
        Tok::Question => "'?'".into(),
        Tok::Colon => "':'".into(),
        Tok::Assign => "'='".into(),
    }
}

struct Token {
    tok: Tok,
    span: Span,
}

fn lex(src: &str) -> Result<Vec<Token>, Error> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if matches!(c, b' ' | b'\t' | b'\n' | b'\r') {
            i += 1;
            continue;
        }
        let start = i;
        let two = |n: u8| b.get(i + 1) == Some(&n);
        let (tok, len) = match c {
            b'0'..=b'9' => {
                let (v, len) = number(src, i)?;
                (Tok::Num(v), len)
            }
            b'.' if b.get(i + 1).is_some_and(u8::is_ascii_digit) => {
                let (v, len) = number(src, i)?;
                (Tok::Num(v), len)
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                let mut j = i + 1;
                while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
                    j += 1;
                }
                (Tok::Ident(src[i..j].to_string()), j - i)
            }
            b'"' => {
                let Some(end) = src[i + 1..].find('"') else {
                    return Err(Error::new(Span::new(i, b.len()), "unterminated text"));
                };
                (Tok::Str(src[i + 1..i + 1 + end].to_string()), end + 2)
            }
            b'(' => (Tok::LParen, 1),
            b')' => (Tok::RParen, 1),
            b'[' => (Tok::LBracket, 1),
            b']' => (Tok::RBracket, 1),
            b',' => (Tok::Comma, 1),
            b'+' => (Tok::Plus, 1),
            b'-' => (Tok::Minus, 1),
            b'*' => (Tok::Star, 1),
            b'/' => (Tok::Slash, 1),
            b'^' => (Tok::Caret, 1),
            b'?' => (Tok::Question, 1),
            b':' => (Tok::Colon, 1),
            b'<' if two(b'=') => (Tok::Le, 2),
            b'<' => (Tok::Lt, 1),
            b'>' if two(b'=') => (Tok::Ge, 2),
            b'>' => (Tok::Gt, 1),
            b'=' if two(b'=') => (Tok::EqEq, 2),
            b'=' => (Tok::Assign, 1),
            b'!' if two(b'=') => (Tok::Ne, 2),
            b'!' => (Tok::Bang, 1),
            b'&' if two(b'&') => (Tok::AndAnd, 2),
            b'|' if two(b'|') => (Tok::OrOr, 2),
            b'&' => {
                return Err(Error::new(Span::new(i, i + 1), "unexpected '&'")
                    .hint("use && for logical and"));
            }
            b'|' => {
                return Err(
                    Error::new(Span::new(i, i + 1), "unexpected '|'").hint("use || for logical or")
                );
            }
            _ => {
                let ch = src[i..].chars().next().unwrap_or('?');
                let mut e = Error::new(
                    Span::new(i, i + ch.len_utf8()),
                    format!("unexpected character {ch:?}"),
                );
                if ch == '\u{2212}' {
                    e = e.hint("the minus sign is '-'");
                }
                return Err(e);
            }
        };
        out.push(Token {
            tok,
            span: Span::new(start, start + len),
        });
        i += len;
    }
    out.push(Token {
        tok: Tok::End,
        span: Span::new(b.len(), b.len()),
    });
    Ok(out)
}

/// `digits ['.' digits] [('e'|'E') ['+'|'-'] digits]` or `'.' digits ...`.
/// Parsed by `str::parse`, which is locale-free and correctly rounded.
fn number(src: &str, start: usize) -> Result<(f64, usize), Error> {
    let b = src.as_bytes();
    let mut j = start;
    let digits = |j: &mut usize| {
        let s = *j;
        while *j < b.len() && b[*j].is_ascii_digit() {
            *j += 1;
        }
        *j > s
    };
    digits(&mut j);
    if j < b.len() && b[j] == b'.' {
        j += 1;
        digits(&mut j);
    }
    let mantissa_end = j;
    if j < b.len() && (b[j] == b'e' || b[j] == b'E') {
        let e = j;
        j += 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        if !digits(&mut j) {
            return Err(Error::new(
                Span::new(start, e + 1),
                "exponent has no digits",
            ));
        }
    }
    if j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_' || b[j] == b'.') {
        let ch = char::from(b[j]);
        return Err(Error::new(
            Span::new(start, j + 1),
            format!("unexpected {ch:?} after number"),
        )
        .hint("write the operator, e.g. 2*x"));
    }
    let text = &src[start..j];
    let span = Span::new(start, j);
    let v: f64 = text
        .parse()
        .map_err(|_| Error::new(span, format!("bad number {text}")))?;
    if v.is_infinite() {
        return Err(Error::new(span, format!("number {text} is too large")));
    }
    if v == 0.0
        && src[start..mantissa_end]
            .bytes()
            .any(|c| (b'1'..=b'9').contains(&c))
    {
        return Err(Error::new(
            span,
            format!("number {text} is too small, it rounds to 0"),
        ));
    }
    Ok((v, j - start))
}

/// A parsed formula with an optional left-hand side: `y = a*x + b`.
#[derive(Clone, Debug, PartialEq)]
pub struct Formula {
    /// The assigned name and its span, if the source starts with `name =`.
    pub lhs: Option<(String, Span)>,
    pub expr: Expr,
}

/// Parse an expression.
pub fn parse(src: &str) -> Result<Expr, Error> {
    let mut p = Parser::new(src)?;
    let e = p.ternary()?;
    p.finish()?;
    Ok(e)
}

/// Parse an expression that may start with `name =`, as an Origin fitting
/// function body does (`y = y0 + A*exp(-x/t)`).
pub fn parse_formula(src: &str) -> Result<Formula, Error> {
    let mut p = Parser::new(src)?;
    let mut lhs = None;
    if p.toks.len() > 2
        && let (Tok::Ident(n), Tok::Assign) = (&p.toks[0].tok, &p.toks[1].tok)
    {
        lhs = Some((n.clone(), p.toks[0].span));
        p.pos = 2;
    }
    let expr = p.ternary()?;
    p.finish()?;
    Ok(Formula { lhs, expr })
}

struct Parser {
    toks: Vec<Token>,
    pos: usize,
    depth: usize,
}

impl Parser {
    fn new(src: &str) -> Result<Parser, Error> {
        if src.len() > MAX_LEN {
            return Err(Error::new(
                Span::new(MAX_LEN, src.len()),
                format!(
                    "expression is {} bytes long, the limit is {MAX_LEN}",
                    src.len()
                ),
            ));
        }
        Ok(Parser {
            toks: lex(src)?,
            pos: 0,
            depth: 0,
        })
    }

    fn peek(&self) -> &Tok {
        &self.toks[self.pos].tok
    }

    fn span(&self) -> Span {
        self.toks[self.pos].span
    }

    fn bump(&mut self) -> Span {
        let s = self.span();
        if self.pos + 1 < self.toks.len() {
            self.pos += 1;
        }
        s
    }

    fn unexpected(&self, wanted: &str) -> Error {
        let t = &self.toks[self.pos];
        let mut e = Error::new(
            t.span,
            format!("expected {wanted}, found {}", describe(&t.tok)),
        );
        if t.tok == Tok::Assign {
            e = e.hint("use == to compare");
        } else if t.tok == Tok::Comma {
            e = e.hint("',' separates arguments, the decimal point is '.'");
        }
        e
    }

    fn expect(&mut self, tok: Tok, wanted: &str) -> Result<Span, Error> {
        if *self.peek() == tok {
            Ok(self.bump())
        } else {
            Err(self.unexpected(wanted))
        }
    }

    fn finish(&self) -> Result<(), Error> {
        if *self.peek() == Tok::End {
            Ok(())
        } else {
            Err(self.unexpected("an operator or the end"))
        }
    }

    fn enter(&mut self, n: usize) -> Result<(), Error> {
        self.depth += n;
        if self.depth > MAX_DEPTH {
            return Err(Error::new(
                self.span(),
                format!("expression nests deeper than {MAX_DEPTH} levels"),
            ));
        }
        Ok(())
    }

    /// `or ('?' ternary ':' ternary)?`
    fn ternary(&mut self) -> Result<Expr, Error> {
        self.enter(1)?;
        let c = self.binary(2)?;
        let e = if *self.peek() == Tok::Question {
            self.bump();
            let a = self.ternary()?;
            self.expect(Tok::Colon, "':' of the conditional")?;
            let b = self.ternary()?;
            let span = c.span.to(b.span);
            Expr::new(Node::Cond(Box::new(c), Box::new(a), Box::new(b)), span)
        } else {
            c
        };
        self.depth -= 1;
        Ok(e)
    }

    fn binop(&self) -> Option<BinOp> {
        Some(match self.peek() {
            Tok::AndAnd => BinOp::And,
            Tok::OrOr => BinOp::Or,
            Tok::EqEq => BinOp::Eq,
            Tok::Ne => BinOp::Ne,
            Tok::Lt => BinOp::Lt,
            Tok::Le => BinOp::Le,
            Tok::Gt => BinOp::Gt,
            Tok::Ge => BinOp::Ge,
            Tok::Plus => BinOp::Add,
            Tok::Minus => BinOp::Sub,
            Tok::Star => BinOp::Mul,
            Tok::Slash => BinOp::Div,
            _ => return None,
        })
    }

    /// The left-associative binary levels 2 (`&&`) through 7 (`*` `/`), by
    /// precedence climbing: one stack frame per rise in precedence, so deep
    /// input cannot exhaust the stack before the depth limit stops it.
    fn binary(&mut self, min: u8) -> Result<Expr, Error> {
        let mut lhs = self.unary()?;
        let mut chain = 0;
        while let Some(op) = self.binop().filter(|op| op.prec() >= min) {
            self.bump();
            chain += 1;
            self.enter(1)?;
            let rhs = self.binary(op.prec() + 1)?;
            lhs = Expr::binary(op, lhs, rhs);
        }
        self.depth -= chain;
        Ok(lhs)
    }

    /// `('-' | '+' | '!') unary | power`. Unary minus binds looser than `^`
    /// (`-x^2` is `-(x^2)`) and tighter than `*`.
    fn unary(&mut self) -> Result<Expr, Error> {
        let op = match self.peek() {
            Tok::Minus => Some(UnOp::Neg),
            Tok::Bang => Some(UnOp::Not),
            Tok::Plus => None,
            _ => return self.power(),
        };
        let start = self.bump();
        self.enter(1)?;
        let a = self.unary()?;
        self.depth -= 1;
        let span = start.to(a.span);
        Ok(match op {
            Some(op) => Expr::unary(op, a, span),
            None => a,
        })
    }

    /// `primary ('^' unary)?`: right-associative, and the exponent may carry
    /// a sign (`2^-x`).
    fn power(&mut self) -> Result<Expr, Error> {
        let base = self.primary()?;
        if *self.peek() == Tok::Caret {
            self.bump();
            self.enter(1)?;
            let exp = self.unary()?;
            self.depth -= 1;
            return Ok(Expr::binary(BinOp::Pow, base, exp));
        }
        Ok(base)
    }

    fn primary(&mut self) -> Result<Expr, Error> {
        let span = self.span();
        match self.peek().clone() {
            Tok::Num(v) => {
                self.bump();
                Ok(Expr::num(v, span))
            }
            Tok::LParen => {
                self.bump();
                let mut e = self.ternary()?;
                let end = self.expect(Tok::RParen, "')'")?;
                e.span = span.to(end);
                Ok(e)
            }
            Tok::Ident(name) => {
                self.bump();
                let call = *self.peek() == Tok::LParen;
                if call && name.eq_ignore_ascii_case("col") {
                    return self.column(span);
                }
                if call && name.eq_ignore_ascii_case("wcol") {
                    return self.column_at_position(span);
                }
                if call && name.eq_ignore_ascii_case("cell") {
                    return self.cell(span);
                }
                if call {
                    return self.call(&name, span);
                }
                if name.eq_ignore_ascii_case("pi") {
                    return Ok(Expr::num(std::f64::consts::PI, span));
                }
                Ok(Expr::new(Node::Var(name), span))
            }
            _ => Err(self.unexpected("a number, name or '('")),
        }
    }

    fn call(&mut self, name: &str, name_span: Span) -> Result<Expr, Error> {
        let f = Func::by_name(name);
        if f.is_none() && VecFn::by_name(name, 1).is_none() {
            let mut e = Error::new(name_span, format!("unknown function {name}"));
            let names = ALL.iter().map(|f| f.name());
            if let Some(c) = closest(name, names.chain(vector::ALL.iter().map(|f| f.name()))) {
                e = e.hint(format!("did you mean {c}?"));
            }
            return Err(e);
        }
        self.bump();
        let mut args = Vec::new();
        if *self.peek() != Tok::RParen {
            loop {
                args.push(self.ternary()?);
                if *self.peek() == Tok::Comma {
                    self.bump();
                } else {
                    break;
                }
            }
        }
        let end = self.expect(Tok::RParen, "',' or ')'")?;
        let span = name_span.to(end);
        let n = args.len();
        if let Some(v) = VecFn::by_name(name, n) {
            if let Some(why) = v.arity_refusal(n) {
                return Err(Error::new(span, format!("{}: {why}", v.name())));
            }
            return Ok(Expr::new(Node::Vector(v, args), span));
        }
        let Some(f) = f else {
            return Err(Error::new(span, format!("{name} takes one column")));
        };
        let fname = f.name();
        let wrong = |want: &str| {
            Error::new(
                span,
                format!(
                    "{fname} takes {want}, got {n} argument{}",
                    if n == 1 { "" } else { "s" }
                ),
            )
        };
        match f {
            Func::Min | Func::Max => {
                if n < 2 {
                    return Err(wrong("2 or more arguments"));
                }
                let mut it = args.into_iter();
                let mut acc = it.next().unwrap_or_else(|| Expr::num(f64::NAN, span));
                for a in it {
                    let s = acc.span.to(a.span);
                    acc = Expr::call(f, vec![acc, a], s);
                }
                acc.span = span;
                Ok(acc)
            }
            Func::Round => {
                if n == 1 {
                    args.push(Expr::num(0.0, span));
                } else if n != 2 {
                    return Err(wrong("1 or 2 arguments"));
                }
                Ok(Expr::call(f, args, span))
            }
            Func::Pow if n == 2 => {
                let mut it = args.into_iter();
                match (it.next(), it.next()) {
                    (Some(a), Some(b)) => {
                        let mut e = Expr::binary(BinOp::Pow, a, b);
                        e.span = span;
                        Ok(e)
                    }
                    _ => Err(wrong("2 arguments")),
                }
            }
            _ => {
                let a = f.arity();
                if n != a {
                    return Err(wrong(if a == 1 { "1 argument" } else { "2 arguments" }));
                }
                Ok(Expr::call(f, args, span))
            }
        }
    }

    /// `wcol(2)`: Origin's column by position.
    fn column_at_position(&mut self, start: Span) -> Result<Expr, Error> {
        self.bump();
        let col = self.position()?;
        let end = self.expect(Tok::RParen, "')' after the position")?;
        Ok(Expr::new(Node::Col(col), start.to(end)))
    }

    /// `cell(row, column)`: Origin's cell by position.
    fn cell(&mut self, start: Span) -> Result<Expr, Error> {
        self.bump();
        let row = self.ternary()?;
        self.expect(Tok::Comma, "',' and the column's position")?;
        let col = self.position()?;
        let end = self.expect(Tok::RParen, "')'")?;
        Ok(Expr::new(Node::ColAt(col, Box::new(row)), start.to(end)))
    }

    /// A column position: a whole number from 1.
    fn position(&mut self) -> Result<ColumnRef, Error> {
        let span = self.span();
        match *self.peek() {
            Tok::Num(v) if v >= 1.0 && v == v.trunc() && v <= 1e9 => {
                self.bump();
                Ok(ColumnRef::Index(v as usize))
            }
            _ => Err(Error::new(
                span,
                "a column position is a whole number from 1",
            )),
        }
    }

    /// `col(A)`, `col("Long Name")`, `col(2)`, each optionally `[row]`.
    fn column(&mut self, start: Span) -> Result<Expr, Error> {
        self.bump();
        let arg_span = self.span();
        let col = match self.peek().clone() {
            Tok::Ident(n) => ColumnRef::Name(n),
            Tok::Str(s) if !s.is_empty() => ColumnRef::Name(s),
            Tok::Num(v) if v >= 1.0 && v == v.trunc() && v <= 1e9 => ColumnRef::Index(v as usize),
            _ => {
                return Err(
                    Error::new(arg_span, "col needs a column name or a position from 1")
                        .hint("e.g. col(A), col(\"Long Name\") or col(2)"),
                );
            }
        };
        self.bump();
        let mut end = self.expect(Tok::RParen, "')' after the column")?;
        if *self.peek() == Tok::LBracket {
            self.bump();
            let row = self.ternary()?;
            end = self.expect(Tok::RBracket, "']'")?;
            return Ok(Expr::new(Node::ColAt(col, Box::new(row)), start.to(end)));
        }
        Ok(Expr::new(Node::Col(col), start.to(end)))
    }
}
