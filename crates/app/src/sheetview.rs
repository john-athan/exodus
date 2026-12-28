//! The worksheet grid as an editor: selecting cells, typing into them, paste, structure,
//! the column inspector with its statistics, and the grid's context menu. The rules are pure
//! and tested in `sheetedit.rs` (what input means, the undoable operations), `gridsel.rs` (the
//! selection, where a paste may write) and `stats.rs`; this file connects them to the viewer's
//! state and draws what is not the grid itself (that is `draw.rs`).

use crate::draw::{heading, plural};
use crate::edit::Command;
use crate::gridsel::{Block, Extent, GridSel, Move, Pos, Shape};
use crate::interact::ProjectAxes;
use crate::layout::{self, FIELD_H, FIELD_LABEL, Grid, INSPECTOR_PAD};
use crate::numfmt;
use crate::paint::{Painter, inset, mono, sans};
use crate::platform::Modifiers;
use crate::rows::Kind;
use crate::selection::Selection;
use crate::sheetedit::{self, Op, SheetChange, Value, Verdict};
use crate::stats::{self, Stats};
use crate::table;
use crate::textedit::{self, Outcome, TextEdit};
use crate::view::{Drag, GridKey, Hover, Viewer};
use exodus_model::{Designation, PlotKind, Window, Worksheet};
use exodus_scene::{HAlign, Point, Rect};
use std::collections::BTreeSet;
use std::ops::Range;

const KEY_HOME: u16 = textedit::KEY_HOME;
const KEY_END: u16 = textedit::KEY_END;
const KEY_PAGE_UP: u16 = 116;
const KEY_PAGE_DOWN: u16 = 121;
const KEY_LEFT: u16 = 123;
const KEY_RIGHT: u16 = 124;
const KEY_DOWN: u16 = 125;
const KEY_UP: u16 = 126;

/// A field of the column inspector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MetaField {
    LongName,
    Units,
    Comments,
}

impl MetaField {
    pub const ALL: [MetaField; 3] = [MetaField::LongName, MetaField::Units, MetaField::Comments];

    pub fn label(self) -> &'static str {
        match self {
            MetaField::LongName => "Long name",
            MetaField::Units => "Units",
            MetaField::Comments => "Comments",
        }
    }
}

/// What a sheet field types into: a cell, or a column's field in the inspector.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Cell(Pos),
    Meta {
        col: usize,
        field: MetaField,
    },
    /// A column's short name, typed in its header (`colname.rs`).
    ColumnName(usize),
}

/// A worksheet field being typed into.
#[derive(Clone, Debug, PartialEq)]
pub struct CellEdit {
    pub book_row: usize,
    pub sheet: usize,
    pub target: Target,
    pub edit: TextEdit,
    /// The text the person was told about: Return with exactly this text stores it.
    pub confirm: Option<String>,
    /// Why the text is not stored yet, shown under the cell.
    pub refusal: Option<String>,
}

impl CellEdit {
    /// Undo Typing: the field back to the cell's value, and the question or refusal about the
    /// text typed before goes with it (it no longer describes the field).
    pub fn revert(&mut self) {
        self.edit.revert();
        self.confirm = None;
        self.refusal = None;
    }
}

pub use crate::ctxmenu::{ContextMenu, Items, MenuCmd, MenuItem};

fn designation_name(d: Designation) -> &'static str {
    match d {
        Designation::X => "X",
        Designation::Y => "Y",
        Designation::Z => "Z",
        Designation::XError => "X Error",
        Designation::YError => "Y Error",
        Designation::Label => "Label",
        Designation::Disregard => "Disregard",
    }
}

/// The designations in the order the inspector and the menu offer them, with the short tag
/// the header shows.
pub const DESIGNATIONS: [(Designation, &str); 7] = [
    (Designation::X, "X"),
    (Designation::Y, "Y"),
    (Designation::Z, "Z"),
    (Designation::XError, "xEr"),
    (Designation::YError, "yEr"),
    (Designation::Label, "L"),
    (Designation::Disregard, "N"),
];

/// The boxes of the column inspector, shared by drawing and clicking.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnPanel {
    pub designation: Rect,
    pub fields: [Rect; 3],
    pub set_values: Rect,
    /// First free y below the panel.
    pub bottom: f64,
}

impl ColumnPanel {
    /// The designation under `p`.
    pub fn designation_at(&self, p: Point) -> Option<Designation> {
        if !layout::contains(self.designation, p) {
            return None;
        }
        let w = self.designation.width / DESIGNATIONS.len() as f64;
        let k = ((p.x - self.designation.x) / w).floor() as usize;
        DESIGNATIONS.get(k).map(|d| d.0)
    }

    pub fn field_at(&self, p: Point) -> Option<MetaField> {
        MetaField::ALL
            .into_iter()
            .zip(self.fields)
            .find(|(_, r)| layout::contains(*r, p))
            .map(|(f, _)| f)
    }

    pub fn field(&self, f: MetaField) -> Rect {
        let k = MetaField::ALL.iter().position(|&x| x == f).unwrap_or(0);
        self.fields[k]
    }
}

/// The column inspector's boxes in `ins`.
pub fn column_panel(ins: Rect) -> ColumnPanel {
    let x = ins.x + INSPECTOR_PAD;
    let w = ins.width - 2.0 * INSPECTOR_PAD;
    let mut y = ins.y + INSPECTOR_PAD + layout::HEADING_H;
    let boxed = |y: f64| Rect {
        x,
        y: y + FIELD_LABEL,
        width: w,
        height: FIELD_H,
    };
    let designation = boxed(y);
    y += FIELD_LABEL + FIELD_H + 12.0;
    let mut fields = [designation; 3];
    for f in &mut fields {
        *f = boxed(y);
        y += FIELD_LABEL + FIELD_H + 12.0;
    }
    let set_values = Rect {
        x,
        y,
        width: w,
        height: 28.0,
    };
    y += 28.0 + 22.0;
    ColumnPanel {
        designation,
        fields,
        set_values,
        bottom: y,
    }
}

/// Runs of consecutive rows, from the last up (so deleting one keeps the others' indices).
fn runs_desc(rows: &BTreeSet<usize>) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = Vec::new();
    for &r in rows {
        match out.last_mut() {
            Some(last) if last.end == r => last.end = r + 1,
            _ => out.push(r..r + 1),
        }
    }
    out.reverse();
    out
}

/// A cell range named the spreadsheet way: `B3`, `B3:C10`, `B` or `B:D` for whole columns.
fn block_name(ws: &Worksheet, b: &Block, shape: Shape) -> String {
    let col = |c: usize| {
        ws.columns
            .get(c)
            .map_or_else(|| (c + 1).to_string(), |x| x.name.clone())
    };
    if shape == Shape::Columns {
        let (a, z) = (b.cols.start, b.cols.end.saturating_sub(1));
        return if a == z {
            col(a)
        } else {
            format!("{}:{}", col(a), col(z))
        };
    }
    if b.rows.is_empty() || b.cols.is_empty() {
        return String::new();
    }
    let first = sheetedit::cell_name(ws, b.rows.start, b.cols.start);
    if b.cells() == 1 {
        first
    } else {
        format!(
            "{first}:{}",
            sheetedit::cell_name(ws, b.rows.end - 1, b.cols.end - 1)
        )
    }
}

/// The statistics shown for a selection: one block per column, at most this many.
const STAT_COLS: usize = 3;
/// Selections of more cells than this are computed on a thread.
const STATS_THREAD_CELLS: usize = 100_000;

/// What the statistics were computed for, so a frame does not compute them again.
#[derive(Clone, Debug, PartialEq)]
pub struct StatsKey {
    pub book_row: usize,
    pub sheet: usize,
    pub block: Block,
    pub rev: u64,
}

impl Viewer {
    /// Sheet `sheet` of the workbook at tree row `book_row` (the first when out of range, as
    /// the grid shows it).
    pub fn worksheet(&self, book_row: usize, sheet: usize) -> Option<&Worksheet> {
        match self.window(book_row)? {
            Window::Workbook(b) => b.sheets.get(sheet).or(b.sheets.first()),
            _ => None,
        }
    }

    /// The cell selection: workbook row, sheet index and the selection. Only while its book is
    /// on screen: a selection left on a book no longer shown is none, so no command reaches it.
    pub fn cells_sel(&self) -> Option<(usize, usize, GridSel)> {
        let Selection::Cells {
            book_row,
            sheet,
            grid,
            ..
        } = &self.sel
        else {
            return None;
        };
        if !self.ws.on_screen(*book_row) {
            return None;
        }
        let w = self.window(*book_row)?;
        Some((*book_row, table::sheet_index(w, sheet), *grid))
    }

    pub(crate) fn select_cells(&mut self, book_row: usize, sheet: usize, grid: GridSel) {
        let Some(ws) = self.worksheet(book_row, sheet) else {
            return;
        };
        let sheet_name = ws.name.clone();
        let Some(Window::Workbook(b)) = self.window(book_row) else {
            return;
        };
        let id = b.id;
        self.shown_sheets.insert(id, sheet);
        self.sel = Selection::Cells {
            book_row,
            book: id,
            sheet: sheet_name,
            grid,
        };
    }

    /// The grid showing `book_row`/`sheet`: in the focused pane if it is there.
    pub fn grid_of(&mut self, book_row: usize, sheet: usize) -> Option<(GridKey, Grid, bool)> {
        let views = self.pane_views();
        let mut found = None;
        for v in views {
            if let Some((key, s, g)) = v.grid
                && key.book == book_row
                && s == sheet
            {
                if v.focused {
                    return Some((key, g, true));
                }
                found.get_or_insert((key, g, false));
            }
        }
        found
    }

    pub(crate) fn scroll_of(&self, key: GridKey) -> (f64, f64) {
        self.scroll.get(&key).copied().unwrap_or((0.0, 0.0))
    }

    /// The cell selection, if its grid is in the focused pane (where keys go).
    pub fn cells_in_focus(&mut self) -> Option<(usize, usize, GridSel)> {
        let (b, s, g) = self.cells_sel()?;
        let (_, _, focused) = self.grid_of(b, s)?;
        focused.then_some((b, s, g))
    }

    /// Scrolls the grid so the selection's cursor is on screen.
    pub(crate) fn reveal_cursor(&mut self) {
        let Some((b, s, sel)) = self.cells_sel() else {
            return;
        };
        let Some((key, g, _)) = self.grid_of(b, s) else {
            return;
        };
        let (sx, sy) = self.scroll_of(key);
        let row = if sel.shape == Shape::Columns {
            (sy / layout::GRID_ROW) as usize
        } else {
            sel.cursor.row
        };
        let sx = if sel.shape == Shape::Rows {
            sx
        } else {
            g.reveal_col(sel.cursor.col, sx)
        };
        self.scroll.insert(key, (sx, g.reveal(row, sy)));
    }

    /// The box of cell `p` of a grid on screen, if one shows it.
    pub fn cell_box(&mut self, book_row: usize, sheet: usize, p: Pos) -> Option<Rect> {
        let (key, g, _) = self.grid_of(book_row, sheet)?;
        let (sx, sy) = self.scroll_of(key);
        Some(g.cell_rect(p.row, p.col, sx, sy))
    }

    /// The box the open sheet field is drawn in.
    pub fn cell_edit_box(&mut self) -> Option<Rect> {
        let e = self.cell_edit.clone()?;
        match e.target {
            Target::Cell(p) => {
                let c = self.cell_box(e.book_row, e.sheet, p)?;
                Some(Rect {
                    x: c.x + 2.0,
                    y: c.y - 3.0,
                    width: c.width - 4.0,
                    height: c.height + 6.0,
                })
            }
            Target::Meta { field, .. } => Some(column_panel(self.detail_inspector()?).field(field)),
            Target::ColumnName(col) => {
                let (key, g, _) = self.grid_of(e.book_row, e.sheet)?;
                Some(crate::colname::field_rect(&g, col, self.scroll_of(key).0))
            }
        }
    }

