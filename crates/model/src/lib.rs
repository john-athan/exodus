//! The project model: what an Origin project holds, as plain data.
//!
//! No I/O and no rendering here. The codec (`exodus-opj`) fills it, the plot crate draws
//! from it, the app edits it. Values are kept exactly as stored (see [`MISSING`]).

/// Origin's missing value ("--" in a worksheet). Kept as this exact double, never turned into
/// NaN or `None`, so a round trip writes back the same bits.
pub const MISSING: f64 = -1.23456789e-300;

mod date;
pub mod formula;
pub mod host;
pub mod plotkind;
mod space;
pub use space::{Space, SpaceAxis, Surface, View3d};
mod setformula;
pub use date::civil_date;
pub use setformula::SetFormula;

/// True for Origin's missing value, compared bit for bit.
pub fn is_missing(v: f64) -> bool {
    v.to_bits() == MISSING.to_bits()
}

/// The Origin version that wrote a file, from its first line (`CPYUA 4.3380 185`).
#[derive(Clone, Debug, PartialEq)]
pub struct FileVersion {
    /// `true` for `.opju` (`CPYUA`), `false` for `.opj` (`CPYA`).
    pub unicode: bool,
    /// The build as written, e.g. `4.3380`; some files write `4,3380` (writer's locale).
    pub build: String,
    /// The number after the build, e.g. `185`.
    pub revision: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Project {
    pub version: Option<FileVersion>,
    pub description: String,
    pub root: Folder,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Folder {
    pub name: String,
    pub windows: Vec<Window>,
    pub folders: Vec<Folder>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Window {
    Workbook(Workbook),
    Matrix(MatrixBook),
    Graph(Graph),
    Note(Note),
}

/// A window's identity in its project, apart from its name: a project may hold two windows of
/// one name (12 corpus files; `10715905__Fig2b.opju` has two workbooks `Book1`, in different
/// folders). The reader numbers the windows in file order from 1 (see `exodus-opj`'s
/// `decode`), so the same file gives the same ids on every read; a window made in the app takes
/// the next free one ([`Project::next_window_id`]). [`WindowId::NONE`] is a window or reference
/// without one: a reference without an id finds its book by name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct WindowId(pub u32);

impl WindowId {
    pub const NONE: WindowId = WindowId(0);

    pub fn is_none(self) -> bool {
        self == WindowId::NONE
    }
}

impl Window {
    pub fn id(&self) -> WindowId {
        match self {
            Window::Workbook(b) => b.id,
            Window::Matrix(m) => m.id,
            Window::Graph(g) => g.id,
            Window::Note(n) => n.id,
        }
    }

    pub fn set_id(&mut self, id: WindowId) {
        match self {
            Window::Workbook(b) => b.id = id,
            Window::Matrix(m) => m.id = id,
            Window::Graph(g) => g.id = id,
            Window::Note(n) => n.id = id,
        }
    }

    pub fn name(&self) -> &str {
        match self {
            Window::Workbook(b) => &b.name,
            Window::Matrix(m) => &m.name,
            Window::Graph(g) => &g.name,
            Window::Note(n) => &n.name,
        }
    }
}

impl Folder {
    /// Every window of this folder and its subfolders, depth first, in order.
    pub fn all_windows(&self) -> Vec<&Window> {
        fn walk<'a>(f: &'a Folder, out: &mut Vec<&'a Window>) {
            out.extend(f.windows.iter());
            for s in &f.folders {
                walk(s, out);
            }
        }
        let mut out = Vec::new();
        walk(self, &mut out);
        out
    }

    /// The window with this id, in this folder or below.
    pub fn window(&self, id: WindowId) -> Option<&Window> {
        if id.is_none() {
            return None;
        }
        self.windows
            .iter()
            .find(|w| w.id() == id)
            .or_else(|| self.folders.iter().find_map(|f| f.window(id)))
    }

    pub fn window_mut(&mut self, id: WindowId) -> Option<&mut Window> {
        if id.is_none() {
            return None;
        }
        if let Some(i) = self.windows.iter().position(|w| w.id() == id) {
            return Some(&mut self.windows[i]);
        }
        self.folders.iter_mut().find_map(|f| f.window_mut(id))
    }

    /// The workbook a reference points into: by its id, or by name (the first of that name,
    /// depth first) when the reference has none.
    pub fn find_workbook(&self, r: &ColumnRef) -> Option<&Workbook> {
        self.all_windows().into_iter().find_map(|w| match w {
            Window::Workbook(b) if r.points_into(b.id, &b.name) => Some(b),
            _ => None,
        })
    }

    pub fn find_workbook_mut(&mut self, r: &ColumnRef) -> Option<&mut Workbook> {
        for w in &mut self.windows {
            if let Window::Workbook(b) = w
                && r.points_into(b.id, &b.name)
            {
                return Some(b);
            }
        }
        self.folders.iter_mut().find_map(|f| f.find_workbook_mut(r))
    }

    /// The matrix book a reference names (a colour-mapped plot's `y`).
    pub fn find_matrix(&self, r: &ColumnRef) -> Option<&MatrixBook> {
        self.all_windows().into_iter().find_map(|w| match w {
            Window::Matrix(m) if r.points_into(m.id, &m.name) => Some(m),
            _ => None,
        })
    }

    /// The column a reference points to: its book (see [`Folder::find_workbook`]), then the
    /// first sheet of that name holding a column of that name.
    pub fn find_column(&self, r: &ColumnRef) -> Option<&Column> {
        self.find_workbook(r)?
            .sheets
            .iter()
            .filter(|s| s.name == r.sheet)
            .find_map(|s| s.columns.iter().find(|c| c.name == r.column))
    }

    /// The largest window id in this folder and below ([`WindowId::NONE`] when there is none).
    pub fn max_window_id(&self) -> WindowId {
        self.all_windows()
            .into_iter()
            .map(Window::id)
            .max()
            .unwrap_or_default()
    }
}

impl Graph {
    /// Calls `f` on every column reference of the graph: each plot's columns, each 3D
    /// surface's and the axes' category columns.
    pub fn refs_mut(&mut self, f: &mut dyn FnMut(&mut ColumnRef)) {
        for l in &mut self.layers {
            for p in &mut l.plots {
                f(&mut p.y);
                for r in [&mut p.x, &mut p.x_error, &mut p.y_error]
                    .into_iter()
                    .flatten()
                {
                    f(r);
                }
                if let Some(c) = &mut p.cells {
                    c.columns.iter_mut().chain(&mut c.down).for_each(&mut *f);
                }
                if let Some(PointLabels {
                    from: LabelFrom::Column(c),
                    ..
                }) = &mut p.style.labels
                {
                    f(c);
                }
                if let Some(z) = p.heat.as_mut().and_then(|h| h.xyz.as_mut()) {
                    f(&mut z.y);
                }
                if let Some(by) = &mut p.style.by_column {
                    by.size.iter_mut().for_each(&mut *f);
                    by.color.iter_mut().for_each(|(c, _)| f(c));
                }
            }
            for s in l.space.iter_mut().flat_map(|s| &mut s.surfaces) {
                [&mut s.x, &mut s.y, &mut s.z].into_iter().for_each(&mut *f);
            }
            for a in [&mut l.x, &mut l.y] {
                match &mut a.categories {
                    Some(Categories::Column(r)) => f(r),
                    Some(Categories::AtValues { at, labels }) => {
                        f(at);
                        f(labels);
                    }
                    Some(Categories::Table { inner, outer }) => {
                        f(inner);
                        f(outer);
                    }
                    _ => {}
                }
            }
            for c in l.tables.iter_mut().flat_map(|t| &mut t.cells) {
                if let TableText::Cell(r, _) = &mut c.text {
                    f(r);
                }
            }
        }
    }
}

impl Project {
    /// An id no window of the project has: one past the largest.
    pub fn next_window_id(&self) -> WindowId {
        WindowId(self.root.max_window_id().0 + 1)
    }

    /// Gives every window without an id ([`WindowId::NONE`]) the next free one, depth first.
    pub fn assign_window_ids(&mut self) {
        fn walk(f: &mut Folder, next: &mut u32) {
            for w in &mut f.windows {
                if w.id().is_none() {
                    w.set_id(WindowId(*next));
                    *next += 1;
                }
            }
            for s in &mut f.folders {
                walk(s, next);
            }
        }
        let mut next = self.next_window_id().0;
        walk(&mut self.root, &mut next);
    }

    /// Gives each column reference of every graph without a book id ([`WindowId::NONE`]) the id
    /// of the book its name finds: the first workbook (or, for a colour map, matrix) of that
    /// name, as a reference by name always found. Returns the names that more than one book
    /// has, for a warning: there the first was taken and may not be the one meant.
    pub fn link_refs(&mut self) -> Vec<String> {
        let mut by_name: std::collections::HashMap<&str, Vec<WindowId>> =
            std::collections::HashMap::new();
        for w in self.root.all_windows() {
            if matches!(w, Window::Workbook(_) | Window::Matrix(_)) {
                by_name.entry(w.name()).or_default().push(w.id());
            }
        }
        let by_name: std::collections::HashMap<String, Vec<WindowId>> = by_name
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        let mut shared = Vec::new();
        let mut link = |r: &mut ColumnRef| {
            if !r.book_id.is_none() {
                return;
            }
            if let Some(ids) = by_name.get(&r.book) {
                r.book_id = ids[0];
                if ids.len() > 1 && !shared.contains(&r.book) {
                    shared.push(r.book.clone());
                }
            }
        };
        fn walk(f: &mut Folder, link: &mut dyn FnMut(&mut ColumnRef)) {
            for w in &mut f.windows {
                if let Window::Graph(g) = w {
                    g.refs_mut(link);
                }
            }
            for s in &mut f.folders {
                walk(s, link);
            }
        }
        walk(&mut self.root, &mut link);
        shared
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Workbook {
    /// The window's identity; see [`WindowId`].
    pub id: WindowId,
    /// Short name: `Book1`. Origin keeps it unique in a project, but a file may still hold two
    /// windows of one name (see [`WindowId`]).
    pub name: String,
    /// Long name shown in the title bar.
    pub label: String,
    pub sheets: Vec<Worksheet>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Worksheet {
    pub name: String,
    pub columns: Vec<Column>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Designation {
    X,
    #[default]
    Y,
    Z,
    XError,
    YError,
    Label,
    Disregard,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Column {
    /// Short name: `A`, `B`, ...
    pub name: String,
    pub long_name: String,
    pub units: String,
    pub comments: String,
    pub designation: Designation,
    pub data: ColumnData,
    /// Rows Origin masked in this column (see [`Mask`]).
    pub mask: Mask,
    /// The formula that fills this column (Origin's F(x)), if it has one.
    pub formula: Option<Box<SetFormula>>,
    /// The column's width in the worksheet as the file stores it, in screen pixels of the
    /// machine that saved it; `0`: none is stored and the default width is used.
    pub width: u16,
    /// Not shown in the worksheet (the file's mark, which Exodus keeps).
    pub hidden: bool,
    /// Origin's "Set Sampling Interval": the x value of the first row and the step, for a
    /// column read against no x column. `None` is the row numbers.
    pub sampling: Option<(f64, f64)>,
}

impl Column {
    /// The x value of row `row` (from 0) when this column is read without an x column: what
    /// drawing and every analysis use.
    pub fn row_x(&self, row: usize) -> f64 {
        sampled_row_x(self.sampling, row)
    }
}

/// See [`Column::row_x`].
pub fn sampled_row_x(sampling: Option<(f64, f64)>, row: usize) -> f64 {
    match sampling {
        Some((first, step)) => first + row as f64 * step,
        None => row as f64 + 1.0,
    }
}

/// The rows of one column that Origin masked: left out of fits and statistics, drawn red.
/// The file keeps one byte per row; the model keeps the rows that are set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mask {
    /// Masked rows from 0, rising, each once.
    rows: Vec<u32>,
    /// The file holds a mask block of a form the reader does not know: some rows may be
    /// masked that this model does not list.
    unreadable: bool,
}

impl Mask {
    /// A mask of these rows (any order; repeats are dropped).
    pub fn new(mut rows: Vec<u32>) -> Mask {
        rows.sort_unstable();
        rows.dedup();
        Mask {
            rows,
            unreadable: false,
        }
    }

    /// The mask of a block the reader could not decode: no rows known.
    pub fn unreadable() -> Mask {
        Mask {
            rows: Vec::new(),
            unreadable: true,
        }
    }

    /// Whether `row` (from 0) is masked.
    pub fn contains(&self, row: usize) -> bool {
        u32::try_from(row).is_ok_and(|r| self.rows.binary_search(&r).is_ok())
    }

    /// The masked rows, rising.
    pub fn rows(&self) -> &[u32] {
        &self.rows
    }

    /// How many rows are masked.
    pub fn count(&self) -> usize {
        self.rows.len()
    }

    /// Whether the column has no masked row the model knows of.
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Whether the file's mask block could not be read, so masked rows may be missing here.
    pub fn is_unreadable(&self) -> bool {
        self.unreadable
    }

    /// Forgets the masked rows from `rows` on (cells that are not there).
    pub fn truncate(&mut self, rows: usize) {
        self.rows
            .truncate(self.rows.partition_point(|&m| (m as usize) < rows));
    }

    /// How many of the masked rows lie in `range`.
    pub fn count_in(&self, range: std::ops::Range<usize>) -> usize {
        let at = |r: usize| self.rows.partition_point(|&m| (m as usize) < r);
        at(range.end).saturating_sub(at(range.start))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ColumnData {
    /// Numbers as stored; a missing cell holds [`MISSING`].
    Numeric(Vec<f64>),
    Text(Vec<String>),
    /// Text & Numeric columns: each cell is either.
    Mixed(Vec<Cell>),
}

impl Default for ColumnData {
    fn default() -> Self {
        ColumnData::Numeric(Vec::new())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Number(f64),
    Text(String),
    Empty,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MatrixBook {
    pub id: WindowId,
    pub name: String,
    pub label: String,
    pub sheets: Vec<MatrixSheet>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MatrixSheet {
    pub name: String,
    pub rows: usize,
    pub columns: usize,
    /// Row-major, `rows * columns` values; missing cells hold [`MISSING`].
    pub values: Vec<f64>,
    /// Data extent: x of the first and last column, y of the first and last row.
    pub x: (f64, f64),
    pub y: (f64, f64),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    pub id: WindowId,
    pub name: String,
    pub text: String,
}

/// Points to a column: its book by id and name, its sheet and column by name, the way Origin
/// writes it: `[Book1]Sheet1!B`. The book is found by `book_id` when it has one, so a reference
/// keeps pointing at its book when another book has the same name; `book` stays for display and
/// for files, and finds the book only when `book_id` is [`WindowId::NONE`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ColumnRef {
    pub book: String,
    pub book_id: WindowId,
    pub sheet: String,
    pub column: String,
}

impl ColumnRef {
    /// Whether this reference points into the window with this id and name: by id when it has
    /// one, else by name.
    pub fn points_into(&self, id: WindowId, name: &str) -> bool {
        if self.book_id.is_none() {
            self.book == name
        } else {
            self.book_id == id
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Graph {
    pub id: WindowId,
    pub name: String,
    pub label: String,
    /// Page size in points (1/72 inch).
    pub width: f64,
    pub height: f64,
    pub layers: Vec<Layer>,
    /// `Some` for a layout page: the windows placed on it, in the order stored. Its texts,
    /// drawn objects and pictures are those of its one layer, which has no axes and no plots.
    pub layout: Option<Vec<Placed>>,
}

/// What a message about a file or a drawing is about, and so where a person sees it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// Exodus leaves something out or draws a stand-in: a warning, and the only kind that
    /// marks a graph as not faithful.
    #[default]
    Gap,
    /// The file itself is like this (a legend that lists a deleted plot, text among numbers)
    /// and Exodus treats it as Origin does: a note, never a warning.
    Note,
    /// Format internals that change nothing a person sees: only the command line lists them.
    Trace,
}

/// A window shown on a layout page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Placed {
    /// Position and size on the page, in points from the top-left corner.
    pub frame: Rect,
    /// The name the file gives it, which names it on the page when it cannot be drawn.
    pub name: String,
    /// The window shown; `None` when the project has no window of that name.
    pub window: Option<WindowId>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layer {
    /// Position and size on the page, in points from the top-left corner.
    pub frame: Rect,
    pub x: Axis,
    pub y: Axis,
    pub plots: Vec<Plot>,
    pub texts: Vec<TextLabel>,
    pub legend: Option<TextLabel>,
    /// Lines, arrows, rectangles and ellipses drawn on the layer, in the order stored.
    pub shapes: Vec<Shape>,
    /// The colour scale of a colour-mapped plot, if the layer shows one.
    pub color_scale: Option<ColorScale>,
    /// Pictures embedded in the graph, drawn over the plots in the order stored.
    pub pictures: Vec<Picture>,
    /// Worksheet tables placed on the graph, drawn over the pictures in the order stored.
    pub tables: Vec<Table>,
    /// Polar axes: the x axis is the angle in degrees, the y axis the radius from the centre,
    /// the circle inscribed in the frame. `None` for cartesian axes.
    pub polar: Option<Polar>,
    /// The third dimension of a 3D layer. Such a layer has no [`Layer::plots`].
    pub space: Option<Box<Space>>,
    /// The layer of the same graph this one is linked to (Origin's layer link): a second Y
    /// axis on the same frame, a panel that shares X, an inset. `None` for a layer of its own.
    pub link: Option<Link>,
    /// A right Y axis of the layer's own, with a scale apart from [`Layer::y`] (Origin's two Y
    /// axes in one layer): the plots whose [`PlotStyle::right_y`] is set are drawn against it.
    pub right_y: Option<Box<Axis>>,
    /// Origin's "Exchange X-Y axes": [`Layer::x`] runs up the frame and [`Layer::y`] along it.
    pub exchanged: bool,
}

/// A layer's link to an earlier layer of its graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    /// The index of the other layer in [`Graph::layers`], smaller than the linked layer's.
    pub layer: usize,
    /// The X axis is linked one to one: both layers show the same X range.
    pub x: bool,
}

/// How a polar layer turns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Polar {
    /// Angles run clockwise from the top; otherwise counter-clockwise from the right.
    pub clockwise_from_top: bool,
    /// The plots' x values are the radius and their y values the angle.
    pub radius_from_x: bool,
}

/// A picture embedded in a graph (Origin's `CVIMG` object holds a PNG): 8-bit RGBA pixels,
/// straight alpha, rows from the top, drawn into the rectangle `from` (top-left) to `to`
/// (bottom-right), in fractions of the layer frame from its top-left corner like
/// [`Shape::from`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picture {
    pub from: (f64, f64),
    pub to: (f64, f64),
    /// Pixels across and down; `rgba` holds `4 * width * height` bytes, shared so that a
    /// copy of the graph does not copy them.
    pub width: u32,
    pub height: u32,
    pub rgba: std::sync::Arc<Vec<u8>>,
    /// A vector picture (a metafile, a typeset formula) instead of pixels: its items in its own
    /// units, `width` by `height` of which are stretched into the rectangle. `width`, `height`
    /// and `rgba` above are then empty.
    pub vector: Option<std::sync::Arc<exodus_scene::Scene>>,
}

/// A worksheet table placed on a graph. Its grid is stretched into the rectangle `from`
/// (top-left) to `to` (bottom-right), in fractions of the layer frame like [`Picture::from`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    pub from: (f64, f64),
    pub to: (f64, f64),
    /// Column widths and row heights in the grid's own pixels, where text is [`Table::EM`] high.
    pub widths: Vec<f64>,
    pub heights: Vec<f64>,
    /// Every cell once; a merged cell covers several rows or columns.
    pub cells: Vec<TableCell>,
}

impl Table {
    /// The font size of a cell, in the grid's own pixels.
    pub const EM: f64 = 19.0;

    /// A report value as Origin's tables write it: five decimals with the trailing zeros off, and
    /// powers of ten below 0.001 (`20425941__MDC_fits_set2` Graph14: `0.15567 \u{b1} 0.0838`,
    /// `5.79358E-4`).
    pub fn number(v: f64) -> String {
        let trim = |s: String| {
            if s.contains('.') {
                s.trim_end_matches('0').trim_end_matches('.').to_string()
            } else {
                s
            }
        };
        if v != 0.0 && v.abs() < 1e-3 {
            let s = format!("{v:.5E}");
            return match s.split_once('E') {
                Some((m, e)) => format!("{}E{e}", trim(m.to_string())),
                None => s,
            };
        }
        trim(format!("{v:.5}"))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableCell {
    /// From 0.
    pub row: u32,
    pub col: u32,
    /// How many rows and columns it covers, at least 1.
    pub rows: u32,
    pub cols: u32,
    pub text: TableText,
    pub align: TableAlign,
    /// A label row (long name, units, comment), filled grey.
    pub header: bool,
}

/// What a table cell shows.
#[derive(Clone, Debug, PartialEq)]
pub enum TableText {
    /// Text read with the file: a column label or the value behind a report link.
    Fixed(String),
    /// The cell of a worksheet column, row from 0, as it is now.
    Cell(ColumnRef, usize),
}

impl Default for TableText {
    fn default() -> Self {
        TableText::Fixed(String::new())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TableAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[cfg(test)]
mod table_tests {
    #[test]
    fn table_numbers_read_as_origin_writes_them() {
        let n = super::Table::number;
        assert_eq!(n(0.083801), "0.0838");
        assert_eq!(n(5.793580e-4), "5.79358E-4");
        assert_eq!(n(1433983.468), "1433983.468");
        assert_eq!(n(-0.246412), "-0.24641");
        assert_eq!(n(2.0), "2");
        assert_eq!(n(0.0), "0");
    }
}

/// A drawn object: a line or arrow from `from` to `to`, a rectangle or ellipse in the box
/// with the corners `from` and `to`, or a closed polygon through `points`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shape {
    pub kind: ShapeKind,
    pub anchor: Anchor,
    /// `(x, y)` as [`Shape::anchor`] says.
    pub from: (f64, f64),
    pub to: (f64, f64),
    /// Outline or line colour; `None` draws no outline.
    pub color: Option<Rgba>,
    /// Line width in points.
    pub width: f64,
    /// Dash pattern in points; empty is solid.
    pub dash: Vec<f64>,
    pub fill: Option<Rgba>,
    /// The ends of a line.
    pub begin: ArrowHead,
    pub end: ArrowHead,
    /// The corners of a [`ShapeKind::Polygon`], as [`Shape::anchor`] says; empty for the
    /// other kinds.
    pub points: Vec<(f64, f64)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ShapeKind {
    #[default]
    Line,
    Rectangle,
    Ellipse,
    /// Closed through [`Shape::points`]: a drawn polygon, or an integrated area between a curve
    /// and its baseline.
    Polygon,
}

/// What a shape's coordinates mean.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Anchor {
    /// Fractions of the layer frame from its top-left corner, like [`TextLabel::x`]: the shape
    /// keeps its place when an axis range changes.
    #[default]
    Frame,
    /// Values of the layer's x and y axes: the shape moves with the data. An infinite value
    /// stands on the frame, `-inf` at the axis's begin and `inf` at its end, whatever the range.
    Data,
    /// Fractions of the page from its top-left corner.
    Page,
}

/// The end of a line object. Sizes in points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ArrowHead {
    #[default]
    None,
    /// A filled triangle `width` wide at its base and `length` long, its tip at the end.
    Filled { width: f64, length: f64 },
    /// Two strokes from the tip back, an open arrow.
    Open { width: f64, length: f64 },
    /// A filled head with its base notched towards the tip (Origin's "chevron").
    Chevron { width: f64, length: f64 },
    /// A bar across the line, `width` long.
    Bar { width: f64 },
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scale {
    #[default]
    Linear,
    Log10,
    Ln,
    Log2,
    Reciprocal,
    Probability,
}

/// The side of the layer frame an axis is drawn on: its line, ticks, tick labels and title.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AxisSide {
    #[default]
    Bottom,
    Left,
    Top,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Axis {
    pub from: f64,
    pub to: f64,
    pub scale: Scale,
    /// Where the axis is drawn. The x axis is drawn at the top when this is `Top` and at the
    /// bottom otherwise; the y axis at the right when this is `Right` and at the left otherwise
    /// (so the default `Bottom` means the usual side for both).
    pub side: AxisSide,
    /// Where the axis line sits across the frame; its ticks, labels and title move with it.
    pub position: AxisPosition,
    /// Tick labels show `value / factor` (Origin's "divide by factor", e.g. `1e-9` to label
    /// seconds in ns). `None` labels the values as they are.
    pub factor: Option<f64>,
    /// The axis has ticks but no tick labels (the second axis of a double-Y graph shares its
    /// partner's x labels this way).
    pub tick_labels_hidden: bool,
    /// Major tick spacing; `None` means automatic.
    pub major_step: Option<f64>,
    pub minor_count: u32,
    /// Axis title in Origin's rich-text escape syntax (`\g(m)`, `\+(2)`, `\-(i)`).
    pub title: String,
    /// Font size of the title and of the tick labels in points; `0` means the default.
    pub title_size: f64,
    /// Distance in points from the layer frame's edge on the axis's side to the near edge of the
    /// title's text box, as the file stores it (the title can be dragged). `None` places the
    /// title beside the tick labels. The title stays centred along the axis.
    pub title_offset: Option<f64>,
    pub label_size: f64,
    /// The fonts of the title and of the tick labels.
    pub title_font: Option<Font>,
    pub label_font: Option<Font>,
    /// Angle of the tick labels in degrees, counter-clockwise.
    pub label_rotation: f64,
    pub breaks: Vec<AxisBreak>,
    /// The axis line on the axis's own side and its tick marks.
    pub line: AxisLine,
    /// The side of the frame opposite the axis: its line and tick marks (never labels). Origin
    /// often hides it, leaving only the left and bottom axes.
    pub opposite: AxisLine,
    /// Tick labels that are names instead of numbers (Origin's categorical axis): the tick at
    /// `1, 2, 3, ...` shows the first, second, third name. `None` labels the values.
    pub categories: Option<Categories>,
    /// How tick label numbers are written.
    pub format: NumberFormat,
    /// Colour of the axis line and its ticks on the axis's own side.
    pub color: Rgba,
    /// Width of the axis line and its ticks in points; `0` when the file stores none.
    pub line_width: f64,
    /// Colour and width of the opposite side's line where they differ from the axis's own;
    /// `None` follows it, also when the axis is edited ([`Axis::settle_opposite`]).
    pub opposite_color: Option<Rgba>,
    pub opposite_width: Option<f64>,
    /// Colour of the tick labels.
    pub label_color: Rgba,
    /// Colour of the title text where its rich text sets none.
    pub title_color: Rgba,
    /// Tick labels on the opposite side as well, each a formula of the tick value (Origin's
    /// top or right labels beside the bottom or left ones). `None` for none.
    pub opposite_labels: Option<OppositeLabels>,
    /// The tick labels show this formula of the tick value (`x`, see [`formula::eval`]) instead
    /// of the value: `x-100` moves the zero of the labels to 100. A plain multiple is a
    /// [`Axis::factor`]. `None` for none.
    pub label_formula: Option<String>,
    /// The major grid lines (Origin's "Major Grids"), across the frame at the major ticks.
    pub grid_major: GridLine,
    /// The minor grid lines, at the minor ticks.
    pub grid_minor: GridLine,
    /// Length of the major tick marks in Origin's unit (`0` when the file stores none): 8 is
    /// what the drawing has always used, 5 pt; minor ticks are 0.6 of it.
    pub tick_length: f64,
}

/// A family of grid lines of an axis (Origin's major or minor grid of one axis).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GridLine {
    /// The lines are drawn.
    pub shown: bool,
    pub color: Rgba,
    /// Origin's line style code, 0 solid, 1 dash, 2 dot, 3 dash dot (see the plot line styles).
    pub style: u8,
    /// Line width in points.
    pub width: f64,
}

impl Default for GridLine {
    fn default() -> Self {
        GridLine {
            shown: false,
            color: Rgba(192, 192, 192, 255),
            style: 0,
            width: 0.5,
        }
    }
}

/// The labels of an axis's opposite side: every major tick labelled with `formula` of its value
/// (`x`), and a title there. `(10^7)/x` labels a wavelength axis in nm with wavenumbers in
/// cm⁻¹ along the top of the frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OppositeLabels {
    /// A formula in `x`, see [`formula::eval`].
    pub formula: String,
    /// Title in Origin's rich-text escape syntax; empty for none.
    pub title: String,
}

impl Axis {
    /// Forgets the opposite line's own colour and width where they are the axis's: from then on
    /// it follows. The file stores both sides, so a reader and an edit agree only this way.
    pub fn settle_opposite(&mut self) {
        if self.opposite_color == Some(self.color) {
            self.opposite_color = None;
        }
        // Widths are stored in 1/500 pt.
        if (self.opposite_width).is_some_and(|w| (w - self.line_width).abs() < 0.001) {
            self.opposite_width = None;
        }
    }
}

impl Default for Axis {
    fn default() -> Self {
        Axis {
            from: 0.0,
            to: 0.0,
            scale: Scale::default(),
            side: AxisSide::default(),
            position: AxisPosition::default(),
            factor: None,
            tick_labels_hidden: false,
            major_step: None,
            minor_count: 0,
            title: String::new(),
            title_size: 0.0,
            title_offset: None,
            label_size: 0.0,
            title_font: None,
            label_font: None,
            label_rotation: 0.0,
            line_width: 0.0,
            opposite_color: None,
            opposite_width: None,
            breaks: Vec::new(),
            line: AxisLine::default(),
            opposite: AxisLine {
                shown: true,
                major: TickDir::None,
                minor: TickDir::None,
            },
            categories: None,
            format: NumberFormat::default(),
            color: Rgba::default(),
            label_color: Rgba::default(),
            title_color: Rgba::default(),
            opposite_labels: None,
            label_formula: None,
            grid_major: GridLine::default(),
            grid_minor: GridLine::default(),
            tick_length: 0.0,
        }
    }
}

/// Which way tick marks point from the axis line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TickDir {
    /// Away from the frame.
    #[default]
    Out,
    /// Into the frame.
    In,
    /// Across the line, both ways.
    Both,
    /// No tick marks.
    None,
}

/// An axis line on one side of the layer frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AxisLine {
    /// The line and its ticks are drawn.
    pub shown: bool,
    pub major: TickDir,
    pub minor: TickDir,
}

impl Default for AxisLine {
    fn default() -> Self {
        AxisLine {
            shown: true,
            major: TickDir::Out,
            minor: TickDir::Out,
        }
    }
}

/// Where the names of a categorical axis come from.
#[derive(Clone, Debug, PartialEq)]
pub enum Categories {
    /// The texts of a column, row by row (a text x column).
    Column(ColumnRef),
    /// Names given directly (a box chart names each box after its column).
    Names(Vec<String>),
    /// Ticks at the values of column `at`, each labelled with the cell of `labels` in the same
    /// row (Origin's tick-indexed dataset: fraction numbers over the elution volumes where the
    /// fractions start).
    AtValues { at: ColumnRef, labels: ColumnRef },
    /// The texts of the cells that say where the first plot's [`Plot::cells`] stand on this
    /// axis.
    Cells,
    /// Origin's tick label table: at each position the name in `inner`, and below, the name in
    /// `outer` once over every run of positions that share it, all in ruled cells.
    Table { inner: ColumnRef, outer: ColumnRef },
    /// The same for a box chart: under each box its units, and below them its long name.
    BoxTable,
}

/// How the numbers of tick labels are written. The default writes as many decimals as the
/// ticks need, with a decimal point.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NumberFormat {
    /// Digits after the decimal separator; `None` chooses them from the tick step.
    pub decimals: Option<u8>,
    /// The decimal separator is a comma (`0,05`), as the author's Origin wrote it.
    pub decimal_comma: bool,
    pub notation: Notation,
}

/// The way a tick label writes its number (Origin's "Display" of tick labels).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Notation {
    /// Decimals, scientific for very large or small values; powers of ten on a log axis
    /// beyond 0.001 to 1000.
    #[default]
    Auto,
    /// Decimals: `0.1 1 10 100 1000 10000` also on a log axis.
    Decimal,
    /// `5.0×10⁻³`; a power of ten on a log axis is `10³`.
    Scientific,
    /// SI prefixes: `20.0k`, `1.5m`.
    Engineering,
    /// Decimals with a thousands separator: `-250,000`.
    DecimalThousands,
    /// A mantissa and a power of ten after `E`: `1.14E+9`, `2.5E-3`.
    ScientificE,
    /// The value is a date, Origin's day number (2460152 is 2023-07-27; the fraction is the
    /// time of day), written `2023/7/27`.
    DateYearMonthDay,
    /// A date written `7/27`.
    DateMonthDay,
}

/// Where an axis line is drawn across the layer frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum AxisPosition {
    /// On its side of the frame ([`Axis::side`]).
    #[default]
    Frame,
    /// Moved outward from its side by this fraction of the frame's size across the axis (its
    /// height for an x axis, its width for a y axis): Origin's offset in percent, divided by 100.
    Offset(f64),
    /// Crossing the other axis at this value of it.
    At(f64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AxisBreak {
    pub from: f64,
    pub to: f64,
    /// Where the break sits along the axis, as a fraction of its length.
    pub position: f64,
    /// Major tick spacing of the segment after the break; `None` keeps the axis's.
    pub step_after: Option<f64>,
    /// Minor ticks between majors of the segment after the break; `None` keeps the axis's.
    pub minor_after: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlotKind {
    #[default]
    Line,
    Scatter,
    LineSymbol,
    Column,
    Bar,
    Area,
    /// Box chart (Origin curve type 206): one box per plot, from the plot's y values, at
    /// position 1, 2, 3 ... of the layer's box plots; the x axis names them.
    Box,
    /// Stacked column (curve type 213): the plot's columns stand on those of the stacked
    /// plots before it in the layer.
    StackedColumn,
    /// A matrix drawn as coloured cells by [`PlotStyle::color_map`] (Origin's image plot, curve
    /// type 220, and the contour of a matrix, 226). [`Plot::y`] names the matrix sheet: its
    /// `book` and `sheet`, with an empty `column`. With [`Plot::cells`] the values are cells of
    /// that worksheet instead (a heatmap of a virtual matrix, 105).
    ColorMap,
    /// Stacked area (curve type 214): the area between the plot's line and the line of the
    /// stacked areas before it in the layer (the axis's zero for the first), filled with
    /// [`PlotStyle::fill`].
    StackedArea,
}

/// The colour levels of a [`PlotKind::ColorMap`] plot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ColorMap {
    /// Level boundaries, ascending: a value from `levels[i]` up to `levels[i + 1]` takes
    /// `fills[i]`.
    pub levels: Vec<f64>,
    /// One fill per band, one fewer than `levels`; `None` leaves the band empty.
    pub fills: Vec<Option<Rgba>>,
    /// Fill of values below the first level and above the last one; `None` leaves them empty.
    pub below: Option<Rgba>,
    pub above: Option<Rgba>,
    /// Set for a contour with a line at each level.
    pub lines: Option<ContourLines>,
}

/// The contour lines of a [`ColorMap`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ContourLines {
    /// The bands are filled under the lines.
    pub filled: bool,
    /// Colour and width in points of the line at each of [`ColorMap::levels`]; width 0 draws
    /// no line at that level.
    pub strokes: Vec<(Rgba, f64)>,
    /// Whether each of [`ColorMap::levels`] is written on its line.
    pub labelled: Vec<bool>,
}

/// A colour scale: the levels of a colour-mapped plot as a bar of colours with their values
/// beside it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ColorScale {
    /// The plot whose levels it shows, an index into [`Layer::plots`].
    pub plot: usize,
    /// The box it fills, as fractions of the layer frame from its top-left corner like
    /// [`TextLabel::x`]: left, top, width, height.
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// The title drawn above the bar, in the rich-text syntax of [`Axis::title`]; empty for
    /// none.
    pub title: String,
    /// Font size of the title in points; `0` for that of the labels.
    pub title_size: f64,
    /// The bar lies, lowest level left, with its labels below; otherwise it stands.
    pub horizontal: bool,
    /// The labels stand left of a standing bar, not right of it.
    pub labels_left: bool,
    /// The title runs along a standing bar outside its labels, not above it.
    pub title_beside: bool,
    /// The labelled levels (an index into [`ColorMap::levels`]) with their texts; empty for
    /// about five levels as plain numbers.
    pub labels: Vec<(usize, String)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plot {
    /// Origin's name for the plot: the dataset name of its y column (`Book1_B`).
    pub name: String,
    pub kind: PlotKind,
    pub x: Option<ColumnRef>,
    pub y: ColumnRef,
    pub y_error: Option<ColumnRef>,
    pub x_error: Option<ColumnRef>,
    /// Added to every y value when the plot is drawn (Origin's per-plot offset, used to stack
    /// spectra); the column data are not changed.
    pub y_offset: f64,
    /// Added to every x value in the same way (the other half of Origin's offset, used to lay
    /// runs side by side).
    pub x_offset: f64,
    /// Every y value is multiplied by this before [`Plot::y_offset`] is added; `None` is 1.
    pub y_factor: Option<f64>,
    /// With no x column, `(first, step)` of the y column's sampling interval: row `i` from 0
    /// stands at `first + i * step` (Origin's "Set Sampling Interval"); `None` is the row
    /// number from 1.
    pub x_sampling: Option<(f64, f64)>,
    /// For a box chart, the y columns of the hidden box charts stored directly before it: each
    /// keeps its position and its name on the category axis (see [`Plot::box_columns`]).
    pub skipped: Vec<ColumnRef>,
    pub style: PlotStyle,
    /// The rows the plot draws, `begin..end` counted from 0 (Origin's plot range); `None`
    /// draws every row. Rows past the data are ignored.
    pub rows: Option<(usize, usize)>,
    /// A plot of a function instead of worksheet columns (Origin's function datasets `F1`,
    /// `F2`, ...): its points are drawn and [`Plot::y`] only names the dataset (empty book).
    pub function: Option<FunctionCurve>,
    /// The worksheet cells a [`PlotKind::ColorMap`] plot draws; `None` when [`Plot::y`] names a
    /// matrix sheet.
    pub cells: Option<CellGrid>,
    /// How a heatmap made in Exodus was made, so its choices can be changed again; `None` for
    /// every plot read from a file.
    pub heat: Option<Box<Heat>>,
}

impl Plot {
    /// The columns of the category positions this box chart takes, in order: those of the
    /// hidden boxes before it, empty on the chart, then its own. Boxes and their names both
    /// count positions by this.
    pub fn box_columns(&self) -> impl Iterator<Item = &ColumnRef> {
        self.skipped.iter().chain(std::iter::once(&self.y))
    }

    /// The height a y value of this plot is drawn at (factor, then offset).
    pub fn drawn_y(&self, y: f64) -> f64 {
        y * self.y_factor.unwrap_or(1.0) + self.y_offset
    }

    /// The x value of row `i` (from 0) of a plot without an x column, before the offset.
    pub fn row_x(&self, i: usize) -> f64 {
        sampled_row_x(self.x_sampling, i)
    }
}

impl Plot {
    /// Every column the plot draws from.
    pub fn columns(&self) -> impl Iterator<Item = &ColumnRef> {
        let cells = self.cells.iter();
        std::iter::once(&self.y)
            .chain(&self.x)
            .chain(&self.y_error)
            .chain(&self.x_error)
            .chain(self.heat.iter().flat_map(|h| h.xyz.iter().map(|z| &z.y)))
            .chain(cells.flat_map(|c| c.columns.iter().chain(&c.down)))
            .chain(self.style.labels.iter().filter_map(|l| match &l.from {
                LabelFrom::Column(c) => Some(c),
                _ => None,
            }))
    }
}

/// Worksheet cells read as a matrix (Origin's virtual matrix): a block of values, and where
/// its columns and rows stand on the axes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CellGrid {
    /// The columns of the block, in sheet order.
    pub columns: Vec<ColumnRef>,
    /// The rows of the block, `begin..end` counted from 0.
    pub rows: (usize, usize),
    /// Where each column stands.
    pub across: Across,
    /// The column that holds where each row stands; `None` for 1, 2, 3 ...
    pub down: Option<ColumnRef>,
    /// The rows run along the x axis and the columns along y; otherwise the columns run along x.
    pub rows_on_x: bool,
    /// The titles of the x and y axis, for `%(?X)` and `%(?Y)`.
    pub titles: (String, String),
}

/// Where the columns of a [`CellGrid`] stand. Positions that are not all numbers count as
/// 1, 2, 3 ... (Origin's "Genes" heatmaps have names there).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Across {
    /// At 1, 2, 3 ...
    #[default]
    Index,
    /// At the numbers in this sheet row, counted from 0.
    Row(usize),
    /// At the numbers in their long names or comments.
    LongName,
    Comments,
}

/// The choices behind a heatmap or contour plot made in Exodus. The plot's
/// [`PlotStyle::color_map`] holds the levels and colours that follow from them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heat {
    /// Set for a plot of three worksheet columns: [`Plot::x`] holds x, [`Plot::y`] the values.
    /// `None` when [`Plot::y`] names a matrix sheet.
    pub xyz: Option<Xyz>,
    pub draw: HeatDraw,
    /// Values written on the contour lines.
    pub labels: bool,
    pub levels: Levels,
    pub scheme: Scheme,
    /// The colour map runs the other way.
    pub reverse: bool,
    /// Levels spaced by ratio; values of zero and below are left empty.
    pub log: bool,
    /// Percent of the values cut at the low and at the high end before the range is taken.
    pub clip: (f64, f64),
    /// The value in the middle of the diverging map.
    pub centre: f64,
}

/// The y column of a heatmap of X, Y, Z columns, and the grid.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Xyz {
    pub y: ColumnRef,
    /// Columns and rows of an interpolated grid; `None` takes the points as they are when they
    /// form a grid, and interpolates on 100 x 100 when they do not.
    pub size: Option<(usize, usize)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HeatDraw {
    /// One coloured cell per value.
    #[default]
    Cells,
    /// Filled contour bands.
    Filled,
    /// Contour lines in the level colours.
    Lines,
    /// Filled bands with black lines between them.
    FilledLines,
}

/// Where the level boundaries lie.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Levels {
    /// 64 bands for cells, about ten round steps for contours.
    #[default]
    Auto,
    /// This many equal bands over the range of the data.
    Count(usize),
    Between {
        from: f64,
        to: f64,
        count: usize,
    },
    /// Boundaries at the multiples of this step.
    Step(f64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scheme {
    #[default]
    Viridis,
    Cividis,
    Magma,
    Inferno,
    Grey,
    /// Diverging: blue below the centre, white at it, red above.
    BlueRed,
}

/// A function plot's formula and the points computed from it when the file was read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FunctionCurve {
    /// The formula in `x` as Origin stores it (`x/2`, `1.2*x`).
    pub formula: String,
    /// The points, `x[i]` with `y[i]`; [`MISSING`] where the formula is not defined.
    pub x: Vec<f64>,
    pub y: Vec<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

impl Rgba {
    /// This colour, opaque, seen through by `percent` (Origin's "Transparency", 0 to 100).
    pub fn seen_through(self, percent: u8) -> Rgba {
        let alpha = u16::from(100 - percent.min(100)) * 255 / 100;
        Rgba(self.0, self.1, self.2, alpha as u8)
    }

    /// The transparency in percent of this colour's alpha: what [`Rgba::seen_through`] took.
    pub fn transparency(self) -> u8 {
        100 - (u16::from(self.3) * 100).div_ceil(255) as u8
    }

    pub fn opaque(self) -> Rgba {
        Rgba(self.0, self.1, self.2, 255)
    }
}

/// Origin's 24 indexed colours, in index order (names as liborigin's `RegularColor`): plots,
/// objects name colours by these indices (the `\c<n>(...)` text escape by index + 1). `None` past 23.
pub fn indexed_color(index: u8) -> Option<Rgba> {
    let (r, g, b) = match index {
        0 => (0, 0, 0),        // black
        1 => (255, 0, 0),      // red
        2 => (0, 255, 0),      // green
        3 => (0, 0, 255),      // blue
        4 => (0, 255, 255),    // cyan
        5 => (255, 0, 255),    // magenta
        6 => (255, 255, 0),    // yellow
        7 => (128, 128, 0),    // dark yellow
        8 => (0, 0, 128),      // navy
        9 => (128, 0, 128),    // purple
        10 => (128, 0, 0),     // wine
        11 => (0, 128, 0),     // olive (Origin's name for dark green)
        12 => (0, 128, 128),   // dark cyan
        13 => (0, 0, 160),     // royal
        14 => (255, 128, 0),   // orange
        15 => (128, 0, 255),   // violet
        16 => (255, 0, 128),   // pink
        17 => (255, 255, 255), // white
        18 => (192, 192, 192), // light gray
        19 => (128, 128, 128), // gray
        20 => (255, 255, 128), // light yellow
        21 => (128, 255, 255), // light cyan
        22 => (255, 128, 255), // light magenta
        23 => (64, 64, 64),    // dark gray
        _ => return None,
    };
    Some(Rgba(r, g, b, 255))
}

impl Default for Rgba {
    fn default() -> Self {
        Rgba(0, 0, 0, 255)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Symbol {
    /// No symbol is drawn.
    None,
    #[default]
    Square,
    Circle,
    TriangleUp,
    TriangleDown,
    TriangleLeft,
    TriangleRight,
    Diamond,
    /// `+`
    Plus,
    /// `x`
    Cross,
    /// `*`: a plus and a cross on top of each other.
    Star,
    /// A short horizontal bar `-`.
    HBar,
    /// A short vertical bar `|`.
    VBar,
    Hexagon,
    Pentagon,
    /// A five-pointed star.
    FivePointStar,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlotStyle {
    /// Drawn against [`Layer::right_y`] instead of the layer's Y axis.
    pub right_y: bool,
    pub color: Rgba,
    /// Line width in points.
    pub line_width: f64,
    pub symbol: Symbol,
    /// Symbol size in points.
    pub symbol_size: f64,
    /// The symbol is drawn as an outline instead of filled.
    pub symbol_hollow: bool,
    /// Dash pattern in points; empty is solid.
    pub dash: Vec<f64>,
    /// How the line runs from point to point.
    pub connect: Connect,
    /// Fill of columns, bars, boxes and stacked areas when it differs from `color`.
    pub fill: Option<Rgba>,
    /// Colour of a line-and-symbol plot's symbols when it differs from `color`, the line's.
    pub symbol_color: Option<Rgba>,
    /// The inside of a hollow symbol ([`PlotStyle::symbol_hollow`]); `None` leaves it empty.
    pub symbol_fill: Option<Rgba>,
    /// The edge width of a hollow symbol in points; `None` is the usual thin edge.
    pub symbol_edge: Option<f64>,
    /// How the plot's error bars are drawn, as their records say; `None` where the plot has
    /// none or the source stores no style.
    pub error_bar: Option<ErrorBar>,
    /// What a box chart draws; [`BoxForm::Box`] for every other kind.
    pub box_form: BoxForm,
    /// The percentile rule of a box chart; the default for every other kind.
    pub box_quartiles: BoxQuartiles,
    /// A box chart's mark at the mean of a box (the forms without a box draw it themselves).
    pub box_mean: bool,
    /// A box chart's line through the means of the layer's boxes of one colour.
    pub box_join: bool,
    /// Colours of single points that differ from the plot's (Origin's "Edit Point"), by row.
    pub points: Vec<PointStyle>,
    /// Symbol sizes and colours that columns give row by row; `None` for none.
    pub by_column: Option<Box<ByColumn>>,
    /// The levels of a [`PlotKind::ColorMap`] plot.
    pub color_map: Option<ColorMap>,
    /// Lines drawn over the fill of columns and bars; `None` for a plain fill.
    pub hatch: Option<Hatch>,
    /// The fill of columns and boxes runs from its colour at the top to the same hue of this
    /// lightness in percent at the bottom (Origin's one-colour gradient); `None` for a plain
    /// fill.
    pub gradient: Option<u8>,
    /// Values written beside the points; `None` for none. Read from a file without their font,
    /// size and number format, which are not known.
    pub labels: Option<PointLabels>,
    /// The area under a line, filled; `None` for none (a [`PlotKind::Area`] plot without
    /// one is filled lightly in its own colour).
    pub area: Option<AreaFill>,
    /// A stacked column drawn as its share of its row's stack, in percent (Origin's 100 %
    /// stacked column).
    pub percent: bool,
    /// How much of the category spacing a group of columns or bars takes (Origin's gap, the
    /// other way round); `None` the usual 0.8.
    pub column_width: Option<f64>,
    /// A line from each point straight down to the x axis (Origin's vertical drop lines).
    pub drop_lines: Option<DropLines>,
}

/// What a point label says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LabelFrom {
    Y,
    X,
    /// The row number, from 1.
    Row,
    /// The cell of this column in the point's row, text or number.
    Column(ColumnRef),
}

/// Where a point label stands, seen from its point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelAt {
    Above,
    Below,
    Left,
    Right,
    Center,
}

/// The fill under a line: Origin's "Fill area under curve", and the fill of an area plot.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AreaFill {
    /// `None`: the plot's colour.
    pub color: Option<Rgba>,
    /// Percent, 0 opaque.
    pub transparency: u8,
    /// What the area reaches to.
    pub to: AreaTo,
}

/// Where the filled area under a line ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AreaTo {
    /// The axis's zero (the low end of a log axis).
    #[default]
    Zero,
    /// The next line of the layer where there is one, else zero.
    Next,
    /// The straight piece from the line's last point back to its first.
    Ends,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PointLabels {
    pub from: LabelFrom,
    pub at: LabelAt,
    /// In points.
    pub size: f64,
    /// `None`: black.
    pub color: Option<Rgba>,
    /// Decimal places of a number; `None` writes it as short as it is, up to five.
    pub decimals: Option<u8>,
    /// Leave out a label that would cover one drawn before it.
    pub avoid_overlap: bool,
    /// How far the label is moved from where [`PointLabels::at`] puts it, to the right and
    /// upward, in percent of its size.
    pub offset: (i16, i16),
    /// `None`: the default font.
    pub font: Option<Font>,
    /// Counter-clockwise, in degrees.
    pub rotation: i16,
    /// The rows labelled, from 0 and ascending; empty labels every point.
    pub rows: Vec<usize>,
}

impl PointLabels {
    pub fn new(from: LabelFrom) -> PointLabels {
        PointLabels {
            from,
            at: LabelAt::Above,
            size: 10.0,
            color: None,
            decimals: None,
            avoid_overlap: false,
            offset: (0, 0),
            font: None,
            rotation: 0,
            rows: Vec::new(),
        }
    }
}

/// What a [`PlotKind::Box`] plot draws of its column (Origin's box chart "type").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BoxForm {
    /// Box from the 25th to the 75th percentile, median line, whiskers within 1.5 IQR.
    #[default]
    Box,
    /// The same box with whiskers at the mean plus and minus one standard deviation.
    BoxSd,
    /// Every value as a symbol, no box.
    Data,
    /// A column up to the mean, with a standard deviation whisker.
    Column,
    /// A symbol at the mean.
    Mean,
    /// A symbol at the mean with a standard deviation whisker.
    MeanSd,
    /// A symbol at the mean with a standard error whisker.
    MeanSe,
    /// A box chart whose settings are in an older form that is not read: a box whose lines
    /// keep the plot's colour.
    Plain,
}

/// How a box chart takes its percentiles between two values (Origin's "Interpolation of
/// Quantiles"). The other rules Origin offers have not been seen in a file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BoxQuartiles {
    /// Empirical distribution with averaging, Origin's default and the statistics panel's.
    #[default]
    Averaging,
    /// Weighted average right: linear interpolation at position `(n + 1) p`.
    WeightedRight,
}

/// How a plot's drop lines are drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct DropLines {
    /// Each line ends at the next plot's point of the same x, not at the axis.
    pub to_next: bool,
    pub width: f64,
    /// `None`: the plot's colour.
    pub color: Option<Rgba>,
    /// Dash lengths; empty is solid.
    pub dash: Vec<f64>,
}

