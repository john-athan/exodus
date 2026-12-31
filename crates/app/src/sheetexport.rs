//! A sheet as delimited text: File > Export Sheet (CSV or TSV), Copy With Labels and
//! `exodus --csv`. Numbers are written in full (the shortest text that reads back as the same
//! double) with a decimal point, missing values as nothing, dates as dates, a link into an
//! analysis report as the value the file holds for it (`docs/worksheet.md`, "Export").

use crate::table;
use exodus_model::{Cell, ColumnData, MatrixSheet, Worksheet, is_missing};
use exodus_opj::report::{Reports, Resolved};
use std::ops::Range;

/// Which header rows go above the data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Labels {
    /// The long names; a column without one is named by its short name.
    pub long_name: bool,
    pub units: bool,
    pub comments: bool,
}

impl Default for Labels {
    fn default() -> Self {
        Labels {
            long_name: true,
            units: true,
            comments: true,
        }
    }
}

impl Labels {
    /// The choice as the preferences file holds it: the names of the rows that are on.
    pub fn write(self) -> String {
        [
            (self.long_name, "long-name"),
            (self.units, "units"),
            (self.comments, "comments"),
        ]
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, n)| format!("{n}\n"))
        .collect()
    }

    pub fn read(text: &str) -> Labels {
        let has = |n: &str| text.lines().any(|l| l.trim() == n);
        Labels {
            long_name: has("long-name"),
            units: has("units"),
            comments: has("comments"),
        }
    }
}

/// The separator of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sep {
    Comma,
    Tab,
}

impl Sep {
    fn char(self) -> char {
        match self {
            Sep::Comma => ',',
            Sep::Tab => '\t',
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Sep::Comma => "csv",
            Sep::Tab => "tsv",
        }
    }
}

/// Text as one field: in CSV quoted where it holds a comma, a quote, a line break or an outer
/// space (RFC 4180); in TSV, which has no quoting, tabs and line breaks become spaces.
fn field(out: &mut String, t: &str, sep: Sep) {
    match sep {
        Sep::Comma => {
            if t.contains([',', '"', '\n', '\r'])
                || t.starts_with(char::is_whitespace)
                || t.ends_with(char::is_whitespace)
            {
                out.push('"');
                out.push_str(&t.replace('"', "\"\""));
                out.push('"');
            } else {
                out.push_str(t);
            }
        }
        Sep::Tab => out.extend(t.chars().map(|c| {
            if matches!(c, '\t' | '\n' | '\r') {
                ' '
            } else {
                c
            }
        })),
    }
}

/// A sheet and what of it is written.
pub struct Source<'a> {
    pub ws: &'a Worksheet,
    pub rows: Range<usize>,
    pub cols: Range<usize>,
    /// Per column of the sheet: `Some(with_time)` when it holds dates. May be empty.
    pub dates: Vec<Option<bool>>,
    /// The report trees of the file and the name of the book, for report links.
    pub reports: Option<(&'a Reports, &'a str)>,
}

