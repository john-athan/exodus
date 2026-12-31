//! Plot styles as the inspector edits them: what a choice does to a [`PlotStyle`], which choices
//! the file writer takes, and the undoable change. Pure: no drawing, no window.
//!
//! A graph the file holds is saved through `ProjectEdit` (`docs/saving.md`, "Graphs"), which
//! writes plot colour, line width and style, symbol shape, size and colour, open symbols, the
//! plot type and how its line runs, hides and shows a plot and adds one. Every other choice is
//! refused for such a graph, with a reason the inspector shows on the disabled control. Graphs
//! made in Exodus keep their whole style in the companion file, so only what the drawing
//! cannot show is refused there.

use exodus_model::plotkind::{changes_type, draws_line, draws_symbols, restyle_for_kind};
use exodus_model::{Connect, Graph, Layer, Plot, PlotKind, PlotStyle, Rgba, Symbol};

/// A plot type of the inspector: the six types of [`CHANGEABLE`] and Step, which is a line plot
/// whose line runs in steps (Origin's "Step" plot type).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlotType {
    Line,
    Scatter,
    LineSymbol,
    Column,
    Bar,
    Area,
    Step,
}

impl PlotType {
    pub const ALL: [PlotType; 7] = [
        PlotType::Line,
        PlotType::Scatter,
        PlotType::LineSymbol,
        PlotType::Column,
        PlotType::Bar,
        PlotType::Area,
        PlotType::Step,
    ];

    pub fn name(self) -> &'static str {
        match self {
            PlotType::Line => "Line",
            PlotType::Scatter => "Scatter",
            PlotType::LineSymbol => "Line + Symbol",
            PlotType::Column => "Column",
            PlotType::Bar => "Bar",
            PlotType::Area => "Area",
            PlotType::Step => "Step",
        }
    }

    /// The type a plot of `kind` and `style` is, `None` for a kind that cannot be changed.
    pub fn of(kind: PlotKind, style: &PlotStyle) -> Option<PlotType> {
        Some(match kind {
            PlotKind::Line if style.connect == Connect::StepHorizontal => PlotType::Step,
            PlotKind::Line => PlotType::Line,
            PlotKind::Scatter => PlotType::Scatter,
            PlotKind::LineSymbol => PlotType::LineSymbol,
            PlotKind::Column => PlotType::Column,
            PlotKind::Bar => PlotType::Bar,
            PlotKind::Area => PlotType::Area,
            _ => return None,
        })
    }

    /// The plot kind the type is stored as.
    pub fn kind(self) -> PlotKind {
        match self {
            PlotType::Line | PlotType::Step => PlotKind::Line,
            PlotType::Scatter => PlotKind::Scatter,
            PlotType::LineSymbol => PlotKind::LineSymbol,
            PlotType::Column => PlotKind::Column,
            PlotType::Bar => PlotKind::Bar,
            PlotType::Area => PlotKind::Area,
        }
    }
}

/// The kind and style of a plot after it is changed to `to`: the style rule of the file's writer
/// ([`restyle_for_kind`]), then the connection: Step runs in steps, Line from Step is straight
/// again.
pub fn retype(kind: PlotKind, style: &PlotStyle, to: PlotType) -> (PlotKind, PlotStyle) {
    let mut s = restyle_for_kind(style, kind, to.kind());
    match to {
        PlotType::Step => s.connect = Connect::StepHorizontal,
        PlotType::Line if s.connect == Connect::StepHorizontal => s.connect = Connect::Straight,
        _ => {}
    }
    (to.kind(), s)
}

/// A line style button of the inspector. The first four are Origin's codes 0 to 3; the other
/// codes (4 to 7) are read and drawn but have no button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Solid,
    Dash,
    Dot,
    DashDot,
    /// No line between the points.
    None,
}

impl LineKind {
    pub const ALL: [LineKind; 5] = [
        LineKind::Solid,
        LineKind::Dash,
        LineKind::Dot,
        LineKind::DashDot,
        LineKind::None,
    ];

    /// Origin's line style code; `None` for a line that is switched off (stored by no code).
    pub fn code(self) -> Option<u8> {
        match self {
            LineKind::Solid => Some(0),
            LineKind::Dash => Some(1),
            LineKind::Dot => Some(2),
            LineKind::DashDot => Some(3),
            LineKind::None => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            LineKind::Solid => "Solid",
            LineKind::Dash => "Dash",
            LineKind::Dot => "Dot",
            LineKind::DashDot => "Dash dot",
            LineKind::None => "No line",
        }
    }
}

/// Origin's line styles as dash and gap lengths in line widths (`exodus_opj`'s
/// `dash_pattern`, which is private there; the script `x1-plot-style` reads each back).
const PATTERNS: [&[f64]; 8] = [
    &[],
    &[4.0, 2.0],
    &[1.0, 2.0],
    &[4.0, 2.0, 1.0, 2.0],
    &[4.0, 2.0, 1.0, 2.0, 1.0, 2.0],
    &[2.0, 1.0],
    &[1.0, 1.0],
    &[2.0, 1.0, 1.0, 1.0],
];

