//! Worksheet cells whose text Origin computes when the project opens: cell formulas
//! (`=2*B1/(0.005*0.0088)`) and cell links (`cell://"Performance Values, 1.0 V"!H[7]`). The
//! file stores the formula only (`docs/format/opju.md`, "Cell formulas"), so a reader that
//! keeps the text shows a column of formulas where Origin shows numbers, and a plot of it
//! has no values.
//!
//! What is evaluated is the grammar the public corpus uses, and nothing else:
//!
//! * numbers, `+ - * / ^`, unary minus, parentheses;
//! * a reference to a cell of the same sheet, `B1` or `$B$1` (column short name, row from 1);
//! * `mean(B2:F2)` and `stddev(B2:F2)` (the sample standard deviation, as Origin's LabTalk
//!   documents it) over a block of the same sheet, and `sum`;
//! * a string `="1.5"`, which gives that text, and `=`, which gives an empty cell;
//! * a link `cell://"Sheet"!Col[row]` or `cell://Sheet!Col[row]` to a cell of another sheet of
//!   the same book.
//!
//! A link into an analysis report (`cell://Parameters.xc.Value`) keeps its text too, since
//! the file is saved with it; where the file's report tree holds its value ([`crate::report`])
//! the app shows that, a formula may read it, and it is not counted as left.
//!
//! A missing operand or a division by zero gives the missing value, as in Origin. Anything
//! else (an unknown function, a text operand, an empty cell inside a statistics block, a link
//! whose value is not found) leaves the cell's text as stored, and one warning per book and
//! reason says how many cells were left. A link to a sheet the project does not hold is the
//! file's own state: a note.

use crate::decode::Warning;
use crate::report::{Lazy, Resolved, parse_link};
use exodus_model::Severity;
use exodus_model::{
    Categories, Cell, ColumnData, ColumnRef, Folder, Graph, MISSING, PlotKind, Project, Window,
    WindowId, Workbook,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

/// A formula longer than this is left as text; it bounds the parser's work and depth.
const MAX_FORMULA: usize = 1024;
/// Parentheses and unary signs nest at most this deep.
const MAX_DEPTH: usize = 64;
/// Formulas that refer to other formulas are evaluated in passes; a chain longer than this
/// (or a cycle) is left as text.
const MAX_PASSES: usize = 64;
/// A row index computed by a formula (`B[D2]`) may be at most this.
const MAX_ROW: f64 = 1e9;
/// A statistics block may span at most this many cells.
const MAX_BLOCK: usize = 1 << 20;

/// How Origin shows the missing value, and what a cell typed that way holds.
const MISSING_TEXT: &str = "--";

/// A cell position: sheet, column, row (all from 0).
type At = (usize, usize, usize);

#[derive(Clone, Debug, PartialEq)]
enum Val {
    Num(f64),
    Text(String),
    Empty,
}

/// Why a formula has no value yet or will have none.
#[derive(Debug, PartialEq)]
enum Stop {
    /// It refers to a cell that is not evaluated yet.
    Wait,
    /// It cannot be evaluated; the text stays.
    Never(String),
    /// A report link whose value the app shows: the text stays, and formulas read this.
    Shown(Val),
    /// A link to a sheet the project does not hold.
    Absent,
}

fn never<T>(why: impl Into<String>) -> Result<T, Stop> {
    Err(Stop::Never(why.into()))
}

fn is_computed(s: &str) -> bool {
    // A run of `=` is a divider somebody typed (`===` under the columns of
    // `18861732__EIS on Ni felt.opj`), not a formula.
    let divider = s.len() > 1 && s.bytes().all(|b| b == b'=');
    (s.starts_with('=') && !divider) || s.starts_with("cell://")
}

fn cell_text(d: &ColumnData, row: usize) -> Option<&str> {
    match d {
        ColumnData::Text(v) => v.get(row).map(String::as_str),
        ColumnData::Mixed(v) => match v.get(row) {
            Some(Cell::Text(s)) => Some(s),
            _ => None,
        },
        ColumnData::Numeric(_) => None,
    }
}

fn stored(d: &ColumnData, row: usize) -> Val {
    match d {
        ColumnData::Numeric(v) => v.get(row).map_or(Val::Empty, |&x| Val::Num(x)),
        ColumnData::Text(v) => match v.get(row) {
            Some(s) if !s.is_empty() => Val::Text(s.clone()),
            _ => Val::Empty,
        },
        ColumnData::Mixed(v) => match v.get(row) {
            Some(Cell::Number(x)) => Val::Num(*x),
            Some(Cell::Text(s)) if !s.is_empty() => Val::Text(s.clone()),
            _ => Val::Empty,
        },
    }
}

/// The user parameter rows (`D1`, `D2`, ...) of the columns that have them, by book (its
/// window id: two books may share a name), sheet and column name.
pub(crate) type Params = HashMap<(WindowId, String, String), Vec<String>>;

/// Book names (lower case: Origin's names ignore case) that several books of the project
/// share, and how many share each. A link that names its book by such a name does not say
/// which one it means.
type Shared = HashMap<String, usize>;

/// The sheets a cell formula or link reads by name (`Sheet!B3`, `cell://[Book]Sheet!B[3]`):
/// by book id and the sheet's name in lower case. Such a reference names a row, so a writer
/// that inserted or deleted rows there would change what the formula reads (see
/// `docs/saving.md`).
pub(crate) type Referenced = HashSet<(WindowId, String)>;

struct Book<'a> {
    wb: &'a Workbook,
    params: Option<&'a Params>,
    shared: &'a Shared,
    done: HashMap<At, Val>,
    /// The values of the report links, whose cells keep their text.
    shown: HashMap<At, Val>,
    /// The file's report trees; none when formulas are computed again in the app.
    reports: Option<&'a Lazy<'a>>,
    sheets: &'a Sheets,
    /// Sheets read by name, collected while evaluating.
    read: RefCell<Referenced>,
}