impl Source<'_> {
    /// The text of a link cell whose value the file's report tree holds.
    fn resolved(&self, t: &str) -> Option<String> {
        let (reports, book) = self.reports?;
        if !t.starts_with("cell://") {
            return None;
        }
        let link = exodus_opj::report::parse_link(t, book, &self.ws.name)?;
        Some(match reports.resolve(&link)? {
            Resolved::Text(s) => s,
            Resolved::Number(v) => table::exact(v),
            Resolved::Pair(v, e) => format!("{} \u{b1} {}", table::exact(v), table::exact(e)),
        })
    }

    fn cell(&self, out: &mut String, col: usize, row: usize, sep: Sep) {
        let Some(c) = self.ws.columns.get(col) else {
            return;
        };
        let text = match &c.data {
            ColumnData::Text(v) => v.get(row).map(String::as_str),
            ColumnData::Mixed(v) => match v.get(row) {
                Some(Cell::Text(t)) => Some(t.as_str()),
                _ => None,
            },
            ColumnData::Numeric(_) => None,
        };
        if let Some(t) = text {
            match self.resolved(t) {
                Some(r) => field(out, &r, sep),
                None => field(out, t, sep),
            }
            return;
        }
        if let Some(Some(time)) = self.dates.get(col)
            && let Some(v) = crate::sheetedit::number_at(self.ws, col, row)
            && let Some(d) = crate::dates::format_with(v, *time)
            && crate::dates::parse(&d).map(f64::to_bits) == Some(v.to_bits())
        {
            out.push_str(&d);
            return;
        }
        table::push_exact(out, &c.data, row);
    }

    /// The header rows the choice asks for; units and comments only when a column has any.
    fn head(&self, out: &mut String, sep: Sep, labels: Labels) {
        let cols: Vec<_> = self
            .cols
            .clone()
            .filter_map(|c| self.ws.columns.get(c))
            .collect();
        let mut row = |texts: Vec<&str>| {
            for (k, t) in texts.iter().enumerate() {
                if k > 0 {
                    out.push(sep.char());
                }
                field(out, t, sep);
            }
            out.push('\n');
        };
        if labels.long_name {
            row(cols
                .iter()
                .map(|c| {
                    if c.long_name.is_empty() {
                        c.name.as_str()
                    } else {
                        c.long_name.as_str()
                    }
                })
                .collect());
        }
        if labels.units && cols.iter().any(|c| !c.units.is_empty()) {
            row(cols.iter().map(|c| c.units.as_str()).collect());
        }
        if labels.comments && cols.iter().any(|c| !c.comments.is_empty()) {
            row(cols.iter().map(|c| c.comments.as_str()).collect());
        }
    }

    /// Whether the cell holds nothing: empty, missing, empty text or past the column's end.
    fn blank(&self, col: usize, row: usize) -> bool {
        match self.ws.columns.get(col).map(|c| &c.data) {
            None => true,
            Some(ColumnData::Numeric(v)) => v.get(row).is_none_or(|&x| is_missing(x)),
            Some(ColumnData::Text(v)) => v.get(row).is_none_or(String::is_empty),
            Some(ColumnData::Mixed(v)) => match v.get(row) {
                None | Some(Cell::Empty) => true,
                Some(Cell::Number(x)) => is_missing(*x),
                Some(Cell::Text(t)) => t.is_empty(),
            },
        }
    }

    /// The source without the empty rows at its end (a whole sheet is often longer than its
    /// data).
    pub fn trimmed(mut self) -> Self {
        while self.rows.end > self.rows.start
            && self.cols.clone().all(|c| self.blank(c, self.rows.end - 1))
        {
            self.rows.end -= 1;
        }
        self
    }

    /// The whole text: the header rows, then one line per row.
    pub fn write(&self, sep: Sep, labels: Labels) -> String {
        let mut out = String::new();
        self.head(&mut out, sep, labels);
        for r in self.rows.clone() {
            for (k, c) in self.cols.clone().enumerate() {
                if k > 0 {
                    out.push(sep.char());
                }
                self.cell(&mut out, c, r, sep);
            }
            out.push('\n');
        }
        out
    }
}

/// A matrix as delimited text: one line per row, no header.
pub fn matrix(m: &MatrixSheet, sep: Sep) -> String {
    let mut out = String::new();
    for r in 0..m.rows {
        for c in 0..m.columns {
            if c > 0 {
                out.push(sep.char());
            }
            if let Some(&v) = m.values.get(r * m.columns + c) {
                out.push_str(&table::exact(v));
            }
        }
        out.push('\n');
    }
    out
}

/// A name as part of a file name.
pub fn file_part(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let s = s.trim_matches(['.', ' ']);
    if s.is_empty() {
        "sheet".into()
    } else {
        s.into()
    }
}