/// The width dashes scale with: the line width, at least half a point, 1 for a zero width
/// (what the file's reader does).
fn dash_unit(width: f64) -> f64 {
    if width > 0.0 { width.max(0.5) } else { 1.0 }
}

/// The dash pattern of Origin's line style `code` for a line `width` points wide.
pub fn dash_for(code: u8, width: f64) -> Vec<f64> {
    let u = dash_unit(width);
    PATTERNS
        .get(usize::from(code))
        .map_or_else(Vec::new, |p| p.iter().map(|d| d * u).collect())
}

/// Origin's line style code of a plot's dash pattern; `None` for a pattern that is none of them.
pub fn dash_code(s: &PlotStyle) -> Option<u8> {
    if s.dash.is_empty() {
        return Some(0);
    }
    let u = dash_unit(s.line_width);
    let mut best: Option<(u8, f64)> = None;
    for (code, pat) in PATTERNS.iter().enumerate().skip(1) {
        if pat.len() != s.dash.len() {
            continue;
        }
        let err: f64 = pat
            .iter()
            .zip(&s.dash)
            .map(|(p, d)| (d / u - p).abs() / p)
            .fold(0.0, f64::max);
        if err <= 0.25 && best.is_none_or(|b| err < b.1) {
            best = Some((code as u8, err));
        }
    }
    best.map(|b| b.0)
}

/// The button a plot's line stands for, `None` when none does (codes 4 to 7, other connections).
pub fn line_kind(s: &PlotStyle) -> Option<LineKind> {
    if s.connect == Connect::NoLine {
        return Some(LineKind::None);
    }
    if s.connect != Connect::Straight {
        return None;
    }
    match dash_code(s)? {
        0 => Some(LineKind::Solid),
        1 => Some(LineKind::Dash),
        2 => Some(LineKind::Dot),
        3 => Some(LineKind::DashDot),
        _ => None,
    }
}

pub fn set_line_kind(s: &mut PlotStyle, k: LineKind) {
    match k.code() {
        None => s.connect = Connect::NoLine,
        Some(c) => {
            if s.connect == Connect::NoLine {
                s.connect = Connect::Straight;
            }
            s.dash = dash_for(c, s.line_width);
        }
    }
}

/// Sets the line width; the dashes keep their style and follow the width.
pub fn set_width(s: &mut PlotStyle, w: f64) {
    let code = dash_code(s);
    s.line_width = w;
    if let Some(c) = code {
        s.dash = dash_for(c, w);
    }
}

/// A point value as the stepper and the fields keep it: hundredths of a point, so a change is
/// always larger than the 0.004 pt by which a written file reads back differently.
pub fn quantize(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

/// The most a width or size may be (what the file stores, `graph_edit.rs`).
pub const MAX_POINTS: f64 = 131.0;

/// Sets the plot's colour the way the file's writer does: a scatter plot's symbols have no
/// colour of their own, a line and symbol plot's keep theirs unless they follow the line.
pub fn set_color(s: &mut PlotStyle, kind: PlotKind, c: Rgba) {
    s.color = c;
    if kind == PlotKind::LineSymbol {
        s.symbol_color = s.symbol_color.filter(|&sc| sc != c);
    } else {
        s.symbol_color = None;
    }
}

/// Sets the colour of a line and symbol plot's symbols; the line's colour means "follows".
pub fn set_symbol_color(s: &mut PlotStyle, c: Rgba) {
    s.symbol_color = (c != s.color).then_some(c);
}

/// A colour typed as `#RRGGBB`, `RRGGBB` or `#RGB`. The reason when it is none.
pub fn parse_hex(text: &str) -> Result<Rgba, String> {
    let t = text.trim().trim_start_matches('#');
    let digits: Option<Vec<u8>> = t.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect();
    let bad = || {
        format!(
            "\"{}\" is not a colour: type #RRGGBB, such as #1A6FDF",
            text.trim()
        )
    };
    let digits = digits.ok_or_else(bad)?;
    match digits.as_slice() {
        [r, g, b] => Ok(Rgba(r * 17, g * 17, b * 17, 255)),
        [r1, r2, g1, g2, b1, b2] => Ok(Rgba(r1 * 16 + r2, g1 * 16 + g2, b1 * 16 + b2, 255)),
        _ => Err(bad()),
    }
}

pub fn hex(c: Rgba) -> String {
    format!("#{:02X}{:02X}{:02X}", c.0, c.1, c.2)
}

/// A width or size typed in points.
pub fn parse_points(text: &str, what: &str) -> Result<f64, String> {
    let t = text.trim().trim_end_matches("pt").trim().replace(',', ".");
    let v: f64 = t
        .parse()
        .map_err(|_| format!("\"{}\" is not a number of points", text.trim()))?;
    if !v.is_finite() || !(0.0..=MAX_POINTS).contains(&v) {
        return Err(format!("A {what} must be between 0 and {MAX_POINTS} pt"));
    }
    Ok(quantize(v))
}

/// What a choice changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prop {
    Color,
    SymbolColor,
    Width,
    Line,
    Symbol,
    Size,
    Hollow,
    Hide,
    Kind,
    Fill,
    Edge,
    ErrorBars,
    Data,
    Order,
    Transparency,
    Labels,
}