    /// Puts the caret of the open sheet field where `p` is.
    pub fn place_cell_caret(&mut self, p: Point) {
        let Some(b) = self.cell_edit_box() else {
            return;
        };
        let Some(e) = self.cell_edit.as_ref() else {
            return;
        };
        let x = p.x - (b.x + 9.0) + self.edit_scroll(&e.edit, b.width - 18.0);
        let ui = self.ui;
        if let Some(e) = self.cell_edit.as_mut() {
            e.edit.place(x, &|s: &str| {
                exodus_scene::TextMetrics::width(
                    &ui,
                    &sans(s, 13.0, false, exodus_scene::Color::BLACK),
                )
            });
        }
    }

    /// The size of the sheet as the keys move over it.
    pub(crate) fn extent(&self, book_row: usize, sheet: usize) -> Extent {
        self.worksheet(book_row, sheet)
            .map_or(Extent { rows: 0, cols: 0 }, |ws| Extent {
                rows: sheetedit::rows(ws),
                cols: ws.columns.len(),
            })
    }

    // -- mouse -------------------------------------------------------------------------------

    /// A press on grid `key` (sheet `sheet`) at `pos`. Headers take columns (Shift extends),
    /// row numbers rows (Shift extends, Cmd toggles), cells a cell (Shift extends, a drag
    /// spans a range, a double click types into it).
    #[allow(clippy::too_many_arguments)]
    pub fn press_grid(
        &mut self,
        key: GridKey,
        sheet: usize,
        g: Grid,
        pos: Point,
        mods: Modifiers,
        clicks: u32,
    ) {
        let editable = self
            .window(key.book)
            .and_then(|w| table::of_window(w, sheet))
            .is_some_and(|t| t.editable);
        let (sx, sy) = self.scroll_of(key);
        if !editable {
            if let Some(r) = g.row_at(pos, sy) {
                self.click_row(key.book, sheet, r, mods);
            }
            return;
        }
        let current = self
            .cells_sel()
            .filter(|(b, s, _)| *b == key.book && *s == sheet)
            .map(|c| c.2);
        if let Some(c) = self.column_edge_at(key, sheet, &g, pos) {
            self.press_column_edge(key, sheet, &g, c, pos, clicks);
            return;
        }
        if layout::contains(g.head, pos) {
            if clicks == 2
                && let Some(c) = g.col_at(pos, sx)
            {
                self.select_cells(key.book, sheet, GridSel::columns(c, c));
                self.begin_column_name(key.book, sheet, c);
                return;
            }
            match g.col_at(pos, sx) {
                Some(c) => {
                    let sel = match current {
                        Some(cur) if mods.shift && cur.shape == Shape::Columns => {
                            cur.extend_to(Pos { row: 0, col: c })
                        }
                        _ => GridSel::columns(c, c),
                    };
                    self.select_cells(key.book, sheet, sel);
                    self.drag = Drag::Cells {
                        key,
                        sheet,
                        shape: Shape::Columns,
                    };
                }
                None if pos.x < g.body.x + g.num_w => {
                    // The corner: every cell.
                    let ext = self.extent(key.book, sheet);
                    if ext.cols > 0 && ext.rows > 0 {
                        let mut s = GridSel::cell(0, 0);
                        s.cursor = Pos {
                            row: ext.rows - 1,
                            col: ext.cols - 1,
                        };
                        self.select_cells(key.book, sheet, s);
                    }
                }
                None => {}
            }
            return;
        }
        let Some(row) = g.row_at(pos, sy) else {
            return;
        };
        if g.in_numbers(pos) {
            let t = self
                .window(key.book)
                .and_then(|w| table::of_window(w, sheet));
            if t.is_some_and(|t| row < t.rows) {
                self.click_row(key.book, sheet, row, mods);
            }
            return;
        }
        let Some(col) = g.col_at(pos, sx) else {
            return;
        };
        let p = Pos { row, col };
        let sel = match current {
            Some(cur) if mods.shift && cur.shape == Shape::Cells => cur.extend_to(p),
            _ => GridSel::cell(row, col),
        };
        self.select_cells(key.book, sheet, sel);
        if clicks >= 2 && !mods.shift {
            self.begin_cell_edit(None);
            return;
        }
        self.drag = Drag::Cells {
            key,
            sheet,
            shape: Shape::Cells,
        };
    }

    /// A drag that started on a cell or a header, now at `pos`: the selection spans to it.
    pub fn drag_cells(&mut self, key: GridKey, sheet: usize, pos: Point) {
        let Some((b, s, cur)) = self.cells_sel() else {
            return;
        };
        if b != key.book || s != sheet {
            return;
        }
        let Some((_, g, _)) = self.grid_of(b, s) else {
            return;
        };
        let (sx, sy) = self.scroll_of(key);
        let p = Pos {
            row: g.row_near(pos, sy),
            col: g.col_near(pos, sx),
        };
        let next = cur.extend_to(p);
        if next != cur {
            self.select_cells(b, s, next);
        }
    }

    /// The context menu of the worksheet for what is under `pos`: a column header, a row number
    /// or a cell. What is under `pos` is selected first unless the selection already holds it.
    pub fn open_grid_menu(&mut self, pos: Point) -> bool {
        let Some(v) = self.pane_at(pos) else {
            return false;
        };
        let Some((key, sheet, g)) = v.grid else {
            return false;
        };
        let editable = self
            .window(key.book)
            .and_then(|w| table::of_window(w, sheet))
            .is_some_and(|t| t.editable);
        if !editable {
            return false;
        }
        self.ws.focus = v.id;
        let (sx, sy) = self.scroll_of(key);
        let current = self
            .cells_sel()
            .filter(|(b, s, _)| *b == key.book && *s == sheet)
            .map(|c| c.2);
        let ext = self.extent(key.book, sheet);
        let mut it = Items::default();
        if layout::contains(g.head, pos) {
            let Some(c) = g.col_at(pos, sx) else {
                return false;
            };
            let inside = current.is_some_and(|s| {
                s.shape == Shape::Columns && s.block(ext.rows, ext.cols).cols.contains(&c)
            });
            if !inside {
                self.select_cells(key.book, sheet, GridSel::columns(c, c));
            }
            self.clipboard_items(&mut it);
            it.sep();
            it.add(MenuItem::new("Plot...", MenuCmd::Plot).key(crate::platform::shortcut!("P")));
            let kinds = [
                ("Line", PlotKind::Line),
                ("Scatter", PlotKind::Scatter),
                ("Line + Symbol", PlotKind::LineSymbol),
                ("Column", PlotKind::Column),
                ("Heatmap", PlotKind::ColorMap),
            ];
            it.add(MenuItem::submenu(
                "Plot As",
                kinds
                    .iter()
                    .map(|(t, k)| Some(MenuItem::new(*t, MenuCmd::PlotAs(*k))))
                    .collect(),
            ));
            it.sep();
            it.add(MenuItem::submenu(
                "Set As",
                DESIGNATIONS
                    .iter()
                    .map(|(d, _)| Some(MenuItem::new(designation_name(*d), MenuCmd::Designate(*d))))
                    .collect(),
            ));
            it.sep();
            it.add(MenuItem::new(
                "Insert Column Left",
                MenuCmd::InsertColumnsLeft,
            ));
            it.add(MenuItem::new(
                "Insert Column Right",
                MenuCmd::InsertColumnsRight,
            ));
            it.add(MenuItem::new("Delete Column", MenuCmd::DeleteColumns));
            // One column at a time, as its fields in the inspector.
            let one = self.target().is_some_and(|t| t.block.width() == 1);
            it.add(MenuItem::new("Rename Column", MenuCmd::RenameColumn).when(one));
            if let Some(title) = self.hidden_toggle(key.book, sheet) {
                it.add(MenuItem::new(title, MenuCmd::ToggleHidden));
            }
            it.sep();
            self.sort_items(&mut it, false);
            it.sep();
            self.mask_items(&mut it);
            it.sep();
            it.add(MenuItem::new("Clear Column", MenuCmd::Clear));
            // One column at a time, as its fields in the inspector.
            let one = self.target().is_some_and(|t| t.block.width() == 1);
            it.add(MenuItem::new("Set Column Values...", MenuCmd::SetColumnValues).when(one));
            it.sep();
            it.add(MenuItem::new(
                "Statistics and Properties",
                MenuCmd::ShowInspector,
            ));
            it.sep();
            self.export_items(&mut it);
        } else if let Some(row) = g.row_at(pos, sy) {
            if g.in_numbers(pos) {
                if row >= ext.rows {
                    return false;
                }
                if !self.sel.has_row(
                    self.window_id(key.book),
                    &self.sheet_name(key.book, sheet),
                    row,
                ) {
                    self.click_row(key.book, sheet, row, Modifiers::default());
                }
                self.clipboard_items(&mut it);
                it.sep();
                it.add(MenuItem::new("Insert Row Above", MenuCmd::InsertRowsAbove));
                it.add(MenuItem::new("Insert Row Below", MenuCmd::InsertRowsBelow));
                it.add(MenuItem::new("Delete Row", MenuCmd::DeleteRows));
                it.sep();
                self.sort_items(&mut it, true);
                it.sep();
                self.mask_items(&mut it);
                it.sep();
                it.add(MenuItem::new("Clear Row", MenuCmd::Clear));
            } else {
                let Some(col) = g.col_at(pos, sx) else {
                    return false;
                };
                let inside = current.is_some_and(|s| {
                    s.shape == Shape::Cells && s.block(ext.rows, ext.cols).contains(row, col)
                });
                if !inside {
                    self.select_cells(key.book, sheet, GridSel::cell(row, col));
                }
                self.clipboard_items(&mut it);
                it.add(MenuItem::new("Clear", MenuCmd::Clear));
                it.sep();
                self.sort_items(&mut it, true);
                it.sep();
                self.mask_items(&mut it);
                it.sep();
                it.add(
                    MenuItem::new("Plot...", MenuCmd::Plot).key(crate::platform::shortcut!("P")),
                );
                it.sep();
                it.add(MenuItem::new("Insert Row Above", MenuCmd::InsertRowsAbove));
                it.add(MenuItem::new("Delete Row", MenuCmd::DeleteRows));
                it.sep();
                it.add(MenuItem::new(
                    "Insert Column Left",
                    MenuCmd::InsertColumnsLeft,
                ));
                it.add(MenuItem::new("Delete Column", MenuCmd::DeleteColumns));
                it.sep();
                self.export_items(&mut it);
            }
        } else {
            return false;
        }
        let items = self.plural_titles(it.finish());
        self.context_menu = Some(ContextMenu::new(pos, items));
        true
    }

    /// "Delete Column" becomes "Delete 3 Columns" when three are selected, and so on.
    fn plural_titles(&self, items: Vec<Option<MenuItem>>) -> Vec<Option<MenuItem>> {
        let (nr, nc) = match self.target() {
            Some(t) => (t.rows_count(), t.block.width()),
            None => (1, 1),
        };
        items
            .into_iter()
            .map(|i| {
                i.map(|mut i| {
                    let t = match i.cmd {
                        MenuCmd::DeleteRows if nr > 1 => format!("Delete {nr} Rows"),
                        MenuCmd::InsertRowsAbove if nr > 1 => format!("Insert {nr} Rows Above"),
                        MenuCmd::InsertRowsBelow if nr > 1 => format!("Insert {nr} Rows Below"),
                        MenuCmd::DeleteColumns if nc > 1 => format!("Delete {nc} Columns"),
                        MenuCmd::InsertColumnsLeft if nc > 1 => format!("Insert {nc} Columns Left"),
                        MenuCmd::InsertColumnsRight if nc > 1 => {
                            format!("Insert {nc} Columns Right")
                        }
                        _ => i.title.clone(),
                    };
                    i.title = t;
                    i
                })
            })
            .collect()
    }

    pub(crate) fn book_name(&self, book_row: usize) -> String {
        match self.window(book_row) {
            Some(Window::Workbook(b)) => b.name.clone(),
            _ => String::new(),
        }
    }

