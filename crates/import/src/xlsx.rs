//! Excel workbooks (`.xlsx`, SpreadsheetML in a zip): sheets, shared and inline strings, numbers,
//! booleans and dates (by the number format of the cell's style). A formula cell gives its last
//! calculated value and is counted, so the person is told; macros, charts, pictures, pivot
//! tables and styles other than the number format are not read.

use crate::value::day_number;
use crate::xml::{Reader, Tok, attr};
use crate::zip::Zip;
use std::collections::HashMap;

/// The most one part of the archive may expand to.
const MAX_PART: usize = 512 << 20;
/// The most shared strings, and the most text they may hold.
const MAX_STRINGS: usize = 8_000_000;
const MAX_STRING_BYTES: usize = 256 << 20;
const MAX_COLS: usize = crate::text::MAX_COLS;

#[derive(Clone, Debug, PartialEq)]
pub enum XCell {
    Empty,
    Num(f64),
    /// Origin's day number.
    Date(f64),
    Text(String),
}

#[derive(Debug)]
pub struct XSheet {
    pub name: String,
    /// Cells by column, then row; every column is as long as the last row that holds a cell.
    pub cols: Vec<Vec<XCell>>,
    pub rows: usize,
    /// Stopped at a row or cell limit.
    pub truncated: bool,
    pub notes: Vec<String>,
}

#[derive(Debug)]
pub struct XBook {
    pub sheets: Vec<XSheet>,
    pub notes: Vec<String>,
}

fn text_of(zip: &Zip<'_>, name: &str) -> Result<Option<String>, String> {
    let Some(e) = zip.find(name) else {
        return Ok(None);
    };
    let b = zip.read(e, MAX_PART)?;
    String::from_utf8(b)
        .map(Some)
        .map_err(|_| format!("{name} is not UTF-8 text"))
}

/// Column letters to an index (`A` is 0, `AA` is 26), and the row of a reference `B12` (from 0).
fn cell_ref(r: &str) -> Option<(usize, Option<usize>)> {
    let split = r.find(|c: char| c.is_ascii_digit()).unwrap_or(r.len());
    let (letters, digits) = r.split_at(split);
    if letters.is_empty() || letters.len() > 3 || !letters.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    let col = letters
        .bytes()
        .fold(0usize, |a, b| a * 26 + usize::from(b - b'A') + 1)
        - 1;
    let row = if digits.is_empty() {
        None
    } else {
        Some(digits.parse::<usize>().ok()?.checked_sub(1)?)
    };
    Some((col, row))
}

/// Whether a number format shows a date or a time (built in, or a code with date or time
/// letters outside quotes, brackets and escapes).
pub(crate) fn date_format(id: u32, code: Option<&str>) -> bool {
    if matches!(id, 14..=22 | 27..=36 | 45..=47 | 50..=58) {
        return true;
    }
    let Some(code) = code else { return false };
    let mut in_quote = false;
    let mut in_bracket = false;
    let mut esc = false;
    for c in code.chars() {
        if esc {
            esc = false;
            continue;
        }
        match c {
            '\\' | '_' | '*' if !in_quote => esc = true,
            '"' => in_quote = !in_quote,
            '[' if !in_quote => in_bracket = true,
            ']' if !in_quote => in_bracket = false,
            'y' | 'Y' | 'd' | 'D' | 'h' | 'H' | 's' | 'S' | 'm' | 'M'
                if !in_quote && !in_bracket =>
            {
                return true;
            }
            _ => {}
        }
    }
    false
}

fn shared_strings(xml: &str) -> Result<Vec<String>, String> {
    let mut r = Reader::new(xml);
    let mut out = Vec::new();
    let (mut cur, mut in_t, mut in_ph, mut bytes) = (String::new(), false, 0usize, 0usize);
    while let Some(t) = r.next()? {
        match t {
            Tok::Open {
                name: "si", empty, ..
            } => {
                cur.clear();
                if empty {
                    out.push(String::new());
                }
            }
            Tok::Open { name: "rPh", .. } => in_ph += 1,
            Tok::Close("rPh") => in_ph = in_ph.saturating_sub(1),
            Tok::Open {
                name: "t",
                empty: false,
                ..
            } => in_t = true,
            Tok::Close("t") => in_t = false,
            Tok::Text(s) if in_t && in_ph == 0 => {
                bytes += s.len();
                if bytes > MAX_STRING_BYTES {
                    return Err(format!(
                        "the shared strings hold more than {} MiB of text",
                        MAX_STRING_BYTES >> 20
                    ));
                }
                cur.push_str(&s);
            }
            Tok::Close("si") => {
                if out.len() >= MAX_STRINGS {
                    return Err(format!(
                        "the workbook has more than {MAX_STRINGS} shared strings"
                    ));
                }
                out.push(std::mem::take(&mut cur));
            }
            _ => {}
        }
    }
    Ok(out)
}

