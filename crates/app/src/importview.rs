//! File > Import... (Cmd-I) and files dropped on the window: the sheet drawn over the window
//! that previews the first rows of a file as they will land, with every guess (encoding,
//! delimiter, decimal separator, header lines, the type of each column) shown and open to a
//! click, and what happens after: the new workbook, sheet or columns. The reading is
//! `exodus-import`; `docs/mac-app.md` ("Import") describes the sheet.
//!
//! The responsive sheet and keyboard navigation live in `importsheet.rs`.
//! Imported workbooks and sheets are added on save. Appended columns
//! are one undoable edit. Date formatting has separate save limits.

use crate::reimport::{Ctx, Origin};
use crate::rows::{self, Kind};
use crate::save::Refused;
use crate::sheetedit::{self, Op};
use crate::view::Viewer;
use exodus_import::{
    ColType, Decimal, Delimiter, Encoding, HeaderRole, Limit, Loaded, Settings, Table,
};
use exodus_model::{Cell, ColumnData, Folder, Project, Window, WindowId, Workbook, Worksheet};
use std::path::{Path, PathBuf};

/// The most files one import takes in one go.
pub const MAX_FILES: usize = 500;

/// Where the imported data goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dest {
    NewBook,
    NewSheet,
    Append,
}

/// A table to append: its file, its number in it, its name and the table.
type AppendTable<'a> = (&'a PathBuf, usize, &'a str, &'a Table);

/// With several files: one workbook each, or one sheet each in one workbook.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Multi {
    BookPerFile,
    SheetPerFile,
}

/// What a click on the sheet sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    Enc(Encoding),
    Delim(Delimiter),
    Dec(Decimal),
    Comments,
    Headers(i32),
    Role(usize),
    Type(usize),
    Dest(Dest),
    Multi(Multi),
    File(usize),
    Sheet(usize),
    Columns(usize),
    Cancel,
    Import,
}

/// The open sheet.
pub struct ImportSheet {
    pub files: Vec<PathBuf>,
    pub settings: Settings,
    /// The file and (of a workbook) the sheet the table shows.
    pub shown: usize,
    pub sheet: usize,
    pub loaded: Result<Loaded, String>,
    pub ui: crate::importsheet::SheetUi,
}

/// What an import made that the Origin file does not hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Made {
    Book {
        id: WindowId,
        source: String,
    },
    Sheet {
        id: WindowId,
        sheet: String,
        source: String,
    },
    Dates {
        id: WindowId,
        sheet: String,
        column: String,
        source: String,
    },
}

#[derive(Default)]
pub struct ImportState {
    pub open: Option<ImportSheet>,
    pub made: Vec<Made>,
    /// The last choices, kept for the next import.
    pub dest: Option<Dest>,
    pub multi: Option<Multi>,
    /// The files imported sheets remember, to be offered again when they change.
    pub links: Vec<crate::reimport::Link>,
    /// When the files were last looked at, on the window's clock.
    pub checked: Option<f64>,
}

const DATES_WHY: &str = "the file writer cannot store a column's date format yet: the dates would come back as plain day numbers";

impl ImportState {
    /// Creating a workbook or a sheet does not go on the cell undo stack.
    /// Remember the last delivered prefix separately. A date column appended
    /// to an existing sheet already participates in undo as a column edit.
    pub fn created_since(&self, mark: usize) -> bool {
        self.made
            .iter()
            .skip(mark)
            .any(|m| matches!(m, Made::Book { .. } | Made::Sheet { .. }))
    }

    /// Whether an import made something Save writes without what the import set on it (the
    /// date format of a column).
    pub fn has_unsaved(&self, p: &Project) -> bool {
        !self.unsaved(p).is_empty()
    }

    /// The columns a re-import finds again by their names.
    pub fn columns(&self) -> Vec<(WindowId, String, String)> {
        self.links
            .iter()
            .flat_map(|l| {
                let book = WindowId(l.src.window.id);
                let sheet = &l.src.sheet;
                l.src
                    .columns
                    .iter()
                    .map(move |c| (book, sheet.clone(), c.clone()))
            })
            .collect()
    }