/// `exodus --csv <file> <outdir>`: every worksheet and matrix sheet of the project as a CSV
/// file with all header rows, named `Book_Sheet.csv` (a number is added where two sheets would
/// get one name).
#[cfg(not(target_arch = "wasm32"))]
pub fn run(file: &str, dir: &str) -> i32 {
    use exodus_model::{Folder, Window};
    let bytes = match std::fs::read(file) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("exodus: cannot read {file}: {e}");
            return 1;
        }
    };
    let decoded = match exodus_opj::read_project(&bytes) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("exodus: cannot read {file}: {e}");
            return 1;
        }
    };
    if let Err(e) = std::fs::create_dir_all(dir) {
        eprintln!("exodus: cannot create {dir}: {e}");
        return 1;
    }
    for w in &decoded.warnings {
        eprintln!(
            "{}: {}: {} (offset {})",
            crate::export::word(w.severity),
            w.subject,
            w.message,
            w.offset
        );
    }
    let reports = exodus_opj::report::read_reports(&bytes);
    let dates = crate::dates::columns(&bytes, &decoded.project);
    fn windows<'a>(f: &'a Folder, out: &mut Vec<&'a Window>) {
        out.extend(f.windows.iter());
        f.folders.iter().for_each(|g| windows(g, out));
    }
    let mut all = Vec::new();
    windows(&decoded.project.root, &mut all);
    let mut taken = std::collections::HashSet::new();
    let (mut ok, mut failed) = (0usize, 0usize);
    let mut put = |book: &str, sheet: &str, text: String| {
        let base = format!("{}_{}", file_part(book), file_part(sheet));
        let mut name = format!("{base}.csv");
        let mut k = 1;
        // The Mac's file system does not tell upper from lower case.
        while !taken.insert(name.to_lowercase()) {
            k += 1;
            name = format!("{base}_{k}.csv");
        }
        match std::fs::write(std::path::Path::new(dir).join(&name), text) {
            Ok(()) => ok += 1,
            Err(e) => {
                eprintln!("FAILED {name}: {e}");
                failed += 1;
            }
        }
    };
    for w in all {
        match w {
            Window::Workbook(b) => {
                for s in &b.sheets {
                    let src = Source {
                        ws: s,
                        rows: 0..crate::sheetedit::rows(s),
                        cols: 0..s.columns.len(),
                        dates: s
                            .columns
                            .iter()
                            .enumerate()
                            .map(|(i, c)| {
                                dates
                                    .contains(&(b.id, s.name.clone(), c.name.clone()))
                                    .then(|| has_time(s, i))
                            })
                            .collect(),
                        reports: Some((&reports, &b.name)),
                    };
                    let text = src.trimmed().write(Sep::Comma, Labels::default());
                    put(&b.name, &s.name, text);
                }
            }
            Window::Matrix(m) => {
                for s in &m.sheets {
                    put(&m.name, &s.name, matrix(s, Sep::Comma));
                }
            }
            _ => {}
        }
    }
    eprintln!("{ok} sheets written, {failed} failed");
    i32::from(failed > 0)
}

/// Whether any row of the column has a time of day.
pub fn has_time(ws: &Worksheet, col: usize) -> bool {
    (0..crate::sheetedit::rows(ws))
        .filter_map(|r| crate::sheetedit::number_at(ws, col, r))
        .any(crate::dates::has_time)
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_model::{Column, MISSING};

    fn sheet() -> Worksheet {
        Worksheet {
            name: "S".into(),
            columns: vec![
                Column {
                    name: "A".into(),
                    long_name: "Time, total".into(),
                    units: "s".into(),
                    data: ColumnData::Numeric(vec![0.1 + 0.2, MISSING, 1e300]),
                    ..Column::default()
                },
                Column {
                    name: "B".into(),
                    comments: "line one\nline two".into(),
                    data: ColumnData::Mixed(vec![
                        Cell::Text("say \"hi\"".into()),
                        Cell::Number(-0.0),
                    ]),
                    ..Column::default()
                },
            ],
        }
    }

    fn source(ws: &Worksheet) -> Source<'_> {
        Source {
            ws,
            rows: 0..3,
            cols: 0..2,
            dates: Vec::new(),
            reports: None,
        }
    }

    #[test]
    fn csv_quotes_what_needs_it_and_keeps_every_digit() {
        let ws = sheet();
        assert_eq!(
            source(&ws).write(Sep::Comma, Labels::default()),
            "\"Time, total\",B\ns,\n,\"line one\nline two\"\n\
             0.30000000000000004,\"say \"\"hi\"\"\"\n,-0\n1e300,\n"
        );
    }

    #[test]
    fn tsv_has_no_quotes_and_the_header_rows_are_a_choice() {
        let ws = sheet();
        let labels = Labels {
            long_name: false,
            units: false,
            comments: true,
        };
        assert_eq!(
            source(&ws).write(Sep::Tab, labels),
            "\tline one line two\n0.30000000000000004\tsay \"hi\"\n\t-0\n1e300\t\n"
        );
        assert_eq!(Labels::read(&labels.write()), labels);
        assert_eq!(Labels::read(&Labels::default().write()), Labels::default());
    }

    #[test]
    fn a_name_is_safe_as_a_file_name() {
        assert_eq!(file_part("a/b:c"), "a_b_c");
        assert_eq!(file_part(".."), "sheet");
    }
}
