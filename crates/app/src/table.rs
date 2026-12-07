//! Read-only grid of a worksheet or matrix: headers and cell text.

use ordinate_model::{
    Cell, Column, ColumnData, Designation, MatrixSheet, Window, WindowId, is_missing,
};

pub struct Table {
    /// Book name and sheet name, for display; the book's window id, for matching a selection.
    pub book: String,
    pub book_id: WindowId,
    pub sheet: String,
    /// Up to three header lines per column: short name, long name, units.
    pub heads: Vec<[String; 3]>,
    pub rows: usize,
    /// A worksheet: its cells can be typed into, with an empty row after the last to add one.
    pub editable: bool,
}

/// Fixed format, no locale: seven significant digits, trailing zeros removed, exponent form
/// outside 1e-4 .. 1e9.
pub fn number(v: f64) -> String {
    if is_missing(v) {
        return "--".to_string();
    }
    if v.is_nan() {
        return "NaN".to_string();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Inf" } else { "-Inf" }.to_string();
    }
    if v == 0.0 {
        // -0.0 differs from 0 bit for bit (1/x, atan2, a copy into another program): the sign
        // stays visible.
        return if v.is_sign_negative() { "-0" } else { "0" }.to_string();
    }
    let a = v.abs();
    if (1e-4..1e9).contains(&a) {
        let digits = 6 - a.log10().floor() as i32;
        let s = format!("{:.*}", digits.clamp(0, 12) as usize, v);
        if s.contains('.') {
            return s.trim_end_matches('0').trim_end_matches('.').to_string();
        }
        s
    } else {
        let s = format!("{v:.6e}");
        match s.split_once('e') {
            Some((m, e)) => {
                let m = if m.contains('.') {
                    m.trim_end_matches('0').trim_end_matches('.')
                } else {
                    m
                };
                format!("{m}e{e}")
            }
            None => s,
        }
    }
}

/// A column header as the grid draws it: short name, long name, units.
pub fn head_label(h: &[String; 3]) -> String {
    let mut s = h[0].clone();
    if !h[1].is_empty() {
        s.push(' ');
        s.push_str(&h[1]);
    }
    if !h[2].is_empty() {
        s.push_str(" \u{b7} ");
        s.push_str(&h[2]);
    }
    s
}

fn column_len(c: &Column) -> usize {
    match &c.data {
        ColumnData::Numeric(v) => v.len(),
        ColumnData::Text(v) => v.len(),
        ColumnData::Mixed(v) => v.len(),
    }
}

fn tag(d: Designation) -> &'static str {
    match d {
        Designation::X => "(X)",
        Designation::Y => "(Y)",
        Designation::Z => "(Z)",
        Designation::XError => "(xEr)",
        Designation::YError => "(yEr)",
        Designation::Label => "(L)",
        Designation::Disregard => "(N)",
    }
}

fn matrix_table(book: &str, book_id: WindowId, m: &MatrixSheet) -> Table {
    Table {
        book: book.to_string(),
        book_id,
        sheet: m.name.clone(),
        heads: (0..m.columns)
            .map(|c| [(c + 1).to_string(), String::new(), String::new()])
            .collect(),
        rows: m.rows,
        editable: false,
    }
}

fn empty(book: &str, book_id: WindowId) -> Table {
    Table {
        book: book.to_string(),
        book_id,
        sheet: String::new(),
        heads: Vec::new(),
        rows: 0,
        editable: false,
    }
}

/// Sheet `sheet` of a workbook or matrix book (the first when out of range); `None` for
/// graphs and notes.
pub fn of_window(w: &Window, sheet: usize) -> Option<Table> {
    match w {
        Window::Workbook(b) => {
            let Some(s) = b.sheets.get(sheet).or(b.sheets.first()) else {
                return Some(empty(&b.name, b.id));
            };
            let rows = s.columns.iter().map(column_len).max().unwrap_or(0);
            Some(Table {
                book: b.name.clone(),
                book_id: b.id,
                sheet: s.name.clone(),
                heads: s
                    .columns
                    .iter()
                    .map(|c| {
                        [
                            format!("{} {}", c.name, tag(c.designation)),
                            c.long_name.clone(),
                            c.units.clone(),
                        ]
                    })
                    .collect(),
                rows,
                editable: true,
            })
        }
        Window::Matrix(m) => Some(match m.sheets.get(sheet).or(m.sheets.first()) {
            Some(s) => matrix_table(&m.name, m.id, s),
            None => empty(&m.name, m.id),
        }),
        _ => None,
    }
}