    /// Everything an import made that Save cannot write, each with its reason.
    pub fn unsaved(&self, p: &Project) -> Vec<Refused> {
        let name = |id: WindowId| p.root.window(id).map(|w| w.name().to_string());
        let mut out = Vec::new();
        for m in &self.made {
            match m {
                // A new workbook or sheet is written (`ProjectEdit::add_workbook`).
                Made::Book { .. } | Made::Sheet { .. } => {}
                Made::Dates {
                    id,
                    sheet,
                    column,
                    source,
                } => {
                    let there = matches!(p.root.window(*id), Some(Window::Workbook(b))
                        if b.sheets.iter().any(|s| s.name == *sheet && s.columns.iter().any(|c| c.name == *column)));
                    if let (true, Some(n)) = (there, name(*id)) {
                        out.push(Refused {
                            subject: format!("Column {column} in {n}, {sheet}"),
                            change: format!("date column imported from {source}"),
                            why: DATES_WHY.into(),
                        });
                    }
                }
            }
        }
        out
    }
}

pub(crate) fn file_name(p: &Path) -> String {
    p.file_name().map_or_else(
        || p.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    )
}

impl Viewer {
    pub fn import_open(&self) -> bool {
        self.import.open.is_some()
    }

    /// The workbook sheet the focused pane or the cell selection is in: tree row and sheet.
    pub fn import_target(&self) -> Option<(usize, usize)> {
        if let Some((b, s, _)) = self.cells_sel() {
            return Some((b, s));
        }
        let row = self.ws.focused().current()?;
        (self.rows.get(row)?.kind == Kind::Workbook).then(|| (row, self.sheet_for(row)))
    }

    /// File > Import... or files dropped: opens the sheet on these files (those it can read).
    pub fn open_import(&mut self, paths: Vec<PathBuf>) {
        // Pictures become matrices at once: there is nothing to choose.
        let (pictures, paths): (Vec<_>, Vec<_>) = paths
            .into_iter()
            .partition(|p| crate::imageimport::is_picture(p));
        if !pictures.is_empty() {
            self.import_pictures(&pictures);
            if paths.is_empty() {
                return;
            }
        }
        let total = paths.len();
        let mut files: Vec<PathBuf> = paths
            .into_iter()
            .filter(|p| exodus_import::kind_of(p).is_some())
            .collect();
        if files.is_empty() {
            self.flash = Some(
                "Nothing to import: Exodus imports .csv, .tsv, .txt, .dat, .xls, .xlsx, .png, .jpg and .tif files"
                    .into(),
            );
            return;
        }
        if files.len() > MAX_FILES {
            files.truncate(MAX_FILES);
            self.flash = Some(format!(
                "Only the first {MAX_FILES} of {total} files are imported at once"
            ));
        }
        let mut sheet = ImportSheet {
            files,
            settings: Settings::default(),
            shown: 0,
            sheet: 0,
            loaded: Err(String::new()),
            ui: Default::default(),
        };
        sheet.reload();
        self.import.open = Some(sheet);
    }

    pub(crate) fn import_dest(&self) -> Dest {
        let want = self.import.dest.unwrap_or(Dest::NewBook);
        if want != Dest::NewBook && self.import_target().is_none() {
            Dest::NewBook
        } else {
            want
        }
    }

    pub(crate) fn import_multi(&self) -> Multi {
        self.import.multi.unwrap_or(Multi::BookPerFile)
    }

