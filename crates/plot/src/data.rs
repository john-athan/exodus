use exodus_model::{
    Cell, ColumnData, ColumnRef, Folder, Graph, MISSING, Mask, MatrixBook, MatrixSheet, Project,
    Window, WindowId, Workbook,
};
use std::borrow::Cow;

/// Resolves a column reference to numbers. Missing cells hold [`MISSING`].
pub trait DataSource {
    /// The column's values, or `None` when the reference is unknown or the column is text.
    fn values(&self, column: &ColumnRef) -> Option<Cow<'_, [f64]>>;

    /// Text for a legend entry; `None` falls back to the column's short name.
    fn label(&self, _column: &ColumnRef) -> Option<String> {
        None
    }

    /// The column's cells as text, for the names of a categorical axis: text cells as they
    /// are, numbers written plainly, empty and missing cells empty. `None` for an unknown
    /// column.
    fn texts(&self, _column: &ColumnRef) -> Option<Vec<String>> {
        None
    }

    /// How many cells of the column hold text (a numeric column with a header line or notes in
    /// it); they are plotted as missing.
    fn text_cells(&self, _column: &ColumnRef) -> usize {
        0
    }

    /// The rows Origin masked in the column: drawn red and left out of lines. `None` for an
    /// unknown column or a source that keeps no masks.
    fn mask(&self, _column: &ColumnRef) -> Option<&Mask> {
        None
    }

    /// The graph with this id, for a layout page it is placed on.
    fn graph(&self, _id: WindowId) -> Option<&Graph> {
        None
    }

    /// The short name of the workbook with this id, for a layout page it is placed on.
    fn book_name(&self, _id: WindowId) -> Option<&str> {
        None
    }

    /// The column's units, for `%(?X)` and `%(?Y)` in labels.
    fn units(&self, _column: &ColumnRef) -> Option<String> {
        None
    }

    /// The column's comments, which a legend shows before its long name.
    fn comments(&self, _column: &ColumnRef) -> Option<String> {
        None
    }

    /// The matrix sheet a colour-mapped plot names (its `book` and `sheet`; the column is
    /// empty). `None` when there is no such sheet.
    fn matrix(&self, _sheet: &ColumnRef) -> Option<&MatrixSheet> {
        None
    }
}

/// A [`DataSource`] over workbooks, looked up by book, sheet and column name.
pub struct ProjectData<'a> {
    books: Vec<&'a Workbook>,
    matrices: Vec<&'a MatrixBook>,
    graphs: Vec<&'a Graph>,
}

impl<'a> ProjectData<'a> {
    pub fn from_workbooks(books: &'a [Workbook]) -> Self {
        ProjectData {
            books: books.iter().collect(),
            matrices: Vec::new(),
            graphs: Vec::new(),
        }
    }

    pub fn from_project(project: &'a Project) -> Self {
        let mut books = Vec::new();
        let mut matrices = Vec::new();
        let mut graphs = Vec::new();
        collect(&project.root, &mut books, &mut matrices, &mut graphs);
        ProjectData {
            books,
            matrices,
            graphs,
        }
    }

    fn find(&self, r: &ColumnRef) -> Option<&'a exodus_model::Column> {
        // By the book id; a reference without one looks in every book of its name.
        self.books
            .iter()
            .filter(|b| r.points_into(b.id, &b.name))
            .flat_map(|b| b.sheets.iter())
            .filter(|s| s.name == r.sheet)
            .find_map(|s| s.columns.iter().find(|c| c.name == r.column))
    }

    /// A label that is itself a link to a label of the same sheet: `cell://B[L]` is column B's
    /// long name, `[U]` its units, `[C]` its comments (`24685760__average_data_zenodo.opju`
    /// titles the axes of Graph2 so). A link not of that form stays as written.
    fn linked(&self, from: &ColumnRef, text: &str) -> String {
        let target = text.strip_prefix("cell://").and_then(|link| {
            let (column, row) = link.split_once('[')?;
            let at = self.find(&ColumnRef {
                column: column.to_string(),
                ..from.clone()
            })?;
            let label = match row {
                "L]" => &at.long_name,
                "U]" => &at.units,
                "C]" => &at.comments,
                _ => return None,
            };
            (!label.starts_with("cell://")).then(|| label.clone())
        });
        target.unwrap_or_else(|| text.to_string())
    }
}

