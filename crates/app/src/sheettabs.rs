//! The sheet tabs of a book of several sheets, along the bottom of its grid and drawn like the
//! pane tabs (`docs/worksheet.md`, "Sheets"). A click on a tab, on a sheet row of the book's
//! inspector, or Ctrl-Page Up and Ctrl-Page Down switch the sheet the book shows. A book opens
//! on its first sheet: the reader does not know which one the file had active.

use crate::gridsel::GridSel;
use crate::layout::{self, Grid};
use crate::paint::{Painter, sans};
use crate::platform::Modifiers;
use crate::selection::Selection;
use crate::view::Viewer;
use exodus_model::Window;
use exodus_scene::{HAlign, Point, Rect, TextMetrics};

const KEY_PAGE_UP: u16 = 116;
const KEY_PAGE_DOWN: u16 = 121;
/// Room left and right of a tab's name, and the narrowest tab.
const TAB_PAD: f64 = 14.0;
const TAB_MIN: f64 = 76.0;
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

/// Leave room for complete names. On wide books the current tab stays
/// fully visible next to a pager and a menu of all the sheets.
pub struct SheetBar {
    pub tabs: Vec<(usize, Rect)>,
    pub clip: Rect,
    pub pager: Option<[Rect; 3]>,
}

impl SheetBar {
    pub fn hit(&self, pos: Point) -> Option<usize> {
        if !layout::contains(self.clip, pos) {
            return None;
        }
        self.tabs
            .iter()
            .find(|(_, b)| layout::contains(*b, pos))
            .map(|(i, _)| *i)
    }
}

impl Viewer {
    pub fn sheet_tabs(&self, book: usize, shown: usize, bar: Rect) -> SheetBar {
        let th = self.theme();
        let names = sheet_names(self.window(book));
        let widths: Vec<f64> = names
            .iter()
            .enumerate()
            .map(|(i, n)| {
                (self.ui.width(&sans(n, 12., i == shown, th.text)) + 2. * TAB_PAD)
                    .clamp(TAB_MIN, TAB_MAX)
                    .ceil()
            })
            .collect();
        let mut clip = bar;
        let pager = if widths.iter().sum::<f64>() + 2. * BAR_INSET > bar.width && bar.width >= 145.
        {
            let w = if bar.width < 260. { 96. } else { 142. };
            let btn = if w < 100. { 25. } else { 36. };
            let l = bar.x + bar.width - w;
            clip.width -= w;
            Some([
                Rect {
                    x: l,
                    width: btn,
                    ..bar
                },
                Rect {
                    x: l + btn,
                    width: w - 2. * btn,
                    ..bar
                },
                Rect {
                    x: l + w - btn,
                    width: btn,
                    ..bar
                },
            ])
        } else {
            None
        };
        let room = (clip.width - 2. * BAR_INSET).max(0.);
        let mut x = clip.x + BAR_INSET;
        let mut tabs: Vec<_> = widths
            .iter()
            .enumerate()
            .map(|(i, &w)| {
                let b = Rect {
                    x,
                    width: w.min(room),
                    ..bar
                };
                x += b.width;
                (i, b)
            })
            .collect();
        // Keep a following tab in view for stepping through a long book.
        let shift = tabs.get(shown).map_or(0., |(_, b)| {
            let peek = tabs
                .get(shown + 1)
                .map_or(0., |(_, c)| c.width.min(room - b.width));
            (b.x + b.width + peek - (clip.x + clip.width - BAR_INSET)).max(0.)
        });
        for (_, b) in &mut tabs {
            b.x -= shift;
        }
        SheetBar { tabs, clip, pager }
    }