    pub(crate) fn sheet_name(&self, book_row: usize, sheet: usize) -> String {
        self.worksheet(book_row, sheet)
            .map(|s| s.name.clone())
            .unwrap_or_default()
    }

    // -- keys --------------------------------------------------------------------------------

    /// A key for the grid: typing into the open field, or moving the selection, starting to
    /// type, clearing cells. Returns false when the grid does not take it.
    pub fn sheet_key(&mut self, text: &str, key: u16, mods: Modifiers) -> bool {
        if self.context_menu.is_some() {
            if key == textedit::KEY_ESC {
                self.context_menu = None;
                return true;
            }
            self.context_menu = None;
        }
        if let Some(e) = self.cell_edit.as_mut() {
            if mods.cmd && key == crate::view::KEY_Z {
                e.revert();
                return true;
            }
            let is_cell = matches!(e.target, Target::Cell(_));
            let outcome = e.edit.key(text, key, mods.shift, mods.cmd);
            match outcome {
                Outcome::Edited => {}
                Outcome::Commit => {
                    let mv = if !is_cell {
                        None
                    } else if mods.shift {
                        Some(Move::Up)
                    } else {
                        Some(Move::Down)
                    };
                    self.commit_cell(mv, true);
                }
                Outcome::Next { back } => {
                    let mv = is_cell.then_some(if back { Move::Left } else { Move::Right });
                    self.commit_cell(mv, false);
                }
                Outcome::Cancel => self.cell_edit = None,
                Outcome::Ignored if is_cell && (key == KEY_UP || key == KEY_DOWN) => {
                    let mv = Some(if key == KEY_UP { Move::Up } else { Move::Down });
                    self.commit_cell(mv, false);
                }
                Outcome::Ignored => return false,
            }
            return true;
        }
        let Some((b, s, sel)) = self.cells_in_focus() else {
            return false;
        };
        let ext = self.extent(b, s);
        let page = self.grid_of(b, s).map_or(10, |(_, g, _)| g.page());
        let mv = match key {
            KEY_UP => Some(Move::Up),
            KEY_DOWN => Some(Move::Down),
            KEY_LEFT => Some(Move::Left),
            KEY_RIGHT => Some(Move::Right),
            KEY_HOME => Some(Move::Top),
            KEY_END => Some(Move::Bottom),
            KEY_PAGE_UP => Some(Move::PageUp),
            KEY_PAGE_DOWN => Some(Move::PageDown),
            _ => None,
        };
        if let Some(m) = mv {
            if mods.alt {
                return false;
            }
            let next = sel.moved(m, mods.shift, mods.cmd, page, ext);
            let next = self.past_hidden(b, s, next, m);
            self.select_cells(b, s, next);
            self.reveal_cursor();
            return true;
        }
        match key {
            textedit::KEY_RETURN | textedit::KEY_ENTER if !mods.cmd => {
                self.begin_cell_edit(None);
                true
            }
            textedit::KEY_TAB => {
                let m = if mods.shift { Move::Left } else { Move::Right };
                let next = sel.moved(m, false, false, page, ext);
                let next = self.past_hidden(b, s, next, m);
                self.select_cells(b, s, next);
                self.reveal_cursor();
                true
            }
            textedit::KEY_BACKSPACE | textedit::KEY_DELETE if !mods.cmd => {
                self.clear_cells();
                true
            }
            _ if !mods.cmd
                && !mods.ctrl
                && !text.is_empty()
                && !text.chars().any(char::is_control) =>
            {
                self.begin_cell_edit(Some(text));
                true
            }
            _ => false,
        }
    }

    /// Text from the input system while no field is open: with a cell selected in the focused
    /// grid it starts typing there.
    pub fn type_into_cell(&mut self, text: &str) -> bool {
        if self.cells_in_focus().is_none() {
            return false;
        }
        self.begin_cell_edit(Some(text));
        self.cell_edit.is_some()
    }

    /// Starts typing into the selection's cursor cell: from its value with every digit
    /// (`typed` is `None`: Return, a double click), or replacing it with what was typed.
    pub fn begin_cell_edit(&mut self, typed: Option<&str>) {
        let Some((b, s, sel)) = self.cells_sel() else {
            return;
        };
        if sel.shape == Shape::Columns {
            // A whole column: typing goes to its first cell.
            self.select_cells(b, s, GridSel::cell(0, sel.cursor.col));
        } else if sel.shape == Shape::Rows {
            self.select_cells(b, s, GridSel::cell(sel.cursor.row, 0));
        }
        let Some((b, s, sel)) = self.cells_sel() else {
            return;
        };
        let p = sel.cursor;
        let Some(ws) = self.worksheet(b, s) else {
            return;
        };
        if p.col >= ws.columns.len() {
            return;
        }
        // A cell formula or link is computed, not typed: refused before anything is typed.
        if let Some(fc) = self.computed_at(b, s, p.col, p.row) {
            let name = sheetedit::cell_name(ws, p.row, p.col);
            self.sheet_warning = Some(format!("{name} not changed: {}", crate::links::why_not(fc)));
            return;
        }
        let current = self.edit_text_at(b, s, p.col, p.row);
        let mut edit = TextEdit::new(&current);
        if let Some(t) = typed {
            edit.insert(t);
        }
        self.cell_edit = Some(CellEdit {
            book_row: b,
            sheet: s,
            target: Target::Cell(p),
            edit,
            confirm: None,
            refusal: None,
        });
        self.reveal_cursor();
    }

    /// Starts typing into field `f` of column `col` in the inspector.
    fn begin_meta_edit(&mut self, book_row: usize, sheet: usize, col: usize, f: MetaField) {
        if let Some(e) = &self.cell_edit
            && e.target == (Target::Meta { col, field: f })
        {
            return;
        }
        if self.cell_edit.is_some() {
            self.commit_or_drop();
        }
        let Some(c) = self
            .worksheet(book_row, sheet)
            .and_then(|ws| ws.columns.get(col))
        else {
            return;
        };
        let text = match f {
            MetaField::LongName => c.long_name.clone(),
            MetaField::Units => c.units.clone(),
            MetaField::Comments => c.comments.clone(),
        };
        self.cell_edit = Some(CellEdit {
            book_row,
            sheet,
            target: Target::Meta { col, field: f },
            edit: TextEdit::new(&text),
            confirm: None,
            refusal: None,
        });
    }

    /// Applies the open field when the person goes elsewhere. What cannot be stored is not:
    /// the field closes and the status bar says what was left unchanged and why. A question
    /// still open (text in a numeric column) is never taken as answered: only a second Return
    /// stores it, so going elsewhere drops it.
    pub fn commit_or_drop(&mut self) {
        let Some(e) = self.cell_edit.clone() else {
            return;
        };
        if !self.commit_cell(None, false) {
            let what = match e.target {
                Target::Cell(p) => self
                    .worksheet(e.book_row, e.sheet)
                    .map(|ws| sheetedit::cell_name(ws, p.row, p.col))
                    .unwrap_or_default(),
                Target::Meta { field, .. } => field.label().to_string(),
                Target::ColumnName(_) => "The column name".into(),
            };
            let why = self
                .cell_edit
                .as_ref()
                .and_then(|c| c.refusal.clone())
                .unwrap_or_default();
            // Only text awaiting a second Return can be stored by typing it again.
            let hint = if self.cell_edit.as_ref().is_some_and(|c| c.confirm.is_some()) {
                " Type it again and press Return twice to store it as text."
            } else {
                ""
            };
            let why = why.split(". Return again").next().unwrap_or("");
            let why = why.trim_end_matches(". Esc cancels.").trim_end_matches('.');
            // Kept past the next click and key (a double click's second press, the typing
            // into the next cell): the typed text is gone, so this must be seen.
            self.lost_note = Some(format!("{what} not changed: {why}.{hint}"));
            self.cell_edit = None;
        }
    }

    /// Applies the open field. A cell takes what [`sheetedit::decide`] allows: a value that
    /// needs confirming keeps the field open with the reason under it, and a second Return
    /// with the same text stores it; `ret` says the key was Return, the only answer to the
    /// question (Tab, an arrow, a click, Save or Plot never answer it). With `mv` the
    /// selection moves on afterwards. Returns false while the field stays open.
    pub fn commit_cell(&mut self, mv: Option<Move>, ret: bool) -> bool {
        let Some(e) = self.cell_edit.clone() else {
            return true;
        };
        let Some(ws) = self.worksheet(e.book_row, e.sheet) else {
            self.cell_edit = None;
            return true;
        };
        let p = match e.target {
            Target::Meta { col, field } => {
                let Some(c) = ws.columns.get(col) else {
                    self.cell_edit = None;
                    return true;
                };
                let mut m = sheetedit::meta(c);
                let t = e.edit.text.clone();
                match field {
                    MetaField::LongName => m.long_name = t,
                    MetaField::Units => m.units = t,
                    MetaField::Comments => m.comments = t,
                }
                // What the file could not hold stays in the field with the writer's reason.
                if t_changed(&e)
                    && let Some(why) = exodus_opj::write::label_refusal(
                        &m.long_name,
                        &m.units,
                        &m.comments,
                        self.opju(),
                    )
                {
                    // The column panel has no note under its fields: the status bar says it.
                    let why = format!("Not stored, the file cannot hold it: {why}");
                    if let Some(ce) = self.cell_edit.as_mut() {
                        ce.refusal = Some(why.clone());
                    }
                    self.sheet_warning = Some(why);
                    return false;
                }
                let label = format!("{} {}", c.name, field.label().to_lowercase());
                let ops = sheetedit::set_meta(ws, col, m);
                self.cell_edit = None;
                self.run_sheet(e.book_row, e.sheet, ops, &label);
                return true;
            }
            Target::ColumnName(col) => return self.commit_column_name(e, col),
            Target::Cell(p) => p,
        };
        let Some(c) = ws.columns.get(p.col) else {
            self.cell_edit = None;
            return true;
        };
        let text = e.edit.text.clone();
        if text == e.edit.original {
            self.cell_edit = None;
            self.move_after(e.book_row, e.sheet, p, mv);
            return true;
        }
        // A date typed into a date column is its day number; one meant as a date that is
        // none says why in a date's terms, and storing it as text says the column then holds
        // text where it held dates.
        let is_date = self.is_date_col(e.book_row, e.sheet, p.col);
        let date = is_date.then(|| crate::dates::parse(&text)).flatten();
        let verdict = match date {
            Some(v) => Verdict::Store(Value::Number(v)),
            None => {
                let v = sheetedit::decide(sheetedit::kind(&c.data), &c.name, &text);
                match (
                    is_date.then(|| crate::dates::not_a_date(&text)).flatten(),
                    v,
                ) {
                    (Some(why), Verdict::Confirm { value, retype, .. }) => Verdict::Confirm {
                        reason: format!(
                            "{why}. Return again stores it as text and makes the date column {} Text & Numeric; Esc cancels.",
                            c.name
                        ),
                        value,
                        retype,
                    },
                    (Some(why), Verdict::Store(value @ Value::Text(_))) => Verdict::Confirm {
                        reason: format!(
                            "{why}. Return again stores it as text in the date column {}; Esc cancels.",
                            c.name
                        ),
                        value,
                        retype: false,
                    },
                    (_, v) => v,
                }
            }
        };
        let (value, retype) = match verdict {
            Verdict::Store(v) => (v, false),
            Verdict::Refuse(why) => {
                if let Some(ce) = self.cell_edit.as_mut() {
                    ce.confirm = None;
                    ce.refusal = Some(why);
                }
                return false;
            }
            Verdict::Confirm {
                value,
                reason,
                retype,
            } => {
                if ret && e.confirm.as_deref() == Some(text.as_str()) {
                    (value, retype)
                } else {
                    if let Some(ce) = self.cell_edit.as_mut() {
                        ce.confirm = Some(text);
                        ce.refusal = Some(reason);
                    }
                    return false;
                }
            }
        };
        if let Value::Text(t) = &value
            && let Some(why) = exodus_opj::write::cell_text_refusal(t, self.opju())
        {
            if let Some(ce) = self.cell_edit.as_mut() {
                ce.confirm = None;
                ce.refusal = Some(format!("Not stored, the file cannot hold it: {why}"));
            }
            return false;
        }
        let Some(ws) = self.worksheet(e.book_row, e.sheet) else {
            return true;
        };
        let name = sheetedit::cell_name(ws, p.row, p.col);
        if sheetedit::holds(ws, p.col, p.row, &value) {
            self.cell_edit = None;
            self.move_after(e.book_row, e.sheet, p, mv);
            return true;
        }
        let label = if retype {
            format!("Edit {name} ({} now Text & Numeric)", c.name)
        } else {
            format!("Edit {name}")
        };
        match sheetedit::set_cells(ws, p.col, p.row, &[value], retype) {
            Err(why) => {
                if let Some(ce) = self.cell_edit.as_mut() {
                    ce.refusal = Some(why);
                }
                false
            }
            Ok(ops) => {
                self.cell_edit = None;
                self.run_sheet(e.book_row, e.sheet, ops, &label);
                self.move_after(e.book_row, e.sheet, p, mv);
                true
            }
        }
    }

