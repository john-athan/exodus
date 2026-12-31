//! A graph from worksheet columns: which column plays which part, the graph Origin's default
//! template makes of them, its name, and the step that adds it to the project and takes it
//! away again. Pure: no drawing, no window; `plotstrip.rs` joins it to the window.
//!
//! Defaults and where they come from (`docs/companion-graphs.md` lists the evidence):
//! - Page 771.84 x 590.76 pt with the layer frame at 138.12, 68.52, 526.32 x 424.08: the page
//!   and frame of 788 and 116 corpus graphs, the most common by far.
//! - Colours: Origin's default colour list as the corpus stores it in 26 layers of 12 plots
//!   (`515151 F14040 1A6FDF ...`). Symbols step square, circle, up, down, diamond, left, right,
//!   the order of their counts in the corpus.
//! - Line width 0.5, symbol size 9, axis titles 22, tick labels 18, one minor tick, ticks out,
//!   the opposite axes hidden: the most common values of corpus layers.
//! - Axis ranges: the data's extent widened by 8 % on each side, rounded outward to half a
//!   major step, the step chosen for about six ticks over the data (Origin's rescale; from the
//!   data alone it gives the stored range of 503 of 3050 corpus axes, more than any other rule
//!   tried).

use exodus_model::{
    Axis, AxisLine, AxisSide, Categories, Column, ColumnData, ColumnRef, Designation, Folder,
    Graph, Layer, MatrixBook, Plot, PlotKind, PlotStyle, Project, Rect, Rgba, Scale, Symbol,
    TextLabel, TickDir, Window, WindowId, Workbook, is_missing,
};
use std::ops::Range;

/// The plot types the strip offers, in its order.
pub const KINDS: [PlotKind; 7] = [
    PlotKind::Line,
    PlotKind::Scatter,
    PlotKind::LineSymbol,
    PlotKind::Column,
    PlotKind::Bar,
    PlotKind::Box,
    PlotKind::ColorMap,
];

pub fn kind_title(k: PlotKind) -> &'static str {
    match k {
        PlotKind::Line => "Line",
        PlotKind::Scatter => "Scatter",
        PlotKind::LineSymbol => "Line + Symbol",
        PlotKind::Column => "Column",
        PlotKind::Bar => "Bar",
        PlotKind::Area => "Area",
        PlotKind::Box => "Box",
        PlotKind::StackedColumn => "Stacked Column",
        PlotKind::ColorMap => "Heatmap",
        PlotKind::StackedArea => "Stacked Area",
    }
}

/// Origin's default colour list, in the order plots take it.
pub const COLORS: [Rgba; 12] = [
    Rgba(0x51, 0x51, 0x51, 255),
    Rgba(0xF1, 0x40, 0x40, 255),
    Rgba(0x1A, 0x6F, 0xDF, 255),
    Rgba(0x37, 0xAD, 0x6B, 255),
    Rgba(0xB1, 0x77, 0xDE, 255),
    Rgba(0xCC, 0x99, 0x00, 255),
    Rgba(0x00, 0xCB, 0xCC, 255),
    Rgba(0x7D, 0x4E, 0x4E, 255),
    Rgba(0x8E, 0x8E, 0x00, 255),
    Rgba(0xFB, 0x65, 0x01, 255),
    Rgba(0x66, 0x99, 0xCC, 255),
    Rgba(0x6F, 0xB8, 0x02, 255),
];

/// The symbols plots with symbols take in turn.
pub const SYMBOLS: [Symbol; 7] = [
    Symbol::Square,
    Symbol::Circle,
    Symbol::TriangleUp,
    Symbol::TriangleDown,
    Symbol::Diamond,
    Symbol::TriangleLeft,
    Symbol::TriangleRight,
];

pub const PAGE: (f64, f64) = (771.84, 590.76);
pub const FRAME: Rect = Rect {
    x: 138.12,
    y: 68.52,
    width: 526.32,
    height: 424.08,
};
const TITLE_SIZE: f64 = 22.0;
const LABEL_SIZE: f64 = 18.0;
const LINE_WIDTH: f64 = 0.5;
const SYMBOL_SIZE: f64 = 9.0;
/// Origin widens the data's extent by this share on each side before it rounds.
const MARGIN: f64 = 0.08;

/// Where a curve's x values come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum XRole {
    /// A numeric (or text and numeric) column, by its index in the sheet.
    Column(usize),
    /// A text column: the curve runs over the row numbers, the texts name the ticks.
    Categories(usize),
    /// No X column: the row numbers 1, 2, 3, ...
    Index,
}

/// One curve: a Y column, its x, and the error columns that belong to it (indices in the
/// sheet).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Curve {
    pub y: usize,
    pub x: XRole,
    pub y_error: Option<usize>,
    pub x_error: Option<usize>,
}

/// What a selection of columns plots, and what of it is left out, in words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub curves: Vec<Curve>,
    pub notes: Vec<String>,
}

fn tag(d: Designation) -> &'static str {
    match d {
        Designation::X => "X",
        Designation::Y => "Y",
        Designation::Z => "Z",
        Designation::XError => "X error",
        Designation::YError => "Y error",
        Designation::Label => "Label",
        Designation::Disregard => "Disregard",
    }
}

