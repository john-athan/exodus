//! Delimited text into a table: what the file is (encoding, delimiter, decimal separator, header
//! lines, a type for each column) is guessed from its first lines, every guess can be set by
//! the caller, and the whole file is then read in two streaming passes: one that counts what
//! each column holds, one that builds the columns. Memory is the columns, never the text.

use crate::lines::{Lines, detect_encoding};
use crate::value::{
    DateOrder, is_missing_token, looks_comma_decimal, looks_point_decimal, parse_date_token,
    parse_number, resolve_date,
};
use crate::{
    ColType, Decimal, Delimiter, HeaderRole, Limit, Resolved, Settings, Table, TableColumn,
};
use ordinate_model::{Cell, ColumnData, MISSING};
use std::io::Read;

/// A source that can be opened again: the two passes each read the file from its start.
pub type Opener<'a> = &'a dyn Fn() -> std::io::Result<Box<dyn Read>>;

/// How many lines the guesses look at, and how many bytes of the file they may read.
const SAMPLE_LINES: usize = 200;
const SAMPLE_BYTES: usize = 256 << 10;
/// Most columns one sheet takes.
pub const MAX_COLS: usize = 2000;

// -- fields ----------------------------------------------------------------------------------

/// Splits `line` into fields. Quotes (`"a;b"`, `""` inside for one quote) keep the delimiter in
/// the field; the whitespace delimiter splits at runs of spaces and tabs.
pub fn split_fields(line: &str, d: Delimiter, out: &mut Vec<String>) {
    out.clear();
    let sep = match d {
        Delimiter::Comma => ',',
        Delimiter::Tab => '\t',
        Delimiter::Semicolon => ';',
        Delimiter::Whitespace => ' ',
    };
    let ws = d == Delimiter::Whitespace;
    let mut it = line.chars().peekable();
    loop {
        if ws {
            while it.peek().is_some_and(|c| *c == ' ' || *c == '\t') {
                it.next();
            }
            if it.peek().is_none() {
                break;
            }
        } else {
            while it.peek().is_some_and(|c| *c == ' ') {
                it.next();
            }
        }
        let mut f = String::new();
        if it.peek() == Some(&'"') {
            it.next();
            while let Some(c) = it.next() {
                if c == '"' {
                    if it.peek() == Some(&'"') {
                        f.push('"');
                        it.next();
                    } else {
                        break;
                    }
                } else {
                    f.push(c);
                }
            }
            // Whatever follows the closing quote up to the delimiter belongs to the field.
            while let Some(&c) = it.peek() {
                if c == sep || (ws && c == '\t') {
                    break;
                }
                f.push(c);
                it.next();
            }
        } else {
            while let Some(&c) = it.peek() {
                if c == sep || (ws && c == '\t') {
                    break;
                }
                f.push(c);
                it.next();
            }
            let t = f.trim_end().len();
            f.truncate(t);
        }
        out.push(f);
        if ws {
            continue;
        }
        match it.next() {
            Some(_) => {
                if it.peek().is_none() {
                    out.push(String::new());
                    break;
                }
            }
            None => break,
        }
    }
}

// -- guesses ---------------------------------------------------------------------------------

fn counts(lines: &[String], d: Delimiter) -> (usize, f64) {
    let mut v = Vec::new();
    let mut tally: Vec<(usize, usize)> = Vec::new();
    for l in lines {
        split_fields(l, d, &mut v);
        match tally.iter_mut().find(|(n, _)| *n == v.len()) {
            Some(t) => t.1 += 1,
            None => tally.push((v.len(), 1)),
        }
    }
    // The most common field count, the larger one when two are as common.
    let best = tally
        .iter()
        .max_by_key(|(n, c)| (*c, *n))
        .copied()
        .unwrap_or((0, 0));
    (best.0, best.1 as f64 / lines.len().max(1) as f64)
}

fn consistent(lines: &[String], d: Delimiter) -> bool {
    let (n, f) = counts(lines, d);
    n >= 2 && f >= 0.8
}

fn loose(lines: &[String], d: Delimiter) -> bool {
    let mut v = Vec::new();
    let n = lines
        .iter()
        .filter(|l| {
            split_fields(l, d, &mut v);
            v.len() >= 2
        })
        .count();
    !lines.is_empty() && n as f64 >= 0.8 * lines.len() as f64
}