/// Per cell style (index into `cellXfs`): whether its number format shows dates.
fn styles(xml: &str) -> Result<Vec<bool>, String> {
    let mut r = Reader::new(xml);
    let mut codes: HashMap<u32, String> = HashMap::new();
    let mut xfs: Vec<u32> = Vec::new();
    let mut in_xfs = false;
    while let Some(t) = r.next()? {
        match t {
            Tok::Open {
                name: "numFmt",
                attrs,
                ..
            } => {
                if let (Some(id), Some(code)) = (
                    attr(&attrs, "numFmtId").and_then(|s| s.parse().ok()),
                    attr(&attrs, "formatCode"),
                ) && codes.len() < 10_000
                {
                    codes.insert(id, code.to_string());
                }
            }
            Tok::Open {
                name: "cellXfs",
                empty,
                ..
            } => in_xfs = !empty,
            Tok::Close("cellXfs") => in_xfs = false,
            Tok::Open {
                name: "xf", attrs, ..
            } if in_xfs => {
                if xfs.len() >= 1_000_000 {
                    return Err("the workbook has more than 1000000 cell styles".into());
                }
                xfs.push(
                    attr(&attrs, "numFmtId")
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0),
                );
            }
            _ => {}
        }
    }
    Ok(xfs
        .into_iter()
        .map(|id| date_format(id, codes.get(&id).map(String::as_str)))
        .collect())
}

fn resolve(target: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    let path = match target.strip_prefix('/') {
        Some(t) => t.to_string(),
        None => format!("xl/{target}"),
    };
    for p in path.split('/') {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    parts.join("/")
}

struct Ctx<'a> {
    strings: &'a [String],
    date_style: &'a [bool],
    epoch: f64,
    max_rows: usize,
}

