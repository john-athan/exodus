//! Data import: delimited text (CSV, TSV, TXT) and Excel workbooks (`.xlsx`) into worksheets.
//!
//! What a text file is (encoding, delimiter, decimal separator, header lines, the type of each
//! column) is guessed from its first lines; every guess can be set by the caller
//! ([`Settings`]), and [`Resolved`] says what was used. A [`Limit`] bounds what is read: a
//! preview reads the head of the file, an import all of it, streaming, up to the sheet's own
//! limits. Nothing here draws or asks: the application shows [`Loaded`] and builds worksheets
//! from it with [`Table::worksheet`].
//!
//! Zero dependencies: the compound file reader is `cfb.rs`, the zip reader is `zip.rs`, inflating is `exodus_opj::inflate_raw`.

pub mod cfb;
pub mod lines;
pub mod text;
pub mod value;
pub mod xls;
pub mod xlsx;
pub mod xml;
pub mod zip;

use exodus_model::{Cell, Column, ColumnData, Designation, MISSING, Worksheet, is_missing};
use std::io::Read;
use std::path::Path;

/// Most cells (rows times columns) one imported sheet holds.
pub const MAX_CELLS: usize = 32_000_000;
/// Most text kept from one file.
pub const MAX_TEXT_BYTES: usize = 256 << 20;
/// The largest `.xlsx` or `.xls` read, as a file.
pub const MAX_XLSX_BYTES: u64 = 512 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
    Latin1,
}

impl Encoding {
    pub const ALL: [Encoding; 4] = [
        Encoding::Utf8,
        Encoding::Utf16Le,
        Encoding::Utf16Be,
        Encoding::Latin1,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf16Le => "UTF-16 LE",
            Encoding::Utf16Be => "UTF-16 BE",
            Encoding::Latin1 => "Latin-1",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Delimiter {
    Comma,
    Tab,
    Semicolon,
    Whitespace,
}

impl Delimiter {
    pub const ALL: [Delimiter; 4] = [
        Delimiter::Comma,
        Delimiter::Tab,
        Delimiter::Semicolon,
        Delimiter::Whitespace,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Delimiter::Comma => "Comma",
            Delimiter::Tab => "Tab",
            Delimiter::Semicolon => "Semicolon",
            Delimiter::Whitespace => "Whitespace",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decimal {
    Point,
    Comma,
}

/// What a header line is: Origin's rows above the data are the long name, the units and the
/// comments of each column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderRole {
    LongName,
    Units,
    Comments,
    Skip,
}

impl HeaderRole {
    pub fn label(self) -> &'static str {
        match self {
            HeaderRole::LongName => "Long name",
            HeaderRole::Units => "Units",
            HeaderRole::Comments => "Comments",
            HeaderRole::Skip => "Skipped",
        }
    }

    /// The next role when a person clicks the line's role.
    pub fn next(self) -> HeaderRole {
        match self {
            HeaderRole::LongName => HeaderRole::Units,
            HeaderRole::Units => HeaderRole::Comments,
            HeaderRole::Comments => HeaderRole::Skip,
            HeaderRole::Skip => HeaderRole::LongName,
        }
    }
}

/// The kind of a column: numbers, text or dates (as Origin's day numbers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColType {
    Numeric,
    Text,
    Date,
}

impl ColType {
    pub fn label(self) -> &'static str {
        match self {
            ColType::Numeric => "Numeric",
            ColType::Text => "Text",
            ColType::Date => "Date",
        }
    }

    /// The next override when a person clicks a column's type: the type after the one shown.
    pub fn cycle(shown: ColType) -> ColType {
        match shown {
            ColType::Numeric => ColType::Text,
            ColType::Text => ColType::Date,
            ColType::Date => ColType::Numeric,
        }
    }
}

/// What the caller sets; a field left `None` is guessed for each file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    pub encoding: Option<Encoding>,
    pub delimiter: Option<Delimiter>,
    pub decimal: Option<Decimal>,
    pub header_lines: Option<usize>,
    /// The role of each header line from the first; lines past its end take the default.
    pub roles: Option<Vec<HeaderRole>>,
    /// Lines starting with `#` are comments and skipped.
    pub skip_comments: Option<bool>,
    /// Per column, by index: a type that overrides the guess.
    pub types: Vec<Option<ColType>>,
}

