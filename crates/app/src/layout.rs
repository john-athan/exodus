//! Where the regions of the window are. Pure geometry: the drawing and the event handling
//! both ask here, so a click lands on what was drawn.

use exodus_scene::{Point, Rect};

pub const TITLE_H: f64 = 40.0;
pub const STATUS_H: f64 = 26.0;
pub const TREE_W: f64 = 240.0;
/// The search field and its button at the top of the sidebar.
pub const SEARCH_H: f64 = 38.0;
pub const INSPECTOR_W: f64 = 300.0;
/// The worksheet under a graph in the single view.
pub const SHEET_H: f64 = 228.0;
pub const TAB_H: f64 = 32.0;
pub const CAPTION_H: f64 = 32.0;

/// Tree: rows start below the PROJECT heading; a row is 28 high with 2 between.
pub const TREE_TOP: f64 = 38.0;
pub const TREE_ROW: f64 = 28.0;
pub const TREE_PITCH: f64 = 30.0;
pub const TREE_PAD: f64 = 10.0;
pub const TREE_INDENT: f64 = 14.0;

/// Grid: header row and body rows.
pub const GRID_HEAD: f64 = 28.0;
pub const GRID_ROW: f64 = 22.0;
pub const GRID_NUM: f64 = 52.0;
/// Advance of a digit of the grid's 12 pt monospaced figures, and the padding beside them.
const GRID_DIGIT: f64 = 7.3;
const GRID_NUM_PAD: f64 = 24.0;

/// Width of the row-number column of a grid of `rows` rows: room for the number of the empty
/// row after the last, never narrower than [`GRID_NUM`].
pub fn num_width(rows: usize) -> f64 {
    let digits = (rows + 1).to_string().len() as f64;
    (digits * GRID_DIGIT + GRID_NUM_PAD).ceil().max(GRID_NUM)
}
pub const GRID_MIN_COL: f64 = 132.0;
/// The row of sheet tabs along the bottom of the grid of a book with several sheets.
pub const SHEET_BAR_H: f64 = 26.0;
/// Width of the Link X icon's button in a graph pane's tab bar.
pub const LINK_BADGE_W: f64 = 34.0;
/// Room a tree row keeps at its right edge for the dot of a window open in another view, and
/// for the ring of a graph not yet in the file.
pub const TREE_DOT_ZONE: f64 = 20.0;
pub const TREE_RING_ZONE: f64 = 16.0;
pub const TREE_DOT_TIP: &str =
    "Open in another view: this window is shown in a view other than the focused one.";
/// The widest a column grows to show its header whole; longer headers end in an ellipsis.
pub const GRID_MAX_HEAD_COL: f64 = 260.0;

/// Room around the page of a figure.
pub const PAGE_MARGIN: f64 = 8.0;

/// The fixed regions of the window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chrome {
    pub title: Rect,
    /// The sidebar's rows: below the search field, above the results while searching.
    pub tree: Rect,
    /// The search field and its button.
    pub search: Rect,
    /// The search results under the tree, while there is a query.
    pub results: Option<Rect>,
    /// Where the panes go.
    pub center: Rect,
    pub inspector: Option<Rect>,
    pub status: Rect,
}

