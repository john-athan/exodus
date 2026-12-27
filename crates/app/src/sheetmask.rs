//! Mask and unmask: cells of the sheet, or the points selected on a graph (their y cells).
//! Statistics and fits leave masked cells out; the writer stores the mask (`docs/format/mask.md`).
//! One undo step.

use crate::ctxmenu::{Items, MenuCmd, MenuItem};
use crate::selection::Selection;
use crate::sheetedit::{self, Op};
use crate::sheettools::ToolCmd;
use crate::table;
use crate::view::Viewer;
use exodus_model::{Mask, Window, Worksheet};
use std::collections::BTreeSet;

/// The cells a mask command is about: columns and rows of one sheet.
pub(crate) struct MaskArea {
    pub book_row: usize,
    pub sheet: usize,
    pub cols: Vec<usize>,
    pub rows: Vec<usize>,
}

/// The operations that mask (`on`) or unmask `rows` of columns `cols`, and how many cells
/// change. Rows past a column's end are left alone.
pub fn ops(ws: &Worksheet, cols: &[usize], rows: &[usize], on: bool) -> (Vec<Op>, usize) {
    let mut out = Vec::new();
    let mut cells = 0;
    for &col in cols {
        let Some(c) = ws.columns.get(col) else {
            continue;
        };
        let mut set: BTreeSet<u32> = c.mask.rows().iter().copied().collect();
        let n = sheetedit::len(&c.data);
        let mut changed = 0;
        for &r in rows.iter().filter(|&&r| r < n) {
            let Ok(r) = u32::try_from(r) else {
                continue;
            };
            changed += usize::from(if on { set.insert(r) } else { set.remove(&r) });
        }
        if changed == 0 {
            continue;
        }
        cells += changed;
        let empty = sheetedit::slice(&c.data, 0..0);
        out.push(Op::Splice {
            col,
            start: 0,
            old: empty.clone(),
            new: empty,
            mask: Some((c.mask.clone(), Mask::new(set.into_iter().collect()))),
        });
    }
    (out, cells)
}

impl Viewer {
    /// The selected cells, or the y cells of the points selected on a graph.
    pub(crate) fn mask_area(&mut self) -> Option<MaskArea> {
        if let Selection::Rows { book, sheet, rows } = &self.sel {
            let rows: Vec<usize> = rows.iter().copied().collect();
            let (book, name) = (*book, sheet.clone());
            let book_row = self.row_of(book)?;
            let sheet = table::sheet_index(self.window(book_row)?, &name);
            let book_name = self.book_name(book_row);
            let ws = self.worksheet(book_row, sheet)?;
            // The y columns the focused graph plots from this sheet.
            let graph = self.ws.focused().current()?;
            let Some(Window::Graph(g)) = self.window(graph) else {
                return None;
            };
            let cols: Vec<usize> = (0..ws.columns.len())
                .filter(|&i| {
                    g.layers.iter().flat_map(|l| &l.plots).any(|p| {
                        p.y.points_into(book, &book_name)
                            && p.y.sheet == ws.name
                            && p.y.column == ws.columns[i].name
                    })
                })
                .collect();
            return (!cols.is_empty()).then_some(MaskArea {
                book_row,
                sheet,
                cols,
                rows,
            });
        }
        let (book_row, sheet) = self.focused_sheet()?;
        let (b, s, sel) = self.cells_sel()?;
        if (b, s) != (book_row, sheet) {
            return None;
        }
        let ws = self.worksheet(book_row, sheet)?;
        let block = sel.block(sheetedit::rows(ws), ws.columns.len());
        let cols: Vec<usize> = block.cols.filter(|&c| c < ws.columns.len()).collect();
        let rows: Vec<usize> = block.rows.collect();
        (!cols.is_empty() && !rows.is_empty()).then_some(MaskArea {
            book_row,
            sheet,
            cols,
            rows,
        })
    }

    /// Whether masking (`on`) or unmasking the area would change a cell.
    pub(crate) fn can_mask(&self, a: &MaskArea, on: bool) -> bool {
        self.worksheet(a.book_row, a.sheet).is_some_and(|ws| {
            a.cols.iter().filter_map(|&c| ws.columns.get(c)).any(|c| {
                let n = sheetedit::len(&c.data);
                a.rows.iter().any(|&r| r < n && c.mask.contains(r) != on)
            })
        })
    }

