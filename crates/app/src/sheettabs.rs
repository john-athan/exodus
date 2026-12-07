//! The sheet tabs of a book of several sheets, along the bottom of its grid and drawn like the
//! pane tabs (`docs/worksheet.md`, "Sheets"). A click on a tab, on a sheet row of the book's
//! inspector, or Ctrl-Page Up and Ctrl-Page Down switch the sheet the book shows. A book opens
//! on its first sheet: the reader does not know which one the file had active.

use crate::gridsel::GridSel;
use crate::layout::{self, Grid};
use crate::paint::{Painter, sans};
use crate::selection::Selection;
use crate::view::Viewer;
use ordinate_model::Window;
use ordinate_platform_mac::Modifiers;
use ordinate_scene::{HAlign, Point, Rect, TextMetrics};

const KEY_PAGE_UP: u16 = 116;
const KEY_PAGE_DOWN: u16 = 121;
/// Room left and right of a tab's name, and the narrowest tab.
const TAB_PAD: f64 = 14.0;
const TAB_MIN: f64 = 56.0;
const TAB_MAX: f64 = 240.0;
/// The key column of the book inspector's sheet rows.
pub(crate) const SHEET_KEY_W: f64 = 138.0;
/// Room before the first tab and after the last.
const BAR_INSET: f64 = 8.0;

/// The sheet names of a workbook or matrix, in file order.
pub fn sheet_names(w: Option<&Window>) -> Vec<&str> {
    match w {
        Some(Window::Workbook(b)) => b.sheets.iter().map(|s| s.name.as_str()).collect(),
        Some(Window::Matrix(m)) => m.sheets.iter().map(|s| s.name.as_str()).collect(),
        _ => Vec::new(),
    }
}

impl Viewer {
    /// The tabs in `bar` of `book`'s grid, by sheet index, laid out left to right from the
    /// first; when they do not all fit, moved left so the shown sheet's tab is whole.
    pub fn sheet_tabs(&self, book: usize, shown: usize, bar: Rect) -> Vec<(usize, Rect)> {
        let th = self.theme();
        let names = sheet_names(self.window(book));
        // A name's own width, at most TAB_MAX (longer ends in an ellipsis).
        let natural: Vec<f64> = names
            .iter()
            .enumerate()
            .map(|(i, n)| {
                (self.ui.width(&sans(n, 12.0, i == shown, th.text)) + 2.0 * TAB_PAD)
                    .clamp(TAB_MIN, TAB_MAX)
                    .ceil()
            })
            .collect();
        // When the tabs do not all fit, the shown one keeps its width and the others share
        // what is left (down to TAB_MIN), so every sheet stays in reach.
        let room_all = bar.width - 2.0 * BAR_INSET;
        let mut widths = natural.clone();
        if natural.iter().sum::<f64>() > room_all && names.len() > 1 {
            let kept = natural.get(shown).copied().unwrap_or(0.0);
            let share = ((room_all - kept) / (names.len() - 1) as f64)
                .floor()
                .max(TAB_MIN);
            for (i, w) in widths.iter_mut().enumerate() {
                if i != shown {
                    *w = w.min(share);
                }
            }
        }
        let mut x = bar.x + BAR_INSET;
        let mut out: Vec<(usize, Rect)> = widths
            .iter()
            .enumerate()
            .map(|(i, &w)| {
                let r = Rect {
                    x,
                    y: bar.y,
                    width: w,
                    height: bar.height,
                };
                x += w;
                (i, r)
            })
            .collect();
        let room = bar.x + bar.width - BAR_INSET;
        let shift = out
            .get(shown)
            .map_or(0.0, |(_, r)| (r.x + r.width - room).max(0.0));
        for (_, r) in &mut out {
            r.x -= shift;
        }
        out
    }