/// What a file was read as: the caller's settings over the guesses.
#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub encoding: Encoding,
    pub delimiter: Delimiter,
    pub decimal: Decimal,
    pub header_lines: usize,
    pub roles: Vec<HeaderRole>,
    pub skip_comments: bool,
    pub encoding_auto: bool,
    pub delimiter_auto: bool,
    pub decimal_auto: bool,
    pub header_auto: bool,
}

/// How much of a file is read.
#[derive(Clone, Copy, Debug)]
pub struct Limit {
    /// Data rows.
    pub rows: usize,
    /// Bytes of the file.
    pub bytes: u64,
    /// Cells, rows times columns.
    pub cells: usize,
}

impl Limit {
    pub const FULL: Limit = Limit {
        rows: usize::MAX,
        bytes: u64::MAX,
        cells: MAX_CELLS,
    };
    pub const PREVIEW: Limit = Limit {
        rows: 2000,
        bytes: 2 << 20,
        cells: 400_000,
    };
}

#[derive(Clone, Debug)]
pub struct TableColumn {
    pub ty: ColType,
    /// Numbers with some text among them (Text & Numeric).
    pub mixed: bool,
    /// The type is the guess, not the caller's choice.
    pub auto: bool,
    pub data: ColumnData,
}

/// One cell as the preview shows it.
#[derive(Clone, Debug, PartialEq)]
pub enum Shown<'a> {
    Empty,
    Missing,
    Number(f64),
    Date(f64),
    Text(&'a str),
}

/// A sheet of values read from a file, with its header lines.
#[derive(Clone, Debug)]
pub struct Table {
    /// How a text file was read; `None` for a workbook.
    pub resolved: Option<Resolved>,
    /// The header lines as text, each as wide as the table.
    pub header: Vec<Vec<String>>,
    pub columns: Vec<TableColumn>,
    pub rows: usize,
    /// A limit stopped the read.
    pub truncated: bool,
    /// What the person should know: rows padded, values left empty, formulas, a cut.
    pub problems: Vec<String>,
}

/// Origin's column names: A to Z, AA, AB, and on.
pub fn column_name(mut i: usize) -> String {
    let mut s = Vec::new();
    loop {
        s.push(b'A' + (i % 26) as u8);
        if i < 26 {
            break;
        }
        i = i / 26 - 1;
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

impl Table {
    /// The cell at `row` of column `col` as the sheet will hold it.
    pub fn shown(&self, row: usize, col: usize) -> Shown<'_> {
        let Some(c) = self.columns.get(col) else {
            return Shown::Empty;
        };
        match &c.data {
            ColumnData::Numeric(v) => match v.get(row) {
                Some(&x) if is_missing(x) => Shown::Missing,
                Some(&x) if c.ty == ColType::Date => Shown::Date(x),
                Some(&x) => Shown::Number(x),
                None => Shown::Empty,
            },
            ColumnData::Text(v) => match v.get(row) {
                Some(s) if s.is_empty() => Shown::Empty,
                Some(s) => Shown::Text(s),
                None => Shown::Empty,
            },
            ColumnData::Mixed(v) => match v.get(row) {
                Some(Cell::Number(x)) if is_missing(*x) => Shown::Missing,
                Some(Cell::Number(x)) => Shown::Number(*x),
                Some(Cell::Text(s)) => Shown::Text(s),
                _ => Shown::Empty,
            },
        }
    }

    /// What the header lines give column `col`: long name, units, comments.
    pub fn labels(&self, roles: &[HeaderRole], col: usize) -> (String, String, String) {
        let (mut long, mut units, mut comments) = (String::new(), String::new(), String::new());
        for (line, role) in self.header.iter().zip(roles) {
            let t = line.get(col).map_or("", |s| s.trim());
            let slot = match role {
                HeaderRole::LongName => &mut long,
                HeaderRole::Units => &mut units,
                HeaderRole::Comments => &mut comments,
                HeaderRole::Skip => continue,
            };
            if slot.is_empty() {
                *slot = t.to_string();
            }
        }
        (long, units, comments)
    }

    /// The header roles in force: the file's, or the defaults for a workbook.
    pub fn roles(&self) -> Vec<HeaderRole> {
        match &self.resolved {
            Some(r) => r.roles.clone(),
            None => text::default_roles(self.header.len()),
        }
    }

    /// The worksheet this table becomes, and the names of its date columns. The first of
    /// several columns is X, as Origin makes it; the rest are Y.
    pub fn worksheet(&self, name: &str, roles: &[HeaderRole]) -> (Worksheet, Vec<String>) {
        let mut dates = Vec::new();
        let many = self.columns.len() > 1;
        let columns = self
            .columns
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let (long_name, units, comments) = self.labels(roles, i);
                if c.ty == ColType::Date {
                    dates.push(column_name(i));
                }
                Column {
                    name: column_name(i),
                    long_name,
                    units,
                    comments,
                    designation: if i == 0 && many {
                        Designation::X
                    } else {
                        Designation::Y
                    },
                    data: c.data.clone(),
                    ..Column::default()
                }
            })
            .collect();
        (
            Worksheet {
                name: name.to_string(),
                columns,
            },
            dates,
        )
    }
}