impl Book<'_> {
    /// A cell's value: evaluated, stored, or [`Stop::Wait`] for a formula not yet evaluated.
    fn get(&self, at: At) -> Result<Val, Stop> {
        if let Some(v) = self.done.get(&at).or_else(|| self.shown.get(&at)) {
            return Ok(v.clone());
        }
        let d = &self.wb.sheets[at.0].columns[at.1].data;
        if cell_text(d, at.2).is_some_and(is_computed) {
            return Err(Stop::Wait);
        }
        Ok(stored(d, at.2))
    }

    /// Notes that a formula reads sheet `si` by name.
    fn reads(&self, si: usize) {
        self.read
            .borrow_mut()
            .insert((self.wb.id, self.wb.sheets[si].name.to_lowercase()));
    }

    fn column(&self, sheet: usize, name: &str) -> Result<usize, Stop> {
        let cols = &self.wb.sheets[sheet].columns;
        match cols.iter().position(|c| c.name.eq_ignore_ascii_case(name)) {
            Some(i) => Ok(i),
            None => never(format!("no column {name}")),
        }
    }

    fn number(&self, at: At) -> Result<f64, Stop> {
        match self.get(at)? {
            Val::Num(x) => Ok(x),
            Val::Empty => Ok(MISSING),
            Val::Text(t) if t == MISSING_TEXT => Ok(MISSING),
            Val::Text(_) => never("a text operand"),
        }
    }

    fn eval(&self, sheet: usize, src: &str) -> Result<Val, Stop> {
        self.eval_at(sheet, src, 0)
    }

    /// [`Book::eval`] from parser depth `depth`: a parameter row's formula is read inside the
    /// formula that names it, and the nesting limit holds across both.
    fn eval_at(&self, sheet: usize, src: &str, depth: usize) -> Result<Val, Stop> {
        if src.len() > MAX_FORMULA {
            return never("formula too long");
        }
        if let Some(link) = src.strip_prefix("cell://") {
            return self.link(sheet, link);
        }
        let body = src.strip_prefix('=').unwrap_or(src).trim();
        if body.is_empty() {
            return Ok(Val::Empty);
        }
        if let Some(s) = body
            .strip_prefix('"')
            .and_then(|b| b.strip_suffix('"'))
            .filter(|s| !s.contains('"'))
        {
            return Ok(Val::Text(s.to_string()));
        }
        let mut p = Parser {
            s: body.as_bytes(),
            i: 0,
            depth,
            book: self,
            sheet,
        };
        let v = p.expr()?;
        p.ws();
        if p.i != p.s.len() {
            return never(format!("cannot read {body:?}"));
        }
        Ok(Val::Num(v))
    }

    /// What a link into the report sheet `book`, `sheet` (lower case) that has no value
    /// comes to.
    fn missing(&self, book: &str, sheet: &str) -> Result<Val, Stop> {
        if self.reports.is_some() && !holds(self.sheets, book, sheet) {
            return Err(Stop::Absent);
        }
        never("link to a report value that is not read")
    }

    /// `"Sheet"!Col[row]` or `Sheet!Col[row]`, in the same book, or a link into a report
    /// from sheet `own`.
    fn link(&self, own: usize, link: &str) -> Result<Val, Stop> {
        if let Some(reports) = self.reports
            && let Some(l) = parse_link(
                &format!("cell://{link}"),
                &self.wb.name,
                &self.wb.sheets[own].name,
            )
        {
            return match reports.get().resolve(&l) {
                Some(r) => Err(Stop::Shown(match r {
                    Resolved::Number(x) => Val::Num(x),
                    Resolved::Text(t) if t.is_empty() => Val::Empty,
                    Resolved::Text(t) => Val::Text(t),
                    Resolved::Pair(v, e) => Val::Text(format!("{v} \u{b1} {e}")),
                })),
                None => self.missing(&l.book, &l.sheet),
            };
        }
        let (sheet, rest) = if let Some(q) = link.strip_prefix('"') {
            match q.split_once("\"!") {
                Some(x) => x,
                None => return never("link not read"),
            }
        } else {
            match link.split_once('!') {
                Some((s, r)) if !s.starts_with('[') => (s, r),
                _ => {
                    if let Some((book, ..)) = other_book(link)
                        && let Some(n) = self.shared.get(&book.to_lowercase())
                    {
                        return never(format!(
                            "link to book {book:?}, a name {n} books share; the file does not say which"
                        ));
                    }
                    if let Some((book, sheet, ..)) = other_book(link) {
                        return self.missing(&book.to_lowercase(), &sheet.to_lowercase());
                    }
                    return never("link outside the book or to a report");
                }
            }
        };
        let Some((col, row)) = rest.strip_suffix(']').and_then(|r| r.split_once('[')) else {
            return never("link not to a cell");
        };
        let Some(si) = self.wb.sheets.iter().position(|s| s.name == sheet) else {
            return never(format!("no sheet {sheet:?}"));
        };
        self.reads(si);
        let ci = self.column(si, col)?;
        let row: usize = match row.parse() {
            Ok(r) if r >= 1 => r,
            _ => return never("link row not a number"),
        };
        self.get((si, ci, row - 1))
    }
}

/// A name as read, and its column and row when it is a cell reference.
type Ref = (String, Option<(usize, usize)>);

struct Parser<'a, 'b> {
    s: &'a [u8],
    i: usize,
    depth: usize,
    book: &'b Book<'b>,
    sheet: usize,
}

fn arith(a: f64, b: f64, f: impl Fn(f64, f64) -> f64) -> f64 {
    if a == MISSING || b == MISSING {
        return MISSING;
    }
    let v = f(a, b);
    if v.is_finite() { v } else { MISSING }
}

impl Parser<'_, '_> {
    fn ws(&mut self) {
        while self.s.get(self.i).is_some_and(u8::is_ascii_whitespace) {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.s.get(self.i) == Some(&c) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn deeper(&mut self) -> Result<(), Stop> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return never("formula nests too deep");
        }
        Ok(())
    }

    fn expr(&mut self) -> Result<f64, Stop> {
        let mut v = self.term()?;
        loop {
            if self.eat(b'+') {
                let r = self.term()?;
                v = arith(v, r, |a, b| a + b);
            } else if self.eat(b'-') {
                let r = self.term()?;
                v = arith(v, r, |a, b| a - b);
            } else {
                return Ok(v);
            }
        }
    }

    fn term(&mut self) -> Result<f64, Stop> {
        let mut v = self.unary()?;
        loop {
            if self.eat(b'*') {
                let r = self.unary()?;
                v = arith(v, r, |a, b| a * b);
            } else if self.eat(b'/') {
                let r = self.unary()?;
                v = arith(v, r, |a, b| a / b);
            } else {
                return Ok(v);
            }
        }
    }

    /// A sign binds looser than `^`: `-2^2` is -4.
    fn unary(&mut self) -> Result<f64, Stop> {
        self.deeper()?;
        let v = if self.eat(b'-') {
            let v = self.unary()?;
            if v == MISSING { v } else { -v }
        } else if self.eat(b'+') {
            self.unary()?
        } else {
            let base = self.atom()?;
            if self.eat(b'^') {
                let e = self.unary()?;
                arith(base, e, f64::powf)
            } else {
                base
            }
        };
        self.depth -= 1;
        Ok(v)
    }

    fn atom(&mut self) -> Result<f64, Stop> {
        self.ws();
        let start = self.i;
        if self.eat(b'(') {
            let v = self.expr()?;
            if !self.eat(b')') {
                return never("unclosed parenthesis");
            }
            return Ok(v);
        }
        let c = *self
            .s
            .get(self.i)
            .ok_or(Stop::Never("formula ends early".into()))?;
        if c.is_ascii_digit() || c == b'.' {
            return self.number(start);
        }
        if c == b'"' || c.is_ascii_alphabetic() {
            if let Some(sheet) = self.sheet_prefix() {
                return self.qualified(&sheet);
            }
            if c == b'"' {
                return never("unexpected '\"'");
            }
        }
        if c.is_ascii_alphabetic() || c == b'$' {
            let (word, at) = self.reference()?;
            if let Some(at) = at {
                return self.book.number((self.sheet, at.0, at.1));
            }
            if self.eat(b'[') {
                // `D[list(max(B300:B1400),B)]`: a cell of this sheet by a computed row.
                let ci = self.book.column(self.sheet, &word)?;
                return self.indexed(self.sheet, ci);
            }
            if word.eq_ignore_ascii_case("list") && self.eat(b'(') {
                // `list(v, B)`: the first row of column B (from 1) that holds v.
                let v = self.expr()?;
                if !self.eat(b',') {
                    return never("function arguments not read");
                }
                let (col, at) = self.reference()?;
                if at.is_some() || !self.eat(b')') {
                    return never("function arguments not read");
                }
                let ci = self.book.column(self.sheet, &col)?;
                return self.find_row(ci, v);
            }
            if word.eq_ignore_ascii_case("sqrt") && self.eat(b'(') {
                let v = self.expr()?;
                if !self.eat(b')') {
                    return never("function arguments not read");
                }
                // no root of a negative number: missing, like a division by zero
                return Ok(arith(v, 0.0, |a, _| a.sqrt()));
            }
            if word.eq_ignore_ascii_case("numbervalue") && self.eat(b'(') {
                // Origin's text-to-number: a cell read as text (`B[D2]$`) gives its number.
                let v = self.expr()?;
                if !self.eat(b')') {
                    return never("function arguments not read");
                }
                return Ok(v);
            }
            if self.eat(b'(') {
                let a = self.reference()?;
                let b = if self.eat(b':') {
                    Some(self.reference()?)
                } else {
                    None
                };
                if !self.eat(b')') {
                    return never("function arguments not read");
                }
                return self.function(&word, a, b);
            }
            return never(format!("unknown name {word:?}"));
        }
        never(format!("unexpected {:?}", char::from(c)))
    }

    /// A sheet name before `!` (`Output!E2`, `"Calibration"!col(B)[D2]`): the name, with the
    /// parser after the `!`; `None` with the parser where it was otherwise.
    fn sheet_prefix(&mut self) -> Option<String> {
        let start = self.i;
        let name = if self.s.get(self.i) == Some(&b'"') {
            let rest = &self.s[self.i + 1..];
            let end = rest.iter().position(|&b| b == b'"')?;
            self.i += end + 2;
            String::from_utf8_lossy(&rest[..end]).into_owned()
        } else {
            while self
                .s
                .get(self.i)
                .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
            {
                self.i += 1;
            }
            String::from_utf8_lossy(&self.s[start..self.i]).into_owned()
        };
        if self.s.get(self.i) == Some(&b'!') && !name.is_empty() {
            self.i += 1;
            Some(name)
        } else {
            self.i = start;
            None
        }
    }

