//! Saving worksheet and graph edits into the Origin file. Pure apart from the file helpers at
//! the end: no drawing, no window.
//!
//! Save does not replay the undo history. It compares each worksheet as it is now with the
//! same worksheet as the file holds it, and turns the net difference into the edits
//! [`ProjectEdit`] knows (`docs/saving.md`): a block of rows inserted or deleted, a column's
//! values, its designation, its labels, a column added at the end, a column deleted. The axes
//! of the file's own graphs are compared the same way: range, scale, major step, minor ticks
//! and title. Whatever the writer refuses is collected with its reason, and then nothing is
//! written.
//!
//! What a copy without the refused changes leaves out is a whole sheet, never part of one: a
//! row insertion refused in one column but written in the next would shift one against the
//! other.

use exodus_model::{
    Axis, Cell, Column, ColumnData, ColumnRef, Connect, Designation, Folder, Graph, Plot, PlotKind,
    Project, Rgba, Scale, SetFormula, Symbol, Window, WindowId, Worksheet, is_missing,
};
use exodus_opj::has_fill_field;
use exodus_opj::{ErrorKind, GraphAxis, ProjectEdit};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// One edit of the file.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    InsertRows {
        book: String,
        book_id: WindowId,
        sheet: String,
        at: usize,
        count: usize,
    },
    DeleteRows {
        book: String,
        book_id: WindowId,
        sheet: String,
        at: usize,
        count: usize,
    },
    /// The column's cells become `data` (written only where the file still differs).
    Values {
        col: ColumnRef,
        data: ColumnData,
    },
    /// The column's masked rows become `rows` (written only where the file still differs).
    Mask {
        col: ColumnRef,
        rows: Vec<u32>,
    },
    Designation {
        col: ColumnRef,
        to: Designation,
    },
    /// The column's width in its worksheet, in the file's unit.
    Width {
        col: ColumnRef,
        to: u16,
    },
    /// Long name, units, comments: `None` keeps it.
    Label {
        col: ColumnRef,
        long_name: Option<String>,
        units: Option<String>,
        comments: Option<String>,
    },
    /// A column added at the end of a sheet, with its cells, designation and labels.
    AddColumn {
        book: String,
        book_id: WindowId,
        sheet: String,
        column: Column,
    },
    DeleteColumn {
        col: ColumnRef,
    },
    /// The sheet's columns in the order `order`.
    MoveColumns {
        book: String,
        book_id: WindowId,
        sheet: String,
        order: Vec<String>,
    },
    /// The column's formula (`None`: it has none any more).
    Formula {
        col: ColumnRef,
        formula: Option<Box<SetFormula>>,
    },
    /// A workbook made in the window, in the folder `folder` (names from the root).
    NewBook {
        book: String,
        label: String,
        folder: Vec<String>,
        sheets: Vec<Worksheet>,
    },
    /// A sheet added to a workbook the file holds.
    NewSheet {
        book: String,
        book_id: WindowId,
        sheet: Worksheet,
    },
    /// A graph the file does not hold, in the folder `folder` (`savegraph.rs`).
    NewGraph {
        graph: Box<Graph>,
        folder: Vec<String>,
    },
    /// A matrix the file does not hold, in the folder `folder` (`savegraph.rs`).
    NewMatrix {
        book: Box<exodus_model::MatrixBook>,
        folder: Vec<String>,
    },
    /// A layer the graph in the file does not have, at its end; `legend` is the new legend
    /// text of the layer it is linked to, when that legend names the new layer's plots.
    AddLayer {
        graph: String,
        graph_id: WindowId,
        layer: Box<exodus_model::Layer>,
        legend: Option<String>,
    },
    /// The last layer of a graph the file holds goes.
    DeleteLayer {
        graph: String,
        graph_id: WindowId,
        layer: usize,
    },
    /// One field of an axis of a graph the file holds.
    Axis {
        graph: String,
        graph_id: WindowId,
        layer: usize,
        axis: GraphAxis,
        change: AxisChange,
    },
    /// One style field of a plot of a graph the file holds, the plot by its place in the file's
    /// layer (`name` is its dataset, for messages).
    Plot {
        graph: String,
        graph_id: WindowId,
        layer: usize,
        plot: usize,
        name: String,
        change: PlotChange,
    },
    /// A text or the legend of a layer of a graph the file holds, added, changed or deleted
    /// (`objects.rs`). Texts are by their place among the layer's texts at that step: the
    /// steps of one layer run deletions first (highest place first), then changes, then adds.
    Text {
        graph: String,
        graph_id: WindowId,
        layer: usize,
        op: TextOp,
    },
    /// The page, a layer's frame, a text's look or a drawn object (`figsave.rs`).
    Figure {
        graph: String,
        graph_id: WindowId,
        layer: usize,
        op: crate::figsave::FigureOp,
    },
}

/// One change of a text or the legend of a layer.
#[derive(Clone, Debug, PartialEq)]
pub enum TextOp {
    Add(exodus_model::TextLabel),
    Delete(usize),
    Text(usize, String),
    Move(usize, f64, f64),
    Size(usize, f64),
    AddLegend(exodus_model::TextLabel),
    DeleteLegend,
    LegendText(String),
    LegendMove(f64, f64),
    LegendSize(f64),
}

/// A change of one style field of a plot, as the plot style editor makes them.
#[derive(Clone, Debug, PartialEq)]
pub enum PlotChange {
    Color(Rgba),
    /// Other colours for the levels of a colour-mapped plot.
    ColorMap(Box<exodus_model::ColorMap>),
    /// Line width in points.
    Width(f64),
    /// Origin's line style code, 0 to 7.
    Line(u8),
    Symbol(Symbol),
    /// Symbol size in points.
    Size(f64),
    SymbolColor(Rgba),
    /// Fill of columns, bars and boxes.
    Fill(Rgba),
    /// Edge width of open symbols in points.
    SymbolEdge(f64),
    ErrorBars(exodus_model::ErrorBar),
    /// Swapped with the plot at this place.
    MoveTo(usize),
    /// Other columns: x, y, y error.
    Data(Box<Plot>),
    Hide,
    /// The curve of a removed fit: its record goes, so that its workbook can go too.
    Delete,
    /// The plot's type (the style that follows is compared against `restyle_for_kind`).
    Kind(PlotKind),
    /// How the line runs: none, straight, steps, splines.
    Connect(Connect),
    /// Open or solid symbols.
    Hollow(bool),
    /// A plot only the window has: shown again when the layer keeps a hidden one of the same
    /// data, else added from its worksheet columns. The writer says which (`ProjectEdit`).
    Add(Box<Plot>),
}

/// A change of one axis field, as the axis inspector makes them.
#[derive(Clone, Debug, PartialEq)]
pub enum AxisChange {
    Range(f64, f64),
    Scale(Scale),
    /// `None`: automatic.
    Step(Option<f64>),
    Minor(u32),
    Title(String),
    /// Tick label and title font sizes in points.
    LabelSize(f64),
    /// Tick label angle in degrees.
    LabelRotation(f64),
    /// Width of the axis line and ticks in points.
    LineWidth(f64),
    LineColor(exodus_model::Rgba),
    LabelColor(exodus_model::Rgba),
    TitleColor(exodus_model::Rgba),
    TitleSize(f64),
    Notation(exodus_model::Notation),
    Decimals(Option<u8>),
    /// The divide-by factor of the tick labels; `None`: none.
    Factor(Option<f64>),
    /// The tick marks of the axis's own line or, with `opposite`, of the line across the frame
    /// and whether that one is shown.
    Line {
        opposite: bool,
        line: exodus_model::AxisLine,
    },
    TickLength(f64),
    Grid {
        major: bool,
        grid: exodus_model::GridLine,
    },
    BreakAdd(f64, f64),
    /// By its place among the breaks the axis shows when the step runs.
    BreakRemove(usize),
    /// `None`: the default font.
    TitleFont(Option<exodus_model::Font>),
    LabelFont(Option<exodus_model::Font>),
}

impl Step {
    /// The sheet the step is in: its book by id, with the names.
    pub fn key(&self) -> SheetKey {
        let id = match self {
            Step::InsertRows { book_id, .. }
            | Step::DeleteRows { book_id, .. }
            | Step::AddColumn { book_id, .. }
            | Step::MoveColumns { book_id, .. }
            | Step::NewSheet { book_id, .. } => *book_id,
            Step::NewBook { .. } => WindowId::NONE,
            Step::NewGraph { graph, .. } => graph.id,
            Step::NewMatrix { book, .. } => book.id,
            Step::Values { col, .. }
            | Step::Mask { col, .. }
            | Step::Designation { col, .. }
            | Step::Width { col, .. }
            | Step::Label { col, .. }
            | Step::DeleteColumn { col }
            | Step::Formula { col, .. } => col.book_id,
            Step::Axis { graph_id, .. }
            | Step::Plot { graph_id, .. }
            | Step::Text { graph_id, .. }
            | Step::Figure { graph_id, .. }
            | Step::AddLayer { graph_id, .. }
            | Step::DeleteLayer { graph_id, .. } => *graph_id,
        };
        let (b, s) = self.sheet();
        (id, b.to_string(), s.to_string())
    }

    /// The names of the workbook and sheet the step is in.
    pub fn sheet(&self) -> (&str, &str) {
        match self {
            Step::InsertRows { book, sheet, .. }
            | Step::DeleteRows { book, sheet, .. }
            | Step::AddColumn { book, sheet, .. }
            | Step::MoveColumns { book, sheet, .. } => (book, sheet),
            Step::NewBook { book, .. } => (book, ""),
            Step::NewGraph { graph, .. } => (&graph.name, ""),
            Step::NewMatrix { book, .. } => (&book.name, ""),
            Step::NewSheet { book, sheet, .. } => (book, &sheet.name),
            Step::Values { col, .. }
            | Step::Mask { col, .. }
            | Step::Designation { col, .. }
            | Step::Width { col, .. }
            | Step::Label { col, .. }
            | Step::DeleteColumn { col }
            | Step::Formula { col, .. } => (&col.book, &col.sheet),
            Step::Axis { graph, .. }
            | Step::Plot { graph, .. }
            | Step::Text { graph, .. }
            | Step::Figure { graph, .. }
            | Step::AddLayer { graph, .. }
            | Step::DeleteLayer { graph, .. } => (graph, ""),
        }
    }

    /// What the step is about and what it changes, for the person: ("Column C in Book1,
    /// Sheet1", "values").
    pub fn describe(&self) -> (String, String) {
        let (book, sheet) = self.sheet();
        let place = if sheet.is_empty() {
            book.to_string()
        } else {
            format!("{book}, {sheet}")
        };
        let col = |c: &ColumnRef| format!("Column {} in {place}", c.column);
        match self {
            Step::NewGraph { .. } => (place.clone(), "new graph".into()),
            Step::AddLayer { .. } => (place.clone(), "new layer".into()),
            Step::DeleteLayer { layer, .. } => {
                (place.clone(), format!("layer {} removed", layer + 1))
            }
            Step::NewMatrix { .. } => (place.clone(), "new matrix".into()),
            Step::InsertRows { at, count, .. } => (
                place.clone(),
                format!("{} inserted at row {}", rows_text(*count), at + 1),
            ),
            Step::DeleteRows { at, count, .. } => (
                place.clone(),
                format!("{} deleted from row {}", rows_text(*count), at + 1),
            ),
            Step::Values { col: c, .. } => (col(c), "cell values".into()),
            Step::Mask { col: c, .. } => (col(c), "masked cells".into()),
            Step::Width { col: c, .. } => (col(c), "column width".into()),
            Step::Designation { col: c, to } => {
                (col(c), format!("designation {}", designation_name(*to)))
            }
            Step::Label {
                col: c,
                long_name,
                units,
                comments,
            } => {
                let what: Vec<&str> = [
                    long_name.as_ref().map(|_| "long name"),
                    units.as_ref().map(|_| "units"),
                    comments.as_ref().map(|_| "comments"),
                ]
                .into_iter()
                .flatten()
                .collect();
                (col(c), what.join(", "))
            }
            Step::AddColumn { column, .. } => (
                format!("Column {} in {place}", column.name),
                "new column".into(),
            ),
            Step::DeleteColumn { col: c } => (col(c), "column deleted".into()),
            Step::MoveColumns { .. } => (place.clone(), "column order".into()),
            Step::Formula { col: c, .. } => (col(c), "column formula".into()),
            Step::NewBook { sheets, .. } => (
                place.clone(),
                format!(
                    "new workbook with {} sheet{}",
                    sheets.len(),
                    if sheets.len() == 1 { "" } else { "s" }
                ),
            ),
            Step::NewSheet { .. } => (place.clone(), "new sheet".into()),
            Step::Axis {
                graph,
                layer,
                axis,
                change,
                ..
            } => {
                let name = if *axis == GraphAxis::X { "X" } else { "Y" };
                let layer = if *layer > 0 {
                    format!(", layer {}", layer + 1)
                } else {
                    String::new()
                };
                let what = match change {
                    AxisChange::Range(..) => "range",
                    AxisChange::Scale(_) => "scale",
                    AxisChange::Step(_) => "major step",
                    AxisChange::Minor(_) => "minor ticks",
                    AxisChange::Title(_) => "title",
                    AxisChange::LabelSize(_) => "tick label size",
                    AxisChange::LineWidth(_) => "axis width",
                    AxisChange::LineColor(_) => "axis colour",
                    AxisChange::LabelColor(_) => "number colour",
                    AxisChange::TitleColor(_) => "title colour",
                    AxisChange::LabelRotation(_) => "tick label angle",
                    AxisChange::TitleSize(_) => "title size",
                    AxisChange::TitleFont(_) => "title font",
                    AxisChange::LabelFont(_) => "tick label font",
                    AxisChange::Notation(_) => "tick label format",
                    AxisChange::Decimals(_) => "decimal places",
                    AxisChange::Factor(_) => "divide-by factor",
                    AxisChange::Line {
                        opposite: false, ..
                    } => "tick marks",
                    AxisChange::Line { opposite: true, .. } => "opposite axis",
                    AxisChange::TickLength(_) => "tick length",
                    AxisChange::Grid { major: true, .. } => "major grid",
                    AxisChange::Grid { major: false, .. } => "minor grid",
                    AxisChange::BreakAdd(..) => "break added",
                    AxisChange::BreakRemove(_) => "break removed",
                };
                (format!("{name} axis of {graph}{layer}"), what.into())
            }
            Step::Plot {
                graph,
                layer,
                name,
                change,
                ..
            } => {
                let layer = if *layer > 0 {
                    format!(", layer {}", layer + 1)
                } else {
                    String::new()
                };
                let what = match change {
                    PlotChange::Color(_) => "colour",
                    PlotChange::ColorMap(_) => "colour map",
                    PlotChange::Width(_) => "line width",
                    PlotChange::Line(_) => "line style",
                    PlotChange::Symbol(_) => "symbol",
                    PlotChange::Size(_) => "symbol size",
                    PlotChange::SymbolColor(_) => "symbol colour",
                    PlotChange::Fill(_) => "fill colour",
                    PlotChange::SymbolEdge(_) => "symbol edge width",
                    PlotChange::ErrorBars(_) => "error bar style",
                    PlotChange::MoveTo(_) => "draw order",
                    PlotChange::Data(..) => "columns",
                    PlotChange::Hide => "plot hidden",
                    PlotChange::Delete => "plot removed",
                    PlotChange::Kind(_) => "plot type",
                    PlotChange::Connect(_) => "line connection",
                    PlotChange::Hollow(_) => "hollow symbols",
                    PlotChange::Add(_) => "plot added",
                };
                (format!("Plot {name} of {graph}{layer}"), what.into())
            }
            Step::Text {
                graph, layer, op, ..
            } => {
                let layer = if *layer > 0 {
                    format!(", layer {}", layer + 1)
                } else {
                    String::new()
                };
                let (what, of) = match op {
                    TextOp::Add(_) => ("text added", "Text"),
                    TextOp::Delete(_) => ("text deleted", "Text"),
                    TextOp::Text(..) => ("text changed", "Text"),
                    TextOp::Move(..) => ("text moved", "Text"),
                    TextOp::Size(..) => ("text size", "Text"),
                    TextOp::AddLegend(_) => ("legend added", "Legend"),
                    TextOp::DeleteLegend => ("legend deleted", "Legend"),
                    TextOp::LegendText(_) => ("legend text", "Legend"),
                    TextOp::LegendMove(..) => ("legend moved", "Legend"),
                    TextOp::LegendSize(_) => ("legend size", "Legend"),
                };
                (format!("{of} of {graph}{layer}"), what.into())
            }
            Step::Figure {
                graph, layer, op, ..
            } => {
                let layer = if *layer > 0 {
                    format!(", layer {}", layer + 1)
                } else {
                    String::new()
                };
                let (of, what) = op.describe();
                (format!("{of} of {graph}{layer}"), what.into())
            }
        }
    }
}

