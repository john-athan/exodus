//! Worksheet tables placed on a graph (`Table1` and the like, `docs/format/graph-objects.md`,
//! "Tables"). The object on the graph holds the grid's geometry: row heights, column widths
//! and merged ranges. Its cells are those of the hidden workbook of the same name, so the
//! model's table points at them; only report links are resolved here, from the report trees.

use crate::decode::Warning;
use crate::report::{Resolved, parse_link, read_reports, short_form};
use exodus_model::Severity;
use exodus_model::{
    Cell, ColumnData, ColumnRef, Project, Table, TableAlign, TableCell, TableText, Window,
    WindowId, Workbook, is_missing,
};
use std::collections::BTreeMap;

/// The first bytes of a grid saved by an `.opj`: its maps hold plain integers.
const PLAIN: &[u8] = b"\x37\x11\x11\x11";
/// Ceilings on the grid of a table on a graph.
const MAX_ROWS: usize = 512;
const MAX_COLS: usize = 64;
/// A height or width is stored in hundredths of a grid pixel; above this it is no size.
const MAX_SIZE: u32 = 200_000;
/// What Origin's grid gives a row and a column that the maps do not list.
const ROW: u32 = 2500;
const COL: u32 = 6700;

/// A table found on a layer, to be filled once every window is read.
#[derive(Clone, Debug)]
pub(crate) struct PendingTable {
    pub graph: WindowId,
    pub layer: usize,
    pub offset: usize,
    pub name: String,
    pub from: (f64, f64),
    pub to: (f64, f64),
    pub grid: Grid,
}

/// Row heights, column widths and merged ranges as the object stores them. Row 0 and column 0
/// are the grid's own headers, which the graph does not show.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Grid {
    rows: BTreeMap<u32, u32>,
    cols: BTreeMap<u32, u32>,
    /// Top, left, bottom, right, from 1, inclusive.
    merged: Vec<[u32; 4]>,
}

/// A number of the compact form: seven bits a byte, least first, the top bit set on all but
/// the last.
fn varint(b: &[u8], at: &mut usize) -> Option<u32> {
    let mut v = 0u32;
    for shift in [0, 7, 14] {
        let c = *b.get(*at)?;
        *at += 1;
        v |= u32::from(c & 0x7F) << shift;
        if c < 0x80 {
            return Some(v);
        }
    }
    None
}

/// A map of index to size at `at`: a count, then pairs. Compact numbers, or (`plain`) a u16
/// count and u32 pairs.
fn map(b: &[u8], at: &mut usize, plain: bool, max: usize) -> Option<BTreeMap<u32, u32>> {
    let fixed = |at: &mut usize, n: usize| -> Option<u32> {
        let s = b.get(*at..*at + n)?;
        *at += n;
        Some(s.iter().rev().fold(0, |v, &c| v << 8 | u32::from(c)))
    };
    let n = if plain { fixed(at, 2)? } else { varint(b, at)? };
    if n == 0 || n as usize > max {
        return None;
    }
    let mut out = BTreeMap::new();
    for _ in 0..n {
        let (k, v) = if plain {
            (fixed(at, 4)?, fixed(at, 4)?)
        } else {
            (varint(b, at)?, varint(b, at)?)
        };
        // A shown row or column is a few pixels at least.
        if k as usize > max || v > MAX_SIZE || (k > 0 && v < 300) || out.insert(k, v).is_some() {
            return None;
        }
    }
    Some(out)
}

/// The merged ranges that end where the row map starts: `<2n>`, then `top left bottom right 0`
/// for each, with a byte 1 before every range but the first (and, in some files, before the
/// row map).
fn merged(b: &[u8], rows_at: usize) -> Vec<[u32; 4]> {
    for end in [rows_at, rows_at.saturating_sub(1)] {
        for n in 1..=63usize {
            let len = 6 * n - 1;
            let Some(from) = end.checked_sub(len + 1) else {
                break;
            };
            if usize::from(b[from]) != 2 * n {
                continue;
            }
            let ranges: Option<Vec<[u32; 4]>> = b[from + 1..end]
                .chunks(6)
                .map(|c| {
                    let r = [c[0], c[1], c[2], c[3]].map(u32::from);
                    let ok = c[4] == 0
                        && c.get(5).is_none_or(|&s| s == 1)
                        && r[0] >= 1
                        && r[1] >= 1
                        && r[2] >= r[0]
                        && r[3] >= r[1]
                        && r.iter().all(|&v| v < 128);
                    ok.then_some(r)
                })
                .collect();
            if let Some(r) = ranges {
                return r;
            }
        }
    }
    Vec::new()
}