    /// One click on the sheet (also what a script's `importset` does).
    pub fn press_import(&mut self, chip: Chip) {
        let dest_ok = self.import_target().is_some();
        let Some(s) = self.import.open.as_mut() else {
            return;
        };
        let resolved = s
            .loaded
            .as_ref()
            .ok()
            .and_then(|l| l.tables.get(s.sheet))
            .and_then(|t| t.1.resolved.clone());
        match chip {
            Chip::Enc(e) => s.settings.encoding = toggled(s.settings.encoding, e),
            Chip::Delim(d) => s.settings.delimiter = toggled(s.settings.delimiter, d),
            Chip::Dec(d) => s.settings.decimal = toggled(s.settings.decimal, d),
            Chip::Comments => {
                let now = resolved.as_ref().is_some_and(|r| r.skip_comments);
                s.settings.skip_comments = Some(!now);
            }
            Chip::Headers(d) => {
                if let Some(r) = &resolved {
                    let n = (r.header_lines as i32 + d).clamp(0, 20) as usize;
                    s.settings.header_lines = Some(n);
                    let mut roles = r.roles.clone();
                    roles.resize(n, HeaderRole::Skip);
                    s.settings.roles = Some(roles);
                }
            }
            Chip::Role(i) => {
                let mut roles = resolved.map(|r| r.roles).unwrap_or_else(|| {
                    s.loaded
                        .as_ref()
                        .ok()
                        .and_then(|l| l.tables.get(s.sheet))
                        .map(|t| t.1.roles())
                        .unwrap_or_default()
                });
                if let Some(r) = roles.get_mut(i) {
                    *r = r.next();
                }
                s.settings.roles = Some(roles);
            }
            Chip::Type(c) => {
                if s.settings.types.len() <= c {
                    s.settings.types.resize(c + 1, None);
                }
                let shown = s
                    .loaded
                    .as_ref()
                    .ok()
                    .and_then(|l| l.tables.get(s.sheet))
                    .and_then(|t| t.1.columns.get(c))
                    .map_or(ColType::Text, |col| col.ty);
                s.settings.types[c] = Some(ColType::cycle(shown));
            }
            Chip::Dest(d) => {
                if d != Dest::NewBook && !dest_ok {
                    self.flash =
                        Some("Click a worksheet first: that is where the data is added".into());
                    return;
                }
                self.import.dest = Some(d);
                return;
            }
            Chip::Multi(m) => {
                self.import.multi = Some(m);
                return;
            }
            Chip::File(i) => {
                s.shown = i.min(s.files.len() - 1);
                s.sheet = 0;
                s.ui.col = 0;
            }
            Chip::Columns(i) => {
                s.ui.col = i;
                return;
            }
            Chip::Sheet(i) => {
                s.sheet = i;
                s.ui.col = 0;
                return;
            }
            Chip::Cancel => {
                self.import.open = None;
                return;
            }
            Chip::Import => {
                if s.loaded.is_ok() {
                    self.run_import();
                }
                return;
            }
        }
        s.reload();
    }

    /// Imports every file of the open sheet as its settings say, and closes the sheet.
    pub fn run_import(&mut self) {
        let Some(sheet) = self.import.open.take() else {
            return;
        };
        let mut problems: Vec<String> = Vec::new();
        let mut loaded: Vec<(PathBuf, Loaded)> = Vec::new();
        // A file's stamp is taken before it is read, so a change during the read is seen.
        let stamps: Vec<(PathBuf, Option<crate::reimport::Stamp>)> = sheet
            .files
            .iter()
            .map(|f| (f.clone(), crate::reimport::stamp_of(f)))
            .collect();
        let ctx = crate::reimport::Ctx {
            settings: &sheet.settings,
            stamps: &stamps,
        };
        for f in &sheet.files {
            match exodus_import::load(f, &sheet.settings, Limit::FULL) {
                Ok(l) => loaded.push((f.clone(), l)),
                Err(e) => problems.push(format!("{}: not imported: {e}", file_name(f))),
            }
        }
        for (f, l) in &loaded {
            problems.extend(l.notes.iter().map(|n| format!("{}: {n}", file_name(f))));
            for (name, t) in &l.tables {
                let tag = if l.tables.len() > 1 {
                    format!("{} ({name})", file_name(f))
                } else {
                    file_name(f)
                };
                problems.extend(t.problems.iter().map(|p| format!("{tag}: {p}")));
            }
        }
        let mark = self.import.made.len();
        let dest = self.import_dest();
        let multi = self.import_multi();
        if loaded.is_empty() {
            self.reader_warnings.extend(problems.clone());
            self.flash = Some(format!(
                "Nothing was imported: {}",
                problems
                    .first()
                    .map_or("no file could be read", String::as_str)
            ));
            return;
        }
        let made = match dest {
            Dest::Append => {
                let tables: Vec<AppendTable<'_>> = loaded
                    .iter()
                    .flat_map(|(f, l)| {
                        l.tables
                            .iter()
                            .enumerate()
                            .map(move |(i, t)| (f, i, t.0.as_str(), &t.1))
                    })
                    .collect();
                self.import_append(&tables, &ctx)
            }
            Dest::NewSheet => self.import_sheets(&loaded, true, &ctx),
            Dest::NewBook => match multi {
                Multi::SheetPerFile if loaded.len() > 1 => self.import_sheets(&loaded, false, &ctx),
                _ => {
                    let mut parts = Vec::new();
                    for (f, l) in &loaded {
                        parts.push(self.import_book(f, l, &ctx));
                    }
                    parts.join("; ")
                }
            },
        };
        self.note_imported(mark);
        self.reader_warnings.extend(problems.iter().cloned());
        let n = problems.len();
        self.flash = Some(if n == 0 {
            format!("Imported {made}")
        } else {
            format!(
                "Imported {made}; {} noted (W lists them)",
                crate::draw::plural(n, "problem", "problems")
            )
        });
        self.data_rev += 1;
    }