fn rows_text(n: usize) -> String {
    if n == 1 {
        "1 row".into()
    } else {
        format!("{n} rows")
    }
}

fn designation_name(d: Designation) -> &'static str {
    match d {
        Designation::X => "X",
        Designation::Y => "Y",
        Designation::Z => "Z",
        Designation::XError => "X Error",
        Designation::YError => "Y Error",
        Designation::Label => "Label",
        Designation::Disregard => "Disregard",
    }
}

/// A change that is not written, and why, in the person's words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    /// "Column C in Book1, Sheet1".
    pub subject: String,
    /// "cell values".
    pub change: String,
    pub why: String,
}

/// The net change of the worksheets and of the file's graphs' axes: the steps, and the changes
/// no step can express.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub steps: Vec<Step>,
    /// Changes the writer has no edit for, each with the sheet it is in.
    pub unwritable: Vec<(SheetKey, Refused)>,
}

/// Every workbook, in tree order. A file can hold two of one name (a book of loose datasets
/// and the worksheet, `18937854__Peak_fitting_all_data_-_OLK.opju`: two `Book2`), so books are
/// matched by their window id ([`WindowId`]); books without one (made in memory) by name and
/// by which of that name they are.
fn books<'a>(f: &'a Folder, out: &mut Vec<&'a exodus_model::Workbook>) {
    for w in &f.windows {
        if let Window::Workbook(b) = w {
            out.push(b);
        }
    }
    for s in &f.folders {
        books(s, out);
    }
}

/// Every (book id, sheet name) pair of the project's workbooks.
pub fn sheet_names(p: &Project) -> BTreeSet<(WindowId, String)> {
    let mut all = Vec::new();
    books(&p.root, &mut all);
    all.iter()
        .flat_map(|b| b.sheets.iter().map(|s| (b.id, s.name.clone())))
        .collect()
}

/// Every graph, in tree order.
fn graphs<'a>(f: &'a Folder, out: &mut Vec<&'a Graph>) {
    for w in &f.windows {
        if let Window::Graph(g) = w {
            out.push(g);
        }
    }
    for s in &f.folders {
        graphs(s, out);
    }
}

/// The axis fields the inspector edits that differ from `old` to `new`, as steps. Numbers
/// compare bit for bit.
fn axis_steps(graph: &Graph, layer: usize, axis: GraphAxis, old: &Axis, new: &Axis) -> Vec<Step> {
    let bits = |v: Option<f64>| v.map(f64::to_bits);
    let mut changes = Vec::new();
    if old.from.to_bits() != new.from.to_bits() || old.to.to_bits() != new.to.to_bits() {
        changes.push(AxisChange::Range(new.from, new.to));
    }
    if old.scale != new.scale {
        changes.push(AxisChange::Scale(new.scale));
    }
    if bits(old.major_step) != bits(new.major_step) {
        changes.push(AxisChange::Step(new.major_step));
    }
    if old.minor_count != new.minor_count {
        changes.push(AxisChange::Minor(new.minor_count));
    }
    if old.title != new.title {
        changes.push(AxisChange::Title(new.title.clone()));
    }
    let fbits = |v: f64| v.to_bits();
    if fbits(old.label_size) != fbits(new.label_size) {
        changes.push(AxisChange::LabelSize(new.label_size));
    }
    if fbits(old.label_rotation) != fbits(new.label_rotation) {
        changes.push(AxisChange::LabelRotation(new.label_rotation));
    }
    if fbits(old.line_width) != fbits(new.line_width) {
        changes.push(AxisChange::LineWidth(new.line_width));
    }
    // The line first: it keeps labels and a title that follow it, which the two after change.
    if old.color != new.color {
        changes.push(AxisChange::LineColor(new.color));
    }
    if old.label_color != new.label_color {
        changes.push(AxisChange::LabelColor(new.label_color));
    }
    if old.title_color != new.title_color {
        changes.push(AxisChange::TitleColor(new.title_color));
    }
    if fbits(old.title_size) != fbits(new.title_size) {
        changes.push(AxisChange::TitleSize(new.title_size));
    }
    if old.title_font != new.title_font {
        changes.push(AxisChange::TitleFont(new.title_font));
    }
    if old.label_font != new.label_font {
        changes.push(AxisChange::LabelFont(new.label_font));
    }
    if old.format.notation != new.format.notation {
        changes.push(AxisChange::Notation(new.format.notation));
    }
    if old.format.decimals != new.format.decimals {
        changes.push(AxisChange::Decimals(new.format.decimals));
    }
    if bits(old.factor) != bits(new.factor) {
        changes.push(AxisChange::Factor(new.factor));
    }
    for (opposite, a, b) in [
        (false, old.line, new.line),
        (true, old.opposite, new.opposite),
    ] {
        if a != b {
            changes.push(AxisChange::Line { opposite, line: b });
        }
    }
    if fbits(old.tick_length) != fbits(new.tick_length) {
        changes.push(AxisChange::TickLength(new.tick_length));
    }
    for (major, a, b) in [
        (true, old.grid_major, new.grid_major),
        (false, old.grid_minor, new.grid_minor),
    ] {
        if a != b {
            changes.push(AxisChange::Grid { major, grid: b });
        }
    }
    // Breaks the window dropped go first, highest first (each place is the one the file has
    // when its step runs), those it added last.
    let key = |b: &exodus_model::AxisBreak| (b.from.to_bits(), b.to.to_bits());
    let mut ordered: Vec<AxisChange> = old
        .breaks
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, b)| !new.breaks.iter().any(|n| key(n) == key(b)))
        .map(|(i, _)| AxisChange::BreakRemove(i))
        .collect();
    ordered.extend(changes);
    ordered.extend(
        new.breaks
            .iter()
            .filter(|n| !old.breaks.iter().any(|b| key(b) == key(n)))
            .map(|n| AxisChange::BreakAdd(n.from, n.to)),
    );
    ordered
        .into_iter()
        .map(|change| Step::Axis {
            graph: graph.name.clone(),
            graph_id: graph.id,
            layer,
            axis,
            change,
        })
        .collect()
}

/// The steps that turn the style of `op` into that of `np`, and what no step carries.
fn style_changes(op: &Plot, np: &Plot) -> (Vec<PlotChange>, Vec<String>) {
    use exodus_model::plotkind::restyle_for_kind;
    let (mut steps, mut bad) = (Vec::new(), Vec::new());
    if np.kind != op.kind {
        steps.push(PlotChange::Kind(np.kind));
    }
    let a = &restyle_for_kind(&op.style, op.kind, np.kind);
    let b = &np.style;
    let far = |x: f64, y: f64| (x - y).abs() > 0.004;
    if a.connect != b.connect {
        steps.push(PlotChange::Connect(b.connect));
    }
    if a.color != b.color {
        steps.push(PlotChange::Color(b.color));
    }
    if a.color_map != b.color_map
        && let Some(map) = &b.color_map
    {
        steps.push(PlotChange::ColorMap(Box::new(map.clone())));
    }
    if a.symbol_color != b.symbol_color {
        steps.push(PlotChange::SymbolColor(b.symbol_color.unwrap_or(b.color)));
    }
    if far(a.line_width, b.line_width) {
        steps.push(PlotChange::Width(b.line_width));
    }
    if crate::plotstyle::dash_code(a) != crate::plotstyle::dash_code(b) {
        match crate::plotstyle::dash_code(b) {
            Some(c) => steps.push(PlotChange::Line(c)),
            None => bad.push(format!("the line style of plot {}", op.name)),
        }
    }
    if a.symbol != b.symbol {
        steps.push(PlotChange::Symbol(b.symbol));
    }
    // The size and filling of a symbol no plot of the type draws mean nothing.
    let no_symbol = b.symbol == Symbol::None && !exodus_model::plotkind::draws_symbols(np.kind);
    if far(a.symbol_size, b.symbol_size) && !no_symbol {
        steps.push(PlotChange::Size(b.symbol_size));
    }
    if a.symbol_hollow != b.symbol_hollow && !no_symbol {
        steps.push(PlotChange::Hollow(b.symbol_hollow));
    }
    if a.fill != b.fill
        && has_fill_field(np.kind)
        && let Some(c) = b.fill
    {
        steps.push(PlotChange::Fill(c));
    }
    if a.symbol_edge != b.symbol_edge
        && let Some(e) = b.symbol_edge
    {
        steps.push(PlotChange::SymbolEdge(e));
    }
    if a.error_bar != b.error_bar
        && let Some(e) = b.error_bar
    {
        steps.push(PlotChange::ErrorBars(e));
    }
    (steps, bad)
}

/// The moves and column changes between the file's plots and the window's, applied to `old`.
/// Only where the number of plots is the same: a plot whose columns no plot of the file draws
/// takes them in place, and a reorder becomes swaps of neighbours.
fn order_and_data(graph: &Graph, layer: usize, old: &mut [Plot], new: &[Plot]) -> Vec<Step> {
    let mut steps = Vec::new();
    if old.len() != new.len() {
        return steps;
    }
    let id = |p: &Plot| (p.name.clone(), p.x.clone(), p.y.clone(), p.y_error.clone());
    let step = |plot: usize, name: &str, change| Step::Plot {
        graph: graph.name.clone(),
        graph_id: graph.id,
        layer,
        plot,
        name: name.to_string(),
        change,
    };
    let count = |v: &[Plot], p: &Plot| v.iter().filter(|q| id(q) == id(p)).count();
    // A plot the window has on other columns: paired with the window's plot of the same type
    // and style that no plot of the file draws.
    let mut fresh: Vec<&Plot> = new
        .iter()
        .filter(|p| count(old, p) == 0 && p.function.is_none())
        .collect();
    // Which plots' data the window no longer draws is decided before any is rebound.
    let gone: Vec<bool> = old.iter().map(|p| count(new, p) == 0).collect();
    for (i, (o, gone)) in old.iter_mut().zip(gone).enumerate() {
        if !gone {
            continue;
        }
        let Some(k) = fresh
            .iter()
            .position(|n| n.kind == o.kind && n.style == o.style)
        else {
            continue;
        };
        let n = fresh.remove(k);
        let change = PlotChange::Data(Box::new(n.clone()));
        steps.push(step(i, &o.name, change));
        (o.name, o.x, o.y, o.y_error) =
            (n.name.clone(), n.x.clone(), n.y.clone(), n.y_error.clone());
    }
    // Then the order, where the same data is drawn.
    if old.iter().all(|p| count(old, p) == count(new, p)) {
        for (at, want) in new.iter().enumerate() {
            let Some(mut from) = (at..old.len()).find(|&k| id(&old[k]) == id(want)) else {
                break;
            };
            while from > at {
                steps.push(step(from, &old[from].name, PlotChange::MoveTo(from - 1)));
                old.swap(from, from - 1);
                from -= 1;
            }
        }
    }
    steps
}

/// The style steps of one layer: per plot the type when it changed, then the fields the plot
/// style editor changes (compared with the style the type change gives, `restyle_for_kind`, so
/// no field is written twice), then the plots left out, from the highest place down (so each
/// place is the one the file has when its step runs), then the plots only the window has. Plots
/// are matched by name in order, as the writer finds them; a plot only the window has is shown
/// or added when `known` says its data is in the file (the curves of fits are not, and are not
/// compared). Fields no step carries and that differ are returned as the reason the file cannot
/// take them.
fn plot_steps(
    graph: &Graph,
    layer: usize,
    old: &[Plot],
    new: &[Plot],
    known: &dyn Fn(&Plot) -> bool,
    leaving: &dyn Fn(&Plot) -> bool,
) -> (Vec<Step>, Vec<String>) {
    let (mut steps, mut hides, mut adds, mut bad) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    // Plots that changed places or columns first, so that what follows compares each plot of
    // the file with the one it became.
    let mut old = old.to_vec();
    steps.extend(order_and_data(graph, layer, &mut old, new));
    let old = &old[..];
    let mut matched = vec![false; new.len()];
    // Which plot of the window each plot of the file is: a plot that is unchanged first (two
    // plots of one dataset differ only in their style), then by name and data, then by name,
    // each in order.
    let mut assign: Vec<Option<usize>> = vec![None; old.len()];
    for (tier, same) in [
        (
            0,
            &(|o: &Plot, n: &Plot| o == n) as &dyn Fn(&Plot, &Plot) -> bool,
        ),
        (1, &|o: &Plot, n: &Plot| {
            o.name == n.name && o.y == n.y && o.x == n.x
        }),
        (2, &|o: &Plot, n: &Plot| {
            o.name == n.name
                || (!o.y.column.is_empty() && o.y == n.y && o.x == n.x && o.function == n.function)
        }),
    ] {
        let _ = tier;
        let mut from = 0;
        for (pi, op) in old.iter().enumerate() {
            if assign[pi].is_some() {
                continue;
            }
            if let Some(k) = (from..new.len()).find(|&k| !matched[k] && same(op, &new[k])) {
                assign[pi] = Some(k);
                matched[k] = true;
                from = k + 1;
            }
        }
    }
    for (pi, op) in old.iter().enumerate() {
        let step = |change| Step::Plot {
            graph: graph.name.clone(),
            graph_id: graph.id,
            layer,
            plot: pi,
            name: op.name.clone(),
            change,
        };
        let Some(k) = assign[pi] else {
            hides.push(step(if leaving(op) {
                PlotChange::Delete
            } else {
                PlotChange::Hide
            }));
            continue;
        };
        let (changes, unwritable) = style_changes(op, &new[k]);
        steps.extend(changes.into_iter().map(step));
        bad.extend(unwritable);
    }
    for (k, np) in new.iter().enumerate() {
        if !matched[k] && known(np) {
            adds.push(Step::Plot {
                graph: graph.name.clone(),
                graph_id: graph.id,
                layer,
                plot: k,
                name: np.name.clone(),
                change: PlotChange::Add(Box::new(np.clone())),
            });
        }
    }
    hides.reverse();
    steps.extend(hides);
    steps.extend(adds);
    (steps, bad)
}