/// How a plot's error bars are drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ErrorBar {
    /// Line width in points.
    pub width: f64,
    /// Whole length of the cap in points.
    pub cap: f64,
    /// `None`: the plot's colour.
    pub color: Option<Rgba>,
    /// The area between the values minus and plus the errors, filled (Origin's "Fill Area" of
    /// an error bar); `None` for bars alone. A `width` of 0 then draws no bars.
    pub band: Option<AreaFill>,
}

/// A fill pattern of lines (Origin's "Pattern" of a column's fill).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hatch {
    /// Both diagonals instead of the rising one.
    pub cross: bool,
    /// The lines' colour; `None` for Origin's automatic one, drawn grey.
    pub color: Option<Rgba>,
}

/// Symbol sizes and colours that columns give row by row (Origin's "Size from column"),
/// resolved when the plot is drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct ByColumn {
    /// The column of sizes; [`PlotStyle::symbol_size`] is then the points per unit of it.
    pub size: Option<ColumnRef>,
    /// The column of values and the levels that colour them.
    pub color: Option<(ColumnRef, ColorMap)>,
}

/// The colours one point of a plot is drawn in instead of the plot's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PointStyle {
    /// The point's row, counted from 0 like [`Plot::rows`].
    pub row: usize,
    /// Symbol colour; `None` keeps the plot's.
    pub color: Option<Rgba>,
    /// Fill of a column or bar; `None` keeps the plot's.
    pub fill: Option<Rgba>,
    /// Whether the point's symbol is open; `None` keeps the plot's.
    pub hollow: Option<bool>,
    /// Symbol size in points; `None` keeps the plot's.
    pub size: Option<f64>,
}