/// What a file holds: one table for a text file, one per sheet for a workbook.
#[derive(Debug)]
pub struct Loaded {
    pub tables: Vec<(String, Table)>,
    /// What applies to the whole file.
    pub notes: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Workbook,
}

/// Extensions the importer takes, lower case.
pub const EXTENSIONS: [&str; 8] = ["csv", "tsv", "txt", "dat", "tab", "xlsx", "xlsm", "xls"];

/// What kind of file `path` is by its extension, or `None` when it is not one to import.
pub fn kind_of(path: &Path) -> Option<Kind> {
    let ext = path.extension()?.to_string_lossy().to_lowercase();
    match ext.as_str() {
        "xlsx" | "xlsm" | "xls" => Some(Kind::Workbook),
        e if EXTENSIONS.contains(&e) => Some(Kind::Text),
        _ => None,
    }
}

/// The first bytes of a file, for telling what it is by content.
fn head(path: &Path) -> Vec<u8> {
    let mut b = Vec::new();
    if let Ok(f) = std::fs::File::open(path) {
        let _ = f.take(512).read_to_end(&mut b);
    }
    b
}

/// Reads `path` under `settings`, at most `limit`. A compound file (old `.xls`) is read as a
/// workbook whatever its extension; a `.xls` that is plain text is read as text.
pub fn load(path: &Path, settings: &Settings, limit: Limit) -> Result<Loaded, String> {
    let kind = kind_of(path);
    if kind.is_none() {
        return Err("exodus imports .csv, .tsv, .txt, .dat, .xls and .xlsx files".into());
    }
    let h = head(path);
    let is_xls_ext = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("xls"));
    let binary = h.starts_with(&cfb::MAGIC) || h.starts_with(b"PK");
    if kind == Some(Kind::Workbook) && is_xls_ext && !binary {
        // Excel's "web page" and text exports carry the extension too.
        let t = String::from_utf8_lossy(&h);
        if t.trim_start().starts_with('<') {
            return Err(
                "this .xls file is a web page (HTML or XML), not an Excel workbook: open it in Excel and save it as .xlsx"
                    .into(),
            );
        }
    }
    let as_workbook =
        h.starts_with(&cfb::MAGIC) || (kind == Some(Kind::Workbook) && (!is_xls_ext || binary));
    if as_workbook {
        return load_workbook(path, settings, limit);
    }
    let p = path.to_path_buf();
    let open = move || Ok(Box::new(std::fs::File::open(&p)?) as Box<dyn Read>);
    let t = text::read(&open, settings, limit)?;
    let name = path.file_stem().map_or_else(
        || "Sheet1".to_string(),
        |s| s.to_string_lossy().into_owned(),
    );
    Ok(Loaded {
        tables: vec![(name, t)],
        notes: Vec::new(),
    })
}

/// Reads delimited text from a source that can be opened again (tests, in-memory files).
pub fn load_text(
    open: text::Opener<'_>,
    settings: &Settings,
    limit: Limit,
) -> Result<Table, String> {
    text::read(open, settings, limit)
}