    /// Whether the window's file is `.opju` (or a window file of that kind), whose texts are
    /// UTF-8; an `.opj` holds them in its code page ([`exodus_opj::write::cell_text_refusal`]).
    pub fn opju(&self) -> bool {
        exodus_opj::kinds::unicode_name(&self.file)
    }

    fn move_after(&mut self, b: usize, s: usize, p: Pos, mv: Option<Move>) {
        let Some(m) = mv else { return };
        let ext = self.extent(b, s);
        let next = GridSel::cell(p.row, p.col).moved(m, false, false, 1, ext);
        let next = self.past_hidden(b, s, next, m);
        self.select_cells(b, s, next);
        self.reveal_cursor();
    }

    // -- commands ----------------------------------------------------------------------------

    /// Runs `ops` on the sheet as one undoable command labelled `label`; the graphs that plot
    /// from it are laid out again, and the status bar says what else the change touched.
    /// Whether a column of numbers added to this sheet is numeric, as the file stores it
    /// (Text & Numeric, so Mixed here, when the file has no numeric column to copy from).
    pub fn new_column_numeric(&mut self, book_row: usize, sheet: usize) -> bool {
        let names = match (self.window(book_row), self.worksheet(book_row, sheet)) {
            (Some(Window::Workbook(b)), Some(ws)) => Some((b.name.clone(), ws.name.clone())),
            _ => None,
        };
        names.is_none_or(|(_, s)| self.save.new_column_numeric(self.window_id(book_row), &s))
    }

    /// The computed cell (cell formula or link) at row `row`, column `col` of `book_row`'s
    /// sheet `sheet`.
    pub(crate) fn computed_at(
        &self,
        book_row: usize,
        sheet: usize,
        col: usize,
        row: usize,
    ) -> Option<&exodus_opj::cellformula::FormulaCell> {
        if self.computed.is_empty() {
            return None;
        }
        let c = self.worksheet(book_row, sheet)?.columns.get(col)?;
        self.computed
            .get(self.window_id(book_row), sheet, &c.name, row)
    }

    /// Whether column `col` of `book_row`'s sheet `sheet` holds dates (`dates.rs`).
    pub(crate) fn is_date_col(&self, book_row: usize, sheet: usize, col: usize) -> bool {
        if self.date_cols.is_empty() {
            return false;
        }
        let Some(ws) = self.worksheet(book_row, sheet) else {
            return false;
        };
        ws.columns.get(col).is_some_and(|c| {
            self.date_cols
                .contains(&(self.window_id(book_row), ws.name.clone(), c.name.clone()))
        })
    }

    /// The cell at `row`, `col` as a date, when its column holds dates and it holds a day
    /// number.
    pub(crate) fn date_at(
        &self,
        book_row: usize,
        sheet: usize,
        col: usize,
        row: usize,
    ) -> Option<String> {
        if !self.is_date_col(book_row, sheet, col) {
            return None;
        }
        let v = sheetedit::number_at(self.worksheet(book_row, sheet)?, col, row)?;
        crate::dates::format(v)
    }

    /// The text a cell starts editing with, and the inspector shows: every digit, or in a date
    /// column the date, when it gives back the value bit for bit.
    pub(crate) fn edit_text_at(
        &self,
        book_row: usize,
        sheet: usize,
        col: usize,
        row: usize,
    ) -> String {
        let Some(ws) = self.worksheet(book_row, sheet) else {
            return String::new();
        };
        match self.date_at(book_row, sheet, col, row) {
            Some(d)
                if crate::dates::parse(&d).map(f64::to_bits)
                    == sheetedit::number_at(ws, col, row).map(f64::to_bits) =>
            {
                d
            }
            _ => sheetedit::edit_text(ws, col, row),
        }
    }

    /// Whether every date of a date column falls in one year (cached until the data change).
    fn one_year(&self, book_row: usize, sheet: usize, col: usize) -> bool {
        let key = (self.window_id(book_row), sheet, col);
        if let Some(&(rev, yes)) = self.one_year.borrow().get(&key)
            && rev == self.data_rev
        {
            return yes;
        }
        let yes = self.worksheet(book_row, sheet).is_some_and(|ws| {
            let n = sheetedit::rows(ws);
            let mut years = (0..n)
                .filter_map(|r| sheetedit::number_at(ws, col, r))
                .filter_map(|v| exodus_plot::civil_date(v).map(|d| d.0));
            let first = years.next();
            first.is_some() && years.all(|y| Some(y) == first)
        });
        self.one_year.borrow_mut().insert(key, (self.data_rev, yes));
        yes
    }

    /// Whether any date of a date column has a time of day (cached until the data change).
    pub(crate) fn any_time(&self, book_row: usize, sheet: usize, col: usize) -> bool {
        let key = (self.window_id(book_row), sheet, col);
        if let Some(&(rev, yes)) = self.has_time.borrow().get(&key)
            && rev == self.data_rev
        {
            return yes;
        }
        let yes = self.worksheet(book_row, sheet).is_some_and(|ws| {
            (0..sheetedit::rows(ws))
                .filter_map(|r| sheetedit::number_at(ws, col, r))
                .any(crate::dates::has_time)
        });
        self.has_time.borrow_mut().insert(key, (self.data_rev, yes));
        yes
    }

    /// The most characters a cell of date column `col` shows in the grid (cached until the
    /// data change): the grid sizes its columns to it.
    pub(crate) fn date_chars(&self, book_row: usize, sheet: usize, col: usize) -> usize {
        let key = (self.window_id(book_row), sheet, col);
        if let Some(&(rev, n)) = self.date_chars.borrow().get(&key)
            && rev == self.data_rev
        {
            return n;
        }
        let (time, one) = (
            self.any_time(book_row, sheet, col),
            self.one_year(book_row, sheet, col),
        );
        let n = self.worksheet(book_row, sheet).map_or(0, |ws| {
            (0..sheetedit::rows(ws))
                .filter_map(|r| sheetedit::number_at(ws, col, r))
                .filter_map(|v| crate::dates::format_with(v, time))
                .map(|d| {
                    let d = if one {
                        crate::dates::without_year(&d)
                    } else {
                        &d
                    };
                    d.chars().count()
                })
                .max()
                .unwrap_or(0)
        });
        self.date_chars.borrow_mut().insert(key, (self.data_rev, n));
        n
    }

    /// Whether the cell is in a masked row of its column (Origin shows its text red).
    pub fn cell_masked(win: &Window, sheet: usize, col: usize, row: usize) -> bool {
        let Window::Workbook(b) = win else {
            return false;
        };
        b.sheets
            .get(sheet)
            .and_then(|s| s.columns.get(col))
            .is_some_and(|c| c.mask.contains(row))
    }

    /// What the inspector says about masks in the selected columns: how many rows are masked
    /// and what that means, and that a mask in the file is not understood (the points of such
    /// a column are drawn and fitted as ordinary ones).
    fn mask_lines(&self, book_row: usize, sheet: usize, cols: Range<usize>, w: f64) -> Vec<String> {
        let Some(ws) = self.worksheet(book_row, sheet) else {
            return Vec::new();
        };
        let (mut masked, mut with, mut unreadable) = (0, 0, 0);
        for c in cols.filter_map(|c| ws.columns.get(c)) {
            masked += c.mask.count();
            with += usize::from(!c.mask.is_empty());
            unreadable += usize::from(c.mask.is_unreadable());
        }
        let mut lines = Vec::new();
        if masked > 0 {
            let text = if with == 1 {
                format!(
                    "{} masked, shown red. Fits and statistics leave them out.",
                    plural(masked, "row", "rows")
                )
            } else {
                format!(
                    "{} masked in {}, shown red. Fits and statistics leave them out.",
                    plural(masked, "cell", "cells"),
                    plural(with, "column", "columns")
                )
            };
            lines.extend(self.note_lines(&text, w));
        }
        if unreadable > 0 {
            let text = format!(
                "{} a mask this file stores in a form not understood: points it masks are drawn and fitted as ordinary points.",
                if unreadable == 1 {
                    "This column has"
                } else {
                    "Some columns have"
                }
            );
            lines.extend(self.note_lines(&text, w));
        }
        lines
    }

    /// A cell as the grid draws it: its text, whether it holds text, whether it is computed
    /// (a cell formula or link, marked in its corner), and whether the text is a muted stand-in
    /// for a report link whose value the file does not hold. A date column shows its numbers
    /// as dates.
    pub fn shown_cell(
        &self,
        book_row: usize,
        win: &Window,
        sheet: usize,
        col: usize,
        row: usize,
    ) -> (String, bool, bool, bool) {
        let (s, text) = table::shown(win, sheet, col, row);
        let date = self.date_at(book_row, sheet, col, row).map(|d| {
            // A column with a time anywhere shows it on every row.
            if self.any_time(book_row, sheet, col)
                && let Some(v) = sheetedit::number_at(self.worksheet(book_row, sheet)?, col, row)
            {
                return crate::dates::format_with(v, true);
            }
            Some(d)
        });
        let s = match (text, date.flatten()) {
            // A column of one year leaves the year out, so the time of day fits.
            (false, Some(d)) if self.one_year(book_row, sheet, col) => {
                crate::dates::without_year(&d).to_string()
            }
            (false, Some(d)) => d,
            _ => s,
        };
        let computed = self.computed_at(book_row, sheet, col, row).is_some();
        if computed && let Some((shown, resolved)) = self.report_link(book_row, sheet, col, row) {
            return (shown, true, true, !resolved);
        }
        (s, text, computed, false)
    }

    /// Whether a column shows text rather than numbers: of its first rows that hold anything,
    /// more text than numbers. The header aligns the way the cells do.
    pub(crate) fn column_is_text(
        &self,
        book_row: usize,
        win: &Window,
        sheet: usize,
        col: usize,
        rows: usize,
    ) -> bool {
        let (mut text, mut num) = (0usize, 0usize);
        for row in 0..rows.min(200) {
            let (s, is_text, _, _) = self.shown_cell(book_row, win, sheet, col, row);
            if s.is_empty() || s == "--" {
                continue;
            }
            if is_text {
                text += 1;
            } else {
                num += 1;
            }
        }
        text > num
    }

    /// What a link into an analysis report shows (`docs/worksheet.md`, "Report links"): the
    /// value from the report tree stored in the file, or, when the file holds no such value,
    /// a short muted form (`FitLinear1 \u{b7} Intercept`). The bool says which: true for a
    /// value. `None` for a cell that is no such link, or that the evaluator already resolved.
    /// The cell keeps its stored link text; this is only what the grid draws.
    pub(crate) fn report_link(
        &self,
        book_row: usize,
        sheet: usize,
        col: usize,
        row: usize,
    ) -> Option<(String, bool)> {
        let fc = self.computed_at(book_row, sheet, col, row)?;
        if !fc.text.starts_with("cell://") {
            return None;
        }
        let ws = self.worksheet(book_row, sheet)?;
        // Still the link text: the evaluator found no value for it.
        if crate::links::cell_in(ws, &fc.column, row)
            != Some(exodus_model::Cell::Text(fc.text.clone()))
        {
            return None;
        }
        let Some(Window::Workbook(b)) = self.window(book_row) else {
            return None;
        };
        let linked = exodus_opj::report::parse_link(&fc.text, &b.name, &ws.name)?;
        match self.reports.resolve(&linked) {
            Some(r) => Some((crate::links::resolved_text(&r), true)),
            None => exodus_opj::report::short_form(&fc.text, &ws.name).map(|t| (t, false)),
        }
    }