pub fn chrome(width: f64, height: f64, inspector: bool) -> Chrome {
    let body_y = TITLE_H;
    let body_h = (height - TITLE_H - STATUS_H).max(0.0);
    let tree_w = TREE_W.min(width * 0.3).max(0.0);
    // The inspector gives way first when the window is narrow.
    let ins_w = if inspector && width - tree_w - INSPECTOR_W >= 360.0 {
        INSPECTOR_W
    } else {
        0.0
    };
    let center_x = tree_w + 1.0;
    let center_w = (width - center_x - if ins_w > 0.0 { ins_w + 1.0 } else { 0.0 }).max(0.0);
    Chrome {
        title: Rect {
            x: 0.0,
            y: 0.0,
            width,
            height: TITLE_H,
        },
        tree: Rect {
            x: 0.0,
            y: body_y + SEARCH_H.min(body_h),
            width: tree_w,
            height: (body_h - SEARCH_H).max(0.0),
        },
        search: Rect {
            x: 0.0,
            y: body_y,
            width: tree_w,
            height: SEARCH_H.min(body_h),
        },
        results: None,
        center: Rect {
            x: center_x,
            y: body_y,
            width: center_w,
            height: body_h,
        },
        inspector: (ins_w > 0.0).then_some(Rect {
            x: width - ins_w,
            y: body_y,
            width: ins_w,
            height: body_h,
        }),
        status: Rect {
            x: 0.0,
            y: height - STATUS_H,
            width,
            height: STATUS_H,
        },
    }
}

pub fn contains(r: Rect, p: Point) -> bool {
    p.x >= r.x && p.x < r.x + r.width && p.y >= r.y && p.y < r.y + r.height
}

/// Rectangle of the `k`th visible tree row.
pub fn tree_row(tree: Rect, k: usize, scroll: f64) -> Rect {
    Rect {
        x: tree.x + TREE_PAD,
        y: tree.y + TREE_TOP + k as f64 * TREE_PITCH - scroll,
        width: tree.width - 2.0 * TREE_PAD,
        height: TREE_ROW,
    }
}

/// The PROJECT heading above the rows, which stands for the root folder.
pub fn tree_header(tree: Rect, scroll: f64) -> Rect {
    Rect {
        x: tree.x + TREE_PAD,
        y: tree.y + 8.0 - scroll,
        width: tree.width - 2.0 * TREE_PAD,
        height: TREE_ROW,
    }
}

/// The glyph box of a tree row at `depth` (the root's contents are depth 0): a window's kind
/// letter, a folder's disclosure triangle.
pub fn tree_glyph(row: Rect, depth: usize) -> Rect {
    Rect {
        x: row.x + 8.0 + depth as f64 * TREE_INDENT,
        y: row.y + (row.height - 18.0) / 2.0,
        width: 18.0,
        height: 18.0,
    }
}

/// The visible row under `p`, of `n`.
pub fn tree_hit(tree: Rect, p: Point, scroll: f64, n: usize) -> Option<usize> {
    if !contains(tree, p) || p.y < tree.y + TREE_TOP {
        return None;
    }
    let k = ((p.y - tree.y - TREE_TOP + scroll) / TREE_PITCH).floor();
    if k < 0.0 {
        return None;
    }
    let k = k as usize;
    (k < n && contains(tree_row(tree, k, scroll), p)).then_some(k)
}

pub fn tree_content_h(n: usize) -> f64 {
    TREE_TOP + n as f64 * TREE_PITCH + 12.0
}

/// The parts of one pane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaneParts {
    pub bar: Option<Rect>,
    /// Figure, grid or note.
    pub body: Rect,
    /// The worksheet linked under a graph.
    pub sheet: Option<Rect>,
}

pub fn pane_parts(r: Rect, tabs: bool, linked_sheet: bool) -> PaneParts {
    let bar_h = if tabs { TAB_H } else { 0.0 };
    let bar = tabs.then_some(Rect { height: TAB_H, ..r });
    let rest = Rect {
        y: r.y + bar_h,
        height: (r.height - bar_h).max(0.0),
        ..r
    };
    // The linked sheet keeps its mockup height while the figure keeps at least as much.
    let sheet_h = if linked_sheet {
        SHEET_H.min((rest.height / 2.0).floor())
    } else {
        0.0
    };
    let body = Rect {
        height: (rest.height - sheet_h).max(0.0),
        ..rest
    };
    let sheet = linked_sheet.then_some(Rect {
        y: body.y + body.height,
        height: sheet_h,
        ..rest
    });
    PaneParts { bar, body, sheet }
}