fn is_text(c: &Column) -> bool {
    matches!(c.data, ColumnData::Text(_))
}

/// `B (Y error)`: a column as notes name it.
fn called(c: &Column) -> String {
    format!("{} ({})", c.name, tag(c.designation))
}

/// The roles of the columns `selected` of a sheet, by Origin's rules:
/// - every Y column is a curve;
/// - its x is the selected X column nearest on its left, else the sheet's X column nearest on
///   its left, else the row numbers; a text X column names the ticks instead;
/// - a Y error (X error) column gives the error bars of the curve of the Y column nearest on
///   its left among the selected, if that Y has none yet;
/// - Label, Disregard and Z columns, text Y columns and error columns without a Y are left out,
///   each with a note.
pub fn plan(columns: &[Column], selected: Range<usize>) -> Result<Plan, String> {
    let sel = selected.start.min(columns.len())..selected.end.min(columns.len());
    if sel.is_empty() {
        return Err("Select the columns to plot first (click a column header)".into());
    }
    let mut curves: Vec<Curve> = Vec::new();
    let mut notes = Vec::new();
    // The curve the next error column belongs to, and the X column in force.
    let mut last_y: Option<usize> = None;
    let mut cur_x: Option<usize> = None;
    let x_role = |c: usize| {
        if is_text(&columns[c]) {
            XRole::Categories(c)
        } else {
            XRole::Column(c)
        }
    };
    for c in sel.clone() {
        let col = &columns[c];
        match col.designation {
            Designation::X => {
                cur_x = Some(c);
                last_y = None;
            }
            Designation::Y => {
                if is_text(col) {
                    notes.push(format!("{} holds text only: left out", called(col)));
                    last_y = None;
                    continue;
                }
                let x = cur_x
                    .or_else(|| {
                        (0..c)
                            .rev()
                            .find(|&k| columns[k].designation == Designation::X)
                    })
                    .map_or(XRole::Index, x_role);
                curves.push(Curve {
                    y: c,
                    x,
                    y_error: None,
                    x_error: None,
                });
                last_y = Some(curves.len() - 1);
            }
            Designation::YError | Designation::XError => {
                let y_err = col.designation == Designation::YError;
                if is_text(col) {
                    notes.push(format!("{} holds text: no error bars from it", called(col)));
                    continue;
                }
                let slot = last_y.map(|k| {
                    let cv = &mut curves[k];
                    if y_err {
                        &mut cv.y_error
                    } else {
                        &mut cv.x_error
                    }
                });
                match slot {
                    Some(s) if s.is_none() => *s = Some(c),
                    Some(_) => notes.push(format!(
                        "{}: the Y on its left has its error bars already: left out",
                        called(col)
                    )),
                    None => notes.push(format!(
                        "{} has no selected Y on its left: left out",
                        called(col)
                    )),
                }
            }
            Designation::Label | Designation::Disregard => {
                notes.push(format!("{} is not plotted", called(col)));
            }
            Designation::Z => {
                notes.push(format!("{} is not plotted: no 3D plots yet", called(col)));
            }
        }
    }
    if curves.is_empty() {
        let mut why =
            "No Y column among the selected: set one as Y (right-click its header)".to_string();
        if let Some(n) = notes.first() {
            why.push_str(&format!("; {n}"));
        }
        return Err(why);
    }
    Ok(Plan { curves, notes })
}

/// What a plot type leaves out of a plan, in words.
pub fn kind_notes(plan: &Plan, kind: PlotKind) -> Vec<String> {
    let mut out = Vec::new();
    if kind == PlotKind::Box {
        if plan.curves.iter().any(|c| c.x != XRole::Index) {
            out.push("a box chart takes no X: one box per Y column".to_string());
        }
        if plan
            .curves
            .iter()
            .any(|c| c.y_error.is_some() || c.x_error.is_some())
        {
            out.push("a box chart draws no error bars".to_string());
        }
    }
    out
}

/// A column's title for an axis: its long name (else its short name) and its units in
/// brackets: `Wavelength (nm)`.
pub fn title(c: &Column) -> String {
    let name = if c.long_name.trim().is_empty() {
        c.name.trim()
    } else {
        c.long_name.trim()
    };
    if c.units.trim().is_empty() {
        name.to_string()
    } else {
        format!("{name} ({})", c.units.trim())
    }
}

fn names_in(f: &Folder, out: &mut Vec<String>) {
    for w in &f.windows {
        out.push(
            match w {
                Window::Workbook(b) => &b.name,
                Window::Matrix(m) => &m.name,
                Window::Graph(g) => &g.name,
                Window::Note(n) => &n.name,
            }
            .to_ascii_lowercase(),
        );
    }
    for s in &f.folders {
        names_in(s, out);
    }
}

/// `Graph<n>` with the smallest `n` from 1 that no window of the project is called (Origin's
/// names ignore case).
pub fn unique_name(project: &Project) -> String {
    let mut taken = Vec::new();
    names_in(&project.root, &mut taken);
    taken.sort_unstable();
    (1..)
        .map(|n| format!("Graph{n}"))
        .find(|n| taken.binary_search(&n.to_ascii_lowercase()).is_err())
        .expect("an unused name exists")
}