    // -- making the windows ----------------------------------------------------------------

    fn all_names(&self) -> Vec<String> {
        fn go(f: &Folder, out: &mut Vec<String>) {
            for w in &f.windows {
                out.push(w.name().to_ascii_lowercase());
            }
            for s in &f.folders {
                go(s, out);
            }
        }
        let mut out = Vec::new();
        go(&self.project.root, &mut out);
        out
    }

    pub(crate) fn free_book_name(&self) -> String {
        let taken = self.all_names();
        (1..)
            .map(|n| format!("Book{n}"))
            .find(|n| !taken.contains(&n.to_ascii_lowercase()))
            .expect("an unused name exists")
    }

    /// Adds `books` to the folder on show and brings the tree, the panes and the history up to
    /// date; the first new book opens in the focused pane.
    pub(crate) fn add_books(
        &mut self,
        books: Vec<Workbook>,
        folder_path: &[usize],
    ) -> Vec<WindowId> {
        let old_rows = std::mem::take(&mut self.rows);
        let mut ids = Vec::new();
        {
            let mut f = &mut self.project.root;
            for &i in folder_path {
                if i < f.folders.len() {
                    f = &mut f.folders[i];
                }
            }
            for b in books {
                for ws in &b.sheets {
                    self.history.track_import(b.id, &ws.name);
                }
                ids.push(b.id);
                f.windows.push(Window::Workbook(b));
            }
        }
        let new_rows = rows::flatten(&self.project);
        let index: std::collections::HashMap<(Vec<usize>, bool), usize> = new_rows
            .iter()
            .enumerate()
            .map(|(i, r)| ((r.path.clone(), r.is_window), i))
            .collect();
        // Books go to the end of their folder's windows: no old window moves inside it, only
        // the rows of the folders below change number.
        let map = |r: usize| -> Option<usize> {
            let o = old_rows.get(r)?;
            index.get(&(o.path.clone(), o.is_window)).copied()
        };
        self.history.renumber(&mut |r| map(r).unwrap_or(r));
        self.renumber_rows(&map);
        self.rows = new_rows;
        if let Some(&first) = ids.first()
            && let Some(row) = self.row_of(first)
        {
            self.ws.open(row);
        }
        ids
    }