/// The delimiter the lines use: tab, then semicolon, then comma, then whitespace, the first
/// that splits at least 80 % of the lines into the same number (two or more) of fields; failing
/// that, the first that splits 80 % of the lines into two or more (a ragged file). A comma
/// between digits in a whitespace separated file is a decimal comma, not a delimiter.
pub fn guess_delimiter(lines: &[String]) -> Delimiter {
    for d in [Delimiter::Tab, Delimiter::Semicolon] {
        if consistent(lines, d) {
            return d;
        }
    }
    let comma = consistent(lines, Delimiter::Comma);
    let space = consistent(lines, Delimiter::Whitespace);
    if comma && space {
        let mut v = Vec::new();
        let mut any = false;
        let mut all = true;
        for l in lines {
            split_fields(l, Delimiter::Whitespace, &mut v);
            for t in v.iter().filter(|t| t.contains(',')) {
                any = true;
                all &= looks_comma_decimal(t);
            }
        }
        if any && all {
            return Delimiter::Whitespace;
        }
    }
    if comma {
        return Delimiter::Comma;
    }
    if space {
        return Delimiter::Whitespace;
    }
    for d in [
        Delimiter::Tab,
        Delimiter::Semicolon,
        Delimiter::Comma,
        Delimiter::Whitespace,
    ] {
        if loose(lines, d) {
            return d;
        }
    }
    // One column: the delimiter makes no difference.
    Delimiter::Tab
}

/// The decimal separator of the lines' numbers. A comma delimiter leaves the point; otherwise
/// the comma wins when numbers are written with one and none with a point.
pub fn guess_decimal(rows: &[Vec<String>], d: Delimiter) -> Decimal {
    if d == Delimiter::Comma {
        return Decimal::Point;
    }
    let (mut comma, mut point) = (0usize, 0usize);
    for t in rows.iter().flatten() {
        if looks_comma_decimal(t) {
            comma += 1;
        } else if looks_point_decimal(t) {
            point += 1;
        }
    }
    if comma > 0 && point == 0 {
        Decimal::Comma
    } else {
        Decimal::Point
    }
}

fn is_numeric_or_date(t: &str, dec: Decimal) -> bool {
    parse_number(t, dec).is_some() || parse_date_token(t).is_some()
}

/// Whether a row looks like data: it has a value, and at least half of its values are numbers
/// or dates.
fn data_like(row: &[String], dec: Decimal) -> bool {
    let vals: Vec<&String> = row.iter().filter(|t| !is_missing_token(t)).collect();
    if vals.is_empty() {
        return false;
    }
    let n = vals.iter().filter(|t| is_numeric_or_date(t, dec)).count();
    n * 2 >= vals.len() && n > 0
}

/// How many lines at the top are headers: those before the first two data rows in a row (one
/// when it is the last). A table of text only has one header line when it has two lines or
/// more and the first is all filled in.
pub fn guess_header_lines(rows: &[Vec<String>], dec: Decimal) -> usize {
    for i in 0..rows.len() {
        if data_like(&rows[i], dec) && rows.get(i + 1).is_none_or(|r| data_like(r, dec)) {
            return i;
        }
    }
    match rows.first() {
        Some(first) if rows.len() >= 2 && first.iter().all(|t| !t.trim().is_empty()) => 1,
        _ => 0,
    }
}

/// The default roles of `n` header lines: long name, units, comments; with more lines the last
/// three have those roles and the lines above are skipped.
pub fn default_roles(n: usize) -> Vec<HeaderRole> {
    use HeaderRole::{Comments, LongName, Skip, Units};
    match n {
        0 => vec![],
        1 => vec![LongName],
        2 => vec![LongName, Units],
        3 => vec![LongName, Units, Comments],
        _ => {
            let mut v = vec![Skip; n - 3];
            v.extend([LongName, Units, Comments]);
            v
        }
    }
}

// -- reading ---------------------------------------------------------------------------------

/// What the first lines of a file say, with the caller's settings applied over the guesses.
pub struct Sample {
    pub resolved: Resolved,
    /// The first lines as rows (comment and blank lines left out), for the guesses and the
    /// preview of the raw text.
    pub rows: Vec<Vec<String>>,
}