fn sheet(xml: &str, name: &str, cx: &Ctx<'_>) -> Result<XSheet, String> {
    let mut r = Reader::new(xml);
    let mut cols: Vec<Vec<XCell>> = Vec::new();
    let mut max_row = 0usize;
    let (mut formulas, mut errors, mut merged) = (0usize, 0usize, 0usize);
    let (mut truncated, mut too_wide) = (false, false);
    let mut row_cursor = 0usize;
    let mut col_cursor = 0usize;
    // The cell being read.
    let mut cur: Option<(usize, usize, String, bool)> = None;
    let (mut v, mut t_inline, mut in_v, mut in_t, mut in_is, mut has_f) =
        (String::new(), String::new(), false, false, false, false);
    while let Some(tok) = r.next()? {
        match tok {
            Tok::Open {
                name: "row", attrs, ..
            } => {
                if let Some(n) = attr(&attrs, "r").and_then(|s| s.parse::<usize>().ok()) {
                    row_cursor = n.saturating_sub(1);
                }
                col_cursor = 0;
                if row_cursor >= cx.max_rows || row_cursor as u64 >= exodus_opj::blob::MAX_ROWS {
                    truncated = true;
                    break;
                }
            }
            Tok::Close("row") => row_cursor += 1,
            Tok::Open {
                name: "c",
                attrs,
                empty,
            } => {
                let (col, row) = match attr(&attrs, "r").and_then(cell_ref) {
                    Some((c, Some(rw))) => (c, rw),
                    Some((c, None)) => (c, row_cursor),
                    None => (col_cursor, row_cursor),
                };
                col_cursor = col + 1;
                let kind = attr(&attrs, "t").unwrap_or("n").to_string();
                let style: Option<usize> = attr(&attrs, "s").and_then(|s| s.parse().ok());
                let dated = style
                    .and_then(|s| cx.date_style.get(s))
                    .copied()
                    .unwrap_or(false);
                if empty {
                    continue;
                }
                cur = Some((col, row, kind, dated));
                v.clear();
                t_inline.clear();
                has_f = false;
            }
            Tok::Open {
                name: "v",
                empty: false,
                ..
            } => in_v = true,
            Tok::Close("v") => in_v = false,
            Tok::Open { name: "f", .. } if cur.is_some() => has_f = true,
            Tok::Open {
                name: "is",
                empty: false,
                ..
            } => in_is = true,
            Tok::Close("is") => in_is = false,
            Tok::Open {
                name: "t",
                empty: false,
                ..
            } if in_is => in_t = true,
            Tok::Close("t") => in_t = false,
            Tok::Open {
                name: "mergeCell", ..
            } => merged += 1,
            Tok::Text(s) if in_v => v.push_str(&s),
            Tok::Text(s) if in_t => t_inline.push_str(&s),
            Tok::Close("c") => {
                let Some((col, row, kind, dated)) = cur.take() else {
                    continue;
                };
                if has_f {
                    formulas += 1;
                }
                let value = match kind.as_str() {
                    "s" => v
                        .trim()
                        .parse::<usize>()
                        .ok()
                        .and_then(|i| cx.strings.get(i))
                        .map_or(XCell::Empty, |s| XCell::Text(s.clone())),
                    "inlineStr" => XCell::Text(std::mem::take(&mut t_inline)),
                    "str" => XCell::Text(v.clone()),
                    "b" => XCell::Text(if v.trim() == "1" { "TRUE" } else { "FALSE" }.into()),
                    "e" => {
                        errors += 1;
                        XCell::Text(v.clone())
                    }
                    "d" => crate::value::parse_date_token(&v)
                        .and_then(|d| {
                            crate::value::resolve_date(&d, crate::value::DateOrder::MonthFirst)
                        })
                        .map_or(XCell::Empty, XCell::Date),
                    _ => match v.trim().parse::<f64>() {
                        Ok(x) if x.is_finite() && dated => XCell::Date(cx.epoch + x),
                        Ok(x) if x.is_finite() => XCell::Num(x),
                        _ => XCell::Empty,
                    },
                };
                if value == XCell::Empty || value == XCell::Text(String::new()) {
                    continue;
                }
                if col >= MAX_COLS {
                    too_wide = true;
                    continue;
                }
                // Every column is padded to the last row at the end, so the product of both,
                // not the cells present, is what the sheet costs: a few cells far apart in a
                // small file must not ask for columns times rows.
                if cols.len().max(col + 1).saturating_mul(max_row.max(row + 1)) > crate::MAX_CELLS {
                    truncated = true;
                    continue;
                }
                if cols.len() <= col {
                    cols.resize_with(col + 1, Vec::new);
                }
                if cols[col].len() <= row {
                    cols[col].resize(row + 1, XCell::Empty);
                }
                cols[col][row] = value;
                max_row = max_row.max(row + 1);
            }
            _ => {}
        }
    }
    let mut notes = Vec::new();
    if formulas > 0 {
        notes.push(format!(
            "{name}: {formulas} cells hold formulas; their last calculated values were imported, not the formulas"
        ));
    }
    if errors > 0 {
        notes.push(format!(
            "{name}: {errors} cells show an Excel error and were imported as that text"
        ));
    }
    if merged > 0 {
        notes.push(format!(
            "{name}: {merged} merged ranges; only the top left cell of each holds a value"
        ));
    }
    if too_wide {
        notes.push(format!("{name}: columns past {MAX_COLS} were not read"));
    }
    if truncated {
        notes.push(format!("{name}: read only the first {max_row} rows"));
    }
    for c in &mut cols {
        c.resize(max_row, XCell::Empty);
    }
    Ok(XSheet {
        name: name.to_string(),
        cols,
        rows: max_row,
        truncated,
        notes,
    })
}

