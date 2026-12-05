//! The selection inside a worksheet grid: a cell, a range of cells, whole columns or whole rows,
//! and how keys, clicks and drags move it. Also where a paste may write. Pure and tested.

use std::ops::Range;

/// A cell of a sheet, counted from 0.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Pos {
    pub row: usize,
    pub col: usize,
}

/// What the selection spans between its anchor and its cursor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Shape {
    /// The rectangle of cells between them.
    #[default]
    Cells,
    /// Every row between them, all columns (row numbers clicked).
    Rows,
    /// Every column between them, all rows (headers clicked).
    Columns,
}

/// A selection: where it started (`anchor`, kept by Shift), where it is now (`cursor`, the cell
/// that is typed into), and its shape.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct GridSel {
    pub anchor: Pos,
    pub cursor: Pos,
    pub shape: Shape,
}

/// A rectangle of cells: rows and columns, half open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub rows: Range<usize>,
    pub cols: Range<usize>,
}

impl Block {
    pub fn height(&self) -> usize {
        self.rows.len()
    }

    pub fn width(&self) -> usize {
        self.cols.len()
    }

    pub fn contains(&self, row: usize, col: usize) -> bool {
        self.rows.contains(&row) && self.cols.contains(&col)
    }

    pub fn cells(&self) -> usize {
        self.height() * self.width()
    }
}

/// A key that moves the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Up,
    Down,
    Left,
    Right,
    /// Home and End: the first and last row.
    Top,
    Bottom,
    PageUp,
    PageDown,
}

/// The sheet's size as the grid offers it: `rows` data rows plus one empty row after them to
/// type into (so `rows` itself is a valid cursor row), `cols` columns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extent {
    pub rows: usize,
    pub cols: usize,
}

impl Extent {
    fn last_row(self) -> usize {
        self.rows
    }

    fn last_col(self) -> usize {
        self.cols.saturating_sub(1)
    }

    fn clamp(self, p: Pos) -> Pos {
        Pos {
            row: p.row.min(self.last_row()),
            col: p.col.min(self.last_col()),
        }
    }
}

impl GridSel {
    pub fn cell(row: usize, col: usize) -> GridSel {
        let p = Pos { row, col };
        GridSel {
            anchor: p,
            cursor: p,
            shape: Shape::Cells,
        }
    }

    pub fn columns(from: usize, to: usize) -> GridSel {
        GridSel {
            anchor: Pos { row: 0, col: from },
            cursor: Pos { row: 0, col: to },
            shape: Shape::Columns,
        }
    }

    pub fn rows(from: usize, to: usize) -> GridSel {
        GridSel {
            anchor: Pos { row: from, col: 0 },
            cursor: Pos { row: to, col: 0 },
            shape: Shape::Rows,
        }
    }

    /// One cell, not a range.
    pub fn is_single(&self) -> bool {
        self.shape == Shape::Cells && self.anchor == self.cursor
    }

    /// The cells it covers in a sheet of `rows` rows and `cols` columns. Whole columns reach to
    /// the sheet's last row; ranges stop at the sheet's edges (they may reach the empty row
    /// after the end).
    pub fn block(&self, rows: usize, cols: usize) -> Block {
        let (a, c) = (self.anchor, self.cursor);
        let r = a.row.min(c.row)..a.row.max(c.row) + 1;
        let k = a.col.min(c.col)..a.col.max(c.col) + 1;
        let clip = |x: Range<usize>, n: usize| x.start.min(n)..x.end.min(n);
        match self.shape {
            Shape::Cells => Block {
                rows: clip(r, rows + 1),
                cols: clip(k, cols),
            },
            Shape::Rows => Block {
                rows: clip(r, rows + 1),
                cols: 0..cols,
            },
            Shape::Columns => Block {
                rows: 0..rows,
                cols: clip(k, cols),
            },
        }
    }

    /// The rows a graph marks for it: none for whole columns.
    pub fn marked_rows(&self) -> Option<Range<usize>> {
        match self.shape {
            Shape::Columns => None,
            _ => {
                let (a, c) = (self.anchor.row, self.cursor.row);
                Some(a.min(c)..a.max(c) + 1)
            }
        }
    }

    /// Shift-click or drag to `p`: the anchor stays, the shape too.
    pub fn extend_to(&self, p: Pos) -> GridSel {
        let cursor = match self.shape {
            Shape::Cells => p,
            Shape::Rows => Pos {
                row: p.row,
                col: self.cursor.col,
            },
            Shape::Columns => Pos {
                row: self.cursor.row,
                col: p.col,
            },
        };
        GridSel { cursor, ..*self }
    }

