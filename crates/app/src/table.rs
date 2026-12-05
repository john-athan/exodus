//! Read-only grid of a worksheet or matrix: headers and cell text.

use ordinate_model::{Cell, Column, ColumnData, Designation, MatrixSheet, Window, is_missing};

pub struct Table {
    /// Window and sheet shown, for the caption.
    pub caption: String,
    /// Up to three header lines per column: short name, long name, units.
    pub heads: Vec<[String; 3]>,
    pub rows: usize,
    pub right_align: bool,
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
        return "0".to_string();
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

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

fn matrix_table(book: &str, m: &MatrixSheet, sheets: usize) -> Table {
    Table {
        caption: format!(
            "{book} / {} ({sheets} sheet{}), matrix {} rows x {} columns",
            m.name,
            plural(sheets),
            m.rows,
            m.columns
        ),
        heads: (0..m.columns)
            .map(|c| [(c + 1).to_string(), String::new(), String::new()])
            .collect(),
        rows: m.rows,
        right_align: true,
    }
}

/// The first sheet of a workbook or matrix book; `None` for graphs and notes.
pub fn of_window(w: &Window) -> Option<Table> {
    match w {
        Window::Workbook(b) => {
            let Some(s) = b.sheets.first() else {
                return Some(Table {
                    caption: format!("{}: no sheets", b.name),
                    heads: Vec::new(),
                    rows: 0,
                    right_align: false,
                });
            };
            let rows = s.columns.iter().map(column_len).max().unwrap_or(0);
            Some(Table {
                caption: format!(
                    "{} / {} ({} sheet{}), {rows} rows x {} columns",
                    b.name,
                    s.name,
                    b.sheets.len(),
                    plural(b.sheets.len()),
                    s.columns.len()
                ),
                heads: s
                    .columns
                    .iter()
                    .map(|c| {
                        [
                            format!("{}{}", c.name, tag(c.designation)),
                            c.long_name.clone(),
                            c.units.clone(),
                        ]
                    })
                    .collect(),
                rows,
                right_align: false,
            })
        }
        Window::Matrix(m) => Some(match m.sheets.first() {
            Some(s) => matrix_table(&m.name, s, m.sheets.len()),
            None => Table {
                caption: format!("{}: no sheets", m.name),
                heads: Vec::new(),
                rows: 0,
                right_align: true,
            },
        }),
        _ => None,
    }
}

/// Text of one cell of the table `of_window` made for `w`; empty past the end of a column.
pub fn cell(w: &Window, col: usize, row: usize) -> String {
    match w {
        Window::Workbook(b) => {
            let Some(c) = b.sheets.first().and_then(|s| s.columns.get(col)) else {
                return String::new();
            };
            match &c.data {
                ColumnData::Numeric(v) => v.get(row).map(|&x| number(x)).unwrap_or_default(),
                ColumnData::Text(v) => v.get(row).cloned().unwrap_or_default(),
                ColumnData::Mixed(v) => match v.get(row) {
                    Some(Cell::Number(x)) => number(*x),
                    Some(Cell::Text(s)) => s.clone(),
                    Some(Cell::Empty) => "--".to_string(),
                    None => String::new(),
                },
            }
        }
        Window::Matrix(m) => {
            let Some(s) = m.sheets.first() else {
                return String::new();
            };
            if col >= s.columns || row >= s.rows {
                return String::new();
            }
            s.values
                .get(row * s.columns + col)
                .map(|&x| number(x))
                .unwrap_or_default()
        }
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_fixed_format() {
        assert_eq!(number(ordinate_model::MISSING), "--");
        assert_eq!(number(0.0), "0");
        assert_eq!(number(1.5), "1.5");
        assert_eq!(number(100.0), "100");
        assert_eq!(number(0.1 + 0.2), "0.3");
        assert_eq!(number(123456.789), "123456.8");
        assert_eq!(number(1.0e-7), "1e-7");
        assert_eq!(number(-2.5e12), "-2.5e12");
    }
}
