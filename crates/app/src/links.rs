//! The cells Origin computes when it opens a project: cell formulas (`=2*B1`) and cell links
//! (`cell://[Book1]Sheet1!Y[4]`). The file stores only their text; the reader computes their
//! values (`exodus_opj::cellformula`), and so does the window again after every edit, undo
//! and redo, so a computed cell never shows a value its sources no longer give
//! (`docs/worksheet.md`, "Formula and link cells"). The writer cannot change them, so the
//! window does not either. Pure: the window joins it in `sheetview.rs`.

use exodus_model::{Cell, ColumnData, MISSING, Project, WindowId};
use exodus_opj::cellformula::{self, FormulaCell};
use std::collections::{BTreeMap, HashMap};

/// The computed cells of a project, found by book, sheet, column and row.
#[derive(Clone, Debug, Default)]
pub struct Computed {
    cells: Vec<FormulaCell>,
    /// Whether the window recomputes the cell: false for one the reader computed with what the
    /// model does not hold (an `.opju` column's parameter rows, `B[D2]`); such a cell keeps the
    /// value read.
    live: Vec<bool>,
    at: HashMap<(WindowId, usize, String), BTreeMap<usize, usize>>,
}

impl Computed {
    /// The computed cells of the file `bytes`, as `shown` (the project read from it) holds them.
    /// A file that cannot be read again has none.
    pub fn read(bytes: &[u8], shown: &Project) -> Computed {
        match exodus_opj::read_project_stored(bytes) {
            Ok(d) => Computed::new(cellformula::formula_cells(&d.project), shown),
            Err(_) => Computed::default(),
        }
    }

    /// `cells` of the project `shown`, as read.
    pub fn new(cells: Vec<FormulaCell>, shown: &Project) -> Computed {
        let mut at: HashMap<(WindowId, usize, String), BTreeMap<usize, usize>> = HashMap::new();
        for (i, c) in cells.iter().enumerate() {
            at.entry((c.book, c.sheet, c.column.clone()))
                .or_default()
                .insert(c.row, i);
        }
        let values = cellformula::recompute(shown, &cells);
        // A cell the reader computed (it holds no formula text) that cannot be computed again
        // here read something the model does not keep.
        let live = cells
            .iter()
            .zip(&values)
            .map(|(c, v)| v.is_some() || cell(shown, c).is_none_or(|x| shows_text(&x, &c.text)))
            .collect();
        Computed { cells, live, at }
    }

    /// Each computed cell's workbook and formula or link text.
    pub fn texts(&self) -> impl Iterator<Item = (WindowId, &str)> {
        self.cells.iter().map(|c| (c.book, c.text.as_str()))
    }

    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    /// The computed cell at `row` of column `column` (short name) of sheet `sheet` of `book`.
    pub fn get(
        &self,
        book: WindowId,
        sheet: usize,
        column: &str,
        row: usize,
    ) -> Option<&FormulaCell> {
        let i = *self.at.get(&(book, sheet, column.to_string()))?.get(&row)?;
        self.cells.get(i)
    }

    /// Whether sheet `sheet` of `book` holds a computed cell.
    pub fn in_sheet(&self, book: WindowId, sheet: usize) -> bool {
        self.at.keys().any(|(b, s, _)| *b == book && *s == sheet)
    }

    /// The computed cells of `book`'s sheet `sheet`, column by column.
    pub fn of_sheet(&self, book: WindowId, sheet: usize) -> Vec<&FormulaCell> {
        self.cells
            .iter()
            .filter(|c| c.book == book && c.sheet == sheet)
            .collect()
    }

    /// Every computed cell's value from the cells `project` holds now, in place. A cell that
    /// cannot be computed shows its formula, as the reader leaves it. Returns the books whose
    /// cells changed.
    pub fn apply(&self, project: &mut Project) -> Vec<WindowId> {
        if self.cells.is_empty() {
            return Vec::new();
        }
        let values = cellformula::recompute(project, &self.cells);
        let mut changed: Vec<WindowId> = Vec::new();
        for ((c, v), live) in self.cells.iter().zip(values).zip(&self.live) {
            let v = match v {
                Some(v) => v,
                None if *live => Cell::Text(c.text.clone()),
                None => continue,
            };
            let Some(exodus_model::Window::Workbook(wb)) = project.root.window_mut(c.book) else {
                continue;
            };
            let Some(col) = wb
                .sheets
                .get_mut(c.sheet)
                .and_then(|s| s.columns.iter_mut().find(|x| x.name == c.column))
            else {
                continue;
            };
            if put(&mut col.data, c.row, &v) && !changed.contains(&c.book) {
                changed.push(c.book);
            }
        }
        changed
    }
}