impl Prop {
    pub fn name(self) -> &'static str {
        match self {
            Prop::Color => "colour",
            Prop::Transparency => "transparency",
            Prop::Labels => "point labels",
            Prop::SymbolColor => "symbol colour",
            Prop::Fill => "fill colour",
            Prop::Edge => "symbol edge width",
            Prop::ErrorBars => "error bar style",
            Prop::Data => "columns",
            Prop::Order => "draw order",
            Prop::Width => "line width",
            Prop::Line => "line style",
            Prop::Symbol => "symbol",
            Prop::Size => "symbol size",
            Prop::Hollow => "hollow symbols",
            Prop::Hide => "visibility",
            Prop::Kind => "plot type",
        }
    }
}

/// Where a plot is: whether its graph is the file's, the layer, its place, and whether a fit
/// of the graph points at plots by number.
pub struct Where<'a> {
    pub file: bool,
    pub layer: &'a Layer,
    #[allow(dead_code)]
    pub index: usize,
    pub fits: bool,
}

fn names_plots(t: &str) -> bool {
    t.contains("\\l(") || t.contains("\\L(") || t.contains("%(")
}

/// Why the choice cannot be made for the plot, or `None`. For a graph of the file these are the
/// writer's refusals (`graph_edit.rs`), so Save never meets one the inspector let through.
pub fn refusal(prop: Prop, at: &Where<'_>, plot: &Plot) -> Option<String> {
    let kind = plot.kind;
    if kind == PlotKind::ColorMap {
        return Some(
            "A colour-mapped plot is drawn from its levels; its style is not written.".into(),
        );
    }
    if prop == Prop::Hide && at.file && plot.style.right_y {
        return Some(crate::figure::RIGHT_Y_KEPT.into());
    }
    let draws_symbols = draws_symbols(kind);
    let symbols_only =
        "Only scatter and line + symbol plots draw symbols; change the plot type first.";
    match prop {
        Prop::Data => {
            if plot.function.is_some() || plot.cells.is_some() {
                Some("This plot does not draw worksheet columns.".into())
            } else if plot.x_error.is_some() {
                Some("A plot with x error bars keeps its columns; not written yet.".into())
            } else if at.fits {
                Some("A fit of this graph belongs to the columns it was made from.".into())
            } else {
                None
            }
        }
        Prop::Order => (at.layer.plots.len() < 2).then(|| "The layer has only one plot.".into()),
        Prop::Fill => {
            if !exodus_opj::has_fill_field(kind) {
                Some("Only columns, bars and box charts have a fill colour of their own.".into())
            } else if at.file && !plot.style.points.is_empty() {
                Some("Points of this plot have fills of their own; not written yet.".into())
            } else {
                None
            }
        }
        Prop::Edge => (!draws_symbols || !plot.style.symbol_hollow)
            .then(|| "Only open symbols have an edge width.".into()),
        Prop::ErrorBars => plot
            .style
            .error_bar
            .is_none()
            .then(|| "This plot has no error bars.".into()),
        Prop::Color => None,
        Prop::Transparency => crate::transparency::refusal(at),
        Prop::Labels => crate::labels::refusal(at, plot.kind),
        Prop::SymbolColor => {
            if kind != PlotKind::LineSymbol {
                Some("Only a line + symbol plot has a symbol colour of its own; a scatter plot's is its colour.".into())
            } else {
                None
            }
        }
        Prop::Width => (kind == PlotKind::Scatter).then(|| "A scatter plot draws no line.".into()),
        Prop::Line => {
            if kind == PlotKind::Scatter {
                Some("A scatter plot draws no line.".into())
            } else if at.file && kind == PlotKind::Box {
                Some("A box chart keeps its outline style elsewhere; it is not written.".into())
            } else {
                None
            }
        }
        Prop::Symbol => {
            if !draws_symbols {
                Some(symbols_only.into())
            } else if !plot.style.points.is_empty() {
                Some("Points of this plot have styles of their own that follow its symbol; not written yet.".into())
            } else {
                None
            }
        }
        Prop::Size => (!draws_symbols).then(|| symbols_only.into()),
        Prop::Hollow => {
            if !draws_symbols {
                Some(symbols_only.into())
            } else if at.file && !plot.style.points.is_empty() {
                Some("Points of this plot have styles of their own that follow its symbol; not written yet.".into())
            } else {
                None
            }
        }
        Prop::Hide => hide_refusal(at, plot),
        Prop::Kind => {
            if !changes_type(kind) {
                Some("Only line, scatter, line + symbol, column, bar and area plots change their type.".into())
            } else if at.file && plot.function.is_some() {
                Some("A function plot has no worksheet data to change the type of.".into())
            } else if at.file && !plot.style.points.is_empty() {
                Some("Points of this plot have styles of their own that follow its type; not written yet.".into())
            } else {
                None
            }
        }
    }
}

/// Why the line cannot be switched off, or `None`.
pub fn no_line_refusal(at: &Where<'_>, plot: &Plot) -> Option<String> {
    if let Some(r) = refusal(Prop::Line, at, plot) {
        return Some(r);
    }
    if !draws_line(plot.kind) {
        return Some("Only line, line + symbol and area plots draw a line to switch off.".into());
    }
    None
}