/// Tab rectangles left to right; each is its label width plus padding, at least 72.
pub fn tab_rects(bar: Rect, label_widths: &[f64]) -> Vec<Rect> {
    let mut x = bar.x;
    label_widths
        .iter()
        .map(|w| {
            let tw = (w + 28.0).max(72.0).round();
            let r = Rect {
                x,
                width: tw,
                ..bar
            };
            x += tw;
            r
        })
        .collect()
}

/// Rows and columns of a grid in `area`, optionally under a caption bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub caption: Option<Rect>,
    /// Width of the row-number column: [`GRID_NUM`], or wider for the largest row number.
    pub num_w: f64,
    pub head: Rect,
    pub body: Rect,
    pub col_w: f64,
    pub cols: usize,
    pub rows: usize,
    /// The sheet tabs below the body, for a book of several sheets.
    pub sheet_bar: Option<Rect>,
}

impl Grid {
    pub fn new(area: Rect, caption: bool, cols: usize, rows: usize) -> Grid {
        let cap_h = if caption { CAPTION_H } else { 0.0 };
        let head = Rect {
            y: area.y + cap_h,
            height: GRID_HEAD,
            ..area
        };
        let body = Rect {
            y: head.y + GRID_HEAD,
            height: (area.height - cap_h - GRID_HEAD).max(0.0),
            ..area
        };
        // Columns share the width like the mockup's 100 % table, but never get narrower
        // than a number needs; past that the grid scrolls sideways.
        let num_w = num_width(rows);
        let free = area.width - num_w;
        let col_w = if cols == 0 {
            GRID_MIN_COL
        } else {
            (free / cols as f64).max(GRID_MIN_COL).floor()
        };
        Grid {
            caption: caption.then_some(Rect {
                height: CAPTION_H,
                ..area
            }),
            num_w,
            head,
            body,
            col_w,
            cols,
            rows,
            sheet_bar: None,
        }
    }

    /// The grid with the row of sheet tabs taken from the bottom of its body.
    pub fn with_sheet_bar(mut self) -> Grid {
        let h = SHEET_BAR_H.min(self.body.height);
        let bottom = self.body.y + self.body.height;
        // The body ends on a whole row above the bar, so no row is cut in half at rest; the
        // leftover is blank space between the two.
        let rows = ((self.body.height - h) / GRID_ROW).floor().max(1.0);
        self.body.height = (rows * GRID_ROW).min(self.body.height - h).max(0.0);
        self.sheet_bar = Some(Rect {
            y: bottom - h,
            height: h,
            ..self.body
        });
        self
    }

    /// The grid with columns at least `min_col` wide (a column of dates shown whole).
    pub fn widened(mut self, min_col: f64) -> Grid {
        self.col_w = self.col_w.max(min_col.ceil());
        self
    }

    pub fn max_scroll(&self) -> (f64, f64) {
        (
            (self.num_w + self.cols as f64 * self.col_w - self.body.width).max(0.0),
            (self.rows as f64 * GRID_ROW + 8.0 - self.body.height).max(0.0),
        )
    }

    /// The row under `p`, scrolled down by `sy`.
    pub fn row_at(&self, p: Point, sy: f64) -> Option<usize> {
        if !contains(self.body, p) {
            return None;
        }
        let r = ((p.y - self.body.y + sy) / GRID_ROW).floor();
        (r >= 0.0 && (r as usize) < self.rows).then_some(r as usize)
    }

    /// The column under `p` (in the header or the body), scrolled sideways by `sx`; `None` over
    /// the row numbers or past the last column.
    pub fn col_at(&self, p: Point, sx: f64) -> Option<usize> {
        let x = p.x - self.body.x - self.num_w;
        if x < 0.0 || p.x >= self.body.x + self.body.width {
            return None;
        }
        let c = ((x + sx) / self.col_w).floor();
        (c >= 0.0 && (c as usize) < self.cols).then_some(c as usize)
    }