/// Reads the workbook in `bytes`, each sheet to at most `max_rows` rows.
pub fn read(bytes: &[u8], max_rows: usize) -> Result<XBook, String> {
    if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
        return Err(
            "this is an old Excel file (.xls) or one protected by a password: Exodus reads .xlsx only; save it as .xlsx in Excel first"
                .into(),
        );
    }
    let zip = Zip::open(bytes)?;
    let wb = text_of(&zip, "xl/workbook.xml")?
        .ok_or("this archive has no xl/workbook.xml: it is not an Excel workbook")?;
    let rels = text_of(&zip, "xl/_rels/workbook.xml.rels")?.unwrap_or_default();
    let mut targets: HashMap<String, String> = HashMap::new();
    let mut r = Reader::new(&rels);
    while let Some(t) = r.next()? {
        if let Tok::Open {
            name: "Relationship",
            attrs,
            ..
        } = t
            && let (Some(id), Some(target)) = (attr(&attrs, "Id"), attr(&attrs, "Target"))
            && targets.len() < 10_000
        {
            targets.insert(id.to_string(), resolve(target));
        }
    }
    let mut sheets_in: Vec<(String, String)> = Vec::new();
    let mut epoch1904 = false;
    let mut r = Reader::new(&wb);
    while let Some(t) = r.next()? {
        match t {
            Tok::Open {
                name: "sheet",
                attrs,
                ..
            } => {
                let name = attr(&attrs, "name").unwrap_or("Sheet").to_string();
                let path = attr(&attrs, "id")
                    .and_then(|id| targets.get(id))
                    .cloned()
                    .ok_or_else(|| format!("sheet {name} has no file in the archive"))?;
                if sheets_in.len() >= 256 {
                    return Err("the workbook has more than 256 sheets".into());
                }
                sheets_in.push((name, path));
            }
            Tok::Open {
                name: "workbookPr",
                attrs,
                ..
            } => {
                epoch1904 = matches!(attr(&attrs, "date1904"), Some("1" | "true"));
            }
            _ => {}
        }
    }
    if sheets_in.is_empty() {
        return Err("the workbook has no sheets".into());
    }
    let strings = match text_of(&zip, "xl/sharedStrings.xml")? {
        Some(x) => shared_strings(&x)?,
        None => Vec::new(),
    };
    let date_style = match text_of(&zip, "xl/styles.xml")? {
        Some(x) => styles(&x)?,
        None => Vec::new(),
    };
    // Excel's day 0 is 1899-12-30 (the 1900 system counts a leap day that never was).
    let epoch = if epoch1904 {
        day_number(1904, 1, 1, 0.0)
    } else {
        day_number(1899, 12, 30, 0.0)
    }
    .unwrap_or(0.0);
    let cx = Ctx {
        strings: &strings,
        date_style: &date_style,
        epoch,
        max_rows,
    };
    let mut sheets = Vec::new();
    for (name, path) in &sheets_in {
        let xml = text_of(&zip, path)?.ok_or_else(|| format!("sheet {name}: {path} is missing"))?;
        sheets.push(sheet(&xml, name, &cx)?);
    }
    let mut notes = Vec::new();
    if zip
        .entries
        .iter()
        .any(|e| e.name.ends_with("vbaProject.bin"))
    {
        notes.push("the workbook holds macros: they are never run and not imported".into());
    }
    if zip
        .entries
        .iter()
        .any(|e| e.name.starts_with("xl/charts/") || e.name.starts_with("xl/media/"))
    {
        notes.push("charts and pictures of the workbook are not imported".into());
    }
    if zip
        .entries
        .iter()
        .any(|e| e.name.starts_with("xl/pivotTables/"))
    {
        notes.push("pivot tables are imported as the values they show".into());
    }
    Ok(XBook { sheets, notes })
}