    /// A key: the cursor moves (by one, to an edge with `edge`, by `page` rows for Page Up
    /// and Down), the anchor with it unless `extend`. A whole-row or whole-column selection
    /// becomes cells when it moves without Shift.
    pub fn moved(&self, m: Move, extend: bool, edge: bool, page: usize, ext: Extent) -> GridSel {
        let c = ext.clamp(self.cursor);
        let page = page.max(1);
        let to = match (m, edge) {
            (Move::Up, false) => Pos {
                row: c.row.saturating_sub(1),
                ..c
            },
            (Move::Down, false) => Pos {
                row: c.row + 1,
                ..c
            },
            (Move::Left, false) => Pos {
                col: c.col.saturating_sub(1),
                ..c
            },
            (Move::Right, false) => Pos {
                col: c.col + 1,
                ..c
            },
            (Move::Up | Move::Top | Move::PageUp, true) | (Move::Top, false) => Pos { row: 0, ..c },
            (Move::Down | Move::Bottom | Move::PageDown, true) | (Move::Bottom, false) => Pos {
                row: ext.rows.saturating_sub(1),
                ..c
            },
            (Move::Left, true) => Pos { col: 0, ..c },
            (Move::Right, true) => Pos {
                col: ext.last_col(),
                ..c
            },
            (Move::PageUp, false) => Pos {
                row: c.row.saturating_sub(page),
                ..c
            },
            (Move::PageDown, false) => Pos {
                row: c.row + page,
                ..c
            },
        };
        let to = ext.clamp(to);
        if extend {
            GridSel {
                anchor: ext.clamp(self.anchor),
                cursor: to,
                shape: self.shape,
            }
        } else {
            GridSel::cell(to.row, to.col)
        }
    }
}

/// Where a paste of `height` x `width` cells goes when `sel` is selected: its top-left cell
/// is the selection's, and it spans the pasted block. One selected cell takes a block of any
/// size (the person points at where it starts). A larger selection says how much may change:
/// the block may not reach cells outside it that hold anything (`col_len` gives each column's
/// length; cells past a column's end hold nothing, so a paste may grow the sheet there).
pub fn paste_block(
    sel: &GridSel,
    rows: usize,
    col_len: &dyn Fn(usize) -> usize,
    cols: usize,
    height: usize,
    width: usize,
) -> Result<Block, String> {
    let picked = sel.block(rows, cols);
    let top = picked.rows.start;
    let left = picked.cols.start;
    let target = Block {
        rows: top..top + height,
        cols: left..left + width,
    };
    if sel.is_single() {
        return Ok(target);
    }
    // Cells the paste would reach outside the selection, and whether any holds a value.
    let below = picked.rows.end..target.rows.end;
    let beside = picked.cols.end..target.cols.end;
    let holds = |rows: &Range<usize>, c: usize| {
        let n = col_len(c);
        rows.start < n && rows.start < rows.end
    };
    let mut over = 0usize;
    for c in target.cols.clone() {
        let outside: Range<usize> = if beside.contains(&c) {
            target.rows.clone()
        } else {
            below.clone()
        };
        if holds(&outside, c) {
            let n = col_len(c);
            over += outside.end.min(n) - outside.start;
        }
    }
    if over > 0 {
        return Err(format!(
            "Nothing pasted: the pasteboard holds {} but {} {} selected, so {} {} outside the selection would be overwritten. Select one cell to paste the whole block there, or a range as large as the block.",
            dims(height, width),
            dims(picked.height(), picked.width()),
            if picked.cells() == 1 { "is" } else { "are" },
            over,
            if over == 1 { "cell" } else { "cells" },
        ));
    }
    Ok(target)
}