    /// A cell of another sheet of the book: `Col<row>`, `Col[<expr>]` (the row an expression
    /// of this sheet gives, from 1) or `col(Col)[<expr>]`, a trailing `$` (the cell as text)
    /// allowed. Proof: `22828403__Solubility Data.opju`, 55 books whose `Calibration` sheet
    /// reads `=numberValue(Spectra!B[D2]$)` and `="Calibration"!col(B)[D2]`, and whose
    /// `Solubility_Output` reads `=Output!E2`.
    fn qualified(&mut self, sheet: &str) -> Result<f64, Stop> {
        let Some(si) = self.book.wb.sheets.iter().position(|s| s.name == sheet) else {
            return never(format!("no sheet {sheet:?}"));
        };
        self.book.reads(si);
        let word_end = |p: &Self| {
            let mut j = p.i;
            while p.s.get(j).is_some_and(u8::is_ascii_alphabetic) {
                j += 1;
            }
            j
        };
        let mut j = word_end(self);
        let col_name =
            if self.s[self.i..j].eq_ignore_ascii_case(b"col") && self.s.get(j) == Some(&b'(') {
                let rest = &self.s[j + 1..];
                let Some(end) = rest.iter().position(|&b| b == b')') else {
                    return never("column name not closed");
                };
                let n = String::from_utf8_lossy(&rest[..end]).trim().to_string();
                self.i = j + 1 + end + 1;
                n
            } else {
                while self.s.get(j).is_some_and(u8::is_ascii_digit) {
                    j += 1;
                }
                let w = &self.s[self.i..j];
                let letters = w.iter().take_while(|b| b.is_ascii_alphabetic()).count();
                let n = String::from_utf8_lossy(&w[..letters]).into_owned();
                let digits = String::from_utf8_lossy(&w[letters..]).into_owned();
                self.i = j;
                if !digits.is_empty() {
                    let ci = self.book.column(si, &n)?;
                    let row: usize = digits.parse().unwrap_or(0);
                    if row == 0 {
                        return never("row 0");
                    }
                    return self.lenient((si, ci, row - 1));
                }
                n
            };
        if col_name.is_empty() {
            return never("a column was expected");
        }
        let ci = self.book.column(si, &col_name)?;
        if !self.eat(b'[') {
            return never("a row was expected");
        }
        self.indexed(si, ci)
    }

    /// After `Col[`: `D<n>]`, a user parameter row, or `<expr>]`, a row from 1; a trailing `$`
    /// (the cell as text) is allowed.
    fn indexed(&mut self, si: usize, ci: usize) -> Result<f64, Stop> {
        self.ws();
        if let Some(k) = self.param_row() {
            self.eat(b'$');
            return self.param(si, ci, k);
        }
        let r = self.expr()?;
        if !self.eat(b']') {
            return never("row index not closed");
        }
        self.eat(b'$');
        if r == MISSING || !r.is_finite() || r < 1.0 || r > MAX_ROW {
            return never("row index out of range");
        }
        self.lenient((si, ci, r.round() as usize - 1))
    }

    /// `D<n>]`, a user parameter row: `n` (from 1), with the parser after the `]`.
    fn param_row(&mut self) -> Option<usize> {
        let rest = &self.s[self.i..];
        if !matches!(rest.first(), Some(b'D' | b'd')) {
            return None;
        }
        let digits = rest[1..].iter().take_while(|b| b.is_ascii_digit()).count();
        if digits == 0 || digits > 3 || rest.get(1 + digits) != Some(&b']') {
            return None;
        }
        let k: usize = std::str::from_utf8(&rest[1..=digits]).ok()?.parse().ok()?;
        self.i += digits + 2;
        (k >= 1).then_some(k)
    }

    /// User parameter row `k` of a column as a number: its text read as one, or its formula
    /// evaluated in the column's sheet. Without the parameter rows ([`recompute`]: the model
    /// does not hold them) the cell cannot be evaluated: missing would be a value the file does
    /// not give (`22828403__Solubility Data.opju`, Calibration C, 0.2885 shown as missing).
    fn param(&self, si: usize, ci: usize, k: usize) -> Result<f64, Stop> {
        let wb = self.book.wb;
        let key = (
            wb.id,
            wb.sheets[si].name.clone(),
            wb.sheets[si].columns[ci].name.clone(),
        );
        let Some(params) = self.book.params else {
            return never("parameter rows are not in the model");
        };
        let Some(text) = params.get(&key).and_then(|p| p.get(k - 1)) else {
            return Ok(MISSING);
        };
        if self.depth + 1 > MAX_DEPTH {
            return never("formula nests too deep");
        }
        let v = if is_computed(text) {
            self.book.eval_at(si, text, self.depth + 1)?
        } else {
            Val::Text(text.clone())
        };
        match v {
            Val::Num(x) => Ok(x),
            Val::Empty => Ok(MISSING),
            Val::Text(t) => t.trim().parse::<f64>().or_else(|_| never("a text operand")),
        }
    }

    /// The first row (from 1) of column `ci` of this sheet that holds `v`; missing if none.
    fn find_row(&self, ci: usize, v: f64) -> Result<f64, Stop> {
        if v == MISSING {
            return Ok(MISSING);
        }
        let n = match &self.book.wb.sheets[self.sheet].columns[ci].data {
            ColumnData::Numeric(x) => x.len(),
            ColumnData::Text(x) => x.len(),
            ColumnData::Mixed(x) => x.len(),
        };
        for r in 0..n.min(MAX_BLOCK) {
            match self.book.number((self.sheet, ci, r)) {
                Ok(x) if x == v => return Ok((r + 1) as f64),
                Err(Stop::Wait) => return Err(Stop::Wait),
                _ => {}
            }
        }
        Ok(MISSING)
    }

    /// A cell's number; a text that reads as a number gives that number.
    fn lenient(&self, at: At) -> Result<f64, Stop> {
        match self.book.get(at)? {
            Val::Num(x) => Ok(x),
            Val::Empty => Ok(MISSING),
            Val::Text(t) if t == MISSING_TEXT => Ok(MISSING),
            Val::Text(t) => t.trim().parse::<f64>().or_else(|_| never("a text operand")),
        }
    }

    fn number(&mut self, start: usize) -> Result<f64, Stop> {
        let digits = |p: &mut Self| {
            while p
                .s
                .get(p.i)
                .is_some_and(|b| b.is_ascii_digit() || *b == b'.')
            {
                p.i += 1;
            }
        };
        digits(self);
        if matches!(self.s.get(self.i), Some(b'e' | b'E')) {
            let mark = self.i;
            self.i += 1;
            if matches!(self.s.get(self.i), Some(b'+' | b'-')) {
                self.i += 1;
            }
            if self.s.get(self.i).is_some_and(u8::is_ascii_digit) {
                digits(self);
            } else {
                self.i = mark;
            }
        }
        let t = std::str::from_utf8(&self.s[start..self.i]).unwrap_or_default();
        t.parse::<f64>()
            .or_else(|_| never(format!("not a number {t:?}")))
    }

    /// A name, and when it is a cell reference (`$B$12`), its column and row.
    fn reference(&mut self) -> Result<Ref, Stop> {
        self.ws();
        let mut letters = String::new();
        let mut digits = String::new();
        let mut dollar = false;
        while let Some(&b) = self.s.get(self.i) {
            if b == b'$' {
                dollar = true;
            } else if b.is_ascii_alphabetic() && digits.is_empty() {
                letters.push(char::from(b));
            } else if b.is_ascii_digit() && !letters.is_empty() {
                digits.push(char::from(b));
            } else {
                break;
            }
            self.i += 1;
        }
        if letters.is_empty() {
            return never("a name was expected");
        }
        if digits.is_empty() {
            if dollar {
                return never("a reference without a row");
            }
            return Ok((letters, None));
        }
        let row: usize = digits.parse().unwrap_or(0);
        if row == 0 {
            return never("row 0");
        }
        let col = self.book.column(self.sheet, &letters)?;
        Ok((letters, Some((col, row - 1))))
    }

