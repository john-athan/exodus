//! Layout pages in the app (`docs/format/layout.md`): what the inspector says about one, going
//! to a graph placed on it, and what such a page refuses.

use exodus_model::{Graph, Window};
use exodus_scene::{HAlign, Point, Rect};

use crate::draw::{kv, kv_wrap};
use crate::paint::Painter;
use crate::split::PaneId;
use crate::view::Viewer;

/// Why a layout page takes no plots.
pub const NO_PLOTS: &str = "A layout page holds graphs and takes no plots of its own.";
/// Why the size of a layout page stays.
pub const FIXED_PAGE: &str = "The size of a layout page is not changed: its graphs would not move.";

impl Viewer {
    pub fn is_layout(&self, row: usize) -> bool {
        matches!(self.window(row), Some(Window::Graph(g)) if g.layout.is_some())
    }

    /// The tree rows of the layout pages: they are drawn from other windows.
    pub(crate) fn layout_rows(&self) -> Vec<usize> {
        (0..self.rows.len())
            .filter(|&r| self.is_layout(r))
            .collect()
    }

    /// A double click at `pos` on layout page `row`: the topmost graph placed there opens.
    pub(crate) fn open_placed(&mut self, pane: PaneId, row: usize, body: Rect, pos: Point) -> bool {
        let Some(pl) = self.placement(pane, row, body) else {
            return false;
        };
        let q = pl.to_page(pos);
        let Some(Window::Graph(g)) = self.window(row) else {
            return false;
        };
        let Some(placed) = g.layout.iter().flatten().rev().find(|p| {
            let f = p.frame;
            q.x >= f.x && q.x <= f.x + f.width && q.y >= f.y && q.y <= f.y + f.height
        }) else {
            return false;
        };
        let name = placed.name.clone();
        match placed.window.and_then(|id| self.row_of(id)) {
            Some(target) => self.open_row(target, false),
            None => self.flash = Some(format!("{name} is not a window of this project")),
        }
        true
    }

    pub(crate) fn inspect_layout(
        &self,
        p: &mut Painter<'_>,
        x: f64,
        y: &mut f64,
        w: f64,
        g: &Graph,
    ) {
        let th = p.th;
        *y += 8.0;
        p.hline(x, x + w, *y, th.line);
        *y += 14.0;
        p.text(x, *y, "On this page", 11.0, true, th.muted, HAlign::Left);
        *y += 18.0;
        let placed = g.layout.as_deref().unwrap_or_default();
        for (i, item) in placed.iter().enumerate().take(24) {
            let target = item.window.and_then(|id| self.row_of(id));
            let what = match target.and_then(|r| self.window(r)) {
                Some(Window::Graph(_)) => "Graph",
                Some(Window::Workbook(_)) => "Table",
                Some(_) => "Window",
                None => "Missing",
            };
            kv_wrap(p, x, y, w, 92.0, what, &item.name);
            if i == 23 && placed.len() > 24 {
                kv(p, x, y, w, "", &format!("and {} more", placed.len() - 24));
            }
        }
        if placed.is_empty() {
            kv(p, x, y, w, "", "No windows are placed");
        }
        *y += 10.0;
        for line in ["Double click a graph on the page", "to open it."] {
            p.text(x, *y, line, 11.0, false, th.muted, HAlign::Left);
            *y += 15.0;
        }
    }
}