/// The grid of a table object's data: the one place where a row map is followed by a column
/// map, both listing the header (index 0). A table whose columns were never resized lists only
/// the header column; that form counts when no place lists more. `None` when the data hold no
/// such place.
pub(crate) fn grid(b: &[u8]) -> Option<Grid> {
    let plain = b.starts_with(PLAIN);
    let (mut full, mut bare) = (None, None);
    for p in 0..b.len() {
        let mut at = p;
        let Some(rows) = map(b, &mut at, plain, MAX_ROWS) else {
            continue;
        };
        if !rows.contains_key(&0) {
            continue;
        }
        let Some(cols) = map(b, &mut at, plain, MAX_COLS) else {
            continue;
        };
        if !cols.contains_key(&0) || cols.values().all(|&v| v < 2000) {
            continue;
        }
        let header_only = cols.len() == 1;
        if header_only && (rows.len() < 2 || cols[&0] > 20_000 || rows[&0] < 1000) {
            continue;
        }
        let merged = if plain { Vec::new() } else { merged(b, p) };
        let grid = Some(Grid { rows, cols, merged });
        if header_only {
            bare = grid;
        } else {
            full = grid;
        }
    }
    full.or(bare)
}

fn workbook<'a>(project: &'a Project, name: &str) -> Option<&'a Workbook> {
    project
        .root
        .all_windows()
        .into_iter()
        .find_map(|w| match w {
            Window::Workbook(b) if b.name == name => Some(b),
            _ => None,
        })
}

fn rows_of(d: &ColumnData) -> usize {
    match d {
        ColumnData::Numeric(v) => v.len(),
        ColumnData::Text(v) => v.len(),
        ColumnData::Mixed(v) => v.len(),
    }
}

fn text_at(d: &ColumnData, row: usize) -> Option<&str> {
    match d {
        ColumnData::Text(v) => v.get(row).map(String::as_str),
        ColumnData::Mixed(v) => match v.get(row) {
            Some(Cell::Text(t)) => Some(t),
            _ => None,
        },
        ColumnData::Numeric(_) => None,
    }
}

fn resolved(r: &Resolved) -> String {
    match r {
        Resolved::Text(t) => t.clone(),
        Resolved::Number(v) => Table::number(*v),
        Resolved::Pair(v, e) => format!("{} \u{b1} {}", Table::number(*v), Table::number(*e)),
    }
}

/// A column's comment as the table shows it.
fn labels_of_title(c: &exodus_model::Column) -> &str {
    if c.comments == "Enter title here" {
        ""
    } else {
        &c.comments
    }
}

/// Rows of one report that name the same data share one name cell, as Origin draws them
/// (`19914117__dataset1` Graph23: `MR(5K)` once beside `a`, `b` and `c`).
fn merge_row_names(cells: &mut Vec<TableCell>) {
    let mut out: Vec<TableCell> = Vec::with_capacity(cells.len());
    // The last cell of the first column.
    let mut first: Option<usize> = None;
    for c in cells.drain(..) {
        if c.col == 0 {
            if let Some(i) = first {
                let p = &mut out[i];
                if !c.header
                    && !p.header
                    && p.row + p.rows == c.row
                    && p.cols == c.cols
                    && p.text == c.text
                    && matches!(&c.text, TableText::Fixed(t) if !t.is_empty())
                {
                    p.rows += c.rows;
                    continue;
                }
            }
            first = Some(out.len());
        }
        out.push(c);
    }
    *cells = out;
}