    fn function(&self, name: &str, a: Ref, b: Option<Ref>) -> Result<f64, Stop> {
        let (Some(a), Some(b)) = (a.1, b.and_then(|b| b.1)) else {
            return never("a function of something other than a block");
        };
        let (c0, c1) = (a.0.min(b.0), a.0.max(b.0));
        let (r0, r1) = (a.1.min(b.1), a.1.max(b.1));
        if (c1 - c0 + 1).saturating_mul(r1 - r0 + 1) > MAX_BLOCK {
            return never("block too large");
        }
        // missing cells are left out of the statistics, as Origin does
        let mut xs = Vec::new();
        for c in c0..=c1 {
            for r in r0..=r1 {
                let x = self.book.number((self.sheet, c, r))?;
                if x != MISSING {
                    xs.push(x);
                }
            }
        }
        if xs.is_empty() {
            return Ok(MISSING);
        }
        let n = xs.len() as f64;
        let mean = xs.iter().sum::<f64>() / n;
        match name.to_ascii_lowercase().as_str() {
            "sum" => Ok(xs.iter().sum()),
            "max" => Ok(xs.iter().copied().fold(f64::MIN, f64::max)),
            "min" => Ok(xs.iter().copied().fold(f64::MAX, f64::min)),
            "mean" => Ok(mean),
            "stddev" if xs.len() >= 2 => {
                Ok((xs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt())
            }
            "stddev" => Ok(MISSING),
            other => never(format!("function {other} is not evaluated")),
        }
    }
}

/// Per column: the evaluated cells (row, value), how many cells were left as text, the
/// first reason, and how many cells link to a sheet that is not there.
type ColumnResult = (Vec<(usize, Val)>, usize, Option<String>, usize);

/// The sheet names of every book, both in lower case.
type Sheets = HashMap<String, Vec<String>>;

fn sheets(project: &Project) -> Sheets {
    let mut all = Vec::new();
    workbooks(&project.root, &mut all);
    let mut out = Sheets::new();
    for b in all {
        out.entry(b.name.to_lowercase())
            .or_default()
            .extend(b.sheets.iter().map(|s| s.name.to_lowercase()));
    }
    out
}

/// Whether the project has the sheet, in a book of that name or of the name with the letter
/// Origin adds when projects are appended (as [`crate::report::Reports`] takes it).
fn holds(sheets: &Sheets, book: &str, sheet: &str) -> bool {
    sheets.iter().any(|(b, s)| {
        let appended = b
            .strip_prefix(book)
            .is_some_and(|x| x.len() == 1 && x.as_bytes()[0].is_ascii_lowercase());
        (b == book || appended) && s.iter().any(|n| n == sheet)
    })
}

/// What reading a book needs from the rest of the project and the file.
struct Around<'a> {
    params: Option<&'a Params>,
    shared: &'a Shared,
    reports: Option<&'a Lazy<'a>>,
    sheets: &'a Sheets,
}

/// Evaluates the formulas and links of one book; returns per column the new cells and the
/// first reason a cell was left.
fn book(
    wb: &Workbook,
    around: &Around,
    read: &mut Referenced,
) -> HashMap<(usize, usize), ColumnResult> {
    let mut b = Book {
        wb,
        params: around.params,
        shared: around.shared,
        done: HashMap::new(),
        shown: HashMap::new(),
        reports: around.reports,
        sheets: around.sheets,
        read: RefCell::new(Referenced::new()),
    };
    let mut pending: Vec<(At, &str)> = Vec::new();
    for (si, s) in wb.sheets.iter().enumerate() {
        for (ci, c) in s.columns.iter().enumerate() {
            let n = match &c.data {
                ColumnData::Text(v) => v.len(),
                ColumnData::Mixed(v) => v.len(),
                ColumnData::Numeric(_) => 0,
            };
            for r in 0..n {
                if let Some(t) = cell_text(&c.data, r).filter(|t| is_computed(t)) {
                    pending.push(((si, ci, r), t));
                }
            }
        }
    }
    let mut out: HashMap<(usize, usize), ColumnResult> = HashMap::new();
    for _ in 0..MAX_PASSES {
        let before = pending.len();
        let mut left = Vec::new();
        for (at, src) in pending {
            match b.eval(at.0, src) {
                Ok(v) => {
                    b.done.insert(at, v);
                }
                Err(Stop::Wait) => left.push((at, src)),
                Err(Stop::Never(why)) => {
                    let e = out.entry((at.0, at.1)).or_default();
                    e.1 += 1;
                    e.2.get_or_insert(why);
                }
                Err(Stop::Shown(v)) => {
                    b.shown.insert(at, v);
                }
                Err(Stop::Absent) => out.entry((at.0, at.1)).or_default().3 += 1,
            }
        }
        pending = left;
        if pending.is_empty() || pending.len() == before {
            break;
        }
    }
    for (at, _) in pending {
        let e = out.entry((at.0, at.1)).or_default();
        e.1 += 1;
        e.2.get_or_insert_with(|| "refers to itself or to a chain too long".into());
    }
    read.extend(b.read.take());
    for ((s, c, r), v) in b.done {
        out.entry((s, c)).or_default().0.push((r, v));
    }
    out
}

/// The column with its evaluated cells in place, as the narrowest kind that holds them.
fn rebuild(d: &ColumnData, vals: &[(usize, Val)]) -> ColumnData {
    let n = match d {
        ColumnData::Text(v) => v.len(),
        ColumnData::Mixed(v) => v.len(),
        ColumnData::Numeric(v) => v.len(),
    };
    // a formula left as text keeps its text
    let mut cells: Vec<Val> = (0..n).map(|r| stored(d, r)).collect();
    for (r, v) in vals {
        cells[*r] = v.clone();
    }
    let any_num = cells.iter().any(|c| matches!(c, Val::Num(_)));
    let any_text = cells.iter().any(|c| matches!(c, Val::Text(_)));
    match (any_num, any_text) {
        (_, false) => ColumnData::Numeric(
            cells
                .into_iter()
                .map(|c| if let Val::Num(x) = c { x } else { MISSING })
                .collect(),
        ),
        (false, true) => ColumnData::Text(
            cells
                .into_iter()
                .map(|c| {
                    if let Val::Text(s) = c {
                        s
                    } else {
                        String::new()
                    }
                })
                .collect(),
        ),
        (true, true) => ColumnData::Mixed(
            cells
                .into_iter()
                .map(|c| match c {
                    Val::Num(x) => Cell::Number(x),
                    Val::Text(s) => Cell::Text(s),
                    Val::Empty => Cell::Empty,
                })
                .collect(),
        ),
    }
}

/// One warning per book and reason: how many cells in how many columns were left as text,
/// and the first column.
fn books(f: &mut Folder, around: &Around, read: &mut Referenced, warnings: &mut Vec<Warning>) {
    for w in &mut f.windows {
        let Window::Workbook(wb) = w else { continue };
        let results = book(wb, around, read);
        let mut keys: Vec<_> = results.keys().copied().collect();
        keys.sort_unstable();
        // reason -> (cells, columns, first column)
        let mut left_by: Vec<(String, usize, usize, String)> = Vec::new();
        let (mut gone, mut gone_cols, mut gone_first) = (0, 0, String::new());
        for (s, c) in keys {
            let (vals, left, why, absent) = &results[&(s, c)];
            let sheet = &mut wb.sheets[s];
            let col = &mut sheet.columns[c];
            if !vals.is_empty() {
                col.data = rebuild(&col.data, vals);
            }
            if *absent > 0 {
                if gone == 0 {
                    gone_first = format!("{}!{}", sheet.name, col.name);
                }
                gone += absent;
                gone_cols += 1;
            }
            if *left > 0 {
                let why = why.clone().unwrap_or_default();
                match left_by.iter_mut().find(|e| e.0 == why) {
                    Some(e) => {
                        e.1 += left;
                        e.2 += 1;
                    }
                    None => left_by.push((why, *left, 1, format!("{}!{}", sheet.name, col.name))),
                }
            }
        }
        for (why, cells, cols, first) in left_by {
            warnings.push(Warning {
                severity: Severity::Gap,
                offset: 0,
                subject: wb.name.clone(),
                message: format!(
                    "{cells} cell formula(s) or link(s) in {cols} column(s) not evaluated ({why}; first in {first}); their text is kept"
                ),
            });
        }
        if gone > 0 {
            warnings.push(Warning {
                severity: Severity::Note,
                offset: 0,
                subject: wb.name.clone(),
                message: format!(
                    "{gone} cell link(s) in {gone_cols} column(s) point at a sheet the project does not hold (first in {gone_first}); their text is kept"
                ),
            });
        }
    }
    for sub in &mut f.folders {
        books(sub, around, read, warnings);
    }
}