/// Whether the worksheet column a plot draws is in `project`.
fn plot_data_in(project: &Project, p: &Plot) -> bool {
    let mut all = Vec::new();
    books(&project.root, &mut all);
    let has = |r: &ColumnRef| {
        all.iter().any(|b| {
            (if r.book_id.is_none() {
                b.name == r.book
            } else {
                b.id == r.book_id
            }) && b.sheets.iter().any(|s| {
                (r.sheet.is_empty() || s.name == r.sheet)
                    && s.columns.iter().any(|c| c.name == r.column)
            })
        })
    };
    p.function.is_none() && has(&p.y) && p.x.as_ref().is_none_or(has)
}

/// The axis steps and plot style steps of every graph the file holds, from the file (`base`) to
/// the window (`now`), and what the window changed that no step can carry. Graphs made here are
/// not in `base`. A plot added is one of the window's worksheet columns, of the file or of a
/// workbook made here (a fit's curve).
fn graph_steps(base: &Project, now: &Project) -> (Vec<Step>, Vec<(SheetKey, Refused)>) {
    let mut all = Vec::new();
    graphs(&base.root, &mut all);
    let (mut out, mut unwritable) = (Vec::new(), Vec::new());
    let leaving: Vec<String> = crate::savegraph::fit_gone(base, now)
        .into_iter()
        .filter_map(|id| base.root.window(id).map(|w| w.name().to_string()))
        .collect();
    for og in all {
        let Some(Window::Graph(ng)) = now.root.window(og.id) else {
            continue;
        };
        out.extend(crate::figsave::layout_steps(og, ng));
        // Layers the file's graph does not have. Their plots may look up columns made here.
        let mut added = Vec::new();
        let mut named: Vec<usize> = Vec::new();
        for (li, l) in ng.layers.iter().enumerate().skip(og.layers.len()) {
            let legend = l.link.and_then(|k| {
                let text = &ng.layers.get(k.layer)?.legend.as_ref()?.text;
                if !text.contains(&format!("\\l({}.", li + 1)) {
                    return None;
                }
                named.push(k.layer);
                Some(text.clone())
            });
            added.push(Step::AddLayer {
                graph: og.name.clone(),
                graph_id: og.id,
                layer: Box::new(l.clone()),
                legend,
            });
        }
        for (li, (ol, nl)) in og.layers.iter().zip(&ng.layers).enumerate() {
            out.extend(axis_steps(og, li, GraphAxis::X, &ol.x, &nl.x));
            out.extend(axis_steps(og, li, GraphAxis::Y, &ol.y, &nl.y));
            let (steps, bad) = plot_steps(
                og,
                li,
                &ol.plots,
                &nl.plots,
                &|p| plot_data_in(now, p),
                &|p| leaving.contains(&p.y.book),
            );
            // Hiding a plot renumbers the legend and texts that name plots; the writer does that
            // with the hide, so what the hide changes in them is no text edit of its own.
            let mut hidden: Vec<usize> = steps
                .iter()
                .filter_map(|s| match s {
                    Step::Plot {
                        plot,
                        change: PlotChange::Hide | PlotChange::Delete,
                        ..
                    } => Some(*plot),
                    _ => None,
                })
                .collect();
            hidden.sort_unstable_by(|a, b| b.cmp(a));
            out.extend(steps);
            let mut after_hides = ol.clone();
            if !hidden.is_empty() {
                let objs = hidden
                    .iter()
                    .fold(crate::objects::Objects::of(ol), |o, &pi| o.without_plot(pi));
                objs.put(&mut after_hides);
            }
            // The legend that names a new layer's plots is written with that layer.
            if named.contains(&li)
                && let (Some(a), Some(b)) = (after_hides.legend.as_mut(), nl.legend.as_ref())
            {
                a.text = b.text.clone();
            }
            if ol.link != nl.link {
                unwritable.push((
                    (og.id, og.name.clone(), String::new()),
                    Refused {
                        subject: format!("{}, layer {}", og.name, li + 1),
                        change: "what the layer is linked to".into(),
                        why: "the file writer does not store this yet".into(),
                    },
                ));
            }
            out.extend(crate::objects::text_steps(og, li, &after_hides, nl));
            out.extend(crate::figsave::shape_steps(og, li, &after_hides, nl));
            unwritable.extend(bad.into_iter().map(|what| {
                (
                    (og.id, og.name.clone(), String::new()),
                    Refused {
                        subject: format!("{}, layer {}", og.name, li + 1),
                        change: what,
                        why: "the file writer does not store this yet".into(),
                    },
                )
            }));
        }
        out.extend(added);
        for layer in (ng.layers.len()..og.layers.len()).rev() {
            out.push(Step::DeleteLayer {
                graph: og.name.clone(),
                graph_id: og.id,
                layer,
            });
        }
    }
    (out, unwritable)
}

/// The `k`-th workbook called `name` (from 0), in tree order.
fn nth_book<'a>(f: &'a Folder, name: &str, k: usize) -> Option<&'a exodus_model::Workbook> {
    let mut all = Vec::new();
    books(f, &mut all);
    all.into_iter().filter(|b| b.name == name).nth(k)
}

/// A column's cells as the file reads them back: numbers as numbers (compared bit for bit),
/// texts as texts, the empty cell as itself.
fn cells(d: &ColumnData) -> Vec<Cell> {
    match d {
        ColumnData::Numeric(v) => v.iter().map(|&x| Cell::Number(x)).collect(),
        ColumnData::Text(v) => v.iter().map(|s| Cell::Text(s.clone())).collect(),
        ColumnData::Mixed(v) => v.clone(),
    }
}

/// Whether a column's layout holds only one kind of "no value": a column of numbers only has
/// no empty cell (the missing value stands for it), a column of texts only no missing value
/// (the empty text stands for it). A Text & Numeric column keeps all three apart.
fn pure(d: &ColumnData) -> bool {
    !matches!(d, ColumnData::Mixed(_))
}

/// An empty cell, an empty text or Origin's missing value.
fn blank(c: &Cell) -> bool {
    match c {
        Cell::Empty => true,
        Cell::Text(s) => s.is_empty(),
        Cell::Number(x) => is_missing(*x),
    }
}

/// Two cells hold the same value: numbers bit for bit, texts as written, and an empty cell,
/// an empty text and the missing value each only themselves. With `loose` (one of the two
/// columns is [`pure`]) the three stand for each other, since that layout cannot tell them
/// apart (`docs/saving.md`, "Empty cells and missing values").
fn same_cell(a: &Cell, b: &Cell, loose: bool) -> bool {
    let strict = match (a, b) {
        (Cell::Number(x), Cell::Number(y)) => x.to_bits() == y.to_bits(),
        (Cell::Text(x), Cell::Text(y)) => x == y,
        (Cell::Empty, Cell::Empty) => true,
        _ => false,
    };
    strict || loose && blank(a) && blank(b)
}

/// Whether two columns hold the same cells, bit for bit.
pub fn same_data(a: &ColumnData, b: &ColumnData) -> bool {
    let loose = pure(a) || pure(b);
    let (a, b) = (cells(a), cells(b));
    a.len() == b.len() && a.iter().zip(&b).all(|(x, y)| same_cell(x, y, loose))
}

fn common_prefix(a: &[Cell], b: &[Cell], loose: bool) -> usize {
    a.iter()
        .zip(b)
        .take_while(|(x, y)| same_cell(x, y, loose))
        .count()
}

fn common_suffix(a: &[Cell], b: &[Cell], loose: bool) -> usize {
    a.iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| same_cell(x, y, loose))
        .count()
}

/// Where one block of `count` rows could have been inserted (`grow`) into `old` or deleted
/// from it to give `new`: the range of first rows that explain it, or `None`.
fn block_range(old: &[Cell], new: &[Cell], grow: bool, loose: bool) -> Option<(usize, usize)> {
    let (long, short) = if grow { (new, old) } else { (old, new) };
    let count = long.len().checked_sub(short.len()).filter(|&k| k > 0)?;
    let p = common_prefix(long, short, loose).min(short.len());
    let s = common_suffix(long, short, loose).min(short.len());
    // Row `a` works when everything before it is a common prefix and everything after the
    // block a common suffix.
    let lo = short.len().saturating_sub(s);
    (count > 0 && lo <= p).then_some((lo, p))
}

/// One block of rows inserted into or deleted from every column of a sheet that reaches it,
/// if that explains how the sheet's lengths changed: `(grow, at, count)`.
fn row_block(pairs: &[(&Column, &Column)]) -> Option<(bool, usize, usize)> {
    let changed: Vec<(Vec<Cell>, Vec<Cell>, bool)> = pairs
        .iter()
        .map(|(o, n)| {
            let loose = pure(&o.data) || pure(&n.data);
            (cells(&o.data), cells(&n.data), loose)
        })
        .filter(|(o, n, _)| o.len() != n.len())
        .collect();
    let (o0, n0, _) = changed.first()?;
    let grow = n0.len() > o0.len();
    let count = o0.len().abs_diff(n0.len());
    let (mut lo, mut hi) = (0usize, usize::MAX);
    for (o, n, loose) in &changed {
        if (n.len() > o.len()) != grow || o.len().abs_diff(n.len()) != count {
            return None;
        }
        let (a, b) = block_range(o, n, grow, *loose)?;
        lo = lo.max(a);
        hi = hi.min(b);
    }
    if lo > hi {
        return None;
    }
    // A column long enough to reach the block but not changed would not be explained.
    let reaches = |len: usize| if grow { len >= lo } else { len > lo };
    let unexplained = pairs.iter().any(|(o, n)| {
        let len = cells(&o.data).len();
        reaches(len) && same_data(&o.data, &n.data)
    });
    (!unexplained).then_some((grow, lo, count))
}

/// A sheet as the writer names it: its book's id, then book and sheet name (for messages).
pub type SheetKey = (WindowId, String, String);

const SHARED: &str = "two sheets of this book share this name, so the file cannot say which one the change belongs to";

/// The net change from `base` (the file as read) to `now` (the window's project), sheet by
/// sheet; workbooks only `now` has become new workbooks of the file.
pub fn plan(base: &Project, now: &Project) -> Plan {
    let mut out = Plan::default();
    let mut all = Vec::new();
    books(&base.root, &mut all);
    for (i, ob) in all.iter().enumerate() {
        // The same book in the window: by id (a file's books have one from the reader, and
        // two books of one name are two ids), else by name and rank.
        let nb = if ob.id.is_none() {
            let k = all[..i].iter().filter(|b| b.name == ob.name).count();
            nth_book(&now.root, &ob.name, k)
        } else {
            match now.root.window(ob.id) {
                Some(Window::Workbook(b)) => Some(b),
                _ => None,
            }
        };
        let Some(nb) = nb else {
            // A fit's workbook leaves after the steps ([`drop_windows`]).
            if crate::savegraph::fit_gone(base, now).contains(&ob.id) {
                continue;
            }
            // Undo after a save takes out a workbook the file now holds.
            if !ob.id.is_none() {
                out.unwritable.push((
                    (ob.id, ob.name.clone(), String::new()),
                    Refused {
                        subject: ob.name.clone(),
                        change: "the workbook taken out by Undo".into(),
                        why: "the writer cannot remove a window from a file".into(),
                    },
                ));
            }
            continue;
        };
        for (os, ns) in ob.sheets.iter().zip(&nb.sheets) {
            let key: SheetKey = (ob.id, ob.name.clone(), os.name.clone());
            let (book, sheet) = (ob.name.clone(), os.name.clone());
            let (steps, bad) = sheet_plan(&key, &os.columns, &ns.columns);
            if steps.is_empty() && bad.is_empty() {
                continue;
            }
            // The writer names a sheet in its book by name: a name the book holds twice
            // (sheets of an old `.opj` named "") could reach the other sheet, so a change to
            // either is refused.
            if ob.sheets.iter().filter(|s| s.name == os.name).count() > 1 {
                out.unwritable.push((
                    key,
                    Refused {
                        subject: format!("{book}, {sheet}"),
                        change: "sheet changes".into(),
                        why: SHARED.into(),
                    },
                ));
                continue;
            }
            out.steps.extend(steps);
            out.unwritable
                .extend(bad.into_iter().map(|r| (key.clone(), r)));
        }
    }
    new_book_steps(base, now, &mut out);
    removed_sheets(base, now, &mut out);
    for step in &out.steps {
        let sheets: &[Worksheet] = match step {
            Step::NewBook { sheets, .. } => sheets,
            Step::NewSheet { sheet, .. } => std::slice::from_ref(sheet),
            _ => continue,
        };
        if sheets
            .iter()
            .any(|s| s.columns.iter().any(|c| !c.mask.is_empty()))
        {
            out.unwritable.push((
                step.key(),
                Refused {
                    subject: step.describe().0,
                    change: "masked cells".into(),
                    why: "masked cells of a new sheet cannot be written yet; unmask them".into(),
                },
            ));
        }
    }
    let (steps, bad) = graph_steps(base, now);
    out.steps.extend(steps);
    out.unwritable.extend(bad);
    // Last, so that they may plot what the steps before add.
    let (steps, bad) = crate::savegraph::steps(base, now);
    out.steps.extend(steps);
    out.unwritable.extend(bad);
    out
}

/// A sheet of the file that the window no longer has (a peak table taken back after a save):
/// the writer cannot take a sheet out, so the save says so.
fn removed_sheets(base: &Project, now: &Project, out: &mut Plan) {
    let mut all = Vec::new();
    books(&base.root, &mut all);
    for ob in all.iter().filter(|b| !b.id.is_none()) {
        let Some(Window::Workbook(nb)) = now.root.window(ob.id) else {
            continue;
        };
        for os in ob.sheets.iter().skip(nb.sheets.len()) {
            out.unwritable.push((
                (ob.id, ob.name.clone(), os.name.clone()),
                Refused {
                    subject: format!("{}, {}", ob.name, os.name),
                    change: "sheet removed".into(),
                    why:
                        "a sheet the file holds cannot be removed from it yet; redo brings it back"
                            .into(),
                },
            ));
        }
    }
}

