//! What is selected, and how a selection maps between graphs and worksheets.
//!
//! Points are selected as rows of a worksheet, not as marks of one graph: a point is row `i`
//! of its plot's columns, so every view of the same sheet (graphs plotting it, its grid)
//! shows the same selection without copying it around.

use crate::figure::{AxisKind, FigureGeom};
use crate::gridsel::GridSel;
use ordinate_model::{Graph, WindowId};
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Selection {
    #[default]
    None,
    /// An axis of the graph shown by the tree row `graph`.
    Axis {
        graph: usize,
        layer: usize,
        kind: AxisKind,
    },
    /// A whole plot of the graph shown by tree row `graph` (clicked on its curve or its
    /// legend entry): what a fit takes.
    Plot {
        graph: usize,
        layer: usize,
        plot: usize,
    },
    /// A text or the legend of a layer of the graph at tree row `graph` (`objects.rs`).
    Object {
        graph: usize,
        layer: usize,
        which: crate::objects::Which,
    },
    /// Rows of one worksheet, and so the points plotted from them. The book by its window id:
    /// two books of one name are two books.
    Rows {
        book: WindowId,
        sheet: String,
        rows: BTreeSet<usize>,
    },
    /// Cells, whole columns or whole rows of the worksheet `sheet` of the workbook at tree row
    /// `book_row` (`gridsel.rs`). The rows of cells and of whole rows mark their points too.
    Cells {
        book_row: usize,
        book: WindowId,
        sheet: String,
        grid: GridSel,
    },
}

/// How a click changes a row set: replace it, add or remove one (Cmd), or extend a range
/// from the last clicked row (Shift).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Replace,
    Toggle,
    Extend,
}

impl Selection {
    /// Rows selected in `book`/`sheet`, if the selection is about that sheet.
    pub fn rows_of(&self, book: WindowId, sheet: &str) -> Option<&BTreeSet<usize>> {
        match self {
            Selection::Rows {
                book: b,
                sheet: s,
                rows,
            } if *b == book && s == sheet => Some(rows),
            _ => None,
        }
    }

    /// Whether row `row` of `book`/`sheet` is marked: a selected row, or a row of selected
    /// cells (not of whole columns).
    pub fn has_row(&self, book: WindowId, sheet: &str, row: usize) -> bool {
        match self {
            Selection::Rows {
                book: b,
                sheet: s,
                rows,
            } => *b == book && s == sheet && rows.contains(&row),
            Selection::Cells {
                book: b,
                sheet: s,
                grid,
                ..
            } => *b == book && s == sheet && grid.marked_rows().is_some_and(|r| r.contains(&row)),
            _ => false,
        }
    }

    /// Whether point `row` of plot `plot` in layer `layer` of `graph` is selected.
    pub fn has_point(&self, graph: &Graph, layer: usize, plot: usize, row: usize) -> bool {
        let Some(p) = graph.layers.get(layer).and_then(|l| l.plots.get(plot)) else {
            return false;
        };
        self.has_row(p.y.book_id, &p.y.sheet, row)
    }

    /// Applies a click on `row` of `book`/`sheet`. `anchor` is the row clicked before, for
    /// Shift.
    pub fn click_row(
        &mut self,
        book: WindowId,
        sheet: &str,
        row: usize,
        how: Click,
        anchor: Option<usize>,
    ) {
        let mut rows = match (how, self.rows_of(book, sheet)) {
            (Click::Replace, _) | (_, None) => BTreeSet::new(),
            (_, Some(r)) => r.clone(),
        };
        match how {
            Click::Replace => {
                rows.insert(row);
            }
            Click::Toggle => {
                if !rows.remove(&row) {
                    rows.insert(row);
                }
            }
            Click::Extend => {
                let a = anchor.unwrap_or(row);
                rows.extend(a.min(row)..=a.max(row));
            }
        }
        *self = if rows.is_empty() {
            Selection::None
        } else {
            Selection::Rows {
                book,
                sheet: sheet.to_string(),
                rows,
            }
        };
    }