    /// The column nearest to `p` sideways, even outside the grid (a drag past its edge).
    pub fn col_near(&self, p: Point, sx: f64) -> usize {
        let c = ((p.x - self.body.x - self.num_w + sx) / self.col_w).floor();
        (c.max(0.0) as usize).min(self.cols.saturating_sub(1))
    }

    /// The row nearest to `p` up and down, even outside the body.
    pub fn row_near(&self, p: Point, sy: f64) -> usize {
        let r = ((p.y - self.body.y + sy) / GRID_ROW).floor();
        (r.max(0.0) as usize).min(self.rows.saturating_sub(1))
    }

    /// Whether `p` is over the row numbers of the body.
    pub fn in_numbers(&self, p: Point) -> bool {
        contains(self.body, p) && p.x < self.body.x + self.num_w
    }

    /// Where cell `row`, `col` is on screen, scrolled by `sx`, `sy`.
    pub fn cell_rect(&self, row: usize, col: usize, sx: f64, sy: f64) -> Rect {
        Rect {
            x: self.body.x + self.num_w + col as f64 * self.col_w - sx,
            y: self.body.y + row as f64 * GRID_ROW - sy,
            width: self.col_w,
            height: GRID_ROW,
        }
    }

    /// Body rows that fit on screen, for Page Up and Page Down.
    pub fn page(&self) -> usize {
        ((self.body.height / GRID_ROW).floor() as usize)
            .saturating_sub(1)
            .max(1)
    }

    /// The sideways scroll that brings column `col` into view, starting from `sx`.
    pub fn reveal_col(&self, col: usize, sx: f64) -> f64 {
        let left = col as f64 * self.col_w;
        let right = left + self.col_w;
        let view = self.body.width - self.num_w;
        if left < sx {
            left
        } else if right > sx + view {
            right - view
        } else {
            sx
        }
    }

    /// The scroll that brings `row` into view, starting from `sy`.
    pub fn reveal(&self, row: usize, sy: f64) -> f64 {
        let top = row as f64 * GRID_ROW;
        let bottom = top + GRID_ROW;
        if top < sy {
            top
        } else if bottom > sy + self.body.height {
            bottom - self.body.height
        } else {
            sy
        }
    }
}

/// A place in the axis inspector a refusal can be shown under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Field(crate::edit::Field),
    Scale,
    /// The format section below the fields (`axisformat.rs`).
    Format,
}

/// Inset of the inspector's content.
pub const INSPECTOR_PAD: f64 = 16.0;
/// Height of the AXIS caption and title above the fields.
pub const HEADING_H: f64 = 48.0;
pub const FIELD_H: f64 = 30.0;
/// A field's label sits this far above its box.
pub const FIELD_LABEL: f64 = 16.0;
pub const NOTE_LINE: f64 = 15.0;

/// The boxes of the axis inspector: shared by drawing and clicking.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AxisPanel {
    pub from: Rect,
    pub to: Rect,
    pub scale: Rect,
    pub step: Rect,
    pub minor: Rect,
    pub title: Rect,
    /// Where a refusal is written, under the row of its slot.
    pub note: Option<Rect>,
    /// First free y below the title field.
    pub bottom: f64,
}

impl AxisPanel {
    pub fn field(&self, f: crate::edit::Field) -> Rect {
        use crate::edit::Field;
        match f {
            Field::From => self.from,
            Field::To => self.to,
            Field::MajorStep => self.step,
            Field::MinorTicks => self.minor,
            Field::Title => self.title,
        }
    }

    /// The field box under `p`.
    pub fn field_at(&self, p: Point) -> Option<crate::edit::Field> {
        use crate::edit::Field;
        [
            Field::From,
            Field::To,
            Field::MajorStep,
            Field::MinorTicks,
            Field::Title,
        ]
        .into_iter()
        .find(|&f| contains(self.field(f), p))
    }
}