/// Index of the sheet named `name` in a workbook, 0 when there is none.
pub fn sheet_index(w: &Window, name: &str) -> usize {
    match w {
        Window::Workbook(b) => b.sheets.iter().position(|s| s.name == name),
        Window::Matrix(m) => m.sheets.iter().position(|s| s.name == name),
        _ => None,
    }
    .unwrap_or(0)
}

/// Text of one cell of the table `of_window` made for `w` and `sheet`; empty past the end of
/// a column.
pub fn cell(w: &Window, sheet: usize, col: usize, row: usize) -> String {
    shown(w, sheet, col, row).0
}

/// [`cell`], and whether the cell holds text. The grid draws by this, never by what the shown
/// string looks like: a text cell "1.5" must not pass for the number 1.5.
pub fn shown(w: &Window, sheet: usize, col: usize, row: usize) -> (String, bool) {
    let num = |x: f64| (number(x), false);
    match w {
        Window::Workbook(b) => {
            let Some(c) = b
                .sheets
                .get(sheet)
                .or(b.sheets.first())
                .and_then(|s| s.columns.get(col))
            else {
                return (String::new(), false);
            };
            match &c.data {
                ColumnData::Numeric(v) => v.get(row).map(|&x| num(x)).unwrap_or_default(),
                ColumnData::Text(v) => (v.get(row).cloned().unwrap_or_default(), true),
                ColumnData::Mixed(v) => match v.get(row) {
                    Some(Cell::Number(x)) => num(*x),
                    Some(Cell::Text(s)) => (s.clone(), true),
                    Some(Cell::Empty) => ("--".to_string(), false),
                    None => (String::new(), false),
                },
            }
        }
        Window::Matrix(m) => {
            let Some(s) = m.sheets.get(sheet).or(m.sheets.first()) else {
                return (String::new(), false);
            };
            if col >= s.columns || row >= s.rows {
                return (String::new(), false);
            }
            s.values
                .get(row * s.columns + col)
                .map(|&x| num(x))
                .unwrap_or_default()
        }
        _ => (String::new(), false),
    }
}

/// A number as copied to another program: the shortest text that reads back as the same
/// double, no locale, exponent form outside 1e-5 .. 1e16. Origin's missing value is an empty
/// cell.
pub fn exact(v: f64) -> String {
    if is_missing(v) {
        return String::new();
    }
    if v.is_nan() {
        return "NaN".to_string();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Inf" } else { "-Inf" }.to_string();
    }
    let a = v.abs();
    if a == 0.0 || (1e-5..1e16).contains(&a) {
        format!("{v}")
    } else {
        format!("{v:e}")
    }
}

/// Text in a tab-separated cell: tabs and line breaks become spaces.
fn tsv_text(s: &str) -> String {
    s.chars()
        .map(|c| {
            if matches!(c, '\t' | '\n' | '\r') {
                ' '
            } else {
                c
            }
        })
        .collect()
}

/// One cell as copied: numbers [`exact`], text as it is.
pub fn cell_exact(w: &Window, sheet: usize, col: usize, row: usize) -> String {
    match w {
        Window::Workbook(b) => {
            let Some(c) = b
                .sheets
                .get(sheet)
                .or(b.sheets.first())
                .and_then(|s| s.columns.get(col))
            else {
                return String::new();
            };
            match &c.data {
                ColumnData::Numeric(v) => v.get(row).map(|&x| exact(x)).unwrap_or_default(),
                ColumnData::Text(v) => v.get(row).map(|t| tsv_text(t)).unwrap_or_default(),
                ColumnData::Mixed(v) => match v.get(row) {
                    Some(Cell::Number(x)) => exact(*x),
                    Some(Cell::Text(t)) => tsv_text(t),
                    Some(Cell::Empty) | None => String::new(),
                },
            }
        }
        Window::Matrix(m) => {
            let Some(s) = m.sheets.get(sheet).or(m.sheets.first()) else {
                return String::new();
            };
            if col >= s.columns || row >= s.rows {
                return String::new();
            }
            s.values
                .get(row * s.columns + col)
                .map(|&x| exact(x))
                .unwrap_or_default()
        }
        _ => String::new(),
    }
}