/// `3 x 2 cells`, `1 cell`.
fn dims(h: usize, w: usize) -> String {
    if h * w == 1 {
        "1 cell".into()
    } else {
        format!("{h} x {w} cells")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXT: Extent = Extent { rows: 10, cols: 4 };

    #[test]
    fn arrows_move_and_shift_extends() {
        let s = GridSel::cell(2, 1);
        let d = s.moved(Move::Down, false, false, 5, EXT);
        assert_eq!(d, GridSel::cell(3, 1));
        let e = s
            .moved(Move::Right, true, false, 5, EXT)
            .moved(Move::Down, true, false, 5, EXT);
        assert_eq!(e.anchor, Pos { row: 2, col: 1 });
        assert_eq!(e.cursor, Pos { row: 3, col: 2 });
        assert_eq!(
            e.block(10, 4),
            Block {
                rows: 2..4,
                cols: 1..3
            }
        );
        // Edges stop it; the empty row after the data is reachable by one step.
        assert_eq!(
            GridSel::cell(0, 0).moved(Move::Up, false, false, 5, EXT),
            GridSel::cell(0, 0)
        );
        assert_eq!(
            GridSel::cell(9, 3).moved(Move::Down, false, false, 5, EXT),
            GridSel::cell(10, 3)
        );
        assert_eq!(
            GridSel::cell(10, 3).moved(Move::Down, false, false, 5, EXT),
            GridSel::cell(10, 3)
        );
        assert_eq!(
            GridSel::cell(9, 3).moved(Move::Right, false, false, 5, EXT),
            GridSel::cell(9, 3)
        );
    }

    #[test]
    fn cmd_arrows_home_end_and_pages() {
        let s = GridSel::cell(5, 2);
        assert_eq!(s.moved(Move::Up, false, true, 3, EXT), GridSel::cell(0, 2));
        assert_eq!(
            s.moved(Move::Down, false, true, 3, EXT),
            GridSel::cell(9, 2)
        );
        assert_eq!(
            s.moved(Move::Left, false, true, 3, EXT),
            GridSel::cell(5, 0)
        );
        assert_eq!(
            s.moved(Move::Right, false, true, 3, EXT),
            GridSel::cell(5, 3)
        );
        assert_eq!(
            s.moved(Move::Top, false, false, 3, EXT),
            GridSel::cell(0, 2)
        );
        assert_eq!(
            s.moved(Move::Bottom, false, false, 3, EXT),
            GridSel::cell(9, 2)
        );
        assert_eq!(
            s.moved(Move::PageUp, false, false, 3, EXT),
            GridSel::cell(2, 2)
        );
        assert_eq!(
            s.moved(Move::PageDown, false, false, 3, EXT),
            GridSel::cell(8, 2)
        );
        assert_eq!(
            s.moved(Move::PageDown, false, false, 30, EXT),
            GridSel::cell(10, 2)
        );
        // Shift-Cmd-Down selects to the last row.
        let b = s.moved(Move::Down, true, true, 3, EXT).block(10, 4);
        assert_eq!(b.rows, 5..10);
    }

    #[test]
    fn columns_and_rows_span_the_sheet() {
        let c = GridSel::columns(1, 2);
        assert_eq!(
            c.block(10, 4),
            Block {
                rows: 0..10,
                cols: 1..3
            }
        );
        assert_eq!(c.marked_rows(), None);
        let c = c.extend_to(Pos { row: 7, col: 3 });
        assert_eq!(c.block(10, 4).cols, 1..4);
        let r = GridSel::rows(4, 2);
        assert_eq!(
            r.block(10, 4),
            Block {
                rows: 2..5,
                cols: 0..4
            }
        );
        assert_eq!(r.marked_rows(), Some(2..5));
        // Moving without Shift leaves a whole-row selection as one cell.
        assert_eq!(
            r.moved(Move::Down, false, false, 1, EXT),
            GridSel::cell(3, 0)
        );
        // A drag over cells.
        let d = GridSel::cell(1, 1).extend_to(Pos { row: 0, col: 3 });
        assert_eq!(
            d.block(10, 4),
            Block {
                rows: 0..2,
                cols: 1..4
            }
        );
    }

    #[test]
    fn a_single_cell_takes_a_block_of_any_size() {
        let lens = |c: usize| [10, 10, 10, 10].get(c).copied().unwrap_or(0);
        let b = paste_block(&GridSel::cell(8, 2), 10, &lens, 4, 5, 3).unwrap();
        assert_eq!(
            b,
            Block {
                rows: 8..13,
                cols: 2..5
            }
        );
    }

    #[test]
    fn a_range_refuses_a_block_that_would_overwrite_outside_it() {
        let lens = |c: usize| [10, 10, 4, 0].get(c).copied().unwrap_or(0);
        let sel = GridSel::cell(0, 0).extend_to(Pos { row: 1, col: 1 });
        // As large as the selection, or smaller: fine.
        assert!(paste_block(&sel, 10, &lens, 4, 2, 2).is_ok());
        assert!(paste_block(&sel, 10, &lens, 4, 1, 1).is_ok());
        // One row more: rows 3 of A and B hold values.
        let e = paste_block(&sel, 10, &lens, 4, 3, 2).unwrap_err();
        assert!(
            e.contains("3 x 2 cells") && e.contains("2 x 2 cells") && e.contains("2 cells outside"),
            "{e}"
        );
        // Wider: column C holds values in rows 1 to 2.
        let e = paste_block(&sel, 10, &lens, 4, 2, 3).unwrap_err();
        assert!(e.contains("2 cells outside"), "{e}");
        // Past the end of every column there is nothing to overwrite: the sheet grows.
        let low = GridSel::cell(4, 2).extend_to(Pos { row: 5, col: 3 });
        assert!(paste_block(&low, 10, &lens, 4, 6, 2).is_ok());
        // Whole columns: the paste may run past the end, not into the next column's values.
        let cols = GridSel::columns(1, 1);
        assert!(paste_block(&cols, 10, &lens, 4, 30, 1).is_ok());
        assert!(paste_block(&cols, 10, &lens, 4, 3, 2).is_err());
        // Column D beside C is empty: a two-column paste into C may fill it.
        assert!(paste_block(&GridSel::columns(2, 2), 10, &lens, 4, 3, 2).is_ok());
    }
}