/// How a plot's line joins its points (Origin's "Connect" in Plot Details).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Connect {
    /// Straight segments.
    #[default]
    Straight,
    /// No line: only the symbols.
    NoLine,
    /// A smooth curve through every point.
    Spline,
    /// A smooth curve the points pull on (a cubic B-spline with the points as control points):
    /// it passes through the first and last point only.
    BSpline,
    /// Cubic Bezier pieces: points 0 to 3, 3 to 6, ...; the two between are control points.
    Bezier,
    /// A smooth curve through every point that does not swing out at an outlier (Akima's
    /// method; Origin's "Akima Spline" and "Modified Bezier").
    Akima,
    /// Horizontal, then vertical, to each next point.
    StepHorizontal,
    /// Vertical, then horizontal.
    StepVertical,
    /// Horizontal to the middle between two points, vertical, horizontal.
    StepHorizontalCenter,
    /// Vertical to the middle, horizontal, vertical.
    StepVerticalCenter,
    /// Separate segments from point 1 to 2, 3 to 4, ...
    Segments2,
    /// Separate polylines through points 1 to 3, 4 to 6, ...
    Segments3,
}

/// A font a file names for a text, an axis title or tick labels. `None` where a model field
/// holds it is the default font, which is drawn in the sans family like Arial.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Font {
    Arial,
    TimesNewRoman,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextLabel {
    /// Origin rich-text escape syntax, see [`Axis::title`]. In a legend, `\l(n)` draws the
    /// line and symbol of plot `n` (counted from 1) and `%(n)` stands for that plot's name in
    /// the legend (its column's comments, else long name, else short name). An empty legend text lists
    /// every plot.
    pub text: String,
    /// Where the text starts: the top-left corner of the text before it is rotated (for a
    /// legend, of its box), as a fraction of the layer frame from its top-left corner (`0, 0`)
    /// to its bottom-right corner (`1, 1`); values outside `0..=1` lie outside the frame. Like
    /// Origin, the label stays at its place on the page when an axis range changes.
    pub x: f64,
    pub y: f64,
    /// Font size in points; `0` means the default.
    pub size: f64,
    /// Counter-clockwise, in degrees, around the start point.
    pub rotation: f64,
    pub color: Rgba,
    pub font: Option<Font>,
    /// The box around the text as stored. `None` draws a legend in the usual box (a thin grey
    /// line, white fill) and any other text without one.
    pub frame: Option<TextFrame>,
    /// For a legend: the length of its line samples relative to the usual one, and their line
    /// width relative to the plot's (Origin's legend "Symbol" length and line width in percent,
    /// divided by 100). `0` means `1`.
    pub sample_length: f64,
    pub sample_width: f64,
}

/// The outline and fill of a text's box (Origin's text "Border" and "Background").
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextFrame {
    /// Outline colour; `None` draws no outline.
    pub border: Option<Rgba>,
    /// Outline width in points.
    pub width: f64,
    /// Fill; `None` leaves the box clear.
    pub fill: Option<Rgba>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_is_compared_by_bits() {
        assert!(is_missing(MISSING));
        assert!(!is_missing(f64::NAN));
        assert!(!is_missing(-1.234_567_89e-300 * (1.0 + f64::EPSILON)));
    }

    #[test]
    fn a_mask_is_a_sorted_set_of_rows() {
        let m = Mask::new(vec![7, 3, 7, 11]);
        assert_eq!(m.rows(), &[3, 7, 11]);
        assert_eq!(m.count(), 3);
        assert!(m.contains(7) && !m.contains(8));
        assert_eq!(m.count_in(4..11), 1);
        assert_eq!(m.count_in(0..100), 3);
        assert!(!m.is_unreadable());
        assert!(Mask::unreadable().is_unreadable() && Mask::unreadable().is_empty());
    }
}