    /// Why `ops` cannot run on `book_row`'s sheet `sheet`: they would change, move or remove a
    /// cell formula or link, which the writer cannot write and the window does not pretend to.
    pub(crate) fn computed_refusal(
        &self,
        book_row: usize,
        sheet: usize,
        ops: &[Op],
    ) -> Option<String> {
        let id = self.window_id(book_row);
        if self.computed.is_empty() || !self.computed.in_sheet(id, sheet) {
            return None;
        }
        let ws = self.worksheet(book_row, sheet)?;
        let mut after = ws.clone();
        sheetedit::apply(&mut after, ops, true).ok()?;
        for fc in self.computed.of_sheet(id, sheet) {
            let before = crate::links::cell_in(ws, &fc.column, fc.row);
            if !crate::links::same(
                before.as_ref(),
                crate::links::cell_in(&after, &fc.column, fc.row).as_ref(),
            ) {
                let col = ws.columns.iter().position(|c| c.name == fc.column)?;
                let name = sheetedit::cell_name(ws, fc.row, col);
                return Some(format!("{name}: {}", crate::links::why_not(fc)));
            }
        }
        None
    }

    /// Why rows cannot be inserted (`delete` false) or deleted, `n` at `at` of `book_row`'s
    /// sheet `sheet`, in a project with cell formulas or links: asked of the writer itself, on
    /// the file as read, so the window refuses what Save would. Its reason about formulas or
    /// links comes first, then cells of the sheet that would move ([`Viewer::run_sheet`]),
    /// then any other reason it gives. A book the file does not have is not asked about.
    fn rows_refusal(
        &self,
        book_row: usize,
        sheet: usize,
        (at, n, delete): (usize, usize, bool),
        ops: &[Op],
    ) -> Option<String> {
        let writer = self.writer_rows_refusal(book_row, sheet, at, n, delete);
        match writer {
            Some(m) if m.contains("cell formula") => Some(crate::save::plain(&m)),
            other => self
                .computed_refusal(book_row, sheet, ops)
                .or_else(|| other.map(|m| crate::save::plain(&m))),
        }
    }

    /// The writer's own message refusing the row change of [`Viewer::rows_refusal`].
    fn writer_rows_refusal(
        &self,
        book_row: usize,
        sheet: usize,
        at: usize,
        n: usize,
        delete: bool,
    ) -> Option<String> {
        if self.computed.is_empty() {
            return None;
        }
        let doc = self.save.doc.as_ref()?;
        let name = self.worksheet(book_row, sheet)?.name.clone();
        let id = self.window_id(book_row);
        let mut pe = exodus_opj::ProjectEdit::open(doc.bytes.clone()).ok()?;
        let id = crate::savegraph::file_id(&pe.original().project, &self.project, id);
        let r = if delete {
            pe.delete_rows(id, &name, at, n)
        } else {
            pe.insert_rows(id, &name, at, n)
        };
        let msg = crate::save::edit_message(&r.err()?);
        (!msg.starts_with("no workbook") && !msg.starts_with("no sheet")).then_some(msg)
    }

    pub fn run_sheet(&mut self, book_row: usize, sheet: usize, ops: Vec<Op>, label: &str) -> bool {
        if ops.is_empty() {
            return false;
        }
        // The next stored edit retires the note about text an exit dropped.
        self.lost_note = None;
        // What the file cannot hold is refused here, before anything changes, in the writer's
        // words: a sheet already past the limit may still shrink.
        if let Some(ws) = self.worksheet(book_row, sheet) {
            let (now, after) = (sheetedit::rows(ws), sheetedit::rows_after(ws, &ops));
            if after > now
                && let Some(why) = sheetedit::rows_refusal(after)
            {
                self.sheet_warning = Some(format!("{label}: not done, {why}"));
                return false;
            }
        }
        if let Some(why) = self.computed_refusal(book_row, sheet, &ops) {
            self.sheet_warning = Some(format!("{label}: not done, {why}"));
            return false;
        }
        let (ops, formulas) = self.follow_formulas(book_row, sheet, ops);
        let (book, sheet_name) = (self.book_name(book_row), self.sheet_name(book_row, sheet));
        // Two books of one name: the label says which one.
        let shown = crate::view::shown_name(&self.project, self.window_id(book_row), &book);
        // A book of several sheets: the label says which sheet.
        let several = crate::sheettabs::sheet_names(self.window(book_row)).len() > 1;
        let label = &match (shown == book, several) {
            (true, false) => label.to_string(),
            (true, true) => format!("{label} in {sheet_name}"),
            (false, false) => format!("{label} in {shown}"),
            (false, true) => format!("{label} in {shown} \u{b7} {sheet_name}"),
        };
        let note = self.data_note(book_row, sheet, &ops);
        let change = SheetChange {
            book_row,
            sheet,
            book_id: self.window_id(book_row),
            book,
            sheet_name,
            ops,
            new_sheet: None,
        };
        let cmd = Command {
            tree: None,
            label: label.to_string(),
            changes: Vec::new(),
            fit: None,
            sheet: Some(Box::new(change)),
            graph: None,
            style: None,
        };
        let mut store = ProjectAxes {
            project: &mut self.project,
            rows: &self.rows,
            fits: &mut self.fits,
        };
        self.history.run(&mut store, cmd);
        self.sheet_changed(book_row);
        self.flash = Some(label.to_string());
        self.sheet_warning = formulas.or(note);
        true
    }

    /// After a change to the cells of workbook `book_row`: every graph plotting from it is
    /// laid out again, and the statistics are computed again.
    pub fn sheet_changed(&mut self, book_row: usize) {
        // The cell formulas and links follow at once, in this book and in any other: none
        // shows a value its cells no longer give (`links.rs`).
        let changed = self.computed.apply(&mut self.project);
        let others: Vec<usize> = changed
            .into_iter()
            .filter_map(|id| self.row_of(id))
            .filter(|&r| r != book_row)
            .collect();
        self.data_changed(book_row);
        for r in others {
            self.data_changed(r);
        }
    }

    /// [`Viewer::sheet_changed`] for one book, its computed cells already up to date.
    fn data_changed(&mut self, book_row: usize) {
        self.data_rev += 1;
        let (id, book) = (self.window_id(book_row), self.book_name(book_row));
        let ours = |c: &exodus_model::ColumnRef| c.points_into(id, &book);
        let graphs: Vec<usize> = (0..self.rows.len())
            .filter(|&r| self.rows[r].kind == Kind::Graph)
            .filter(|&r| match self.window(r) {
                Some(Window::Graph(g)) => g
                    .layers
                    .iter()
                    .flat_map(|l| &l.plots)
                    .any(|p| p.columns().any(ours)),
                _ => false,
            })
            .collect();
        self.relayout(&graphs);
    }

    /// What else the operations touch, for the status bar: graphs whose plots lose the data of
    /// a deleted column, fits made from data that changed.
    fn data_note(&self, book_row: usize, sheet: usize, ops: &[Op]) -> Option<String> {
        let ws = self.worksheet(book_row, sheet)?;
        let (book, sheet_name) = (self.book_name(book_row), ws.name.clone());
        let id = self.window_id(book_row);
        let mut gone: BTreeSet<String> = BTreeSet::new();
        let mut changed: BTreeSet<String> = BTreeSet::new();
        for op in ops {
            match op {
                Op::RemoveColumn { column, .. } => {
                    gone.insert(column.name.clone());
                }
                Op::Splice { col, .. } | Op::Retype { col, .. } => {
                    if let Some(c) = ws.columns.get(*col) {
                        changed.insert(c.name.clone());
                    }
                }
                _ => {}
            }
        }
        let mut lost: Vec<String> = Vec::new();
        for r in 0..self.rows.len() {
            let Some(Window::Graph(g)) = self.window(r) else {
                continue;
            };
            let mut cols: BTreeSet<String> = BTreeSet::new();
            for p in g.layers.iter().flat_map(|l| &l.plots) {
                for c in p.columns() {
                    if c.points_into(id, &book) && c.sheet == sheet_name && gone.contains(&c.column)
                    {
                        cols.insert(c.column.clone());
                    }
                }
            }
            if !cols.is_empty() {
                lost.push(format!(
                    "{} lost the data of {}",
                    g.name,
                    cols.into_iter().collect::<Vec<_>>().join(", ")
                ));
            }
        }
        let stale: BTreeSet<String> = self
            .fits
            .records
            .iter()
            .filter(|f| {
                let s = &f.source;
                (if s.book_id.is_none() {
                    s.book == book
                } else {
                    s.book_id == id
                }) && s.sheet == sheet_name
            })
            .filter(|f| {
                let used = [
                    Some(&f.source.x_name),
                    Some(&f.source.y_name),
                    f.source.sigma_name.as_ref(),
                ];
                used.into_iter()
                    .flatten()
                    .any(|n| changed.contains(n) || gone.contains(n))
            })
            .map(|f| f.target.graph.clone())
            .collect();
        let mut parts = lost;
        if !stale.is_empty() {
            parts.push(format!(
                "the fit in {} used this data: refit to update it",
                stale.into_iter().collect::<Vec<_>>().join(", ")
            ));
        }
        if parts.is_empty() {
            return None;
        }
        let mut s = parts.join("; ");
        if !gone.is_empty() {
            s.push_str(concat!(
                " (",
                crate::platform::keys!("Z"),
                " brings it back)"
            ));
        }
        Some(s)
    }

    /// The names a new column must not take in sheet `sheet` of `book_row`: its columns' and
    /// every name a plot still points at there.
    pub(crate) fn taken_names(&self, book_row: usize, sheet: usize) -> BTreeSet<String> {
        let Some(ws) = self.worksheet(book_row, sheet) else {
            return BTreeSet::new();
        };
        let (id, book) = (self.window_id(book_row), self.book_name(book_row));
        let mut taken: BTreeSet<String> = ws.columns.iter().map(|c| c.name.clone()).collect();
        for r in 0..self.rows.len() {
            if let Some(Window::Graph(g)) = self.window(r) {
                for p in g.layers.iter().flat_map(|l| &l.plots) {
                    for c in p.columns() {
                        if c.points_into(id, &book) && c.sheet == ws.name {
                            taken.insert(c.column.clone());
                        }
                    }
                }
            }
        }
        taken
    }

    /// What a command on the selection works on: the cells, the rows of a row selection.
    pub(crate) fn target(&self) -> Option<SheetTarget> {
        match &self.sel {
            Selection::Cells { .. } => {
                let (b, s, sel) = self.cells_sel()?;
                let ws = self.worksheet(b, s)?;
                let block = sel.block(sheetedit::rows(ws), ws.columns.len());
                let runs = vec![block.rows.clone()];
                Some(SheetTarget {
                    book_row: b,
                    sheet: s,
                    sel,
                    block,
                    runs,
                })
            }
            Selection::Rows { book, sheet, rows } => {
                // Rows marked through a graph's points edit only a book that is on screen.
                let b = self.row_of(*book).filter(|&b| self.ws.on_screen(b))?;
                let s = table::sheet_index(self.window(b)?, sheet);
                let ws = self.worksheet(b, s)?;
                let first = *rows.iter().next()?;
                let last = *rows.iter().next_back()?;
                let sel = GridSel::rows(first, last);
                let mut block = sel.block(sheetedit::rows(ws), ws.columns.len());
                block.rows = first..last + 1;
                Some(SheetTarget {
                    book_row: b,
                    sheet: s,
                    sel,
                    block,
                    runs: runs_desc(rows).into_iter().rev().collect(),
                })
            }
            _ => None,
        }
    }