/// Every book of the project, in file order (folders after their windows).
fn workbooks<'a>(f: &'a Folder, out: &mut Vec<&'a Workbook>) {
    for w in &f.windows {
        if let Window::Workbook(b) = w {
            out.push(b);
        }
    }
    for sub in &f.folders {
        workbooks(sub, out);
    }
}

/// The names several books share (see [`Shared`]).
fn shared_names(project: &Project) -> Shared {
    let mut all = Vec::new();
    workbooks(&project.root, &mut all);
    let mut n: HashMap<String, usize> = HashMap::new();
    for b in all {
        *n.entry(b.name.to_lowercase()).or_default() += 1;
    }
    n.retain(|_, k| *k > 1);
    n
}

/// `[Book]Sheet!Col[row]` (the sheet may be quoted): book, sheet, column, row from 1.
fn other_book(link: &str) -> Option<(&str, &str, &str, usize)> {
    let (book, rest) = link.strip_prefix('[')?.split_once(']')?;
    let (sheet, cell) = match rest.strip_prefix('"') {
        Some(q) => q.split_once("\"!")?,
        None => rest.split_once('!')?,
    };
    let (col, row) = cell.strip_suffix(']')?.split_once('[')?;
    let row: usize = row.parse().ok().filter(|r| *r >= 1)?;
    Some((book, sheet, col, row))
}

/// The values found for links to other books: by the linking book's place in
/// [`workbooks`]' order, sheet and column index, the rows and their values.
type Found = HashMap<(usize, usize, usize), Vec<(usize, Val)>>;

/// Links to a cell of another book (`cell://[v5Disp7BEnv1]Sheet1!Y[4]`) take that cell's
/// stored value; a link to a formula or to a book, sheet or column that is not there stays for
/// [`books`] to report. A link names its book by name only, so a name several books share
/// (`10715905__Fig2b.opju` has two `Book1`) is not resolved: [`books`] reports it, nothing is
/// guessed. Proof: `20426478__Fig12-16.opju` `ErrorsFIGURE`, whose columns B to D link 30
/// cells of three other books and are the bars of Fig16.
fn other_book_links(project: &mut Project, read: &mut Referenced) {
    let mut found: Found = HashMap::new();
    {
        let mut all = Vec::new();
        workbooks(&project.root, &mut all);
        let mut by_name: HashMap<String, Vec<&Workbook>> = HashMap::new();
        for b in &all {
            by_name.entry(b.name.to_lowercase()).or_default().push(b);
        }
        for (bi, wb) in all.iter().enumerate() {
            for (si, s) in wb.sheets.iter().enumerate() {
                for (ci, c) in s.columns.iter().enumerate() {
                    let n = match &c.data {
                        ColumnData::Text(v) => v.len(),
                        ColumnData::Mixed(v) => v.len(),
                        ColumnData::Numeric(_) => 0,
                    };
                    for r in 0..n {
                        let Some(link) =
                            cell_text(&c.data, r).and_then(|t| t.strip_prefix("cell://"))
                        else {
                            continue;
                        };
                        let Some((book, sheet, col, row)) = other_book(link) else {
                            continue;
                        };
                        let targets = by_name
                            .get(&book.to_lowercase())
                            .map_or(&[][..], Vec::as_slice);
                        // every book of the name: the link reads one of them
                        for t in targets {
                            read.insert((t.id, sheet.to_lowercase()));
                        }
                        let [target] = targets else {
                            continue;
                        };
                        let Some(ts) = target.sheets.iter().find(|t| t.name == sheet) else {
                            continue;
                        };
                        let Some(tc) = ts.columns.iter().find(|t| t.name.eq_ignore_ascii_case(col))
                        else {
                            continue;
                        };
                        if cell_text(&tc.data, row - 1).is_some_and(is_computed) {
                            continue;
                        }
                        found
                            .entry((bi, si, ci))
                            .or_default()
                            .push((r, stored(&tc.data, row - 1)));
                    }
                }
            }
        }
    }
    if found.is_empty() {
        return;
    }
    fn apply(f: &mut Folder, found: &Found, bi: &mut usize) {
        for w in &mut f.windows {
            let Window::Workbook(wb) = w else { continue };
            for (si, s) in wb.sheets.iter_mut().enumerate() {
                for (ci, c) in s.columns.iter_mut().enumerate() {
                    if let Some(vals) = found.get(&(*bi, si, ci)) {
                        c.data = rebuild(&c.data, vals);
                    }
                }
            }
            *bi += 1;
        }
        for sub in &mut f.folders {
            apply(sub, found, bi);
        }
    }
    apply(&mut project.root, &found, &mut 0);
}

/// Evaluates every cell formula and cell link of the project in place, then lets plots of a
/// text column read it the way Origin does ([`text_columns_in_plots`]). Returns the sheets
/// formulas read by name ([`Referenced`]).
#[cfg(test)]
pub(crate) fn evaluate(project: &mut Project, warnings: &mut Vec<Warning>) -> Referenced {
    evaluate_with(project, &HashMap::new(), None, warnings)
}

/// [`evaluate`] with the user parameter rows of the columns (`B[D2]`), as `.opju` stores them.
pub(crate) fn evaluate_with(
    project: &mut Project,
    params: &Params,
    reports: Option<&Lazy>,
    warnings: &mut Vec<Warning>,
) -> Referenced {
    let sheets = sheets(project);
    let shared = shared_names(project);
    let mut read = Referenced::new();
    other_book_links(project, &mut read);
    let around = Around {
        params: Some(params),
        shared: &shared,
        reports,
        sheets: &sheets,
    };
    books(&mut project.root, &around, &mut read, warnings);
    text_columns_in_plots(project, warnings);
    read
}

fn text_refs(f: &Folder, out: &mut HashSet<ColumnRef>) {
    for w in &f.windows {
        let Window::Workbook(b) = w else { continue };
        for s in &b.sheets {
            for c in &s.columns {
                if matches!(c.data, ColumnData::Text(_)) {
                    out.insert(ColumnRef {
                        book: b.name.clone(),
                        book_id: b.id,
                        sheet: s.name.clone(),
                        column: c.name.clone(),
                    });
                }
            }
        }
    }
    for sub in &f.folders {
        text_refs(sub, out);
    }
}

fn graphs<'a>(f: &'a mut Folder, out: &mut Vec<&'a mut Graph>) {
    for w in &mut f.windows {
        if let Window::Graph(g) = w {
            out.push(g);
        }
    }
    for sub in &mut f.folders {
        graphs(sub, out);
    }
}

