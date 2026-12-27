//! Transpose a sheet into a new book, and Reduce Rows (every nth row, or the mean of n rows)
//! into new columns. The first part is pure; the second is what the menus call.

use crate::sheetedit::{self, Op};
use crate::view::Viewer;
use exodus_model::{
    Cell, Column, ColumnData, Designation, MISSING, Mask, Window, Workbook, Worksheet, is_missing,
};
use std::collections::BTreeSet;

/// Most rows a transpose turns into columns.
pub const MAX_TRANSPOSE: usize = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reduce {
    /// Rows 1, n + 1, 2n + 1, ...
    Every(usize),
    /// The mean of rows 1 to n, n + 1 to 2n, ..., and of what is left.
    Mean(usize),
}

impl Reduce {
    pub fn what(self) -> String {
        match self {
            Reduce::Every(n) => format!("Every {n}th row"),
            Reduce::Mean(n) => format!("Mean of every {n} rows"),
        }
        .replace("Every 2th", "Every 2nd")
    }
}

fn cell(data: &ColumnData, r: usize) -> Cell {
    let number = |v: f64| {
        if is_missing(v) {
            Cell::Empty
        } else {
            Cell::Number(v)
        }
    };
    match data {
        ColumnData::Numeric(v) => v.get(r).map_or(Cell::Empty, |&v| number(v)),
        ColumnData::Text(v) => match v.get(r) {
            Some(t) if !t.is_empty() => Cell::Text(t.clone()),
            _ => Cell::Empty,
        },
        ColumnData::Mixed(v) => v.get(r).cloned().unwrap_or(Cell::Empty),
    }
}

/// Numbers and empty cells make a numeric column, anything else a Text & Numeric one.
fn column_data(cells: Vec<Cell>) -> ColumnData {
    if cells.iter().any(|c| matches!(c, Cell::Text(_))) {
        return ColumnData::Mixed(cells);
    }
    ColumnData::Numeric(
        cells
            .into_iter()
            .map(|c| match c {
                Cell::Number(v) => v,
                _ => MISSING,
            })
            .collect(),
    )
}

fn title(c: &Column) -> &str {
    if c.long_name.is_empty() {
        &c.name
    } else {
        &c.long_name
    }
}

/// The new column made of column `c`, without its name: `None` when a mean is asked of text.
pub fn reduced(c: &Column, how: Reduce) -> Option<Column> {
    let len = sheetedit::len(&c.data);
    let mut masked = Vec::new();
    let data = match how {
        Reduce::Every(n) => {
            let cells = (0..len).step_by(n.max(1)).enumerate().map(|(k, r)| {
                if c.mask.contains(r) {
                    masked.push(k as u32);
                }
                cell(&c.data, r)
            });
            let cells: Vec<Cell> = cells.collect();
            match &c.data {
                ColumnData::Text(_) => ColumnData::Text(
                    cells
                        .into_iter()
                        .map(|c| match c {
                            Cell::Text(t) => t,
                            _ => String::new(),
                        })
                        .collect(),
                ),
                _ => column_data(cells),
            }
        }
        // Masked and missing cells stay out of a mean, and so do texts.
        Reduce::Mean(n) => {
            if matches!(c.data, ColumnData::Text(_)) {
                return None;
            }
            let n = n.max(1);
            ColumnData::Numeric(
                (0..len)
                    .step_by(n)
                    .map(|first| {
                        let (mut sum, mut count) = (0.0, 0usize);
                        for r in first..len.min(first + n) {
                            if let Cell::Number(v) = cell(&c.data, r)
                                && !c.mask.contains(r)
                            {
                                sum += v;
                                count += 1;
                            }
                        }
                        if count == 0 {
                            MISSING
                        } else {
                            sum / count as f64
                        }
                    })
                    .collect(),
            )
        }
    };
    // The empty rows that padded the column to the sheet's length make no rows of the result.
    let mut data = data;
    if let ColumnData::Numeric(v) = &mut data {
        while v.last().is_some_and(|&v| is_missing(v))
            && masked.last().is_none_or(|&m| m as usize + 1 < v.len())
        {
            v.pop();
        }
    }
    Some(Column {
        long_name: c.long_name.clone(),
        units: c.units.clone(),
        comments: format!("{} of {}", how.what(), c.name),
        designation: c.designation,
        data,
        mask: Mask::new(masked),
        ..Column::default()
    })
}