/// `n` graph names no window of the project has, in order.
pub fn unique_names(project: &Project, n: usize) -> Vec<String> {
    let mut taken = Vec::new();
    names_in(&project.root, &mut taken);
    taken.sort_unstable();
    (1..)
        .map(|n| format!("Graph{n}"))
        .filter(|n| taken.binary_search(&n.to_ascii_lowercase()).is_err())
        .take(n)
        .collect()
}

/// Clears float noise: the value with 12 significant digits (`0.15000000000000002` is `0.15`).
fn clean(v: f64) -> f64 {
    format!("{v:.11e}").parse().unwrap_or(v)
}

/// A major step for `lo..hi` from the plot crate's tick rules (1, 2 or 5 times a power of ten,
/// about six ticks).
pub(crate) fn step_for(lo: f64, hi: f64) -> Option<f64> {
    let t = exodus_plot::ticks(Scale::Linear, lo, hi, None, 0, 6).ok()?;
    let m = &t.majors;
    if m.len() < 2 {
        return None;
    }
    let s = clean(m[1].value - m[0].value);
    (s > 0.0 && s.is_finite()).then_some(s)
}

/// The axis range Origin's rescale gives data from `lo` to `hi`: widened by 8 % on each side,
/// then rounded outward to half the major step of the data. `zero`: the range stands on 0 when the data do
/// not cross it (columns and bars grow from 0).
pub fn auto_range(lo: f64, hi: f64, zero: bool) -> (f64, f64) {
    if !(lo.is_finite() && hi.is_finite()) || lo > hi {
        return (0.0, 1.0);
    }
    let (mut lo, mut hi) = (lo, hi);
    if zero {
        lo = lo.min(0.0);
        hi = hi.max(0.0);
    }
    if lo == hi {
        let d = if lo == 0.0 { 1.0 } else { lo.abs() * 0.1 };
        lo -= d;
        hi += d;
    }
    let r = hi - lo;
    let (a, b) = (lo - MARGIN * r, hi + MARGIN * r);
    let Some(step) = step_for(lo, hi) else {
        return (a, b);
    };
    let u = step / 2.0;
    let mut from = clean((a / u).floor() * u);
    let mut to = clean((b / u).ceil() * u);
    if zero && lo == 0.0 {
        from = 0.0;
    }
    if zero && hi == 0.0 {
        to = 0.0;
    }
    (from, to)
}

/// The data a graph is made from: a sheet and the names its columns are found by.
pub struct Source<'a> {
    pub book: &'a str,
    pub book_id: WindowId,
    pub sheet: &'a str,
    pub columns: &'a [Column],
}

impl Source<'_> {
    pub(crate) fn colref(&self, c: usize) -> ColumnRef {
        ColumnRef {
            book: self.book.to_string(),
            book_id: self.book_id,
            sheet: self.sheet.to_string(),
            column: self.columns[c].name.clone(),
        }
    }

    /// The column's numbers; text cells, empty cells and missing values as `None`.
    fn values(&self, c: usize) -> Vec<Option<f64>> {
        let ok = |v: f64| (!is_missing(v) && v.is_finite()).then_some(v);
        match &self.columns[c].data {
            ColumnData::Numeric(v) => v.iter().map(|&v| ok(v)).collect(),
            ColumnData::Text(t) => vec![None; t.len()],
            ColumnData::Mixed(cells) => cells
                .iter()
                .map(|c| match c {
                    exodus_model::Cell::Number(v) => ok(*v),
                    _ => None,
                })
                .collect(),
        }
    }

    fn len(&self, c: usize) -> usize {
        match &self.columns[c].data {
            ColumnData::Numeric(v) => v.len(),
            ColumnData::Text(v) => v.len(),
            ColumnData::Mixed(v) => v.len(),
        }
    }
}

/// The smallest and largest of the values seen.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Extent(f64, f64);

impl Extent {
    const EMPTY: Extent = Extent(f64::INFINITY, f64::NEG_INFINITY);

    fn add(&mut self, v: f64) {
        if v.is_finite() {
            self.0 = self.0.min(v);
            self.1 = self.1.max(v);
        }
    }

    fn range(self, zero: bool) -> (f64, f64) {
        if self.0 > self.1 {
            return auto_range(0.0, 1.0, false);
        }
        auto_range(self.0, self.1, zero)
    }
}

fn style(kind: PlotKind, i: usize) -> PlotStyle {
    let symbols = matches!(kind, PlotKind::Scatter | PlotKind::LineSymbol);
    PlotStyle {
        by_column: None,
        right_y: false,
        labels: None,
        color: COLORS[i % COLORS.len()],
        line_width: LINE_WIDTH,
        symbol: if symbols {
            SYMBOLS[i % SYMBOLS.len()]
        } else {
            Symbol::None
        },
        symbol_size: SYMBOL_SIZE,
        symbol_hollow: false,
        dash: Vec::new(),
        connect: exodus_model::Connect::Straight,
        fill: None,
        symbol_color: None,
        symbol_fill: None,
        symbol_edge: None,
        error_bar: None,
        box_form: Default::default(),
        box_quartiles: Default::default(),
        box_mean: false,
        box_join: false,
        points: Vec::new(),
        color_map: None,
        gradient: None,
        hatch: None,
        area: None,
        percent: false,
        drop_lines: None,
        column_width: None,
    }
}