impl Computed {
    /// `now` with every computed cell as `base` (the file as read) holds it; `None` when there
    /// are none. A save compares the window with the file: a computed cell is never an edit
    /// (the window refuses those), and the file written gives its new value.
    pub fn as_in(&self, now: &Project, base: &Project) -> Option<Project> {
        if self.cells.is_empty() {
            return None;
        }
        let mut out = now.clone();
        for c in &self.cells {
            let Some(v) = cell(base, c) else { continue };
            let Some(exodus_model::Window::Workbook(wb)) = out.root.window_mut(c.book) else {
                continue;
            };
            if let Some(col) = wb
                .sheets
                .get_mut(c.sheet)
                .and_then(|s| s.columns.iter_mut().find(|x| x.name == c.column))
            {
                put(&mut col.data, c.row, &v);
            }
        }
        Some(out)
    }
}

/// The text a resolved report link shows: a number to seven significant digits, a value with
/// its standard error as `value \u{b1} error`, or the stored text.
pub fn resolved_text(r: &exodus_opj::report::Resolved) -> String {
    use exodus_opj::report::Resolved;
    match r {
        Resolved::Text(t) => t.clone(),
        Resolved::Number(v) => crate::numfmt::value(*v),
        Resolved::Pair(v, e) => match crate::numfmt::with_error(*v, Some(*e)) {
            (v, Some(e)) => format!("{v} \u{b1} {e}"),
            (v, None) => v,
        },
    }
}

/// Why the computed cell `c` cannot be typed into, pasted over or cleared.
pub fn why_not(c: &FormulaCell) -> String {
    match c.text.strip_prefix("cell://") {
        Some(link) => format!("this cell is a link to {link}; Exodus cannot write it"),
        None => format!(
            "this cell holds the formula {}; Exodus cannot write it",
            c.text
        ),
    }
}

fn cell(p: &Project, c: &FormulaCell) -> Option<Cell> {
    let Some(exodus_model::Window::Workbook(wb)) = p.root.window(c.book) else {
        return None;
    };
    cell_in(wb.sheets.get(c.sheet)?, &c.column, c.row)
}

/// The cell at `row` of the column named `column` of `ws`.
pub fn cell_in(ws: &exodus_model::Worksheet, column: &str, row: usize) -> Option<Cell> {
    let col = ws.columns.iter().find(|x| x.name == column)?;
    Some(match &col.data {
        ColumnData::Numeric(v) => Cell::Number(*v.get(row)?),
        ColumnData::Text(v) => Cell::Text(v.get(row)?.clone()),
        ColumnData::Mixed(v) => v.get(row)?.clone(),
    })
}

/// Two cells (or their absence) alike, numbers bit for bit.
pub fn same(a: Option<&Cell>, b: Option<&Cell>) -> bool {
    match (a, b) {
        (Some(Cell::Number(x)), Some(Cell::Number(y))) => x.to_bits() == y.to_bits(),
        (a, b) => a == b,
    }
}

fn shows_text(x: &Cell, text: &str) -> bool {
    matches!(x, Cell::Text(t) if t == text)
}