fn collect<'a>(
    folder: &'a Folder,
    out: &mut Vec<&'a Workbook>,
    mats: &mut Vec<&'a MatrixBook>,
    graphs: &mut Vec<&'a Graph>,
) {
    for w in &folder.windows {
        match w {
            Window::Workbook(b) => out.push(b),
            Window::Matrix(m) => mats.push(m),
            Window::Graph(g) => graphs.push(g),
            _ => {}
        }
    }
    for f in &folder.folders {
        collect(f, out, mats, graphs);
    }
}

impl DataSource for ProjectData<'_> {
    fn graph(&self, id: WindowId) -> Option<&Graph> {
        self.graphs.iter().find(|g| g.id == id).copied()
    }

    fn book_name(&self, id: WindowId) -> Option<&str> {
        let book = self.books.iter().find(|b| b.id == id)?;
        Some(&book.name)
    }

    fn values(&self, column: &ColumnRef) -> Option<Cow<'_, [f64]>> {
        match &self.find(column)?.data {
            ColumnData::Numeric(v) => Some(Cow::Borrowed(v.as_slice())),
            ColumnData::Text(_) => None,
            ColumnData::Mixed(cells) => Some(Cow::Owned(
                cells
                    .iter()
                    .map(|c| match c {
                        Cell::Number(v) => *v,
                        Cell::Text(_) | Cell::Empty => MISSING,
                    })
                    .collect(),
            )),
        }
    }

    fn texts(&self, column: &ColumnRef) -> Option<Vec<String>> {
        let num = |v: f64| {
            if exodus_model::is_missing(v) || !v.is_finite() {
                String::new()
            } else {
                format!("{v}")
            }
        };
        Some(match &self.find(column)?.data {
            ColumnData::Numeric(v) => v.iter().map(|&v| num(v)).collect(),
            ColumnData::Text(v) => v.clone(),
            ColumnData::Mixed(cells) => cells
                .iter()
                .map(|c| match c {
                    Cell::Number(v) => num(*v),
                    Cell::Text(t) => t.clone(),
                    Cell::Empty => String::new(),
                })
                .collect(),
        })
    }

    fn text_cells(&self, column: &ColumnRef) -> usize {
        match self.find(column).map(|c| &c.data) {
            Some(ColumnData::Mixed(cells)) => cells
                .iter()
                .filter(|c| matches!(c, Cell::Text(t) if !t.is_empty()))
                .count(),
            _ => 0,
        }
    }

    fn mask(&self, column: &ColumnRef) -> Option<&Mask> {
        Some(&self.find(column)?.mask)
    }

    fn label(&self, column: &ColumnRef) -> Option<String> {
        let c = self.find(column)?;
        (!c.long_name.is_empty()).then(|| self.linked(column, &c.long_name))
    }

    fn units(&self, column: &ColumnRef) -> Option<String> {
        let c = self.find(column)?;
        (!c.units.is_empty()).then(|| self.linked(column, &c.units))
    }

    fn comments(&self, column: &ColumnRef) -> Option<String> {
        let c = self.find(column)?;
        (!c.comments.is_empty()).then(|| self.linked(column, &c.comments))
    }

    fn matrix(&self, sheet: &ColumnRef) -> Option<&MatrixSheet> {
        self.matrices
            .iter()
            .filter(|b| sheet.points_into(b.id, &b.name))
            .flat_map(|b| b.sheets.iter())
            .find(|s| s.name == sheet.sheet)
    }
}

#[cfg(test)]
mod linked_labels {
    use super::*;
    use exodus_model::{Column, Worksheet};

    #[test]
    fn a_label_linked_to_another_column_reads_as_that_label() {
        let column = |name: &str, long: &str, units: &str| Column {
            name: name.into(),
            long_name: long.into(),
            units: units.into(),
            ..Column::default()
        };
        let books = [Workbook {
            id: WindowId(1),
            name: "Book1".into(),
            label: String::new(),
            sheets: vec![Worksheet {
                name: "Sheet1".into(),
                columns: vec![
                    column("B", "Fiber mass", "g"),
                    column("R", "cell://B[L]", "cell://Nope[U]"),
                ],
            }],
        }];
        let data = ProjectData::from_workbooks(&books);
        let at = ColumnRef {
            book: "Book1".into(),
            book_id: WindowId(1),
            sheet: "Sheet1".into(),
            column: "R".into(),
        };
        assert_eq!(data.label(&at).as_deref(), Some("Fiber mass"));
        assert_eq!(data.units(&at).as_deref(), Some("cell://Nope[U]"));
    }
}