pub(crate) fn axis(from_to: (f64, f64), title: String) -> Axis {
    Axis {
        from: from_to.0,
        to: from_to.1,
        minor_count: 1,
        title,
        title_size: TITLE_SIZE,
        label_size: LABEL_SIZE,
        line: AxisLine {
            shown: true,
            major: TickDir::Out,
            minor: TickDir::Out,
        },
        opposite: AxisLine {
            shown: false,
            major: TickDir::In,
            minor: TickDir::In,
        },
        ..Axis::default()
    }
}

/// The graph `name` of `kind` that the plan makes from `src`, as Origin's default template
/// would: one layer, a plot per curve, axes scaled to the data, titles from the columns, a
/// legend naming the plots by their columns (comments, else long name, else short name).
pub fn build(src: &Source, plan: &Plan, kind: PlotKind, name: &str) -> Graph {
    let is_box = kind == PlotKind::Box;
    let swap = kind == PlotKind::Bar;
    let zero = exodus_model::plotkind::draws_fill(kind);
    let mut xs = Extent::EMPTY;
    let mut ys = Extent::EMPTY;
    let mut plots = Vec::new();
    for (i, c) in plan.curves.iter().enumerate() {
        let yv = src.values(c.y);
        let xv: Vec<Option<f64>> = match c.x {
            XRole::Column(x) if !is_box => src.values(x),
            XRole::Index if !is_box => {
                let y = &src.columns[c.y];
                (0..src.len(c.y)).map(|k| Some(y.row_x(k))).collect()
            }
            _ => (1..=src.len(c.y)).map(|k| Some(k as f64)).collect(),
        };
        let ye = c.y_error.filter(|_| !is_box).map(|e| src.values(e));
        let xe = c.x_error.filter(|_| !is_box).map(|e| src.values(e));
        for (k, y) in yv.iter().enumerate() {
            let (Some(y), Some(Some(x))) = (*y, xv.get(k)) else {
                continue;
            };
            let x = if is_box { (i + 1) as f64 } else { *x };
            let dy = ye.as_ref().and_then(|e| e.get(k).copied().flatten());
            let dx = xe.as_ref().and_then(|e| e.get(k).copied().flatten());
            for d in [0.0, dy.unwrap_or(0.0)] {
                ys.add(y - d);
                ys.add(y + d);
            }
            for d in [0.0, dx.unwrap_or(0.0)] {
                xs.add(x - d);
                xs.add(x + d);
            }
        }
        plots.push(Plot {
            skipped: Vec::new(),
            heat: None,
            name: format!("{}_{}", src.book, src.columns[c.y].name),
            kind,
            x: match c.x {
                XRole::Column(x) if !is_box => Some(src.colref(x)),
                _ => None,
            },
            y: src.colref(c.y),
            y_error: c.y_error.filter(|_| !is_box).map(|e| src.colref(e)),
            x_error: c.x_error.filter(|_| !is_box).map(|e| src.colref(e)),
            y_offset: 0.0,
            x_offset: 0.0,
            y_factor: None,
            x_sampling: None,
            style: style(kind, i),
            rows: None,
            function: None,
            cells: None,
        });
    }
    let first = &plan.curves[0];
    let x_title = match first.x {
        _ if is_box => String::new(),
        XRole::Column(c) | XRole::Categories(c) => title(&src.columns[c]),
        XRole::Index if src.columns[first.y].sampling.is_some() => "X".to_string(),
        XRole::Index => "Row".to_string(),
    };
    let y_title = title(&src.columns[first.y]);
    let categories = match first.x {
        XRole::Categories(c) if !is_box => Some(Categories::Column(src.colref(c))),
        _ => None,
    };
    let (mut x_axis, mut y_axis) = if is_box {
        let n = plan.curves.len() as f64;
        let mut x = axis((0.5, n + 0.5), x_title);
        x.major_step = Some(1.0);
        x.minor_count = 0;
        (x, axis(ys.range(false), y_title))
    } else if swap {
        // A bar runs its x values up the layer's y axis and its y values along its x axis.
        (
            axis(ys.range(true), y_title),
            axis(xs.range(false), x_title),
        )
    } else {
        (
            axis(xs.range(false), x_title),
            axis(ys.range(zero), y_title),
        )
    };
    // The y axis stands on the left, as every Origin file the reader opens says.
    y_axis.side = AxisSide::Left;
    if let Some(cat) = categories {
        let target = if swap { &mut y_axis } else { &mut x_axis };
        target.categories = Some(cat);
        target.major_step = Some(1.0);
        target.minor_count = 0;
    }
    let legend = (!is_box).then(|| TextLabel {
        text: (1..=plots.len())
            .map(|k| format!("\\l({k}) %({k})"))
            .collect::<Vec<_>>()
            .join("\r\n"),
        x: 0.8,
        y: 0.03,
        size: 16.0,
        rotation: 0.0,
        color: Rgba(0, 0, 0, 255),
        font: None,
        frame: None,
        sample_length: 0.0,
        sample_width: 0.0,
    });
    Graph {
        // The id is given when the graph joins the project.
        id: WindowId::NONE,
        name: name.to_string(),
        label: String::new(),
        width: PAGE.0,
        height: PAGE.1,
        layers: vec![Layer {
            frame: FRAME,
            x: x_axis,
            y: y_axis,
            plots,
            texts: Vec::new(),
            legend,
            ..Layer::default()
        }],
        layout: None,
    }
}

