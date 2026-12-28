//! Worksheet column widths.
//!
//! The file keeps a width per column in screen pixels of the machine that saved it, so the same
//! default column is 67 at 100 % display scaling, 101 at 150 % and 134 at 200 %
//! (`docs/format/opju.md`). The grid shows a stored width in proportion and writes a dragged
//! one back in the same unit. A column with none (`0`) has the default width.

use crate::layout::{self, Grid};
use crate::sheetedit;
use crate::view::{Drag, GridKey, Viewer};
use exodus_model::{Folder, Window};
use exodus_scene::{Point, TextMetrics};

/// Points of the grid for one pixel of a machine at 100 % scaling.
const PT_PER_PX: f64 = 1.5;
/// Never narrower: the header's letter and a short number.
pub const MIN_WIDTH: f64 = 48.0;
const MAX_WIDTH: f64 = 1200.0;
/// How near a header's edge the pointer takes hold of it.
const GRAB: f64 = 4.0;
/// Rows a fit to the content measures.
const FIT_ROWS: usize = 5_000;

/// Origin's default width at 100, 125, 150 and 200 %.
const DEFAULTS: [u16; 4] = [67, 84, 101, 134];

/// The display scaling the project's widths were stored at: the commonest default width in it,
/// over the one of 100 %.
pub fn scale(root: &Folder) -> f64 {
    fn count(f: &Folder, n: &mut [usize; 4]) {
        for w in &f.windows {
            if let Window::Workbook(b) = w {
                for c in b.sheets.iter().flat_map(|s| &s.columns) {
                    if let Some(i) = DEFAULTS.iter().position(|&d| d == c.width) {
                        n[i] += 1;
                    }
                }
            }
        }
        for f in &f.folders {
            count(f, n);
        }
    }
    let mut n = [0; 4];
    count(root, &mut n);
    let best = (0..4).max_by_key(|&i| (n[i], 3 - i)).unwrap_or(0);
    match n[best] {
        0 => 1.0,
        _ => f64::from(DEFAULTS[best]) / f64::from(DEFAULTS[0]),
    }
}

fn shown(stored: u16, scale: f64) -> f64 {
    (f64::from(stored) / scale * PT_PER_PX)
        .round()
        .clamp(MIN_WIDTH, MAX_WIDTH)
}

fn stored(points: f64, scale: f64) -> u16 {
    (points.clamp(MIN_WIDTH, MAX_WIDTH) / PT_PER_PX * scale)
        .round()
        .clamp(1.0, f64::from(u16::MAX)) as u16
}

/// A header's edge being dragged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub key: GridKey,
    pub sheet: usize,
    pub col: usize,
    pub from_x: f64,
    pub from_width: f64,
    pub width: f64,
}

impl Viewer {
    fn width_scale(&self) -> f64 {
        *self.width_scale.get_or_init(|| scale(&self.project.root))
    }

    /// `grid` with the widths the sheet's columns have of their own; `floor` is the width a
    /// column is never narrower than (dates shown whole).
    pub(crate) fn with_widths(
        &self,
        book: usize,
        sheet: usize,
        grid: Grid,
        floor: impl Fn(usize) -> f64,
    ) -> Grid {
        let Some(ws) = self.worksheet(book, sheet) else {
            return grid;
        };
        let held = match &self.drag {
            Drag::ColumnEdge(e) if e.key.book == book && e.sheet == sheet => Some(*e),
            _ => None,
        };
        let shown_too = self.shows_hidden(book, sheet);
        if held.is_none()
            && ws
                .columns
                .iter()
                .all(|c| c.width == 0 && (!c.hidden || shown_too))
        {
            return grid;
        }
        let k = self.width_scale();
        let default = grid.col_w;
        let widths = (0..grid.cols).map(|i| match held {
            Some(e) if e.col == i => e.width,
            _ => match ws.columns.get(i).map(|c| (c.width, c.hidden)) {
                Some((_, true)) if !shown_too => 0.0,
                Some((w, _)) if w > 0 => shown(w, k).max(floor(i)),
                _ => default,
            },
        });
        grid.with_columns(widths)
    }