fn read_head(open: Opener<'_>) -> Result<Vec<u8>, String> {
    let mut r = open()
        .map_err(|e| format!("cannot open the file: {e}"))?
        .take(SAMPLE_BYTES as u64);
    let mut head = Vec::new();
    r.read_to_end(&mut head)
        .map_err(|e| format!("cannot read the file: {e}"))?;
    Ok(head)
}

/// Guesses what the file is from its head and applies `s` over it.
pub fn sample(open: Opener<'_>, s: &Settings) -> Result<Sample, String> {
    let head = read_head(open)?;
    if head.is_empty() {
        return Err("the file is empty".into());
    }
    let cut = head.len() >= SAMPLE_BYTES;
    let detected = detect_encoding(&head);
    let encoding = s.encoding.unwrap_or(detected);
    let mut lines = Lines::new(&head[..], encoding);
    let mut all = Vec::new();
    while let Some(l) = lines.next_line()? {
        all.push(l);
        if all.len() > SAMPLE_LINES {
            break;
        }
    }
    // A head cut inside a line ends with a part of one.
    if cut && all.len() > 1 {
        all.pop();
    }
    let auto_comments = all.iter().any(|l| l.starts_with('#'));
    let skip_comments = s.skip_comments.unwrap_or(auto_comments);
    let kept: Vec<String> = all
        .into_iter()
        .filter(|l| !l.trim().is_empty() && !(skip_comments && l.starts_with('#')))
        .take(SAMPLE_LINES)
        .collect();
    let delimiter = s.delimiter.unwrap_or_else(|| guess_delimiter(&kept));
    let mut rows = Vec::new();
    let mut f = Vec::new();
    for l in &kept {
        split_fields(l, delimiter, &mut f);
        rows.push(f.clone());
    }
    let decimal = s.decimal.unwrap_or_else(|| guess_decimal(&rows, delimiter));
    let header_lines = s
        .header_lines
        .unwrap_or_else(|| guess_header_lines(&rows, decimal))
        .min(rows.len().max(s.header_lines.unwrap_or(0)));
    let mut roles = default_roles(header_lines);
    if let Some(given) = &s.roles {
        for (r, g) in roles.iter_mut().zip(given) {
            *r = *g;
        }
    }
    Ok(Sample {
        resolved: Resolved {
            encoding,
            delimiter,
            decimal,
            header_lines,
            roles,
            skip_comments,
            encoding_auto: s.encoding.is_none(),
            delimiter_auto: s.delimiter.is_none(),
            decimal_auto: s.decimal.is_none(),
            header_auto: s.header_lines.is_none(),
        },
        rows,
    })
}

#[derive(Default, Clone)]
struct Census {
    numeric: usize,
    date_like: usize,
    other: usize,
    forced_day: bool,
    forced_month: bool,
}

impl Census {
    fn nonmissing(&self) -> usize {
        self.numeric + self.date_like + self.other
    }
}

/// What a column turns into, and the order its ambiguous dates are read in.
#[derive(Clone, Copy)]
struct Plan {
    ty: ColType,
    mixed: bool,
    order: DateOrder,
    auto: bool,
}

fn plan_of(c: &Census, forced: Option<ColType>, default_order: DateOrder) -> Plan {
    let order = match (c.forced_day, c.forced_month) {
        (true, false) => DateOrder::DayFirst,
        (false, true) => DateOrder::MonthFirst,
        _ => default_order,
    };
    if let Some(ty) = forced {
        return Plan {
            ty,
            mixed: false,
            order,
            auto: false,
        };
    }
    let n = c.nonmissing();
    let (ty, mixed) = if n == 0 || (c.other == 0 && c.date_like == 0) {
        (ColType::Numeric, false)
    } else if c.other == 0 && c.numeric == 0 && !(c.forced_day && c.forced_month) {
        (ColType::Date, false)
    } else if c.numeric < n && c.numeric * 10 >= n * 9 {
        (ColType::Numeric, true)
    } else {
        (ColType::Text, false)
    };
    Plan {
        ty,
        mixed,
        order,
        auto: true,
    }
}