/// One table from its grid and workbook. The second value counts report links the file has no
/// value for; the third says whether the table has label rows, whose styles are not read.
fn build(
    t: &PendingTable,
    book: &Workbook,
    reports: &crate::report::Reports,
) -> Result<(Table, usize, bool, bool), String> {
    let Some(sheet) = book.sheets.first() else {
        return Err("its workbook has no sheet".into());
    };
    let ncols = sheet.columns.len();
    let data = sheet
        .columns
        .iter()
        .map(|c| rows_of(&c.data))
        .max()
        .unwrap_or(0);
    // The label rows above the data: a comment is the table's title, then the long names and
    // the units (`21966320__ProteinDenat_Analysis` Graph6, `19114867__Urbach` Graph1).
    // The template's placeholder title is not shown (`8161216` Black200Cdecon).
    let labels: [fn(&exodus_model::Column) -> &str; 3] =
        [labels_of_title, |c| &c.long_name, |c| &c.units];
    let labels: Vec<_> = labels
        .into_iter()
        .filter(|f| sheet.columns.iter().any(|c| !f(c).is_empty()))
        .collect();
    let nrows = labels.len() + data;
    if ncols == 0 || nrows == 0 {
        return Err("its workbook is empty".into());
    }
    if ncols > MAX_COLS || nrows > MAX_ROWS {
        return Err(format!("it has {nrows} rows and {ncols} columns"));
    }
    let row = t.grid.rows.range(1..).map(|(_, &v)| v).min().unwrap_or(ROW);
    let size = |m: &BTreeMap<u32, u32>, i: usize, d: u32| {
        f64::from(m.get(&(i as u32 + 1)).copied().unwrap_or(d)) / 100.0
    };
    let heights = (0..nrows).map(|i| size(&t.grid.rows, i, row)).collect();
    let widths = (0..ncols).map(|i| size(&t.grid.cols, i, COL)).collect();
    let mut cells = Vec::new();
    let mut lost = 0;
    let mut covered = vec![false; nrows * ncols];
    for r in 0..nrows {
        for (c, col) in sheet.columns.iter().enumerate() {
            if covered[r * ncols + c] {
                continue;
            }
            let span = t
                .grid
                .merged
                .iter()
                .find(|m| (m[0] as usize, m[1] as usize) == (r + 1, c + 1));
            let (down, across) = span.map_or((1, 1), |m| {
                (
                    (m[2] as usize).min(nrows) - r,
                    (m[3] as usize).min(ncols) - c,
                )
            });
            for y in r..r + down {
                covered[y * ncols + c..y * ncols + c + across].fill(true);
            }
            let header = r < labels.len();
            let mut align = TableAlign::Left;
            let text = if header {
                align = TableAlign::Center;
                TableText::Fixed(labels[r](col).to_string())
            } else {
                let k = r - labels.len();
                let here = ColumnRef {
                    book: book.name.clone(),
                    book_id: book.id,
                    sheet: sheet.name.clone(),
                    column: col.name.clone(),
                };
                let link = text_at(&col.data, k)
                    .and_then(|s| Some((s, parse_link(s, &book.name, &sheet.name)?)));
                match link {
                    Some((s, link)) => {
                        align = TableAlign::Center;
                        TableText::Fixed(reports.resolve(&link).map_or_else(
                            || {
                                lost += 1;
                                short_form(s, &sheet.name).unwrap_or_default()
                            },
                            |v| resolved(&v),
                        ))
                    }
                    None => {
                        if matches!(col.data, ColumnData::Numeric(_))
                            || matches!(&col.data, ColumnData::Mixed(v)
                                if matches!(v.get(k), Some(Cell::Number(_))))
                        {
                            align = TableAlign::Right;
                        }
                        TableText::Cell(here, k)
                    }
                }
            };
            // A report's first column names the rows; a merged value stands in the middle.
            if across > 1 {
                align = TableAlign::Center;
            } else if c == 0 && !header && align != TableAlign::Right {
                align = TableAlign::Left;
            }
            cells.push(TableCell {
                row: r as u32,
                col: c as u32,
                rows: down as u32,
                cols: across as u32,
                text,
                align,
                header,
            });
        }
    }
    merge_row_names(&mut cells);
    let table = Table {
        from: t.from,
        to: t.to,
        widths,
        heights,
        cells,
    };
    // A table with nothing but long names is Origin's peak table, drawn as it stands.
    let styled = sheet
        .columns
        .iter()
        .any(|c| !labels_of_title(c).is_empty() || !c.units.is_empty());
    // Numbers that are all missing stand where Origin shows its own labels (`21966320` Graph6:
    // the column of Greek letters), which the reader does not have.
    let empty = sheet.columns.iter().any(|c| {
        matches!(&c.data, ColumnData::Numeric(v) if !v.is_empty() && v.iter().all(|&v| is_missing(v)))
    });
    Ok((table, lost, styled, empty))
}