fn hide_refusal(at: &Where<'_>, plot: &Plot) -> Option<String> {
    if at.file {
        if at.layer.plots.len() < 2 {
            return Some(
                "The layer's only plot stays: a layer without plots is not written.".into(),
            );
        }
        if plot.function.is_some() {
            return Some("A function plot is not hidden in the file.".into());
        }
        if at.layer.plots.iter().any(|p| !p.style.points.is_empty()) {
            return Some("Points of this layer have styles of their own that follow its plots; not written yet.".into());
        }
    }
    if at.layer.color_scale.is_some() {
        return Some(
            "The layer has a colour scale, which names its plot by number; not written yet.".into(),
        );
    }
    if at.fits {
        return Some(
            "A fit of this graph points at its plots by number; hiding one is not available yet."
                .into(),
        );
    }
    None
}

/// Whether a legend or text of the graph names plots by number, which hiding one renumbers.
#[allow(dead_code)]
pub fn graph_names_plots(g: &Graph) -> bool {
    g.layers
        .iter()
        .flat_map(|l| l.legend.iter().chain(&l.texts))
        .any(|t| names_plots(&t.text))
}

/// The refusal of hiding a plot, with the graph-wide rule (legends that name plots) first.
pub fn hide_refusal_in(_g: &Graph, at: &Where<'_>, plot: &Plot) -> Option<String> {
    // A legend or text that names plots by number is rewritten by the writer when the plot goes
    // (`delete_plot`); where it cannot be, Save refuses with the reason.
    refusal(Prop::Hide, at, plot)
}

/// Choices `Match` copies, in order (the colour before the symbol colour, which follows it).
pub const MATCH: [Prop; 7] = [
    Prop::Color,
    Prop::SymbolColor,
    Prop::Width,
    Prop::Line,
    Prop::Symbol,
    Prop::Size,
    Prop::Hollow,
];

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 0.004
}

/// Whether two styles agree on the choice.
pub fn same(prop: Prop, a: &PlotStyle, b: &PlotStyle) -> bool {
    match prop {
        Prop::Color => a.color == b.color,
        Prop::SymbolColor => a.symbol_color.unwrap_or(a.color) == b.symbol_color.unwrap_or(b.color),
        Prop::Width => near(a.line_width, b.line_width),
        Prop::Line => a.connect == b.connect && dash_code(a) == dash_code(b),
        Prop::Symbol => a.symbol == b.symbol,
        Prop::Size => near(a.symbol_size, b.symbol_size),
        Prop::Hollow => a.symbol_hollow == b.symbol_hollow,
        Prop::Fill => a.fill == b.fill,
        Prop::Edge => a.symbol_edge == b.symbol_edge,
        Prop::ErrorBars => a.error_bar == b.error_bar,
        // Each colour carries its own.
        Prop::Data | Prop::Order | Prop::Transparency => true,
        Prop::Labels => a.labels == b.labels,
        Prop::Hide | Prop::Kind => true,
    }
}

/// Makes the symbols open or solid the way the file's writer does: the inside and the edge go
/// back to their automatic values.
pub fn set_hollow(s: &mut PlotStyle, hollow: bool) {
    s.symbol_hollow = hollow;
    s.symbol_fill = None;
    s.symbol_edge = None;
}

/// Gives `to` the choice `from` has.
pub fn copy(prop: Prop, kind: PlotKind, from: &PlotStyle, to: &mut PlotStyle) {
    match prop {
        Prop::Color => set_color(to, kind, from.color),
        Prop::SymbolColor => set_symbol_color(to, from.symbol_color.unwrap_or(from.color)),
        Prop::Width => set_width(to, from.line_width),
        Prop::Line => {
            to.connect = from.connect;
            match dash_code(from) {
                Some(c) => to.dash = dash_for(c, to.line_width),
                None => to.dash = from.dash.clone(),
            }
        }
        Prop::Symbol => to.symbol = from.symbol,
        Prop::Size => to.symbol_size = from.symbol_size,
        Prop::Hollow => set_hollow(to, from.symbol_hollow),
        Prop::Fill => to.fill = from.fill,
        Prop::Edge => to.symbol_edge = from.symbol_edge,
        Prop::ErrorBars => to.error_bar = from.error_bar,
        Prop::Data | Prop::Order | Prop::Transparency => {}
        Prop::Labels => to.labels = from.labels.clone(),
        Prop::Hide | Prop::Kind => {}
    }
}