    /// The row of sheet tabs of `book`'s grid `g`, showing sheet `shown`.
    pub(crate) fn draw_sheet_bar(&self, p: &mut Painter<'_>, book: usize, shown: usize, g: &Grid) {
        let Some(bar) = g.sheet_bar else { return };
        let th = p.th;
        // The blank strip the whole-row body leaves above the bar.
        let gap = bar.y - (g.body.y + g.body.height);
        if gap > 0.0 {
            p.fill(
                Rect {
                    y: g.body.y + g.body.height,
                    height: gap,
                    ..bar
                },
                th.panel,
            );
        }
        p.fill(bar, th.side);
        p.clip(bar);
        let names = sheet_names(self.window(book));
        let cy = bar.y + bar.height / 2.0;
        for (i, r) in self.sheet_tabs(book, shown, bar) {
            let Some(name) = names.get(i) else { continue };
            let on = i == shown;
            if on {
                // The shown sheet's tab is of a piece with the grid above it.
                p.fill(
                    Rect {
                        height: r.height - 3.0,
                        ..r
                    },
                    th.panel,
                );
                p.vline(r.x, r.y, r.y + r.height - 3.0, th.line);
                p.hline(r.x, r.x + r.width, r.y + r.height - 3.0, th.line);
            }
            p.vline(r.x + r.width, r.y + 5.0, r.y + r.height - 5.0, th.line);
            let col = if on { th.text } else { th.muted };
            let run = p.fit_run(sans(name, 12.0, on, col), r.width - 2.0 * TAB_PAD + 8.0);
            p.runs(r.x + r.width / 2.0, cy - 1.0, vec![run], HAlign::Center);
        }
        p.unclip();
        // The line between the grid and its tabs, open over the shown one.
        let open = self
            .sheet_tabs(book, shown, bar)
            .into_iter()
            .find(|(i, _)| *i == shown)
            .map(|(_, r)| r);
        match open {
            Some(r) => {
                p.hline(bar.x, r.x.max(bar.x), bar.y, th.line);
                p.hline(
                    (r.x + r.width).min(bar.x + bar.width),
                    bar.x + bar.width,
                    bar.y,
                    th.line,
                );
            }
            None => p.hline(bar.x, bar.x + bar.width, bar.y, th.line),
        }
    }

    /// A press in the sheet tabs of `book`'s grid `g`: the sheet under it is shown.
    pub(crate) fn press_sheet_bar(&mut self, book: usize, shown: usize, g: &Grid, pos: Point) {
        let Some(bar) = g.sheet_bar else { return };
        if let Some((i, _)) = self
            .sheet_tabs(book, shown, bar)
            .into_iter()
            .find(|(_, r)| layout::contains(*r, pos) && r.x >= bar.x)
        {
            self.show_sheet(book, i);
        }
    }

    /// Shows sheet `k` of `book` wherever the book is shown: a workbook selects its first cell
    /// there, so the inspector, the keys and Copy and Paste follow.
    pub fn show_sheet(&mut self, book: usize, k: usize) {
        if k >= sheet_names(self.window(book)).len() {
            return;
        }
        let id = self.window_id(book);
        self.shown_sheets.insert(id, k);
        match self.window(book) {
            Some(Window::Workbook(_)) => self.select_cells(book, k, GridSel::cell(0, 0)),
            _ => {
                if matches!(&self.sel, Selection::Rows { book: b, .. } if *b == id) {
                    self.sel = Selection::None;
                }
            }
        }
        self.sync_set_values();
    }

    /// The sheet rows of the book inspector (nothing selected, a book of several sheets in
    /// the focused pane), by sheet index, where `inspect_window` draws them.
    pub fn inspector_sheet_rows(&self, ins: Rect) -> Vec<(usize, Rect)> {
        if self.sel != Selection::None || self.fit_card_top(ins).is_some() {
            return Vec::new();
        }
        let Some(book) = self.ws.focused().current() else {
            return Vec::new();
        };
        let n = sheet_names(self.window(book)).len();
        if n < 2 {
            return Vec::new();
        }
        let pad = layout::INSPECTOR_PAD;
        let geo = self.sheet_row_geometry(book, ins.width - 2.0 * pad);
        geo.into_iter()
            .enumerate()
            .map(|(k, (off, h))| {
                (
                    k,
                    Rect {
                        x: ins.x + pad - 6.0,
                        y: ins.y + pad + off - 2.0,
                        width: ins.width - 2.0 * pad + 12.0,
                        height: h,
                    },
                )
            })
            .collect()
    }