    /// The column whose header's right edge is under `p`.
    pub(crate) fn column_edge_at(
        &self,
        key: GridKey,
        sheet: usize,
        g: &Grid,
        p: Point,
    ) -> Option<usize> {
        let ws = self.worksheet(key.book, sheet)?;
        if !layout::contains(g.head, p) || p.x < g.body.x + g.num_w + 1.0 {
            return None;
        }
        let sx = self.scroll_of(key).0;
        let x = p.x - g.body.x - g.num_w + sx;
        (0..ws.columns.len().min(g.cols))
            .find(|&c| g.width(c) > 0.0 && (g.left(c) + g.width(c) - x).abs() <= GRAB)
    }

    /// A press on the edge of column `col`: a drag follows, or a double click fits the content.
    pub(crate) fn press_column_edge(
        &mut self,
        key: GridKey,
        sheet: usize,
        g: &Grid,
        col: usize,
        pos: Point,
        clicks: u32,
    ) {
        self.ws.focus = self.pane_at(pos).map_or(self.ws.focus, |v| v.id);
        if clicks >= 2 {
            self.fit_column(key.book, sheet, col);
            return;
        }
        self.drag = Drag::ColumnEdge(Edge {
            key,
            sheet,
            col,
            from_x: pos.x,
            from_width: g.width(col),
            width: g.width(col),
        });
    }

    pub(crate) fn drag_column_edge(&mut self, pos: Point) {
        if let Drag::ColumnEdge(e) = &mut self.drag {
            e.width = (e.from_width + pos.x - e.from_x).clamp(MIN_WIDTH, MAX_WIDTH);
        }
    }

    pub(crate) fn finish_column_edge(&mut self, e: Edge) {
        if (e.width - e.from_width).abs() >= 1.0 {
            self.set_column_width(e.key.book, e.sheet, e.col, e.width, "Resize column");
        }
    }

    /// The column as wide as its header and its widest cell.
    pub(crate) fn fit_column(&mut self, book: usize, sheet: usize, col: usize) {
        let Some(ws) = self.worksheet(book, sheet) else {
            return;
        };
        let Some(c) = ws.columns.get(col) else {
            return;
        };
        let ink = self.theme().text;
        let mut wide = [&c.name, &c.long_name, &c.units]
            .iter()
            .map(|s| s.as_str())
            .fold(0.0_f64, |w, s| {
                w.max(self.ui.width(&crate::paint::sans(s, 12.0, true, ink)))
            });
        let Some(window) = self.window(book) else {
            return;
        };
        if let Some(t) = crate::table::of_window(window, sheet)
            && let Some(h) = t.heads.get(col)
        {
            let head = crate::table::head_label(h);
            wide = wide.max(self.ui.width(&crate::paint::sans(&head, 12.0, true, ink)));
        }
        for row in 0..sheetedit::rows(ws).min(FIT_ROWS) {
            let text = crate::table::cell(window, sheet, col, row);
            wide = wide.max(self.ui.width(&crate::paint::mono(&text, 12.0, ink)));
        }
        self.set_column_width(book, sheet, col, (wide + 28.0).ceil(), "Fit column");
    }

    fn set_column_width(&mut self, book: usize, sheet: usize, col: usize, points: f64, what: &str) {
        let k = self.width_scale();
        let Some(ws) = self.worksheet(book, sheet) else {
            return;
        };
        let Some(c) = ws.columns.get(col) else {
            return;
        };
        let mut m = sheetedit::meta(c);
        m.width = stored(points, k);
        let label = format!("{what} {}", c.name);
        let ops = sheetedit::set_meta(ws, col, m);
        self.run_sheet(book, sheet, ops, &label);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_width_comes_back_from_the_width_shown() {
        for k in [1.0, 1.25, 101.0 / 67.0, 2.0] {
            for w in [67_u16, 101, 134, 300] {
                let back = stored(shown(w, k), k);
                assert!(back.abs_diff(w) <= 1, "{w} at {k}: {back}");
            }
        }
    }
}