/// A workbook of `sheets` (name, rows of cells as XML snippets) for tests and fixtures: shared
/// strings, a date style and one numeric style, stored in a zip.
pub fn build(sheets: &[(&str, &str)], strings: &[&str]) -> Vec<u8> {
    use crate::zip::write_stored;
    let mut wb = String::from(
        r#"<?xml version="1.0"?><workbook xmlns="x" xmlns:r="r"><workbookPr/><sheets>"#,
    );
    let mut rels = String::from(r#"<Relationships>"#);
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    for (i, (name, rows)) in sheets.iter().enumerate() {
        wb.push_str(&format!(
            r#"<sheet name="{name}" sheetId="{}" r:id="rId{}"/>"#,
            i + 1,
            i + 1
        ));
        rels.push_str(&format!(
            r#"<Relationship Id="rId{}" Type="t" Target="worksheets/sheet{}.xml"/>"#,
            i + 1,
            i + 1
        ));
        files.push((
            format!("xl/worksheets/sheet{}.xml", i + 1),
            format!(r#"<worksheet><sheetData>{rows}</sheetData></worksheet>"#).into_bytes(),
        ));
    }
    wb.push_str("</sheets></workbook>");
    rels.push_str("</Relationships>");
    let sst = format!(
        "<sst>{}</sst>",
        strings
            .iter()
            .map(|s| format!("<si><t>{s}</t></si>"))
            .collect::<String>()
    );
    let styles = r#"<styleSheet><numFmts><numFmt numFmtId="164" formatCode="yyyy\-mm\-dd"/></numFmts><cellXfs><xf numFmtId="0"/><xf numFmtId="14"/><xf numFmtId="164"/></cellXfs></styleSheet>"#;
    let mut all: Vec<(&str, &[u8])> = vec![
        ("xl/workbook.xml", wb.as_bytes()),
        ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
        ("xl/sharedStrings.xml", sst.as_bytes()),
        ("xl/styles.xml", styles.as_bytes()),
    ];
    for (n, b) in &files {
        all.push((n, b));
    }
    write_stored(&all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cell_references() {
        assert_eq!(cell_ref("A1"), Some((0, Some(0))));
        assert_eq!(cell_ref("AA12"), Some((26, Some(11))));
        assert_eq!(cell_ref("C"), Some((2, None)));
        assert_eq!(cell_ref("1A"), None);
        assert_eq!(cell_ref("A0"), None);
    }

    #[test]
    fn date_formats_by_id_and_code() {
        assert!(date_format(14, None));
        assert!(date_format(164, Some("yyyy\\-mm\\-dd")));
        assert!(date_format(165, Some("[$-407]d. mmmm yyyy")));
        assert!(!date_format(166, Some("0.00\"d\"")));
        assert!(!date_format(167, Some("[Red]0.00")));
        assert!(!date_format(0, None));
    }

    #[test]
    fn a_workbook_with_strings_numbers_dates_and_formulas() {
        let rows = r#"
<row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c><c r="C1" t="inlineStr"><is><t>when</t></is></c></row>
<row r="2"><c r="A2"><v>1.5</v></c><c r="B2"><f>A2*2</f><v>3</v></c><c r="C2" s="2"><v>45000</v></c></row>
<row r="4"><c r="A4"><v>7</v></c><c r="C4" t="b"><v>1</v></c><c r="D4" t="e"><v>#DIV/0!</v></c></row>"#;
        let b = build(
            &[
                ("Data", rows),
                ("Second", r#"<row r="1"><c r="A1"><v>9</v></c></row>"#),
            ],
            &["x &amp; y", "z"],
        );
        let wb = read(&b, usize::MAX).unwrap();
        assert_eq!(wb.sheets.len(), 2);
        let s = &wb.sheets[0];
        assert_eq!(s.name, "Data");
        assert_eq!(s.rows, 4);
        assert_eq!(s.cols.len(), 4);
        assert_eq!(s.cols[0][0], XCell::Text("x & y".into()));
        assert_eq!(s.cols[0][1], XCell::Num(1.5));
        assert_eq!(s.cols[0][2], XCell::Empty);
        assert_eq!(s.cols[1][1], XCell::Num(3.0));
        // 45000 is 2023-03-15 in Excel's 1900 system.
        let want = day_number(2023, 3, 15, 0.0).unwrap();
        assert_eq!(s.cols[2][1], XCell::Date(want));
        assert_eq!(s.cols[2][3], XCell::Text("TRUE".into()));
        assert_eq!(s.cols[3][3], XCell::Text("#DIV/0!".into()));
        assert!(s.notes.iter().any(|n| n.contains("1 cells hold formulas")));
        assert!(s.notes.iter().any(|n| n.contains("Excel error")));
        assert_eq!(wb.sheets[1].cols[0][0], XCell::Num(9.0));
    }

    #[test]
    fn rows_are_limited_for_a_preview() {
        let mut rows = String::new();
        for i in 1..=50 {
            rows.push_str(&format!(r#"<row r="{i}"><c r="A{i}"><v>{i}</v></c></row>"#));
        }
        let b = build(&[("S", &rows)], &[]);
        let wb = read(&b, 10).unwrap();
        assert_eq!(wb.sheets[0].rows, 10);
        assert!(wb.sheets[0].truncated);
    }

    #[test]
    fn cells_far_apart_do_not_pad_every_column_to_the_last_row() {
        // 1500 columns in row 1 and one cell a million rows down would pad to 1.5 billion cells.
        let mut row1 = String::new();
        for c in 0..1500 {
            row1.push_str(&format!(r#"<c r="{}1"><v>1</v></c>"#, col_name(c)));
        }
        let far = r#"<c r="A1000000"><v>1</v></c>"#;
        let rows = format!(r#"<row r="1">{row1}</row><row r="1000000">{far}</row>"#);
        let b = build(&[("S", &rows)], &[]);
        let wb = read(&b, 2_000_000).unwrap();
        let s = &wb.sheets[0];
        assert!(s.truncated);
        assert!(s.cols.len() * s.rows <= crate::MAX_CELLS);
    }

    fn col_name(mut n: usize) -> String {
        let mut s = String::new();
        loop {
            s.insert(0, (b'A' + (n % 26) as u8) as char);
            if n < 26 {
                return s;
            }
            n = n / 26 - 1;
        }
    }

    #[test]
    fn what_is_not_a_workbook_is_refused_with_a_reason() {
        assert!(read(b"plain text, not a zip", 10).is_err());
        let old = [0xD0, 0xCF, 0x11, 0xE0, 0, 0, 0, 0];
        assert!(read(&old, 10).unwrap_err().contains(".xls"));
        let z = crate::zip::write_stored(&[("hello.txt", b"hi")]);
        assert!(read(&z, 10).unwrap_err().contains("not an Excel workbook"));
    }
}