    /// Selects the points `hits` (indices into `geom.points`) of `graph`. A selection holds
    /// one sheet: points plotted from another sheet than the first hit's are left out. With
    /// `add` the rows join what that sheet already has.
    pub fn select_points(&mut self, graph: &Graph, geom: &FigureGeom, hits: &[usize], add: bool) {
        let mut sheet: Option<(WindowId, String)> = None;
        let mut rows = BTreeSet::new();
        for &i in hits {
            let Some(p) = geom.points.get(i) else {
                continue;
            };
            let Some(plot) = graph.layers.get(p.layer).and_then(|l| l.plots.get(p.plot)) else {
                continue;
            };
            let key = (plot.y.book_id, plot.y.sheet.clone());
            match &sheet {
                None => sheet = Some(key),
                Some(k) if *k != key => continue,
                Some(_) => {}
            }
            rows.insert(p.row);
        }
        let Some((book, sheet)) = sheet else {
            if !add {
                *self = Selection::None;
            }
            return;
        };
        if add && let Some(old) = self.rows_of(book, &sheet) {
            rows.extend(old.iter().copied());
        }
        *self = Selection::Rows { book, sheet, rows };
    }

    /// How many points of `graph` the selection marks.
    pub fn count_points(&self, graph: &Graph, geom: &FigureGeom) -> usize {
        geom.points
            .iter()
            .filter(|p| self.has_point(graph, p.layer, p.plot, p.row))
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::figure::{geometry, tests::sample};
    use ordinate_plot::ProjectData;

    #[test]
    fn points_select_rows_and_rows_select_points() {
        let (project, graph) = sample();
        let geom = geometry(&graph, &ProjectData::from_project(&project));
        let mut sel = Selection::None;
        sel.select_points(&graph, &geom, &[4, 5, 6], false);
        let b1 = graph.layers[0].plots[0].y.book_id;
        let rows: Vec<usize> = sel.rows_of(b1, "Sheet1").unwrap().iter().copied().collect();
        assert_eq!(rows, vec![4, 5, 6]);
        assert!(sel.has_point(&graph, 0, 0, 5));
        assert!(!sel.has_point(&graph, 0, 0, 7));
        assert!(sel.rows_of(b1, "Sheet2").is_none());
        assert!(sel.rows_of(WindowId(99), "Sheet1").is_none());
        // The other way: a row clicked in the grid marks its point.
        sel.click_row(b1, "Sheet1", 9, Click::Replace, None);
        assert!(sel.has_point(&graph, 0, 0, 9));
        assert_eq!(sel.count_points(&graph, &geom), 1);
    }

    #[test]
    fn row_clicks_replace_toggle_and_extend() {
        let mut sel = Selection::None;
        let b = WindowId(1);
        sel.click_row(b, "S", 3, Click::Replace, None);
        sel.click_row(b, "S", 6, Click::Extend, Some(3));
        // A book of the same name is another book.
        assert!(!sel.has_row(WindowId(2), "S", 3));
        let rows = |s: &Selection| -> Vec<usize> {
            s.rows_of(b, "S")
                .map(|r| r.iter().copied().collect())
                .unwrap_or_default()
        };
        assert_eq!(rows(&sel), vec![3, 4, 5, 6]);
        sel.click_row(b, "S", 4, Click::Toggle, None);
        assert_eq!(rows(&sel), vec![3, 5, 6]);
        sel.click_row(b, "S", 8, Click::Replace, None);
        assert_eq!(rows(&sel), vec![8]);
        sel.click_row(b, "S", 8, Click::Toggle, None);
        assert_eq!(sel, Selection::None);
    }

    #[test]
    fn adding_points_keeps_earlier_rows_and_empty_clears() {
        let (project, graph) = sample();
        let geom = geometry(&graph, &ProjectData::from_project(&project));
        let mut sel = Selection::None;
        sel.select_points(&graph, &geom, &[1], false);
        sel.select_points(&graph, &geom, &[2], true);
        assert_eq!(sel.count_points(&graph, &geom), 2);
        sel.select_points(&graph, &geom, &[], true);
        assert_eq!(sel.count_points(&graph, &geom), 2);
        sel.select_points(&graph, &geom, &[], false);
        assert_eq!(sel, Selection::None);
    }
}