/// One undoable step: `books` (a result of `analysisview.rs`) and `graph` added to the folder
/// at `folder` (indices from the root) as its windows from `index` on, or, undone, taken out
/// again.
#[derive(Clone, Debug, PartialEq)]
pub struct GraphChange {
    pub folder: Vec<usize>,
    pub index: usize,
    pub books: Vec<Workbook>,
    /// The graphs, after the books.
    pub graphs: Vec<Graph>,
    /// Matrix windows made in Exodus (`imagepanel.rs`), in place of books and graphs.
    pub matrices: Vec<MatrixBook>,
    /// New positions for the pixels of a matrix made here, in place of added windows.
    pub rescale: Option<Rescale>,
}

/// The positions of the first and last column, and of the first and last row, of one sheet of a
/// matrix, before and after.
#[derive(Clone, Debug, PartialEq)]
pub struct Rescale {
    pub matrix: String,
    pub sheet: usize,
    pub before: Positions,
    pub after: Positions,
}

pub type Positions = ((f64, f64), (f64, f64));

fn folder_mut<'a>(project: &'a mut Project, path: &[usize]) -> Option<&'a mut Folder> {
    let mut f = &mut project.root;
    for &i in path {
        f = f.folders.get_mut(i)?;
    }
    Some(f)
}

impl Rescale {
    fn apply(&self, root: &mut Folder, forward: bool) -> Result<(), String> {
        fn find<'a>(f: &'a mut Folder, name: &str) -> Option<&'a mut MatrixBook> {
            for w in &mut f.windows {
                if let Window::Matrix(m) = w
                    && m.name == name
                {
                    return Some(m);
                }
            }
            f.folders.iter_mut().find_map(|s| find(s, name))
        }
        let sheet = find(root, &self.matrix)
            .and_then(|m| m.sheets.get_mut(self.sheet))
            .ok_or_else(|| format!("{} is not there", self.matrix))?;
        (sheet.x, sheet.y) = if forward { self.after } else { self.before };
        Ok(())
    }
}

impl GraphChange {
    /// The windows the step adds, in order.
    fn windows(&self) -> Vec<Window> {
        let books = self.books.iter().cloned().map(Window::Workbook);
        books
            .chain(self.matrices.iter().cloned().map(Window::Matrix))
            .chain(self.graphs.iter().cloned().map(Window::Graph))
            .collect()
    }

    /// Adds the windows (`forward`) or removes them. A removal checks that the windows at
    /// their places are these, so a step out of order fails loudly instead of removing another
    /// window.
    pub fn apply(&self, project: &mut Project, forward: bool) -> Result<(), String> {
        if let Some(r) = &self.rescale {
            return r.apply(&mut project.root, forward);
        }
        let windows = self.windows();
        let name = windows.first().map_or("", Window::name).to_string();
        let Some(f) = folder_mut(project, &self.folder) else {
            return Err(format!("the folder of {name} is gone"));
        };
        if forward {
            if self.index > f.windows.len() {
                return Err(format!("the place of {name} is past its folder's end"));
            }
            f.windows.splice(self.index..self.index, windows);
            return Ok(());
        }
        // By kind and name: a save gives a new workbook the id the file gave it.
        let there = windows.iter().enumerate().all(|(k, w)| {
            f.windows.get(self.index + k).is_some_and(|have| {
                std::mem::discriminant(have) == std::mem::discriminant(w) && have.name() == w.name()
            })
        });
        if !there {
            return Err(format!("{name} is not where it was added"));
        }
        f.windows.drain(self.index..self.index + windows.len());
        Ok(())
    }

    /// Where a tree row's path (`window`: of a window, else of a folder) lands after the step:
    /// the windows after the added ones in their folder move along; a removed window's own
    /// row has no place.
    pub fn moved_path(&self, path: &[usize], window: bool, forward: bool) -> Option<Vec<usize>> {
        let Some((&last, dir)) = path.split_last() else {
            return Some(path.to_vec());
        };
        if !window || dir != self.folder.as_slice() || last < self.index {
            return Some(path.to_vec());
        }
        let n = self.books.len() + self.graphs.len();
        let mut p = path.to_vec();
        if forward {
            p[dir.len()] = last + n;
        } else if last < self.index + n {
            return None;
        } else {
            p[dir.len()] = last - n;
        }
        Some(p)
    }