/// Workbooks made in the window, and sheets added to the file's workbooks.
fn new_book_steps(base: &Project, now: &Project, out: &mut Plan) {
    fn go(f: &Folder, path: &mut Vec<String>, base: &Project, now: &Project, out: &mut Plan) {
        for w in &f.windows {
            let Window::Workbook(b) = w else { continue };
            let known =
                !b.id.is_none() && matches!(base.root.window(b.id), Some(Window::Workbook(_)));
            if !known {
                out.steps.push(Step::NewBook {
                    book: b.name.clone(),
                    label: b.label.clone(),
                    // A folder only the window has (the fit folder) is not made: the
                    // workbook goes where the graph drawing it is.
                    folder: if has_folder(&base.root, path) {
                        path.clone()
                    } else {
                        folder_of_graph_drawing(base, now, b.id).unwrap_or_default()
                    },
                    sheets: b.sheets.clone(),
                });
            } else if let Some(Window::Workbook(ob)) = base.root.window(b.id) {
                for ns in b.sheets.iter().skip(ob.sheets.len()) {
                    out.steps.push(Step::NewSheet {
                        book: b.name.clone(),
                        book_id: b.id,
                        sheet: ns.clone(),
                    });
                }
            }
        }
        for s in &f.folders {
            path.push(s.name.clone());
            go(s, path, base, now, out);
            path.pop();
        }
    }
    go(&now.root, &mut Vec::new(), base, now, out);
}

fn has_folder(f: &Folder, path: &[String]) -> bool {
    path.split_first().is_none_or(|(n, rest)| {
        f.folders
            .iter()
            .any(|s| s.name == *n && has_folder(s, rest))
    })
}

/// The path in `base` of the folder holding the file's graph that draws from `book`.
fn folder_of_graph_drawing(base: &Project, now: &Project, book: WindowId) -> Option<Vec<String>> {
    let mut all = Vec::new();
    graphs(&now.root, &mut all);
    let graph = all
        .into_iter()
        .find(|g| {
            g.layers
                .iter()
                .any(|l| l.plots.iter().any(|p| p.y.book_id == book))
        })?
        .id;
    fn path(f: &Folder, id: WindowId) -> Option<Vec<String>> {
        if f.windows.iter().any(|w| w.id() == id) {
            return Some(Vec::new());
        }
        f.folders.iter().find_map(|s| {
            path(s, id).map(|mut p| {
                p.insert(0, s.name.clone());
                p
            })
        })
    }
    path(&base.root, graph)
}

/// The text the file should hold as the column's formula.
fn stored_formula(c: &Column) -> Option<String> {
    c.formula
        .as_deref()
        .filter(|f| !f.unsaved)
        .map(SetFormula::stored)
}

/// Why Save could not write the formula `now` has on column `col`, in the writer's words;
/// `None` when it can.
pub fn formula_refusal(
    bytes: &[u8],
    now: &Project,
    computed: &crate::links::Computed,
    col: &ColumnRef,
) -> Option<String> {
    let mut pe = match open(bytes.to_vec()) {
        Ok(pe) => pe,
        Err(why) => return Some(why),
    };
    let as_read = computed.as_in(now, &pe.original().project);
    let now = as_read.as_ref().unwrap_or(now);
    let base = &pe.original().project;
    let text = |p: &Project| column_now(p, col).and_then(stored_formula);
    if text(base) == text(now) {
        return None;
    }
    let plan = plan(base, now);
    let Some(at) = plan
        .steps
        .iter()
        .position(|s| matches!(s, Step::Formula { col: c, .. } if c == col))
    else {
        return Some("a formula in a workbook or sheet made here is not written yet".into());
    };
    apply(&mut pe, &plan, &BTreeSet::new())
        .into_iter()
        .find(|(i, _)| *i == at)
        .map(|(_, why)| plain(&why))
}

/// Why Save could not write the workbook `book`, made in the window, in the writer's words;
/// `None` when it can.
pub fn new_book_refusal(bytes: &[u8], now: &Project, book: &str) -> Option<String> {
    let mut pe = match open(bytes.to_vec()) {
        Ok(pe) => pe,
        Err(why) => return Some(why),
    };
    let plan = plan(&pe.original().project, now);
    let at = plan
        .steps
        .iter()
        .position(|s| matches!(s, Step::NewBook { book: b, .. } if b == book))?;
    apply(&mut pe, &plan, &BTreeSet::new())
        .into_iter()
        .find(|(i, _)| *i == at)
        .map(|(_, why)| plain(&why))
}

/// The steps of one sheet, from its columns in the file (`old`) to those in the window
/// (`new`), and the changes no step can make.
fn sheet_plan(key: &SheetKey, old: &[Column], new: &[Column]) -> (Vec<Step>, Vec<Refused>) {
    let (book_id, book, sheet) = (key.0, key.1.as_str(), key.2.as_str());
    let cref = |c: &str| ColumnRef {
        book: book.to_string(),
        book_id,
        sheet: sheet.to_string(),
        column: c.to_string(),
    };
    let no = |what: String, change: &str, why: &str| Refused {
        subject: what,
        change: change.into(),
        why: why.into(),
    };
    let mut bad = Vec::new();
    // A column is the same column in both when it has the same name and is the same one of
    // that name: a sheet can hold two columns of one name (`17713921__Master_Origin_data.opju`,
    // data6pwaveA: A, C, A, B), and the second is not the first.
    let in_old = |n: &[Column], i: usize| nth_named(old, &n[i].name, rank(n, i));
    let in_new = |o: &[Column], i: usize| nth_named(new, &o[i].name, rank(o, i));
    let kept: Vec<(&Column, &Column)> = (0..old.len())
        .filter_map(|i| Some((&old[i], in_new(old, i)?)))
        .collect();
    let last_kept = (0..new.len()).rev().find(|&i| in_old(new, i).is_some());
    // The writer keeps the columns in place and adds new ones at the end; any other order is a
    // move, made after the other steps.
    let written: Vec<&str> = kept
        .iter()
        .map(|(_, n)| n.name.as_str())
        .chain(
            (0..new.len())
                .filter(|&i| in_old(new, i).is_none())
                .map(|i| new[i].name.as_str()),
        )
        .collect();
    // A new column left out above is in neither.
    let order: Vec<&str> = new.iter().map(|c| c.name.as_str()).collect();
    let moved = order != written
        && (0..new.len()).all(|i| in_old(new, i).is_some() || last_kept.is_none_or(|k| i > k));
    let mut steps = Vec::new();
    for i in (0..old.len()).rev().filter(|&i| in_new(old, i).is_none()) {
        steps.push(Step::DeleteColumn {
            col: cref(&old[i].name),
        });
    }
    let moved_rows = row_block(&kept);
    match moved_rows {
        Some((true, at, count)) => steps.push(Step::InsertRows {
            book: book.to_string(),
            book_id,
            sheet: sheet.to_string(),
            at,
            count,
        }),
        Some((false, at, count)) => steps.push(Step::DeleteRows {
            book: book.to_string(),
            book_id,
            sheet: sheet.to_string(),
            at,
            count,
        }),
        None => {}
    }
    for (o, n) in &kept {
        if !same_data(&o.data, &n.data) {
            steps.push(Step::Values {
                col: cref(&n.name),
                data: n.data.clone(),
            });
        }
        // A row block moves the masked rows in the file too; the step writes what still
        // differs after it.
        if o.mask != n.mask || (moved_rows.is_some() && !(o.mask.is_empty() && n.mask.is_empty())) {
            steps.push(Step::Mask {
                col: cref(&n.name),
                rows: n.mask.rows().to_vec(),
            });
        }
        if o.designation != n.designation {
            steps.push(Step::Designation {
                col: cref(&n.name),
                to: n.designation,
            });
        }
        if o.width != n.width {
            steps.push(Step::Width {
                col: cref(&n.name),
                to: n.width,
            });
        }
        let ch = |a: &String, b: &String| (a != b).then(|| b.clone());
        let label = (
            ch(&o.long_name, &n.long_name),
            ch(&o.units, &n.units),
            ch(&o.comments, &n.comments),
        );
        if label != (None, None, None) {
            steps.push(Step::Label {
                col: cref(&n.name),
                long_name: label.0,
                units: label.1,
                comments: label.2,
            });
        }
    }
    for (o, n) in &kept {
        if stored_formula(o) != stored_formula(n) {
            steps.push(Step::Formula {
                col: cref(&n.name),
                formula: n.formula.clone().filter(|f| !f.unsaved),
            });
        }
    }
    for (i, n) in new.iter().enumerate() {
        if in_old(new, i).is_some() {
            continue;
        }
        if last_kept.is_some_and(|k| i < k) {
            bad.push(no(
                format!("Column {} in {book}, {sheet}", n.name),
                "new column",
                "a new column can be written only at the end of a sheet so far",
            ));
            continue;
        }
        steps.push(Step::AddColumn {
            book: book.to_string(),
            book_id,
            sheet: sheet.to_string(),
            column: n.clone(),
        });
        if n.width != 0 {
            steps.push(Step::Width {
                col: cref(&n.name),
                to: n.width,
            });
        }
        if stored_formula(n).is_some() {
            steps.push(Step::Formula {
                col: cref(&n.name),
                formula: n.formula.clone(),
            });
        }
    }
    if moved {
        steps.push(Step::MoveColumns {
            book: book.to_string(),
            book_id,
            sheet: sheet.to_string(),
            order: order.iter().map(|n| n.to_string()).collect(),
        });
    }
    // The writer names a column by its name: a change to one whose name the sheet holds twice
    // could reach the other, so it is refused.
    let twice = |name: &str| {
        old.iter().filter(|c| c.name == name).count() > 1
            || new.iter().filter(|c| c.name == name).count() > 1
    };
    let (shared, steps): (Vec<Step>, Vec<Step>) = steps.into_iter().partition(|s| match s {
        Step::Values { col, .. }
        | Step::Mask { col, .. }
        | Step::Designation { col, .. }
        | Step::Width { col, .. }
        | Step::Label { col, .. }
        | Step::DeleteColumn { col }
        | Step::Formula { col, .. } => twice(&col.column),
        Step::AddColumn { column, .. } => twice(&column.name),
        Step::MoveColumns { order, .. } => order.iter().any(|n| twice(n)),
        Step::InsertRows { .. }
        | Step::DeleteRows { .. }
        | Step::NewBook { .. }
        | Step::NewSheet { .. }
        | Step::Axis { .. }
        | Step::Plot { .. }
        | Step::Text { .. }
        | Step::NewGraph { .. }
        | Step::NewMatrix { .. }
        | Step::Figure { .. }
        | Step::AddLayer { .. }
        | Step::DeleteLayer { .. } => false,
    });
    for s in shared {
        let (subject, change) = s.describe();
        bad.push(no(subject, &change, SHARED_COLUMN));
    }
    (steps, bad)
}

const SHARED_COLUMN: &str = "two columns of this sheet share this name, so the file cannot say which one the change belongs to";

/// Which column of its name `cols[i]` is in `cols` (0 for the first).
fn rank(cols: &[Column], i: usize) -> usize {
    cols[..i].iter().filter(|c| c.name == cols[i].name).count()
}

/// The `k`-th column named `name` in `cols` (from 0).
fn nth_named<'a>(cols: &'a [Column], name: &str, k: usize) -> Option<&'a Column> {
    cols.iter().filter(|c| c.name == name).nth(k)
}

/// The column `c` points to in `p` (by its book's id).
fn column_now<'a>(p: &'a Project, c: &ColumnRef) -> Option<&'a Column> {
    p.root.find_column(c)
}

/// The book a sheet step names: its id, or for a book without one (made in memory) the one
/// book of its name the writer finds.
fn book_for(pe: &ProjectEdit, id: WindowId, step: &Step) -> exodus_opj::Result<WindowId> {
    if id.is_none() {
        pe.book_named(step.sheet().0)
    } else {
        Ok(id)
    }
}

pub(crate) fn edit_message(e: &exodus_opj::Error) -> String {
    match &e.kind {
        ErrorKind::Edit(m) => m.clone(),
        _ => e.to_string(),
    }
}

/// The sheets of the window as the writer takes them.
pub(crate) fn new_sheets(sheets: &[Worksheet]) -> Vec<exodus_opj::NewSheet> {
    sheets
        .iter()
        .map(|s| exodus_opj::NewSheet {
            name: s.name.clone(),
            columns: s
                .columns
                .iter()
                .map(|c| exodus_opj::NewColumn {
                    hidden: c.hidden,
                    name: c.name.clone(),
                    designation: c.designation,
                    data: c.data.clone(),
                    long_name: c.long_name.clone(),
                    units: c.units.clone(),
                    comments: c.comments.clone(),
                    date: false,
                    width: c.width,
                    sampling: c.sampling,
                })
                .collect(),
        })
        .collect()
}