    fn import_book(&mut self, file: &Path, l: &Loaded, ctx: &Ctx<'_>) -> String {
        let id = self.project.next_window_id();
        let source = file_name(file);
        let stem = file
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
        let mut sheets: Vec<Worksheet> = Vec::new();
        let mut dates: Vec<(String, String)> = Vec::new();
        for (name, t) in &l.tables {
            let base = if l.tables.len() == 1 {
                exodus_import::sheet_name_of(&stem)
            } else {
                exodus_import::sheet_name_of(name)
            };
            let sname = unique(&base, sheets.iter().map(|s| s.name.as_str()));
            let (ws, d) = t.worksheet(&sname, &t.roles());
            dates.extend(d.into_iter().map(|c| (sname.clone(), c)));
            sheets.push(ws);
        }
        let name = self.free_book_name();
        let book_sheets = sheets.clone();
        let book = Workbook {
            id,
            name: name.clone(),
            label: source.clone(),
            sheets,
        };
        let rows: usize = l.tables.iter().map(|t| t.1.rows).sum();
        let folder = self.folder.clone();
        self.add_books(vec![book], &folder);
        for (s, c) in dates {
            self.date_cols.insert((id, s.clone(), c.clone()));
            self.import.made.push(Made::Dates {
                id,
                sheet: s,
                column: c,
                source: source.clone(),
            });
        }
        self.import.made.push(Made::Book {
            id,
            source: source.clone(),
        });
        for (i, ((tname, _), ws)) in l.tables.iter().zip(&book_sheets).enumerate() {
            self.remember(
                ctx,
                Origin {
                    book: id,
                    sheet: &ws.name,
                    dest: Dest::NewBook,
                    file,
                    table: i,
                    table_name: tname,
                    columns: ws.columns.iter().map(|c| c.name.clone()).collect(),
                },
            );
        }
        format!("{source} as {name} ({} rows)", rows)
    }

    /// Sheets into the focused book (`into_focused`), or one new book holding a sheet per file.
    fn import_sheets(
        &mut self,
        loaded: &[(PathBuf, Loaded)],
        into_focused: bool,
        ctx: &Ctx<'_>,
    ) -> String {
        let source = if loaded.len() == 1 {
            file_name(&loaded[0].0)
        } else {
            format!("{} files", loaded.len())
        };
        let mut made = Vec::new();
        let (id, existing): (WindowId, Vec<String>) = if into_focused {
            let Some((row, _)) = self.import_target() else {
                return "nothing: no book is focused".into();
            };
            match self.window(row) {
                Some(Window::Workbook(b)) => {
                    (b.id, b.sheets.iter().map(|s| s.name.clone()).collect())
                }
                _ => return "nothing: no book is focused".into(),
            }
        } else {
            (self.project.next_window_id(), Vec::new())
        };
        let mut names: Vec<String> = existing;
        let mut sheets: Vec<(Worksheet, Vec<String>)> = Vec::new();
        // Where each sheet came from: its file and the table of it.
        let mut origins: Vec<(&Path, usize, &str)> = Vec::new();
        for (f, l) in loaded {
            let stem = f
                .file_stem()
                .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
            for (ti, (name, t)) in l.tables.iter().enumerate() {
                origins.push((f.as_path(), ti, name.as_str()));
                let base = if l.tables.len() == 1 {
                    exodus_import::sheet_name_of(&stem)
                } else {
                    exodus_import::sheet_name_of(&format!("{stem} {name}"))
                };
                let sname = unique(&base, names.iter().map(String::as_str));
                names.push(sname.clone());
                sheets.push(t.worksheet(&sname, &t.roles()));
                made.push((sname, file_name(f)));
            }
        }
        let rows: usize = loaded
            .iter()
            .flat_map(|(_, l)| l.tables.iter())
            .map(|t| t.1.rows)
            .sum();
        if into_focused {
            let Some(Window::Workbook(b)) = self.project.root.window_mut(id) else {
                return "nothing".into();
            };
            for (ws, _) in &sheets {
                self.history.track_import(id, &ws.name);
                b.sheets.push(ws.clone());
            }
            let n = b.name.clone();
            if let Some(row) = self.row_of(id) {
                self.sheet_changed(row);
            }
            for ((ws, dates), (sname, src)) in sheets.iter().zip(&made) {
                for c in dates {
                    self.date_cols.insert((id, ws.name.clone(), c.clone()));
                    self.import.made.push(Made::Dates {
                        id,
                        sheet: ws.name.clone(),
                        column: c.clone(),
                        source: src.clone(),
                    });
                }
                self.import.made.push(Made::Sheet {
                    id,
                    sheet: sname.clone(),
                    source: src.clone(),
                });
            }
            self.remember_sheets(ctx, id, Dest::NewSheet, &sheets, &origins);
            format!(
                "{source} as {} new sheets of {n} ({rows} rows)",
                sheets.len()
            )
        } else {
            let name = self.free_book_name();
            let book = Workbook {
                id,
                name: name.clone(),
                label: source.clone(),
                sheets: sheets.iter().map(|(w, _)| w.clone()).collect(),
            };
            let folder = self.folder.clone();
            self.add_books(vec![book], &folder);
            for (ws, dates) in &sheets {
                for c in dates {
                    self.date_cols.insert((id, ws.name.clone(), c.clone()));
                    self.import.made.push(Made::Dates {
                        id,
                        sheet: ws.name.clone(),
                        column: c.clone(),
                        source: source.clone(),
                    });
                }
            }
            self.import.made.push(Made::Book {
                id,
                source: source.clone(),
            });
            self.remember_sheets(ctx, id, Dest::NewBook, &sheets, &origins);
            format!("{source} as {name}, a sheet each ({rows} rows)")
        }
    }