/// A text column as a plot's x is a categorical axis in Origin: the plot runs over the row
/// numbers 1, 2, 3 and the texts label the ticks. The plot gets the row numbers (`x` none) and
/// the axis the plot's x runs along (the layer's y axis for horizontal bars) gets the column as
/// its categories, from the first such plot of the layer. Texts that read as numbers stay
/// names: the five bars of `19818494__Hydrogenolysis-PG_Data.opju` BET_DeltaS over the texts
/// `1.5 3 5 7 10` stand evenly spaced in Origin's thumbnail. A text column as an error column
/// has no error values: the error bars are left out with a warning.
fn text_columns_in_plots(project: &mut Project, warnings: &mut Vec<Warning>) {
    let mut text = HashSet::new();
    text_refs(&project.root, &mut text);
    if text.is_empty() {
        return;
    }
    let mut gs = Vec::new();
    graphs(&mut project.root, &mut gs);
    for g in gs {
        for (li, l) in g.layers.iter_mut().enumerate() {
            let (x_axis, y_axis) = (&mut l.x, &mut l.y);
            for (pi, p) in l.plots.iter_mut().enumerate() {
                let mut say = |what: String| {
                    warnings.push(Warning {
                        severity: Severity::Gap,
                        offset: 0,
                        subject: g.name.clone(),
                        message: format!("layer {li} plot {pi}: {what}"),
                    });
                };
                if let Some(x) = p.x.take_if(|x| text.contains(x)) {
                    let axis = if p.kind == PlotKind::Bar {
                        &mut *y_axis
                    } else {
                        &mut *x_axis
                    };
                    match &axis.categories {
                        None => axis.categories = Some(Categories::Column(x)),
                        Some(Categories::Column(c) | Categories::Table { outer: c, .. })
                            if *c == x => {}
                        Some(_) => say(format!(
                            "x column [{}]{}!{} holds text: plotted against row numbers; the axis is labelled by another plot's names",
                            x.book, x.sheet, x.column
                        )),
                    }
                }
                for e in [&mut p.x_error, &mut p.y_error] {
                    if let Some(x) = e.take_if(|x| text.contains(x)) {
                        say(format!(
                            "error column [{}]{}!{} holds text: its error bars are left out",
                            x.book, x.sheet, x.column
                        ));
                    }
                }
            }
        }
    }
}

/// A cell Origin computes when it opens the project, as the file stores it: a cell formula
/// (`=2*B1`) or a cell link (`cell://[Book1]Sheet1!Y[4]`). [`formula_cells`] finds them in a
/// project read with its cells as stored ([`crate::read_project_stored`]); [`recompute`] gives
/// their values again after an edit of the cells they read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormulaCell {
    /// The workbook, by window id.
    pub book: WindowId,
    /// The sheet's place in the book, from 0.
    pub sheet: usize,
    /// The column's short name.
    pub column: String,
    /// The row, from 0.
    pub row: usize,
    /// The formula or link as stored.
    pub text: String,
}

fn rows_of(d: &ColumnData) -> usize {
    match d {
        ColumnData::Text(v) => v.len(),
        ColumnData::Mixed(v) => v.len(),
        ColumnData::Numeric(v) => v.len(),
    }
}

/// Every cell formula and link of `stored`, a project read with its cells as stored, in file
/// order.
pub fn formula_cells(stored: &Project) -> Vec<FormulaCell> {
    let mut all = Vec::new();
    workbooks(&stored.root, &mut all);
    let mut out = Vec::new();
    for wb in all {
        for (si, s) in wb.sheets.iter().enumerate() {
            for c in &s.columns {
                for r in 0..rows_of(&c.data) {
                    if let Some(t) = cell_text(&c.data, r).filter(|t| is_computed(t)) {
                        out.push(FormulaCell {
                            book: wb.id,
                            sheet: si,
                            column: c.name.clone(),
                            row: r,
                            text: t.to_string(),
                        });
                    }
                }
            }
        }
    }
    out
}

/// `d` with `text` in row `row` (grown with empty cells to reach it), as a text cell.
fn put_text(d: &mut ColumnData, row: usize, text: &str) {
    if let ColumnData::Text(v) = d {
        if v.len() <= row {
            v.resize(row + 1, String::new());
        }
        v[row] = text.to_string();
        return;
    }
    let mut cells: Vec<Cell> = match std::mem::replace(d, ColumnData::Mixed(Vec::new())) {
        ColumnData::Numeric(v) => v.into_iter().map(Cell::Number).collect(),
        ColumnData::Mixed(v) => v,
        ColumnData::Text(_) => unreachable!("handled above"),
    };
    if cells.len() <= row {
        cells.resize(row + 1, Cell::Empty);
    }
    cells[row] = Cell::Text(text.to_string());
    *d = ColumnData::Mixed(cells);
}

/// The values of `cells` (from [`formula_cells`]) computed from the cells `project` holds now,
/// as the reader computes them when it opens a file: in the same order, `None` for a cell that
/// cannot be evaluated (the reader keeps its text then) or whose book, sheet or column is gone.
/// The user parameter rows of `.opju` columns (`B[D2]`) are not in the model, so a formula that
/// reads one gives `None` here.
pub fn recompute(project: &Project, cells: &[FormulaCell]) -> Vec<Option<Cell>> {
    // Only the books that hold the cells, and those a link to another book names, take part.
    let ids: HashSet<WindowId> = cells.iter().map(|c| c.book).collect();
    let names: HashSet<String> = cells
        .iter()
        .filter_map(|c| other_book(c.text.strip_prefix("cell://")?))
        .map(|(book, ..)| book.to_lowercase())
        .collect();
    let mut all = Vec::new();
    workbooks(&project.root, &mut all);
    let mut scratch = Project::default();
    for wb in all {
        if ids.contains(&wb.id) || names.contains(&wb.name.to_lowercase()) {
            scratch.root.windows.push(Window::Workbook(wb.clone()));
        }
    }
    for c in cells {
        if let Some(col) = column_mut(&mut scratch, c) {
            put_text(col, c.row, &c.text);
        }
    }
    let shared = shared_names(&scratch);
    let mut read = Referenced::new();
    other_book_links(&mut scratch, &mut read);
    let around = Around {
        params: None,
        shared: &shared,
        reports: None,
        sheets: &Sheets::new(),
    };
    books(&mut scratch.root, &around, &mut read, &mut Vec::new());
    cells
        .iter()
        .map(|c| {
            let d = &column_ref(&scratch, c)?.data;
            if cell_text(d, c.row) == Some(c.text.as_str()) {
                return None;
            }
            Some(match stored(d, c.row) {
                Val::Num(x) => Cell::Number(x),
                Val::Text(t) => Cell::Text(t),
                Val::Empty => Cell::Empty,
            })
        })
        .collect()
}

fn column_ref<'a>(p: &'a Project, c: &FormulaCell) -> Option<&'a exodus_model::Column> {
    let Some(Window::Workbook(wb)) = p.root.window(c.book) else {
        return None;
    };
    wb.sheets
        .get(c.sheet)?
        .columns
        .iter()
        .find(|x| x.name == c.column)
}

