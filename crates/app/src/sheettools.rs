//! Everyday worksheet commands and what the window keeps for them. The commands come from the
//! menu bar ([`Action`]) and the sheet's context menus ([`ToolCmd`]); this file joins them to
//! the pure modules (`sheetexport.rs`, ...).

use crate::ctxmenu::{Items, MenuCmd, MenuItem};
use crate::gridsel::Shape;
use crate::paint::{mono, sans};
use crate::platform::{Action, MenuState, Request};
use crate::saveview::Purpose;
use crate::selection::Selection;
use crate::sheetedit::{self, Op};
use crate::sheetexport::{Labels, Sep, Source};
use crate::sheetlive;
use crate::sheetreshape::Reduce;
use crate::sheetsort::{self, Key};
use crate::view::Viewer;
use exodus_model::{Cell, ColumnData, Window, WindowId, Worksheet, is_missing};
use exodus_scene::{Color, Point, TextMetrics};
use std::ops::Range;
use std::path::{Path, PathBuf};

/// Which header rows Export and Copy With Labels write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelRow {
    LongName,
    Units,
    Comments,
}

/// A context menu item of this module.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ToolCmd {
    Export(Sep),
    ToggleLabel(LabelRow),
    CopyWithLabels,
    Sort(SortWhat, bool),
    Mask(bool),
    Fill(crate::sheetfill::Fill),
    RemoveDuplicates,
    Transpose,
    ReduceRows(Reduce),
    Move(Shift),
    /// Mask or unmask the data points a graph's menu was opened on.
    MaskPoints(bool),
}

/// Where a column goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shift {
    First,
    Left,
    Right,
    Last,
}

/// What a sort moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SortWhat {
    /// Every row, keyed by the selected columns, left to right.
    Sheet,
    /// The cells of the selected columns only; the others stay.
    Columns,
    /// The selected rows, keyed by the column of the cursor.
    Rows,
}

/// An export waiting for the save panel.
#[derive(Clone, Debug)]
struct Pending {
    book: WindowId,
    sheet: usize,
    rows: Range<usize>,
    cols: Range<usize>,
    whole: bool,
    sep: Sep,
}

#[derive(Debug, Default)]
pub struct Tools {
    pub labels: Labels,
    /// Where the header row choice is kept between runs; `None` in scripts and tests, which
    /// keep it for the window only.
    pub prefs: Option<PathBuf>,
    /// The Find and Replace or Go to Row bar, when open (`sheetfind.rs`).
    pub find: Option<crate::sheetfind::Bar>,
    /// What [`ToolCmd::MaskPoints`] acts on: book row, sheet, columns, rows.
    pub points: Option<(usize, usize, Vec<usize>, Vec<usize>)>,
    pending: Option<Pending>,
}

/// The preferences file of this machine, `None` where there is no such place.
pub fn prefs_path() -> Option<PathBuf> {
    if cfg!(target_os = "macos") {
        let home = std::env::var_os("HOME")?;
        Some(Path::new(&home).join("Library/Application Support/Exodus/export-labels"))
    } else if cfg!(windows) {
        let data = std::env::var_os("APPDATA")?;
        Some(Path::new(&data).join("Exodus/export-labels"))
    } else {
        None
    }
}

/// What rows `from..to` of columns `cols` hold, in no order: the number of rows that hold
/// something and the sum of their hashes.
fn values_in(ws: &Worksheet, cols: &[usize], (from, to): (usize, usize)) -> (usize, u64) {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let (mut rows, mut sum) = (0, 0u64);
    for r in from..to {
        let mut h = DefaultHasher::new();
        let mut any = false;
        for &c in cols {
            let number = |x: &f64| (!is_missing(*x)).then(|| x.to_bits());
            let (n, t) = match &ws.columns[c].data {
                ColumnData::Numeric(v) => (v.get(r).and_then(number), None),
                ColumnData::Text(v) => (None, v.get(r).filter(|t| !t.is_empty())),
                ColumnData::Mixed(v) => match v.get(r) {
                    Some(Cell::Number(x)) => (number(x), None),
                    Some(Cell::Text(t)) => (None, Some(t)),
                    _ => (None, None),
                },
            };
            any |= n.is_some() || t.is_some();
            (n, t).hash(&mut h);
        }
        if any {
            rows += 1;
            sum = sum.wrapping_add(h.finish());
        }
    }
    (rows, sum)
}

/// What a sort moves and by what.
struct SortArea {
    book_row: usize,
    sheet: usize,
    rows: Range<usize>,
    cols: Range<usize>,
    keys: Range<usize>,
}