/// Puts each table found on a graph into its layer. `bytes` gives the file, read for the
/// report trees only when a table has links into them.
pub(crate) fn attach(
    project: &mut Project,
    pending: Vec<PendingTable>,
    warnings: &mut Vec<Warning>,
    bytes: impl FnOnce() -> Vec<u8>,
) {
    if pending.is_empty() {
        return;
    }
    let linked = |b: &Workbook| {
        b.sheets.iter().flat_map(|s| &s.columns).any(|c| {
            (0..rows_of(&c.data))
                .any(|r| text_at(&c.data, r).is_some_and(|t| t.starts_with("cell://")))
        })
    };
    let reports = if pending
        .iter()
        .any(|t| workbook(project, &t.name).is_some_and(linked))
    {
        read_reports(&bytes())
    } else {
        Default::default()
    };
    for mut t in pending {
        // Appending a project renames its windows with a letter and leaves a graph's table
        // names as they were: `Table118` of `Graph95A` is the workbook `Table118A`.
        if workbook(project, &t.name).is_none()
            && let Some(Window::Graph(g)) = project.root.window(t.graph)
            && let Some(letter) = g.name.chars().last().filter(char::is_ascii_uppercase)
        {
            let renamed = format!("{}{letter}", t.name);
            if workbook(project, &renamed).is_some() {
                t.name = renamed;
            }
        }
        let mut warn = |name: &str, why: String| {
            let subject = match project.root.window(t.graph) {
                Some(Window::Graph(g)) => g.name.clone(),
                _ => String::new(),
            };
            warnings.push(Warning {
                severity: Severity::Gap,
                offset: t.offset,
                subject,
                message: format!("table {name:?} {why}"),
            });
        };
        let built = match workbook(project, &t.name) {
            Some(b) => build(&t, b, &reports),
            None => Err("its worksheet is not in the file".into()),
        };
        let table = match built {
            Ok((table, lost, styled, empty)) => {
                if lost > 0 {
                    warn(
                        &t.name,
                        format!("not drawn in full: {lost} report links have no stored value"),
                    );
                } else if empty {
                    warn(
                        &t.name,
                        "not drawn in full: a column's labels are not read".into(),
                    );
                } else if styled {
                    warn(&t.name, "drawn with the usual cell styles".into());
                }
                table
            }
            Err(why) => {
                warn(&t.name, format!("not drawn: {why}"));
                continue;
            }
        };
        if let Some(Window::Graph(g)) = project.root.window_mut(t.graph)
            && let Some(l) = g.layers.get_mut(t.layer)
        {
            l.tables.push(table);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The end of the grid of `20425941__MDC_fits_set2` Graph14's table: two merged ranges,
    /// then the row and column maps.
    const COMPACT: &[u8] = &[
        4, 1, 2, 1, 3, 0, 1, 2, 2, 2, 3, 0, // merged
        3, 0, 0, 1, 0xB4, 0x10, 2, 0xC4, 0x13, // rows 0, 2100, 2500
        3, 0, 0xF0, 0x15, 2, 0xBC, 0x82, 0x01, 1, 0x98, 0x75, // cols
        0, 0,
    ];

    #[test]
    fn a_compact_grid_gives_sizes_and_merged_ranges() {
        let g = grid(COMPACT).unwrap();
        assert_eq!(g.rows, BTreeMap::from([(0, 0), (1, 2100), (2, 2500)]));
        assert_eq!(g.cols, BTreeMap::from([(0, 2800), (1, 15000), (2, 16700)]));
        assert_eq!(g.merged, vec![[1, 2, 1, 3], [2, 2, 2, 3]]);
    }

    #[test]
    fn a_grid_without_maps_and_a_cut_one_give_none() {
        assert_eq!(grid(&[0; 64]), None);
        assert_eq!(grid(&COMPACT[..20]), None);
    }
}