    /// The tree path of the first graph's row, or of the first workbook's when there is none.
    pub fn path(&self) -> Vec<usize> {
        let mut p = self.folder.clone();
        p.push(
            self.index
                + if self.graphs.is_empty() {
                    0
                } else {
                    self.books.len()
                },
        );
        p
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_model::{Cell, Workbook, Worksheet};

    fn col(name: &str, d: Designation, data: ColumnData) -> Column {
        Column {
            name: name.into(),
            designation: d,
            data,
            ..Column::default()
        }
    }

    fn num(name: &str, d: Designation, v: &[f64]) -> Column {
        col(name, d, ColumnData::Numeric(v.to_vec()))
    }

    fn ys(p: &Plan) -> Vec<usize> {
        p.curves.iter().map(|c| c.y).collect()
    }

    #[test]
    fn x_y_and_error_columns_take_origins_roles() {
        use Designation::*;
        let cols = vec![
            num("A", X, &[1.0]),
            num("B", Y, &[1.0]),
            num("C", YError, &[1.0]),
            num("D", Y, &[1.0]),
            num("E", XError, &[1.0]),
            num("F", YError, &[1.0]),
        ];
        let p = plan(&cols, 0..6).unwrap();
        assert_eq!(
            p.curves,
            vec![
                Curve {
                    y: 1,
                    x: XRole::Column(0),
                    y_error: Some(2),
                    x_error: None
                },
                Curve {
                    y: 3,
                    x: XRole::Column(0),
                    y_error: Some(5),
                    x_error: Some(4)
                },
            ]
        );
        assert!(p.notes.is_empty());
    }

    #[test]
    fn without_a_selected_x_the_sheets_x_on_the_left_is_taken() {
        use Designation::*;
        let cols = vec![
            num("A", X, &[1.0]),
            num("B", Y, &[1.0]),
            num("C", X, &[1.0]),
            num("D", Y, &[1.0]),
            num("E", Y, &[1.0]),
        ];
        let p = plan(&cols, 3..5).unwrap();
        assert_eq!(p.curves[0].x, XRole::Column(2));
        assert_eq!(p.curves[1].x, XRole::Column(2));
        let p = plan(&cols, 1..2).unwrap();
        assert_eq!(p.curves[0].x, XRole::Column(0));
        // XYXY: each Y with the X on its left.
        let p = plan(&cols, 0..4).unwrap();
        assert_eq!(
            p.curves.iter().map(|c| c.x).collect::<Vec<_>>(),
            [XRole::Column(0), XRole::Column(2)]
        );
    }

    #[test]
    fn no_x_anywhere_plots_over_row_numbers() {
        use Designation::*;
        let cols = vec![num("A", Y, &[1.0]), num("B", Y, &[1.0])];
        let p = plan(&cols, 0..2).unwrap();
        assert!(p.curves.iter().all(|c| c.x == XRole::Index));
        assert_eq!(ys(&p), [0, 1]);
    }

    #[test]
    fn a_text_x_names_the_ticks() {
        use Designation::*;
        let cols = vec![
            col("A", X, ColumnData::Text(vec!["a".into(), "b".into()])),
            num("B", Y, &[1.0, 2.0]),
        ];
        assert_eq!(plan(&cols, 0..2).unwrap().curves[0].x, XRole::Categories(0));
    }

    #[test]
    fn what_is_left_out_is_said() {
        use Designation::*;
        let cols = vec![
            num("A", YError, &[1.0]),
            num("B", Label, &[1.0]),
            num("C", Y, &[1.0]),
            col("D", Y, ColumnData::Text(vec!["x".into()])),
            num("E", Disregard, &[1.0]),
            num("F", Z, &[1.0]),
            num("G", Y, &[1.0]),
            num("H", YError, &[1.0]),
            num("I", YError, &[1.0]),
        ];
        let p = plan(&cols, 0..9).unwrap();
        assert_eq!(ys(&p), [2, 6]);
        assert_eq!(p.curves[1].y_error, Some(7));
        assert_eq!(
            p.notes,
            [
                "A (Y error) has no selected Y on its left: left out",
                "B (Label) is not plotted",
                "D (Y) holds text only: left out",
                "E (Disregard) is not plotted",
                "F (Z) is not plotted: no 3D plots yet",
                "I (Y error): the Y on its left has its error bars already: left out",
            ]
        );
    }

    #[test]
    fn a_selection_without_a_y_is_refused() {
        use Designation::*;
        let cols = vec![num("A", X, &[1.0]), num("B", Label, &[1.0])];
        let e = plan(&cols, 0..2).unwrap_err();
        assert!(e.starts_with("No Y column"), "{e}");
        assert!(e.contains("B (Label) is not plotted"), "{e}");
        assert!(plan(&cols, 5..9).is_err());
    }

    #[test]
    fn titles_join_long_name_and_units() {
        let mut c = num("A", Designation::X, &[]);
        assert_eq!(title(&c), "A");
        c.long_name = "Wavelength".into();
        assert_eq!(title(&c), "Wavelength");
        c.units = "nm".into();
        assert_eq!(title(&c), "Wavelength (nm)");
    }

    fn project_named(names: &[&str]) -> Project {
        let g = |n: &str| {
            Window::Graph(Graph {
                name: n.into(),
                ..Graph::default()
            })
        };
        Project {
            root: Folder {
                windows: names.iter().map(|n| g(n)).collect(),
                folders: vec![Folder {
                    name: "Sub".into(),
                    windows: vec![Window::Workbook(Workbook {
                        name: "graph2".into(),
                        ..Workbook::default()
                    })],
                    folders: Vec::new(),
                }],
                ..Folder::default()
            },
            ..Project::default()
        }
    }

    #[test]
    fn the_name_is_the_first_graph_number_free_anywhere() {
        assert_eq!(unique_name(&project_named(&[])), "Graph1");
        // A workbook in a subfolder called graph2 takes the name too: Origin ignores case.
        assert_eq!(unique_name(&project_named(&["Graph1", "Graph3"])), "Graph4");
        assert_eq!(unique_name(&project_named(&["Graph3"])), "Graph1");
    }

    #[test]
    fn ranges_follow_origins_rescale() {
        // Corpus pairs: data extent, the axis Origin stored (13879849 Photothermal Graph2,
        // 1482093 R3-2 Graph1, 13959907 Graph42, 23333679 raw_data).
        assert_eq!(auto_range(0.0, 600.0, false), (-50.0, 650.0));
        assert_eq!(auto_range(28.0, 194.0, false), (10.0, 210.0));
        assert_eq!(auto_range(-95.8682, 78.9751, false), (-110.0, 100.0));
        assert_eq!(auto_range(1.53918, 6.2347, false), (1.0, 7.0));
        // Columns stand on 0.
        assert_eq!(auto_range(1.0, 10.0, true), (0.0, 11.0));
        assert_eq!(auto_range(-10.0, -1.0, true), (-11.0, 0.0));
        // One value, no values.
        let (a, b) = auto_range(5.0, 5.0, false);
        assert!(a < 5.0 && b > 5.0);
        assert_eq!(auto_range(f64::NAN, 1.0, false), (0.0, 1.0));
        // No float noise at the ends.
        let (a, b) = auto_range(0.1, 0.3, false);
        assert_eq!((a, b), (0.075, 0.325));
    }

    fn sheet() -> Vec<Column> {
        use Designation::*;
        let mut x = num("A", X, &[1.0, 2.0, 3.0, 4.0]);
        x.long_name = "Wavelength".into();
        x.units = "nm".into();
        let mut b = col(
            "B",
            Y,
            ColumnData::Mixed(vec![
                Cell::Number(2.0),
                Cell::Text("n/a".into()),
                Cell::Number(6.0),
                Cell::Empty,
            ]),
        );
        b.long_name = "Counts".into();
        let c = num("C", YError, &[0.5, 0.5, 1.0, 0.5]);
        let d = num("D", Y, &[1.0, exodus_model::MISSING, 3.0, 4.0]);
        vec![x, b, c, d]
    }

    fn src(cols: &[Column]) -> Source<'_> {
        Source {
            book: "Book1",
            book_id: WindowId::NONE,
            sheet: "Sheet1",
            columns: cols,
        }
    }