    /// When the selection names worksheet cells or rows of a book that is not on screen, says
    /// so: nothing is `done` out of sight.
    fn say_off_screen(&mut self, done: &str) {
        if matches!(self.sel, Selection::Cells { .. } | Selection::Rows { .. }) {
            self.sheet_warning = Some(format!(
                "Nothing {done}: the selected cells are in a book that is not on screen"
            ));
        }
    }

    /// Empties the selected cells, one undoable command.
    pub fn clear_cells(&mut self) -> bool {
        let Some(t) = self.target() else {
            self.say_off_screen("cleared");
            return false;
        };
        if self.reaches_hidden(t.book_row, t.sheet, t.block.cols.clone()) {
            return false;
        }
        let Some(ws) = self.worksheet(t.book_row, t.sheet) else {
            return false;
        };
        let mut ops = Vec::new();
        for r in &t.runs {
            ops.extend(sheetedit::clear(ws, r.clone(), t.block.cols.clone()));
        }
        let label = format!("Clear {}", block_name(ws, &t.block, t.sel.shape));
        if ops.is_empty() {
            self.flash = Some(format!("{label}: nothing to clear"));
            return false;
        }
        self.run_sheet(t.book_row, t.sheet, ops, &label)
    }

    /// The selected cells as tab-separated values, and what they are ("B3:C10").
    pub fn copy_cells(&self) -> Option<(String, String)> {
        let (b, s, sel) = self.cells_sel()?;
        let ws = self.worksheet(b, s)?;
        let block = sel.block(sheetedit::rows(ws), ws.columns.len());
        let block = Block {
            rows: block.rows.start..block.rows.end.min(sheetedit::rows(ws)),
            ..block
        };
        if block.rows.is_empty() || block.cols.is_empty() {
            return None;
        }
        let text = table::tsv_block(self.window(b)?, s, block.rows.clone(), block.cols.clone());
        // A date column gives its dates as shown, each the whole date that reads back as the
        // same day number (pasting gives that number again), else every digit.
        let dated: Vec<usize> = block
            .cols
            .clone()
            .filter(|&c| self.is_date_col(b, s, c))
            .collect();
        if dated.is_empty() {
            return Some((text, block_name(ws, &block, sel.shape)));
        }
        let mut out = String::with_capacity(text.len());
        for (line, r) in text.split_inclusive('\n').zip(block.rows.clone()) {
            let (body, end) = match line.strip_suffix('\n') {
                Some(b) => (b, "\n"),
                None => (line, ""),
            };
            let cells: Vec<String> = body
                .split('\t')
                .zip(block.cols.clone())
                .map(|(cell, c)| {
                    let Some(v) = sheetedit::number_at(ws, c, r).filter(|_| dated.contains(&c))
                    else {
                        return cell.to_string();
                    };
                    // As the column shows it (00:00 where it has times), with the year.
                    match crate::dates::format_with(v, self.any_time(b, s, c)) {
                        Some(d)
                            if crate::dates::parse(&d).map(f64::to_bits) == Some(v.to_bits()) =>
                        {
                            d
                        }
                        _ => cell.to_string(),
                    }
                })
                .collect();
            out.push_str(&cells.join("\t"));
            out.push_str(end);
        }
        Some((out, block_name(ws, &block, sel.shape)))
    }

    /// Pastes tab-separated `text` at the selection (`gridsel::paste_block` says where it may
    /// write) as one undoable command; the pasted cells are selected afterwards.
    pub fn paste_cells(&mut self, text: &str) -> bool {
        let Some(t) = self.target() else {
            self.say_off_screen("pasted");
            return false;
        };
        if t.runs.len() > 1 {
            self.sheet_warning =
                Some("Nothing pasted: select one cell or one block of rows to paste into".into());
            return false;
        }
        let block = sheetedit::Tsv::parse(text);
        let (h, w) = (block.height(), block.width());
        if h == 0 || w == 0 {
            self.sheet_warning = Some("Nothing pasted: the pasteboard holds no cells".into());
            return false;
        }
        let Some(ws) = self.worksheet(t.book_row, t.sheet) else {
            return false;
        };
        let lens = |c: usize| ws.columns.get(c).map_or(0, |c| sheetedit::len(&c.data));
        let target = match crate::gridsel::paste_block(
            &t.sel,
            sheetedit::rows(ws),
            &lens,
            ws.columns.len(),
            h,
            w,
        ) {
            Ok(b) => b,
            Err(e) => {
                self.sheet_warning = Some(e);
                return false;
            }
        };
        if self.reaches_hidden(t.book_row, t.sheet, target.cols.clone()) {
            return false;
        }
        let Some(ws) = self.worksheet(t.book_row, t.sheet) else {
            return false;
        };
        // Dates pasted into a date column are their day numbers, as typed (QA4 D1).
        let dated: Vec<bool> = (0..w)
            .map(|j| self.is_date_col(t.book_row, t.sheet, target.cols.start + j))
            .collect();
        let rewritten;
        let block = if dated.contains(&true) {
            match crate::dates::paste_text(text, &dated) {
                Ok(s) => {
                    rewritten = s;
                    sheetedit::Tsv::parse(&rewritten)
                }
                Err((r, c, why)) => {
                    let name =
                        sheetedit::cell_name(ws, target.rows.start + r, target.cols.start + c);
                    self.sheet_warning = Some(format!("Nothing pasted: {name}: {why}"));
                    return false;
                }
            }
        } else {
            block
        };
        let taken = self.taken_names(t.book_row, t.sheet);
        let opju = self.opju();
        let numeric = self.new_column_numeric(t.book_row, t.sheet);
        let Some(ws) = self.worksheet(t.book_row, t.sheet) else {
            return false;
        };
        let ops = match sheetedit::paste(
            ws,
            target.rows.start,
            target.cols.start,
            &block,
            &taken,
            opju,
            numeric,
        ) {
            Ok(ops) => ops,
            Err(e) => {
                self.sheet_warning = Some(e);
                return false;
            }
        };
        // Live formula columns are computed again, never written by a paste.
        let mut computed = Vec::new();
        let ops: Vec<Op> = ops
            .into_iter()
            .filter(|op| {
                let live = matches!(op, Op::Splice { col, .. } | Op::Retype { col, .. }
                    if crate::sheetlive::is_live(ws, *col));
                if let (true, Op::Splice { col, .. } | Op::Retype { col, .. }) = (live, op) {
                    computed.push(*col);
                }
                !live
            })
            .collect();
        computed.dedup();
        let computed = crate::sheetlive::computed_note(ws, &computed);
        let first = sheetedit::cell_name(ws, target.rows.start, target.cols.start);
        let label = if h * w == 1 {
            format!("Paste into {first}")
        } else {
            format!("Paste {h} x {w} cells at {first}")
        };
        let ok = self.run_sheet(t.book_row, t.sheet, ops, &label);
        if let Some(why) = computed {
            self.sheet_warning = Some(if ok {
                format!("{label}: left out, {why}")
            } else {
                format!("Nothing pasted: {why}")
            });
        }
        let mut sel = GridSel::cell(target.rows.start, target.cols.start);
        sel.cursor = Pos {
            row: target.rows.end - 1,
            col: target.cols.end - 1,
        };
        self.select_cells(t.book_row, t.sheet, sel);
        self.reveal_cursor();
        ok
    }

    /// Carries out a context menu item.
    pub fn do_grid_menu(&mut self, c: MenuCmd) {
        let Some(t) = self.target() else {
            return;
        };
        let cols = t.block.cols.clone();
        if c == MenuCmd::DeleteColumns && self.reaches_hidden(t.book_row, t.sheet, cols.clone()) {
            return;
        }
        let Some(ws) = self.worksheet(t.book_row, t.sheet) else {
            return;
        };
        let col_names = block_name(
            ws,
            &Block {
                rows: 0..0,
                cols: cols.clone(),
            },
            Shape::Columns,
        );
        match c {
            MenuCmd::Designate(d) => self.designate(d),
            MenuCmd::InsertColumnsLeft | MenuCmd::InsertColumnsRight => {
                let n = cols.len().max(1);
                let at = if c == MenuCmd::InsertColumnsLeft {
                    cols.start
                } else {
                    cols.end
                };
                let numeric = self.new_column_numeric(t.book_row, t.sheet);
                let ops = sheetedit::insert_columns_of(
                    at,
                    n,
                    &self.taken_names(t.book_row, t.sheet),
                    numeric,
                );
                let label = if n == 1 {
                    "Insert column".to_string()
                } else {
                    format!("Insert {n} columns")
                };
                self.run_sheet(t.book_row, t.sheet, ops, &label);
                self.select_cells(t.book_row, t.sheet, GridSel::columns(at, at + n - 1));
            }
            MenuCmd::ToggleHidden => self.toggle_hidden(t.book_row, t.sheet),
            MenuCmd::RenameColumn => {
                self.begin_column_name(t.book_row, t.sheet, cols.start);
            }
            MenuCmd::DeleteColumns => {
                let ops = sheetedit::delete_columns(ws, cols.clone());
                let label = if cols.len() == 1 {
                    format!("Delete column {col_names}")
                } else {
                    format!("Delete columns {col_names}")
                };
                let left = ws.columns.len() - cols.len().min(ws.columns.len());
                let row = t.sel.cursor.row;
                self.run_sheet(t.book_row, t.sheet, ops, &label);
                if left == 0 {
                    self.sel = Selection::None;
                } else {
                    let col = cols.start.min(left - 1);
                    self.select_cells(t.book_row, t.sheet, GridSel::cell(row, col));
                }
            }
            MenuCmd::InsertRowsAbove | MenuCmd::InsertRowsBelow => {
                let n = if t.runs.len() == 1 {
                    t.block.height().max(1)
                } else {
                    1
                };
                let at = if c == MenuCmd::InsertRowsAbove {
                    t.block.rows.start
                } else {
                    t.block.rows.end
                };
                let ops = sheetedit::insert_rows(ws, at, n);
                let label = if n == 1 {
                    format!("Insert row {}", at + 1)
                } else {
                    format!("Insert {n} rows at {}", at + 1)
                };
                if let Some(why) = self.rows_refusal(t.book_row, t.sheet, (at, n, false), &ops) {
                    self.sheet_warning = Some(format!("{label}: not done, {why}"));
                    return;
                }
                if ops.is_empty() {
                    self.flash = Some("No column reaches that row: nothing to insert".into());
                    return;
                }
                self.run_sheet(t.book_row, t.sheet, ops, &label);
                self.sel = Selection::None;
                self.select_cells(t.book_row, t.sheet, GridSel::rows(at, at + n - 1));
            }
            MenuCmd::DeleteRows => {
                let mut ops = Vec::new();
                let mut n = 0;
                for r in t.runs.iter().rev() {
                    n += r.len();
                    ops.extend(sheetedit::delete_rows(ws, r.clone()));
                }
                let label = if n == 1 {
                    format!("Delete row {}", t.block.rows.start + 1)
                } else {
                    format!("Delete {n} rows")
                };
                if let Some(why) = t.runs.iter().find_map(|r| {
                    self.rows_refusal(t.book_row, t.sheet, (r.start, r.len(), true), &ops)
                }) {
                    self.sheet_warning = Some(format!("{label}: not done, {why}"));
                    return;
                }
                let first = t.block.rows.start;
                self.run_sheet(t.book_row, t.sheet, ops, &label);
                self.select_cells(t.book_row, t.sheet, GridSel::cell(first, t.sel.cursor.col));
            }
            MenuCmd::Clear => {
                self.clear_cells();
            }
            MenuCmd::SetColumnValues => self.open_set_values(),
            MenuCmd::Plot => self.begin_plot(),
            _ => {}
        }
    }