fn column_mut<'a>(p: &'a mut Project, c: &FormulaCell) -> Option<&'a mut ColumnData> {
    let Some(Window::Workbook(wb)) = p.root.window_mut(c.book) else {
        return None;
    };
    let col = wb
        .sheets
        .get_mut(c.sheet)?
        .columns
        .iter_mut()
        .find(|x| x.name == c.column)?;
    Some(&mut col.data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_model::{Column, Worksheet};

    fn col(name: &str, data: ColumnData) -> Column {
        Column {
            name: name.into(),
            data,
            ..Column::default()
        }
    }

    fn text(v: &[&str]) -> ColumnData {
        ColumnData::Text(v.iter().map(|s| s.to_string()).collect())
    }

    fn run(sheets: Vec<Worksheet>) -> (Workbook, Vec<Warning>) {
        let mut p = Project::default();
        p.root.windows.push(Window::Workbook(Workbook {
            name: "Book1".into(),
            sheets,
            ..Workbook::default()
        }));
        let mut w = Vec::new();
        evaluate(&mut p, &mut w);
        let Window::Workbook(b) = p.root.windows.remove(0) else {
            unreachable!()
        };
        (b, w)
    }

    #[test]
    fn arithmetic_references_and_chains() {
        let (b, w) = run(vec![Worksheet {
            name: "Sheet1".into(),
            columns: vec![
                col("B", ColumnData::Numeric(vec![2.0, 4.0, MISSING])),
                col(
                    "C",
                    text(&["=2*B1/(0.5*2)", "=(B2)^(-1/2)+C1", "=B3*2", "=-2^2", "=1/0"]),
                ),
                col("D", text(&["=C2*10", "=$B$1-1e1"])),
            ],
        }]);
        assert!(w.is_empty(), "{w:?}");
        let c = &b.sheets[0].columns;
        assert_eq!(
            c[1].data,
            ColumnData::Numeric(vec![4.0, 4.5, MISSING, -4.0, MISSING])
        );
        assert_eq!(c[2].data, ColumnData::Numeric(vec![45.0, -8.0]));
    }

    #[test]
    fn statistics_strings_and_links() {
        let (b, w) = run(vec![
            Worksheet {
                name: "Performance Values, 1.0 V".into(),
                columns: vec![
                    col("A", ColumnData::Numeric(vec![1.0, 2.0])),
                    col("B", ColumnData::Numeric(vec![3.0, 6.0])),
                    col(
                        "C",
                        text(&["=mean(A1:B1)", "=stddev(A2:B2)", "=\"1.5\"", "="]),
                    ),
                ],
            },
            Worksheet {
                name: "Average".into(),
                columns: vec![col(
                    "A",
                    text(&[
                        "cell://\"Performance Values, 1.0 V\"!C[1]",
                        "cell://Parameters.xc.Value",
                    ]),
                )],
            },
        ]);
        let c = &b.sheets[0].columns[2].data;
        assert_eq!(
            *c,
            ColumnData::Mixed(vec![
                Cell::Number(2.0),
                Cell::Number(8f64.sqrt()),
                Cell::Text("1.5".into()),
                Cell::Empty
            ])
        );
        // the link resolves; the report link stays text with a warning
        assert_eq!(
            b.sheets[1].columns[0].data,
            ColumnData::Mixed(vec![
                Cell::Number(2.0),
                Cell::Text("cell://Parameters.xc.Value".into())
            ])
        );
        assert_eq!(w.len(), 1);
        assert!(w[0].message.contains("1 cell formula"), "{w:?}");
    }

    #[test]
    fn what_is_not_proven_stays_text() {
        let (b, w) = run(vec![Worksheet {
            name: "S".into(),
            columns: vec![
                col("A", text(&["x", ""])),
                col(
                    "B",
                    text(&[
                        "=A1*2",
                        "=mean(A1:A2)",
                        "=sin(1)",
                        "=B4",
                        "=B3",
                        "=1+",
                        "=Z1",
                    ]),
                ),
            ],
        }]);
        assert!(matches!(&b.sheets[0].columns[1].data, ColumnData::Text(v) if v[0] == "=A1*2"));
        assert_eq!(w.len(), 1);
        assert!(w[0].message.starts_with("7 cell formula"), "{w:?}");
    }

    /// The forms of `22828403__Solubility Data.opju`: a cell of another sheet by name or by a
    /// computed row, and a user parameter row (`B[D2]`, `col(B)[D1]`) whose text is a number or
    /// a formula of the column's sheet, read back as a number.
    #[test]
    fn other_sheets_and_parameter_rows() {
        let mut p = Project::default();
        let sheet = |name: &str, cols| Worksheet {
            name: name.into(),
            columns: cols,
        };
        p.root.windows.push(Window::Workbook(Workbook {
            id: WindowId(1),
            name: "Book1".into(),
            label: String::new(),
            sheets: vec![
                sheet(
                    "Spectra",
                    vec![
                        col("B", ColumnData::Numeric(vec![0.5, 0.25, 0.75, 0.125])),
                        col("A", ColumnData::Numeric(vec![10.0, 20.0, 30.0, 40.0])),
                    ],
                ),
                sheet(
                    "Calibration",
                    vec![
                        col("B", ColumnData::Numeric(vec![1.0])),
                        col(
                            "C",
                            text(&[
                                "=numberValue(Spectra!B[D2]$)",
                                "=numberValue(Spectra!B[D1]$)",
                                "=Spectra!A[D2]",
                            ]),
                        ),
                        col("D", ColumnData::Numeric(vec![3.0, 2.0])),
                    ],
                ),
                sheet(
                    "Output",
                    vec![col(
                        "E",
                        text(&[
                            "=Calibration!D1*2",
                            "=\"Calibration\"!col(B)[D1]",
                            "=Calibration!D[5]",
                            "=Calibration!D[D9]",
                            "=Calibration!C[1]+1",
                        ]),
                    )],
                ),
            ],
        }));
        let r = |sheet: &str, c: &str| (WindowId(1), sheet.to_string(), c.to_string());
        let mut params = Params::new();
        params.insert(
            r("Spectra", "B"),
            vec!["PBI-G M1".into(), "=max(B2:B4)".into()],
        );
        // `Book1BAAHN_D`: the row of the maximum of B, read in A
        params.insert(
            r("Spectra", "A"),
            vec![String::new(), "=A[list(max(B2:B4),B)]".into()],
        );
        params.insert(r("Calibration", "B"), vec!["506.43".into()]);
        let stored = p.clone();
        let mut w = Vec::new();
        evaluate_with(&mut p, &params, None, &mut w);
        // Computed again without the parameter rows (the window's recompute): a cell that reads
        // one cannot be, rather than turning missing; the others still are.
        let cells = formula_cells(&stored);
        let again = recompute(&p, &cells);
        for (c, v) in cells.iter().zip(&again) {
            // `Calibration!C[1]` is itself such a cell.
            let reads_one = c.text.contains("[D") || c.text.contains("C[1]");
            assert_eq!(v.is_none(), reads_one, "{} gave {v:?}", c.text);
        }
        assert_eq!(again[3], Some(Cell::Number(6.0)), "{:?}", cells[3]);
        let Window::Workbook(b) = &p.root.windows[0] else {
            unreachable!()
        };
        // D2 is the maximum of rows 2 to 4; D1 is a text that is not a number
        assert!(
            matches!(&b.sheets[1].columns[1].data, ColumnData::Mixed(v) if v[0] == Cell::Number(0.75) && v[2] == Cell::Number(30.0)),
            "{:?}",
            b.sheets[1].columns[1].data
        );
        // a row or a parameter past the data is the missing value
        assert_eq!(
            b.sheets[2].columns[0].data,
            ColumnData::Numeric(vec![6.0, 506.43, MISSING, MISSING, 1.75])
        );
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].message.contains("a text operand"), "{w:?}");
    }

    /// A parameter row that names itself ends at the nesting limit, not in a loop.
    #[test]
    fn parameter_rows_that_name_themselves_are_bounded() {
        let mut p = Project::default();
        p.root.windows.push(Window::Workbook(Workbook {
            id: WindowId(1),
            name: "B".into(),
            label: String::new(),
            sheets: vec![Worksheet {
                name: "S".into(),
                columns: vec![col("A", text(&["=S!A[D1]"]))],
            }],
        }));
        let mut params = Params::new();
        params.insert(
            (WindowId(1), "S".into(), "A".into()),
            vec!["=S!A[D1]+1".into()],
        );
        let mut w = Vec::new();
        evaluate_with(&mut p, &params, None, &mut w);
        assert!(w[0].message.contains("nests too deep"), "{w:?}");
    }

    #[test]
    fn computed_rows_are_bounded() {
        let (b, w) = run(vec![Worksheet {
            name: "S".into(),
            columns: vec![
                col("A", ColumnData::Numeric(vec![1.0])),
                col(
                    "B",
                    text(&[
                        "=S!A[1e300]",
                        "=S!A[-1]",
                        "=S!A[A1",
                        "=\"S!A1",
                        "=Nope!A1",
                        "=S!col(A[1]",
                    ]),
                ),
            ],
        }]);
        assert!(matches!(&b.sheets[0].columns[1].data, ColumnData::Text(_)));
        let left: usize = w
            .iter()
            .filter_map(|w| w.message.split(' ').next()?.parse::<usize>().ok())
            .sum();
        assert_eq!(left, 6, "{w:?}");
    }

    #[test]
    fn links_to_other_books() {
        let mut p = Project::default();
        let sheet = |cols| Worksheet {
            name: "Sheet1".into(),
            columns: cols,
        };
        p.root.windows.push(Window::Workbook(Workbook {
            id: WindowId(1),
            name: "Errors".into(),
            label: String::new(),
            sheets: vec![sheet(vec![col(
                "B",
                text(&[
                    "cell://[Env1]Sheet1!Y[2]",
                    "cell://[Env1]Sheet1!Z[1]",
                    "cell://[Nope]Sheet1!Y[1]",
                ]),
            )])],
        }));
        p.root.folders.push(Folder {
            windows: vec![Window::Workbook(Workbook {
                id: WindowId(2),
                name: "Env1".into(),
                label: String::new(),
                sheets: vec![sheet(vec![
                    col("Y", ColumnData::Numeric(vec![1.0, 2.5])),
                    col("Z", text(&["=Y1"])),
                ])],
            })],
            ..Folder::default()
        });
        let mut w = Vec::new();
        evaluate(&mut p, &mut w);
        let Window::Workbook(b) = &p.root.windows[0] else {
            unreachable!()
        };
        let d = &b.sheets[0].columns[0].data;
        // a link to a formula cell or to a missing book is reported, not guessed
        assert!(
            matches!(d, ColumnData::Mixed(v) if v[0] == Cell::Number(2.5)),
            "{d:?}"
        );
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].message.starts_with("2 cell formula"), "{w:?}");
    }

    /// Two books of one name (12 corpus files have such; none of them links to one): a link
    /// names its book by name only, so it is left as text with a warning, never bound to the
    /// first book of the name; parameter rows belong to their book by id.
    #[test]
    fn books_of_one_name_are_not_guessed() {
        let mut p = Project::default();
        let book = |id, name: &str, cols| {
            Window::Workbook(Workbook {
                id: WindowId(id),
                name: name.into(),
                label: String::new(),
                sheets: vec![Worksheet {
                    name: "S".into(),
                    columns: cols,
                }],
            })
        };
        p.root.windows.push(book(
            1,
            "Errors",
            vec![col(
                "B",
                text(&[
                    "cell://[Env1]S!Y[1]",
                    "cell://[ENV1]S!Y[1]",
                    "cell://[Solo]S!Y[1]",
                ]),
            )],
        ));
        p.root.windows.push(book(
            2,
            "Env1",
            vec![col("Y", ColumnData::Numeric(vec![1.0]))],
        ));
        p.root.windows.push(book(
            3,
            "Solo",
            vec![col("Y", ColumnData::Numeric(vec![9.0]))],
        ));
        p.root.folders.push(Folder {
            windows: vec![book(
                4,
                "env1",
                vec![col("Y", ColumnData::Numeric(vec![2.0]))],
            )],
            ..Folder::default()
        });
        for id in [5, 6] {
            p.root.windows.push(book(
                id,
                "Book1",
                vec![
                    col("A", ColumnData::Numeric(vec![0.0])),
                    col("B", text(&["=S!A[D1]"])),
                ],
            ));
        }
        let mut params = Params::new();
        params.insert((WindowId(5), "S".into(), "A".into()), vec!["5".into()]);
        params.insert((WindowId(6), "S".into(), "A".into()), vec!["7".into()]);
        let mut w = Vec::new();
        evaluate_with(&mut p, &params, None, &mut w);
        let data = |i: usize| match &p.root.windows[i] {
            Window::Workbook(b) => b.sheets[0].columns.last().unwrap().data.clone(),
            _ => unreachable!(),
        };
        assert_eq!(
            data(0),
            ColumnData::Mixed(vec![
                Cell::Text("cell://[Env1]S!Y[1]".into()),
                Cell::Text("cell://[ENV1]S!Y[1]".into()),
                Cell::Number(9.0),
            ])
        );
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(
            w[0].message.starts_with("2 cell formula")
                && w[0].message.contains("a name 2 books share"),
            "{w:?}"
        );
        assert_eq!(data(3), ColumnData::Numeric(vec![5.0]));
        assert_eq!(data(4), ColumnData::Numeric(vec![7.0]));
    }

    #[test]
    fn crafted_formulas_are_bounded() {
        let deep = format!("={}1{}", "(".repeat(500), ")".repeat(500));
        let long = format!("={}", "1+".repeat(600));
        let block = "=sum(A1:A9999999)".to_string();
        let (b, w) = run(vec![Worksheet {
            name: "S".into(),
            columns: vec![
                col("A", ColumnData::Numeric(vec![1.0])),
                col("B", text(&[&deep, &long, &block])),
            ],
        }]);
        assert!(matches!(&b.sheets[0].columns[1].data, ColumnData::Text(_)));
        assert!(w[0].message.starts_with("3 cell formula"), "{w:?}");
    }

    #[test]
    fn a_report_that_is_gone_is_a_note_and_one_not_read_a_gap() {
        use crate::records::{Record, RecordFile};
        let sheet = |name: &str, columns| Worksheet {
            name: name.into(),
            columns,
        };
        let mut p = Project::default();
        p.root.windows.push(Window::Workbook(Workbook {
            name: "Book1".into(),
            sheets: vec![
                sheet(
                    "Sheet1",
                    vec![
                        col("A", text(&["cell://[Book9]FitNL1!Notes.Model", "==="])),
                        col(
                            "B",
                            text(&["cell://FitLinear1!Notes.Equation", "=sqrt(16)"]),
                        ),
                    ],
                ),
                sheet("FitLinear1", vec![]),
            ],
            ..Workbook::default()
        }));
        let bytes = Vec::new;
        let records = RecordFile {
            framing: Box::new(crate::framing::OpjFraming),
            version_line: Vec::new(),
            global: Record::new(Vec::new()),
            datasets: Vec::new(),
            windows: Vec::new(),
            parameters: Vec::new(),
            notes: None,
            tree: None,
            tail: Vec::new(),
            tail_offset: 0,
        };
        let reports = Lazy::new(&bytes, &records);
        let mut w = Vec::new();
        evaluate_with(&mut p, &HashMap::new(), Some(&reports), &mut w);
        let kinds: Vec<_> = w.iter().map(|w| w.severity).collect();
        assert_eq!(kinds, [Severity::Gap, Severity::Note], "{w:?}");
    }

    #[test]
    fn recompute_follows_an_edit_of_the_cells_read() {
        // Book1 holds a formula over its own cells and a link into Book2.
        let stored_book = |id: u32, name: &str, sheets: Vec<Worksheet>| {
            Window::Workbook(Workbook {
                id: WindowId(id),
                name: name.into(),
                sheets,
                ..Workbook::default()
            })
        };
        let mut stored = Project::default();
        stored.root.windows.push(stored_book(
            1,
            "Book1",
            vec![Worksheet {
                name: "Sheet1".into(),
                columns: vec![
                    col("A", ColumnData::Numeric(vec![2.0, 3.0])),
                    col(
                        "B",
                        text(&["=A1*A2", "cell://[Book2]Sheet1!Y[2]", "=nosuch(1)"]),
                    ),
                ],
            }],
        ));
        stored.root.windows.push(stored_book(
            2,
            "Book2",
            vec![Worksheet {
                name: "Sheet1".into(),
                columns: vec![col("Y", ColumnData::Numeric(vec![1.0, 7.0]))],
            }],
        ));
        let cells = formula_cells(&stored);
        assert_eq!(cells.len(), 3);
        assert_eq!(
            cells[1],
            FormulaCell {
                book: WindowId(1),
                sheet: 0,
                column: "B".into(),
                row: 1,
                text: "cell://[Book2]Sheet1!Y[2]".into(),
            }
        );
        // The project as the window holds it after edits of A2 and Book2's Y[2]: the computed
        // cells still show what was read.
        let mut now = stored.clone();
        evaluate(&mut now, &mut Vec::new());
        let Some(Window::Workbook(b1)) = now.root.window_mut(WindowId(1)) else {
            unreachable!()
        };
        b1.sheets[0].columns[0].data = ColumnData::Numeric(vec![2.0, 10.0]);
        let Some(Window::Workbook(b2)) = now.root.window_mut(WindowId(2)) else {
            unreachable!()
        };
        b2.sheets[0].columns[0].data = ColumnData::Numeric(vec![1.0, 1000.0]);
        assert_eq!(
            recompute(&now, &cells),
            vec![Some(Cell::Number(20.0)), Some(Cell::Number(1000.0)), None]
        );
        // A column that is gone gives none.
        let Some(Window::Workbook(b1)) = now.root.window_mut(WindowId(1)) else {
            unreachable!()
        };
        b1.sheets[0].columns.pop();
        assert_eq!(recompute(&now, &cells), vec![None, None, None]);
    }
}