    pub(crate) fn draw_sheet_bar(&self, p: &mut Painter<'_>, book: usize, shown: usize, g: &Grid) {
        use crate::{
            inspector::{segment, short},
            paint::inset,
            studio::mid,
            symbols::Symbol,
        };
        let Some(bar) = g.sheet_bar else { return };
        let th = p.th;
        let gap = bar.y - (g.body.y + g.body.height);
        if gap > 0. {
            p.fill(
                Rect {
                    y: g.body.y + g.body.height,
                    height: gap,
                    ..bar
                },
                th.panel,
            );
        }
        let strip = self.sheet_tabs(book, shown, bar);
        let names = sheet_names(self.window(book));
        p.fill(bar, th.win);
        p.hline(bar.x, bar.x + bar.width, bar.y, th.line);
        p.clip(strip.clip);
        for (i, b) in strip.tabs {
            if b.x + b.width <= strip.clip.x || b.x >= strip.clip.x + strip.clip.width {
                continue;
            }
            let on = i == shown;
            if on {
                segment(p, inset(b, 4.), true, false)
            } else if i > 0 && i != shown + 1 {
                p.vline(b.x, b.y + 11., b.y + b.height - 11., th.line);
            }
            short(
                p,
                inset(b, 9.),
                names[i],
                12.,
                on,
                if on { th.link } else { th.muted },
                HAlign::Center,
            );
        }
        p.unclip();
        if let Some([prev, list, next]) = strip.pager {
            p.vline(prev.x, bar.y + 6., bar.y + bar.height - 6., th.line);
            let name = format!("{} / {}", shown + 1, names.len());
            short(p, list, &name, 12., true, th.text, HAlign::Center);
            for (b, symbol) in [(prev, Symbol::Back), (next, Symbol::Forward)] {
                p.symbol(symbol, mid(b).x, mid(b).y, 15., th.link);
            }
        }
    }

    pub fn sheet_tab_tip(
        &self,
        book: usize,
        shown: usize,
        bar: Rect,
        pos: Point,
    ) -> Option<String> {
        let strip = self.sheet_tabs(book, shown, bar);
        if let Some([prev, list, next]) = strip.pager {
            for (b, title) in [
                (prev, "Previous sheet"),
                (list, "All sheets"),
                (next, "Next sheet"),
            ] {
                if layout::contains(b, pos) {
                    return Some(title.into());
                }
            }
        }
        let k = strip.hit(pos)?;
        sheet_names(self.window(book))
            .get(k)
            .map(|name| name.to_string())
    }

    pub(crate) fn press_sheet_bar(&mut self, book: usize, shown: usize, g: &Grid, pos: Point) {
        let Some(bar) = g.sheet_bar else { return };
        let strip = self.sheet_tabs(book, shown, bar);
        if let Some([prev, list, next]) = strip.pager {
            let n = strip.tabs.len();
            if layout::contains(prev, pos) {
                self.show_sheet(book, (shown + n - 1) % n);
                return;
            }
            if layout::contains(next, pos) {
                self.show_sheet(book, (shown + 1) % n);
                return;
            }
            if layout::contains(list, pos) {
                self.sheet_list(
                    book,
                    shown,
                    Point {
                        x: list.x,
                        y: list.y,
                    },
                );
                return;
            }
        }
        if let Some(i) = strip.hit(pos) {
            self.show_sheet(book, i);
        }
    }

    pub fn sheet_list(&mut self, book: usize, start: usize, at: Point) {
        use crate::ctxmenu::{ContextMenu, MenuCmd, MenuItem, menu_row};
        let names = sheet_names(self.window(book));
        let shown = self.sheet_for(book);
        // Page even on a short display. Checked entries retain the workbook
        // and sheet index, so duplicate names do not change the target.
        let page = ((self.size.height - 26.) / menu_row(self.size.width))
            .floor()
            .max(3.) as usize
            - 2;
        let first = (start / page) * page;
        let mut items = Vec::new();
        if first > 0 {
            items.push(Some(MenuItem::new(
                "Previous sheets…",
                MenuCmd::SheetList(book, first - page, at),
            )));
        }
        for (i, name) in names.iter().enumerate().skip(first).take(page) {
            items.push(Some(
                MenuItem::new(format!("{}   {name}", i + 1), MenuCmd::ShowSheet(book, i))
                    .checked(i == shown),
            ));
        }
        if first + page < names.len() {
            items.push(Some(MenuItem::new(
                "More sheets…",
                MenuCmd::SheetList(book, first + page, at),
            )));
        }
        self.context_menu = Some(ContextMenu::new(at, items));
    }

    /// Shows sheet `k` of `book` wherever the book is shown: a workbook selects its first cell
    /// there, so the inspector, the keys and Copy and Paste follow.
    pub fn show_sheet(&mut self, book: usize, k: usize) {
        if k >= sheet_names(self.window(book)).len() {
            return;
        }
        let id = self.window_id(book);
        self.shown_sheets.insert(id, k);
        // Sheet changes select A1. Clear the previous sheet's viewport,
        // including a position brought here by Show Source.
        self.scroll.retain(|key, _| key.book != book);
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
                        exodus_model::ColumnData::Numeric(v) => v.len(),
                        exodus_model::ColumnData::Text(v) => v.len(),
                        exodus_model::ColumnData::Mixed(v) => v.len(),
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
