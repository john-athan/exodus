//! Where the regions of the window are. Pure geometry: the drawing and the event handling
//! both ask here, so a click lands on what was drawn.

use exodus_scene::{Point, Rect};

pub const TITLE_H: f64 = 76.0;
pub const TREE_W: f64 = 254.0;
pub const SEARCH_H: f64 = 46.0;
pub const INSPECTOR_W: f64 = 296.0;
pub const SHEET_H: f64 = 235.0;
pub const TAB_H: f64 = 36.0;
pub const CAPTION_H: f64 = 32.0;

pub const TREE_TOP: f64 = 46.0;
pub const TREE_PAD: f64 = 5.0;
pub const TREE_INDENT: f64 = 12.0;
pub const SIDEBAR_BREAK: f64 = 950.;
pub const INSPECTOR_BREAK: f64 = 1180.;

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
pub const SHEET_BAR_H: f64 = 36.0;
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
    pub sidebar: Option<Rect>,
    pub drawer: Option<Drawer>,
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Drawer {
    Project,
    Inspector,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Panels {
    pub project: bool,
    pub inspector: bool,
    pub drawer: Option<Drawer>,
}

impl Chrome {
    /// Only the open drawer and its exposed toolbar accept pointer input.
    pub fn shielded(&self, pos: Point) -> bool {
        match self.drawer {
            Some(Drawer::Project) => self.sidebar.is_none_or(|a| !contains(a, pos)),
            Some(Drawer::Inspector) => {
                self.inspector.is_none_or(|a| !contains(a, pos)) && pos.y >= self.title.height
            }
            None => false,
        }
    }
}

pub fn chrome(width: f64, height: f64, panels: Panels) -> Chrome {
    let w = width.max(0.);
    let h = height.max(0.);
    let small = w < 560. || h < 540.;
    let top = (if small { 64. } else { TITLE_H }).min(h);
    let drawer = panels.drawer.filter(|d| match d {
        Drawer::Project => w < SIDEBAR_BREAK,
        Drawer::Inspector => w < INSPECTOR_BREAK,
    });
    let side_w = if drawer == Some(Drawer::Project) {
        (w - 36.).clamp(0., 300.)
    } else if panels.project && w >= SIDEBAR_BREAK {
        (w * TREE_W / 1440.).round().clamp(235., 278.)
    } else {
        0.
    };
    let iw = if drawer == Some(Drawer::Inspector) {
        (w - 36.).clamp(0., 326.)
    } else if panels.inspector && w >= INSPECTOR_BREAK {
        (w * INSPECTOR_W / 1440.).round().clamp(276., 326.)
    } else {
        0.
    };
    let x = if drawer == Some(Drawer::Project) {
        0.
    } else {
        side_w
    };
    let right = if drawer == Some(Drawer::Inspector) {
        w
    } else {
        w - iw
    };
    let sidebar = if side_w > 20. {
        let y = if crate::platform::INSET_WINDOW_BUTTONS {
            28.
        } else {
            10.
        };
        Some(Rect {
            x: 10.,
            y,
            width: side_w - 10.,
            height: (h - y - 10.).max(0.),
        })
    } else {
        None
    };
    let side = sidebar.unwrap_or(Rect {
        x: 0.,
        y: 0.,
        width: 0.,
        height: 0.,
    });
    let head = if h < 600. {
        58.
    } else if crate::platform::INSET_WINDOW_BUTTONS {
        54.
    } else {
        76.
    };
    let search = Rect {
        x: side.x,
        y: side.y + head,
        width: side.width,
        height: if h < 600. { 38. } else { SEARCH_H },
    };
    let foot = if h < 560. { 46. } else { 91. };
    let status = Rect {
        x: side.x + TREE_PAD,
        y: (side.y + side.height - foot).max(0.),
        width: (side.width - 2. * TREE_PAD).max(0.),
        height: if side.width > 0. { 36. } else { 0. },
    };
    let tree_y = search.y + search.height + 4.;
    let tree = Rect {
        x: side.x,
        y: tree_y,
        width: side.width,
        height: (status.y - tree_y - 4.).max(0.),
    };
    Chrome {
        title: Rect {
            x,
            y: 0.,
            width: (w - x).max(0.),
            height: top,
        },
        sidebar,
        drawer,
        tree,
        search,
        results: None,
        status,
        center: Rect {
            x,
            y: top,
            width: (right - x).max(0.),
            height: (h - top).max(0.),
        },
        inspector: (iw > 0.).then_some(Rect {
            x: w - iw,
            y: top,
            width: iw,
            height: (h - top).max(0.),
        }),
    }
}

pub fn contains(r: Rect, p: Point) -> bool {
    p.x >= r.x && p.x < r.x + r.width && p.y >= r.y && p.y < r.y + r.height
}

/// Overview stays available while a long project scrolls.
pub fn tree_header(tree: Rect) -> Rect {
    Rect {
        x: tree.x + TREE_PAD,
        y: tree.y + 4.,
        width: (tree.width - 2. * TREE_PAD).max(0.),
        height: 36.,
    }
}

/// The same variable-height rows are used for clicks, drawing, keyboard
/// navigation and automatic reveal. `row` is an index into the project tree.
pub struct TreeLayout {
    pub clip: Rect,
    pub items: Vec<(usize, Rect)>,
    pub max_scroll: f64,
    pub scroll: f64,
}
impl TreeLayout {
    pub fn new(
        tree: Rect,
        rows: impl IntoIterator<Item = (usize, crate::rows::Kind)>,
        scroll: f64,
    ) -> Self {
        use crate::rows::Kind;
        let clip = Rect {
            y: tree.y + TREE_TOP,
            height: (tree.height - TREE_TOP).max(0.),
            ..tree
        };
        let mut y = clip.y;
        let mut items = Vec::new();
        let mut last = None;
        for (row, kind) in rows {
            if matches!(last, Some(Kind::Graph)) && matches!(kind, Kind::Workbook | Kind::Matrix) {
                y += 12.;
            }
            let height = match kind {
                Kind::Folder => 38.,
                Kind::Graph => 64.,
                _ => 54.,
            };
            items.push((
                row,
                Rect {
                    x: tree.x + TREE_PAD,
                    y,
                    width: (tree.width - 2. * TREE_PAD).max(0.),
                    height,
                },
            ));
            y += height + 2.;
            last = Some(kind);
        }
        let max_scroll = (y + 6. - clip.y - clip.height).max(0.);
        let scroll = scroll.clamp(0., max_scroll);
        for (_, r) in &mut items {
            r.y -= scroll
        }
        Self {
            clip,
            items,
            max_scroll,
            scroll,
        }
    }
    pub fn hit(&self, p: Point) -> Option<usize> {
        if !contains(self.clip, p) {
            return None;
        }
        self.items
            .iter()
            .find(|(_, r)| contains(*r, p))
            .map(|(i, _)| *i)
    }
    pub fn get(&self, row: usize) -> Option<Rect> {
        self.items.iter().find(|(i, _)| *i == row).map(|(_, r)| *r)
    }
    pub fn reveal(&self, row: usize) -> f64 {
        let Some(r) = self.get(row) else {
            return self.scroll;
        };
        let d = if r.y < self.clip.y {
            r.y - self.clip.y
        } else {
            (r.y + r.height - self.clip.y - self.clip.height).max(0.)
        };
        (self.scroll + d).clamp(0., self.max_scroll)
    }
}

/// The glyph box of a tree row at `depth` (the root's contents are depth 0): a window's kind
/// letter, a folder's disclosure triangle.
pub fn tree_glyph(row: Rect, depth: usize) -> Rect {
    Rect {
        x: row.x + 8.0 + (depth as f64 * TREE_INDENT).min(69.),
        y: row.y + (row.height - 18.0) / 2.0,
        width: 18.0,
        height: 18.0,
    }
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
#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    pub caption: Option<Rect>,
    /// Width of the row-number column: [`GRID_NUM`], or wider for the largest row number.
    pub num_w: f64,
    pub head: Rect,
    pub body: Rect,
    /// The default width of a column.
    pub col_w: f64,
    /// The columns' left edges and the last one's right edge, when some have widths of their
    /// own (`colwidth.rs`).
    edges: Option<std::rc::Rc<[f64]>>,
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
            edges: None,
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

    /// The grid with these widths for its columns, in order.
    pub fn with_columns(mut self, widths: impl IntoIterator<Item = f64>) -> Grid {
        let mut at = 0.0;
        let edges: Vec<f64> = std::iter::once(0.0)
            .chain(widths.into_iter().map(|w| {
                at += w;
                at
            }))
            .collect();
        self.edges = Some(edges.into());
        self
    }

    /// Where column `c` starts, from the end of the row numbers, unscrolled.
    pub fn left(&self, c: usize) -> f64 {
        match &self.edges {
            Some(e) => e.get(c).or(e.last()).copied().unwrap_or(0.0),
            None => c as f64 * self.col_w,
        }
    }

    pub fn width(&self, c: usize) -> f64 {
        match &self.edges {
            Some(e) => e.get(c + 1).map_or(self.col_w, |r| r - e[c]),
            None => self.col_w,
        }
    }

    /// The column that holds `x`, counted from the end of the row numbers; past the last
    /// column a number not below the column count.
    pub fn index_at(&self, x: f64) -> usize {
        match &self.edges {
            Some(e) => e.partition_point(|&l| l <= x).saturating_sub(1),
            None => (x / self.col_w).floor().max(0.0) as usize,
        }
    }

    pub fn max_scroll(&self) -> (f64, f64) {
        (
            (self.num_w + self.left(self.cols) - self.body.width).max(0.0),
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
        let c = self.index_at(x + sx);
        (x + sx >= 0.0 && c < self.cols).then_some(c)
    }

    /// The column nearest to `p` sideways, even outside the grid (a drag past its edge).
    pub fn col_near(&self, p: Point, sx: f64) -> usize {
        let c = self.index_at(p.x - self.body.x - self.num_w + sx);
        c.min(self.cols.saturating_sub(1))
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
            x: self.body.x + self.num_w + self.left(col) - sx,
            y: self.body.y + row as f64 * GRID_ROW - sy,
            width: self.width(col),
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
        let left = self.left(col);
        let right = left + self.width(col);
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
    /// Each parameter has a second row: lower bound, upper bound, sharing.
    pub bounds: bool,
    /// The layer has several plots: buttons to fit them all.
    pub many: bool,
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
    /// The "from" and "to" fields of the fitted x range.
    pub x_range: [Rect; 2],
    pub params: Vec<ParamRow>,
    /// Lower bound, upper bound and sharing of each parameter, when shown.
    pub bounds: Vec<[Rect; 3]>,
    /// Bounds, confidence band, prediction band.
    pub toggles: [Rect; 3],
    pub note: Option<Rect>,
    /// Reduced chi-square, adjusted R-squared, AIC, BIC.
    pub stats: Option<[Rect; 4]>,
    pub conventions: Option<Rect>,
    /// The line naming the data.
    pub range: Rect,
    pub buttons: Vec<Rect>,
    /// "Fit all plots" and "Global fit".
    pub scope: Option<[Rect; 2]>,
    pub bottom: f64,
}

pub const CHIP_H: f64 = 26.0;
/// Chips of the card: the built-in models, Custom, then the list of further functions.
pub const CHIPS: usize = 10;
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
    y += 28.0 + 8.0;
    // "x from [field] to [field]".
    let fw = ((w - 84.0) / 2.0).floor();
    let x_range = [56.0, 56.0 + fw + 28.0].map(|dx| Rect {
        x: x + dx,
        y,
        width: fw,
        height: PARAM_H,
    });
    y += PARAM_H + 10.0;
    let step = if shape.bounds { 2.0 * PARAM_H } else { PARAM_H };
    let params = (0..shape.params)
        .map(|k| {
            let row = Rect {
                x,
                y: y + k as f64 * step,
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
    let bounds = (0..if shape.bounds { shape.params } else { 0 })
        .map(|k| {
            let bw = ((w - 56.0 - 8.0 - 48.0) / 2.0).floor();
            let at = y + k as f64 * step + PARAM_H;
            [(56.0, bw), (56.0 + bw + 4.0, bw), (w - 48.0, 48.0)].map(|(dx, width)| Rect {
                x: x + dx,
                y: at,
                width,
                height: PARAM_H - 2.0,
            })
        })
        .collect();
    y += shape.params as f64 * step;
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
        let s = [0, 1, 2, 3].map(|k| Rect {
            x: x + (k % 2) as f64 * (w - half),
            y: y + (k / 2) as f64 * 52.0,
            width: half,
            height: 46.0,
        });
        y += 2.0 * 52.0 + 4.0;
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
    let tw = ((w - 12.0) / 3.0).floor();
    let toggles = [0, 1, 2].map(|k| Rect {
        x: x + k as f64 * (tw + 6.0),
        y,
        width: if k == 2 { w - 2.0 * (tw + 6.0) } else { tw },
        height: PARAM_H,
    });
    y += PARAM_H + 8.0;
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
    let scope = shape.many.then(|| {
        y += 8.0;
        let half = ((w - 8.0) / 2.0).floor();
        let r = [0.0, w - half].map(|dx| Rect {
            x: x + dx,
            y,
            width: half,
            height: 28.0,
        });
        y += 28.0;
        r
    });
    FitCard {
        top,
        chips,
        order,
        weights,
        formula,
        formula_note,
        x_range,
        params,
        bounds,
        toggles,
        note,
        stats,
        conventions,
        range,
        buttons,
        scope,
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
            bounds: true,
            many: true,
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
        let scope = c.scope.unwrap();
        assert!(scope[0].y >= c.buttons[0].y + 28.0 && scope[1].x > scope[0].x + scope[0].width);
        assert_eq!(c.bottom, scope[0].y + 28.0);
        assert!(c.x_range[0].y >= c.weights.y + c.weights.height);
        assert!(c.params[0].row.y >= c.x_range[0].y + c.x_range[0].height);
        assert!(c.bounds[0][0].y >= c.params[0].row.y + c.params[0].row.height);
        assert!(c.params[1].row.y >= c.bounds[0][0].y + c.bounds[0][0].height);
        assert!(c.toggles[0].y >= c.conventions.unwrap().y + c.conventions.unwrap().height);
        assert!(c.range.y >= c.toggles[0].y + c.toggles[0].height);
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
    fn workspace_insets_and_drawers_leave_room_for_the_page() {
        let panels = Panels {
            project: true,
            inspector: true,
            drawer: None,
        };
        let c = chrome(1440., 900., panels);
        assert_eq!(c.tree.width, 244.);
        assert_eq!(c.inspector.unwrap().width, 296.);
        assert_eq!(
            (c.center.x, c.center.width, c.center.height),
            (254., 890., 824.)
        );
        let compact = chrome(800., 600., panels);
        assert!(compact.sidebar.is_none() && compact.inspector.is_none());
        let drawer = chrome(
            800.,
            600.,
            Panels {
                drawer: Some(Drawer::Inspector),
                ..panels
            },
        );
        assert!(drawer.inspector.is_some());
        assert_eq!(compact.center, drawer.center);
        let p = pane_parts(c.center, false, true);
        assert_eq!(p.sheet.unwrap().height, SHEET_H);
        assert_eq!(p.body.height + SHEET_H, c.center.height);
    }

    #[test]
    fn tree_clicks_match_mixed_rows_and_scroll() {
        use crate::rows::Kind::*;
        let area = Rect {
            x: 10.,
            y: 100.,
            width: 235.,
            height: 170.,
        };
        let rows = [(4, Folder), (7, Graph), (8, Workbook)];
        let t = TreeLayout::new(area, rows, 0.);
        let hit = |dy| Point {
            x: 50.,
            y: area.y + TREE_TOP + dy,
        };
        assert_eq!(t.hit(hit(6.)), Some(4));
        assert_eq!(t.hit(hit(39.)), None);
        assert_eq!(t.hit(hit(43.)), Some(7));
        assert_eq!(t.hit(hit(133.)), None);
        let t = TreeLayout::new(area, rows, t.reveal(8));
        assert_eq!(t.hit(hit(91.)), Some(8));
        assert_eq!(t.hit(hit(-2.)), None);
        assert!(t.scroll > 0.);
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