/// Calls `f` with each data row (fields), after the header lines, skipping blank and comment
/// lines, until `limit` is reached. Returns the header lines' fields and whether a limit
/// stopped the read.
struct Pass<'a> {
    r: &'a Resolved,
    limit: Limit,
}

impl Pass<'_> {
    fn run(
        &self,
        open: Opener<'_>,
        header: &mut Vec<Vec<String>>,
        f: &mut dyn FnMut(&[String]) -> bool,
    ) -> Result<(bool, usize), String> {
        let src = open().map_err(|e| format!("cannot open the file: {e}"))?;
        let mut lines = Lines::new(src, self.r.encoding);
        let mut fields = Vec::new();
        let mut seen = 0usize;
        let mut rows = 0usize;
        let mut stopped = false;
        while let Some(l) = lines.next_line()? {
            if l.trim().is_empty() || (self.r.skip_comments && l.starts_with('#')) {
                continue;
            }
            split_fields(&l, self.r.delimiter, &mut fields);
            if seen < self.r.header_lines {
                header.push(fields.clone());
                seen += 1;
                continue;
            }
            if rows >= self.limit.rows || lines.consumed > self.limit.bytes {
                stopped = true;
                break;
            }
            if !f(&fields) {
                stopped = true;
                break;
            }
            rows += 1;
        }
        Ok((stopped, lines.bad))
    }
}