/// Carries out one step. `Ok(false)` when there was nothing left to write.
fn run_step(pe: &mut ProjectEdit, step: &Step) -> Result<bool, String> {
    let r = match step {
        Step::NewGraph { graph, folder } => pe.add_graph(graph, folder).map(|_| ()),
        Step::AddLayer {
            graph_id,
            layer,
            legend,
            ..
        } => pe.add_layer(*graph_id, layer, legend.as_deref()),
        Step::DeleteLayer {
            graph_id, layer, ..
        } => pe.delete_layer(*graph_id, *layer),
        Step::NewMatrix { book, folder } => pe.add_matrix(book, folder).map(|_| ()),
        Step::InsertRows {
            book_id,
            sheet,
            at,
            count,
            ..
        } => book_for(pe, *book_id, step).and_then(|b| pe.insert_rows(b, sheet, *at, *count)),
        Step::DeleteRows {
            book_id,
            sheet,
            at,
            count,
            ..
        } => book_for(pe, *book_id, step).and_then(|b| pe.delete_rows(b, sheet, *at, *count)),
        Step::Values { col, data } => {
            // A block of rows already moved the cells: write only what still differs.
            if column_now(pe.project(), col).is_some_and(|c| same_data(&c.data, data)) {
                return Ok(false);
            }
            pe.set_values(col, data)
        }
        Step::Mask { col, rows } => {
            if column_now(pe.project(), col).is_some_and(|c| c.mask.rows() == rows) {
                return Ok(false);
            }
            pe.set_mask(col, rows)
        }
        Step::Designation { col, to } => pe.set_designation(col, *to),
        Step::Width { col, to } => pe.set_column_width(col, *to),
        Step::Formula { col, formula } => pe.set_column_formula(col, formula.as_deref()),
        Step::Label {
            col,
            long_name,
            units,
            comments,
        } => pe.set_label(
            col,
            long_name.as_deref(),
            units.as_deref(),
            comments.as_deref(),
        ),
        Step::AddColumn {
            book_id,
            sheet,
            column,
            ..
        } => book_for(pe, *book_id, step)
            .and_then(|b| pe.add_column(b, sheet, &column.name, column.designation, &column.data))
            .and_then(|c| {
                if let Some(s) = column.sampling {
                    pe.set_new_column_sampling(&c, s)?;
                }
                if !column.mask.is_empty() {
                    pe.set_mask(&c, column.mask.rows())?;
                }
                fn set(s: &str) -> Option<&str> {
                    (!s.is_empty()).then_some(s)
                }
                let (l, u, m) = (
                    set(&column.long_name),
                    set(&column.units),
                    set(&column.comments),
                );
                if l.is_some() || u.is_some() || m.is_some() {
                    pe.set_label(&c, l, u, m)?;
                }
                Ok(())
            }),
        Step::DeleteColumn { col } => pe.delete_column(col),
        Step::MoveColumns {
            book_id,
            sheet,
            order,
            ..
        } => book_for(pe, *book_id, step).and_then(|b| pe.reorder_columns(b, sheet, order)),
        Step::NewBook {
            book,
            label,
            folder,
            sheets,
        } => pe
            .add_workbook(book, label, folder, &new_sheets(sheets))
            .or_else(|e| {
                // A folder the writer cannot add to is no reason to lose the workbook.
                if folder.is_empty() {
                    Err(e)
                } else {
                    pe.add_workbook(book, label, &[], &new_sheets(sheets))
                }
            })
            .map(|_| ()),
        Step::NewSheet { book_id, sheet, .. } => book_for(pe, *book_id, step)
            .and_then(|b| pe.add_sheet(b, &new_sheets(std::slice::from_ref(sheet))[0])),
        Step::Axis {
            graph_id,
            layer,
            axis,
            change,
            ..
        } => {
            let (g, l, a) = (*graph_id, *layer, *axis);
            match change {
                AxisChange::Range(from, to) => pe.set_axis_range(g, l, a, *from, *to),
                AxisChange::Scale(s) => pe.set_axis_scale(g, l, a, *s),
                AxisChange::Step(s) => pe.set_axis_step(g, l, a, *s),
                AxisChange::Minor(n) => pe.set_axis_minor(g, l, a, *n),
                AxisChange::Title(t) => pe.set_axis_title(g, l, a, t),
                AxisChange::LabelSize(v) => pe.set_axis_label_size(g, l, a, *v),
                AxisChange::LabelRotation(v) => pe.set_axis_label_rotation(g, l, a, *v),
                AxisChange::LineWidth(v) => pe.set_axis_line_width(g, l, a, *v),
                AxisChange::LineColor(c) => pe.set_axis_line_color(g, l, a, *c),
                AxisChange::LabelColor(c) => pe.set_axis_label_color(g, l, a, *c),
                AxisChange::TitleColor(c) => pe.set_axis_title_color(g, l, a, *c),
                AxisChange::TitleSize(v) => pe.set_axis_title_size(g, l, a, *v),
                AxisChange::TitleFont(v) => pe.set_axis_title_font(g, l, a, *v),
                AxisChange::LabelFont(v) => pe.set_axis_label_font(g, l, a, *v),
                AxisChange::Notation(n) => pe.set_axis_notation(g, l, a, *n),
                AxisChange::Decimals(d) => pe.set_axis_decimals(g, l, a, *d),
                AxisChange::Factor(f) => pe.set_axis_factor(g, l, a, *f),
                AxisChange::Line { opposite, line } => pe.set_axis_line(g, l, a, *opposite, *line),
                AxisChange::TickLength(v) => pe.set_axis_tick_length(g, l, a, *v),
                AxisChange::Grid { major, grid } => pe.set_axis_grid(g, l, a, *major, *grid),
                AxisChange::BreakAdd(f, t) => pe.add_axis_break(g, l, a, *f, *t),
                AxisChange::BreakRemove(i) => pe.remove_axis_break(g, l, a, *i),
            }
        }
        Step::Text {
            graph_id,
            layer,
            op,
            ..
        } => {
            let (g, l) = (*graph_id, *layer);
            match op {
                TextOp::Add(t) => pe.add_text(g, l, t).map(|_| ()),
                TextOp::Delete(i) => pe.delete_text(g, l, *i),
                TextOp::Text(i, t) => pe.set_text(g, l, *i, t),
                TextOp::Move(i, x, y) => pe.set_text_position(g, l, *i, *x, *y),
                TextOp::Size(i, z) => pe.set_text_size(g, l, *i, *z),
                TextOp::AddLegend(t) => pe.add_legend(g, l, t),
                TextOp::DeleteLegend => pe.delete_legend(g, l),
                TextOp::LegendText(t) => pe.set_legend_text(g, l, t),
                TextOp::LegendMove(x, y) => pe.set_legend_position(g, l, *x, *y),
                TextOp::LegendSize(z) => pe.set_legend_size(g, l, *z),
            }
        }
        Step::Figure {
            graph_id,
            layer,
            op,
            ..
        } => op.apply(pe, *graph_id, *layer),
        Step::Plot {
            graph_id,
            layer,
            plot,
            change,
            ..
        } => plot_change(pe, *graph_id, *layer, *plot, change),
    };
    r.map(|()| true).map_err(|e| edit_message(&e))
}

/// A plot only the window has: the layer's hidden plot that is the same plot (data, type and style)
/// shown again, else a new plot of its columns.
fn add_or_show(pe: &mut ProjectEdit, g: WindowId, l: usize, p: &Plot) -> exodus_opj::Result<()> {
    let same = |a: &ColumnRef, b: &ColumnRef| {
        a.book == b.book && a.sheet == b.sheet && a.column == b.column
    };
    let hidden = pe
        .hidden_plots(g, l)
        .into_iter()
        .find(|(_, _, h)| {
            h.kind == p.kind
                && h.style == p.style
                && same(&h.y, &p.y)
                && match (&h.x, &p.x) {
                    (Some(a), Some(b)) => same(a, b),
                    (None, None) => true,
                    _ => false,
                }
        })
        .map(|h| h.0);
    if let Some(curve) = hidden {
        return pe.show_plot(g, l, curve).map(|_| ());
    }
    let refuse = |why: &str| {
        Err(exodus_opj::Error {
            offset: 0,
            kind: ErrorKind::Edit(why.into()),
        })
    };
    if p.rows.is_some() {
        return refuse("the writer cannot give an added plot a row range");
    }
    let drawn = (p.x_offset, p.y_offset, p.y_factor);
    let at = pe.add_plot_offset(g, l, p.x.as_ref(), &p.y, p.style.color, drawn)?;
    // The new curve is a copy of one of the layer's; give it this plot's type and style.
    let written = match pe.project().root.window(g) {
        Some(Window::Graph(gr)) => gr.layers.get(l).and_then(|la| la.plots.get(at)).cloned(),
        _ => None,
    };
    let Some(written) = written else {
        return refuse("the added plot is not where the writer put it");
    };
    // What a plot of its type does not draw is left as the copied curve has it.
    use exodus_model::plotkind::{draws_line, draws_symbols};
    for change in style_changes(&written, p).0 {
        let drawn = match change {
            PlotChange::Symbol(_)
            | PlotChange::Size(_)
            | PlotChange::SymbolColor(_)
            | PlotChange::Hollow(_) => draws_symbols(p.kind),
            PlotChange::Width(_) | PlotChange::Line(_) | PlotChange::Connect(_) => {
                draws_line(p.kind)
            }
            _ => true,
        };
        if drawn {
            plot_change(pe, g, l, at, &change)?;
        }
    }
    Ok(())
}

/// One style change of a plot.
fn plot_change(
    pe: &mut ProjectEdit,
    g: WindowId,
    l: usize,
    p: usize,
    change: &PlotChange,
) -> exodus_opj::Result<()> {
    match change {
        PlotChange::Color(c) => pe.set_plot_color(g, l, p, *c),
        PlotChange::ColorMap(m) => pe.set_plot_color_map(g, l, p, m),
        PlotChange::Width(w) => pe.set_plot_line_width(g, l, p, *w),
        PlotChange::Line(code) => pe.set_plot_line_style(g, l, p, *code),
        PlotChange::Symbol(s) => pe.set_plot_symbol(g, l, p, *s),
        PlotChange::Size(z) => pe.set_plot_symbol_size(g, l, p, *z),
        PlotChange::SymbolColor(c) => pe.set_plot_symbol_color(g, l, p, *c),
        PlotChange::Fill(c) => pe.set_plot_fill(g, l, p, *c),
        PlotChange::SymbolEdge(w) => pe.set_plot_symbol_edge(g, l, p, *w),
        PlotChange::ErrorBars(e) => pe.set_plot_error_bars(g, l, p, *e),
        PlotChange::MoveTo(to) => pe.move_plot(g, l, p, *to),
        PlotChange::Data(n) => pe.set_plot_data(g, l, p, n.x.as_ref(), &n.y, n.y_error.as_ref()),
        PlotChange::Kind(k) => pe.set_plot_kind(g, l, p, *k),
        PlotChange::Connect(c) => pe.set_plot_connect(g, l, p, *c),
        PlotChange::Hollow(h) => pe.set_plot_hollow(g, l, p, *h),
        // A plot taken off the page is hidden (Origin's "Show" unticked), which keeps its
        // record and lets the window show it again; where the writer cannot hide it, it
        // is deleted from the file's layer where it can prove that.
        // Where the record cannot go, the curve is hidden, and the workbook it plots stays.
        PlotChange::Delete => pe.delete_plot(g, l, p).or_else(|_| pe.hide_plot(g, l, p)),
        PlotChange::Hide => match pe.hide_plot(g, l, p) {
            Ok(()) => Ok(()),
            Err(e) => pe.delete_plot(g, l, p).map_err(|_| e),
        },
        PlotChange::Add(plot) => add_or_show(pe, g, l, plot),
    }
}

/// Points `p`'s references at the workbooks as the file now numbers them: a workbook just
/// written is found by its name.
fn refind(project: &Project, p: &mut Plot) {
    let mut all = Vec::new();
    books(&project.root, &mut all);
    let set = |r: &mut ColumnRef| {
        let right = all.iter().any(|b| b.id == r.book_id && b.name == r.book);
        if !right && let Some(b) = all.iter().find(|b| b.name == r.book) {
            r.book_id = b.id;
        }
    };
    set(&mut p.y);
    if let Some(x) = &mut p.x {
        set(x);
    }
}

/// Carries out every step of `plan` not in `skip`, and returns the refused ones with their
/// reasons. Column deletions go first and are tried again while one more succeeds: only the
/// file's last dataset can go, and deleting it can make the next one last.
pub fn apply(pe: &mut ProjectEdit, plan: &Plan, skip: &BTreeSet<usize>) -> Vec<(usize, String)> {
    let mut refused = Vec::new();
    // One rule for what waits for a second pass over the written bytes: whatever plots a column
    // the file does not hold yet, be it a column added now, a new sheet or a new workbook (a
    // fit's curve, a result of Process or Peaks, a spectrum's graph). Once one plot waits, every
    // added plot and every layer text waits with it: plots keep their order, and a legend names
    // them. A move of columns waits too, since it must be the only change to the sheets.
    let new_column = |p: &Plot| {
        let held = &pe.original().project;
        [Some(&p.y), p.x.as_ref()]
            .into_iter()
            .flatten()
            .any(|r| held.root.find_column(r).is_none())
    };
    let draws_new = |s: &Step| match s {
        Step::Plot {
            change: PlotChange::Add(p),
            ..
        } => new_column(p),
        Step::NewGraph { graph, .. } => graph.layers.iter().any(|l| l.plots.iter().any(new_column)),
        _ => false,
    };
    let waits = (0..plan.steps.len()).any(|i| !skip.contains(&i) && draws_new(&plan.steps[i]));
    let late: BTreeSet<usize> = (0..plan.steps.len())
        .filter(|&i| {
            let step = &plan.steps[i];
            draws_new(step)
                || matches!(step, Step::MoveColumns { .. })
                || waits
                    && matches!(
                        step,
                        Step::Plot {
                            change: PlotChange::Add(_),
                            ..
                        } | Step::Text { .. }
                    )
        })
        .collect();
    let mut deletes: Vec<usize> = (0..plan.steps.len())
        .filter(|i| !skip.contains(i) && matches!(plan.steps[*i], Step::DeleteColumn { .. }))
        .collect();
    let mut last_err = std::collections::HashMap::new();
    loop {
        let before = deletes.len();
        deletes.retain(|&i| match run_step(pe, &plan.steps[i]) {
            Ok(_) => false,
            Err(e) => {
                last_err.insert(i, e);
                true
            }
        });
        if deletes.len() == before || deletes.is_empty() {
            break;
        }
    }
    for i in deletes {
        refused.push((i, last_err.remove(&i).unwrap_or_default()));
    }
    for (i, step) in plan.steps.iter().enumerate() {
        if skip.contains(&i) || late.contains(&i) || matches!(step, Step::DeleteColumn { .. }) {
            continue;
        }
        if let Err(e) = run_step(pe, step) {
            refused.push((i, e));
        }
    }
    if !late.is_empty() {
        let again = pe
            .to_bytes()
            .map_err(|e| edit_message(&e))
            .and_then(|b| ProjectEdit::open(b).map_err(|e| edit_message(&e)));
        match again {
            Ok(next) => {
                *pe = next;
                for &i in late.difference(skip) {
                    let mut step = plan.steps[i].clone();
                    match &mut step {
                        Step::Plot {
                            change: PlotChange::Add(p),
                            ..
                        } => refind(pe.project(), p),
                        Step::NewGraph { graph, .. } => {
                            for l in &mut graph.layers {
                                for p in &mut l.plots {
                                    refind(pe.project(), p);
                                }
                            }
                        }
                        _ => {}
                    }
                    if let Err(e) = run_step(pe, &step) {
                        refused.push((i, e));
                    }
                }
            }
            Err(e) => refused.extend(late.difference(skip).map(|&i| (i, e.clone()))),
        }
    }
    refused.sort_by_key(|r| r.0);
    refused
}

/// A writer message with each `ColumnRef { .. }` (its debug form) replaced by the column's
/// short name.
fn tidy(msg: &str) -> String {
    let mut s = msg.to_string();
    while let Some(a) = s.find("ColumnRef {") {
        let Some(len) = s[a..].find('}') else { break };
        let inner = &s[a..a + len];
        let name = inner
            .split("column: \"")
            .nth(1)
            .and_then(|t| t.split('"').next())
            .unwrap_or("")
            .to_string();
        s.replace_range(a..a + len + 1, &name);
    }
    s
}

/// The writer's reason in the person's words. Known reasons get a plain sentence; any other
/// is shown as the writer gave it.
pub fn plain(msg: &str) -> String {
    let has = |k: &str| msg.contains(k);
    // A formula or link is the first reason: it is what the person sees in the cell.
    let s = if has("read by cell formulas or links of another sheet") {
        "cell formulas or links of another sheet read rows of this sheet by number; inserting or deleting rows would change what they read"
    } else if has("holds cell formulas or links, which refer to rows") {
        "this sheet holds cell formulas or links, which read rows by number; inserting or deleting rows would change what they read"
    } else if has("cell formula") || has("cell formulas") {
        "it holds cell formulas or links, which Origin recomputes from the cells they read; Exodus cannot write them"
    } else if has("string set") {
        "its text is stored as a string list, which cannot be written yet"
    } else if has("search index") {
        "this file keeps a search index of names and labels that cannot be updated yet, so only numbers can be saved in it"
    } else if has("only the last dataset") {
        "only the column stored last in the file can be deleted so far"
    } else if has("plotted or used elsewhere") {
        "a graph plots it"
    } else if has("no worksheet window") {
        "its book has no worksheet window in the file, only values; only the values can change"
    } else if has("code page") {
        "the text has characters an .opj file cannot hold"
    } else if has("label of") && has("are written") {
        "labels are limited to 127 bytes"
    } else if has("NUL, `@${`") {
        "a NUL, \"@${\" or a line break (outside comments) cannot be stored in a label"
    } else if has("stored as numbers only") {
        "the file stores this column as numbers only; text cannot be written into it yet"
    } else if has("stored as texts only") {
        "the file stores this column as text only; numbers cannot be written into it yet"
    } else if has("cells of column") && has("hold") {
        "the text is longer than the cells of this column hold"
    } else if has("a column was deleted in this edit") {
        "a column is also deleted; save once with the deletion, then add the column"
    } else if has("layout the writer does not write") || has("cell layout") {
        "it is stored in a layout that cannot be written yet"
    } else if has("layer header too short") {
        "this older file keeps the sheet in a form that cannot take this change yet"
    } else if has("reads at most") || has("reads no more") {
        "more rows than Exodus reads back (4 194 304)"
    } else if has("1 to 11 ASCII") || has("ASCII letters and digits") {
        "the file takes column names of 1 to 11 letters and digits"
    } else {
        return tidy(msg);
    };
    s.to_string()
}