    /// Columns after the last of the focused sheet, as one undoable edit the file can hold.
    fn import_append(&mut self, tables: &[AppendTable<'_>], ctx: &Ctx<'_>) -> String {
        let Some((row, sheet)) = self.import_target() else {
            return "nothing: no sheet is focused".into();
        };
        let numeric = self.new_column_numeric(row, sheet);
        let Some(ws) = self.worksheet(row, sheet) else {
            return "nothing: no sheet is focused".into();
        };
        let mut taken = self.taken_names(row, sheet);
        let mut at = ws.columns.len();
        let (id, sname) = (self.window_id(row), ws.name.clone());
        let mut ops: Vec<Op> = Vec::new();
        let mut dates: Vec<(String, String)> = Vec::new();
        // The names each table's columns got, to remember them.
        let mut made_names: Vec<Vec<String>> = Vec::new();
        for (f, _, _, t) in tables {
            let (w, d) = t.worksheet("", &t.roles());
            let mut names = Vec::new();
            for mut c in w.columns {
                let name = sheetedit::next_name(&taken);
                taken.insert(name.clone());
                names.push(name.clone());
                if d.contains(&c.name) {
                    dates.push((name.clone(), file_name(f)));
                }
                c.name = name;
                // Where the file stores numbers as Text & Numeric, the new column is that
                // here too, so the window shows what a save and a reopen give.
                if !numeric && let ColumnData::Numeric(v) = &c.data {
                    c.data = ColumnData::Mixed(v.iter().map(|&x| Cell::Number(x)).collect());
                }
                // The first column of a table is X in a new book; beside others it is Y.
                c.designation = exodus_model::Designation::Y;
                ops.push(Op::InsertColumn { at, column: c });
                at += 1;
            }
            made_names.push(names);
        }
        let n = ops.len();
        let label = format!("Import {}", crate::draw::plural(n, "column", "columns"));
        if !self.run_sheet(row, sheet, ops, &label) {
            return "nothing: the sheet refused the columns".into();
        }
        for (c, src) in dates {
            self.date_cols.insert((id, sname.clone(), c.clone()));
            self.import.made.push(Made::Dates {
                id,
                sheet: sname.clone(),
                column: c,
                source: src,
            });
        }
        for ((f, ti, tname, _), columns) in tables.iter().zip(made_names) {
            self.remember(
                ctx,
                Origin {
                    book: id,
                    sheet: &sname,
                    dest: Dest::Append,
                    file: f,
                    table: *ti,
                    table_name: tname,
                    columns,
                },
            );
        }
        let first = at - n;
        self.select_cells(row, sheet, crate::gridsel::GridSel::columns(first, at - 1));
        format!(
            "{} appended to {}",
            crate::draw::plural(n, "column", "columns"),
            self.sheet_name(row, sheet)
        )
    }

    /// Remembers each of `sheets` (just made in book `id`) with the file and table it came from.
    fn remember_sheets(
        &mut self,
        ctx: &Ctx<'_>,
        id: WindowId,
        dest: Dest,
        sheets: &[(Worksheet, Vec<String>)],
        origins: &[(&Path, usize, &str)],
    ) {
        for ((ws, _), (file, table, table_name)) in sheets.iter().zip(origins) {
            self.remember(
                ctx,
                Origin {
                    book: id,
                    sheet: &ws.name,
                    dest,
                    file,
                    table: *table,
                    table_name,
                    columns: ws.columns.iter().map(|c| c.name.clone()).collect(),
                },
            );
        }
    }

    /// The preview's state as text, for scripts: what was guessed and what the table holds.
    pub fn import_info(&self) -> String {
        let Some(s) = self.import.open.as_ref() else {
            return "import: closed".into();
        };
        let mut out = String::new();
        out.push_str(&format!(
            "import: {} files, previewing {}\n",
            s.files.len(),
            file_name(&s.files[s.shown])
        ));
        match &s.loaded {
            Err(e) => out.push_str(&format!("import error: {e}\n")),
            Ok(l) => {
                let Some((name, t)) = l.tables.get(s.sheet) else {
                    return out;
                };
                out.push_str(&format!(
                    "import sheet: {name}, {} rows, {} columns\n",
                    t.rows,
                    t.columns.len()
                ));
                if let Some(r) = &t.resolved {
                    out.push_str(&format!(
                        "import guess: encoding {} delimiter {} decimal {} headers {} comments {}\n",
                        r.encoding.label(),
                        r.delimiter.label(),
                        if r.decimal == Decimal::Comma { "Comma" } else { "Point" },
                        r.header_lines,
                        r.skip_comments
                    ));
                    out.push_str(&format!(
                        "import roles: {}\n",
                        r.roles
                            .iter()
                            .map(|r| r.label())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
                for (i, c) in t.columns.iter().enumerate() {
                    let (long, units, _) = t.labels(&t.roles(), i);
                    out.push_str(&format!(
                        "import column {}: {}{} \"{long}\" \"{units}\"\n",
                        exodus_import::column_name(i),
                        c.ty.label(),
                        if c.mixed { " (mixed)" } else { "" }
                    ));
                }
                for p in &t.problems {
                    out.push_str(&format!("import note: {p}\n"));
                }
                for n in &l.notes {
                    out.push_str(&format!("import note: {n}\n"));
                }
            }
        }
        out
    }
}

impl ImportSheet {
    fn reload(&mut self) {
        let f = &self.files[self.shown.min(self.files.len() - 1)];
        self.loaded = exodus_import::load(f, &self.settings, Limit::PREVIEW);
        if let Ok(l) = &self.loaded
            && self.sheet >= l.tables.len()
        {
            self.sheet = 0;
        }
    }
}

/// A setting clicked: set to `v`, or back to the guess when it was `v` already.
fn toggled<T: PartialEq + Copy>(cur: Option<T>, v: T) -> Option<T> {
    if cur == Some(v) { None } else { Some(v) }
}

/// `base`, or `base 2`, `base 3`, until no name in `taken` is it (names compare without case).
fn unique<'a>(base: &str, taken: impl Iterator<Item = &'a str> + Clone) -> String {
    let t = |n: &str| taken.clone().any(|x| x.eq_ignore_ascii_case(n));
    if !t(base) {
        return base.to_string();
    }
    (2..)
        .map(|k| format!("{base} {k}"))
        .find(|n| !t(n))
        .expect("an unused name exists")
}

/// The index of the column a letter names (`A` is 0, `AA` is 26).
pub fn column_index(letters: &str) -> Option<usize> {
    if letters.is_empty() || !letters.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    Some(
        letters
            .bytes()
            .fold(0usize, |a, b| a * 26 + usize::from(b - b'A') + 1)
            - 1,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_made_unique_without_case() {
        let taken = ["Data", "data 2"];
        assert_eq!(unique("Data", taken.iter().copied()), "Data 3");
        assert_eq!(unique("Other", taken.iter().copied()), "Other");
    }
}
