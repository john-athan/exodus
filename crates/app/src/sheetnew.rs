//! Insert Sheet: an empty sheet with an X and a Y column at the end of a workbook, one undo
//! step. Save writes it as it writes the sheets of fits and imports
//! (`docs/format/new-windows.md`); what that cannot take is refused before the sheet is made.

use crate::edit::Command;
use crate::interact::ProjectAxes;
use crate::sheetedit::{self, SheetChange};
use crate::view::Viewer;
use exodus_model::{Designation, Window, Worksheet};

/// The new sheet, named `Sheet<n>` as no sheet of the book is.
fn empty_sheet(sheets: &[Worksheet]) -> Worksheet {
    let name = (sheets.len() + 1..)
        .map(|n| format!("Sheet{n}"))
        .find(|n| !sheets.iter().any(|s| s.name.eq_ignore_ascii_case(n)))
        .expect("a free name");
    let column = |name: &str, designation| {
        let mut c = sheetedit::new_column_of(name.to_string(), true);
        c.designation = designation;
        c
    };
    Worksheet {
        name,
        columns: vec![column("A", Designation::X), column("B", Designation::Y)],
    }
}

/// The new sheet as the file `bytes` gives it back after writing it into the workbook `book`,
/// which says what kind its empty columns are there. `None` when the file holds no such book
/// (a book made here is written whole). `Err`: why it cannot take the sheet, in the writer's
/// words.
fn as_written(bytes: Vec<u8>, book: &str, sheet: &Worksheet) -> Result<Option<Worksheet>, String> {
    let tried = || -> exodus_opj::Result<Option<Worksheet>> {
        let mut pe = exodus_opj::ProjectEdit::open(bytes)?;
        let id = (pe.original().project.root.all_windows().iter())
            .find(|w| w.name() == book)
            .map(|w| w.id());
        let Some(id) = id else { return Ok(None) };
        pe.add_sheet(id, &crate::save::new_sheets(std::slice::from_ref(sheet))[0])?;
        let read = exodus_opj::read_project(&pe.to_bytes()?)?.project;
        Ok(match read.root.window(id) {
            Some(Window::Workbook(b)) => b.sheets.last().cloned(),
            _ => None,
        })
    };
    tried().map_err(|e| crate::save::plain(&crate::save::edit_message(&e)))
}

impl Viewer {
    /// Adds an empty sheet to the workbook at tree row `row` and shows it.
    pub fn insert_sheet(&mut self, row: usize) {
        self.context_menu = None;
        self.commit_or_drop();
        let Some(Window::Workbook(b)) = self.window(row) else {
            self.flash = Some("A sheet is inserted into a workbook".into());
            return;
        };
        let mut added = empty_sheet(&b.sheets);
        let Some(first) = b.sheets.first().map(|s| s.name.clone()) else {
            return;
        };
        let (book, book_id, at) = (b.name.clone(), b.id, b.sheets.len());
        if let Some(bytes) = self.file_bytes() {
            match as_written(bytes.to_vec(), &book, &added) {
                Ok(Some(back)) => {
                    for (c, read) in added.columns.iter_mut().zip(back.columns) {
                        c.data = read.data;
                    }
                }
                Ok(None) => {}
                Err(why) => {
                    self.sheet_warning = Some(format!("Insert Sheet refused: {why}"));
                    self.flash = None;
                    return;
                }
            }
        }
        let label = format!("Insert sheet {}", added.name);
        self.history.track_import(book_id, &added.name);
        let change = SheetChange {
            book_row: row,
            sheet: 0,
            book_id,
            book,
            sheet_name: first,
            ops: Vec::new(),
            new_sheet: Some(Box::new(added)),
        };
        let cmd = Command {
            label: label.clone(),
            changes: Vec::new(),
            fit: None,
            sheet: Some(Box::new(change)),
            graph: None,
            style: None,
            tree: None,
        };
        let mut store = ProjectAxes {
            project: &mut self.project,
            rows: &self.rows,
            fits: &mut self.fits,
        };
        self.history.run(&mut store, cmd);
        self.sheet_changed(row);
        self.show_sheet(row, at);
        self.flash = Some(label);
    }
}