/// A file built from the window's sheets: the bytes to write (verified by the writer and read
/// back), what it leaves out, and how many edits it holds (0: the file stays as it is).
pub struct Built {
    /// Workbooks of removed fits the writer could not take out, each with the reason.
    pub fit_stays: Stays,
    pub bytes: Vec<u8>,
    /// What is not written: the changes that cannot be, then (in a copy without them) the
    /// last `left_with` entries, the other changes of their sheets left out with them.
    pub refused: Vec<Refused>,
    pub left_with: usize,
    /// The sheets a copy without the refused changes leaves as the file has them.
    pub left_out: Vec<SheetKey>,
    pub steps: usize,
    /// The project as Origin shows the written file, when every change went in: the window's,
    /// with the cells the file stores as formulas or links recomputed (see [`finish`]) and
    /// the new graphs as the file holds them. Its window ids are the file's.
    pub shown: Option<Project>,
    /// Graphs made here that the file could not take, with the reason: they stay where they
    /// are and do not stop the save.
    pub kept: Vec<Refused>,
    /// The names of the graphs made here that are in the file now.
    pub graphs: Vec<String>,
    /// The names of the matrices this write put into the file.
    pub matrices: Vec<String>,
}

impl Built {
    /// A file with nothing to write into it.
    pub fn of(bytes: Vec<u8>) -> Built {
        Built {
            bytes,
            refused: Vec::new(),
            left_with: 0,
            left_out: Vec::new(),
            steps: 0,
            shown: None,
            kept: Vec::new(),
            graphs: Vec::new(),
            matrices: Vec::new(),
            fit_stays: Vec::new(),
        }
    }
}

fn open(bytes: Vec<u8>) -> Result<ProjectEdit, String> {
    ProjectEdit::open(bytes).map_err(|e| plain(&edit_message(&e)))
}

/// The edited file as bytes, read back by a fresh reader and compared with the window sheet
/// by sheet: every sheet not in `skip` must hold exactly what the window has. A sheet that
/// does not is refused, so a writer that touched the wrong sheet, or missed one, never
/// reaches the disk.
///
/// A cell the file stores as a cell formula or link is compared by its stored text (the writer
/// checks it), not by its value: Origin computes it on open from the cells it reads, so it
/// shows the new result after an edit of those cells. The project as Origin shows the written
/// file ([`recomputed`]) comes with the bytes.
/// Why the columns of a sheet in the file cannot be moved at all, in the writer's words.
pub fn move_refusal(bytes: &[u8], book: WindowId, sheet: &str) -> Option<String> {
    let mut pe = match open(bytes.to_vec()) {
        Ok(pe) => pe,
        Err(why) => return Some(why),
    };
    let order: Vec<String> = find_columns(&pe.original().project, book, sheet)?;
    pe.reorder_columns(book, sheet, &order)
        .err()
        .map(|e| plain(&edit_message(&e)))
}

/// The short names of a sheet's columns; `None` when the file has no such sheet.
fn find_columns(p: &Project, book: WindowId, sheet: &str) -> Option<Vec<String>> {
    match p.root.window(book)? {
        Window::Workbook(b) => b
            .sheets
            .iter()
            .find(|s| s.name == sheet)
            .map(|s| s.columns.iter().map(|c| c.name.clone()).collect()),
        _ => None,
    }
}

fn finish(
    pe: &ProjectEdit,
    unaligned: &Project,
    added: &[String],
    wanted: &Plan,
    skip: &BTreeSet<SheetKey>,
) -> Result<Result<Written, Vec<SheetKey>>, String> {
    let out = pe.to_bytes().map_err(|e| plain(&edit_message(&e)))?;
    let unread = |e: exodus_opj::Error| format!("the written file does not read back ({e})");
    let back = exodus_opj::read_project(&out).map_err(unread)?.project;
    let stored = exodus_opj::read_project_stored(&out)
        .map_err(unread)?
        .project;
    let now = crate::savegraph::align(unaligned, &back);
    let mut shown = recomputed(now.as_ref().unwrap_or(unaligned), &back, &stored);
    take_graphs(&mut shown, &back, added);
    take_legends(&mut shown, &back, wanted);
    let mut rest = plan(&back, &shown);
    // What is left out as a graph was said by the writer already.
    rest.steps
        .retain(|s| !matches!(s, Step::NewGraph { .. } | Step::NewMatrix { .. }));
    let wrong: BTreeSet<SheetKey> = rest
        .steps
        .iter()
        .map(Step::key)
        .chain(rest.unwritable.iter().map(|(k, _)| k.clone()))
        .filter(|k| !skip.contains(k))
        .collect();
    if wrong.is_empty() {
        return Ok(Ok((out, shown)));
    }
    Ok(Err(wrong.into_iter().collect()))
}

/// Puts the legends the window did not change into `shown` as the written file shows them: a
/// line the file held for a hidden plot shows again with its plot, and the window follows.
fn take_legends(shown: &mut Project, back: &Project, wanted: &Plan) {
    let changed: BTreeSet<(WindowId, usize)> = wanted
        .steps
        .iter()
        .filter_map(|s| match s {
            Step::Text {
                graph_id,
                layer,
                op:
                    TextOp::AddLegend(_)
                    | TextOp::DeleteLegend
                    | TextOp::LegendText(_)
                    | TextOp::LegendMove(..)
                    | TextOp::LegendSize(_),
                ..
            } => Some((*graph_id, *layer)),
            _ => None,
        })
        .collect();
    for w in back.root.all_windows() {
        let Window::Graph(g) = w else { continue };
        let Some(Window::Graph(mine)) = shown.root.window_mut(g.id) else {
            continue;
        };
        for (li, (m, b)) in mine.layers.iter_mut().zip(&g.layers).enumerate() {
            if !changed.contains(&(g.id, li)) {
                m.legend.clone_from(&b.legend);
            }
        }
    }
}

/// Puts each graph named in `added` into `shown` as the written file holds it.
fn take_graphs(shown: &mut Project, back: &Project, added: &[String]) {
    for w in back.root.all_windows() {
        let Window::Graph(g) = w else { continue };
        if !added.contains(&g.name) {
            continue;
        }
        if let Some(Window::Graph(mine)) = shown.root.window_mut(g.id) {
            mine.clone_from(g);
        }
    }
}

/// The written bytes, and the project as Origin shows them ([`recomputed`]).
type Written = (Vec<u8>, Project);

/// Whether a stored cell is a cell formula or link (`=2*B1`, `cell://[Book1]Sheet1!B[3]`).
fn is_computed(c: &Cell) -> bool {
    matches!(c, Cell::Text(s) if s.starts_with('=') || s.starts_with("cell://"))
}

/// `now` with every cell that `stored` (the written file read without evaluating) holds as a
/// cell formula or link taken from `back` (the same file read as Origin shows it); every other
/// cell as `now` has it. Books are matched by id, sheets by place, columns by name.
fn recomputed(now: &Project, back: &Project, stored: &Project) -> Project {
    let mut shown = now.clone();
    for w in stored.root.all_windows() {
        let Window::Workbook(sb) = w else { continue };
        for (si, ss) in sb.sheets.iter().enumerate() {
            for (ci, sc) in ss.columns.iter().enumerate() {
                let k = rank(&ss.columns, ci);
                let rows: Vec<usize> = cells(&sc.data)
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| is_computed(c))
                    .map(|(r, _)| r)
                    .collect();
                if rows.is_empty() {
                    continue;
                }
                let Some(Window::Workbook(bb)) = back.root.window(sb.id) else {
                    continue;
                };
                let Some(bc) = bb
                    .sheets
                    .get(si)
                    .and_then(|s| nth_named(&s.columns, &sc.name, k))
                else {
                    continue;
                };
                let Some(Window::Workbook(nb)) = shown.root.window_mut(sb.id) else {
                    continue;
                };
                let Some(nc) = nb
                    .sheets
                    .get_mut(si)
                    .and_then(|s| s.columns.iter_mut().filter(|c| c.name == sc.name).nth(k))
                else {
                    continue;
                };
                let (mut cs, bcs) = (cells(&nc.data), cells(&bc.data));
                for r in rows {
                    if let (Some(x), Some(y)) = (cs.get_mut(r), bcs.get(r)) {
                        *x = y.clone();
                    }
                }
                nc.data = if cs == bcs {
                    bc.data.clone()
                } else {
                    ColumnData::Mixed(cs)
                };
            }
        }
    }
    shown
}

fn misread((_, book, sheet): &SheetKey) -> Refused {
    Refused {
        subject: format!("{book}, {sheet}"),
        change: "sheet changes".into(),
        why: "read back, the written file did not hold this sheet as the window has it".into(),
    }
}