/// One plot's part of a change.
#[derive(Clone, Debug, PartialEq)]
pub enum PlotEdit {
    /// The plot at `plot` takes `after` as its style, or `before` back.
    Style {
        plot: usize,
        before: Box<PlotStyle>,
        after: Box<PlotStyle>,
    },
    /// The plot at `plot` changes its type, with the style the type gives it ([`retype`]).
    Kind {
        plot: usize,
        before: Box<(PlotKind, PlotStyle)>,
        after: Box<(PlotKind, PlotStyle)>,
    },
    /// The plot at `plot` is left out of the graph (Origin's "Show" unticked), or put back.
    Hide { plot: usize, was: Box<Plot> },
    /// A hidden plot is shown again at place `at` among the drawn ones, or hidden again.
    Show { at: usize, plot: Box<Plot> },
    /// A plot is added at place `at` (dropped from a worksheet column), or taken out again.
    Add { at: usize, plot: Box<Plot> },
    /// Two neighbouring plots swap their places in the drawing order.
    Move { from: usize, to: usize },
    /// The plot at `plot` draws other columns: its name and references change.
    Data {
        plot: usize,
        before: Box<Plot>,
        after: Box<Plot>,
    },
    /// The page size in points.
    Page {
        before: (f64, f64),
        after: (f64, f64),
    },
    /// The page and all layers, for a step that adds, removes or moves layers (`panels.rs`).
    Whole {
        before: Box<Figure>,
        after: Box<Figure>,
    },
    /// Edits of several layers as one step (`objects.rs`).
    Layers(Vec<(usize, PlotEdit)>),
    /// The layer's texts, legend, drawn objects and frame (`objects.rs`).
    Objects {
        before: Box<crate::objects::Objects>,
        after: Box<crate::objects::Objects>,
    },
}

/// A graph's page size and layers.
#[derive(Clone, Debug, PartialEq)]
pub struct Figure {
    pub size: (f64, f64),
    pub layers: Vec<Layer>,
}

impl Figure {
    pub fn of(g: &Graph) -> Self {
        Figure {
            size: (g.width, g.height),
            layers: g.layers.clone(),
        }
    }
}

/// Plot styles of one layer changed in one undoable step. Hides come last, from the highest
/// place down, so each place is still the one it was recorded at.
#[derive(Clone, Debug, PartialEq)]
pub struct StyleChange {
    /// The graph's tree row.
    pub graph: usize,
    pub layer: usize,
    pub edits: Vec<PlotEdit>,
}

/// Carries out `change` on the graph, or takes it back.
pub fn apply(g: &mut Graph, change: &StyleChange, forward: bool) {
    if let [PlotEdit::Whole { before, after }] = change.edits.as_slice() {
        let f = if forward { after } else { before };
        (g.width, g.height) = f.size;
        g.layers = f.layers.clone();
        return;
    }
    // A step over the page and several layers.
    if let [PlotEdit::Layers(all)] = change.edits.as_slice() {
        for (layer, e) in all {
            match e {
                PlotEdit::Page { before, after } => {
                    (g.width, g.height) = if forward { *after } else { *before };
                }
                e => apply(
                    g,
                    &StyleChange {
                        graph: change.graph,
                        layer: *layer,
                        edits: vec![e.clone()],
                    },
                    forward,
                ),
            }
        }
        return;
    }
    let Some(layer) = g.layers.get_mut(change.layer) else {
        return;
    };
    let edits: Box<dyn Iterator<Item = &PlotEdit>> = if forward {
        Box::new(change.edits.iter())
    } else {
        Box::new(change.edits.iter().rev())
    };
    for e in edits {
        match e {
            PlotEdit::Style {
                plot,
                before,
                after,
            } => {
                if let Some(p) = layer.plots.get_mut(*plot) {
                    p.style = (**if forward { after } else { before }).clone();
                }
            }
            PlotEdit::Kind {
                plot,
                before,
                after,
            } => {
                if let Some(p) = layer.plots.get_mut(*plot) {
                    let (k, st) = (**if forward { after } else { before }).clone();
                    p.kind = k;
                    p.style = st;
                }
            }
            PlotEdit::Show { at, plot } | PlotEdit::Add { at, plot } => {
                if forward {
                    layer
                        .plots
                        .insert((*at).min(layer.plots.len()), (**plot).clone());
                } else if *at < layer.plots.len() {
                    layer.plots.remove(*at);
                }
            }
            PlotEdit::Objects { before, after } => {
                (**if forward { after } else { before }).put(layer);
            }
            PlotEdit::Move { from, to } => {
                if *from.max(to) < layer.plots.len() {
                    layer.plots.swap(*from, *to);
                }
            }
            PlotEdit::Data {
                plot,
                before,
                after,
            } => {
                if let Some(p) = layer.plots.get_mut(*plot) {
                    let to = if forward { after } else { before };
                    // A heatmap made here changes its choices and colours this way too.
                    if to.heat.is_some() {
                        *p = (**to).clone();
                        continue;
                    }
                    p.name = to.name.clone();
                    p.x = to.x.clone();
                    p.y = to.y.clone();
                    p.y_error = to.y_error.clone();
                    p.x_sampling = to.x_sampling;
                }
            }
            // Handled above: they are not one layer's.
            PlotEdit::Page { .. } | PlotEdit::Layers(_) | PlotEdit::Whole { .. } => {}
            PlotEdit::Hide { plot, was } => {
                if forward {
                    if *plot < layer.plots.len() {
                        layer.plots.remove(*plot);
                    }
                } else if *plot <= layer.plots.len() {
                    layer.plots.insert(*plot, (**was).clone());
                }
            }
        }
    }
}