/// Rows `rows` of sheet `sheet` as tab-separated values, every column, one line each.
pub fn tsv(w: &Window, sheet: usize, rows: impl IntoIterator<Item = usize>) -> String {
    let cols = of_window(w, sheet).map_or(0, |t| t.heads.len());
    let mut out = String::new();
    for r in rows {
        let line: Vec<String> = (0..cols).map(|c| cell_exact(w, sheet, c, r)).collect();
        out.push_str(&line.join("\t"));
        out.push('\n');
    }
    out
}

/// Cells `rows` x `cols` of sheet `sheet` as tab-separated values, one line per row, the same
/// text [`cell_exact`] gives per cell. Written straight into one string, a large block in row
/// chunks on several threads (10^6 x 20 cells: 2.2 s cell by cell before).
pub fn tsv_block(
    w: &Window,
    sheet: usize,
    rows: std::ops::Range<usize>,
    cols: std::ops::Range<usize>,
) -> String {
    let Window::Workbook(b) = w else {
        let mut out = String::new();
        for r in rows {
            let line: Vec<String> = cols.clone().map(|c| cell_exact(w, sheet, c, r)).collect();
            out.push_str(&line.join("\t"));
            out.push('\n');
        }
        return out;
    };
    let columns: Vec<Option<&ColumnData>> = {
        let s = b.sheets.get(sheet).or(b.sheets.first());
        cols.clone()
            .map(|c| s.and_then(|s| s.columns.get(c)).map(|c| &c.data))
            .collect()
    };
    let write_rows = |rows: std::ops::Range<usize>| {
        let mut out = String::with_capacity(rows.len() * columns.len() * 12);
        for r in rows {
            for (k, d) in columns.iter().enumerate() {
                if k > 0 {
                    out.push('\t');
                }
                if let Some(d) = d {
                    push_exact(&mut out, d, r);
                }
            }
            out.push('\n');
        }
        out
    };
    // Rounds of one chunk of rows per thread, each round appended to the text and dropped
    // before the next: the text is held about once, plus a round.
    const CHUNK: usize = 20_000;
    let threads = std::thread::available_parallelism().map_or(1, |t| t.get());
    if threads == 1 || rows.len() <= CHUNK {
        return write_rows(rows);
    }
    let starts: Vec<usize> = rows.clone().step_by(CHUNK).collect();
    let mut out = String::new();
    for round in starts.chunks(threads) {
        let parts: Vec<String> = std::thread::scope(|sc| {
            let handles: Vec<_> = round
                .iter()
                .map(|&a| {
                    let z = (a + CHUNK).min(rows.end);
                    let f = &write_rows;
                    sc.spawn(move || f(a..z))
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or_default())
                .collect()
        });
        for p in parts {
            out.push_str(&p);
        }
    }
    out
}

/// Appends cell `r` of a column as [`cell_exact`] writes it.
fn push_exact(out: &mut String, d: &ColumnData, r: usize) {
    use std::fmt::Write as _;
    let num = |out: &mut String, v: f64| {
        if is_missing(v) {
        } else if v.is_nan() {
            out.push_str("NaN");
        } else if v.is_infinite() {
            out.push_str(if v > 0.0 { "Inf" } else { "-Inf" });
        } else {
            let a = v.abs();
            let _ = if a == 0.0 || (1e-5..1e16).contains(&a) {
                write!(out, "{v}")
            } else {
                write!(out, "{v:e}")
            };
        }
    };
    match d {
        ColumnData::Numeric(v) => {
            if let Some(&x) = v.get(r) {
                num(out, x);
            }
        }
        ColumnData::Text(v) => {
            if let Some(t) = v.get(r) {
                out.push_str(&tsv_text(t));
            }
        }
        ColumnData::Mixed(v) => match v.get(r) {
            Some(Cell::Number(x)) => num(out, *x),
            Some(Cell::Text(t)) => out.push_str(&tsv_text(t)),
            Some(Cell::Empty) | None => {}
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copied_numbers_read_back_exactly_without_locale() {
        for v in [
            0.1 + 0.2,
            1.0 / 3.0,
            123456.789,
            -2.5e-12,
            6.02214076e23,
            1e15,
            1e16,
        ] {
            assert_eq!(exact(v).parse::<f64>().unwrap(), v, "{v}");
        }
        assert_eq!(exact(0.1 + 0.2), "0.30000000000000004");
        assert_eq!(exact(1500.0), "1500");
        assert_eq!(exact(-2.5e-12), "-2.5e-12");
        assert_eq!(exact(ordinate_model::MISSING), "");
        assert!(!exact(1234.5).contains(','));
    }

    #[test]
    fn rows_copy_as_tab_separated_lines() {
        use ordinate_model::{Workbook, Worksheet};
        let col = |name: &str, data| Column {
            name: name.into(),
            data,
            ..Column::default()
        };
        let w = Window::Workbook(Workbook {
            name: "Book1".into(),
            sheets: vec![Worksheet {
                name: "Sheet1".into(),
                columns: vec![
                    col("A", ColumnData::Numeric(vec![1.0, 0.1 + 0.2, 3.0])),
                    col("B", ColumnData::Text(vec!["a\tb".into(), "c".into()])),
                ],
            }],
            ..Workbook::default()
        });
        assert_eq!(tsv(&w, 0, [1, 2]), "0.30000000000000004\tc\n3\t\n");
        assert_eq!(tsv(&w, 0, [0]), "1\ta b\n");
    }

    #[test]
    fn a_block_copies_as_cell_by_cell() {
        use ordinate_model::{Workbook, Worksheet};
        let n = 50_000;
        let col = |name: &str, data| Column {
            name: name.into(),
            data,
            ..Column::default()
        };
        let w = Window::Workbook(Workbook {
            name: "Book1".into(),
            sheets: vec![Worksheet {
                name: "Sheet1".into(),
                columns: vec![
                    col(
                        "A",
                        ColumnData::Numeric(
                            (0..n)
                                .map(|i| match i % 5 {
                                    0 => ordinate_model::MISSING,
                                    1 => -0.0,
                                    2 => 1e-9 * i as f64,
                                    _ => i as f64 / 7.0,
                                })
                                .collect(),
                        ),
                    ),
                    col(
                        "B",
                        ColumnData::Mixed(
                            (0..n)
                                .map(|i| match i % 3 {
                                    0 => Cell::Empty,
                                    1 => Cell::Text(format!("t\t{i}")),
                                    _ => Cell::Number(f64::NAN),
                                })
                                .collect(),
                        ),
                    ),
                ],
            }],
            ..Workbook::default()
        });
        let slow: String = (3..n + 2)
            .map(|r| {
                let l: Vec<String> = (0..3).map(|c| cell_exact(&w, 0, c, r)).collect();
                l.join("\t") + "\n"
            })
            .collect();
        assert_eq!(tsv_block(&w, 0, 3..n + 2, 0..3), slow);
    }

    #[test]
    fn numbers_are_fixed_format() {
        assert_eq!(number(ordinate_model::MISSING), "--");
        assert_eq!(number(0.0), "0");
        assert_eq!(number(-0.0), "-0");
        assert_eq!(number(1.5), "1.5");
        assert_eq!(number(100.0), "100");
        assert_eq!(number(0.1 + 0.2), "0.3");
        assert_eq!(number(123456.789), "123456.8");
        assert_eq!(number(1.0e-7), "1e-7");
        assert_eq!(number(-2.5e12), "-2.5e12");
    }
}
