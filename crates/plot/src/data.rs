use ordinate_model::{Cell, ColumnData, ColumnRef, Folder, MISSING, Project, Window, Workbook};
use std::borrow::Cow;

/// Resolves a column reference to numbers. Missing cells hold [`MISSING`].
pub trait DataSource {
    /// The column's values, or `None` when the reference is unknown or the column is text.
    fn values(&self, column: &ColumnRef) -> Option<Cow<'_, [f64]>>;

    /// Text for a legend entry; `None` falls back to the column's short name.
    fn label(&self, _column: &ColumnRef) -> Option<String> {
        None
    }

    /// The column's units, for `%(?X)` and `%(?Y)` in labels.
    fn units(&self, _column: &ColumnRef) -> Option<String> {
        None
    }
}

/// A [`DataSource`] over workbooks, looked up by book, sheet and column name.
pub struct ProjectData<'a> {
    books: Vec<&'a Workbook>,
}

impl<'a> ProjectData<'a> {
    pub fn from_workbooks(books: &'a [Workbook]) -> Self {
        ProjectData {
            books: books.iter().collect(),
        }
    }

    pub fn from_project(project: &'a Project) -> Self {
        let mut books = Vec::new();
        collect(&project.root, &mut books);
        ProjectData { books }
    }

    fn find(&self, r: &ColumnRef) -> Option<&'a ordinate_model::Column> {
        // Book names are unique within a folder only: look in every book of that name.
        self.books
            .iter()
            .filter(|b| b.name == r.book)
            .flat_map(|b| b.sheets.iter())
            .filter(|s| s.name == r.sheet)
            .find_map(|s| s.columns.iter().find(|c| c.name == r.column))
    }
}

fn collect<'a>(folder: &'a Folder, out: &mut Vec<&'a Workbook>) {
    for w in &folder.windows {
        if let Window::Workbook(b) = w {
            out.push(b);
        }
    }
    for f in &folder.folders {
        collect(f, out);
    }
}

impl DataSource for ProjectData<'_> {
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

    fn label(&self, column: &ColumnRef) -> Option<String> {
        let c = self.find(column)?;
        (!c.long_name.is_empty()).then(|| c.long_name.clone())
    }

    fn units(&self, column: &ColumnRef) -> Option<String> {
        let c = self.find(column)?;
        (!c.units.is_empty()).then(|| c.units.clone())
    }
}