/// The sheet with rows and columns exchanged. A first column that is an X or text column
/// names the new columns; the new first column holds the old column names. Every other old
/// column is a row, so each new column holds one old row.
pub fn transposed(ws: &Worksheet, comment: &str) -> Result<Worksheet, String> {
    let labels =
        ws.columns.first().is_some_and(|c| {
            c.designation == Designation::X || matches!(c.data, ColumnData::Text(_))
        }) && ws.columns.len() > 1;
    let cols = &ws.columns[usize::from(labels)..];
    let rows = sheetedit::rows(ws);
    if cols.is_empty() || rows == 0 {
        return Err("the sheet has no cells to transpose".into());
    }
    if rows > MAX_TRANSPOSE {
        return Err(format!(
            "{rows} rows would become {rows} columns; the limit is {MAX_TRANSPOSE}"
        ));
    }
    if cols.iter().any(|c| !c.mask.rows().is_empty()) {
        return Err(
            "the sheet has masked cells, and a transposed column would mix them with others".into(),
        );
    }
    let same_units = cols.iter().all(|c| c.units == cols[0].units);
    let mut out = vec![Column {
        name: sheetedit::letters(0),
        long_name: if labels {
            title(&ws.columns[0]).to_string()
        } else {
            String::new()
        },
        designation: Designation::X,
        data: ColumnData::Text(cols.iter().map(|c| title(c).to_string()).collect()),
        ..Column::default()
    }];
    for r in 0..rows {
        let long_name = if labels {
            match cell(&ws.columns[0].data, r) {
                Cell::Number(v) => format!("{v}"),
                Cell::Text(t) => t,
                Cell::Empty => String::new(),
            }
        } else {
            String::new()
        };
        out.push(Column {
            name: sheetedit::letters(r + 1),
            long_name,
            units: if same_units {
                cols[0].units.clone()
            } else {
                String::new()
            },
            comments: if r == 0 {
                comment.to_string()
            } else {
                String::new()
            },
            designation: Designation::Y,
            data: column_data(cols.iter().map(|c| cell(&c.data, r)).collect()),
            ..Column::default()
        });
    }
    Ok(Worksheet {
        name: "Sheet1".into(),
        columns: out,
    })
}

impl Viewer {
    /// Transposes the focused sheet into a new book beside it.
    pub(crate) fn transpose_sheet(&mut self) {
        let Some((book_row, sheet, _)) = self.cells_sel() else {
            return;
        };
        let (book, sheet_name) = (self.book_name(book_row), self.sheet_name(book_row, sheet));
        let Some(ws) = self.worksheet(book_row, sheet) else {
            return;
        };
        let from = format!("Transposed from {book}, {sheet_name}");
        let new = match transposed(ws, &from) {
            Ok(new) => new,
            Err(why) => {
                self.sheet_warning = Some(format!("Not transposed: {why}"));
                return;
            }
        };
        let id = self.project.next_window_id();
        let name = self.free_book_name();
        // A book the file cannot take is not made: Save would refuse it, and like an imported
        // book it is not taken out by Undo.
        if let Some(doc) = self.save.doc.as_ref() {
            let mut project = self.project.clone();
            project.root.windows.push(Window::Workbook(Workbook {
                id,
                name: name.clone(),
                label: from.clone(),
                sheets: vec![new.clone()],
            }));
            if let Some(why) = crate::save::new_book_refusal(&doc.bytes, &project, &name) {
                self.sheet_warning =
                    Some(format!("Not transposed, the file cannot hold it: {why}"));
                return;
            }
        }
        let folder = self
            .rows
            .get(book_row)
            .map(|r| r.path[..r.path.len().saturating_sub(1)].to_vec())
            .unwrap_or_default();
        let mark = self.import.made.len();
        self.add_books(
            vec![Workbook {
                id,
                name: name.clone(),
                label: from.clone(),
                sheets: vec![new],
            }],
            &folder,
        );
        self.import
            .made
            .push(crate::importview::Made::Book { id, source: from });
        self.note_imported(mark);
        self.flash = Some(format!("Transposed {book} into {name}"));
    }