    /// Sets the designation of the selected columns, one undoable command.
    pub fn designate(&mut self, d: Designation) {
        let Some(t) = self.target() else {
            return;
        };
        let Some(ws) = self.worksheet(t.book_row, t.sheet) else {
            return;
        };
        let mut ops = Vec::new();
        for c in t.block.cols.clone() {
            if let Some(col) = ws.columns.get(c) {
                let mut m = sheetedit::meta(col);
                m.designation = d;
                ops.extend(sheetedit::set_meta(ws, c, m));
            }
        }
        let names = block_name(
            ws,
            &Block {
                rows: 0..0,
                cols: t.block.cols.clone(),
            },
            Shape::Columns,
        );
        let label = format!("Set {names} as {}", designation_name(d));
        if !self.run_sheet(t.book_row, t.sheet, ops, &label) {
            self.flash = Some(format!("{names} is {} already", designation_name(d)));
        }
    }

    // -- inspector ---------------------------------------------------------------------------

    /// A press in the inspector while cells are selected. Returns whether it took it.
    pub fn press_sheet_inspector(&mut self, ins: Rect, pos: Point) -> bool {
        let Some((b, s, sel)) = self.cells_sel() else {
            return false;
        };
        if self.press_analysis(pos) {
            return true;
        }
        if sel.shape != Shape::Columns {
            return false;
        }
        let panel = column_panel(ins);
        if let Some(d) = panel.designation_at(pos) {
            self.designate(d);
            return true;
        }
        if self.set_values.is_some() {
            self.press_form(ins, pos);
            return true;
        }
        let ext = self.extent(b, s);
        let block = sel.block(ext.rows, ext.cols);
        if block.width() == 1
            && let Some(f) = panel.field_at(pos)
        {
            self.begin_meta_edit(b, s, block.cols.start, f);
            return true;
        }
        if block.width() == 1 && layout::contains(panel.set_values, pos) {
            self.open_set_values();
            return true;
        }
        false
    }

    /// Whether `pos` is over a field of the column inspector (for the pointer).
    pub fn over_sheet_field(&self, ins: Rect, pos: Point) -> Option<bool> {
        let (_, _, sel) = self.cells_sel()?;
        if sel.shape != Shape::Columns || self.analysis.tab != crate::analysisview::Tab::Column {
            return None;
        }
        if let Some(f) = self.form_rects(ins) {
            return f.slot_at(pos).map(|_| true);
        }
        let panel = column_panel(ins);
        if panel.field_at(pos).is_some() {
            Some(true)
        } else if panel.designation_at(pos).is_some() {
            Some(false)
        } else {
            None
        }
    }

    /// The statistics of the selection, per column (at most [`STAT_COLS`]), computed once per
    /// selection and change; a large selection on a thread, `None` until it is done.
    fn selection_stats(&mut self) -> Option<Vec<(String, Stats)>> {
        let (b, s, sel) = self.cells_sel()?;
        let ws = self.worksheet(b, s)?;
        let block = sel.block(sheetedit::rows(ws), ws.columns.len());
        let key = StatsKey {
            book_row: b,
            sheet: s,
            block: block.clone(),
            rev: self.data_rev,
        };
        let large = block.cells() > STATS_THREAD_CELLS;
        let mut job = std::mem::take(&mut self.analysis.stats);
        let ws = self.worksheet(b, s)?;
        let out = job
            .get(&key, large, || {
                let columns: Vec<_> = block
                    .cols
                    .clone()
                    .take(STAT_COLS)
                    .filter_map(|c| ws.columns.get(c).cloned())
                    .collect();
                move || {
                    columns
                        .iter()
                        .map(|c| {
                            let s = stats::of_column(&c.data, block.rows.clone(), &c.mask);
                            (c.name.clone(), s)
                        })
                        .collect::<Vec<_>>()
                }
            })
            .cloned();
        self.analysis.stats = job;
        out
    }

    /// The inspector for selected cells: the column panel for one whole column, the cursor
    /// cell's value with every digit for cells, and the statistics.
    pub fn inspect_cells(&mut self, p: &mut Painter<'_>, ins: Rect) {
        self.stat_hits.clear();
        let th = p.th;
        let Some((b, s, sel)) = self.cells_sel() else {
            return;
        };
        if self.analysis.tab != crate::analysisview::Tab::Column {
            self.draw_analysis(p, ins);
            return;
        }
        let Some(ws) = self.sheet_info(b, s, sel.cursor) else {
            return;
        };
        let x = ins.x + INSPECTOR_PAD;
        let w = ins.width - 2.0 * INSPECTOR_PAD;
        let mut y = ins.y + INSPECTOR_PAD;
        if self.cells_panel_open() {
            let title = self.current_op().map_or("Curve operations", |o| o.name());
            heading(p, x, &mut y, "Process", title);
            self.draw_process(p, crate::processview::Flow { x, w, y });
            return;
        }
        let process = self.selected_y_column().is_some();
        let block = sel.block(ws.rows, ws.columns.len());
        let name = block_name(&ws.as_sheet(), &block, sel.shape);
        if sel.shape == Shape::Columns {
            let single = block.width() == 1;
            let title = match ws.columns.get(block.cols.start) {
                Some(c) if single && !c.long_name.is_empty() => {
                    format!("{} \u{b7} {}", c.name, c.long_name)
                }
                _ => name.clone(),
            };
            heading(
                p, x, &mut y, // The switch beside it says "Column".
                "", &title,
            );
            let panel = column_panel(ins);
            // Designation: one cell per kind, the column's own filled.
            let d = panel.designation;
            p.text(
                d.x,
                d.y - 10.0,
                "Designation",
                11.0,
                false,
                th.muted,
                HAlign::Left,
            );
            let mut current: Vec<Designation> = block
                .cols
                .clone()
                .filter_map(|c| ws.columns.get(c).map(|c| c.designation))
                .collect();
            current.dedup();
            p.round(d, 9., Some(th.inset), None);
            let cw = d.width / DESIGNATIONS.len() as f64;
            for (i, (des, tag)) in DESIGNATIONS.iter().enumerate() {
                let cell = Rect {
                    x: d.x + i as f64 * cw,
                    width: cw,
                    ..d
                };
                let on = current.len() == 1 && current.contains(des);
                crate::inspector::segment(p, crate::paint::inset(cell, 2.), on, false);
                p.text(
                    cell.x + cw / 2.0,
                    d.y + d.height / 2.0,
                    tag,
                    12.0,
                    on,
                    if on { th.text } else { th.muted },
                    HAlign::Center,
                );
            }
            let editing = self.cell_edit.clone().filter(|e| {
                e.book_row == b && e.sheet == s && matches!(e.target, Target::Meta { .. })
            });
            let form = self
                .set_values
                .as_ref()
                .is_some_and(|f| {
                    single && f.book_row == b && f.sheet == s && f.col == block.cols.start
                })
                .then(|| self.draw_set_values(p, ins))
                .flatten();
            for f in MetaField::ALL.into_iter().filter(|_| form.is_none()) {
                let r = panel.field(f);
                p.text(
                    r.x,
                    r.y - 10.0,
                    f.label(),
                    11.0,
                    false,
                    th.muted,
                    HAlign::Left,
                );
                match &editing {
                    Some(e)
                        if e.target
                            == (Target::Meta {
                                col: block.cols.start,
                                field: f,
                            }) =>
                    {
                        self.edit_box(p, r, &e.edit, false);
                    }
                    _ => {
                        p.round(r, 6.0, Some(th.field), Some(th.line));
                        let v = match (single, ws.columns.get(block.cols.start)) {
                            (true, Some(c)) => match f {
                                MetaField::LongName => c.long_name.clone(),
                                MetaField::Units => c.units.clone(),
                                MetaField::Comments => c.comments.clone(),
                            },
                            _ => String::new(),
                        };
                        let col = if single { th.text } else { th.muted };
                        let v = if single {
                            v
                        } else {
                            "one column at a time".into()
                        };
                        let run = p.fit_run(sans(&v, 13.0, false, col), r.width - 18.0);
                        p.runs(r.x + 9.0, r.y + r.height / 2.0, vec![run], HAlign::Left);
                    }
                }
            }
            let line = (single && form.is_none())
                .then(|| self.formula_line(ins, &ws.as_sheet(), block.cols.start))
                .flatten();
            if let Some(bottom) = form {
                y = bottom;
            } else {
                // Formulas: the button opens the form in place of the fields above.
                let mut sv = panel.set_values;
                if process {
                    // Beside it: the curve operations of a Y column.
                    let gap = 6.0;
                    let right = Rect {
                        x: sv.x + sv.width * 0.64 + gap,
                        width: sv.width * 0.36 - gap,
                        ..sv
                    };
                    self.an_button(p, "process", right, "Process...", (false, true));
                    sv.width *= 0.64;
                }
                p.round(sv, 6.0, Some(th.field), Some(th.line));
                p.text(
                    sv.x + sv.width / 2.0,
                    sv.y + sv.height / 2.0,
                    "Set Column Values...",
                    12.0,
                    false,
                    if single { th.text } else { th.muted },
                    HAlign::Center,
                );
                y = line.map_or(panel.bottom, |l| self.draw_formula_line(p, &l));
            }
        } else {
            heading(p, x, &mut y, "Cells", &name);
            // The cursor cell with every digit it holds.
            let c = sel.cursor;
            if c.col < ws.columns.len() {
                let full = if ws.cell_text.is_empty() {
                    "empty".to_string()
                } else {
                    ws.cell_text.clone()
                };
                let label = sheetedit::cell_name(&ws.as_sheet(), c.row, c.col);
                p.text(x, y + 6.0, &label, 12.0, false, th.muted, HAlign::Left);
                let run = p.fit_run(mono(&full, 12.0, th.text), w - 60.0);
                p.runs(x + w, y + 6.0, vec![run], HAlign::Right);
                y += 22.0;
            }
            let n = block.cells();
            p.text(
                x,
                y + 4.0,
                &format!("{} selected", plural(n, "cell", "cells")),
                11.0,
                false,
                th.muted,
                HAlign::Left,
            );
            y += 20.0;
        }
        self.draw_analysis_tabs(p, ins);
        p.hline(x, x + w, y, th.line);
        y += 14.0;
        for line in self.mask_lines(b, s, block.cols.clone(), w) {
            p.text(x, y, &line, 11.0, false, th.masked, HAlign::Left);
            y += 15.0;
        }
        let st = self.selection_stats();
        if st.is_none() {
            p.text(
                x,
                y + 30.0,
                "Computing...",
                12.0,
                false,
                th.muted,
                HAlign::Left,
            );
        }
        let st = st.unwrap_or_default();
        let dates: Vec<Option<bool>> = block
            .cols
            .clone()
            .take(STAT_COLS)
            .filter(|&c| c < ws.columns.len())
            .map(|c| self.is_date_col(b, s, c).then(|| self.any_time(b, s, c)))
            .collect();
        self.draw_stats(p, x, &mut y, w, &st, (&dates, block.width()));
        y += 6.0;
        p.hline(x, x + w, y, th.line);
        y += 16.0;
        let hints: &[&str] = if self.cell_edit.is_some() {
            &[
                "Return applies and moves down, Tab moves right,",
                "Esc cancels.",
            ]
        } else {
            &[
                concat!(
                    "Shift-click or drag selects a range; ",
                    crate::platform::keys!("V"),
                    " pastes."
                ),
                "Right-click a header or a cell for its menu.",
            ]
        };
        for h in hints {
            p.text(x, y, h, 11.0, false, th.muted, HAlign::Left);
            y += 17.0;
        }
    }