fn load_workbook(path: &Path, settings: &Settings, limit: Limit) -> Result<Loaded, String> {
    let len = std::fs::metadata(path)
        .map_err(|e| format!("cannot read the file: {e}"))?
        .len();
    if len > MAX_XLSX_BYTES {
        return Err(format!(
            "the workbook is {} MiB, more than the {} MiB read",
            len >> 20,
            MAX_XLSX_BYTES >> 20
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read the file: {e}"))?;
    load_workbook_bytes(&bytes, settings, limit)
}

/// [`load`] for the bytes of a workbook.
pub fn load_workbook_bytes(
    bytes: &[u8],
    settings: &Settings,
    limit: Limit,
) -> Result<Loaded, String> {
    let rows = limit.rows.saturating_add(8);
    let book = if bytes.starts_with(&cfb::MAGIC) {
        xls::read(bytes, rows)?
    } else {
        xlsx::read(bytes, rows)?
    };
    let tables = book
        .sheets
        .iter()
        .map(|s| (s.name.clone(), sheet_table(s, settings, limit)))
        .collect();
    Ok(Loaded {
        tables,
        notes: book.notes,
    })
}

fn xcell_text(c: &xlsx::XCell) -> String {
    match c {
        xlsx::XCell::Empty => String::new(),
        xlsx::XCell::Num(x) => format!("{x}"),
        xlsx::XCell::Date(x) => value::format_day(*x).unwrap_or_else(|| format!("{x}")),
        xlsx::XCell::Text(s) => s.clone(),
    }
}

/// The number of header lines of a workbook sheet: the leading rows with text only, up to
/// three, when a row with a number or date follows; a sheet of text only has one.
fn sheet_header_lines(s: &xlsx::XSheet) -> usize {
    let text_only = |r: usize| {
        let mut any = false;
        for c in &s.cols {
            match c.get(r) {
                Some(xlsx::XCell::Text(_)) => any = true,
                Some(xlsx::XCell::Num(_) | xlsx::XCell::Date(_)) => return false,
                _ => {}
            }
        }
        any
    };
    let n = (0..s.rows.min(4)).take_while(|&r| text_only(r)).count();
    if n >= s.rows {
        return usize::from(s.rows >= 2);
    }
    n.min(3)
}

fn sheet_table(s: &xlsx::XSheet, settings: &Settings, limit: Limit) -> Table {
    use xlsx::XCell;
    let h = settings
        .header_lines
        .unwrap_or_else(|| sheet_header_lines(s))
        .min(s.rows);
    let ncols = s.cols.len();
    let header: Vec<Vec<String>> = (0..h)
        .map(|r| {
            (0..ncols)
                .map(|c| s.cols[c].get(r).map(xcell_text).unwrap_or_default())
                .collect()
        })
        .collect();
    let mut roles = text::default_roles(h);
    if let Some(given) = &settings.roles {
        for (r, g) in roles.iter_mut().zip(given) {
            *r = *g;
        }
    }
    let rows = (s.rows - h).min(limit.rows);
    let mut problems = s.notes.clone();
    let mut failed = vec![0usize; ncols];
    let columns: Vec<TableColumn> = (0..ncols)
        .map(|c| {
            let cells = &s.cols[c][h.min(s.cols[c].len())..(h + rows).min(s.cols[c].len())];
            let (mut num, mut date, mut txt) = (0usize, 0usize, 0usize);
            for x in cells {
                match x {
                    XCell::Num(_) => num += 1,
                    XCell::Date(_) => date += 1,
                    XCell::Text(_) => txt += 1,
                    XCell::Empty => {}
                }
            }
            let forced = settings.types.get(c).copied().flatten();
            let n = num + date + txt;
            let (ty, mixed) = match forced {
                Some(t) => (t, false),
                None if n == 0 || txt == 0 && date == 0 => (ColType::Numeric, false),
                None if txt == 0 && num == 0 => (ColType::Date, false),
                None if txt == 0 => (ColType::Numeric, false),
                None if num + date < n && (num + date) * 10 >= n * 9 => (ColType::Numeric, true),
                None => (ColType::Text, false),
            };
            let pad = |k: usize| rows.saturating_sub(k);
            let data = match (ty, mixed) {
                (ColType::Text, _) => ColumnData::Text(
                    cells
                        .iter()
                        .map(xcell_text)
                        .chain(std::iter::repeat_n(String::new(), pad(cells.len())))
                        .collect(),
                ),
                (_, true) => ColumnData::Mixed(
                    cells
                        .iter()
                        .map(|x| match x {
                            XCell::Num(v) | XCell::Date(v) => Cell::Number(*v),
                            XCell::Text(t) => Cell::Text(t.clone()),
                            XCell::Empty => Cell::Empty,
                        })
                        .chain(std::iter::repeat_n(Cell::Empty, pad(cells.len())))
                        .collect(),
                ),
                (t, _) => ColumnData::Numeric(
                    cells
                        .iter()
                        .map(|x| match x {
                            XCell::Num(v) | XCell::Date(v) => *v,
                            XCell::Text(s) => {
                                let parsed = if t == ColType::Date {
                                    value::parse_date_token(s).and_then(|d| {
                                        value::resolve_date(&d, value::DateOrder::MonthFirst)
                                    })
                                } else {
                                    value::parse_number(s, Decimal::Point)
                                };
                                if parsed.is_none() && !value::is_missing_token(s) {
                                    failed[c] += 1;
                                }
                                parsed.unwrap_or(MISSING)
                            }
                            XCell::Empty => MISSING,
                        })
                        .chain(std::iter::repeat_n(MISSING, pad(cells.len())))
                        .collect(),
                ),
            };
            TableColumn {
                ty,
                mixed,
                auto: forced.is_none(),
                data,
            }
        })
        .collect();
    for (i, n) in failed.iter().enumerate() {
        if *n > 0 {
            problems.push(format!(
                "column {}: {n} values are not {} and were left empty",
                column_name(i),
                if columns[i].ty == ColType::Date {
                    "dates"
                } else {
                    "numbers"
                }
            ));
        }
    }
    Table {
        resolved: None,
        header,
        columns,
        rows,
        truncated: s.truncated || s.rows - h > rows,
        problems,
    }
}

/// A name for a sheet from a file name: no control characters, at most 31 characters, never
/// empty.
pub fn sheet_name_of(stem: &str) -> String {
    let s: String = stem
        .chars()
        .filter(|c| !c.is_control())
        .take(31)
        .collect::<String>()
        .trim()
        .to_string();
    if s.is_empty() {
        "Sheet1".to_string()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_names_run_on_past_z() {
        assert_eq!(column_name(0), "A");
        assert_eq!(column_name(25), "Z");
        assert_eq!(column_name(26), "AA");
        assert_eq!(column_name(701), "ZZ");
        assert_eq!(column_name(702), "AAA");
    }

    #[test]
    fn a_workbook_becomes_tables_with_header_lines_and_types() {
        let rows = r#"
<row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c><c r="C1" t="s"><v>2</v></c></row>
<row r="2"><c r="A2" t="s"><v>3</v></c><c r="B2" t="s"><v>4</v></c></row>
<row r="3"><c r="A3"><v>1</v></c><c r="B3"><v>2.5</v></c><c r="C3" s="1"><v>45000</v></c></row>
<row r="4"><c r="A4"><v>2</v></c><c r="B4" t="s"><v>5</v></c><c r="C4" s="1"><v>45001.5</v></c></row>"#;
        let b = xlsx::build(
            &[("Run", rows)],
            &["time", "force", "when", "s", "N", "n.d."],
        );
        let l = load_workbook_bytes(&b, &Settings::default(), Limit::FULL).unwrap();
        let (name, t) = &l.tables[0];
        assert_eq!(name, "Run");
        assert_eq!(t.header, [["time", "force", "when"], ["s", "N", ""]]);
        assert_eq!(t.rows, 2);
        assert_eq!(t.columns[0].ty, ColType::Numeric);
        // One word among two cells is not 90 % numbers.
        assert_eq!(t.columns[1].ty, ColType::Text);
        assert_eq!(t.columns[2].ty, ColType::Date);
        assert_eq!(t.shown(0, 0), Shown::Number(1.0));
        assert_eq!(t.shown(1, 1), Shown::Text("n.d."));
        let (ws, dates) = t.worksheet("Run", &t.roles());
        assert_eq!(dates, ["C"]);
        assert_eq!(ws.columns[0].long_name, "time");
        assert_eq!(ws.columns[0].units, "s");
        assert_eq!(ws.columns[0].designation, Designation::X);
        assert_eq!(ws.columns[1].designation, Designation::Y);
    }

    #[test]
    fn extensions_decide_the_kind() {
        assert_eq!(kind_of(Path::new("a.CSV")), Some(Kind::Text));
        assert_eq!(kind_of(Path::new("a.xlsx")), Some(Kind::Workbook));
        assert_eq!(kind_of(Path::new("a.opj")), None);
        assert_eq!(sheet_name_of("  "), "Sheet1");
        assert_eq!(sheet_name_of(&"x".repeat(50)).len(), 31);
    }
}