    #[test]
    fn the_graph_is_origins_default() {
        let cols = sheet();
        let p = plan(&cols, 0..4).unwrap();
        let g = build(&src(&cols), &p, PlotKind::LineSymbol, "Graph3");
        assert_eq!(
            (g.name.as_str(), g.width, g.height),
            ("Graph3", PAGE.0, PAGE.1)
        );
        let l = &g.layers[0];
        assert_eq!(l.frame, FRAME);
        assert_eq!(l.x.title, "Wavelength (nm)");
        assert_eq!(l.y.title, "Counts");
        assert_eq!(l.plots.len(), 2);
        let p0 = &l.plots[0];
        assert_eq!(p0.name, "Book1_B");
        assert_eq!(p0.x.as_ref().unwrap().column, "A");
        assert_eq!(p0.y_error.as_ref().unwrap().column, "C");
        assert_eq!(p0.style.color, COLORS[0]);
        assert_eq!(l.plots[1].style.color, COLORS[1]);
        assert_eq!(p0.style.symbol, Symbol::Square);
        assert_eq!(l.plots[1].style.symbol, Symbol::Circle);
        assert_eq!(
            l.legend.as_ref().unwrap().text,
            "\\l(1) %(1)\r\n\\l(2) %(2)"
        );
        // x 1..4; y over the numbers only, error bars included: 1.5 .. 7.
        assert_eq!((l.x.from, l.x.to), auto_range(1.0, 4.0, false));
        assert_eq!((l.y.from, l.y.to), auto_range(1.0, 7.0, false));
        assert!(l.x.major_step.is_none() && l.y.major_step.is_none());
    }

    #[test]
    fn lines_have_no_symbols_and_columns_stand_on_zero() {
        let cols = sheet();
        let p = plan(&cols, 0..4).unwrap();
        let g = build(&src(&cols), &p, PlotKind::Line, "G");
        assert_eq!(g.layers[0].plots[0].style.symbol, Symbol::None);
        let g = build(&src(&cols), &p, PlotKind::Column, "G");
        assert_eq!(g.layers[0].y.from, 0.0);
    }

    #[test]
    fn a_bar_chart_swaps_the_axes() {
        let cols = sheet();
        let p = plan(&cols, 0..4).unwrap();
        let g = build(&src(&cols), &p, PlotKind::Bar, "G");
        let l = &g.layers[0];
        assert_eq!(l.x.title, "Counts");
        assert_eq!(l.y.title, "Wavelength (nm)");
        assert_eq!(l.x.from, 0.0);
        assert_eq!((l.y.from, l.y.to), auto_range(1.0, 4.0, false));
    }