    /// The statistics table: one value column per selected column, names over them. `dates`
    /// says per column whether it holds dates (and whether they have a time); `all` is the
    /// number of selected columns.
    fn draw_stats(
        &mut self,
        p: &mut Painter<'_>,
        x: f64,
        y: &mut f64,
        w: f64,
        st: &[(String, Stats)],
        (dates, all): (&[Option<bool>], usize),
    ) {
        let th = p.th;
        p.text(x, *y, "Statistics", 12.0, true, th.muted, HAlign::Left);
        *y += 18.0;
        if st.is_empty() {
            return;
        }
        // The label column is as wide as its longest label, so the columns of numbers get the
        // rest (a fixed 84 pt cut "0.8078..." with room to spare).
        let kw = ["Missing", "Masked", "SE of mean", "Minimum", "Maximum"]
            .iter()
            .map(|k| p.text_width(k, 12.0, false))
            .fold(0.0_f64, f64::max)
            + 8.0;
        let cw = (w - kw) / st.len() as f64;
        if st.len() > 1 || all > 1 {
            for (i, (name, _)) in st.iter().enumerate() {
                let run = p.fit_run(sans(name, 11.0, true, th.muted), cw - 6.0);
                p.runs(x + kw + (i + 1) as f64 * cw, *y, vec![run], HAlign::Right);
            }
            *y += 18.0;
        }
        let any_text = st.iter().any(|(_, s)| s.text > 0);
        type Get = fn(&Stats) -> Option<f64>;
        let rows: Vec<(&str, Get)> = vec![
            ("Mean", |s| s.mean),
            ("SD", |s| s.sd),
            ("SE of mean", |s| s.se),
            ("Minimum", |s| s.min),
            ("Maximum", |s| s.max),
            ("Sum", |s| s.sum),
            ("Median", |s| s.median),
        ];
        let count_row = |p: &mut Painter<'_>, y: &mut f64, k: &str, f: &dyn Fn(&Stats) -> usize| {
            p.text(x, *y, k, 12.0, false, th.muted, HAlign::Left);
            for (i, (_, s)) in st.iter().enumerate() {
                p.runs(
                    x + kw + (i + 1) as f64 * cw,
                    *y,
                    vec![mono(&f(s).to_string(), 12.0, th.text)],
                    HAlign::Right,
                );
            }
            *y += 20.0;
        };
        count_row(p, y, "N", &|s| s.n);
        count_row(p, y, "Missing", &|s| s.missing);
        if st.iter().any(|(_, s)| s.masked > 0) {
            count_row(p, y, "Masked", &|s| s.masked);
        }
        if any_text {
            count_row(p, y, "Text", &|s| s.text);
        }
        for (k, get) in rows {
            p.text(x, *y, k, 12.0, false, th.muted, HAlign::Left);
            for (i, (_, s)) in st.iter().enumerate() {
                let right = x + kw + (i + 1) as f64 * cw;
                let date = dates.get(i).copied().flatten();
                // A date column: the places as dates, the spreads as durations, no sum.
                let value = match date {
                    Some(_) if k == "Sum" => None,
                    _ => get(s),
                };
                match value {
                    Some(v) => {
                        // Fewer significant digits rather than an ellipsis; the tooltip has all.
                        let mut shown = numfmt::value(v);
                        if let Some(time) = date {
                            shown = date_stat_text(k, v, time).unwrap_or(shown);
                        } else {
                            for digits in (3..=9).rev() {
                                if p.width(&mono(&shown, 12.0, th.text)) <= cw - 6.0 {
                                    break;
                                }
                                shown = numfmt::sig(v, digits);
                            }
                        }
                        let run = p.fit_run(mono(&shown, 12.0, th.text), cw - 6.0);
                        let tw = p.width(&run);
                        p.runs(right, *y, vec![run], HAlign::Right);
                        self.stat_hits.push((
                            Rect {
                                x: right - tw - 2.0,
                                y: *y - 9.0,
                                width: tw + 4.0,
                                height: 18.0,
                            },
                            v,
                        ));
                    }
                    None => {
                        p.runs(right, *y, vec![mono("n/a", 12.0, th.muted)], HAlign::Right);
                    }
                }
            }
            *y += 20.0;
        }
        for (_, s) in st {
            if let Some(why) = &s.note {
                for line in crate::paint::wrap_width(why, w, &|t| p.text_width(t, 11.0, false)) {
                    p.text(x, *y, &line, 11.0, false, th.warn, HAlign::Left);
                    *y += 15.0;
                }
            }
        }
        if all > st.len() {
            p.text(
                x,
                *y,
                &format!("and {} more", plural(all - st.len(), "column", "columns")),
                11.0,
                false,
                th.muted,
                HAlign::Left,
            );
            *y += 18.0;
        }
    }

    /// The hovered statistic with every digit it holds.
    pub fn draw_stat_tooltip(&self, p: &mut Painter<'_>) {
        let Hover::Stat(at, v) = self.hover else {
            return;
        };
        let th = p.th;
        let line = table::exact(v);
        let run = mono(&line, 11.0, th.text);
        let w = p.width(&run) + 20.0;
        let hgt = 26.0;
        let x = (at.x + at.width - w).clamp(8.0, (self.size.width - w - 8.0).max(8.0));
        let y = at.y + at.height + 6.0;
        let b = Rect {
            x,
            y,
            width: w,
            height: hgt,
        };
        p.shadow(b);
        p.round(b, 6.0, Some(th.field), Some(th.line));
        p.runs(b.x + 10.0, b.y + hgt / 2.0, vec![run], HAlign::Left);
    }

    /// The open cell field and its note, drawn over grid `g` of `key`.
    pub fn draw_cell_edit(&mut self, p: &mut Painter<'_>, key: GridKey, sheet: usize, g: &Grid) {
        let Some(e) = self.cell_edit.clone() else {
            return;
        };
        if e.book_row != key.book || e.sheet != sheet {
            return;
        }
        let (sx, sy) = self.scroll_of(key);
        let (b, clip) = match e.target {
            Target::Cell(pos) => {
                let c = g.cell_rect(pos.row, pos.col, sx, sy);
                let b = Rect {
                    x: c.x + 2.0,
                    y: c.y - 3.0,
                    width: c.width - 4.0,
                    height: c.height + 6.0,
                };
                (b, inset(g.body, -4.0))
            }
            Target::ColumnName(col) => (crate::colname::field_rect(g, col, sx), g.head),
            Target::Meta { .. } => return,
        };
        let th = p.th;
        p.clip(clip);
        p.shadow(b);
        self.edit_box(p, b, &e.edit, e.refusal.is_some());
        p.unclip();
        if let Some(why) = &e.refusal {
            let nw = (g.body.width - 24.0).clamp(200.0, 340.0);
            let lines = crate::interact::note_lines(why, nw - 18.0);
            let nh = lines.len() as f64 * 15.0 + 12.0;
            let nx =
                b.x.min(g.body.x + g.body.width - nw - 6.0)
                    .max(g.body.x + 6.0);
            let below = b.y + b.height + 6.0;
            let ny = if below + nh > g.body.y + g.body.height {
                b.y - nh - 6.0
            } else {
                below
            };
            let nb = Rect {
                x: nx,
                y: ny,
                width: nw,
                height: nh,
            };
            p.shadow(nb);
            p.round(nb, 6.0, Some(th.field), Some(th.warn));
            for (i, l) in lines.iter().enumerate() {
                p.text(
                    nb.x + 9.0,
                    nb.y + 13.0 + i as f64 * 15.0,
                    l,
                    11.0,
                    false,
                    th.warn,
                    HAlign::Left,
                );
            }
        }
    }
}

/// The part of a sheet a command works on.
pub(crate) struct SheetTarget {
    pub(crate) book_row: usize,
    pub(crate) sheet: usize,
    sel: GridSel,
    pub(crate) block: Block,
    /// Row runs, top first (several only for a row selection made with Cmd-clicks).
    runs: Vec<Range<usize>>,
}

impl SheetTarget {
    fn rows_count(&self) -> usize {
        self.runs.iter().map(Range::len).sum::<usize>().max(1)
    }
}

/// What the inspector shows of a sheet, copied out so drawing can borrow the viewer mutably.
struct SheetInfo {
    name: String,
    rows: usize,
    columns: Vec<exodus_model::Column>,
    /// The cursor cell's text with every digit.
    cell_text: String,
}

impl SheetInfo {
    fn as_sheet(&self) -> Worksheet {
        Worksheet {
            name: self.name.clone(),
            columns: self.columns.clone(),
        }
    }
}

impl Viewer {
    /// The sheet's names and headers without its data (a column of a million rows is not
    /// copied for a frame), and the text of cell `cursor` with every digit.
    fn sheet_info(&self, book_row: usize, sheet: usize, cursor: Pos) -> Option<SheetInfo> {
        let ws = self.worksheet(book_row, sheet)?;
        Some(SheetInfo {
            name: ws.name.clone(),
            rows: sheetedit::rows(ws),
            columns: ws
                .columns
                .iter()
                .map(|c| exodus_model::Column {
                    data: exodus_model::ColumnData::Numeric(Vec::new()),
                    ..c.clone()
                })
                .collect(),
            cell_text: self.edit_text_at(book_row, sheet, cursor.col, cursor.row),
        })
    }
}

/// Whether a column field holds other text than it started with.
fn t_changed(e: &CellEdit) -> bool {
    e.edit.text != e.edit.original
}

/// A statistic of a date column as text: the places (mean, minimum, maximum, median) as dates
/// in the inspector's format, `time` showing `00:00` on whole days; the spreads (SD, SE of
/// mean) as durations.
fn date_stat_text(label: &str, v: f64, time: bool) -> Option<String> {
    if matches!(label, "SD" | "SE of mean") {
        crate::dates::duration(v)
    } else {
        crate::dates::format_with(v, time)
    }
}

/// The mark of a computed cell (a cell formula or link): a small triangle in its top right
/// corner, like a spreadsheet's comment mark, in the muted ink of the theme, light or dark. At
/// the left it sat against the right-aligned numbers of the column before and read as theirs.
pub fn draw_computed_mark(p: &mut Painter<'_>, cell: Rect) {
    use exodus_scene::PathCommand::{Close, LineTo, MoveTo};
    let (x, y, k) = (cell.x + cell.width - 3.0, cell.y + 3.0, 6.0);
    let at = |x: f64, y: f64| Point { x, y };
    let muted = p.th.muted;
    p.path(
        vec![
            MoveTo(at(x, y)),
            LineTo(at(x - k, y)),
            LineTo(at(x, y + k)),
            Close,
        ],
        Some(muted),
        None,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_statistics_read_as_dates_and_durations() {
        let d = 2_460_187.0 + 1.0 / 1440.0;
        assert_eq!(
            date_stat_text("Mean", d, true).as_deref(),
            Some("2023/8/31 00:01")
        );
        assert_eq!(
            date_stat_text("Minimum", 2_460_187.0, true).as_deref(),
            Some("2023/8/31 00:00")
        );
        assert_eq!(
            date_stat_text("Maximum", 2_460_187.0, false).as_deref(),
            Some("2023/8/31")
        );
        assert_eq!(
            date_stat_text("SD", 2.25 / 24.0, true).as_deref(),
            Some("2 h 15 min")
        );
        assert_eq!(
            date_stat_text("SE of mean", 0.5, false).as_deref(),
            Some("12 h")
        );
    }

    #[test]
    fn row_runs_are_found_from_the_last_up() {
        let rows: BTreeSet<usize> = [1, 2, 3, 7, 9, 10].into_iter().collect();
        assert_eq!(runs_desc(&rows), vec![9..11, 7..8, 1..4]);
    }

    #[test]
    fn the_column_panel_finds_designations_and_fields() {
        let ins = Rect {
            x: 1140.0,
            y: 40.0,
            width: 300.0,
            height: 834.0,
        };
        let p = column_panel(ins);
        let d = p.designation;
        let w = d.width / 7.0;
        let at = |k: f64| Point {
            x: d.x + w * (k + 0.5),
            y: d.y + 10.0,
        };
        assert_eq!(p.designation_at(at(0.0)), Some(Designation::X));
        assert_eq!(p.designation_at(at(4.0)), Some(Designation::YError));
        assert_eq!(p.designation_at(at(6.0)), Some(Designation::Disregard));
        let u = p.field(MetaField::Units);
        assert_eq!(
            p.field_at(Point {
                x: u.x + 5.0,
                y: u.y + 5.0
            }),
            Some(MetaField::Units)
        );
        assert!(p.bottom > p.set_values.y + p.set_values.height);
    }
}
