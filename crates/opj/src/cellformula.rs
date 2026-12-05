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
//! A missing operand or a division by zero gives the missing value, as in Origin. Anything
//! else (an unknown function, a text operand, an empty cell inside a statistics block, a link
//! to a fit report) leaves the cell's text as stored, and one warning per column says how
//! many cells were left.

use crate::decode::Warning;
use ordinate_model::{
    Categories, Cell, ColumnData, ColumnRef, Folder, Graph, MISSING, PlotKind, Project, Window,
    Workbook,
};
use std::collections::{HashMap, HashSet};

/// A formula longer than this is left as text; it bounds the parser's work and depth.
const MAX_FORMULA: usize = 1024;
/// Parentheses and unary signs nest at most this deep.
const MAX_DEPTH: usize = 64;
/// Formulas that refer to other formulas are evaluated in passes; a chain longer than this
/// (or a cycle) is left as text.
const MAX_PASSES: usize = 64;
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
}

fn never<T>(why: impl Into<String>) -> Result<T, Stop> {
    Err(Stop::Never(why.into()))
}

fn is_computed(s: &str) -> bool {
    s.starts_with('=') || s.starts_with("cell://")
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

struct Book<'a> {
    wb: &'a Workbook,
    done: HashMap<At, Val>,
}

impl Book<'_> {
    /// A cell's value: evaluated, stored, or [`Stop::Wait`] for a formula not yet evaluated.
    fn get(&self, at: At) -> Result<Val, Stop> {
        if let Some(v) = self.done.get(&at) {
            return Ok(v.clone());
        }
        let d = &self.wb.sheets[at.0].columns[at.1].data;
        if cell_text(d, at.2).is_some_and(is_computed) {
            return Err(Stop::Wait);
        }
        Ok(stored(d, at.2))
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
        if src.len() > MAX_FORMULA {
            return never("formula too long");
        }
        if let Some(link) = src.strip_prefix("cell://") {
            return self.link(link);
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
            depth: 0,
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

    /// `"Sheet"!Col[row]` or `Sheet!Col[row]`, in the same book.
    fn link(&self, link: &str) -> Result<Val, Stop> {
        let (sheet, rest) = if let Some(q) = link.strip_prefix('"') {
            match q.split_once("\"!") {
                Some(x) => x,
                None => return never("link not read"),
            }
        } else {
            match link.split_once('!') {
                Some((s, r)) if !s.starts_with('[') => (s, r),
                _ => return never("link outside the book or to a report"),
            }
        };
        let Some((col, row)) = rest.strip_suffix(']').and_then(|r| r.split_once('[')) else {
            return never("link not to a cell");
        };
        let Some(si) = self.wb.sheets.iter().position(|s| s.name == sheet) else {
            return never(format!("no sheet {sheet:?}"));
        };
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
        if c.is_ascii_alphabetic() || c == b'$' {
            let (word, at) = self.reference()?;
            if let Some(at) = at {
                return self.book.number((self.sheet, at.0, at.1));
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
            "mean" => Ok(mean),
            "stddev" if xs.len() >= 2 => {
                Ok((xs.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0)).sqrt())
            }
            "stddev" => Ok(MISSING),
            other => never(format!("function {other} is not evaluated")),
        }
    }
}

/// Per column: the evaluated cells (row, value), how many cells were left as text, and the
/// first reason.
type ColumnResult = (Vec<(usize, Val)>, usize, Option<String>);

/// Evaluates the formulas and links of one book; returns per column the new cells and the
/// first reason a cell was left.
fn book(wb: &Workbook) -> HashMap<(usize, usize), ColumnResult> {
    let mut b = Book {
        wb,
        done: HashMap::new(),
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
fn books(f: &mut Folder, warnings: &mut Vec<Warning>) {
    for w in &mut f.windows {
        let Window::Workbook(wb) = w else { continue };
        let results = book(wb);
        let mut keys: Vec<_> = results.keys().copied().collect();
        keys.sort_unstable();
        // reason -> (cells, columns, first column)
        let mut left_by: Vec<(String, usize, usize, String)> = Vec::new();
        for (s, c) in keys {
            let (vals, left, why) = &results[&(s, c)];
            let sheet = &mut wb.sheets[s];
            let col = &mut sheet.columns[c];
            if !vals.is_empty() {
                col.data = rebuild(&col.data, vals);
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
                offset: 0,
                subject: wb.name.clone(),
                message: format!(
                    "{cells} cell formula(s) or link(s) in {cols} column(s) not evaluated ({why}; first in {first}); their text is kept"
                ),
            });
        }
    }
    for sub in &mut f.folders {
        books(sub, warnings);
    }
}

/// Evaluates every cell formula and cell link of the project in place, then lets plots of a
/// text column read it the way Origin does ([`text_columns_in_plots`]).
pub(crate) fn evaluate(project: &mut Project, warnings: &mut Vec<Warning>) {
    books(&mut project.root, warnings);
    text_columns_in_plots(project, warnings);
}

fn text_refs(f: &Folder, out: &mut HashSet<ColumnRef>) {
    for w in &f.windows {
        let Window::Workbook(b) = w else { continue };
        for s in &b.sheets {
            for c in &s.columns {
                if matches!(c.data, ColumnData::Text(_)) {
                    out.insert(ColumnRef {
                        book: b.name.clone(),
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
                        Some(Categories::Column(c)) if *c == x => {}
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

#[cfg(test)]
mod tests {
    use super::*;
    use ordinate_model::{Column, Worksheet};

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
            label: String::new(),
            sheets,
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
}