/// The colours the graph's plots use, each once, in order of first use.
pub fn used_colors(g: &Graph) -> Vec<Rgba> {
    let mut out: Vec<Rgba> = Vec::new();
    for p in g.layers.iter().flat_map(|l| &l.plots) {
        for c in [
            Some(p.style.color),
            p.style.symbol_color,
            p.style.fill,
            p.style.error_bar.and_then(|e| e.color),
        ]
        .into_iter()
        .flatten()
        {
            let c = c.opaque();
            if !out.contains(&c) {
                out.push(c);
            }
        }
    }
    out
}

/// The symbols the inspector offers, in rows of eight.
pub const SYMBOLS: [Symbol; 16] = [
    Symbol::None,
    Symbol::Square,
    Symbol::Circle,
    Symbol::TriangleUp,
    Symbol::TriangleDown,
    Symbol::TriangleLeft,
    Symbol::TriangleRight,
    Symbol::Diamond,
    Symbol::Plus,
    Symbol::Cross,
    Symbol::Star,
    Symbol::HBar,
    Symbol::VBar,
    Symbol::Hexagon,
    Symbol::Pentagon,
    Symbol::FivePointStar,
];

pub fn symbol_name(s: Symbol) -> &'static str {
    match s {
        Symbol::None => "No symbol",
        Symbol::Square => "Square",
        Symbol::Circle => "Circle",
        Symbol::TriangleUp => "Triangle up",
        Symbol::TriangleDown => "Triangle down",
        Symbol::TriangleLeft => "Triangle left",
        Symbol::TriangleRight => "Triangle right",
        Symbol::Diamond => "Diamond",
        Symbol::Plus => "Plus",
        Symbol::Cross => "Cross",
        Symbol::Star => "Star",
        Symbol::HBar => "Horizontal bar",
        Symbol::VBar => "Vertical bar",
        Symbol::Hexagon => "Hexagon",
        Symbol::Pentagon => "Pentagon",
        Symbol::FivePointStar => "Five-pointed star",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(width: f64) -> PlotStyle {
        PlotStyle {
            line_width: width,
            ..PlotStyle::default()
        }
    }

    fn plot(kind: PlotKind) -> Plot {
        Plot {
            kind,
            ..Plot::default()
        }
    }

    #[test]
    fn every_line_style_is_read_back_as_the_code_it_was_set_from() {
        for width in [0.0, 0.25, 0.5, 1.0, 1.5, 3.0] {
            for code in 0..8u8 {
                let mut s = style(width);
                s.dash = dash_for(code, width);
                assert_eq!(dash_code(&s), Some(code), "code {code} at {width} pt");
            }
        }
    }

    #[test]
    fn a_width_change_keeps_the_dash_style() {
        let mut s = style(1.0);
        set_line_kind(&mut s, LineKind::Dash);
        set_width(&mut s, 3.0);
        assert_eq!(s.dash, vec![12.0, 6.0]);
        assert_eq!(line_kind(&s), Some(LineKind::Dash));
        set_width(&mut s, 0.25);
        assert_eq!(dash_code(&s), Some(1));
    }

    #[test]
    fn no_line_is_a_connection_not_a_dash() {
        let mut s = style(1.5);
        set_line_kind(&mut s, LineKind::None);
        assert_eq!(s.connect, Connect::NoLine);
        assert_eq!(line_kind(&s), Some(LineKind::None));
        set_line_kind(&mut s, LineKind::Dot);
        assert_eq!(s.connect, Connect::Straight);
        assert_eq!(dash_code(&s), Some(2));
    }

    #[test]
    fn a_pattern_that_is_none_of_origins_has_no_button() {
        let mut s = style(1.0);
        s.dash = vec![7.0, 9.0];
        assert_eq!(dash_code(&s), None);
        assert_eq!(line_kind(&s), None);
    }

    #[test]
    fn colours_are_typed_as_hex() {
        assert_eq!(parse_hex("#1a6fdf"), Ok(Rgba(0x1A, 0x6F, 0xDF, 255)));
        assert_eq!(parse_hex(" 1A6FDF "), Ok(Rgba(0x1A, 0x6F, 0xDF, 255)));
        assert_eq!(parse_hex("#f80"), Ok(Rgba(255, 136, 0, 255)));
        assert!(parse_hex("#12345").is_err());
        assert!(parse_hex("blue").unwrap_err().contains("not a colour"));
        assert_eq!(hex(Rgba(0x1A, 0x6F, 0xDF, 255)), "#1A6FDF");
    }

    #[test]
    fn points_are_typed_in_hundredths_and_bounded() {
        assert_eq!(parse_points("2,5 pt", "line width"), Ok(2.5));
        assert_eq!(parse_points("1.004", "line width"), Ok(1.0));
        assert!(parse_points("-1", "line width").is_err());
        assert!(
            parse_points("200", "symbol size")
                .unwrap_err()
                .contains("between 0 and 131")
        );
        assert!(parse_points("wide", "line width").is_err());
    }

    #[test]
    fn a_colour_follows_the_writer() {
        let c = Rgba(1, 2, 3, 255);
        let mut s = PlotStyle {
            symbol_color: Some(Rgba(9, 9, 9, 255)),
            ..PlotStyle::default()
        };
        set_color(&mut s, PlotKind::LineSymbol, c);
        assert_eq!(s.symbol_color, Some(Rgba(9, 9, 9, 255)));
        set_color(&mut s, PlotKind::Scatter, c);
        assert_eq!(s.symbol_color, None);
        set_symbol_color(&mut s, c);
        assert_eq!(s.symbol_color, None, "the line's colour means: follows");
        set_symbol_color(&mut s, Rgba(5, 5, 5, 255));
        assert_eq!(s.symbol_color, Some(Rgba(5, 5, 5, 255)));
        let mut t = PlotStyle {
            symbol_color: Some(c),
            ..PlotStyle::default()
        };
        set_color(&mut t, PlotKind::LineSymbol, c);
        assert_eq!(
            t.symbol_color, None,
            "a symbol colour equal to the line follows it"
        );
    }

    #[test]
    fn the_writers_refusals_are_the_inspectors() {
        let layer = Layer {
            plots: vec![Plot::default(), Plot::default()],
            ..Layer::default()
        };
        let file = Where {
            file: true,
            layer: &layer,
            index: 1,
            fits: false,
        };
        let here = Where {
            file: false,
            ..file_like(&layer)
        };
        let scatter = plot(PlotKind::Scatter);
        let ls = plot(PlotKind::LineSymbol);
        let line = plot(PlotKind::Line);
        assert!(
            refusal(Prop::Line, &file, &scatter)
                .unwrap()
                .contains("no line")
        );
        assert!(
            refusal(Prop::Symbol, &file, &line)
                .unwrap()
                .contains("symbols")
        );
        assert!(
            refusal(Prop::SymbolColor, &file, &scatter)
                .unwrap()
                .contains("scatter")
        );
        assert_eq!(refusal(Prop::SymbolColor, &file, &ls), None);
        assert_eq!(refusal(Prop::Hollow, &file, &ls), None);
        assert_eq!(refusal(Prop::Hollow, &here, &ls), None);
        assert!(
            refusal(Prop::Hollow, &file, &line)
                .unwrap()
                .contains("plot type")
        );
        assert_eq!(no_line_refusal(&file, &line), None);
        assert_eq!(no_line_refusal(&file, &plot(PlotKind::Area)), None);
        assert_eq!(no_line_refusal(&here, &line), None);
        assert!(no_line_refusal(&here, &plot(PlotKind::Column)).is_some());
        assert_eq!(refusal(Prop::Kind, &file, &line), None);
        assert!(refusal(Prop::Kind, &file, &plot(PlotKind::Box)).is_some());
        let boxed = plot(PlotKind::Box);
        assert!(
            refusal(Prop::Line, &file, &boxed)
                .unwrap()
                .contains("box chart")
        );
        assert_eq!(refusal(Prop::Line, &here, &boxed), None);
        let map = plot(PlotKind::ColorMap);
        assert!(
            refusal(Prop::Color, &here, &map)
                .unwrap()
                .contains("levels")
        );
        let first = Where {
            index: 0,
            ..file_like(&layer)
        };
        assert_eq!(refusal(Prop::Hide, &first, &line), None);
        assert_eq!(refusal(Prop::Hide, &file, &line), None);
        let alone = Layer {
            plots: vec![Plot::default()],
            ..Layer::default()
        };
        assert!(
            refusal(Prop::Hide, &file_like(&alone), &line)
                .unwrap()
                .contains("only plot")
        );
        let with_bars = Plot {
            y_error: Some(exodus_model::ColumnRef::default()),
            ..Plot::default()
        };
        assert_eq!(refusal(Prop::Hide, &file, &with_bars), None);
        let fitted = Where {
            fits: true,
            ..file_like(&layer)
        };
        assert!(refusal(Prop::Hide, &fitted, &line).unwrap().contains("fit"));
    }

    fn file_like(layer: &Layer) -> Where<'_> {
        Where {
            file: true,
            layer,
            index: 1,
            fits: false,
        }
    }

    #[test]
    fn a_legend_naming_plots_does_not_block_deleting() {
        let mut g = Graph::default();
        let l = Layer {
            legend: Some(exodus_model::TextLabel {
                text: "\\l(1) %(1)".into(),
                ..Default::default()
            }),
            ..Layer::default()
        };
        g.layers.push(l);
        g.layers[0].plots = vec![Plot::default(), Plot::default()];
        let at = Where {
            file: true,
            layer: &g.layers[0],
            index: 1,
            fits: false,
        };
        assert_eq!(hide_refusal_in(&g, &at, &plot(PlotKind::Line)), None);
        g.layers[0].legend = None;
        let at = Where {
            file: true,
            layer: &g.layers[0],
            index: 1,
            fits: false,
        };
        assert_eq!(hide_refusal_in(&g, &at, &plot(PlotKind::Line)), None);
    }

    #[test]
    fn match_copies_a_choice_and_sees_when_it_is_the_same() {
        let mut from = style(2.0);
        from.color = Rgba(10, 20, 30, 255);
        from.symbol = Symbol::Diamond;
        from.symbol_size = 9.0;
        set_line_kind(&mut from, LineKind::Dash);
        let mut to = style(1.0);
        for p in MATCH {
            assert!(!same(p, &from, &to) || matches!(p, Prop::SymbolColor | Prop::Hollow));
            copy(p, PlotKind::LineSymbol, &from, &mut to);
            assert!(same(p, &from, &to), "{p:?}");
        }
        assert_eq!(to.dash, vec![8.0, 4.0], "dashes scale with the new width");
    }

    #[test]
    fn a_change_is_applied_and_taken_back_in_order() {
        let mut g = Graph::default();
        let mut l = Layer::default();
        for name in ["a", "b", "c"] {
            l.plots.push(Plot {
                name: name.into(),
                ..Plot::default()
            });
        }
        g.layers.push(l);
        let before = g.clone();
        let red = PlotStyle {
            color: Rgba(255, 0, 0, 255),
            ..PlotStyle::default()
        };
        let change = StyleChange {
            graph: 0,
            layer: 0,
            edits: vec![
                PlotEdit::Style {
                    plot: 0,
                    before: Box::new(PlotStyle::default()),
                    after: Box::new(red.clone()),
                },
                PlotEdit::Hide {
                    plot: 2,
                    was: Box::new(g.layers[0].plots[2].clone()),
                },
                PlotEdit::Hide {
                    plot: 1,
                    was: Box::new(g.layers[0].plots[1].clone()),
                },
            ],
        };
        apply(&mut g, &change, true);
        assert_eq!(g.layers[0].plots.len(), 1);
        assert_eq!(g.layers[0].plots[0].style, red);
        apply(&mut g, &change, false);
        assert_eq!(g, before);
    }

    #[test]
    fn a_type_change_follows_the_writers_rule_and_step_is_a_connection() {
        let s = PlotStyle {
            color: Rgba(1, 2, 3, 255),
            connect: Connect::Spline,
            ..PlotStyle::default()
        };
        let (k, t) = retype(PlotKind::LineSymbol, &s, PlotType::Scatter);
        assert_eq!(k, PlotKind::Scatter);
        assert_eq!(
            t,
            restyle_for_kind(&s, PlotKind::LineSymbol, PlotKind::Scatter)
        );
        let (k, step) = retype(PlotKind::LineSymbol, &s, PlotType::Step);
        assert_eq!((k, step.connect), (PlotKind::Line, Connect::StepHorizontal));
        assert_eq!(PlotType::of(k, &step), Some(PlotType::Step));
        let (k, back) = retype(k, &step, PlotType::Line);
        assert_eq!((k, back.connect), (PlotKind::Line, Connect::Straight));
        assert_eq!(PlotType::of(k, &back), Some(PlotType::Line));
        let (_, col) = retype(PlotKind::Line, &s, PlotType::Column);
        assert_eq!(col.fill, Some(Rgba(1, 2, 3, 255)));
        assert_eq!(PlotType::of(PlotKind::Box, &s), None);
    }

    #[test]
    fn kind_show_and_add_are_applied_and_taken_back() {
        let mut g = Graph::default();
        let mut l = Layer::default();
        for name in ["a", "b"] {
            l.plots.push(Plot {
                name: name.into(),
                kind: PlotKind::Line,
                ..Plot::default()
            });
        }
        g.layers.push(l);
        let before = g.clone();
        let hidden = Plot {
            name: "h".into(),
            ..Plot::default()
        };
        let (k, st) = retype(PlotKind::Line, &PlotStyle::default(), PlotType::Column);
        let change = StyleChange {
            graph: 0,
            layer: 0,
            edits: vec![
                PlotEdit::Kind {
                    plot: 1,
                    before: Box::new((PlotKind::Line, PlotStyle::default())),
                    after: Box::new((k, st)),
                },
                PlotEdit::Show {
                    at: 1,
                    plot: Box::new(hidden.clone()),
                },
                PlotEdit::Add {
                    at: 3,
                    plot: Box::new(Plot {
                        name: "n".into(),
                        ..Plot::default()
                    }),
                },
            ],
        };
        apply(&mut g, &change, true);
        let names: Vec<&str> = g.layers[0].plots.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["a", "h", "b", "n"]);
        assert_eq!(g.layers[0].plots[2].kind, PlotKind::Column);
        apply(&mut g, &change, false);
        assert_eq!(g, before);
    }

    #[test]
    fn used_colours_are_listed_once() {
        let mut g = Graph::default();
        let mut l = Layer::default();
        for (c, sc) in [(1u8, None), (2, Some(3u8)), (1, Some(2))] {
            l.plots.push(Plot {
                style: PlotStyle {
                    color: Rgba(c, 0, 0, 255),
                    symbol_color: sc.map(|s| Rgba(s, 0, 0, 255)),
                    ..PlotStyle::default()
                },
                ..Plot::default()
            });
        }
        g.layers.push(l);
        assert_eq!(
            used_colors(&g),
            vec![Rgba(1, 0, 0, 255), Rgba(2, 0, 0, 255), Rgba(3, 0, 0, 255)]
        );
    }
}