/// A rectangle of one sheet: the tree row of its book, the sheet, rows and columns.
pub(crate) struct Area {
    pub book_row: usize,
    pub sheet: usize,
    pub rows: Range<usize>,
    pub cols: Range<usize>,
    /// The whole sheet, not a selection in it.
    pub whole: bool,
}

impl Viewer {
    /// Loads the header row choice from the preferences file, where there is one.
    pub fn load_prefs(&mut self, path: Option<PathBuf>) {
        if let Some(text) = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok()) {
            self.tools.labels = Labels::read(&text);
        }
        self.tools.prefs = path;
    }

    /// What Export Sheet and Copy With Labels take: a selection of more than one cell, else the
    /// whole sheet of the focused grid. With `cell`, a single selected cell is a selection too.
    pub(crate) fn sheet_area(&mut self, cell: bool) -> Option<Area> {
        let (book_row, sheet) = self.focused_sheet()?;
        let win = self.window(book_row)?;
        let t = crate::table::of_window(win, sheet)?;
        let mut a = Area {
            book_row,
            sheet,
            rows: 0..t.rows,
            cols: 0..t.heads.len(),
            whole: true,
        };
        match &self.sel {
            Selection::Cells { .. } => {
                if let Some((b, s, sel)) = self.cells_sel()
                    && (b, s) == (book_row, sheet)
                    && (cell || !sel.is_single())
                {
                    let block = sel.block(t.rows, t.heads.len());
                    let rows = block.rows.start..block.rows.end.min(t.rows);
                    let whole = sel.shape != Shape::Rows && rows == a.rows && block.cols == a.cols;
                    a.rows = rows;
                    a.cols = block.cols;
                    a.whole = whole;
                }
            }
            Selection::Rows {
                book,
                sheet: name,
                rows,
            } if *book == t.book_id && *name == t.sheet => {
                // Rows picked on a graph: one run of them, else the whole sheet.
                if let (Some(&first), Some(&last)) = (rows.first(), rows.last())
                    && last - first + 1 == rows.len()
                    && first < t.rows
                {
                    a.rows = first..(last + 1).min(t.rows);
                    a.whole = false;
                }
            }
            _ => {}
        }
        Some(a)
    }

    /// The text of `a` with the header rows.
    fn area_text(&self, a: &Area, sep: Sep) -> Option<String> {
        match self.window(a.book_row)? {
            Window::Workbook(b) => {
                let ws = b.sheets.get(a.sheet)?;
                let dates = (0..ws.columns.len())
                    .map(|c| {
                        self.is_date_col(a.book_row, a.sheet, c)
                            .then(|| self.any_time(a.book_row, a.sheet, c))
                    })
                    .collect();
                let src = Source {
                    ws,
                    rows: a.rows.clone(),
                    cols: a.cols.clone(),
                    dates,
                    reports: Some((&self.reports, &b.name)),
                };
                let src = if a.whole { src.trimmed() } else { src };
                Some(src.write(sep, self.tools.labels))
            }
            Window::Matrix(m) => Some(crate::sheetexport::matrix(m.sheets.get(a.sheet)?, sep)),
            _ => None,
        }
    }

    /// File > Export Sheet: asks where, in the save panel.
    pub fn begin_export_sheet(&mut self, sep: Sep) {
        let Some(a) = self.sheet_area(false) else {
            self.flash = Some("Export needs a worksheet in focus".into());
            return;
        };
        let (book, sheet) = (
            self.book_name(a.book_row),
            self.sheet_name(a.book_row, a.sheet),
        );
        let name = format!(
            "{}_{}.{}",
            crate::sheetexport::file_part(&book),
            crate::sheetexport::file_part(&sheet),
            sep.extension()
        );
        self.tools.pending = Some(Pending {
            book: self.window_id(a.book_row),
            sheet: a.sheet,
            rows: a.rows,
            cols: a.cols,
            whole: a.whole,
            sep,
        });
        self.save.requests.push(Request::SavePanel {
            directory: self
                .save
                .doc
                .as_ref()
                .and_then(|d| d.path.parent().map(Path::to_path_buf)),
            name,
            extension: sep.extension().to_string(),
        });
        self.save.panel = Some(Purpose::ExportSheet);
    }

    /// The save panel of a sheet export closed with `chosen` (or was cancelled).
    pub fn sheet_export_done(&mut self, chosen: Option<PathBuf>) {
        let (Some(p), Some(chosen)) = (self.tools.pending.take(), chosen) else {
            return;
        };
        let target = crate::save::target_path(&chosen, p.sep.extension());
        let text = self.row_of(p.book).and_then(|book_row| {
            self.area_text(
                &Area {
                    book_row,
                    sheet: p.sheet,
                    rows: p.rows.clone(),
                    cols: p.cols.clone(),
                    whole: p.whole,
                },
                p.sep,
            )
        });
        self.flash = Some(match text {
            None => "Nothing was exported: the sheet is gone".into(),
            Some(text) => match crate::save::write_atomic(&target, text.as_bytes()) {
                Ok(()) => format!("Exported {} columns to {}", p.cols.len(), target.display()),
                Err(e) => format!("Nothing was exported: {}: {e}", target.display()),
            },
        });
    }

    /// Edit > Copy With Labels: the selected cells with the header rows, tab separated.
    pub fn copy_with_labels(&mut self) -> Option<String> {
        let a = self.sheet_area(true)?;
        let text = self.area_text(&a, Sep::Tab)?;
        self.flash = Some(format!(
            "Copied {} rows and {} columns with their labels",
            a.rows.len(),
            a.cols.len()
        ));
        Some(text)
    }

    fn label_on(&self, row: LabelRow) -> bool {
        let l = self.tools.labels;
        match row {
            LabelRow::LongName => l.long_name,
            LabelRow::Units => l.units,
            LabelRow::Comments => l.comments,
        }
    }

    fn toggle_label(&mut self, row: LabelRow) {
        let l = &mut self.tools.labels;
        let on = match row {
            LabelRow::LongName => &mut l.long_name,
            LabelRow::Units => &mut l.units,
            LabelRow::Comments => &mut l.comments,
        };
        *on = !*on;
        if let Some(path) = &self.tools.prefs {
            let kept = path
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(path, self.tools.labels.write()));
            if let Err(e) = kept {
                self.sheet_warning = Some(format!("The choice is not kept: {e}"));
            }
        }
    }

    /// The export and copy items of a sheet's context menu.
    pub(crate) fn export_items(&self, it: &mut Items) {
        let tool = |t: &str, c| MenuItem::new(t, MenuCmd::Tool(c));
        it.add(tool("Copy With Labels", ToolCmd::CopyWithLabels));
        let labels = [
            ("Long Names", LabelRow::LongName),
            ("Units", LabelRow::Units),
            ("Comments", LabelRow::Comments),
        ];
        let mut sub = vec![
            Some(tool("Export Sheet as CSV...", ToolCmd::Export(Sep::Comma))),
            Some(tool("Export Sheet as TSV...", ToolCmd::Export(Sep::Tab))),
            None,
        ];
        sub.extend(labels.map(|(t, row)| {
            Some(
                tool(&format!("Header Row: {t}"), ToolCmd::ToggleLabel(row))
                    .checked(self.label_on(row)),
            )
        }));
        it.add(MenuItem::submenu("Export", sub));
    }

    /// What Sort would move and by which keys: the book's tree row, the sheet, rows, columns
    /// that move and key columns.
    fn sort_area(&mut self, what: SortWhat) -> Option<SortArea> {
        let (book_row, sheet) = self.focused_sheet()?;
        let (b, s, sel) = self.cells_sel()?;
        if (b, s) != (book_row, sheet) {
            return None;
        }
        let ws = self.worksheet(book_row, sheet)?;
        let (nr, nc) = (sheetedit::rows(ws), ws.columns.len());
        let block = sel.block(nr, nc);
        let rows = block.rows.start..block.rows.end.min(nr);
        let (rows, cols, keys) = match what {
            SortWhat::Sheet => (0..nr, 0..nc, block.cols),
            SortWhat::Columns => (0..nr, block.cols.clone(), block.cols),
            SortWhat::Rows => {
                let key = sel.cursor.col.min(nc.checked_sub(1)?);
                (rows, 0..nc, key..key + 1)
            }
        };
        (rows.len() > 1 && !keys.is_empty() && keys.end <= nc).then_some(SortArea {
            book_row,
            sheet,
            rows,
            cols,
            keys,
        })
    }

    /// What the pointer over a grid cell says: why a report link shows no value, or the whole
    /// of a text the column is too narrow for.
    pub(crate) fn cell_tooltip(&mut self, pos: Point) -> Option<String> {
        let (key, sheet, g) = self.pane_at(pos)?.grid?;
        let (sx, sy) = self.scroll_of(key);
        if crate::layout::contains(g.head, pos) {
            return self.hidden_tip(key.book, sheet, g.col_at(pos, sx)?);
        }
        let (row, col) = (g.row_at(pos, sy)?, g.col_at(pos, sx)?);
        let win = self.window(key.book)?;
        let (shown, text, _, unresolved) = self.shown_cell(key.book, win, sheet, col, row);
        if unresolved {
            let link = self.computed_at(key.book, sheet, col, row)?;
            return Some(format!(
                "A link to a report value that the file does not hold: {}",
                link.text
            ));
        }
        let run = if text {
            sans(&shown, 12.0, false, Color::BLACK)
        } else {
            mono(&shown, 12.0, Color::BLACK)
        };
        (self.ui.width(&run) > g.width(col) - 24.0).then_some(shown)
    }

    /// Why rows of a sheet cannot be moved or taken out by `ops`.
    pub(crate) fn row_move_refusal(
        &mut self,
        book_row: usize,
        sheet: usize,
        ops: &[Op],
    ) -> Option<String> {
        let ws = self.worksheet(book_row, sheet)?;
        let (rows, cols) = (0..sheetedit::rows(ws), 0..ws.columns.len());
        let a = SortArea {
            book_row,
            sheet,
            keys: cols.clone(),
            rows,
            cols,
        };
        self.order_refusal(&a, ops)
    }

    /// Why the rows of a sheet cannot change places: something names them by their number.
    fn order_refusal(&self, a: &SortArea, ops: &[Op]) -> Option<String> {
        let id = self.window_id(a.book_row);
        if self.computed.in_sheet(id, a.sheet) {
            return Some(
                "this sheet holds cell formulas or links, which read rows by number".into(),
            );
        }
        let ws = self.worksheet(a.book_row, a.sheet)?;
        let book = self.book_name(a.book_row);
        let moved: Vec<&str> = ws
            .columns
            .iter()
            .enumerate()
            .filter(|(i, _)| a.cols.contains(i))
            .map(|(_, c)| c.name.as_str())
            .collect();
        let ours = |c: &exodus_model::ColumnRef| {
            c.points_into(id, &book) && c.sheet == ws.name && moved.contains(&c.column.as_str())
        };
        // With the live columns computed again, as the step will leave the sheet.
        let mut after = ws.clone();
        if let Err(e) = sheetedit::apply(&mut after, ops, true) {
            return Some(e);
        }
        match crate::colcalc::follow(ws, after.clone()) {
            Ok(more) => {
                if let Err(e) = sheetedit::apply(&mut after, &more, true) {
                    return Some(e);
                }
            }
            Err(why) => return Some(why),
        }
        // A fit of selected points names them by row number (`rows:` in its workbook).
        for fit in &self.fits.records {
            // A fit without a usable result has no workbook and is not saved.
            let Some(rows) = &fit.spec.rows else {
                continue;
            };
            if !fit.result.as_ref().is_ok_and(|o| o.status.usable()) {
                continue;
            }
            let Some(plot) = crate::fitting::target_plot(&self.project, &fit.target) else {
                continue;
            };
            let changed = (0..ws.columns.len())
                .filter(|&i| {
                    plot.columns()
                        .any(|c| ours(c) && c.column == ws.columns[i].name)
                })
                .any(|i| {
                    rows.iter().any(|&r| {
                        values_in(ws, &[i], (r, r + 1)) != values_in(&after, &[i], (r, r + 1))
                    })
                });
            if changed {
                return Some(format!(
                    "the fit {} was made on selected rows of these columns",
                    fit.curve_book
                ));
            }
        }
        for r in 0..self.rows.len() {
            let Some(Window::Graph(g)) = self.window(r) else {
                continue;
            };
            for p in g.layers.iter().flat_map(|l| &l.plots) {
                if !p.columns().any(&ours) {
                    continue;
                }
                // A plot of some of the rows stays as it is only when those rows hold the
                // same values afterwards, in any order.
                let drawn: Vec<usize> = (0..ws.columns.len())
                    .filter(|&i| {
                        p.columns().any(|c| {
                            c.points_into(id, &book)
                                && c.sheet == ws.name
                                && c.column == ws.columns[i].name
                        })
                    })
                    .collect();
                // Only the rows the sheet has matter, and all of them in the range is fine.
                let n = sheetedit::rows(ws);
                let changes = |(from, to): (usize, usize)| {
                    let range = (from.min(n), to.min(n));
                    range != (0, n)
                        && values_in(ws, &drawn, range) != values_in(&after, &drawn, range)
                };
                if p.rows.is_some_and(changes) {
                    return Some(format!(
                        "{} plots a range of rows of this sheet, by row number",
                        g.name
                    ));
                }
                if p.cells.as_ref().is_some_and(|c| changes(c.rows)) {
                    return Some(format!(
                        "{} draws a block of rows of this sheet as a heatmap, by row number",
                        g.name
                    ));
                }
                if !p.style.points.is_empty() {
                    return Some(format!(
                        "{} styles single points of this sheet by row number",
                        g.name
                    ));
                }
            }
        }
        // What only the file knows: links from other sheets and point labels.
        let doc = self.save.doc.as_ref()?;
        let pe = exodus_opj::ProjectEdit::open(doc.bytes.clone()).ok()?;
        pe.row_order_refusal(id, &ws.name).map(str::to_string)
    }

    /// Sorts, one undo step.
    pub fn sort(&mut self, what: SortWhat, descending: bool) {
        let Some(a) = self.sort_area(what) else {
            self.sheet_warning = Some("Nothing sorted: select the column to sort by".into());
            return;
        };
        self.sort_in(a, what, descending);
    }

    fn sort_in(&mut self, a: SortArea, what: SortWhat, descending: bool) {
        let Some(ws) = self.worksheet(a.book_row, a.sheet) else {
            return;
        };
        let keys: Vec<Key> = a.keys.clone().map(|col| Key { col, descending }).collect();
        let by: Vec<&str> = a
            .keys
            .clone()
            .filter_map(|c| ws.columns.get(c))
            .map(|c| c.name.as_str())
            .collect();
        let way = if descending {
            "descending"
        } else {
            "ascending"
        };
        let by = by.join(", ");
        let label = match what {
            SortWhat::Sheet => format!("Sort sheet by {by}, {way}"),
            SortWhat::Columns => format!("Sort column {by} alone, {way}"),
            SortWhat::Rows => format!(
                "Sort rows {} to {} by {by}, {way}",
                a.rows.start + 1,
                a.rows.end
            ),
        };
        // Columns sorted alone go each by itself, the keys of the others not mattering.
        let ops = if what == SortWhat::Columns {
            let mut ops = Vec::new();
            for col in a.cols.clone() {
                let order = sheetsort::order(ws, a.rows.clone(), &[Key { col, descending }]);
                ops.extend(sheetsort::ops(ws, a.rows.clone(), col..col + 1, &order));
            }
            ops
        } else {
            let order = sheetsort::order(ws, a.rows.clone(), &keys);
            sheetsort::ops(ws, a.rows.clone(), a.cols.clone(), &order)
        };
        let why = sheetlive::move_refusal(ws, a.cols.clone());
        let skipped: Vec<usize> = a
            .cols
            .clone()
            .filter(|&c| sheetlive::is_live(ws, c))
            .collect();
        let computed = sheetlive::computed_note(ws, &skipped);
        let ops = sheetlive::keep_still(ws, ops);
        if let Some(why) = why.or_else(|| self.order_refusal(&a, &ops)) {
            self.sheet_warning = Some(format!("{label}: not done, {why}"));
            return;
        }
        if ops.is_empty() {
            match computed.filter(|_| skipped.len() == a.cols.len()) {
                Some(why) => self.sheet_warning = Some(format!("{label}: not done, {why}")),
                None => self.flash = Some(format!("{label}: already in that order")),
            }
            return;
        }
        self.run_sheet(a.book_row, a.sheet, ops, &label);
    }

    /// The sort items of a column header's menu or, with `rows`, of a cell or row menu.
    pub(crate) fn sort_items(&mut self, it: &mut Items, rows: bool) {
        if rows && self.fill_area().is_some() {
            let item = |t: &str, c| MenuItem::new(t, MenuCmd::Tool(c));
            it.add(item(
                "Fill Down",
                ToolCmd::Fill(crate::sheetfill::Fill::Down),
            ));
            it.add(item(
                "Fill Series",
                ToolCmd::Fill(crate::sheetfill::Fill::Series),
            ));
        }
        let item = |t: &str, what, down| MenuItem::new(t, MenuCmd::Tool(ToolCmd::Sort(what, down)));
        if rows {
            if self.sort_area(SortWhat::Rows).is_some() {
                it.add(item("Sort Selected Rows Ascending", SortWhat::Rows, false));
                it.add(item("Sort Selected Rows Descending", SortWhat::Rows, true));
            }
            return;
        }
        it.add(MenuItem::new(
            "Remove Duplicate Rows",
            MenuCmd::Tool(ToolCmd::RemoveDuplicates),
        ));
        let shift = |t: &str, to| Some(MenuItem::new(t, MenuCmd::Tool(ToolCmd::Move(to))));
        it.add(MenuItem::submenu(
            "Move Column",
            vec![
                shift("To First", Shift::First),
                shift("Left", Shift::Left),
                shift("Right", Shift::Right),
                shift("To Last", Shift::Last),
            ],
        ));
        let reduce =
            |how: Reduce| MenuItem::new(how.what(), MenuCmd::Tool(ToolCmd::ReduceRows(how)));
        it.add(MenuItem::submenu(
            "Reduce Rows",
            [2, 5, 10, 100]
                .into_iter()
                .map(|n| Some(reduce(Reduce::Mean(n))))
                .chain([None])
                .chain(
                    [2, 5, 10, 100]
                        .into_iter()
                        .map(|n| Some(reduce(Reduce::Every(n)))),
                )
                .collect(),
        ));
        it.add(MenuItem::new(
            "Transpose into New Book",
            MenuCmd::Tool(ToolCmd::Transpose),
        ));
        it.add(item("Sort Sheet Ascending", SortWhat::Sheet, false));
        it.add(item("Sort Sheet Descending", SortWhat::Sheet, true));
        it.add(MenuItem::submenu(
            "Sort Column Alone",
            vec![
                Some(item("Ascending", SortWhat::Columns, false)),
                Some(item("Descending", SortWhat::Columns, true)),
            ],
        ));
    }

    /// The menu bar's Sort: the selected rows when a block of rows is selected, else the sheet
    /// by the selected columns.
    pub(crate) fn sort_selection(&mut self, descending: bool) {
        let what = self.menu_sort();
        self.sort(what, descending);
    }

    fn menu_sort(&mut self) -> SortWhat {
        let block = self
            .cells_sel()
            .is_some_and(|(_, _, s)| s.shape != Shape::Columns && s.anchor.row != s.cursor.row);
        if block {
            SortWhat::Rows
        } else {
            SortWhat::Sheet
        }
    }

    /// Moves the column of the cursor, in one undo step. What the file could not take is said
    /// now, not at Save.
    pub(crate) fn move_column(&mut self, to: Shift) {
        let Some((book_row, sheet, sel)) = self.cells_sel() else {
            return;
        };
        let Some(ws) = self.worksheet(book_row, sheet) else {
            return;
        };
        let (from, n) = (sel.cursor.col, ws.columns.len());
        if from >= n {
            return;
        }
        let at = match to {
            Shift::First => 0,
            Shift::Left => from.saturating_sub(1),
            Shift::Right => (from + 1).min(n - 1),
            Shift::Last => n - 1,
        };
        let label = format!("Move column {}", ws.columns[from].name);
        if at == from {
            self.flash = Some(format!("{label}: it is already there"));
            return;
        }
        let id = self.window_id(book_row);
        let sheet_name = self.sheet_name(book_row, sheet);
        let why = if self.computed.in_sheet(id, sheet) {
            Some("the sheet has cell formulas or links, which name cells by their places".into())
        } else {
            self.save
                .doc
                .as_ref()
                .and_then(|doc| crate::save::move_refusal(&doc.bytes, id, &sheet_name))
        };
        if let Some(why) = why {
            self.sheet_warning = Some(format!("{label}: not done, {why}"));
            return;
        }
        let ops = vec![Op::MoveColumn { from, to: at }];
        if self.run_sheet(book_row, sheet, ops, &label) {
            let row = sel.cursor.row;
            self.select_cells(book_row, sheet, crate::gridsel::GridSel::cell(row, at));
        }
    }

    pub(crate) fn do_tool(&mut self, c: ToolCmd) {
        match c {
            ToolCmd::Sort(what, down) => self.sort(what, down),
            ToolCmd::Mask(on) => self.mask_selection(on),
            ToolCmd::Fill(f) => self.fill(f),
            ToolCmd::RemoveDuplicates => self.remove_duplicate_rows(),
            ToolCmd::MaskPoints(on) => self.mask_points(on),
            ToolCmd::Transpose => self.transpose_sheet(),
            ToolCmd::ReduceRows(how) => self.reduce_rows(how),
            ToolCmd::Move(to) => self.move_column(to),
            ToolCmd::Export(sep) => self.begin_export_sheet(sep),
            ToolCmd::ToggleLabel(row) => self.toggle_label(row),
            ToolCmd::CopyWithLabels => self
                .save
                .requests
                .push(Request::Perform(Action::CopyWithLabels)),
        }
    }

    /// How a menu bar item of this module shows now.
    pub(crate) fn tool_menu_item(&mut self, action: Action) -> MenuState {
        let field = self.field().is_some();
        let on = |enabled| MenuState {
            enabled,
            ..MenuState::default()
        };
        match action {
            Action::Transpose => on(self.can_transpose() && !field),
            Action::ExportCsv | Action::ExportTsv => {
                let area = self.sheet_area(false);
                let ext = if action == Action::ExportCsv {
                    "CSV"
                } else {
                    "TSV"
                };
                let what = if area.as_ref().is_some_and(|a| !a.whole) {
                    "Selection"
                } else {
                    "Sheet"
                };
                MenuState {
                    enabled: area.is_some() && !field,
                    title: Some(format!("Export {what} as {ext}...")),
                    checked: false,
                }
            }
            Action::CopyWithLabels => on(!field && self.sheet_area(true).is_some()),
            Action::Mask | Action::Unmask => {
                let on_ = action == Action::Mask;
                let a = self.mask_area();
                on(!field && a.is_some_and(|a| self.can_mask(&a, on_)))
            }
            Action::FillDown | Action::FillSeries => on(!field && self.fill_area().is_some()),
            Action::RemoveDuplicates => on(!field && self.focused_sheet().is_some()),
            Action::FindInSheet | Action::GoToRow => on(self.focused_sheet().is_some()),
            Action::SortAscending | Action::SortDescending => {
                let what = self.menu_sort();
                let rows = if what == SortWhat::Rows {
                    "Selected Rows"
                } else {
                    "Sheet"
                };
                let way = if action == Action::SortAscending {
                    "Ascending"
                } else {
                    "Descending"
                };
                MenuState {
                    enabled: !field && self.sort_area(what).is_some(),
                    title: Some(format!("Sort {rows} {way}")),
                    checked: false,
                }
            }
            _ => on(false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// Moves the first column of the first and last worksheet of each corpus file to the end,
    /// saves and reads the bytes back. Refused: counted by reason. Wrong must be none.
    #[test]
    fn corpus_columns_moved_save_and_read_back() {
        let Some(dir) = std::env::var_os("EXODUS_CORPUS") else {
            eprintln!("corpus absent: skipping (set EXODUS_CORPUS)");
            return;
        };
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|p| {
                p.extension().is_some_and(|x| {
                    x.eq_ignore_ascii_case("opj") || x.eq_ignore_ascii_case("opju")
                })
            })
            .collect();
        files.sort();
        let step = if cfg!(debug_assertions) { 16 } else { 1 };
        let (mut written, mut wrong) = (0, Vec::new());
        let mut refused: BTreeMap<String, usize> = BTreeMap::new();
        for file in files.iter().step_by(step) {
            let Ok(first) = Viewer::open_with_layout(&file.to_string_lossy()) else {
                continue;
            };
            let books: Vec<usize> = (0..first.rows.len())
                .filter(|&r| matches!(first.window(r), Some(Window::Workbook(_))))
                .collect();
            let mut picks = vec![books.first().copied(), books.last().copied()];
            picks.dedup();
            for book_row in picks.into_iter().flatten() {
                let Ok(mut v) = Viewer::open_with_layout(&file.to_string_lossy()) else {
                    continue;
                };
                let Some(ws) = v.worksheet(book_row, 0) else {
                    continue;
                };
                let last = ws.columns.len().saturating_sub(1);
                if last == 0 {
                    continue;
                }
                let Some(doc) = v.save.doc.clone() else {
                    continue;
                };
                let mut names: Vec<String> = ws.columns.iter().map(|c| c.name.clone()).collect();
                names.rotate_left(1);
                v.select_cells(book_row, 0, crate::gridsel::GridSel::cell(0, 0));
                let id = v.window_id(book_row);
                let sheet = v.sheet_name(book_row, 0);
                if v.computed.in_sheet(id, 0) {
                    *refused.entry("cell formulas or links".into()).or_default() += 1;
                    continue;
                }
                if let Some(why) = crate::save::move_refusal(&doc.bytes, id, &sheet) {
                    *refused.entry(why).or_default() += 1;
                    continue;
                }
                let ops = vec![Op::MoveColumn { from: 0, to: last }];
                v.run_sheet(book_row, 0, ops, "Move");
                match crate::save::build(doc.bytes.clone(), &v.project, &v.computed) {
                    Err(e) => *refused.entry(e).or_default() += 1,
                    Ok(b) if !b.refused.is_empty() => {
                        for r in b.refused {
                            *refused.entry(r.why).or_default() += 1;
                        }
                    }
                    Ok(b) => {
                        let back = exodus_opj::read_project(&b.bytes).unwrap().project;
                        let got = match back.root.window(id) {
                            Some(Window::Workbook(b)) => b.sheets.first(),
                            _ => None,
                        };
                        if got.is_some_and(|g| g.columns.iter().map(|c| &c.name).eq(names.iter())) {
                            written += 1;
                        } else {
                            wrong.push(format!("{} {sheet}", file.display()));
                        }
                    }
                }
            }
        }
        eprintln!("moved, written and read back: {written}; refused: {refused:?}");
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    /// Sorts the first and last worksheet of each corpus file by its first column, saves and
    /// reads the bytes back. Refused: counted by reason. Wrong must be none.
    #[test]
    fn corpus_sheets_sorted_save_and_read_back() {
        let Some(dir) = std::env::var_os("EXODUS_CORPUS") else {
            eprintln!("corpus absent: skipping (set EXODUS_CORPUS)");
            return;
        };
        let mut files: Vec<_> = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|e| Some(e.ok()?.path()))
            .filter(|p| {
                p.extension().is_some_and(|x| {
                    x.eq_ignore_ascii_case("opj") || x.eq_ignore_ascii_case("opju")
                })
            })
            .collect();
        files.sort();
        let step = if cfg!(debug_assertions) { 16 } else { 1 };
        let (mut written, mut unchanged, mut wrong) = (0, 0, Vec::new());
        let mut refused: BTreeMap<String, usize> = BTreeMap::new();
        for file in files.iter().step_by(step) {
            let Ok(first) = Viewer::open_with_layout(&file.to_string_lossy()) else {
                continue;
            };
            let books: Vec<usize> = (0..first.rows.len())
                .filter(|&r| matches!(first.window(r), Some(Window::Workbook(_))))
                .collect();
            let mut picks = vec![books.first().copied(), books.last().copied()];
            picks.dedup();
            for book_row in picks.into_iter().flatten() {
                let Ok(mut v) = Viewer::open_with_layout(&file.to_string_lossy()) else {
                    continue;
                };
                let Some(ws) = v.worksheet(book_row, 0) else {
                    continue;
                };
                let (nr, nc) = (sheetedit::rows(ws), ws.columns.len());
                if nr < 2 || nc == 0 {
                    continue;
                }
                let Some(doc) = v.save.doc.clone() else {
                    continue;
                };
                v.sort_in(
                    SortArea {
                        book_row,
                        sheet: 0,
                        rows: 0..nr,
                        cols: 0..nc,
                        keys: 0..1,
                    },
                    SortWhat::Sheet,
                    true,
                );
                if let Some(why) = v.sheet_warning.clone() {
                    let why = why.split("not done, ").nth(1).unwrap_or(&why).to_string();
                    let why = match why.split_once(' ') {
                        Some((g, rest))
                            if rest.starts_with("plots")
                                || rest.starts_with("styles")
                                || rest.starts_with("draws") =>
                        {
                            let _ = g;
                            format!("a graph {rest}")
                        }
                        _ => why,
                    };
                    *refused.entry(why).or_default() += 1;
                    continue;
                }
                let sorted = v.worksheet(book_row, 0).cloned().unwrap();
                let id = v.window_id(book_row);
                let book = v.book_name(book_row);
                match crate::save::build(doc.bytes.clone(), &v.project, &v.computed) {
                    Err(e) => *refused.entry(e).or_default() += 1,
                    Ok(b) if !b.refused.is_empty() => {
                        for r in b.refused {
                            *refused.entry(r.why).or_default() += 1;
                        }
                    }
                    Ok(b) if b.steps == 0 => unchanged += 1,
                    Ok(b) => {
                        let back = exodus_opj::read_project(&b.bytes).unwrap().project;
                        let mut found = Vec::new();
                        fn books<'a>(
                            f: &'a exodus_model::Folder,
                            out: &mut Vec<&'a exodus_model::Workbook>,
                        ) {
                            for w in &f.windows {
                                if let Window::Workbook(b) = w {
                                    out.push(b);
                                }
                            }
                            f.folders.iter().for_each(|c| books(c, out));
                        }
                        books(&back.root, &mut found);
                        let got = found
                            .iter()
                            .find(|b| b.id == id && b.name == book)
                            .and_then(|b| b.sheets.first());
                        // Columns of formulas are compared by the writer, not by value here:
                        // a sheet that holds any is refused above.
                        let same = got.is_some_and(|g| {
                            g.columns.len() == sorted.columns.len()
                                && g.columns.iter().zip(&sorted.columns).all(|(x, y)| {
                                    x.mask == y.mask && cells(&x.data) == cells(&y.data)
                                })
                        });
                        if same {
                            written += 1;
                        } else {
                            wrong.push(format!("{} {book}", file.display()));
                        }
                    }
                }
            }
        }
        eprintln!(
            "sort: {written} sheets written and read back, {unchanged} already sorted, refused {refused:#?}, wrong {}",
            wrong.len()
        );
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The cells up to the last one that holds something, in full.
    fn cells(d: &exodus_model::ColumnData) -> Vec<String> {
        let n = sheetedit::len(d);
        let mut out: Vec<String> = (0..n)
            .map(|r| match d {
                exodus_model::ColumnData::Numeric(v) => {
                    if exodus_model::is_missing(v[r]) {
                        String::new()
                    } else {
                        format!("{:?}", v[r])
                    }
                }
                exodus_model::ColumnData::Text(v) => v[r].clone(),
                exodus_model::ColumnData::Mixed(v) => match &v[r] {
                    exodus_model::Cell::Number(x) if exodus_model::is_missing(*x) => String::new(),
                    exodus_model::Cell::Empty => String::new(),
                    c => format!("{c:?}"),
                },
            })
            .collect();
        while out.last().is_some_and(String::is_empty) {
            out.pop();
        }
        out
    }
}