    /// The columns Reduce Rows would read; `None` when none of them can give a result.
    pub(crate) fn reduce_columns(&self, how: Reduce) -> Option<(usize, usize, Vec<usize>)> {
        let t = self.target()?;
        let ws = self.worksheet(t.book_row, t.sheet)?;
        let cols: Vec<usize> = t
            .block
            .cols
            .clone()
            .filter(|&c| ws.columns.get(c).is_some_and(|c| reduced(c, how).is_some()))
            .collect();
        (!cols.is_empty()).then_some((t.book_row, t.sheet, cols))
    }

    /// New columns at the end of the sheet holding the selected ones reduced.
    pub(crate) fn reduce_rows(&mut self, how: Reduce) {
        let Some((book_row, sheet, cols)) = self.reduce_columns(how) else {
            self.sheet_warning = Some(format!("{}: select a column of numbers", how.what()));
            return;
        };
        let mut taken: BTreeSet<String> = self.taken_names(book_row, sheet);
        // Where the file has no numeric column to copy, one with gaps is Text & Numeric.
        let numeric = self.new_column_numeric(book_row, sheet);
        let opju = self.opju();
        let Some(ws) = self.worksheet(book_row, sheet) else {
            return;
        };
        let mut names = Vec::new();
        let mut ops = Vec::new();
        for (k, &c) in cols.iter().enumerate() {
            let Some(mut column) = reduced(&ws.columns[c], how) else {
                continue;
            };
            // In an `.opju` one with no gap reads back as numbers either way.
            if !numeric
                && let ColumnData::Numeric(v) = &column.data
                && (!opju || v.iter().any(|&v| is_missing(v)))
            {
                column.data = ColumnData::Mixed(
                    v.iter()
                        .map(|&v| {
                            if is_missing(v) {
                                Cell::Empty
                            } else {
                                Cell::Number(v)
                            }
                        })
                        .collect(),
                );
            }
            column.name = sheetedit::next_name(&taken);
            taken.insert(column.name.clone());
            names.push(ws.columns[c].name.clone());
            ops.push(Op::InsertColumn {
                at: ws.columns.len() + k,
                column,
            });
        }
        let label = format!("{} of {}", how.what(), names.join(", "));
        self.run_sheet(book_row, sheet, ops, &label);
    }

    /// Whether the book row is a workbook, for the menu bar.
    pub(crate) fn can_transpose(&self) -> bool {
        self.cells_sel()
            .is_some_and(|(b, _, _)| matches!(self.window(b), Some(Window::Workbook(_))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(name: &str, d: Designation, data: ColumnData) -> Column {
        Column {
            name: name.into(),
            designation: d,
            data,
            ..Column::default()
        }
    }

    #[test]
    fn transpose_names_columns_from_the_x_column() {
        let ws = Worksheet {
            name: "s".into(),
            columns: vec![
                column(
                    "A",
                    Designation::X,
                    ColumnData::Text(vec!["p".into(), "q".into()]),
                ),
                column("B", Designation::Y, ColumnData::Numeric(vec![1.0, 2.0])),
                column("C", Designation::Y, ColumnData::Numeric(vec![3.0])),
            ],
        };
        let t = transposed(&ws, "from s").unwrap();
        let names: Vec<&str> = t.columns.iter().map(|c| c.long_name.as_str()).collect();
        assert_eq!(names, vec!["A", "p", "q"]);
        assert_eq!(
            t.columns[0].data,
            ColumnData::Text(vec!["B".into(), "C".into()])
        );
        assert_eq!(t.columns[1].data, ColumnData::Numeric(vec![1.0, 3.0]));
        assert_eq!(t.columns[2].data, ColumnData::Numeric(vec![2.0, MISSING]));
    }

    #[test]
    fn mean_leaves_masked_and_missing_out_and_every_keeps_the_mask() {
        let mut c = column(
            "B",
            Designation::Y,
            ColumnData::Numeric(vec![1.0, 100.0, MISSING, 4.0, 6.0]),
        );
        c.mask = Mask::new(vec![1, 4]);
        let mean = reduced(&c, Reduce::Mean(2)).unwrap();
        assert_eq!(mean.data, ColumnData::Numeric(vec![1.0, 4.0]));
        assert_eq!(mean.comments, "Mean of every 2 rows of B");
        let every = reduced(&c, Reduce::Every(2)).unwrap();
        assert_eq!(every.data, ColumnData::Numeric(vec![1.0, MISSING, 6.0]));
        assert_eq!(every.mask.rows(), &[2]);
    }
}