/// The axis inspector in `ins`, with `note_lines` lines of refusal under the row of `note`.
pub fn axis_panel(ins: Rect, note: Option<Slot>, note_lines: usize) -> AxisPanel {
    use crate::edit::Field;
    let x = ins.x + INSPECTOR_PAD;
    let w = ins.width - 2.0 * INSPECTOR_PAD;
    let half = ((w - 10.0) / 2.0).floor();
    let mut y = ins.y + INSPECTOR_PAD + HEADING_H;
    let mut note_rect = None;
    let note_h = note_lines.max(1) as f64 * NOTE_LINE + 6.0;
    let mut row_end = |y: &mut f64, slots: &[Slot]| {
        if let Some(n) = note
            && slots.contains(&n)
        {
            note_rect = Some(Rect {
                x,
                y: *y - 4.0,
                width: w,
                height: note_h,
            });
            *y += note_h;
        }
    };
    let boxed = |x: f64, y: f64, w: f64| Rect {
        x,
        y: y + FIELD_LABEL,
        width: w,
        height: FIELD_H,
    };
    let from = boxed(x, y, half);
    let to = boxed(x + w - half, y, half);
    y += FIELD_LABEL + FIELD_H + 12.0;
    row_end(&mut y, &[Slot::Field(Field::From), Slot::Field(Field::To)]);
    let scale = Rect {
        x,
        y,
        width: w,
        height: FIELD_H,
    };
    y += FIELD_H + 14.0;
    row_end(&mut y, &[Slot::Scale]);
    let step = boxed(x, y, half);
    let minor = boxed(x + w - half, y, half);
    y += FIELD_LABEL + FIELD_H + 12.0;
    row_end(
        &mut y,
        &[
            Slot::Field(Field::MajorStep),
            Slot::Field(Field::MinorTicks),
        ],
    );
    let title = boxed(x, y, w);
    y += FIELD_LABEL + FIELD_H + 12.0;
    row_end(&mut y, &[Slot::Field(Field::Title)]);
    AxisPanel {
        from,
        to,
        scale,
        step,
        minor,
        title,
        note: note_rect,
        bottom: y,
    }
}

/// What the fit card holds, as far as its geometry depends on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CardShape {
    /// Parameter rows.
    pub params: usize,
    /// The polynomial chip is on: a row for its order.
    pub poly: bool,
    /// Lines of the note under the parameters (a reason, a refusal).
    pub note_lines: usize,
    /// The reduced chi-square and adjusted R-squared tiles.
    pub stats: bool,
    /// Lines of the conventions text.
    pub conv_lines: usize,
    /// A fit exists: Residuals, Report and Remove instead of one Fit button.
    pub fitted: bool,
    /// The custom model is shown: a field for its formula.
    pub formula: bool,
    /// Lines under the formula field (what is wrong with it, or a hint).
    pub formula_lines: usize,
}

/// One parameter row: the value can be typed over, the lock toggled.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParamRow {
    pub row: Rect,
    pub value: Rect,
    pub lock: Rect,
}

/// The boxes of the fit card: shared by drawing and clicking.
#[derive(Clone, Debug, PartialEq)]
pub struct FitCard {
    /// Top of the FIT caption.
    pub top: f64,
    pub chips: Vec<Rect>,
    /// Minus, value and plus of the polynomial order.
    pub order: Option<[Rect; 3]>,
    /// The weights control, two cells.
    pub weights: Rect,
    /// The custom model's formula field, and the lines under it.
    pub formula: Option<Rect>,
    pub formula_note: Option<Rect>,
    pub params: Vec<ParamRow>,
    pub note: Option<Rect>,
    pub stats: Option<[Rect; 2]>,
    pub conventions: Option<Rect>,
    /// The line naming the data.
    pub range: Rect,
    pub buttons: Vec<Rect>,
    pub bottom: f64,
}