    /// Where the sheet rows of `book`'s inspector are for a content width `w`: each one's top
    /// below the panel's padding and its height. Names and counts wrap, so rows differ in
    /// height; `inspect_window` draws them with the same sums (`draw::kv_wrap`).
    pub(crate) fn sheet_row_geometry(&self, book: usize, w: f64) -> Vec<(f64, f64)> {
        let th = self.theme();
        let measure = |t: &str, size: f64, bold: bool| self.ui.width(&sans(t, size, bold, th.text));
        let Some(Window::Workbook(b)) = self.window(book) else {
            // A matrix: one-line rows below a one-line heading.
            let n = sheet_names(self.window(book)).len();
            return (0..n).map(|k| (48.0 + 21.0 * k as f64, 21.0)).collect();
        };
        let title = crate::rows::display_name(&b.name, &b.label);
        let lines = crate::paint::wrap_width(&title, w, &|t| measure(t, 15.0, true)).len();
        let mut y = 48.0 + 19.0 * lines.saturating_sub(1) as f64;
        b.sheets
            .iter()
            .map(|s| {
                let rows_n = s
                    .columns
                    .iter()
                    .map(|c| match &c.data {
                        ordinate_model::ColumnData::Numeric(v) => v.len(),
                        ordinate_model::ColumnData::Text(v) => v.len(),
                        ordinate_model::ColumnData::Mixed(v) => v.len(),
                    })
                    .max()
                    .unwrap_or(0);
                let value = format!(
                    "{} x {}",
                    crate::draw::plural(rows_n, "row", "rows"),
                    crate::draw::plural(s.columns.len(), "column", "columns")
                );
                let kl = crate::paint::wrap_width(&s.name, SHEET_KEY_W - 6.0, &|t| {
                    measure(t, 12.0, false)
                });
                let vl =
                    crate::paint::wrap_width(&value, w - SHEET_KEY_W, &|t| measure(t, 12.0, false));
                let h = crate::draw::wrap_rows_height(kl.len().max(vl.len()));
                let row = (y, h);
                y += h;
                row
            })
            .collect()
    }

    /// A press on a sheet row of the book inspector shows that sheet.
    pub fn press_inspector_sheet(&mut self, ins: Rect, pos: Point) -> bool {
        let Some((k, _)) = self
            .inspector_sheet_rows(ins)
            .into_iter()
            .find(|(_, r)| layout::contains(*r, pos))
        else {
            return false;
        };
        if let Some(book) = self.ws.focused().current() {
            self.show_sheet(book, k);
        }
        true
    }

    /// Turns `book` to sheet `k` after an undo or redo there: a selection in the book follows
    /// (its first cell), one elsewhere stays.
    pub fn reveal_sheet(&mut self, book: usize, k: usize) {
        if self.sheet_for(book) == k {
            return;
        }
        let id = self.window_id(book);
        let in_book = match &self.sel {
            Selection::Cells { book_row, .. } => *book_row == book,
            Selection::Rows { book: b, .. } => *b == id,
            _ => false,
        };
        if in_book {
            self.show_sheet(book, k);
        } else {
            self.shown_sheets.insert(id, k);
        }
    }

    /// Ctrl-Page Up and Ctrl-Page Down: the sheet before or after the one the focused book
    /// shows. A cell field open in that book is stored, or dropped and said, first.
    pub fn sheet_switch_key(&mut self, key: u16, mods: Modifiers) -> bool {
        if !mods.ctrl || mods.cmd || (key != KEY_PAGE_UP && key != KEY_PAGE_DOWN) {
            return false;
        }
        let Some(book) = self.ws.focused().current() else {
            return false;
        };
        let n = sheet_names(self.window(book)).len();
        if n < 2 {
            return false;
        }
        if self.cell_edit.as_ref().is_some_and(|e| e.book_row == book) {
            self.commit_or_drop();
        }
        let cur = self.sheet_for(book);
        let next = if key == KEY_PAGE_UP {
            (cur + n - 1) % n
        } else {
            (cur + 1) % n
        };
        self.show_sheet(book, next);
        true
    }
}