/// Reads a delimited text file into a table. `limit` bounds the rows, bytes and cells read: a
/// preview reads the first few rows, an import the file.
pub fn read(open: Opener<'_>, s: &Settings, limit: Limit) -> Result<Table, String> {
    let smp = sample(open, s)?;
    let r = smp.resolved;
    let pass = Pass { r: &r, limit };
    let default_order = if r.decimal == Decimal::Comma || r.delimiter == Delimiter::Semicolon {
        DateOrder::DayFirst
    } else {
        DateOrder::MonthFirst
    };
    let mut problems: Vec<String> = Vec::new();

    // Pass 1: what each column holds, how wide and how long the table is.
    let mut census: Vec<Census> = Vec::new();
    let mut header: Vec<Vec<String>> = Vec::new();
    let (mut rows, mut width, mut text_bytes) = (0usize, 0usize, 0usize);
    let mut by_len = vec![0usize; MAX_COLS + 1];
    let (stopped1, bad) = pass.run(open, &mut header, &mut |fields| {
        let n = fields.len().min(MAX_COLS);
        if n > census.len() {
            census.resize(n, Census::default());
        }
        let prospective = rows + 1;
        if prospective.saturating_mul(census.len().max(1)) > limit.cells
            || prospective as u64 > ordinate_opj::blob::MAX_ROWS
            || text_bytes > crate::MAX_TEXT_BYTES
        {
            return false;
        }
        width = width.max(fields.len());
        by_len[n] += 1;
        for (c, t) in census.iter_mut().zip(fields) {
            text_bytes += t.len();
            if is_missing_token(t) {
                continue;
            }
            if parse_number(t, r.decimal).is_some() {
                c.numeric += 1;
            } else if let Some(d) = parse_date_token(t) {
                c.date_like += 1;
                match d.forced {
                    Some(DateOrder::DayFirst) => c.forced_day = true,
                    Some(DateOrder::MonthFirst) => c.forced_month = true,
                    None => {}
                }
            } else {
                c.other += 1;
            }
        }
        rows += 1;
        true
    })?;
    let truncated = stopped1;
    if width > MAX_COLS {
        problems.push(format!(
            "the file has {width} columns: the first {MAX_COLS} were read"
        ));
    }
    if truncated {
        problems.push(
            if limit.rows < usize::MAX {
                format!("only the first {rows} rows were read")
            } else {
                format!("stopped after {rows} rows: a sheet holds at most {} rows, or {} cells, or {} MiB of text",
                    ordinate_opj::blob::MAX_ROWS, limit.cells, crate::MAX_TEXT_BYTES >> 20)
            },
        );
    }
    if bad > 0 {
        problems.push(format!(
            "{bad} characters are not valid {}: shown as \u{fffd}",
            r.encoding.label()
        ));
    }
    let ncols = if rows > 0 {
        census.len()
    } else {
        header.iter().map(Vec::len).max().unwrap_or(0).min(MAX_COLS)
    };
    if rows == 0 && ncols == 0 {
        return Err("the file holds no rows of data".into());
    }
    census.resize(ncols, Census::default());

    // The plans, from the census and the caller's overrides.
    let plans: Vec<Plan> = census
        .iter()
        .enumerate()
        .map(|(i, c)| plan_of(c, s.types.get(i).copied().flatten(), default_order))
        .collect();
    let ambiguous: Vec<String> = census
        .iter()
        .zip(&plans)
        .enumerate()
        .filter(|(_, (c, p))| {
            p.ty == ColType::Date && !c.forced_day && !c.forced_month && c.date_like > 0
        })
        .map(|(i, _)| crate::column_name(i))
        .collect();
    let mut notes = Vec::new();
    if !ambiguous.is_empty() {
        let first = if default_order == DateOrder::DayFirst {
            "day"
        } else {
            "month"
        };
        notes.push(format!(
            "dates such as 3/9/2024 in column {} are read {first} first",
            ambiguous.join(", ")
        ));
    }

    // Pass 2: the columns.
    enum Build {
        Num(Vec<f64>),
        Txt(Vec<String>),
        Mix(Vec<Cell>),
    }
    let mut cols: Vec<Build> = plans
        .iter()
        .map(|p| match (p.ty, p.mixed) {
            (ColType::Text, _) => Build::Txt(Vec::with_capacity(rows.min(1 << 16))),
            (_, true) => Build::Mix(Vec::with_capacity(rows.min(1 << 16))),
            _ => Build::Num(Vec::with_capacity(rows.min(1 << 16))),
        })
        .collect();
    let mut failed = vec![0usize; ncols];
    let mut have = 0usize;
    let mut skipped_header = Vec::new();
    pass.run(open, &mut skipped_header, &mut |fields| {
        if have >= rows {
            return false;
        }
        have += 1;
        for (i, (col, p)) in cols.iter_mut().zip(&plans).enumerate() {
            let t = fields.get(i).map_or("", String::as_str);
            match col {
                Build::Txt(v) => v.push(t.to_string()),
                Build::Mix(v) => v.push(if t.trim().is_empty() {
                    Cell::Empty
                } else if let Some(x) = parse_number(t, r.decimal) {
                    Cell::Number(x)
                } else if is_missing_token(t) {
                    Cell::Number(MISSING)
                } else {
                    Cell::Text(t.to_string())
                }),
                Build::Num(v) => {
                    let x = if p.ty == ColType::Date {
                        match parse_date_token(t).and_then(|d| resolve_date(&d, p.order)) {
                            Some(x) => x,
                            None => {
                                if !is_missing_token(t) {
                                    failed[i] += 1;
                                }
                                MISSING
                            }
                        }
                    } else {
                        match parse_number(t, r.decimal) {
                            Some(x) => x,
                            None => {
                                if !is_missing_token(t) {
                                    failed[i] += 1;
                                }
                                MISSING
                            }
                        }
                    };
                    v.push(x);
                }
            }
        }
        true
    })?;
    let short: usize = by_len[..ncols.min(MAX_COLS + 1)].iter().sum();
    if short > 0 {
        problems.push(format!(
            "{short} rows have fewer than the {ncols} columns of the widest rows: padded with empty cells"
        ));
    }
    if width > ncols && rows > 0 && width <= MAX_COLS {
        problems.push("some rows have more fields than the columns kept".into());
    }
    for (i, n) in failed.iter().enumerate() {
        if *n > 0 {
            let what = if plans[i].ty == ColType::Date {
                "dates"
            } else {
                "numbers"
            };
            problems.push(format!(
                "column {}: {n} values are not {what} and were left empty",
                crate::column_name(i)
            ));
        }
    }

    // Header lines into labels.
    let mut hdr = header;
    for h in &mut hdr {
        h.resize(ncols.max(h.len()), String::new());
    }
    let columns = cols
        .into_iter()
        .zip(&plans)
        .map(|(b, p)| {
            let data = match b {
                Build::Num(v) => ColumnData::Numeric(v),
                Build::Txt(v) => ColumnData::Text(v),
                Build::Mix(v) => ColumnData::Mixed(v),
            };
            TableColumn {
                ty: p.ty,
                mixed: p.mixed,
                auto: p.auto,
                data,
            }
        })
        .collect();
    notes.extend(problems);
    Ok(Table {
        resolved: Some(r),
        header: hdr,
        columns,
        rows,
        truncated,
        problems: notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Encoding;

    fn rd(bytes: &[u8], s: &Settings) -> Table {
        let b = bytes.to_vec();
        read(
            &move || Ok(Box::new(std::io::Cursor::new(b.clone())) as Box<dyn Read>),
            s,
            Limit::FULL,
        )
        .unwrap()
    }

    fn nums(t: &Table, c: usize) -> Vec<f64> {
        match &t.columns[c].data {
            ColumnData::Numeric(v) => v.clone(),
            d => panic!("{d:?}"),
        }
    }

    #[test]
    fn fields_with_quotes_and_empty_ends() {
        let mut f = Vec::new();
        split_fields(r#"a,"b,c","d ""q""",,"#, Delimiter::Comma, &mut f);
        assert_eq!(f, ["a", "b,c", "d \"q\"", "", ""]);
        split_fields("  1.5   2\t3  ", Delimiter::Whitespace, &mut f);
        assert_eq!(f, ["1.5", "2", "3"]);
        split_fields("a\t\tb", Delimiter::Tab, &mut f);
        assert_eq!(f, ["a", "", "b"]);
    }

    #[test]
    fn german_csv_semicolons_decimal_commas_and_dates() {
        let t = rd(
            "Zeit;Spannung;Datum\ns;V;\n0,5;1,25;09.03.2024\n1,0;2,50;10.03.2024\n".as_bytes(),
            &Settings::default(),
        );
        let r = t.resolved.as_ref().unwrap();
        assert_eq!(r.delimiter, Delimiter::Semicolon);
        assert_eq!(r.decimal, Decimal::Comma);
        assert_eq!(r.header_lines, 2);
        assert_eq!(r.roles, [HeaderRole::LongName, HeaderRole::Units]);
        assert_eq!(t.rows, 2);
        assert_eq!(nums(&t, 0), [0.5, 1.0]);
        assert_eq!(nums(&t, 1), [1.25, 2.5]);
        assert_eq!(t.columns[2].ty, ColType::Date);
        let d = nums(&t, 2);
        assert_eq!(d[1] - d[0], 1.0);
        assert_eq!(t.header[0], ["Zeit", "Spannung", "Datum"]);
        assert_eq!(t.header[1], ["s", "V", ""]);
    }

    #[test]
    fn tsv_with_a_units_row_and_comments() {
        let t = rd(
            b"# measured on the bench\nTime\tForce\tNote\ns\tN\t\n0\t1.5\tok\n1\t2.5\tbad\n",
            &Settings::default(),
        );
        let r = t.resolved.as_ref().unwrap();
        assert_eq!(r.delimiter, Delimiter::Tab);
        assert_eq!(r.decimal, Decimal::Point);
        assert!(r.skip_comments);
        assert_eq!(r.header_lines, 2);
        assert_eq!(t.columns[2].ty, ColType::Text);
        assert!(matches!(&t.columns[2].data, ColumnData::Text(v) if v == &["ok", "bad"]));
    }

    #[test]
    fn a_ragged_file_is_padded_and_said() {
        let t = rd(b"1,2,3\n4,5\n6,7,8,9\n10,11,12\n", &Settings::default());
        assert_eq!(t.columns.len(), 4);
        assert_eq!(t.rows, 4);
        assert_eq!(nums(&t, 3)[0], MISSING);
        assert_eq!(nums(&t, 3)[2], 9.0);
        assert!(t.problems.iter().any(|p| p.contains("fewer than")));
    }

    #[test]
    fn a_stray_word_makes_a_mixed_column_and_overrides_win() {
        let mut body = String::from("x,y\n");
        for i in 0..20 {
            body.push_str(&format!("{i},{i}\n"));
        }
        body.push_str("20,n.d.\n");
        let t = rd(body.as_bytes(), &Settings::default());
        assert!(t.columns[1].mixed);
        let s = Settings {
            types: vec![None, Some(ColType::Text)],
            ..Settings::default()
        };
        let t = rd(body.as_bytes(), &s);
        assert_eq!(t.columns[1].ty, ColType::Text);
        let s = Settings {
            types: vec![None, Some(ColType::Numeric)],
            ..Settings::default()
        };
        let t = rd(body.as_bytes(), &s);
        assert!(
            t.problems
                .iter()
                .any(|p| p.contains("column B: 1 values are not numbers"))
        );
    }

    #[test]
    fn settings_override_every_guess() {
        let t = rd(
            b"1;5\n2;6\n",
            &Settings {
                delimiter: Some(Delimiter::Comma),
                header_lines: Some(1),
                ..Settings::default()
            },
        );
        assert_eq!(t.columns.len(), 1);
        assert_eq!(t.rows, 1);
        assert_eq!(t.header[0], ["1;5"]);
    }

    #[test]
    fn whitespace_files_with_decimal_commas() {
        let t = rd(b"1,5 2,5\n3,5 4,5\n", &Settings::default());
        let r = t.resolved.as_ref().unwrap();
        assert_eq!(r.delimiter, Delimiter::Whitespace);
        assert_eq!(r.decimal, Decimal::Comma);
        assert_eq!(nums(&t, 1), [2.5, 4.5]);
    }

    #[test]
    fn utf16_import_matches_utf8() {
        let text = "t;v\n1,5;2\n2,5;3\n";
        let mut b = vec![0xFF, 0xFE];
        for u in text.encode_utf16() {
            b.extend(u.to_le_bytes());
        }
        let t = rd(&b, &Settings::default());
        assert_eq!(t.resolved.as_ref().unwrap().encoding, Encoding::Utf16Le);
        assert_eq!(nums(&t, 0), [1.5, 2.5]);
    }

    #[test]
    fn a_huge_file_is_read_in_a_stream_and_the_preview_stops_early() {
        // 400 thousand rows, produced on the fly: never in memory as a whole.
        struct Gen {
            row: usize,
            buf: Vec<u8>,
            pos: usize,
        }
        impl Read for Gen {
            fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
                if self.pos >= self.buf.len() {
                    if self.row >= 400_000 {
                        return Ok(0);
                    }
                    self.buf.clear();
                    self.pos = 0;
                    if self.row == 0 {
                        self.buf.extend(b"t,v\n");
                    }
                    for _ in 0..1000 {
                        self.buf
                            .extend(format!("{},{}\n", self.row, self.row * 2).bytes());
                        self.row += 1;
                    }
                }
                let n = out.len().min(self.buf.len() - self.pos);
                out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
                self.pos += n;
                Ok(n)
            }
        }
        let open = || {
            Ok(Box::new(Gen {
                row: 0,
                buf: Vec::new(),
                pos: 0,
            }) as Box<dyn Read>)
        };
        let t = read(&open, &Settings::default(), Limit::PREVIEW).unwrap();
        assert_eq!(t.rows, Limit::PREVIEW.rows);
        assert!(t.truncated);
        let t = read(&open, &Settings::default(), Limit::FULL).unwrap();
        // The writer holds 2^22 rows; these fit.
        assert_eq!(t.rows, 400_000);
        assert!(!t.truncated);
        assert_eq!(nums(&t, 1)[399_999], 799_998.0);
    }

    #[test]
    fn the_cell_limit_cuts_a_table_and_says_so() {
        let mut body = String::new();
        for i in 0..100 {
            body.push_str(&format!("{i},{i},{i}\n"));
        }
        let b = body.into_bytes();
        let t = read(
            &move || Ok(Box::new(std::io::Cursor::new(b.clone())) as Box<dyn Read>),
            &Settings::default(),
            Limit {
                cells: 30,
                ..Limit::FULL
            },
        )
        .unwrap();
        assert_eq!(t.rows, 10);
        assert!(t.truncated);
        assert!(
            t.problems
                .iter()
                .any(|p| p.contains("stopped after 10 rows"))
        );
    }

    #[test]
    fn an_empty_file_is_refused() {
        let r = read(
            &|| Ok(Box::new(std::io::Cursor::new(Vec::new())) as Box<dyn Read>),
            &Settings::default(),
            Limit::FULL,
        );
        assert!(r.is_err());
    }
}