pub const CHIP_H: f64 = 26.0;
/// Chips of the card: the built-in models, then Custom.
pub const CHIPS: usize = 9;
pub const PARAM_H: f64 = 22.0;
pub const LOCK_W: f64 = 18.0;
/// Width of the error column of a parameter row.
pub const ERR_W: f64 = 88.0;

/// The fit card in the inspector, from `top`, `x` to `x + w`.
pub fn fit_card(x: f64, top: f64, w: f64, shape: CardShape) -> FitCard {
    let mut y = top + HEADING_H;
    let gap = 6.0;
    let cw = ((w - 3.0 * gap) / 4.0).floor();
    let mut chips = Vec::new();
    for row in 0..3 {
        for k in 0..4 {
            if row * 4 + k >= CHIPS {
                break;
            }
            chips.push(Rect {
                x: x + k as f64 * (cw + gap),
                y: y + row as f64 * (CHIP_H + gap),
                width: if k == 3 { w - 3.0 * (cw + gap) } else { cw },
                height: CHIP_H,
            });
        }
    }
    y += 3.0 * CHIP_H + 2.0 * gap + 10.0;
    let order = shape.poly.then(|| {
        let r = |dx: f64, width: f64| Rect {
            x: x + dx,
            y,
            width,
            height: CHIP_H,
        };
        let o = [r(64.0, 26.0), r(94.0, 36.0), r(134.0, 26.0)];
        y += CHIP_H + 10.0;
        o
    });
    let formula = shape.formula.then(|| {
        let r = Rect {
            x,
            y: y + FIELD_LABEL,
            width: w,
            height: FIELD_H,
        };
        y += FIELD_LABEL + FIELD_H + 4.0;
        r
    });
    let formula_note = (shape.formula && shape.formula_lines > 0).then(|| {
        let r = Rect {
            x,
            y,
            width: w,
            height: shape.formula_lines as f64 * NOTE_LINE + 4.0,
        };
        y += r.height + 4.0;
        r
    });
    if shape.formula {
        y += 8.0;
    }
    let weights = Rect {
        x,
        y,
        width: w,
        height: 28.0,
    };
    y += 28.0 + 12.0;
    let params = (0..shape.params)
        .map(|k| {
            let row = Rect {
                x,
                y: y + k as f64 * PARAM_H,
                width: w,
                height: PARAM_H,
            };
            ParamRow {
                row,
                value: Rect {
                    x: x + 56.0,
                    width: w - 56.0 - LOCK_W - ERR_W,
                    ..row
                },
                lock: Rect {
                    x: x + w - LOCK_W,
                    width: LOCK_W,
                    ..row
                },
            }
        })
        .collect();
    y += shape.params as f64 * PARAM_H;
    if shape.params > 0 {
        y += 8.0;
    }
    let note = (shape.note_lines > 0).then(|| {
        let r = Rect {
            x,
            y,
            width: w,
            height: shape.note_lines as f64 * NOTE_LINE + 4.0,
        };
        y += r.height + 8.0;
        r
    });
    let stats = shape.stats.then(|| {
        let half = ((w - 8.0) / 2.0).floor();
        let s = [
            Rect {
                x,
                y,
                width: half,
                height: 46.0,
            },
            Rect {
                x: x + w - half,
                y,
                width: half,
                height: 46.0,
            },
        ];
        y += 46.0 + 10.0;
        s
    });
    let conventions = (shape.conv_lines > 0).then(|| {
        let r = Rect {
            x,
            y,
            width: w,
            height: shape.conv_lines as f64 * NOTE_LINE,
        };
        y += r.height + 8.0;
        r
    });
    let range = Rect {
        x,
        y,
        width: w,
        height: 18.0,
    };
    y += 18.0 + 10.0;
    let buttons = if shape.fitted {
        let bw = ((w - 16.0) / 3.0).floor();
        (0..3)
            .map(|k| Rect {
                x: x + k as f64 * (bw + 8.0),
                y,
                width: if k == 2 { w - 2.0 * (bw + 8.0) } else { bw },
                height: 28.0,
            })
            .collect()
    } else {
        vec![Rect {
            x,
            y,
            width: w,
            height: 28.0,
        }]
    };
    y += 28.0;
    FitCard {
        top,
        chips,
        order,
        weights,
        formula,
        formula_note,
        params,
        note,
        stats,
        conventions,
        range,
        buttons,
        bottom: y,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refusal_pushes_only_the_rows_below_it() {
        use crate::edit::Field;
        let ins = Rect {
            x: 1140.0,
            y: 40.0,
            width: 300.0,
            height: 800.0,
        };
        let plain = axis_panel(ins, None, 0);
        assert_eq!(plain.from.y, 40.0 + 16.0 + 48.0 + 16.0);
        assert_eq!(plain.to.x + plain.to.width, 1440.0 - 16.0);
        assert!(plain.note.is_none());
        let noted = axis_panel(ins, Some(Slot::Field(Field::From)), 2);
        assert_eq!(noted.from, plain.from);
        let note = noted.note.unwrap();
        assert!(note.y >= plain.from.y + plain.from.height);
        assert!(noted.scale.y >= note.y + note.height);
        assert_eq!(noted.scale.y - plain.scale.y, 2.0 * NOTE_LINE + 6.0);
        let p = Point {
            x: noted.title.x + 5.0,
            y: noted.title.y + 5.0,
        };
        assert_eq!(noted.field_at(p), Some(Field::Title));
        assert_eq!(plain.field_at(Point { x: 0.0, y: 0.0 }), None);
    }

    #[test]
    fn the_fit_card_stacks_without_overlap() {
        let shape = CardShape {
            params: 5,
            poly: true,
            note_lines: 2,
            stats: true,
            conv_lines: 2,
            fitted: true,
            formula: false,
            formula_lines: 0,
        };
        let c = fit_card(1156.0, 340.0, 268.0, shape);
        assert_eq!(c.chips.len(), CHIPS);
        assert_eq!(c.chips[3].x + c.chips[3].width, 1156.0 + 268.0);
        let o = c.order.unwrap();
        assert!(o[0].y >= c.chips[8].y + c.chips[8].height);
        assert!(c.weights.y >= o[0].y + o[0].height);
        assert!(c.params[0].row.y >= c.weights.y + c.weights.height);
        // Value, error column and lock share a row left to right.
        let p = c.params[4];
        assert!(p.value.x + p.value.width + ERR_W <= p.lock.x + 1e-9);
        let n = c.note.unwrap();
        assert!(n.y >= p.row.y + p.row.height);
        let s = c.stats.unwrap();
        assert!(s[0].y >= n.y + n.height && s[1].x > s[0].x + s[0].width);
        assert!(c.range.y >= c.conventions.unwrap().y + c.conventions.unwrap().height);
        assert_eq!(c.buttons.len(), 3);
        assert!(c.buttons[0].y >= c.range.y + c.range.height);
        assert_eq!(c.bottom, c.buttons[0].y + 28.0);
        let custom = fit_card(
            1156.0,
            340.0,
            268.0,
            CardShape {
                params: 3,
                formula: true,
                formula_lines: 2,
                ..CardShape::default()
            },
        );
        let (f, n) = (custom.formula.unwrap(), custom.formula_note.unwrap());
        assert!(f.y >= custom.chips[8].y + custom.chips[8].height);
        assert!(n.y >= f.y + f.height && custom.weights.y >= n.y + n.height);
        assert!(custom.order.is_none() && custom.params.len() == 3);
        let first = fit_card(1156.0, 340.0, 268.0, CardShape::default());
        assert!(first.formula.is_none() && first.formula_note.is_none());
        assert_eq!(first.buttons.len(), 1);
        assert!(first.params.is_empty() && first.stats.is_none());
    }

    #[test]
    fn the_window_is_cut_like_the_mockup() {
        let c = chrome(1440.0, 900.0, true);
        assert_eq!(c.tree.width, 240.0);
        assert_eq!(c.inspector.unwrap().width, 300.0);
        assert_eq!(c.center.x, 241.0);
        assert_eq!(c.center.width, 1440.0 - 241.0 - 301.0);
        assert_eq!(c.center.height, 900.0 - 40.0 - 26.0);
        // Too narrow: the inspector goes.
        assert!(chrome(800.0, 600.0, true).inspector.is_none());
        let p = pane_parts(c.center, false, true);
        assert_eq!(p.sheet.unwrap().height, 228.0);
        assert_eq!(p.body.height + 228.0, c.center.height);
    }

    #[test]
    fn tree_clicks_find_rows() {
        let tree = Rect {
            x: 0.0,
            y: 40.0,
            width: 240.0,
            height: 600.0,
        };
        let y0 = 40.0 + TREE_TOP;
        assert_eq!(
            tree_hit(
                tree,
                Point {
                    x: 50.0,
                    y: y0 + 5.0
                },
                0.0,
                3
            ),
            Some(0)
        );
        assert_eq!(
            tree_hit(
                tree,
                Point {
                    x: 50.0,
                    y: y0 + 65.0
                },
                0.0,
                3
            ),
            Some(2)
        );
        assert_eq!(
            tree_hit(
                tree,
                Point {
                    x: 50.0,
                    y: y0 + 95.0
                },
                0.0,
                3
            ),
            None
        );
        // In the 2 pt gap between rows.
        assert_eq!(
            tree_hit(
                tree,
                Point {
                    x: 50.0,
                    y: y0 + 29.0
                },
                0.0,
                3
            ),
            None
        );
        assert_eq!(
            tree_hit(
                tree,
                Point {
                    x: 50.0,
                    y: y0 + 5.0
                },
                30.0,
                3
            ),
            Some(1)
        );
    }

    #[test]
    fn grid_rows_and_reveal() {
        let area = Rect {
            x: 0.0,
            y: 0.0,
            width: 600.0,
            height: 228.0,
        };
        let g = Grid::new(area, true, 3, 100);
        assert_eq!(g.body.y, CAPTION_H + GRID_HEAD);
        let y = g.body.y + 2.5 * GRID_ROW;
        assert_eq!(g.row_at(Point { x: 10.0, y }, 0.0), Some(2));
        assert_eq!(g.row_at(Point { x: 10.0, y }, GRID_ROW), Some(3));
        assert_eq!(g.reveal(0, 50.0), 0.0);
        let far = g.reveal(50, 0.0);
        assert!((far - (51.0 * GRID_ROW - g.body.height)).abs() < 1e-9);
        assert_eq!(g.col_w, ((600.0 - GRID_NUM) / 3.0_f64).floor());
    }

    #[test]
    fn tabs_line_up() {
        let bar = Rect {
            x: 100.0,
            y: 0.0,
            width: 500.0,
            height: TAB_H,
        };
        let t = tab_rects(bar, &[60.0, 10.0]);
        assert_eq!(t[0].x, 100.0);
        assert_eq!(t[0].width, 88.0);
        assert_eq!(t[1].x, 188.0);
        assert_eq!(t[1].width, 72.0);
    }

    #[test]
    fn the_row_number_column_holds_the_largest_row_number() {
        assert_eq!(num_width(30), GRID_NUM);
        // 1 500 001 (the empty row after 1.5 million): seven digits and the padding.
        let w = num_width(1_500_000);
        assert!(w >= 7.0 * GRID_DIGIT + GRID_NUM_PAD, "{w}");
        assert!(num_width(99_998) < num_width(99_999));
        let g = Grid::new(
            Rect {
                x: 0.0,
                y: 0.0,
                width: 600.0,
                height: 400.0,
            },
            false,
            3,
            1_500_000,
        );
        assert_eq!(g.num_w, w);
        assert_eq!(g.col_w, ((600.0 - w) / 3.0_f64).floor());
    }
}