    #[test]
    fn a_box_chart_has_a_box_per_column_and_no_legend() {
        let cols = sheet();
        let p = plan(&cols, 0..4).unwrap();
        let g = build(&src(&cols), &p, PlotKind::Box, "G");
        let l = &g.layers[0];
        assert!(l.legend.is_none());
        assert_eq!((l.x.from, l.x.to, l.x.major_step), (0.5, 2.5, Some(1.0)));
        assert!(l.plots.iter().all(|p| p.x.is_none() && p.y_error.is_none()));
        assert_eq!(kind_notes(&p, PlotKind::Box).len(), 2);
        assert!(kind_notes(&p, PlotKind::Line).is_empty());
    }

    #[test]
    fn row_numbers_and_text_x() {
        use Designation::*;
        let cols = vec![
            col("A", X, ColumnData::Text(vec!["a".into(), "b".into()])),
            num("B", Y, &[3.0, 4.0]),
        ];
        let g = build(
            &src(&cols),
            &plan(&cols, 0..2).unwrap(),
            PlotKind::Column,
            "G",
        );
        let l = &g.layers[0];
        assert!(l.plots[0].x.is_none());
        assert!(matches!(&l.x.categories, Some(Categories::Column(r)) if r.column == "A"));
        let g = build(
            &src(&cols),
            &plan(&cols, 1..2).unwrap(),
            PlotKind::Line,
            "G",
        );
        assert_eq!(g.layers[0].x.title, "A");
        let cols = vec![num("B", Y, &[3.0, 4.0])];
        let g = build(
            &src(&cols),
            &plan(&cols, 0..1).unwrap(),
            PlotKind::Line,
            "G",
        );
        assert_eq!(g.layers[0].x.title, "Row");
        assert_eq!(
            (g.layers[0].x.from, g.layers[0].x.to),
            auto_range(1.0, 2.0, false)
        );
    }

    #[test]
    fn the_graph_lays_out() {
        let cols = sheet();
        let book = Workbook {
            id: Default::default(),
            name: "Book1".into(),
            label: String::new(),
            sheets: vec![Worksheet {
                name: "Sheet1".into(),
                columns: cols.clone(),
            }],
        };
        let books = [book];
        let data = exodus_plot::ProjectData::from_workbooks(&books);
        let p = plan(&cols, 0..4).unwrap();
        for k in KINDS {
            let g = build(&src(&cols), &p, k, "G");
            let m = exodus_scene::ApproxMetrics;
            assert!(exodus_plot::layout(&g, &data, &m).is_ok(), "{k:?}");
        }
    }

    fn tree() -> Project {
        let note = |n: &str| {
            Window::Note(exodus_model::Note {
                id: Default::default(),
                name: n.into(),
                text: String::new(),
            })
        };
        Project {
            root: Folder {
                windows: vec![note("N0")],
                folders: vec![Folder {
                    name: "F".into(),
                    windows: vec![note("N1"), note("N2")],
                    folders: Vec::new(),
                }],
                ..Folder::default()
            },
            ..Project::default()
        }
    }

    #[test]
    fn adding_and_removing_is_exact_and_checked() {
        let mut p = tree();
        let before = p.clone();
        let ch = GraphChange {
            books: Vec::new(),
            folder: vec![0],
            index: 1,
            graphs: vec![Graph {
                name: "Graph1".into(),
                ..Graph::default()
            }],
            matrices: Vec::new(),
            rescale: None,
        };
        ch.apply(&mut p, true).unwrap();
        assert!(matches!(&p.root.folders[0].windows[1], Window::Graph(g) if g.name == "Graph1"));
        ch.apply(&mut p, false).unwrap();
        assert_eq!(p, before);
        // Removing what is not there fails and changes nothing.
        assert!(ch.apply(&mut p, false).is_err());
        assert_eq!(p, before);
        let gone = GraphChange {
            folder: vec![3],
            ..ch.clone()
        };
        assert!(gone.apply(&mut p, true).is_err());
        let far = GraphChange {
            index: 9,
            ..ch.clone()
        };
        assert!(far.apply(&mut p, true).is_err());
        assert_eq!(p, before);
    }

    #[test]
    fn rows_after_the_graph_move_along() {
        let ch = GraphChange {
            books: Vec::new(),
            folder: vec![0],
            index: 1,
            graphs: vec![Graph::default()],
            matrices: Vec::new(),
            rescale: None,
        };
        // Folders and windows elsewhere stay; windows after it in its folder move.
        assert_eq!(ch.moved_path(&[0], false, true), Some(vec![0]));
        assert_eq!(ch.moved_path(&[0], true, true), Some(vec![0]));
        assert_eq!(ch.moved_path(&[0, 0], true, true), Some(vec![0, 0]));
        assert_eq!(ch.moved_path(&[0, 1], true, true), Some(vec![0, 2]));
        assert_eq!(ch.moved_path(&[0, 2], true, false), Some(vec![0, 1]));
        assert_eq!(ch.moved_path(&[0, 1], true, false), None);
        assert_eq!(ch.moved_path(&[0, 1], false, true), Some(vec![0, 1]));
        assert_eq!(ch.path(), vec![0, 1]);
    }
}