    pub(crate) fn mask(&mut self, a: MaskArea, on: bool) {
        let Some(ws) = self.worksheet(a.book_row, a.sheet) else {
            return;
        };
        let (ops, cells) = ops(ws, &a.cols, &a.rows, on);
        if cells == 0 {
            return;
        }
        let verb = if on { "Mask" } else { "Unmask" };
        let s = if cells == 1 { "cell" } else { "cells" };
        self.run_sheet(a.book_row, a.sheet, ops, &format!("{verb} {cells} {s}"));
    }

    pub(crate) fn mask_selection(&mut self, on: bool) {
        if let Some(a) = self.mask_area() {
            self.mask(a, on);
        }
    }

    /// Mask and Unmask for a sheet's menus.
    pub(crate) fn mask_items(&mut self, it: &mut Items) {
        let Some(a) = self.mask_area() else {
            return;
        };
        for (title, on) in [("Mask", true), ("Unmask", false)] {
            it.add(
                MenuItem::new(title, MenuCmd::Tool(ToolCmd::Mask(on))).when(self.can_mask(&a, on)),
            );
        }
    }

    /// The points a right click on `row` of a plot is about: the selected ones when it is
    /// among them, else that one.
    pub(crate) fn point_area(
        &self,
        graph: usize,
        layer: usize,
        plot: usize,
        row: usize,
    ) -> Option<MaskArea> {
        let Some(Window::Graph(g)) = self.window(graph) else {
            return None;
        };
        let y = &g.layers.get(layer)?.plots.get(plot)?.y;
        let book_row = self.row_of(y.book_id)?;
        let sheet = table::sheet_index(self.window(book_row)?, &y.sheet);
        let ws = self.worksheet(book_row, sheet)?;
        let col = ws.columns.iter().position(|c| c.name == y.column)?;
        let rows = match self.sel.rows_of(y.book_id, &y.sheet) {
            Some(r) if r.contains(&row) => r.iter().copied().collect(),
            _ => vec![row],
        };
        Some(MaskArea {
            book_row,
            sheet,
            cols: vec![col],
            rows,
        })
    }

    /// Mask and Unmask for a data point's menu.
    pub(crate) fn point_mask_items(&mut self, it: &mut Items, a: MaskArea) {
        let what = match a.rows.len() {
            1 => "Point".to_string(),
            n => format!("{n} Selected Points"),
        };
        it.sep();
        for (verb, on) in [("Mask", true), ("Unmask", false)] {
            it.add(
                MenuItem::new(
                    format!("{verb} {what}"),
                    MenuCmd::Tool(ToolCmd::MaskPoints(on)),
                )
                .when(self.can_mask(&a, on)),
            );
        }
        self.tools.points = Some((a.book_row, a.sheet, a.cols, a.rows));
    }

    pub(crate) fn mask_points(&mut self, on: bool) {
        if let Some((book_row, sheet, cols, rows)) = self.tools.points.take() {
            self.mask(
                MaskArea {
                    book_row,
                    sheet,
                    cols,
                    rows,
                },
                on,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_model::{Column, ColumnData};

    #[test]
    fn masking_sets_and_clears_rows_and_undo_restores() {
        let col = |v: &[f64]| Column {
            data: ColumnData::Numeric(v.to_vec()),
            ..Column::default()
        };
        let mut ws = Worksheet {
            name: "S".into(),
            columns: vec![col(&[1.0, 2.0, 3.0]), col(&[4.0])],
        };
        ws.columns[0].mask = Mask::new(vec![0]);
        let before = ws.clone();
        let (ops_on, n) = ops(&ws, &[0, 1], &[0, 2, 9], true);
        assert_eq!(n, 2);
        sheetedit::apply(&mut ws, &ops_on, true).unwrap();
        assert_eq!(ws.columns[0].mask.rows(), [0, 2]);
        assert_eq!(ws.columns[1].mask.rows(), [0]);
        sheetedit::apply(&mut ws, &ops_on, false).unwrap();
        assert_eq!(ws, before);
        assert_eq!(ops(&ws, &[0], &[1], false).1, 0);
    }
}