/// Sets row `row` of `d` to `v`, in the column's kind where it holds `v` (an empty cell of a
/// numeric column is the missing value, as the reader gives it), else as Text & Numeric. Returns
/// whether the cell changed, bit for bit. A row past the end is left alone.
pub fn put(d: &mut ColumnData, row: usize, v: &Cell) -> bool {
    match (&mut *d, v) {
        (ColumnData::Numeric(xs), Cell::Number(_) | Cell::Empty) => {
            let n = match v {
                Cell::Number(n) => *n,
                _ => MISSING,
            };
            let Some(x) = xs.get_mut(row) else {
                return false;
            };
            let same = x.to_bits() == n.to_bits();
            *x = n;
            !same
        }
        (ColumnData::Text(ts), Cell::Text(t)) => {
            let Some(x) = ts.get_mut(row) else {
                return false;
            };
            let same = x == t;
            x.clone_from(t);
            !same
        }
        (ColumnData::Mixed(cs), _) => {
            let Some(x) = cs.get_mut(row) else {
                return false;
            };
            let same = match (&*x, v) {
                (Cell::Number(a), Cell::Number(b)) => a.to_bits() == b.to_bits(),
                (a, b) => a == b,
            };
            *x = v.clone();
            !same
        }
        _ => {
            let cells: Vec<Cell> = match d {
                ColumnData::Numeric(xs) => xs.iter().map(|&x| Cell::Number(x)).collect(),
                ColumnData::Text(ts) => ts.iter().map(|t| Cell::Text(t.clone())).collect(),
                ColumnData::Mixed(cs) => std::mem::take(cs),
            };
            if row >= cells.len() {
                return false;
            }
            *d = ColumnData::Mixed(cells);
            put(d, row, v)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_model::{Column, Window, Workbook, Worksheet};

    fn project(b: Vec<Column>) -> Project {
        let mut p = Project::default();
        p.root.windows.push(Window::Workbook(Workbook {
            id: WindowId(1),
            name: "Book1".into(),
            sheets: vec![Worksheet {
                name: "Sheet1".into(),
                columns: b,
            }],
            ..Workbook::default()
        }));
        p
    }

    fn col(name: &str, data: ColumnData) -> Column {
        Column {
            name: name.into(),
            data,
            ..Column::default()
        }
    }

    #[test]
    fn computed_cells_follow_their_sources_and_say_why_they_cannot_be_typed_into() {
        let stored = project(vec![
            col("A", ColumnData::Numeric(vec![2.0, 3.0])),
            col("B", ColumnData::Text(vec!["=A1*A2".into(), "=A1+".into()])),
        ]);
        let cells = cellformula::formula_cells(&stored);
        // As the reader shows it: B1 computed, B2 left as its text.
        let mut shown = project(vec![
            col("A", ColumnData::Numeric(vec![2.0, 3.0])),
            col(
                "B",
                ColumnData::Mixed(vec![Cell::Number(6.0), Cell::Text("=A1+".into())]),
            ),
        ]);
        let c = Computed::new(cells, &shown);
        assert!(c.in_sheet(WindowId(1), 0));
        assert!(c.get(WindowId(1), 0, "B", 0).is_some());
        assert!(c.get(WindowId(1), 0, "A", 0).is_none());
        assert_eq!(
            why_not(c.get(WindowId(1), 0, "B", 0).unwrap()),
            "this cell holds the formula =A1*A2; Exodus cannot write it"
        );
        // Nothing changed: nothing to do.
        assert!(c.apply(&mut shown).is_empty());
        let Some(Window::Workbook(wb)) = shown.root.window_mut(WindowId(1)) else {
            unreachable!()
        };
        wb.sheets[0].columns[0].data = ColumnData::Numeric(vec![2.0, 10.0]);
        assert_eq!(c.apply(&mut shown), vec![WindowId(1)]);
        let Some(Window::Workbook(wb)) = shown.root.window(WindowId(1)) else {
            unreachable!()
        };
        assert_eq!(
            wb.sheets[0].columns[1].data,
            ColumnData::Mixed(vec![Cell::Number(20.0), Cell::Text("=A1+".into())])
        );
        let link = FormulaCell {
            book: WindowId(1),
            sheet: 0,
            column: "B".into(),
            row: 0,
            text: "cell://[Book2]Sheet1!Y[4]".into(),
        };
        assert_eq!(
            why_not(&link),
            "this cell is a link to [Book2]Sheet1!Y[4]; Exodus cannot write it"
        );
    }

    #[test]
    fn a_computed_value_keeps_the_column_kind_where_it_can() {
        let mut d = ColumnData::Numeric(vec![1.0, 2.0]);
        assert!(!put(&mut d, 0, &Cell::Number(1.0)));
        assert!(put(&mut d, 1, &Cell::Empty));
        assert_eq!(d, ColumnData::Numeric(vec![1.0, MISSING]));
        assert!(put(&mut d, 0, &Cell::Text("x".into())));
        assert_eq!(
            d,
            ColumnData::Mixed(vec![Cell::Text("x".into()), Cell::Number(MISSING)])
        );
        assert!(!put(&mut d, 5, &Cell::Number(1.0)));
    }
}