#[cfg(test)]
thread_local! {
    /// How often this thread built a file from a window's state.
    pub static BUILDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The file with every change of the sheets, and each change the writer refused (then
/// nothing must be written). `Err` when the file cannot be opened for writing at all.
///
/// `computed` are the file's cell formulas and links: the window recomputes them after every
/// edit, but they are never an edit of their own (the window refuses those), so they are
/// compared as the file holds them; the file written gives their new values.
pub fn build(
    bytes: Vec<u8>,
    now: &Project,
    computed: &crate::links::Computed,
) -> Result<Built, String> {
    #[cfg(test)]
    BUILDS.set(BUILDS.get() + 1);
    let (bytes, dropped) = drop_sheets(bytes, now)?;
    let (bytes, removed, stays) = drop_windows(bytes, now, crate::savegraph::gone)?;
    let mut built = build_kept(bytes, now, computed)?;
    built.steps += dropped + removed;
    if built.refused.is_empty() {
        drop_fit_books(&mut built, now)?;
    }
    for r in &mut built.refused {
        if let Some((_, why)) = stays.iter().find(|(name, _)| *name == r.subject) {
            r.why = format!("{why}; redo brings it back");
        }
    }
    Ok(built)
}

/// Windows that stay in the file, each with the reason it cannot be deleted.
type Stays = Vec<(String, String)>;

/// The file without the sheets it holds at the end of a workbook and the window no longer has
/// (added here, written by a save, then undone), and how many went. One the writer cannot
/// delete stays, and [`plan`] names it.
fn drop_sheets(mut bytes: Vec<u8>, now: &Project) -> Result<(Vec<u8>, usize), String> {
    let mut removed = 0;
    loop {
        let file = open(bytes.clone())?;
        let base = &file.original().project;
        let aligned = crate::savegraph::align(now, base);
        let now = aligned.as_ref().unwrap_or(now);
        let mut all = Vec::new();
        books(&base.root, &mut all);
        let next = all.iter().filter(|b| !b.id.is_none()).find_map(|ob| {
            let Some(Window::Workbook(nb)) = now.root.window(ob.id) else {
                return None;
            };
            // Only the last sheets, and only when those before them are the window's.
            let kept = nb.sheets.iter().zip(&ob.sheets);
            if nb.sheets.len() >= ob.sheets.len()
                || !kept.into_iter().all(|(n, o)| n.name == o.name)
            {
                return None;
            }
            let op = exodus_opj::TreeEdit::DeleteSheet {
                book: ob.id,
                sheet: ob.sheets.len() - 1,
            };
            exodus_opj::apply_tree_edit(bytes.clone(), &op).ok()
        });
        match next {
            Some(a) => bytes = a.bytes,
            None => return Ok((bytes, removed)),
        }
        removed += 1;
    }
}

/// The workbooks of removed fits leave once their curves have left the graphs.
fn drop_fit_books(built: &mut Built, now: &Project) -> Result<(), String> {
    let bytes = std::mem::take(&mut built.bytes);
    let (bytes, removed, stays) = drop_windows(bytes, now, crate::savegraph::fit_gone)?;
    built.bytes = bytes;
    built.steps += removed;
    built.fit_stays = stays;
    Ok(())
}

/// The file without the graphs and workbooks it holds and the window no longer has (written
/// by a save, then undone), and how many went. One that cannot be deleted stays, and [`plan`] names it.
fn drop_windows(
    mut bytes: Vec<u8>,
    now: &Project,
    gone: fn(&Project, &Project) -> Vec<WindowId>,
) -> Result<(Vec<u8>, usize, Stays), String> {
    let mut removed = 0;
    loop {
        let file = open(bytes.clone())?;
        let base = &file.original().project;
        let aligned = crate::savegraph::align(now, base);
        let now = aligned.as_ref().unwrap_or(now);
        let mut stays = Vec::new();
        let next = gone(base, now).into_iter().find_map(|id| {
            let op = exodus_opj::TreeEdit::DeleteWindow { id };
            exodus_opj::apply_tree_edit(bytes.clone(), &op)
                .map_err(|e| {
                    let name = base.root.window(id).map_or("", |w| w.name());
                    stays.push((name.to_string(), plain(&edit_message(&e))));
                })
                .ok()
        });
        match next {
            Some(a) => bytes = a.bytes,
            None => return Ok((bytes, removed, stays)),
        }
        removed += 1;
    }
}

fn build_kept(
    bytes: Vec<u8>,
    now: &Project,
    computed: &crate::links::Computed,
) -> Result<Built, String> {
    let mut pe = open(bytes.clone())?;
    let as_read = computed.as_in(now, &pe.original().project);
    let now = as_read.as_ref().unwrap_or(now);
    let aligned = crate::savegraph::align(now, &pe.original().project);
    let now = aligned.as_ref().unwrap_or(now);
    let plan = plan(&pe.original().project, now);
    let mut refused = apply(&mut pe, &plan, &BTreeSet::new());
    let (kept, graphs) = graphs_kept(&plan, &mut refused);
    let steps = plan.steps.len() - kept.len();
    let mut out: Vec<Refused> = plan.unwritable.iter().map(|u| u.1.clone()).collect();
    out.extend(
        refused
            .into_iter()
            .map(|(i, why)| refusal(&plan.steps[i], &why)),
    );
    if !out.is_empty() || steps == 0 {
        return Ok(Built {
            bytes,
            refused: out,
            left_with: 0,
            left_out: Vec::new(),
            steps,
            shown: None,
            kept,
            graphs: Vec::new(),
            matrices: Vec::new(),
            fit_stays: Vec::new(),
        });
    }
    let matrices = plan
        .steps
        .iter()
        .filter_map(|s| match s {
            Step::NewMatrix { book, .. } if !kept.iter().any(|k| k.subject == book.name) => {
                Some(book.name.clone())
            }
            _ => None,
        })
        .collect();
    match finish(&pe, now, &graphs, &plan, &BTreeSet::new())? {
        Ok((written, shown)) => Ok(Built {
            bytes: written,
            refused: out,
            left_with: 0,
            left_out: Vec::new(),
            steps,
            shown: Some(shown),
            kept,
            graphs,
            matrices,
            fit_stays: Vec::new(),
        }),
        Err(wrong) => Ok(Built {
            bytes,
            refused: wrong.iter().map(misread).collect(),
            left_with: 0,
            left_out: Vec::new(),
            steps,
            shown: None,
            kept,
            graphs: Vec::new(),
            matrices: Vec::new(),
            fit_stays: Vec::new(),
        }),
    }
}

/// Takes the refused new graphs out of `refused` (they do not stop a save), and names the
/// graphs that are written.
fn graphs_kept(plan: &Plan, refused: &mut Vec<(usize, String)>) -> (Vec<Refused>, Vec<String>) {
    let mut kept = Vec::new();
    refused.retain(|(i, why)| {
        let (subject, change) = match &plan.steps[*i] {
            Step::NewGraph { graph, .. } => (&graph.name, "new graph"),
            Step::NewMatrix { book, .. } => (&book.name, "new matrix"),
            _ => return true,
        };
        let why = why
            .split_once("edit refused: ")
            .map_or(why.as_str(), |x| x.1);
        kept.push(Refused {
            subject: subject.clone(),
            change: change.into(),
            why: why.to_string(),
        });
        false
    });
    let graphs = plan
        .steps
        .iter()
        .filter_map(|s| match s {
            Step::NewGraph { graph, .. } if !kept.iter().any(|k| k.subject == graph.name) => {
                Some(graph.name.clone())
            }
            _ => None,
        })
        .collect();
    (kept, graphs)
}

fn refusal(step: &Step, why: &str) -> Refused {
    let (subject, change) = step.describe();
    Refused {
        subject,
        change,
        why: plain(why),
    }
}

/// The file with every sheet that has no refused change, and the refused changes. A sheet
/// with one is left out whole (its other changes listed too, as left out with it).
pub fn build_without(
    bytes: &[u8],
    now: &Project,
    computed: &crate::links::Computed,
) -> Result<Built, String> {
    let first = open(bytes.to_vec())?;
    let as_read = computed.as_in(now, &first.original().project);
    let now = as_read.as_ref().unwrap_or(now);
    let aligned = crate::savegraph::align(now, &first.original().project);
    let now = aligned.as_ref().unwrap_or(now);
    let plan = plan(&first.original().project, now);
    drop(first);
    let mut bad: BTreeSet<SheetKey> = plan.unwritable.iter().map(|(k, _)| k.clone()).collect();
    let mut reasons: Vec<Refused> = plan.unwritable.iter().map(|u| u.1.clone()).collect();
    loop {
        let skip: BTreeSet<usize> = (0..plan.steps.len())
            .filter(|&i| bad.contains(&plan.steps[i].key()))
            .collect();
        let mut pe = open(bytes.to_vec())?;
        let mut refused = apply(&mut pe, &plan, &skip);
        let (kept, graphs) = graphs_kept(&plan, &mut refused);
        if refused.is_empty() {
            let written = if skip.len() + kept.len() == plan.steps.len() {
                bytes.to_vec()
            } else {
                match finish(&pe, now, &graphs, &plan, &bad)? {
                    Ok((w, _)) => w,
                    Err(wrong) => {
                        // Leave those sheets out too and build again.
                        for key in wrong {
                            reasons.push(misread(&key));
                            if !bad.insert(key) {
                                return Err("a sheet left out still differs after writing".into());
                            }
                        }
                        continue;
                    }
                }
            };
            // The steps left out with a refused one, named so the list is complete.
            let cannot = reasons.len();
            for &i in &skip {
                let r = refusal(&plan.steps[i], "");
                if !reasons
                    .iter()
                    .any(|x| x.subject == r.subject && x.change == r.change)
                {
                    reasons.push(Refused {
                        why: "left out with a refused change in the same sheet, so its rows stay aligned".into(),
                        ..r
                    });
                }
            }
            let mut built = Built {
                bytes: written,
                left_with: reasons.len() - cannot,
                refused: reasons,
                left_out: bad.into_iter().collect(),
                steps: plan.steps.len() - skip.len() - kept.len(),
                shown: None,
                kept,
                graphs,
                matrices: Vec::new(),
                fit_stays: Vec::new(),
            };
            drop_fit_books(&mut built, now)?;
            return Ok(built);
        }
        for (i, why) in refused {
            bad.insert(plan.steps[i].key());
            reasons.push(refusal(&plan.steps[i], &why));
        }
    }
}

// -- files ------------------------------------------------------------------------------------

/// The one backup of a document, next to it: `R0-2.opju.exodus-backup`.
pub fn backup_path(file: &Path) -> PathBuf {
    let mut name = file.file_name().unwrap_or_default().to_os_string();
    name.push(".exodus-backup");
    file.with_file_name(name)
}

/// Writes `bytes` to `path` without ever leaving it half written: a temporary file in the same
/// folder, flushed to disk and read back, then renamed over it. A file that is replaced keeps
/// its permissions.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(target_arch = "wasm32")]
    {
        // Only exports use this synchronous path on the web.
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        crate::platform::deliver(&name, bytes);
        Ok(())
    }
    #[cfg(not(target_arch = "wasm32"))]
    write_to_disk(path, bytes)
}

#[cfg(not(target_arch = "wasm32"))]
fn write_to_disk(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = path.with_file_name(format!(".{name}.exodus-{}.tmp", std::process::id()));
    let keep = std::fs::metadata(path).ok().map(|m| m.permissions());
    let r = (|| {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        if std::fs::read(&tmp)? != bytes {
            return Err(std::io::Error::other(
                "the file on disk differs from the bytes written",
            ));
        }
        if let Some(p) = keep {
            std::fs::set_permissions(&tmp, p)?;
        }
        std::fs::rename(&tmp, path)?;
        let dir = path.parent().filter(|d| !d.as_os_str().is_empty());
        if let Ok(d) = std::fs::File::open(dir.unwrap_or(Path::new("."))) {
            let _ = d.sync_all();
        }
        Ok(())
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

/// The extension a document keeps: `opj` or `opju`, lower case.
pub fn extension(file: &Path) -> String {
    file.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// Where Save As writes when the panel answered `chosen`: with the document's own extension
/// (`ext`), added when the name has another one. No format is converted into another.
pub fn target_path(chosen: &Path, ext: &str) -> PathBuf {
    if ext.is_empty() || extension(chosen) == ext {
        return chosen.to_path_buf();
    }
    let mut name = chosen.file_name().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(ext);
    chosen.with_file_name(name)
}

/// The companion files of a document: its layout and the graphs made in exodus.
pub fn companions(file: &Path) -> [PathBuf; 2] {
    [
        crate::interact::layout_path_for(file),
        crate::graphstore::path_for(file),
    ]
}

/// The name the save panel proposes: `stem` + `suffix`, with the document's extension when it
/// has one (`R0-2 copy.opju`, `notes copy`).
pub fn proposed_name(file: &Path, suffix: &str) -> String {
    let stem = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    match extension(file) {
        e if e.is_empty() => format!("{stem}{suffix}"),
        e => format!("{stem}{suffix}.{e}"),
    }
}

/// Whether two paths name one file: the same device and inode (the second may not exist yet,
/// then they are not one).
pub fn same_file(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (std::fs::metadata(a), std::fs::metadata(b)) {
            (Ok(x), Ok(y)) => (x.dev(), x.ino()) == (y.dev(), y.ino()),
            _ => false,
        }
    }
    // Windows has no inode in std: two names for one file canonicalize to one path.
    #[cfg(not(unix))]
    {
        match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
            (Ok(x), Ok(y)) => x == y,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exodus_model::{MISSING, Workbook, Worksheet};

    fn num(name: &str, v: &[f64]) -> Column {
        Column {
            name: name.into(),
            data: ColumnData::Numeric(v.to_vec()),
            ..Column::default()
        }
    }

    #[test]
    fn axis_steps_drop_breaks_first_and_add_them_last() {
        use exodus_model::{AxisBreak, GridLine, Notation};
        let brk = |a: f64, b: f64| AxisBreak {
            from: a,
            to: b,
            position: 0.5,
            step_after: None,
            minor_after: None,
        };
        let old = Axis {
            from: 0.0,
            to: 10.0,
            breaks: vec![brk(1.0, 2.0), brk(3.0, 4.0)],
            ..Axis::default()
        };
        let mut new = old.clone();
        new.breaks = vec![brk(3.0, 4.0), brk(6.0, 7.0)];
        new.format.notation = Notation::Scientific;
        new.grid_major = GridLine {
            shown: true,
            ..GridLine::default()
        };
        new.tick_length = 9.0;
        let steps = axis_steps(&Graph::default(), 0, GraphAxis::X, &old, &new);
        let kinds: Vec<&AxisChange> = steps
            .iter()
            .map(|s| match s {
                Step::Axis { change, .. } => change,
                _ => panic!("not an axis step"),
            })
            .collect();
        assert!(matches!(kinds[0], AxisChange::BreakRemove(0)));
        assert!(matches!(kinds.last(), Some(AxisChange::BreakAdd(f, t)) if *f == 6.0 && *t == 7.0));
        assert!(
            kinds
                .iter()
                .any(|c| matches!(c, AxisChange::Notation(Notation::Scientific)))
        );
        assert!(
            kinds
                .iter()
                .any(|c| matches!(c, AxisChange::Grid { major: true, .. }))
        );
        assert!(
            kinds
                .iter()
                .any(|c| matches!(c, AxisChange::TickLength(l) if *l == 9.0))
        );
        assert_eq!(kinds.len(), 5);
    }

    /// A cell the written file stores as a link is shown as the file reads back (Origin
    /// computes it on open); every other cell as the window has it.
    #[test]
    fn formula_cells_take_the_recomputed_value() {
        let text = |name: &str, v: &[&str]| Column {
            name: name.into(),
            data: ColumnData::Text(v.iter().map(|s| s.to_string()).collect()),
            ..Column::default()
        };
        let now = project(vec![num("A", &[1.0, 2.0]), num("B", &[1.0, 7.0])]);
        let back = project(vec![num("A", &[1.0, 2.0]), num("B", &[3.0, 7.0])]);
        let stored = project(vec![
            num("A", &[1.0, 2.0]),
            Column {
                data: ColumnData::Mixed(vec![
                    Cell::Text("cell://[Book2]Sheet1!A[1]".into()),
                    Cell::Number(7.0),
                ]),
                ..text("B", &[])
            },
        ]);
        let shown = recomputed(&now, &back, &stored);
        assert_eq!(shown, back);
        assert!(plan(&back, &shown).steps.is_empty());
        // a stored number is not a formula: the window's value stays
        let stored = project(vec![num("A", &[1.0, 2.0]), num("B", &[1.0, 7.0])]);
        assert_eq!(recomputed(&now, &back, &stored), now);
    }

    fn project(cols: Vec<Column>) -> Project {
        Project {
            root: Folder {
                windows: vec![Window::Workbook(Workbook {
                    id: WindowId(1),
                    name: "Book1".into(),
                    label: String::new(),
                    sheets: vec![Worksheet {
                        name: "Sheet1".into(),
                        columns: cols,
                    }],
                })],
                ..Folder::default()
            },
            ..Project::default()
        }
    }

    fn base() -> Project {
        project(vec![
            num("A", &[1.0, 2.0, 3.0, 4.0]),
            num("B", &[10.0, 20.0, 30.0, 40.0]),
        ])
    }

    fn cols(p: &mut Project) -> &mut Vec<Column> {
        match &mut p.root.windows[0] {
            Window::Workbook(b) => &mut b.sheets[0].columns,
            _ => unreachable!(),
        }
    }

    fn cref(c: &str) -> ColumnRef {
        ColumnRef {
            book_id: WindowId(1),
            book: "Book1".into(),
            sheet: "Sheet1".into(),
            column: c.into(),
        }
    }

    #[test]
    fn no_change_no_step() {
        let p = plan(&base(), &base());
        assert!(p.steps.is_empty() && p.unwritable.is_empty());
    }

    #[test]
    fn a_changed_cell_is_one_values_step() {
        let mut now = base();
        cols(&mut now)[1].data = ColumnData::Numeric(vec![10.0, 21.5, 30.0, 40.0]);
        let p = plan(&base(), &now);
        assert_eq!(
            p.steps,
            vec![Step::Values {
                col: cref("B"),
                data: ColumnData::Numeric(vec![10.0, 21.5, 30.0, 40.0]),
            }]
        );
        // The same value typed again is no change: compared bit for bit, not by display.
        let mut same = base();
        cols(&mut same)[1].data = ColumnData::Numeric(vec![10.0, 20.0, 30.0, 40.0]);
        assert!(plan(&base(), &same).steps.is_empty());
        // -0 is not +0: the file would change.
        let (z, nz) = (
            ColumnData::Numeric(vec![0.0]),
            ColumnData::Numeric(vec![-0.0]),
        );
        assert!(!same_data(&z, &nz));
        // A column of numbers only has no empty cell, one of texts only no missing value:
        // there the layout stands for both.
        assert!(same_data(
            &ColumnData::Numeric(vec![MISSING]),
            &ColumnData::Mixed(vec![Cell::Empty])
        ));
        assert!(same_data(
            &ColumnData::Text(vec![String::new()]),
            &ColumnData::Mixed(vec![Cell::Empty])
        ));
        // A Text & Numeric column keeps the empty cell, the empty text and the missing value
        // apart: the read back must not forgive what the window would show differently.
        let m = |c: Cell| ColumnData::Mixed(vec![Cell::Text("t".into()), c]);
        let three = [
            m(Cell::Empty),
            m(Cell::Text(String::new())),
            m(Cell::Number(MISSING)),
        ];
        for (i, a) in three.iter().enumerate() {
            for (j, b) in three.iter().enumerate() {
                assert_eq!(same_data(a, b), i == j, "{a:?} vs {b:?}");
            }
        }
    }

    #[test]
    fn rows_inserted_in_every_column_are_one_row_step() {
        let mut now = base();
        cols(&mut now)[0].data = ColumnData::Numeric(vec![1.0, MISSING, MISSING, 2.0, 3.0, 4.0]);
        cols(&mut now)[1].data =
            ColumnData::Numeric(vec![10.0, MISSING, MISSING, 20.0, 30.0, 40.0]);
        let p = plan(&base(), &now);
        assert_eq!(
            p.steps[0],
            Step::InsertRows {
                book_id: WindowId(1),
                book: "Book1".into(),
                sheet: "Sheet1".into(),
                at: 1,
                count: 2,
            }
        );
        // The values steps follow; the executor writes them only where the rows left a
        // difference.
        assert!(
            p.steps[1..]
                .iter()
                .all(|s| matches!(s, Step::Values { .. }))
        );
    }

    #[test]
    fn rows_deleted_from_every_column_are_one_row_step() {
        let mut now = base();
        cols(&mut now)[0].data = ColumnData::Numeric(vec![1.0, 4.0]);
        cols(&mut now)[1].data = ColumnData::Numeric(vec![10.0, 40.0]);
        let p = plan(&base(), &now);
        assert_eq!(
            p.steps[0],
            Step::DeleteRows {
                book_id: WindowId(1),
                book: "Book1".into(),
                sheet: "Sheet1".into(),
                at: 1,
                count: 2,
            }
        );
    }

    #[test]
    fn rows_that_differ_per_column_are_values_only() {
        let mut now = base();
        // A grew at its end, B shrank: no one block of rows explains both.
        cols(&mut now)[0].data = ColumnData::Numeric(vec![1.0, 2.0, 3.0, 4.0, 5.0]);
        cols(&mut now)[1].data = ColumnData::Numeric(vec![10.0, 20.0]);
        let p = plan(&base(), &now);
        assert_eq!(p.steps.len(), 2);
        assert!(p.steps.iter().all(|s| matches!(s, Step::Values { .. })));
    }

    #[test]
    fn designation_and_labels_are_their_own_steps() {
        let mut now = base();
        cols(&mut now)[0].designation = Designation::X;
        cols(&mut now)[1].units = "mV".into();
        cols(&mut now)[1].long_name = "Signal".into();
        let p = plan(&base(), &now);
        assert_eq!(
            p.steps,
            vec![
                Step::Designation {
                    col: cref("A"),
                    to: Designation::X
                },
                Step::Label {
                    col: cref("B"),
                    long_name: Some("Signal".into()),
                    units: Some("mV".into()),
                    comments: None,
                },
            ]
        );
        assert_eq!(
            p.steps[1].describe(),
            (
                "Column B in Book1, Sheet1".to_string(),
                "long name, units".to_string()
            )
        );
    }

    #[test]
    fn a_column_added_at_the_end_is_added_and_one_in_the_middle_is_not() {
        let mut now = base();
        cols(&mut now).push(num("C", &[7.0]));
        let p = plan(&base(), &now);
        assert!(matches!(&p.steps[..], [Step::AddColumn { column, .. }] if column.name == "C"));
        let mut mid = base();
        cols(&mut mid).insert(1, num("C", &[7.0]));
        let p = plan(&base(), &mid);
        assert!(p.steps.is_empty());
        assert_eq!(p.unwritable.len(), 1);
        assert!(p.unwritable[0].1.why.contains("end of a sheet"));
    }

    #[test]
    fn a_deleted_column_and_a_moved_one() {
        let mut now = base();
        cols(&mut now).remove(1);
        assert_eq!(
            plan(&base(), &now).steps,
            vec![Step::DeleteColumn { col: cref("B") }]
        );
        let mut moved = base();
        cols(&mut moved).swap(0, 1);
        let p = plan(&base(), &moved);
        assert!(p.unwritable.is_empty());
        assert!(matches!(
            &p.steps[..],
            [Step::MoveColumns { order, .. }] if order[..2] == ["B".to_string(), "A".to_string()]
        ));
    }

    /// Two columns of one name (`17713921__Master_Origin_data.opju`, data6pwaveA: A, C, A, B):
    /// each is compared with itself, so an unedited sheet has no change; a change to either is
    /// refused, since the writer names columns by name; the other columns save as usual.
    #[test]
    fn two_columns_of_one_name_are_told_apart_by_place() {
        let mut second = num("A", &[]);
        second.long_name = String::new();
        let mut first = num("A", &[1.0, 2.0]);
        first.long_name = "T".into();
        let file = project(vec![first, num("C", &[3.0]), second, num("B", &[4.0])]);
        let p = plan(&file, &file.clone());
        assert!(p.steps.is_empty() && p.unwritable.is_empty(), "{p:?}");
        let mut now = file.clone();
        cols(&mut now)[2].units = "K".into();
        cols(&mut now)[3].data = ColumnData::Numeric(vec![5.0]);
        let p = plan(&file, &now);
        assert_eq!(
            p.steps,
            vec![Step::Values {
                col: cref("B"),
                data: ColumnData::Numeric(vec![5.0]),
            }]
        );
        assert_eq!(p.unwritable.len(), 1);
        assert_eq!(p.unwritable[0].1.why, SHARED_COLUMN);
        assert_eq!(p.unwritable[0].1.change, "units");
    }

    #[test]
    fn books_made_here_are_new_books_of_the_file() {
        let mut now = base();
        now.root.windows.push(Window::Workbook(Workbook {
            id: Default::default(),
            name: "FitCurve1".into(),
            label: String::new(),
            sheets: vec![Worksheet {
                name: "Sheet1".into(),
                columns: vec![num("A", &[1.0])],
            }],
        }));
        let p = plan(&base(), &now);
        assert!(
            matches!(&p.steps[..], [Step::NewBook { book, sheets, .. }] if book == "FitCurve1" && sheets.len() == 1)
        );
        let mut shown = now.clone();
        let mut back = base();
        back.root.windows.push(Window::Workbook(Workbook {
            id: WindowId(77),
            name: "FitCurve1".into(),
            ..Default::default()
        }));
        if let Some(p) = crate::savegraph::align(&shown, &back) {
            shown = p;
        }
        assert!(
            matches!(shown.root.windows.last(), Some(Window::Workbook(b)) if b.id == WindowId(77))
        );
    }

    #[test]
    fn refusals_read_as_sentences() {
        let m = r#"column ColumnRef { book: "Book1", sheet: "Sheet1", column: "C" } keeps its texts in a string set (codec 04), which the writer does not write"#;
        assert_eq!(
            plain(m),
            "its text is stored as a string list, which cannot be written yet"
        );
        assert!(plain("label of 300 bytes; at most 127 are written").contains("127"));
        // An unknown reason is shown as given, without the debug form of the column.
        let other = r#"column ColumnRef { book: "B", sheet: "S", column: "C" }: something new"#;
        assert_eq!(plain(other), "column C: something new");
    }

    #[test]
    fn save_as_keeps_the_format() {
        assert_eq!(
            target_path(Path::new("/d/x.opju"), "opju"),
            PathBuf::from("/d/x.opju")
        );
        assert_eq!(
            target_path(Path::new("/d/x.OPJU"), "opju"),
            PathBuf::from("/d/x.OPJU")
        );
        // Another extension is never a conversion: the document's own is added.
        assert_eq!(
            target_path(Path::new("/d/x.opj"), "opju"),
            PathBuf::from("/d/x.opj.opju")
        );
        assert_eq!(
            target_path(Path::new("/d/data"), "opj"),
            PathBuf::from("/d/data.opj")
        );
        assert_eq!(
            backup_path(Path::new("/d/R0-2.opju")),
            PathBuf::from("/d/R0-2.opju.exodus-backup")
        );
    }

    #[test]
    fn two_books_of_one_name_are_told_apart_by_id() {
        // As in 10715905__Fig2b.opju: a book of loose datasets and a worksheet, both Book1,
        // Sheet1. A row deleted in the second reaches the second only.
        let mut b = base();
        let mut second = b.root.windows[0].clone();
        if let Window::Workbook(w) = &mut second {
            w.id = WindowId(2);
        }
        b.root.windows.push(second);
        let mut now = b.clone();
        if let Window::Workbook(w) = &mut now.root.windows[1] {
            for c in &mut w.sheets[0].columns {
                if let ColumnData::Numeric(v) = &mut c.data {
                    v.remove(1);
                }
            }
        }
        let p = plan(&b, &now);
        assert!(p.unwritable.is_empty(), "{:?}", p.unwritable);
        assert!(!p.steps.is_empty());
        assert!(
            p.steps.iter().all(|s| s.key().0 == WindowId(2)),
            "{:?}",
            p.steps
        );
        // Unchanged, the pair is no reason to refuse.
        assert!(plan(&b, &b).unwritable.is_empty());
    }

    #[test]
    fn two_sheets_of_one_name_in_one_book_are_not_written() {
        // Two sheets of one book both named "" (old .opj): a step names a sheet by its name
        // in the file, which cannot say which of the two is meant.
        let mut b = base();
        if let Window::Workbook(w) = &mut b.root.windows[0] {
            w.sheets[0].name.clear();
            let s = w.sheets[0].clone();
            w.sheets.push(s);
        }
        let mut now = b.clone();
        cols(&mut now)[0].long_name = "x".into();
        let p = plan(&b, &now);
        assert!(p.steps.is_empty(), "{:?}", p.steps);
        assert_eq!(p.unwritable[0].1.why, SHARED);
    }

    #[cfg(unix)]
    #[test]
    fn files_are_replaced_whole_and_keep_their_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("exodus-save-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.opju");
        std::fs::write(&a, b"old").unwrap();
        std::fs::set_permissions(&a, std::fs::Permissions::from_mode(0o640)).unwrap();
        write_atomic(&a, b"new").unwrap();
        assert_eq!(std::fs::read(&a).unwrap(), b"new");
        let mode = std::fs::metadata(&a).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o640);
        let leftovers = std::fs::read_dir(&dir).unwrap().count();
        assert_eq!(leftovers, 1, "a temporary file was left");
        // One file under two names; a file that does not exist is no other's.
        let link = dir.join("link.opju");
        std::fs::hard_link(&a, &link).unwrap();
        assert!(same_file(&a, &link));
        assert!(!same_file(&a, &dir.join("b.opju")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_document_without_an_extension_gets_none() {
        assert_eq!(
            proposed_name(Path::new("/d/R0-2.opju"), " copy"),
            "R0-2 copy.opju"
        );
        assert_eq!(proposed_name(Path::new("/d/notes"), " copy"), "notes copy");
        assert_eq!(
            target_path(Path::new("/d/x.opj"), ""),
            PathBuf::from("/d/x.opj")
        );
    }

    #[test]
    fn plot_style_changes_become_steps_and_a_hidden_plot_goes_last() {
        use exodus_model::{Layer, Plot};
        let plot = |n: &str| Plot {
            name: n.into(),
            ..Plot::default()
        };
        let g = Graph {
            name: "Graph1".into(),
            ..Graph::default()
        };
        let old = vec![plot("a"), plot("b"), plot("c")];
        let mut new = old.clone();
        new[0].style.color = Rgba(1, 2, 3, 255);
        new[0].style.line_width = 2.0;
        new[2].style.symbol = Symbol::Diamond;
        new[2].style.line_width = old[2].style.line_width + 0.003;
        new.remove(1);
        let (steps, bad) = plot_steps(&g, 0, &old, &new, &|_| true, &|_| false);
        assert!(bad.is_empty());
        let got: Vec<(usize, PlotChange)> = steps
            .iter()
            .map(|s| match s {
                Step::Plot { plot, change, .. } => (*plot, change.clone()),
                _ => panic!(),
            })
            .collect();
        assert_eq!(
            got,
            vec![
                (0, PlotChange::Color(Rgba(1, 2, 3, 255))),
                (0, PlotChange::Width(2.0)),
                (2, PlotChange::Symbol(Symbol::Diamond)),
                (1, PlotChange::Hide),
            ]
        );
        let _ = Layer::default();
        assert!(
            plot_steps(&g, 0, &old, &old, &|_| true, &|_| false)
                .0
                .is_empty()
        );
    }

    fn changes(steps: &[Step]) -> Vec<(usize, PlotChange)> {
        steps
            .iter()
            .map(|s| match s {
                Step::Plot { plot, change, .. } => (*plot, change.clone()),
                _ => panic!(),
            })
            .collect()
    }

    #[test]
    fn a_type_change_is_one_step_and_the_style_follows_the_rule_not_the_old_style() {
        use exodus_model::plotkind::restyle_for_kind;
        let g = Graph::default();
        let line = Plot {
            name: "a".into(),
            kind: PlotKind::Line,
            style: exodus_model::PlotStyle {
                color: Rgba(9, 9, 9, 255),
                ..Default::default()
            },
            ..Plot::default()
        };
        let old = vec![line.clone()];
        // Line -> Column: the type, no step for the fill or the connection the rule gives.
        let mut col = line.clone();
        col.kind = PlotKind::Column;
        col.style = restyle_for_kind(&line.style, PlotKind::Line, PlotKind::Column);
        let (steps, bad) = plot_steps(&g, 0, &old, &[col.clone()], &|_| true, &|_| false);
        assert!(bad.is_empty());
        assert_eq!(
            changes(&steps),
            vec![(0, PlotChange::Kind(PlotKind::Column))]
        );
        // Line -> Scatter, then a hollow symbol and a new colour: type, colour, hollow.
        let mut sc = line.clone();
        sc.kind = PlotKind::Scatter;
        sc.style = restyle_for_kind(&line.style, PlotKind::Line, PlotKind::Scatter);
        sc.style.symbol_hollow = true;
        sc.style.color = Rgba(1, 1, 1, 255);
        let (steps, _) = plot_steps(&g, 0, &old, &[sc], &|_| true, &|_| false);
        assert_eq!(
            changes(&steps),
            vec![
                (0, PlotChange::Kind(PlotKind::Scatter)),
                (0, PlotChange::Color(Rgba(1, 1, 1, 255))),
                (0, PlotChange::Hollow(true)),
            ]
        );
        // The line switched off and the Step type are connections.
        let mut off = line.clone();
        off.style.connect = Connect::NoLine;
        let (steps, bad) = plot_steps(&g, 0, &old, &[off], &|_| true, &|_| false);
        assert!(bad.is_empty());
        assert_eq!(
            changes(&steps),
            vec![(0, PlotChange::Connect(Connect::NoLine))]
        );
        let mut step = line.clone();
        step.style.connect = Connect::StepHorizontal;
        let (steps, _) = plot_steps(&g, 0, &old, &[step], &|_| true, &|_| false);
        assert_eq!(
            changes(&steps),
            vec![(0, PlotChange::Connect(Connect::StepHorizontal))]
        );
    }

    #[test]
    fn plots_only_the_window_has_are_added_after_the_hides_and_fit_curves_are_left_out() {
        let g = Graph::default();
        let mk = |n: &str| Plot {
            name: n.into(),
            ..Plot::default()
        };
        let old = vec![mk("a"), mk("b")];
        // b hidden, c shown or added in the middle, fit curve f only in the window.
        let new = vec![mk("a"), mk("c"), mk("f")];
        let (steps, _) = plot_steps(&g, 0, &old, &new, &|p| p.name != "f", &|_| false);
        let got = changes(&steps);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0], (1, PlotChange::Hide));
        assert!(matches!(&got[1], (1, PlotChange::Add(p)) if p.name == "c"));
        // A plot inserted before a kept one does not make the kept one look hidden.
        let (steps, _) = plot_steps(
            &g,
            0,
            &old,
            &[mk("c"), mk("a"), mk("b")],
            &|_| true,
            &|_| false,
        );
        assert_eq!(changes(&steps).len(), 1);
    }
}
