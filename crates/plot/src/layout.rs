//! Layout: the display list for a graph.

use crate::axis::{AxisMap, BREAK_GAP, Seg, transform};
use crate::data::DataSource;
use crate::error::PlotError;
use crate::richtext::{self, Style};
use crate::ticks::{self, Tick, TickLabel, TickSet};
use exodus_model as m;
use exodus_scene::{
    Color, FontFamily, HAlign, Item, LineCap, LineJoin, PathCommand, Point, Rect, Scene, Shift,
    Stroke, TextMetrics, TextRun, VAlign,
};
use exodus_stats::{Quantile, quantile_sorted};
use std::borrow::Cow;

/// The width of an axis line whose width is automatic (0), in points.
pub const AXIS_WIDTH: f64 = 1.0;

/// The width of an axis's line and ticks: the stored one, else the usual hairline.
fn axis_width(a: &exodus_model::Axis) -> f64 {
    if a.line_width > 0.0 {
        a.line_width
    } else {
        AXIS_WIDTH
    }
}
const MAJOR_LEN: f64 = 5.0;
const MINOR_LEN: f64 = 3.0;
const LABEL_GAP: f64 = 3.0;
const TITLE_GAP: f64 = 5.0;
const LABEL_SIZE: f64 = 10.0;
const TITLE_SIZE: f64 = 12.0;
const TEXT_SIZE: f64 = 12.0;
const LEGEND_SIZE: f64 = 10.0;
const DEFAULT_LINE_WIDTH: f64 = 1.0;
const DEFAULT_SYMBOL_SIZE: f64 = 6.0;
mod area;
mod percent;
mod space;

const ERROR_CAP: f64 = 3.0;
const KAPPA: f64 = 0.552_284_749_8;
/// The rows of a layer's category column that Origin gives no position: no name and no value in
/// any plot. Only where the stored axis says so, ending at the count of the other rows instead
/// of after the last one (`22106814` keeps such rows as gaps between its groups).
fn blank_category_rows(data: &dyn DataSource, layer: &m::Layer) -> Vec<usize> {
    let Some(m::Categories::Column(r) | m::Categories::Table { outer: r, .. }) =
        &layer.x.categories
    else {
        return Vec::new();
    };
    let Some(names) = data.texts(r) else {
        return Vec::new();
    };
    let ys: Vec<_> = layer
        .plots
        .iter()
        .filter(|p| p.x.is_none() && p.function.is_none())
        .filter_map(|p| data.values(&p.y))
        .collect();
    let has_value = |i: usize| {
        ys.iter().any(|y| {
            y.get(i)
                .is_some_and(|&v| v.is_finite() && !m::is_missing(v))
        })
    };
    let (mut blank, mut kept, mut last) = (Vec::new(), 0, 0);
    for (i, name) in names.iter().enumerate() {
        if name.is_empty() && !has_value(i) {
            blank.push(i);
        } else {
            (kept, last) = (kept + 1, i + 1);
        }
    }
    let end = layer.x.from.max(layer.x.to);
    let fits = kept < last && end >= kept as f64 && end <= kept as f64 + 1.0;
    // Single rows between groups only: a run of empty rows ends the list, and what stands
    // further down is not on the axis (`18760052` thesis Graph20).
    let run = blank.windows(2).any(|w| w[1] == w[0] + 1 && w[1] < last);
    if ys.is_empty() || !fits || run {
        return Vec::new();
    }
    blank
}

/// At most this many ticks on a categorical axis, whatever its range or columns hold.
const MAX_CATEGORY_TICKS: usize = 2000;

/// A message about something that was kept or skipped, not an error.
#[derive(Clone, Debug, PartialEq)]
pub struct Warning {
    pub severity: m::Severity,
    /// Where: `layer 0 x axis title`, `layer 1 plot 2`.
    pub context: String,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub scene: Scene,
    pub warnings: Vec<Warning>,
}

/// Lays out `graph` and returns the scene; warnings are dropped. See [`layout_with_warnings`].
pub fn layout(
    graph: &m::Graph,
    data: &dyn DataSource,
    metrics: &dyn TextMetrics,
) -> Result<Scene, PlotError> {
    layout_with_warnings(graph, data, metrics).map(|l| l.scene)
}

/// Lays out `graph`. Unknown columns, bad ranges and the like are errors; an unknown label
/// escape or a skipped log value is a warning.
pub fn layout_with_warnings(
    graph: &m::Graph,
    data: &dyn DataSource,
    metrics: &dyn TextMetrics,
) -> Result<Layout, PlotError> {
    layout_observed(graph, data, metrics, None)
}

/// One source sample, as actually placed by the renderer. The callback
/// gets page coordinates after stacking, display offsets, plot ranges,
/// masks, log scales and breaks. `row` retains its worksheet index.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedSample {
    pub layer: usize,
    pub plot: usize,
    pub row: usize,
    pub at: Point,
    /// The sample belongs to the same visible line run as the previous one.
    pub connected: bool,
}

/// The interactive host collects samples during layout. Exporters use
/// `layout_with_warnings` and never allocate an interaction map.
pub fn layout_with_samples(
    graph: &m::Graph,
    data: &dyn DataSource,
    metrics: &dyn TextMetrics,
    samples: &mut dyn FnMut(PlacedSample),
) -> Result<Layout, PlotError> {
    layout_observed(graph, data, metrics, Some(samples))
}

fn layout_observed<'a>(
    graph: &'a m::Graph,
    data: &'a dyn DataSource,
    metrics: &'a dyn TextMetrics,
    samples: Option<&'a mut dyn FnMut(PlacedSample)>,
) -> Result<Layout, PlotError> {
    if !(graph.width.is_finite()
        && graph.height.is_finite()
        && graph.width > 0.0
        && graph.height > 0.0)
    {
        return Err(PlotError::InvalidGeometry("page size"));
    }
    let mut cx = Ctx {
        samples,
        data,
        layers: &graph.layers,
        metrics,
        items: Vec::new(),
        warnings: Vec::new(),
        cell_titles: None,
        outer_names: None,
        first_plot: None,
        blank_rows: Vec::new(),
        exchanged: false,
        grids: Vec::new(),
        page: (graph.width, graph.height),
        y_labels_at: None,
        y_clamped: false,
        extent: (graph.width, graph.height),
    };
    if let Some(placed) = &graph.layout {
        // A layout page: its windows first, so that its texts stand over them.
        for p in placed {
            crate::placed::draw(&mut cx, p);
        }
        for (i, layer) in graph.layers.iter().enumerate() {
            cx.page_objects(i, layer)?;
        }
    } else {
        for (i, layer) in graph.layers.iter().enumerate() {
            cx.layer(i, layer)?;
        }
    }
    Ok(Layout {
        // A legend stored partly past the page's right or bottom edge is shown whole, as in
        // Origin's window (its export and thumbnail cut it at the page): the scene grows to it.
        scene: Scene {
            width: cx.extent.0,
            height: cx.extent.1,
            background: Some(Color::WHITE),
            items: cx.items,
        },
        warnings: cx.warnings,
    })
}

mod akima;
mod box_join;
mod by_column;
mod category;
mod contour;
mod gradient;
mod labels;
mod table;
mod tick_table;
mod vector;

pub(crate) struct Ctx<'a> {
    samples: Option<&'a mut dyn FnMut(PlacedSample)>,
    pub(crate) data: &'a dyn DataSource,
    /// Every layer of the graph: a legend may name plots of other layers (`\l(2.1)`).
    layers: &'a [m::Layer],
    pub(crate) metrics: &'a dyn TextMetrics,
    pub(crate) items: Vec<Item>,
    pub(crate) warnings: Vec<Warning>,
    /// The titles the current layer's first plot gives its cells, for `%(?X)` and `%(?Y)`.
    cell_titles: Option<[String; 2]>,
    /// Where the outer row of the layer's tick label table takes its names from.
    outer_names: Option<m::Categories>,
    /// X and Y column of the current layer's first plot, for `%(?X)` and `%(?Y)`.
    first_plot: Option<(Option<m::ColumnRef>, m::ColumnRef)>,
    /// Rows of the layer's category column that take no position on its axis, ascending.
    blank_rows: Vec<usize>,
    /// The layer being laid out has its X and Y axes exchanged.
    exchanged: bool,
    /// Page width and height: a legend stored off the page is not drawn.
    page: (f64, f64),
    /// Set when the layer's y axis was stored far off and is drawn on the frame: where its
    /// tick labels start, for a turned text standing beside them.
    y_labels_at: Option<f64>,
    y_clamped: bool,
    /// The page grown to the legends and broken tick labels that hang over its right or bottom edge.
    extent: (f64, f64),
    /// Grid lines of the layer's axes, drawn under the data once both axes are laid out.
    grids: Vec<(m::GridLine, Vec<PathCommand>)>,
}

pub(crate) fn color(c: m::Rgba) -> Color {
    Color {
        r: c.0,
        g: c.1,
        b: c.2,
        a: c.3,
    }
}

pub(crate) fn stroke(color: Color, width: f64) -> Stroke {
    Stroke {
        color,
        width,
        dash: Vec::new(),
        cap: LineCap::Butt,
        join: LineJoin::Miter,
    }
}

fn pt(x: f64, y: f64) -> Point {
    Point { x, y }
}

/// A colour scale level in Origin's scientific form, four decimals and a two-digit exponent:
/// `2.1406E-09`; zero is `0`.
fn scale_scientific(v: f64) -> String {
    if v == 0.0 {
        return "0".to_string();
    }
    let s = format!("{v:.4e}");
    let Some((mant, exp)) = s.split_once('e') else {
        return s;
    };
    let (sign, digits) = match exp.strip_prefix('-') {
        Some(d) => ('-', d),
        None => ('+', exp),
    };
    format!("{mant}E{sign}{digits:0>2}")
}

/// Rounds the values of tick label formulas so that the largest keeps four digits, whole ones at
/// least: `(10^4)/x` is "2000 1667 1429 ... 909" in `18667820__HBC-Naph-Anth_repository` Graph12
/// and `(10^7)/x` "33333 31250 29412 27778" in `21128824__Phen_Anth_VIS_repository`.
fn four_digits(ticks: &mut [Tick]) {
    let largest = ticks.iter().map(|t| t.value.abs()).fold(0.0, f64::max);
    if largest <= 0.0 {
        return;
    }
    let decimals = (3 - largest.log10().floor() as i32).clamp(0, 300);
    let k = 10f64.powi(decimals);
    for t in ticks {
        let v = (t.value * k).round() / k;
        if v.is_finite() {
            t.value = v;
        }
    }
}

/// The labelled levels of a colour scale: those it names, or about five as plain numbers.
fn scale_labels(cs: &m::ColorScale, map: &m::ColorMap) -> Vec<(usize, String)> {
    let n = map.fills.len();
    if !cs.labels.is_empty() {
        return cs.labels.iter().filter(|l| l.0 <= n).cloned().collect();
    }
    let every = n.div_ceil(5).max(1);
    let picked: Vec<(usize, f64)> = map
        .levels
        .iter()
        .copied()
        .enumerate()
        .filter(|(i, _)| i % every == 0 || *i == n)
        .collect();
    // Levels too small or too large for a few decimals are written like Origin's scale
    // ("2.1406E-09" in 4012308 Graph1, whose levels end at 2.14e-9).
    let largest = picked.iter().map(|(_, v)| v.abs()).fold(0.0, f64::max);
    let scientific = largest > 0.0 && !(1e-3..1e6).contains(&largest);
    let decimals = (0..=4)
        .find(|&d| {
            let k = 10f64.powi(d);
            picked
                .iter()
                .all(|(_, v)| ((v * k).round() - v * k).abs() < 1e-6 * k.max(v.abs() * k))
        })
        .unwrap_or(4) as usize;
    let text = |v: f64| {
        if scientific {
            scale_scientific(v)
        } else {
            format!("{v:.decimals$}")
        }
    };
    picked.into_iter().map(|(i, v)| (i, text(v))).collect()
}

/// The minor values between `majors`, `count` in each step, within `lo` to `hi`.
fn between(majors: &[f64], count: u32, lo: f64, hi: f64) -> Vec<f64> {
    let [first, second, ..] = majors else {
        return Vec::new();
    };
    let step = (second - first) / f64::from(count.min(20) + 1);
    std::iter::once(first - (second - first))
        .chain(majors.iter().copied())
        .flat_map(|m| (1..=count.min(20)).map(move |k| m + f64::from(k) * step))
        .filter(|v| (lo..=hi).contains(v))
        .collect()
}

/// The value of `$(...)` when it holds numbers and operators only, to ten digits.
fn arithmetic(code: &str) -> Option<String> {
    let body = code.strip_prefix("$(")?.strip_suffix(')')?;
    if !body.chars().all(|c| "0123456789.+-*/() ".contains(c)) {
        return None;
    }
    let v: f64 = format!("{:.9e}", m::formula::eval(body, 0.0)?)
        .parse()
        .ok()?;
    Some(v.to_string())
}

/// The first label code of Origin's in `text` that nothing resolved: `$(...)` or
/// `%([...)`, with their nested parentheses.
fn unresolved_code(text: &str) -> Option<(usize, usize)> {
    let at = [text.find("$("), text.find("%([")]
        .into_iter()
        .flatten()
        .min()?;
    let mut depth = 0usize;
    for (i, c) in text[at..].char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some((at, at + i + 1));
                }
            }
            '\n' => return None,
            _ => {}
        }
    }
    None
}

fn rect_commands(x: f64, y: f64, w: f64, h: f64) -> Vec<PathCommand> {
    vec![
        PathCommand::MoveTo(pt(x, y)),
        PathCommand::LineTo(pt(x + w, y)),
        PathCommand::LineTo(pt(x + w, y + h)),
        PathCommand::LineTo(pt(x, y + h)),
        PathCommand::Close,
    ]
}

fn line(a: Point, b: Point) -> [PathCommand; 2] {
    [PathCommand::MoveTo(a), PathCommand::LineTo(b)]
}

fn runs_width(metrics: &dyn TextMetrics, runs: &[TextRun]) -> f64 {
    runs.iter().map(|r| metrics.width(r)).sum()
}

/// Cuts the end of `runs` and ends them with an ellipsis until they are at most `max` points
/// wide (a title or legend text longer than the page).
fn fit_runs(metrics: &dyn TextMetrics, runs: &mut Vec<TextRun>, max: f64) {
    let width = runs_width(metrics, runs);
    if width <= max || !max.is_finite() {
        return;
    }
    // Start near the answer by proportion, then step back until it fits.
    let total: usize = runs.iter().map(|r| r.text.chars().count()).sum();
    let mut keep = (total as f64 * (max / width).clamp(0.0, 1.0)) as usize;
    loop {
        let mut left = keep;
        let mut out: Vec<TextRun> = Vec::new();
        for r in runs.iter() {
            let n = r.text.chars().count();
            let mut r = r.clone();
            if n >= left {
                r.text = r.text.chars().take(left).collect::<String>() + "\u{2026}";
                out.push(r);
                break;
            }
            left -= n;
            out.push(r);
        }
        if keep == 0 || runs_width(metrics, &out) <= max {
            *runs = out;
            return;
        }
        keep -= 1;
    }
}

/// How far a line of text that is wholly scaled down (`\p40(...)`) sits below the line's top:
/// Origin keeps it on the baseline of the object's own font size. `18746519__source data.opju`
/// Graph28 writes "215 Hz", "350 Hz" and "time" at `\p32` of 22 pt, and its preview has them at
/// the foot of their rectangles.
fn small_line_drop(metrics: &dyn TextMetrics, cells: &[Vec<TextRun>], size: f64) -> f64 {
    let mut runs = cells.iter().flatten();
    let Some(first) = runs.next() else {
        return 0.0;
    };
    let largest = runs.fold(first, |a, b| if b.size > a.size { b } else { a });
    if largest.size >= size {
        return 0.0;
    }
    let full = TextRun {
        size,
        shift: Shift::None,
        ..largest.clone()
    };
    metrics.ascent(&full) - metrics.ascent(largest)
}

/// A line of one character that is neither a letter nor a digit (a star placed as a data point).
fn lone_symbol(cells: &[Vec<TextRun>]) -> bool {
    let mut chars = cells.iter().flatten().flat_map(|r| r.text.chars());
    matches!((chars.next(), chars.next()), (Some(c), None) if !c.is_alphanumeric() && !c.is_ascii())
}

/// Height of a label line including room for a superscript.
fn runs_height(metrics: &dyn TextMetrics, runs: &[TextRun]) -> f64 {
    let base = runs
        .iter()
        .find(|r| r.shift == Shift::None)
        .or(runs.first());
    let Some(base) = base else { return 0.0 };
    let mut h = metrics.ascent(base) + metrics.descent(base);
    if runs.iter().any(|r| r.shift == Shift::Super) {
        h += 0.45 * base.size;
    }
    h
}

// ---------------------------------------------------------------------------------------------

struct Pt {
    x: f64,
    y: f64,
    xe: Option<f64>,
    ye: Option<f64>,
}

struct PlotData {
    /// Bars run horizontally: data x along the layer's y axis, data y along its x axis.
    swap: bool,
    pts: Vec<Pt>,
    /// For a stacked column: the data value each column stands on, one per point.
    base: Vec<f64>,
    /// The row of the first point (the plot range's begin).
    first_row: usize,
    /// Masked rows with both coordinates: Origin shows them in red and leaves them out of
    /// lines, bars and everything else a plot builds from its points, so their entries in
    /// `pts` are missing and the places stay here for the red symbols.
    masked: Vec<(usize, f64, f64)>,
}

/// A legend sample: the plot, and the row of the point it shows when it shows one.
type Sample<'a> = (std::borrow::Cow<'a, m::Plot>, Option<usize>);

/// The colours a point of `plot` is drawn in when they differ from the plot's.
fn point_style(plot: &m::Plot, row: usize) -> Option<&m::PointStyle> {
    let p = &plot.style.points;
    p.binary_search_by_key(&row, |s| s.row).ok().map(|i| &p[i])
}

struct Frame {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

/// One rectangle of the layer: a segment of the x axis crossed with one of the y axis.
struct Cell<'a> {
    frame: &'a Frame,
    xs: &'a Seg,
    ys: &'a Seg,
    xscale: m::Scale,
    yscale: m::Scale,
}

impl Cell<'_> {
    fn px(&self, v: f64) -> Option<f64> {
        self.xs.along(self.xscale, v).map(|a| self.frame.x + a)
    }

    fn py(&self, v: f64) -> Option<f64> {
        self.ys
            .along(self.yscale, v)
            .map(|a| self.frame.y + self.frame.h - a)
    }

    fn place(&self, swap: bool, x: f64, y: f64) -> Option<Point> {
        if swap {
            Some(pt(self.px(y)?, self.py(x)?))
        } else {
            Some(pt(self.px(x)?, self.py(y)?))
        }
    }

    fn rect(&self) -> Rect {
        Rect {
            x: self.frame.x + self.xs.a0,
            y: self.frame.y + self.frame.h - self.ys.a1,
            width: self.xs.a1 - self.xs.a0,
            height: self.ys.a1 - self.ys.a0,
        }
    }

    /// Pixel coordinate of the baseline of a column or area along the value axis.
    fn base_x(&self) -> f64 {
        let a = if self.xscale == m::Scale::Linear {
            self.xs.along(self.xscale, 0.0).unwrap_or(self.xs.a0)
        } else {
            self.xs.low_end_along()
        };
        self.frame.x + a
    }

    fn base_y(&self) -> f64 {
        let a = if self.yscale == m::Scale::Linear {
            self.ys.along(self.yscale, 0.0).unwrap_or(self.ys.a0)
        } else {
            self.ys.low_end_along()
        };
        self.frame.y + self.frame.h - a
    }
}

/// A closed polygon through `n` points on a circle of radius `r`, the first at angle `a0`
/// (radians, 0 is to the right, counted towards the top of the page).
fn polygon(c: Point, r: f64, n: usize, a0: f64, inner: Option<f64>) -> Vec<PathCommand> {
    let mut cmds = Vec::new();
    let steps = if inner.is_some() { 2 * n } else { n };
    for i in 0..steps {
        let a = a0 + std::f64::consts::TAU * i as f64 / steps as f64;
        let rr = match inner {
            Some(ri) if i % 2 == 1 => ri,
            _ => r,
        };
        let p = pt(c.x + rr * a.cos(), c.y - rr * a.sin());
        cmds.push(if i == 0 {
            PathCommand::MoveTo(p)
        } else {
            PathCommand::LineTo(p)
        });
    }
    cmds.push(PathCommand::Close);
    cmds
}

/// Appends a symbol's outline to `shapes` (filled, or stroked when hollow) or its lines to
/// `strokes` (symbols that are only lines).
fn symbol_commands(
    sym: m::Symbol,
    c: Point,
    size: f64,
    shapes: &mut Vec<PathCommand>,
    strokes: &mut Vec<PathCommand>,
) {
    use std::f64::consts::{FRAC_PI_2, PI, SQRT_2};
    let h = size / 2.0;
    let (x, y) = (c.x, c.y);
    match sym {
        m::Symbol::None => {}
        m::Symbol::Square => shapes.extend(rect_commands(x - h, y - h, size, size)),
        m::Symbol::Circle => {
            let k = KAPPA * h;
            shapes.extend([
                PathCommand::MoveTo(pt(x + h, y)),
                PathCommand::CubicTo(pt(x + h, y + k), pt(x + k, y + h), pt(x, y + h)),
                PathCommand::CubicTo(pt(x - k, y + h), pt(x - h, y + k), pt(x - h, y)),
                PathCommand::CubicTo(pt(x - h, y - k), pt(x - k, y - h), pt(x, y - h)),
                PathCommand::CubicTo(pt(x + k, y - h), pt(x + h, y - k), pt(x + h, y)),
                PathCommand::Close,
            ]);
        }
        // Origin draws its polygons inside the circle around the square of the same size (radius
        // size / sqrt 2): its diamond is the square turned by 45 degrees, its triangles and
        // pentagons reach past the square. Measured on the legends of
        // `21966320__ProteinDenat_Analysis.opju` Graph8 and Graph9 (size 8 at 0.518 px per
        // point): square and circle 5 px, triangle 6 px wide and 5 high, diamond 6 to 7 px.
        m::Symbol::TriangleUp => shapes.extend(polygon(c, h * SQRT_2, 3, FRAC_PI_2, None)),
        m::Symbol::TriangleDown => shapes.extend(polygon(c, h * SQRT_2, 3, -FRAC_PI_2, None)),
        m::Symbol::TriangleLeft => shapes.extend(polygon(c, h * SQRT_2, 3, PI, None)),
        m::Symbol::TriangleRight => shapes.extend(polygon(c, h * SQRT_2, 3, 0.0, None)),
        m::Symbol::Diamond => shapes.extend(polygon(c, h * SQRT_2, 4, FRAC_PI_2, None)),
        m::Symbol::Hexagon => shapes.extend(polygon(c, h * SQRT_2, 6, 0.0, None)),
        m::Symbol::Pentagon => shapes.extend(polygon(c, h * SQRT_2, 5, FRAC_PI_2, None)),
        m::Symbol::FivePointStar => {
            shapes.extend(polygon(c, h * SQRT_2, 5, FRAC_PI_2, Some(h * SQRT_2 * 0.4)));
        }
        m::Symbol::Plus => {
            strokes.extend(line(pt(x - h, y), pt(x + h, y)));
            strokes.extend(line(pt(x, y - h), pt(x, y + h)));
        }
        m::Symbol::Cross => {
            strokes.extend(line(pt(x - h, y - h), pt(x + h, y + h)));
            strokes.extend(line(pt(x - h, y + h), pt(x + h, y - h)));
        }
        m::Symbol::Star => {
            strokes.extend(line(pt(x - h, y), pt(x + h, y)));
            strokes.extend(line(pt(x, y - h), pt(x, y + h)));
            strokes.extend(line(pt(x - h, y - h), pt(x + h, y + h)));
            strokes.extend(line(pt(x - h, y + h), pt(x + h, y - h)));
        }
        m::Symbol::HBar => strokes.extend(line(pt(x - h, y), pt(x + h, y))),
        m::Symbol::VBar => strokes.extend(line(pt(x, y - h), pt(x, y + h))),
    }
}

/// One path per symbol, in the order of `centers`, as Origin draws them: a symbol is never
/// merged with its neighbours. One path for a whole series makes the rasteriser's cost grow far
/// faster than the number of symbols (4000 circles in one path take 30 times as long as 4000
/// paths, 16000 take 300 times), and overlapping symbols then blend as one shape.
fn push_symbols(items: &mut Vec<Item>, style: &m::PlotStyle, col: Color, centers: &[Point]) {
    let size = effective_symbol_size(style);
    let (shape_stroke, shape_fill) = if style.symbol_hollow {
        (
            Some(stroke(col, style.symbol_edge.unwrap_or(1.0))),
            style.symbol_fill.map(color),
        )
    } else {
        (None, Some(col))
    };
    let (mut shapes, mut strokes) = (Vec::new(), Vec::new());
    for c in centers {
        symbol_commands(style.symbol, *c, size, &mut shapes, &mut strokes);
        if !shapes.is_empty() {
            items.push(Item::Path {
                commands: std::mem::take(&mut shapes),
                stroke: shape_stroke.clone(),
                fill: shape_fill,
            });
        }
        if !strokes.is_empty() {
            items.push(Item::Path {
                commands: std::mem::take(&mut strokes),
                stroke: Some(stroke(col, 1.0)),
                fill: None,
            });
        }
    }
}

/// One symbol of `style` at `center` in colour `col`, as a plot draws it: the inspector's
/// previews of the symbol shapes.
pub fn symbol_items(style: &m::PlotStyle, col: m::Rgba, center: Point) -> Vec<Item> {
    let mut items = Vec::new();
    push_symbols(&mut items, style, color(col), &[center]);
    items
}

/// The spacing of a fill pattern's lines in points, across them.
const HATCH_SPACING: f64 = 3.0;

/// Lines of a fill pattern over the rectangle `(x, y, w, h)`, clipped to it: rising diagonals,
/// and the falling ones too for a cross. Nothing for a rectangle without area or one so large
/// the lines would run past [`MAX_HATCH_LINES`].
fn hatch_rect(items: &mut Vec<Item>, (x, y, w, h): (f64, f64, f64, f64), hatch: m::Hatch) {
    const MAX_HATCH_LINES: f64 = 4000.0;
    let ok = [x, y, w, h].iter().all(|v| v.is_finite()) && w > 0.0 && h > 0.0;
    let step = HATCH_SPACING * std::f64::consts::SQRT_2;
    if !ok || (w + h) / step > MAX_HATCH_LINES {
        return;
    }
    let mut cmds = Vec::new();
    // A rising line through (x + t, y + h) reaches (x + t + h, y); t runs from -h to w.
    let mut t = -h;
    while t < w {
        cmds.extend(line(pt(x + t, y + h), pt(x + t + h, y)));
        if hatch.cross {
            cmds.extend(line(pt(x + t, y), pt(x + t + h, y + h)));
        }
        t += step;
    }
    items.push(Item::PushClip(Rect {
        x,
        y,
        width: w,
        height: h,
    }));
    items.push(Item::Path {
        commands: cmds,
        // An automatic pattern colour is grey in Origin's thumbnails (`20426478__Fig12-16`
        // Fig16), not the black border.
        stroke: Some(stroke(
            hatch.color.map_or(
                Color {
                    r: 96,
                    g: 96,
                    b: 96,
                    a: 255,
                },
                color,
            ),
            0.5,
        )),
        fill: None,
    });
    items.push(Item::PopClip);
}

fn effective_line_width(s: &m::PlotStyle) -> f64 {
    if s.line_width > 0.0 {
        s.line_width
    } else {
        DEFAULT_LINE_WIDTH
    }
}

fn effective_symbol_size(s: &m::PlotStyle) -> f64 {
    if s.symbol_size > 0.0 {
        s.symbol_size
    } else {
        DEFAULT_SYMBOL_SIZE
    }
}

fn line_stroke(s: &m::PlotStyle) -> Stroke {
    Stroke {
        color: color(s.color),
        width: effective_line_width(s),
        dash: s.dash.clone(),
        cap: LineCap::Butt,
        join: LineJoin::Round,
    }
}

/// Draws one plot inside one cell. `group` is (index, count) among the layer's columns or bars.
fn draw_plot(
    items: &mut Vec<Item>,
    cell: &Cell,
    plot: &m::Plot,
    pd: &PlotData,
    group: (usize, usize),
    cats: &[f64],
) -> (Vec<Option<Point>>, f64) {
    let style = &plot.style;
    let col = color(style.color);
    let placed: Vec<Option<Point>> = pd
        .pts
        .iter()
        .map(|p| cell.place(pd.swap, p.x, p.y))
        .collect();
    let line_commands = || {
        let mut cmds = Vec::new();
        let mut run: Vec<Point> = Vec::new();
        for p in placed.iter().map(Some).chain(std::iter::once(None)) {
            match p {
                Some(Some(p)) => run.push(*p),
                _ => {
                    connect_run(&mut cmds, &run, style.connect);
                    run.clear();
                }
            }
        }
        cmds
    };
    match plot.kind {
        m::PlotKind::Line | m::PlotKind::LineSymbol => items.push(Item::Path {
            commands: line_commands(),
            stroke: Some(line_stroke(style)),
            fill: None,
        }),
        // A fill of its own has been drawn by `area`.
        m::PlotKind::Area if style.area.is_some() => items.push(Item::Path {
            commands: line_commands(),
            stroke: Some(line_stroke(style)),
            fill: None,
        }),
        m::PlotKind::Area => {
            let base = cell.base_y();
            let mut cmds = Vec::new();
            let mut run: Vec<Point> = Vec::new();
            for p in placed.iter().map(Some).chain(std::iter::once(None)) {
                match p {
                    Some(Some(p)) => run.push(*p),
                    _ => {
                        if let (Some(first), Some(last)) = (run.first(), run.last()) {
                            cmds.push(PathCommand::MoveTo(pt(first.x, base)));
                            cmds.extend(run.iter().map(|p| PathCommand::LineTo(*p)));
                            cmds.push(PathCommand::LineTo(pt(last.x, base)));
                            cmds.push(PathCommand::Close);
                        }
                        run.clear();
                    }
                }
            }
            items.push(Item::Path {
                commands: cmds,
                stroke: None,
                fill: Some(Color { a: 110, ..col }),
            });
            items.push(Item::Path {
                commands: line_commands(),
                stroke: Some(line_stroke(style)),
                fill: None,
            });
        }
        m::PlotKind::StackedArea => {
            // Between this plot's line and the top of the areas below it, run by run.
            let floor: Vec<Option<Point>> = pd
                .pts
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    // the first area, or a zero a log axis cannot place, stands on the frame
                    let b = pd.base.get(i).copied().unwrap_or(0.0);
                    cell.place(pd.swap, p.x, b)
                        .or_else(|| placed[i].map(|t| pt(t.x, cell.base_y())))
                })
                .collect();
            let mut cmds = Vec::new();
            let mut run: Vec<(Point, Point)> = Vec::new();
            let pairs = placed.iter().zip(&floor).map(|(t, b)| t.zip(*b));
            for p in pairs.map(Some).chain(std::iter::once(None)) {
                match p {
                    Some(Some(pair)) => run.push(pair),
                    _ => {
                        if let Some(first) = run.first() {
                            cmds.push(PathCommand::MoveTo(first.0));
                            cmds.extend(run.iter().skip(1).map(|p| PathCommand::LineTo(p.0)));
                            cmds.extend(run.iter().rev().map(|p| PathCommand::LineTo(p.1)));
                            cmds.push(PathCommand::Close);
                        }
                        run.clear();
                    }
                }
            }
            items.push(Item::Path {
                commands: cmds,
                stroke: None,
                fill: Some(style.fill.map_or(col, color)),
            });
            items.push(Item::Path {
                commands: line_commands(),
                stroke: Some(line_stroke(style)),
                fill: None,
            });
        }
        m::PlotKind::Column | m::PlotKind::Bar | m::PlotKind::StackedColumn => {
            let (width, offset) =
                column_slot(cell, cats, &placed, pd.swap, group, style.column_width);
            let mut cmds = Vec::new();
            // Columns whose point has a fill of its own, each drawn with its colour.
            let mut own: Vec<(Vec<PathCommand>, Color)> = Vec::new();
            let mut hatched = Vec::new();
            for (i, p) in placed.iter().enumerate() {
                let Some(p) = p else { continue };
                let fill = point_style(plot, pd.first_row + i).and_then(|s| s.fill);
                // A stacked column stands on the top of the ones below it.
                let stacked = pd
                    .base
                    .get(i)
                    .and_then(|b| cell.place(false, pd.pts[i].x, *b))
                    .map(|b| b.y);
                let (x0, y0, x1, y1) = if pd.swap {
                    let c = p.y + offset;
                    (cell.base_x(), c - width / 2.0, p.x, c + width / 2.0)
                } else {
                    let c = p.x + offset;
                    let base = stacked.unwrap_or_else(|| cell.base_y());
                    (c - width / 2.0, base, c + width / 2.0, p.y)
                };
                let bar = (x0.min(x1), y0.min(y1), (x1 - x0).abs(), (y1 - y0).abs());
                hatched.push(bar);
                let r = rect_commands(bar.0, bar.1, bar.2, bar.3);
                if let Some(lightness) = style.gradient {
                    let top = color(fill.or(style.fill).unwrap_or(style.color));
                    gradient::fill(items, bar, top, lightness);
                    cmds.extend(r);
                    continue;
                }
                match fill {
                    Some(f) => own.push((r.to_vec(), color(f))),
                    None => cmds.extend(r),
                }
            }
            // Columns narrower than their outline are all outline: dense data keeps the fill.
            let outline = (width >= 2.0).then(|| stroke(Color::BLACK, 0.5));
            items.push(Item::Path {
                commands: cmds,
                stroke: outline.clone(),
                // A gradient is already painted: only the outline is drawn over it.
                fill: style
                    .gradient
                    .is_none()
                    .then(|| style.fill.map_or(col, color)),
            });
            for (commands, f) in own {
                items.push(Item::Path {
                    commands,
                    stroke: outline.clone(),
                    fill: Some(f),
                });
            }
            if let Some(h) = style.hatch {
                for bar in hatched {
                    hatch_rect(items, bar, h);
                }
            }
        }
        m::PlotKind::Box => draw_box(items, cell, plot, pd),
        m::PlotKind::Scatter | m::PlotKind::ColorMap => {}
    }
    // A column's error bar stands on the column, which sits beside the others of its group.
    let shift = if matches!(
        plot.kind,
        m::PlotKind::Column | m::PlotKind::Bar | m::PlotKind::StackedColumn
    ) {
        column_slot(cell, cats, &placed, pd.swap, group, style.column_width).1
    } else {
        0.0
    };
    draw_error_bars(items, cell, plot, pd, shift);
    (placed, shift)
}

/// Report only the points inside this axis segment. Offscreen endpoints
/// still participate in a clipped line, but have no selectable centre.
fn report_samples(
    sink: &mut dyn FnMut(PlacedSample),
    key: (usize, usize),
    cell: &Cell,
    plot: &m::Plot,
    pd: &PlotData,
    placed: &[Option<Point>],
    shift: f64,
) {
    use m::PlotKind::*;
    if matches!(plot.kind, Box | ColorMap) || plot.function.is_some() {
        return;
    }
    let (layer, plot_index) = key;
    let rect = cell.rect();
    let tol = 1e-6 * (rect.width.abs() + rect.height.abs());
    let visible = |p: Point| {
        p.x >= rect.x - tol
            && p.x <= rect.x + rect.width + tol
            && p.y >= rect.y - tol
            && p.y <= rect.y + rect.height + tol
    };
    let line = matches!(plot.kind, Line | LineSymbol | Area | StackedArea)
        && plot.style.connect != m::Connect::NoLine;
    let mut connected = false;
    for (i, p) in placed.iter().enumerate() {
        let Some(mut at) = *p else {
            connected = false;
            continue;
        };
        if pd.swap {
            at.y += shift
        } else {
            at.x += shift
        }
        if visible(at) {
            sink(PlacedSample {
                layer,
                plot: plot_index,
                row: pd.first_row + i,
                at,
                connected,
            });
            connected = line;
        } else {
            connected = false;
        }
    }
    // Red symbols are visible, but never part of a line.
    if matches!(plot.kind, Scatter | LineSymbol) {
        for &(row, x, y) in &pd.masked {
            if let Some(at) = cell.place(pd.swap, x, y)
                && visible(at)
            {
                sink(PlacedSample {
                    layer,
                    plot: plot_index,
                    row,
                    at,
                    connected: false,
                });
            }
        }
    }
}

/// Values on a grid, with the span of each column on the x axis and of each row on the y axis.
struct Grid<'a> {
    values: Cow<'a, [f64]>,
    columns: Vec<(f64, f64)>,
    rows: Vec<(f64, f64)>,
}

impl<'a> Grid<'a> {
    /// A matrix sheet: evenly spaced, columns from `x.0` to `x.1` and rows from `y.0` to `y.1`.
    fn of_matrix(s: &'a m::MatrixSheet) -> Self {
        let spans = |(a, b): (f64, f64), n: usize| {
            let d = if n > 1 { (b - a) / (n - 1) as f64 } else { 1.0 };
            (0..n)
                .map(|i| (a + (i as f64 - 0.5) * d, a + (i as f64 + 0.5) * d))
                .collect()
        };
        Grid {
            values: Cow::Borrowed(&s.values),
            columns: spans(s.x, s.columns),
            rows: spans(s.y, s.rows),
        }
    }

    /// Worksheet cells; `None` when none of their columns exists. Rows past the data are left
    /// out, and a missing or text cell is no value.
    fn of_cells(data: &dyn DataSource, g: &m::CellGrid) -> Option<Grid<'static>> {
        let columns: Vec<_> = g.columns.iter().map(|c| data.values(c)).collect();
        let longest = columns.iter().flatten().map(|c| c.len()).max()?;
        let rows = g.rows.0..g.rows.1.min(longest).max(g.rows.0);
        let cell = |c: usize, r: usize| {
            let v = columns[c].as_ref().and_then(|v| v.get(r));
            v.copied().unwrap_or(m::MISSING)
        };
        let label = |f: &dyn Fn(&m::ColumnRef) -> Option<String>| {
            let number = |c| f(c)?.trim().parse::<f64>().ok();
            g.columns.iter().map(number).collect()
        };
        let across = spans(match g.across {
            m::Across::Index => vec![None; columns.len()],
            m::Across::Row(r) => (0..columns.len()).map(|c| Some(cell(c, r))).collect(),
            m::Across::LongName => label(&|c| data.label(c)),
            m::Across::Comments => label(&|c| data.comments(c)),
        });
        let down = g.down.as_ref().and_then(|c| data.values(c));
        let down = spans(
            rows.clone()
                .map(|r| down.as_ref()?.get(r).copied())
                .collect(),
        );
        let (x, y) = if g.rows_on_x {
            (down, across)
        } else {
            (across, down)
        };
        let mut values = Vec::with_capacity(x.len() * y.len());
        for (i, _) in &y {
            values.extend(x.iter().map(|(j, _)| {
                let (c, r) = if g.rows_on_x { (*i, *j) } else { (*j, *i) };
                cell(c, rows.start + r)
            }));
        }
        let only_spans = |v: Vec<(usize, (f64, f64))>| v.into_iter().map(|(_, s)| s).collect();
        Some(Grid {
            values: Cow::Owned(values),
            columns: only_spans(x),
            rows: only_spans(y),
        })
    }
}

/// The texts that say where the cells stand on the x or y axis; `None` when the cells have none.
fn cell_names(data: &dyn DataSource, g: &m::CellGrid, on_x: bool) -> Option<Vec<String>> {
    let names: Vec<String> = if on_x == g.rows_on_x {
        let texts = data.texts(g.down.as_ref()?)?;
        let rows = g.rows.0..g.rows.1.min(texts.len());
        texts.get(rows)?.to_vec()
    } else {
        let text = |c: &m::ColumnRef| match g.across {
            m::Across::Index => None,
            m::Across::Row(r) => data.texts(c)?.get(r).cloned(),
            m::Across::LongName => data.label(c),
            m::Across::Comments => data.comments(c),
        };
        g.columns
            .iter()
            .map(|c| text(c).unwrap_or_default())
            .collect()
    };
    Some(names)
}

/// The span of each position, in rising order with the index it came from: up to the middle
/// between neighbours, and as far out at both ends. Positions that are not all numbers are
/// 1, 2, 3 ...
pub(crate) fn spans(at: Vec<Option<f64>>) -> Vec<(usize, (f64, f64))> {
    let number = |v: &Option<f64>| v.filter(|v| v.is_finite() && !m::is_missing(*v));
    let at: Vec<f64> = match at.iter().map(number).collect::<Option<Vec<f64>>>() {
        Some(v) => v,
        None => (1..=at.len()).map(|i| i as f64).collect(),
    };
    let mut order: Vec<usize> = (0..at.len()).collect();
    order.sort_by(|&a, &b| at[a].total_cmp(&at[b]));
    let v = |k: usize| at[order[k]];
    let half = |k: usize| (v(k + 1) - v(k)) / 2.0;
    let last = at.len().saturating_sub(1);
    (0..at.len())
        .map(|k| {
            let (before, after) = match k {
                _ if last == 0 => (0.5, 0.5),
                0 => (half(0), half(0)),
                _ if k == last => (half(k - 1), half(k - 1)),
                _ => (half(k - 1), half(k)),
            };
            (order[k], (v(k) - before, v(k) + after))
        })
        .collect()
}

/// A grid as coloured cells: each value fills its cell with its band's colour. Neighbours of
/// one colour in a row are one rectangle, and each colour is one path.
fn draw_color_map(items: &mut Vec<Item>, cell: &Cell, grid: &Grid, map: &m::ColorMap) {
    let (rows, cols) = (grid.rows.len(), grid.columns.len());
    if rows == 0 || cols == 0 || grid.values.len() != rows * cols || map.levels.len() < 2 {
        return;
    }
    if rows * cols > crate::heat::draw::MAX_PATH_CELLS {
        let place = |x, y| cell.place(false, x, y);
        return crate::heat::draw::cells_picture(
            items,
            &place,
            &grid.columns,
            &grid.rows,
            &grid.values,
            map,
        );
    }
    let n = map.fills.len();
    let band = |v: f64| crate::heat::draw::band(map, v);
    let fill_of = |b: usize| crate::heat::draw::band_fill(map, b);
    // One path per band, the outline of its cells: rectangles side by side would each cover part
    // of the pixel between them and let the ground shine through. Where all colours are opaque
    // a band also runs under the bands painted after it, so none shows between two of them.
    let opaque = (0..n + 2).all(|b| fill_of(b).is_none_or(|c| c.3 == 255));
    let bands: Vec<Option<usize>> = grid
        .values
        .iter()
        .map(|&v| band(v).filter(|&b| fill_of(b).is_some()))
        .collect();
    // The ends of the spans, with neighbours that meet made to meet to the last bit.
    let joined = |spans: &[(f64, f64)]| {
        let mut out: Vec<(f64, f64)> = spans.iter().map(|&(a, b)| (a.min(b), a.max(b))).collect();
        for i in 1..out.len() {
            let near = 1e-9 * (out[i].1 - out[i].0);
            if (out[i].0 - out[i - 1].1).abs() <= near {
                out[i].0 = out[i - 1].1;
            } else if (out[i].1 - out[i - 1].0).abs() <= near {
                out[i].1 = out[i - 1].0;
            }
        }
        out
    };
    let (xs, ys) = (joined(&grid.columns), joined(&grid.rows));
    for b in 0..n + 2 {
        let Some(colour) = fill_of(b) else {
            continue;
        };
        if !bands.contains(&Some(b)) {
            continue;
        }
        let mut edges = crate::heat::draw::Edges::default();
        for r in 0..rows {
            for c in 0..cols {
                if bands[r * cols + c].is_some_and(|o| o == b || opaque && o > b) {
                    let ((x0, x1), (y0, y1)) = (xs[c], ys[r]);
                    edges.add((x0, y0), (x1, y0));
                    edges.add((x1, y0), (x1, y1));
                    edges.add((x1, y1), (x0, y1));
                    edges.add((x0, y1), (x0, y0));
                }
            }
        }
        let commands = edges.path(|x, y| cell.place(false, x, y));
        if !commands.is_empty() {
            items.push(Item::Path {
                commands,
                stroke: None,
                fill: Some(color(colour)),
            });
        }
    }
}

/// Stacked columns get the running sum of the stacked plots before them (row by row, a missing
/// value adds nothing) as their base and the sum with their own value as their top. Box plots
/// stand at 1, 2, 3 ... in their order in the layer.
fn stack_and_place(layer: &m::Layer, prepared: &mut [PlotData]) {
    let mut column_sum: Vec<f64> = Vec::new();
    let mut area_sum: Vec<f64> = Vec::new();
    let mut down_sum: Vec<f64> = Vec::new();
    let mut boxes = 0usize;
    for (plot, pd) in layer.plots.iter().zip(prepared.iter_mut()) {
        match plot.kind {
            m::PlotKind::StackedColumn | m::PlotKind::StackedArea => {
                let sum = if plot.kind == m::PlotKind::StackedArea {
                    &mut area_sum
                } else {
                    &mut column_sum
                };
                if sum.len() < pd.pts.len() {
                    sum.resize(pd.pts.len(), 0.0);
                }
                if plot.kind == m::PlotKind::StackedColumn {
                    // Origin stacks the positive values of a row upward and the negative ones
                    // downward, each from zero.
                    if down_sum.len() < pd.pts.len() {
                        down_sum.resize(pd.pts.len(), 0.0);
                    }
                    pd.base = (0..pd.pts.len())
                        .map(|i| {
                            if pd.pts[i].y < 0.0 {
                                down_sum[i]
                            } else {
                                sum[i]
                            }
                        })
                        .collect();
                    for ((p, up), down) in pd
                        .pts
                        .iter_mut()
                        .zip(sum.iter_mut())
                        .zip(down_sum.iter_mut())
                    {
                        if p.y.is_finite() {
                            let s = if p.y < 0.0 { down } else { up };
                            p.y += *s;
                            *s = p.y;
                        }
                    }
                    continue;
                }
                pd.base = sum[..pd.pts.len()].to_vec();
                for (p, s) in pd.pts.iter_mut().zip(sum.iter_mut()) {
                    if p.y.is_finite() {
                        p.y += *s;
                        *s = p.y;
                    }
                }
            }
            m::PlotKind::Box => {
                boxes += plot.box_columns().count();
                for p in &mut pd.pts {
                    p.x = boxes as f64;
                }
            }
            _ => {}
        }
    }
}

/// The box chart types that draw no box: the values themselves, their mean, or a column up to
/// the mean. Values are spread sideways by their row so that equal ones stay visible; Origin's
/// own spread is not decoded.
fn draw_box_values(
    items: &mut Vec<Item>,
    cell: &Cell,
    plot: &m::Plot,
    pd: &PlotData,
    pos: f64,
    mean: f64,
    sd: f64,
) {
    let at = |x: f64, y: f64| cell.place(pd.swap, x, y);
    let form = plot.style.box_form;
    // White lines are not seen on the page: a white column has a black outline and whisker.
    let ink = if plot.style.color == m::Rgba(255, 255, 255, 255) {
        color(m::Rgba(0, 0, 0, 255))
    } else {
        color(plot.style.color)
    };
    let width = plot.style.line_width.max(0.5);
    let radius = if form == m::BoxForm::MeanSe {
        1.5
    } else if plot.style.symbol_size > 0.0 {
        plot.style.symbol_size / 2.0
    } else {
        3.0
    };
    let dot = |items: &mut Vec<Item>, p: Point| {
        items.push(Item::Path {
            commands: ellipse_commands(p.x, p.y, radius, radius),
            stroke: Some(stroke(ink, 0.75)),
            fill: (!plot.style.symbol_hollow).then_some(ink),
        });
    };
    if form == m::BoxForm::Data {
        let values = pd.pts.iter().filter(|p| p.y.is_finite());
        for (i, p) in values.enumerate() {
            let shift = ((i as f64 * 0.618_034).fract() - 0.5) * 0.3;
            if let Some(q) = at(pos + shift, p.y) {
                dot(items, q);
            }
        }
        return;
    }
    let column = form == m::BoxForm::Column;
    if column && let (Some(a), Some(b)) = (at(pos - 0.35, mean), at(pos + 0.35, mean)) {
        let (mut x0, mut x1, mut y0, mut y1) =
            (a.x.min(b.x), a.x.max(b.x), a.y.min(b.y), a.y.max(b.y));
        if pd.swap {
            (x0, x1) = (x0.min(cell.base_x()), x1.max(cell.base_x()));
        } else {
            (y0, y1) = (y0.min(cell.base_y()), y1.max(cell.base_y()));
        }
        if let (Some(lightness), Some(f)) = (plot.style.gradient, plot.style.fill) {
            gradient::fill(items, (x0, y0, x1 - x0, y1 - y0), color(f), lightness);
        }
        items.push(Item::Path {
            commands: rect_commands(x0, y0, x1 - x0, y1 - y0),
            // A white column (`15300633` Figure5a, hatched in Origin) would not be seen
            // without an outline.
            stroke: plot
                .style
                .fill
                .is_none_or(|f| f == m::Rgba(255, 255, 255, 255))
                .then(|| stroke(ink, width)),
            fill: plot
                .style
                .fill
                .filter(|_| plot.style.gradient.is_none())
                .map(color),
        });
        if let Some(h) = plot.style.hatch {
            hatch_rect(items, (x0, y0, x1 - x0, y1 - y0), h);
        }
    }
    let n = pd.pts.iter().filter(|p| p.y.is_finite()).count();
    // The standard error takes the sample standard deviation: the whiskers of
    // `23487298__FA_AA_FIRST_SECOND` summer_diurnal_IFAAA end there.
    let sd = if form == m::BoxForm::MeanSe {
        sd / (n.saturating_sub(1).max(1) as f64).sqrt()
    } else {
        sd
    };
    if form != m::BoxForm::Mean {
        let lo = if column { mean } else { mean - sd };
        let ends = (
            at(pos, lo),
            at(pos, mean + sd),
            at(pos - 0.1, mean + sd),
            at(pos + 0.1, mean + sd),
        );
        if let (Some(a), Some(b), Some(c), Some(d)) = ends {
            let mut cmds = line(a, b).to_vec();
            cmds.extend(line(c, d));
            if !column && let (Some(e), Some(f)) = (at(pos - 0.1, lo), at(pos + 0.1, lo)) {
                cmds.extend(line(e, f));
            }
            items.push(Item::Path {
                commands: cmds,
                stroke: Some(stroke(ink, width)),
                fill: None,
            });
        }
    }
    if !column && let Some(p) = at(pos, mean) {
        dot(items, p);
    }
}

/// One box chart: a box from the 25th to the 75th percentile with a line at the median,
/// whiskers to the furthest values within 1.5 interquartile ranges of the box (Origin's default
/// "1.5 IQR"; a stored whisker range is not decoded), and the values beyond as outlier symbols.
/// The percentiles follow the rule the plot stores ([`m::BoxQuartiles`]).
/// The box is half a category wide, at the position the layer gave the plot.
fn draw_box(items: &mut Vec<Item>, cell: &Cell, plot: &m::Plot, pd: &PlotData) {
    let mut v: Vec<f64> = pd
        .pts
        .iter()
        .map(|p| p.y)
        .filter(|y| y.is_finite())
        .collect();
    let Some(pos) = pd.pts.iter().map(|p| p.x).find(|x| x.is_finite()) else {
        return;
    };
    if v.is_empty() {
        return;
    }
    v.sort_by(f64::total_cmp);
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    // Divided by the count: the column whiskers of `15300633__Carbon_Trends_Paper_Data` Figure5a
    // (four values) end there, not at the sample standard deviation.
    let sd = (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / v.len() as f64).sqrt();
    if !matches!(
        plot.style.box_form,
        m::BoxForm::Box | m::BoxForm::BoxSd | m::BoxForm::Plain
    ) {
        return draw_box_values(items, cell, plot, pd, pos, mean, sd);
    }
    let rule = match plot.style.box_quartiles {
        m::BoxQuartiles::Averaging => Quantile::Origin,
        m::BoxQuartiles::WeightedRight => Quantile::R6,
    };
    let [q1, med, q3] = [0.25, 0.5, 0.75].map(|p| quantile_sorted(&v, p, rule));
    let reach = 1.5 * (q3 - q1);
    let by_sd = plot.style.box_form == m::BoxForm::BoxSd;
    let lo = if by_sd {
        mean - sd
    } else {
        v.iter().copied().find(|x| *x >= q1 - reach).unwrap_or(q1)
    };
    let hi = if by_sd {
        mean + sd
    } else {
        v.iter()
            .rev()
            .copied()
            .find(|x| *x <= q3 + reach)
            .unwrap_or(q3)
    };
    let at = |x: f64, y: f64| cell.place(pd.swap, x, y);
    let (Some(a), Some(b), Some(m), Some(wl), Some(wh)) = (
        at(pos - 0.25, q1),
        at(pos + 0.25, q3),
        at(pos - 0.25, med),
        at(pos, lo),
        at(pos, hi),
    ) else {
        return;
    };
    let Some(m2) = at(pos + 0.25, med) else {
        return;
    };
    let (Some(cl), Some(ch)) = (at(pos - 0.1, lo), at(pos + 0.1, hi)) else {
        return;
    };
    let (Some(cl2), Some(ch2)) = (at(pos + 0.1, lo), at(pos - 0.1, hi)) else {
        return;
    };
    let (Some(bl), Some(bh)) = (at(pos, q1), at(pos, q3)) else {
        return;
    };
    // A filled box whose outline is left automatic is outlined in black
    // (`20412964__FIGURE 1` Graph1A). The older form keeps a coloured outline
    // (`23487298__FA_AA_FIRST_SECOND`), a white or gray box needs the black one to be seen
    // (`17853876__Figure_4_IOP_origin_flie`).
    let c = plot.style.color;
    let grey = c.0 == c.1 && c.1 == c.2;
    let outline = match plot.style.fill {
        Some(f)
            if (f.0, f.1, f.2) == (c.0, c.1, c.2)
                && (grey || plot.style.box_form != m::BoxForm::Plain) =>
        {
            m::Rgba(0, 0, 0, 255)
        }
        _ => plot.style.color,
    };
    let col = color(outline);
    let rect = || {
        rect_commands(
            a.x.min(b.x),
            a.y.min(b.y),
            (b.x - a.x).abs(),
            (b.y - a.y).abs(),
        )
    };
    if let Some(f) = plot.style.fill {
        match plot.style.gradient {
            Some(lightness) => gradient::fill(
                items,
                (
                    a.x.min(b.x),
                    a.y.min(b.y),
                    (b.x - a.x).abs(),
                    (b.y - a.y).abs(),
                ),
                color(f),
                lightness,
            ),
            None => items.push(Item::Path {
                commands: rect(),
                stroke: None,
                fill: Some(color(f)),
            }),
        }
    }
    let mut cmds = rect();
    cmds.extend(line(m, m2));
    cmds.extend(line(bl, wl));
    cmds.extend(line(bh, wh));
    cmds.extend(line(cl, cl2));
    cmds.extend(line(ch2, ch));
    items.push(Item::Path {
        commands: cmds,
        stroke: Some(stroke(col, effective_line_width(&plot.style))),
        fill: None,
    });
    if plot.style.box_mean
        && let Some(p) = at(pos, mean)
    {
        // The mean's symbol and size are not read: Origin's small open square.
        items.push(Item::Path {
            commands: rect_commands(p.x - 2.0, p.y - 2.0, 4.0, 4.0),
            stroke: Some(stroke(col, 0.75)),
            fill: Some(color(m::Rgba(255, 255, 255, 255))),
        });
    }
    // A whisker by standard deviation shows no outliers (`23946069__Electrical_parameters`).
    let outliers: Vec<Point> = v
        .iter()
        .filter(|x| !by_sd && (**x < lo || **x > hi))
        .filter_map(|y| at(pos, *y))
        .collect();
    if !outliers.is_empty() {
        let style = m::PlotStyle {
            symbol: if plot.style.symbol == m::Symbol::None {
                m::Symbol::Diamond
            } else {
                plot.style.symbol
            },
            symbol_hollow: true,
            ..plot.style.clone()
        };
        push_symbols(items, &style, col, &outliers);
    }
}

/// The line through one run of points (no missing value inside), joined as `connect` says.
fn connect_run(cmds: &mut Vec<PathCommand>, run: &[Point], connect: m::Connect) {
    let Some(&first) = run.first() else { return };
    let mid = |a: Point, b: Point| pt((a.x + b.x) / 2.0, (a.y + b.y) / 2.0);
    match connect {
        m::Connect::NoLine => {}
        m::Connect::Straight => {
            cmds.push(PathCommand::MoveTo(first));
            cmds.extend(run[1..].iter().map(|p| PathCommand::LineTo(*p)));
        }
        m::Connect::Segments2 | m::Connect::Segments3 => {
            let n = if connect == m::Connect::Segments2 {
                2
            } else {
                3
            };
            for piece in run.chunks(n).filter(|c| c.len() >= 2) {
                cmds.push(PathCommand::MoveTo(piece[0]));
                cmds.extend(piece[1..].iter().map(|p| PathCommand::LineTo(*p)));
            }
        }
        m::Connect::StepHorizontal | m::Connect::StepVertical => {
            cmds.push(PathCommand::MoveTo(first));
            for w in run.windows(2) {
                let corner = if connect == m::Connect::StepHorizontal {
                    pt(w[1].x, w[0].y)
                } else {
                    pt(w[0].x, w[1].y)
                };
                cmds.push(PathCommand::LineTo(corner));
                cmds.push(PathCommand::LineTo(w[1]));
            }
        }
        m::Connect::StepHorizontalCenter | m::Connect::StepVerticalCenter => {
            cmds.push(PathCommand::MoveTo(first));
            for w in run.windows(2) {
                let c = mid(w[0], w[1]);
                let (a, b) = if connect == m::Connect::StepHorizontalCenter {
                    (pt(c.x, w[0].y), pt(c.x, w[1].y))
                } else {
                    (pt(w[0].x, c.y), pt(w[1].x, c.y))
                };
                cmds.extend([
                    PathCommand::LineTo(a),
                    PathCommand::LineTo(b),
                    PathCommand::LineTo(w[1]),
                ]);
            }
        }
        m::Connect::Spline => {
            // Catmull-Rom through every point, as cubic Beziers; the ends repeat their point.
            cmds.push(PathCommand::MoveTo(first));
            let n = run.len();
            for i in 0..n.saturating_sub(1) {
                let p0 = run[i.saturating_sub(1)];
                let (p1, p2) = (run[i], run[i + 1]);
                let p3 = run[(i + 2).min(n - 1)];
                let c1 = pt(p1.x + (p2.x - p0.x) / 6.0, p1.y + (p2.y - p0.y) / 6.0);
                let c2 = pt(p2.x - (p3.x - p1.x) / 6.0, p2.y - (p3.y - p1.y) / 6.0);
                cmds.push(PathCommand::CubicTo(c1, c2, p2));
            }
        }
        m::Connect::Akima => akima::path(cmds, run),
        m::Connect::BSpline => {
            // A uniform cubic B-spline over the points, the first and last repeated three
            // times so the curve starts and ends on them; each piece as a cubic Bezier.
            let n = run.len();
            if n < 3 {
                cmds.push(PathCommand::MoveTo(first));
                cmds.extend(run[1..].iter().map(|p| PathCommand::LineTo(*p)));
                return;
            }
            let at = |i: isize| run[i.clamp(0, n as isize - 1) as usize];
            let lerp =
                |a: Point, b: Point, t: f64| pt(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t);
            cmds.push(PathCommand::MoveTo(first));
            // Piece `i` has the control points `i .. i + 3` of the padded list; its Bezier
            // points are (P1 + 4 P2 + P3) / 6 at the end and the thirds of P1 P2 between.
            for i in -2..=(n as isize - 2) {
                let (p1, p2, p3) = (at(i + 1), at(i + 2), at(i + 3));
                let b1 = lerp(p1, p2, 1.0 / 3.0);
                let b2 = lerp(p1, p2, 2.0 / 3.0);
                let b3 = lerp(lerp(p2, p1, 1.0 / 3.0), lerp(p2, p3, 1.0 / 3.0), 0.5);
                cmds.push(PathCommand::CubicTo(b1, b2, b3));
            }
        }
        m::Connect::Bezier => {
            cmds.push(PathCommand::MoveTo(first));
            let mut i = 0;
            while i + 3 < run.len() {
                cmds.push(PathCommand::CubicTo(run[i + 1], run[i + 2], run[i + 3]));
                i += 3;
            }
            cmds.extend(run[i + 1..].iter().map(|p| PathCommand::LineTo(*p)));
        }
    }
}

/// Width of one column and its offset from the category position along the category axis,
/// for column `group.0` of `group.1` drawn side by side. `cats` are the positions of all
/// columns of the layer: on a linear axis a column alone in its plot is as wide as the other
/// plots' columns say. On other axes each plot goes by its own (`19055200` Section2 draws
/// wide single columns on a log axis).
fn column_slot(
    cell: &Cell,
    cats: &[f64],
    placed: &[Option<Point>],
    swap: bool,
    group: (usize, usize),
    share: Option<f64>,
) -> (f64, f64) {
    let at = |v: &f64| if swap { cell.py(*v) } else { cell.px(*v) };
    let scale = if swap { cell.yscale } else { cell.xscale };
    // With `swap` the categories run along the y axis.
    let mut cats: Vec<f64> = if scale == m::Scale::Linear {
        cats.iter().filter_map(at).collect()
    } else {
        let own = |p: &Point| if swap { p.y } else { p.x };
        placed.iter().flatten().map(own).collect()
    };
    cats.sort_by(f64::total_cmp);
    let min_gap = cats
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|d| *d > 1e-6)
        .fold(f64::INFINITY, f64::min);
    let slot = if min_gap.is_finite() {
        share.unwrap_or(0.8) * min_gap
    } else {
        24.0
    };
    let width = slot / group.1.max(1) as f64;
    let offset = (group.0 as f64 - (group.1.max(1) as f64 - 1.0) / 2.0) * width;
    (width, offset)
}

/// Symbol centres of a plot that lie in the cell, with their rows. Symbols are drawn after the
/// cell's clip is lifted: Origin does not cut a symbol at the frame edge, but draws none for a
/// point outside.
fn symbol_centers(cell: &Cell, pd: &PlotData) -> Vec<(usize, Point)> {
    let r = cell.rect();
    let tol = 1e-6 * (r.width.abs() + r.height.abs());
    pd.pts
        .iter()
        .enumerate()
        .filter_map(|(i, p)| Some((pd.first_row + i, cell.place(pd.swap, p.x, p.y)?)))
        .filter(|(_, c)| {
            c.x >= r.x - tol
                && c.x <= r.x + r.width + tol
                && c.y >= r.y - tol
                && c.y <= r.y + r.height + tol
        })
        .collect()
}

/// The colour Origin draws masked points in.
const MASKED: Color = Color {
    r: 255,
    g: 0,
    b: 0,
    a: 255,
};

/// Where the masked points of a plot lie in the cell (drawn red, as symbols only).
fn masked_centers(cell: &Cell, pd: &PlotData) -> Vec<Point> {
    let r = cell.rect();
    let tol = 1e-6 * (r.width.abs() + r.height.abs());
    pd.masked
        .iter()
        .filter_map(|&(_, x, y)| cell.place(pd.swap, x, y))
        .filter(|c| {
            c.x >= r.x - tol
                && c.x <= r.x + r.width + tol
                && c.y >= r.y - tol
                && c.y <= r.y + r.height + tol
        })
        .collect()
}

fn draw_error_bars(items: &mut Vec<Item>, cell: &Cell, plot: &m::Plot, pd: &PlotData, shift: f64) {
    if plot.x_error.is_none() && plot.y_error.is_none() {
        return;
    }
    // Moves a point along the category axis by `shift`.
    let mv = |p: Point| {
        if pd.swap {
            pt(p.x, p.y + shift)
        } else {
            pt(p.x + shift, p.y)
        }
    };
    let place = |x: f64, y: f64| cell.place(pd.swap, x, y).map(mv);
    // The bars' own style where the source stores one; a width of 0 draws nothing in Origin's
    // dialog either, but is shown thin rather than not at all.
    let own = plot.style.error_bar;
    // A band with its lines switched off.
    if own.is_some_and(|e| e.band.is_some() && e.width == 0.0) {
        return;
    }
    let bar_stroke = stroke(
        color(own.and_then(|e| e.color).unwrap_or(plot.style.color)),
        own.map_or_else(
            || effective_line_width(&plot.style).min(1.0),
            |e| e.width.max(0.25),
        ),
    );
    let cap = own.map_or(ERROR_CAP, |e| e.cap / 2.0);
    // One path per point, as with symbols (see `push_symbols`): a single path of 10^5 bars
    // takes minutes to rasterise.
    let mut cmds = Vec::new();
    for p in &pd.pts {
        let Some(center) = place(p.x, p.y) else {
            continue;
        };
        if let Some(e) = p.ye {
            // The error runs along the data y axis.
            let lo = place(p.x, p.y - e);
            let hi = place(p.x, p.y + e);
            error_bar(&mut cmds, cell, center, lo, hi, pd.swap, cap);
        }
        if let Some(e) = p.xe {
            let lo = place(p.x - e, p.y);
            let hi = place(p.x + e, p.y);
            error_bar(&mut cmds, cell, center, lo, hi, !pd.swap, cap);
        }
        if !cmds.is_empty() {
            items.push(Item::Path {
                commands: std::mem::take(&mut cmds),
                stroke: Some(bar_stroke.clone()),
                fill: None,
            });
        }
    }
}

/// One error bar. `horizontal` says the bar runs left to right. A low end that cannot be shown
/// (non-positive on a log axis) runs to the edge of the cell without a cap.
fn error_bar(
    cmds: &mut Vec<PathCommand>,
    cell: &Cell,
    center: Point,
    lo: Option<Point>,
    hi: Option<Point>,
    horizontal: bool,
    half: f64,
) {
    let Some(hi) = hi else { return };
    let edge = |c: Point| {
        if horizontal {
            pt(cell.frame.x + cell.xs.low_end_along(), c.y)
        } else {
            pt(c.x, cell.frame.y + cell.frame.h - cell.ys.low_end_along())
        }
    };
    let (a, a_cap) = match lo {
        Some(p) => (p, true),
        None => (edge(center), false),
    };
    cmds.extend(line(a, hi));
    let cap = |p: Point| {
        if horizontal {
            line(pt(p.x, p.y - half), pt(p.x, p.y + half))
        } else {
            line(pt(p.x - half, p.y), pt(p.x + half, p.y))
        }
    };
    if a_cap {
        cmds.extend(cap(a));
    }
    cmds.extend(cap(hi));
}

// ---------------------------------------------------------------------------------------------

impl<'a> Ctx<'a> {
    fn warn(&mut self, context: &str, message: String) {
        self.say(m::Severity::Gap, context, message);
    }

    /// Says how the file is, where the drawing is what Origin makes of it too; once per
    /// message, so a column that several plots share is named once.
    fn gap(&mut self, context: &str, message: String) {
        let there = |w: &Warning| w.context == context && w.message == message;
        if !self.warnings.iter().any(there) {
            self.say(m::Severity::Gap, context, message);
        }
    }

    fn note(&mut self, context: &str, message: String) {
        if !self.warnings.iter().any(|w| w.message == message) {
            self.say(m::Severity::Note, context, message);
        }
    }

    fn say(&mut self, severity: m::Severity, context: &str, message: String) {
        self.warnings.push(Warning {
            severity,
            context: context.to_string(),
            message,
        });
    }

    /// Replaces `%(?X)` and `%(?Y)` with the layer's first plot's column names and units.
    fn substitute(&mut self, text: &str, context: &str) -> String {
        let first = self.first_plot.as_ref();
        let x = first.and_then(|(x, _)| x.as_ref());
        let mut out = crate::axis_tag::resolve_options(text, x, first.map(|(_, y)| y), self.data);
        for (tag, which) in [("%(?X)", 0usize), ("%(?Y)", 1)] {
            if !out.contains(tag) {
                continue;
            }
            if let Some(t) = self.cell_titles.as_ref().map(|t| &t[which]) {
                out = out.replace(tag, t);
                continue;
            }
            let r = self.first_plot.as_ref().and_then(|(x, y)| {
                if which == 0 {
                    x.clone()
                } else {
                    Some(y.clone())
                }
            });
            let name = r.as_ref().and_then(|r| {
                if self.data.values(r).is_none() {
                    self.data.texts(r)?;
                }
                let mut n = self.data.label(r).unwrap_or_else(|| r.column.clone());
                if let Some(u) = self.data.units(r) {
                    // Some files store the units with their parentheses or brackets already
                    // ("[%]" in 24713672__C-Yield.opju Graph1, shown "K-salts [%]").
                    let bracketed = (u.starts_with('(') && u.ends_with(')'))
                        || (u.starts_with('[') && u.ends_with(']'));
                    n = if bracketed {
                        format!("{n} {u}")
                    } else {
                        format!("{n} ({u})")
                    };
                }
                Some(n)
            });
            match name {
                Some(n) => out = out.replace(tag, &n),
                None => self.warn(
                    context,
                    format!("{tag} cannot be resolved from the layer's first plot, kept as text"),
                ),
            }
        }
        // A code left here has no value: the raw code would be read as part of the text.
        while let Some((at, end)) = unresolved_code(&out) {
            // Plain arithmetic is computed: a legend's `$(%(1)*1000)` is "270" in Origin's
            // preview once `%(1)` is the column's name (`19550276__Figures_v19` Graph_Rxx).
            if let Some(v) = arithmetic(&out[at..end]) {
                out.replace_range(at..end, &v);
                continue;
            }
            self.warn(context, format!("{} has no value; left out", &out[at..end]));
            out.replace_range(at..end, "");
        }
        out
    }

    fn rich(&mut self, text: &str, style: &Style, context: &str) -> Vec<TextRun> {
        let text = self.substitute(text, context);
        let parsed = richtext::parse(&text, style);
        for w in parsed.warnings {
            if w.starts_with(richtext::OUTSIDE_PICTURE) {
                self.note(context, w);
            } else {
                self.warn(context, w);
            }
        }
        parsed.runs
    }

    fn fetch(&self, r: &m::ColumnRef) -> Result<Vec<f64>, PlotError> {
        self.data
            .values(r)
            .map(|c| c.into_owned())
            .ok_or_else(|| PlotError::UnknownColumn(r.clone()))
    }

    fn prepare(
        &mut self,
        li: usize,
        pi: usize,
        plot: &m::Plot,
        xs: m::Scale,
        ys: m::Scale,
    ) -> Result<PlotData, PlotError> {
        let wrap = |e: PlotError| PlotError::Plot {
            layer: li,
            plot: pi,
            source: Box::new(e),
        };
        // Origin worksheets have columns of different lengths: row i is plotted where both x[i]
        // and y[i] exist, and an error bar is drawn where its value exists.
        let context = format!("layer {li} plot {pi}");
        let swap = (plot.kind == m::PlotKind::Bar) != self.exchanged;
        // A colour-mapped plot draws its matrix, not points.
        if plot.kind == m::PlotKind::ColorMap {
            let (what, found) = match &plot.cells {
                Some(g) => (
                    "columns of",
                    g.columns.iter().all(|c| self.data.values(c).is_some()),
                ),
                None => ("matrix", self.data.matrix(&plot.y).is_some()),
            };
            if !found {
                self.warn(
                    &context,
                    format!(
                        "{what} [{}]{} not found; not drawn",
                        plot.y.book, plot.y.sheet
                    ),
                );
            }
            return Ok(PlotData {
                swap,
                pts: Vec::new(),
                base: Vec::new(),
                first_row: 0,
                masked: Vec::new(),
            });
        }
        // A function plot draws the points the reader computed from its formula.
        let (x, y, n) = if let Some(f) = &plot.function {
            (f.x.clone(), f.y.clone(), f.x.len().min(f.y.len()))
        } else {
            let name = |r: &m::ColumnRef| format!("[{}]{}!{}", r.book, r.sheet, r.column);
            // A column of numbers with some text in it (a header line imported into row 1, notes
            // below the data) plots its numbers; Origin treats the text cells as missing.
            // An x column whose cells are text and empty ones (no number at all) names categories,
            // as a text column does: `22937353__AchE_docking.opju` Graph33 plots its columns at
            // Control, PiB and Donepezil, rows 1 to 3.
            let x_names_only = plot.x.as_ref().is_some_and(|r| {
                self.data.text_cells(r) > 0
                    && self
                        .data
                        .values(r)
                        .is_some_and(|v| v.iter().all(|&x| m::is_missing(x) || !x.is_finite()))
            });
            for r in std::iter::once(&plot.y).chain(plot.x.as_ref().filter(|_| !x_names_only)) {
                let n = self.data.text_cells(r);
                if n > 0 {
                    self.note(
                        &context,
                        format!("{} has {n} text cell(s), plotted as missing", name(r)),
                    );
                }
            }
            let y = match self.data.values(&plot.y) {
                Some(v) => v.into_owned(),
                None if self.data.texts(&plot.y).is_some() => {
                    self.note(
                        &context,
                        format!("y column {} holds only text; plot not drawn", name(&plot.y)),
                    );
                    return Ok(PlotData {
                        swap,
                        pts: Vec::new(),
                        base: Vec::new(),
                        first_row: 0,
                        masked: Vec::new(),
                    });
                }
                None => return Err(wrap(PlotError::UnknownColumn(plot.y.clone()))),
            };
            let blank = self.blank_rows.clone();
            // A row that takes no category position is not drawn; those after it move up.
            let rows = || {
                (0..y.len())
                    .map(|i| match blank.binary_search(&i) {
                        Ok(_) => f64::NAN,
                        Err(before) => plot.row_x(i - before),
                    })
                    .collect::<Vec<f64>>()
            };
            let (x, n) = match &plot.x {
                Some(_) if x_names_only => (rows(), y.len()),
                Some(r) => match self.data.values(r) {
                    Some(v) => {
                        let v = v.into_owned();
                        let n = v.len().min(y.len());
                        (v, n)
                    }
                    None if self.data.texts(r).is_some() => {
                        self.note(
                            &context,
                            format!(
                                "x column {} holds only text: plotted against row numbers",
                                name(r)
                            ),
                        );
                        (rows(), y.len())
                    }
                    None => return Err(wrap(PlotError::UnknownColumn(r.clone()))),
                },
                None => (rows(), y.len()),
            };
            (x, y, n)
        };
        let errs = |r: &Option<m::ColumnRef>| -> Result<Option<Vec<f64>>, PlotError> {
            r.as_ref().map(|r| self.fetch(r)).transpose()
        };
        let xe = errs(&plot.x_error).map_err(wrap)?;
        let ye = errs(&plot.y_error).map_err(wrap)?;
        let clean = |v: f64| {
            if m::is_missing(v) || !v.is_finite() {
                f64::NAN
            } else {
                v
            }
        };
        let err = |e: &Option<Vec<f64>>, i: usize| {
            e.as_ref()
                .and_then(|e| e.get(i))
                .map(|v| clean(*v))
                .filter(|v| !v.is_nan())
                .map(f64::abs)
        };
        let (sx, sy) = if swap { (ys, xs) } else { (xs, ys) };
        let mut skipped = 0usize;
        // Origin's plot range; rows outside it are not drawn.
        let (lo, hi) = plot
            .rows
            .map_or((0, n), |(b, e)| (b.min(n), e.min(n).max(b.min(n))));
        // A plot range far past a column of one row: the data came from an imported file
        // Origin did not keep in the project (`19470708__Figures 1-6.opju` Graph2 names rows 0
        // to 16907 of `Book15`, "GA MS 205-1_0_B23_1.dat", whose columns hold one 0 each, and
        // only the thumbnail shows the spectra).
        if let Some((_, e)) = plot.rows
            && n <= 1
            && e > 1
        {
            self.note(
                &context,
                format!(
                    "the plot names rows up to {e} but its columns hold {n}: the values were not saved in the project; not drawn"
                ),
            );
        }
        // A row masked in the x or the y column is masked for the plot.
        let ymask = self.data.mask(&plot.y).cloned().unwrap_or_default();
        let xmask = plot
            .x
            .as_ref()
            .and_then(|r| self.data.mask(r))
            .cloned()
            .unwrap_or_default();
        let mut masked = Vec::new();
        let mut pts = Vec::with_capacity(hi - lo);
        for i in lo..hi {
            let (mut px, mut py) = (clean(x[i]) + plot.x_offset, plot.drawn_y(clean(y[i])));
            if plot.function.is_none() && (ymask.contains(i) || xmask.contains(i)) {
                if !px.is_nan() && !py.is_nan() {
                    masked.push((i, px, py));
                }
                pts.push(Pt {
                    x: f64::NAN,
                    y: f64::NAN,
                    xe: None,
                    ye: None,
                });
                continue;
            }
            if !px.is_nan()
                && !py.is_nan()
                && (transform(sx, px).is_none() || transform(sy, py).is_none())
            {
                skipped += 1;
                px = f64::NAN;
                py = f64::NAN;
            }
            pts.push(Pt {
                x: px,
                y: py,
                xe: err(&xe, i),
                ye: err(&ye, i).map(|e| e * plot.y_factor.unwrap_or(1.0).abs()),
            });
        }
        if skipped > 0 {
            self.note(
                &context,
                format!("{skipped} value(s) skipped: not positive on a log axis"),
            );
        }
        Ok(PlotData {
            swap,
            pts,
            base: Vec::new(),
            first_row: lo,
            masked,
        })
    }

    fn layer(&mut self, li: usize, layer: &m::Layer) -> Result<(), PlotError> {
        // Box charts name their positions on the x axis after their columns (long name, else
        // short name), as Origin does when the axis has no other labels.
        let named;
        let layer = if layer.x.categories.is_none()
            && layer.plots.iter().any(|p| p.kind == m::PlotKind::Box)
        {
            let name = |y: &m::ColumnRef| self.data.label(y).unwrap_or_else(|| y.column.clone());
            let names = category::box_names(&name, layer, self.layers);
            let mut l = layer.clone();
            l.x.categories = Some(m::Categories::Names(names));
            named = l;
            &named
        } else {
            layer
        };
        // A tick label table: the names of its outer row, position by position.
        let (boxed, outer) = tick_table::rows(self.data, layer);
        let layer = boxed.as_ref().unwrap_or(layer);
        self.outer_names = outer;
        // An axis named after the cells of a colour map. Cells without texts have no labels
        // (20121878 Graph1, whose sheet has no comments).
        let from_cells;
        let layer = if [&layer.x, &layer.y]
            .iter()
            .any(|a| a.categories == Some(m::Categories::Cells))
        {
            let mut l = layer.clone();
            let cells = layer.plots.first().and_then(|p| p.cells.as_ref());
            for (a, on_x) in [(&mut l.x, true), (&mut l.y, false)] {
                if a.categories == Some(m::Categories::Cells) {
                    a.categories = cells
                        .map(|g| cell_names(self.data, g, on_x).unwrap_or_default())
                        .map(m::Categories::Names);
                }
            }
            from_cells = l;
            &from_cells
        } else {
            layer
        };
        let expanded = by_column::expand(self.data, layer);
        let layer = expanded.as_ref().unwrap_or(layer);
        let f = layer.frame;
        if !(f.x.is_finite() && f.y.is_finite() && f.width.is_finite() && f.height.is_finite())
            || f.width <= 0.0
            || f.height <= 0.0
        {
            return Err(PlotError::InvalidGeometry("layer frame"));
        }
        self.cell_titles = layer.plots.first().and_then(|p| match &p.cells {
            Some(c) => Some([c.titles.0.clone(), c.titles.1.clone()]),
            // A matrix names no columns: Origin writes its stock axis titles
            // (`23399263__velocity distribution.opju` previews, in Chinese).
            None => (p.kind == m::PlotKind::ColorMap && p.heat.is_none())
                .then(|| ["X Axis Title".into(), "Y Axis Title".into()]),
        });
        // A plot over a categorical axis has no x column; its names are the column that was
        // its x (`17272468__all_statistics.opju` Slitarea_figure, x title `%(?X)`).
        self.exchanged = layer.exchanged;
        let turned;
        let layer = if layer.exchanged {
            turned = crate::exchange::exchanged(layer);
            &turned
        } else {
            layer
        };
        let left = layer.plots.iter().find(|p| !p.style.right_y);
        self.first_plot = left.or_else(|| layer.plots.first()).map(|p| {
            let axis = if p.kind == m::PlotKind::Bar {
                &layer.y
            } else {
                &layer.x
            };
            let x = p.x.clone().or_else(|| match &axis.categories {
                Some(m::Categories::Column(r) | m::Categories::Table { outer: r, .. }) => {
                    Some(r.clone())
                }
                _ => None,
            });
            (x, p.y.clone())
        });
        self.blank_rows = blank_category_rows(self.data, layer);
        let frame = Frame {
            x: f.x,
            y: f.y,
            w: f.width,
            h: f.height,
        };
        let axis_err = |axis: &'static str| {
            move |e: PlotError| PlotError::Axis {
                layer: li,
                axis,
                source: Box::new(e),
            }
        };
        let xm = AxisMap::new(&layer.x, frame.w).map_err(axis_err("x"))?;
        let ym = AxisMap::new(&layer.y, frame.h).map_err(axis_err("y"))?;
        if let Some(space) = &layer.space {
            self.space(layer, space, &frame)?;
            if let Some(cs) = &layer.color_scale {
                self.color_scale(li, layer, cs, &frame);
            }
            self.shapes(layer, &frame, &xm, &ym, true);
            self.shapes(layer, &frame, &xm, &ym, false);
            for pic in &layer.pictures {
                self.picture(pic, &frame);
            }
            for (ti, t) in layer.texts.iter().enumerate() {
                self.text_label(li, ti, layer, t, &frame);
            }
            return Ok(());
        }
        // A right Y axis of the layer's own maps the plots marked for it.
        let rm = match &layer.right_y {
            Some(a) => Some(AxisMap::new(a, frame.h).map_err(axis_err("right y"))?),
            None => None,
        };
        let mut prepared = Vec::new();
        for (pi, plot) in layer.plots.iter().enumerate() {
            let ys = match &rm {
                Some(r) if plot.style.right_y => r.scale,
                _ => ym.scale,
            };
            prepared.push(self.prepare(li, pi, plot, xm.scale, ys)?);
        }
        if layer.polar.is_some() {
            return self.polar_layer(li, layer, &frame, &prepared);
        }
        percent::scale(layer, &mut prepared);
        stack_and_place(layer, &mut prepared);
        // Filled shapes lie behind the data (the integration range of Origin's peak tools,
        // `13959907__NF_GapRadDam_Data.opju` Graph21, a light yellow box under the curve).
        // A colour map covers all of its area, so there they lie on it.
        let mapped = layer.plots.iter().any(|p| p.kind == m::PlotKind::ColorMap);
        let grid_slot = self.items.len();
        if !mapped {
            self.shapes(layer, &frame, &xm, &ym, true);
        }
        // Columns and bars of one orientation sit side by side; the stacked columns of a
        // layer share one place.
        let mut groups = vec![(0usize, 1usize); layer.plots.len()];
        for swap in [false, true] {
            let mut slots = 0usize;
            let mut stacked_slot = None;
            for i in 0..layer.plots.len() {
                if prepared[i].swap != swap {
                    continue;
                }
                match layer.plots[i].kind {
                    m::PlotKind::Column | m::PlotKind::Bar => {
                        groups[i].0 = slots;
                        slots += 1;
                    }
                    m::PlotKind::StackedColumn => {
                        groups[i].0 = *stacked_slot.get_or_insert_with(|| {
                            slots += 1;
                            slots - 1
                        });
                    }
                    _ => continue,
                }
            }
            for (i, g) in groups.iter_mut().enumerate() {
                if prepared[i].swap == swap
                    && matches!(
                        layer.plots[i].kind,
                        m::PlotKind::Column | m::PlotKind::Bar | m::PlotKind::StackedColumn
                    )
                {
                    g.1 = slots;
                }
            }
        }
        let columns = [false, true].map(|swap| {
            let of_layer = layer.plots.iter().zip(&prepared);
            of_layer
                .filter(|(p, d)| {
                    d.swap == swap
                        && matches!(
                            p.kind,
                            m::PlotKind::Column | m::PlotKind::Bar | m::PlotKind::StackedColumn
                        )
                })
                .flat_map(|(_, d)| d.pts.iter().map(|p| p.x))
                .collect::<Vec<f64>>()
        });
        for xs in &xm.segs {
            for ys in &ym.segs {
                let cell = Cell {
                    frame: &frame,
                    xs,
                    ys,
                    xscale: xm.scale,
                    yscale: ym.scale,
                };
                let right = rm.as_ref().and_then(|r| {
                    Some(Cell {
                        frame: &frame,
                        xs,
                        ys: r.segs.first()?,
                        xscale: xm.scale,
                        yscale: r.scale,
                    })
                });
                let cell_of =
                    |p: &m::Plot| right.as_ref().filter(|_| p.style.right_y).unwrap_or(&cell);
                self.items.push(Item::PushClip(cell.rect()));
                let (mut texts, mut taken) = (Vec::new(), Vec::new());
                for (pi, plot) in layer.plots.iter().enumerate() {
                    if plot.kind == m::PlotKind::ColorMap && plot.heat.is_some() {
                        self.heat(li, plot, &cell);
                        continue;
                    }
                    if plot.kind == m::PlotKind::ColorMap {
                        let grid = match &plot.cells {
                            Some(g) => Grid::of_cells(self.data, g),
                            None => self.data.matrix(&plot.y).map(Grid::of_matrix),
                        };
                        if let (Some(grid), Some(map)) = (grid, &plot.style.color_map) {
                            match &map.lines {
                                Some(l) => self.contour_map(li, &cell, &grid, map, l),
                                None => draw_color_map(&mut self.items, &cell, &grid, map),
                            }
                        }
                        continue;
                    }
                    area::band(&mut self.items, cell_of(plot), plot, &prepared[pi]);
                    area::draw(&mut self.items, cell_of(plot), &layer.plots, &prepared, pi);
                    area::drop_lines(&mut self.items, cell_of(plot), &layer.plots, &prepared, pi);
                    let (placed, shift) = draw_plot(
                        &mut self.items,
                        cell_of(plot),
                        plot,
                        &prepared[pi],
                        groups[pi],
                        &columns[usize::from(prepared[pi].swap)],
                    );
                    labels::draw(
                        &mut texts,
                        &mut taken,
                        self.data,
                        self.metrics,
                        cell_of(plot),
                        plot,
                        &prepared[pi],
                        &placed,
                    );
                    if let Some(sink) = &mut self.samples {
                        report_samples(
                            *sink,
                            (li, pi),
                            cell_of(plot),
                            plot,
                            &prepared[pi],
                            &placed,
                            shift,
                        );
                    }
                }
                box_join::draw(&mut self.items, &cell, &layer.plots, &prepared);
                self.items.push(Item::PopClip);
                // Point labels may stand a little outside the frame.
                self.items.append(&mut texts);
                // Symbols get a clip of their own, grown by the largest symbol, so a symbol on
                // the frame edge is whole.
                let with_symbols =
                    |p: &&m::Plot| matches!(p.kind, m::PlotKind::Scatter | m::PlotKind::LineSymbol);
                if !layer.plots.iter().any(|p| with_symbols(&p)) {
                    continue;
                }
                let grow = layer
                    .plots
                    .iter()
                    .filter(with_symbols)
                    .map(|p| effective_symbol_size(&p.style) / 2.0 + 1.0)
                    .fold(0.0_f64, f64::max);
                let r = cell.rect();
                self.items.push(Item::PushClip(Rect {
                    x: r.x - grow,
                    y: r.y - grow,
                    width: r.width + 2.0 * grow,
                    height: r.height + 2.0 * grow,
                }));
                for (pi, plot) in layer.plots.iter().enumerate() {
                    if matches!(plot.kind, m::PlotKind::Scatter | m::PlotKind::LineSymbol) {
                        let centers = symbol_centers(cell_of(plot), &prepared[pi]);
                        // Points with a colour of their own are drawn after the plot's.
                        let (own, plain): (Vec<_>, Vec<_>) =
                            centers.into_iter().partition(|(r, _)| {
                                point_style(plot, *r).is_some_and(|s| {
                                    s.color.is_some() || s.hollow.is_some() || s.size.is_some()
                                })
                            });
                        let plain: Vec<Point> = plain.into_iter().map(|(_, c)| c).collect();
                        let own_colour = plot.style.symbol_color.unwrap_or(plot.style.color);
                        push_symbols(&mut self.items, &plot.style, color(own_colour), &plain);
                        let red = masked_centers(cell_of(plot), &prepared[pi]);
                        push_symbols(&mut self.items, &plot.style, MASKED, &red);
                        for (r, c) in own {
                            let ps = point_style(plot, r);
                            let col = ps.and_then(|s| s.color).unwrap_or(own_colour);
                            let hollow = ps.and_then(|s| s.hollow);
                            let size = ps.and_then(|s| s.size);
                            if hollow.is_none() && size.is_none() {
                                push_symbols(&mut self.items, &plot.style, color(col), &[c]);
                                continue;
                            }
                            let style = m::PlotStyle {
                                symbol_hollow: hollow.unwrap_or(plot.style.symbol_hollow),
                                symbol_size: size.unwrap_or(plot.style.symbol_size),
                                ..plot.style.clone()
                            };
                            push_symbols(&mut self.items, &style, color(col), &[c]);
                        }
                    }
                }
                self.items.push(Item::PopClip);
            }
        }
        self.axes(li, layer, &frame, (&xm, &ym, rm.as_ref()), grid_slot)?;
        if let Some(cs) = &layer.color_scale {
            self.color_scale(li, layer, cs, &frame);
        }
        if mapped {
            self.shapes(layer, &frame, &xm, &ym, true);
        }
        self.shapes(layer, &frame, &xm, &ym, false);
        for pic in &layer.pictures {
            self.picture(pic, &frame);
        }
        for (ti, t) in layer.texts.iter().enumerate() {
            self.text_label(li, ti, layer, t, &frame);
        }
        if let Some(l) = &layer.legend {
            self.legend(&format!("layer {li} legend"), li, layer, l, &frame, true);
        }
        // A table is opaque and lies over the legend where the two meet (`20425941` Graph14).
        for table in &layer.tables {
            self.table(li, table, &frame);
        }
        Ok(())
    }

    /// The objects of a layout page's layer: drawn shapes, pictures and texts, no axes.
    /// Shapes attached to axis scales use the layer's stored ranges.
    fn page_objects(&mut self, li: usize, layer: &m::Layer) -> Result<(), PlotError> {
        let r = layer.frame;
        let frame = Frame {
            x: r.x,
            y: r.y,
            w: r.width,
            h: r.height,
        };
        for pic in &layer.pictures {
            self.picture(pic, &frame);
        }
        if let (Ok(xm), Ok(ym)) = (
            AxisMap::new(&layer.x, frame.w),
            AxisMap::new(&layer.y, frame.h),
        ) {
            self.shapes(layer, &frame, &xm, &ym, true);
            self.shapes(layer, &frame, &xm, &ym, false);
        }
        for (ti, t) in layer.texts.iter().enumerate() {
            self.text_label(li, ti, layer, t, &frame);
        }
        if let Some(l) = &layer.legend {
            self.legend(&format!("layer {li} legend"), li, layer, l, &frame, true);
        }
        Ok(())
    }

    /// A polar layer: x is the angle in degrees, counter-clockwise from the right, y the radius
    /// from the centre (Origin's polar graphs, `19567069__Original_Project` REV_E_Z: rings at
    /// the radial ticks, spokes at the angle ticks, angle labels outside the circle, the radius
    /// axis left of the circle or radius labels along the upward spoke). An angle range of 0 to 90 degrees draws a quarter circle
    /// (`19151575__Fig4` Graph7). Lines and symbols are drawn; other plot kinds are warned and
    /// left out.
    fn polar_layer(
        &mut self,
        li: usize,
        layer: &m::Layer,
        frame: &Frame,
        prepared: &[PlotData],
    ) -> Result<(), PlotError> {
        let (a0, a1) = (layer.x.from, layer.x.to);
        let (r0, r1) = (layer.y.from, layer.y.to);
        let ok = [a0, a1, r0, r1].iter().all(|v| v.is_finite())
            && a1 > a0
            && a1 - a0 <= 360.0 + 1e-9
            && r1 > r0;
        if !ok {
            self.warn(
                &format!("layer {li}"),
                format!(
                    "polar axes with angle {a0} to {a1} and radius {r0} to {r1} cannot be drawn"
                ),
            );
            return Ok(());
        }
        // The full circle is inscribed in the frame, whatever part of it the angle range spans
        // (`19151575__Fig4` Graph7: a frame of 437 x 437 pt reaching off the page to the left,
        // its centre where the quarter circle's corner is in the thumbnail).
        let pol = layer.polar.unwrap_or_default();
        let rad = frame.w.min(frame.h) / 2.0;
        let (cx, cy) = (frame.x + frame.w / 2.0, frame.y + frame.h / 2.0);
        let screen = |angle: f64| -> f64 {
            if pol.clockwise_from_top {
                90.0 - angle
            } else {
                angle
            }
        };
        let to_page = |angle: f64, r: f64| -> Option<Point> {
            let f = (r - r0) / (r1 - r0);
            let t = screen(angle).to_radians();
            let p = pt(cx + f * rad * t.cos(), cy - f * rad * t.sin());
            (p.x.is_finite() && p.y.is_finite()).then_some(p)
        };
        let steps = 360;
        let arc = |r: f64| -> Vec<PathCommand> {
            let mut c = Vec::new();
            for k in 0..=steps {
                let a = a0 + (a1 - a0) * f64::from(k) / f64::from(steps);
                if let Some(p) = to_page(a, r) {
                    c.push(if c.is_empty() {
                        PathCommand::MoveTo(p)
                    } else {
                        PathCommand::LineTo(p)
                    });
                }
            }
            c
        };
        let ticks_of = |axis: &m::Axis, lo: f64, hi: f64| -> Vec<f64> {
            let step = axis
                .major_step
                .filter(|s| s.is_finite() && *s > 0.0 && (hi - lo) / s <= 72.0)
                .unwrap_or_else(|| ticks::pow10(((hi - lo) / 4.0).log10().floor() as i32));
            let first = (lo / step).ceil();
            (0..=72)
                .map(|k| (first + f64::from(k)) * step)
                .take_while(|v| *v <= hi + step * 1e-9)
                .collect()
        };
        let rings = ticks_of(&layer.y, r0, r1);
        let mut angles = ticks_of(&layer.x, a0, a1);
        // A full circle labels 0 and not 360 again.
        if a1 - a0 >= 360.0 - 1e-9 {
            angles.retain(|a| *a < a1 - 1e-9);
        }
        // Grid: rings and spokes, each as its axis stores its grid lines.
        let (ring_minors, angle_minors) = (
            between(&rings, layer.y.minor_count, r0, r1),
            between(&angles, layer.x.minor_count, a0, a1),
        );
        for (grid, values, ring) in [
            (layer.y.grid_minor, &ring_minors, true),
            (layer.x.grid_minor, &angle_minors, false),
            (layer.y.grid_major, &rings, true),
            (layer.x.grid_major, &angles, false),
        ] {
            if !grid.shown {
                continue;
            }
            let mut g = Vec::new();
            for v in values {
                if ring {
                    if *v > r0 {
                        g.extend(arc(*v));
                    }
                } else if let (Some(p), Some(q)) = (to_page(*v, r0), to_page(*v, r1)) {
                    g.extend(line(p, q));
                }
            }
            self.items.push(Item::Path {
                commands: g,
                stroke: Some(Stroke {
                    dash: grid_dash(grid.style, grid.width),
                    ..stroke(color(grid.color), grid.width)
                }),
                fill: None,
            });
        }
        // The outer circle, and the radii closing a sector.
        let mut outline = arc(r1);
        if a1 - a0 < 360.0 - 1e-9 {
            for a in [a0, a1] {
                if let (Some(p), Some(q)) = (to_page(a, r0), to_page(a, r1)) {
                    outline.extend(line(p, q));
                }
            }
        }
        self.items.push(Item::Path {
            commands: outline,
            stroke: Some(stroke(color(layer.x.color), axis_width(&layer.x))),
            fill: None,
        });
        // Angle labels outside the circle, radius labels beside the spoke at 90 degrees (or the
        // first angle when the sector does not reach 90).
        let size = label_size(&layer.x);
        let lc = color(layer.x.label_color);
        for a in &angles {
            let t = screen(*a).to_radians();
            let Some(p) = to_page(*a, r1) else { continue };
            let gap = LABEL_GAP + size * 0.6;
            let at = pt(p.x + gap * t.cos(), p.y - gap * t.sin());
            let text = format!("{}\u{B0}", ticks::auto_labels(&[*a])[0].text);
            self.items.push(Item::Text {
                at,
                runs: in_family(
                    TickLabel {
                        text,
                        exponent: None,
                    }
                    .to_runs(size, lc),
                    layer.x.label_font,
                ),
                h: HAlign::Center,
                v: VAlign::Middle,
                rotation: 0.0,
            });
        }
        // The spoke pointing up carries them (90 degrees, or 0 when turning from the top).
        let up = if pol.clockwise_from_top { 0.0 } else { 90.0 };
        let spoke = if (a0..=a1).contains(&up) { up } else { a0 };
        let ysize = label_size(&layer.y);
        let yc = color(layer.y.label_color);
        let labels = ticks::auto_labels(&rings);
        // An axis moved off the frame stands left of the full circle instead, from the centre
        // up and down (`19567069__Original_Project` REV_E_Z, `19114867__PL` PL_polAC).
        let side_axis = match layer.y.position {
            m::AxisPosition::Offset(f)
                if f.is_finite() && layer.y.line.shown && a1 - a0 >= 360.0 - 1e-9 =>
            {
                Some(cx - rad - f * frame.w)
            }
            _ => None,
        };
        let mut reach = 2.0 * size;
        if let Some(x) = side_axis {
            let (major, minor) = tick_lengths(&layer.y);
            let out = |len: f64, dir: m::TickDir| match dir {
                m::TickDir::Out => (len, 0.0),
                m::TickDir::In => (0.0, len),
                m::TickDir::Both => (len, len),
                m::TickDir::None => (0.0, 0.0),
            };
            let both = layer.y.opposite.shown;
            let mut c = line(pt(x, cy - rad), pt(x, if both { cy + rad } else { cy })).to_vec();
            let halves: &[f64] = if both { &[-1.0, 1.0] } else { &[-1.0] };
            for (values, (left, right)) in [
                (&rings, out(major, layer.y.line.major)),
                (&ring_minors, out(minor, layer.y.line.minor)),
            ] {
                for v in values {
                    let d = (v - r0) / (r1 - r0) * rad;
                    for h in halves {
                        c.extend(line(pt(x - left, cy + h * d), pt(x + right, cy + h * d)));
                    }
                }
            }
            self.items.push(Item::Path {
                commands: c,
                stroke: Some(stroke(color(layer.y.color), axis_width(&layer.y))),
                fill: None,
            });
            let out_len = out(major, layer.y.line.major).0;
            for (r, l) in rings.iter().zip(&labels) {
                let d = (r - r0) / (r1 - r0) * rad;
                for h in halves {
                    // The centre is labelled once.
                    if d == 0.0 && *h > 0.0 {
                        continue;
                    }
                    let runs = l.to_runs(ysize, yc);
                    reach = reach.max(out_len + LABEL_GAP + runs_width(self.metrics, &runs));
                    self.items.push(Item::Text {
                        at: pt(x - out_len - LABEL_GAP, cy + h * d),
                        runs,
                        h: HAlign::Right,
                        v: VAlign::Middle,
                        rotation: 0.0,
                    });
                }
            }
        }
        for (r, l) in rings.iter().zip(labels) {
            if side_axis.is_some() {
                break;
            }
            let Some(p) = to_page(spoke, *r) else {
                continue;
            };
            self.items.push(Item::Text {
                at: pt(p.x - LABEL_GAP, p.y),
                runs: in_family(l.to_runs(ysize, yc), layer.y.label_font),
                h: HAlign::Right,
                v: VAlign::Middle,
                rotation: 0.0,
            });
        }
        if !layer.y.title.is_empty() {
            let context = format!("layer {li} y axis title");
            let runs = self.rich(
                &layer.y.title,
                &Style::new(
                    if layer.y.title_size > 0.0 {
                        layer.y.title_size
                    } else {
                        TITLE_SIZE
                    },
                    family(layer.y.title_font),
                    color(layer.y.title_color),
                ),
                &context,
            );
            self.items.push(Item::Text {
                // Kept on the page where the labels leave no room.
                at: pt(
                    (side_axis.unwrap_or(cx - rad) - TITLE_GAP - reach)
                        .max(runs_height(self.metrics, &runs)),
                    cy,
                ),
                runs,
                h: HAlign::Center,
                v: VAlign::Bottom,
                rotation: 90.0,
            });
        }
        // The data.
        for (pi, (plot, pd)) in layer.plots.iter().zip(prepared).enumerate() {
            let coord = |p: &Pt| {
                if pol.radius_from_x {
                    to_page(p.y, p.x)
                } else {
                    to_page(p.x, p.y)
                }
            };
            let pts: Vec<Point> = pd.pts.iter().filter_map(coord).collect();
            let st = &plot.style;
            let lines = matches!(plot.kind, m::PlotKind::Line | m::PlotKind::LineSymbol);
            let symbols = matches!(plot.kind, m::PlotKind::Scatter | m::PlotKind::LineSymbol);
            if !lines && !symbols {
                self.warn(
                    &format!("layer {li} plot {pi}"),
                    format!("{:?} plot on polar axes not drawn", plot.kind),
                );
                continue;
            }
            if let Some(sink) = &mut self.samples
                && plot.function.is_none()
            {
                let mut connected = false;
                for (i, p) in pd.pts.iter().enumerate() {
                    if let Some(at) = coord(p) {
                        sink(PlacedSample {
                            layer: li,
                            plot: pi,
                            row: pd.first_row + i,
                            at,
                            connected,
                        });
                        connected = lines && st.connect != m::Connect::NoLine;
                    }
                }
            }
            if lines && pts.len() >= 2 && st.connect != m::Connect::NoLine {
                let mut c = vec![PathCommand::MoveTo(pts[0])];
                c.extend(pts[1..].iter().map(|&p| PathCommand::LineTo(p)));
                self.items.push(Item::Path {
                    commands: c,
                    stroke: Some(line_stroke(st)),
                    fill: None,
                });
            }
            if symbols {
                let col = color(st.symbol_color.unwrap_or(st.color));
                push_symbols(&mut self.items, st, col, &pts);
            }
        }
        for (ti, t) in layer.texts.iter().enumerate() {
            self.text_label(li, ti, layer, t, frame);
        }
        if let Some(l) = &layer.legend {
            self.legend(&format!("layer {li} legend"), li, layer, l, frame, true);
        }
        Ok(())
    }

    /// An embedded picture scaled into its rectangle. One whose pixel count does not match its
    /// size, or whose rectangle is not finite and positive, is skipped with a warning.
    fn picture(&mut self, pic: &m::Picture, frame: &Frame) {
        if let Some(scene) = &pic.vector {
            self.vector_picture(pic, scene, frame);
            return;
        }
        let (x0, y0) = (
            frame.x + pic.from.0 * frame.w,
            frame.y + pic.from.1 * frame.h,
        );
        let (x1, y1) = (frame.x + pic.to.0 * frame.w, frame.y + pic.to.1 * frame.h);
        let want = (pic.width as usize)
            .checked_mul(pic.height as usize)
            .and_then(|n| n.checked_mul(4));
        let ok = [x0, y0, x1, y1].iter().all(|v| v.is_finite())
            && x1 > x0
            && y1 > y0
            && pic.width > 0
            && pic.height > 0
            && want == Some(pic.rgba.len());
        if !ok {
            self.warn(
                "picture",
                format!(
                    "picture of {} x {} pixels has no usable size or place; not drawn",
                    pic.width, pic.height
                ),
            );
            return;
        }
        self.items.push(Item::Image {
            rect: Rect {
                x: x0,
                y: y0,
                width: x1 - x0,
                height: y1 - y0,
            },
            width: pic.width,
            height: pic.height,
            rgba: pic.rgba.clone(),
        });
    }

    /// The layer's drawn objects: with `fills` the fills of rectangles and ellipses, else every
    /// outline, line and arrow head. A shape whose place is not a finite point is skipped.
    fn shapes(&mut self, layer: &m::Layer, frame: &Frame, xm: &AxisMap, ym: &AxisMap, fills: bool) {
        let page = self.page;
        for sh in &layer.shapes {
            let place = |(x, y): (f64, f64)| -> Option<Point> {
                let p = match sh.anchor {
                    m::Anchor::Frame => pt(frame.x + x * frame.w, frame.y + y * frame.h),
                    m::Anchor::Page => pt(x * page.0, y * page.1),
                    m::Anchor::Data => {
                        // An infinite value stands on the frame.
                        let along = |v: f64, map: &AxisMap, size: f64| match v {
                            f64::INFINITY => Some(size),
                            f64::NEG_INFINITY => Some(0.0),
                            v => map.extrapolate(v),
                        };
                        pt(
                            frame.x + along(x, xm, frame.w)?,
                            frame.y + frame.h - along(y, ym, frame.h)?,
                        )
                    }
                };
                (p.x.is_finite() && p.y.is_finite()).then_some(p)
            };
            // A reference line or shading (an end on the frame) stays inside the frame: a
            // line beyond the axis range is not drawn, a shading is cut off.
            let framed = [sh.from.0, sh.from.1, sh.to.0, sh.to.1]
                .iter()
                .any(|v| v.is_infinite());
            let inside = |p: Point| {
                p.x >= frame.x - 0.01
                    && p.x <= frame.x + frame.w + 0.01
                    && p.y >= frame.y - 0.01
                    && p.y <= frame.y + frame.h + 0.01
            };
            let place = |v: (f64, f64)| {
                let p = place(v)?;
                match (framed, sh.kind) {
                    (false, _) => Some(p),
                    (true, m::ShapeKind::Line) => inside(p).then_some(p),
                    (true, _) => Some(pt(
                        p.x.clamp(frame.x, frame.x + frame.w),
                        p.y.clamp(frame.y, frame.y + frame.h),
                    )),
                }
            };
            if sh.kind == m::ShapeKind::Polygon {
                let corners: Option<Vec<Point>> = sh.points.iter().map(|&p| place(p)).collect();
                let Some(corners) = corners.filter(|c| c.len() >= 3) else {
                    continue;
                };
                let mut commands = vec![PathCommand::MoveTo(corners[0])];
                commands.extend(corners[1..].iter().map(|&c| PathCommand::LineTo(c)));
                commands.push(PathCommand::Close);
                if fills {
                    if let Some(f) = sh.fill {
                        self.items.push(Item::Path {
                            commands,
                            stroke: None,
                            fill: Some(color(f)),
                        });
                    }
                } else if let Some(c) = sh.color.filter(|_| sh.width > 0.0) {
                    self.items.push(Item::Path {
                        commands,
                        stroke: Some(Stroke {
                            dash: sh.dash.clone(),
                            ..stroke(color(c), sh.width)
                        }),
                        fill: None,
                    });
                }
                continue;
            }
            let (Some(a), Some(b)) = (place(sh.from), place(sh.to)) else {
                continue;
            };
            let outline = |w: f64| Stroke {
                width: w,
                dash: sh.dash.clone(),
                ..stroke(color(sh.color.unwrap_or_default()), w)
            };
            match sh.kind {
                m::ShapeKind::Line => {
                    if fills {
                        continue;
                    }
                    let Some(c) = sh.color else { continue };
                    let w = if sh.width > 0.0 { sh.width } else { 0.5 };
                    // The line stops where a filled head begins, so its end does not poke out.
                    let (a2, b2) = (trim_for_head(b, a, sh.begin), trim_for_head(a, b, sh.end));
                    self.items.push(Item::Path {
                        commands: line(a2, b2).to_vec(),
                        stroke: Some(outline(w)),
                        fill: None,
                    });
                    for (tip, from, head) in [(a, b, sh.begin), (b, a, sh.end)] {
                        arrow_head(&mut self.items, tip, from, head, color(c), w);
                    }
                }
                m::ShapeKind::Polygon => {}
                m::ShapeKind::Rectangle | m::ShapeKind::Ellipse => {
                    let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
                    let (w, h) = ((a.x - b.x).abs(), (a.y - b.y).abs());
                    let commands = if sh.kind == m::ShapeKind::Rectangle {
                        rect_commands(x0, y0, w, h)
                    } else {
                        ellipse_commands(x0 + w / 2.0, y0 + h / 2.0, w / 2.0, h / 2.0)
                    };
                    if fills {
                        if let Some(f) = sh.fill {
                            self.items.push(Item::Path {
                                commands,
                                stroke: None,
                                fill: Some(color(f)),
                            });
                        }
                    } else if sh.color.is_some() && sh.width > 0.0 {
                        self.items.push(Item::Path {
                            commands,
                            stroke: Some(outline(sh.width)),
                            fill: None,
                        });
                    }
                }
            }
        }
    }

    fn text_label(
        &mut self,
        li: usize,
        ti: usize,
        layer: &m::Layer,
        t: &m::TextLabel,
        frame: &Frame,
    ) {
        let context = format!("layer {li} text {ti}");
        if t.text.contains("\\l(") || t.text.contains("\\L(") {
            self.legend(&context, li, layer, t, frame, false);
            return;
        }
        let Some(at) = frame_point(frame, t) else {
            self.warn(
                &context,
                "position is not a finite number, label not drawn".to_string(),
            );
            return;
        };
        let size = if t.size > 0.0 { t.size } else { TEXT_SIZE };
        let style = Style::new(size, family(t.font), color(t.color));
        let rotation = if t.rotation.is_finite() {
            t.rotation
        } else {
            0.0
        };
        // Origin text may hold several lines (CR LF); each is drawn below the previous one. A
        // tab starts a column: the cells after it line up across the lines, one gap past the
        // widest cell before them (13959907 Graph33, the integration "Results").
        let lines: Vec<Vec<Vec<TextRun>>> = t
            .text
            .split('\n')
            .filter(|l| !spacing_only(l))
            .map(|line| {
                line.trim_end_matches('\r')
                    .split('\t')
                    .map(|cell| self.rich(cell, &style, &context))
                    .collect()
            })
            .collect();
        let gap = 0.6 * size;
        let columns = lines.iter().map(Vec::len).max().unwrap_or(0);
        let mut col_x = vec![0.0_f64; columns];
        for c in 1..columns {
            let widest = lines
                .iter()
                .filter_map(|l| l.get(c - 1))
                .map(|r| runs_width(self.metrics, r))
                .fold(0.0_f64, f64::max);
            col_x[c] = col_x[c - 1] + widest + gap;
        }
        let row_h = 1.2 * size;
        let framed = t
            .frame
            .filter(|f| f.border.is_some() || f.fill.is_some())
            .filter(|_| rotation == 0.0);
        // A framed text sits inside its box, a margin from the box's corner.
        let pad = if framed.is_some() { 0.25 * size } else { 0.0 };
        if let Some(f) = framed {
            let w = lines
                .iter()
                .map(|l| {
                    l.iter()
                        .enumerate()
                        .map(|(c, r)| col_x[c] + runs_width(self.metrics, r))
                        .fold(0.0_f64, f64::max)
                })
                .fold(0.0_f64, f64::max);
            let h = row_h * lines.len() as f64;
            self.items.push(Item::Path {
                commands: rect_commands(at.x, at.y, w + 2.0 * pad, h + 2.0 * pad),
                stroke: f
                    .border
                    .filter(|_| f.width > 0.0)
                    .map(|c| stroke(color(c), f.width)),
                fill: f.fill.map(color),
            });
        }
        // A turned text left of a y axis that was brought back to the frame must not lie on
        // its tick labels (`22089154` P_gsdbr1, whose y title is such a text): the fonts here
        // are wider than Origin's, so it moves out by what it overlaps.
        let mut at = at;
        if rotation == 90.0
            && let Some(edge) = self.y_labels_at
        {
            let thick = row_h * lines.len() as f64;
            if at.x < edge && at.x + thick > edge - LABEL_GAP {
                at.x = edge - LABEL_GAP - thick;
            }
        }
        let (s, c) = rotation.to_radians().sin_cos();
        for (i, cells) in lines.into_iter().enumerate() {
            let drop = small_line_drop(self.metrics, &cells, size);
            if drop > 0.0 && lone_symbol(&cells) {
                self.gap(
                    &context,
                    "a symbol written as small text stands as a mark; its glyph comes from \
                     another font and may sit a few points off"
                        .to_string(),
                );
            }
            let down = row_h * i as f64 + pad + drop;
            for (ci, runs) in cells.into_iter().enumerate() {
                if runs.is_empty() {
                    continue;
                }
                let along = col_x[ci] + pad;
                self.items.push(Item::Text {
                    at: pt(at.x + along * c + down * s, at.y - along * s + down * c),
                    runs,
                    h: HAlign::Left,
                    v: VAlign::Top,
                    rotation,
                });
            }
        }
    }

    /// Name of a plot in a legend for `%(n)` with `option` (Origin's text label options). Plain
    /// `%(n)` shows the column's comments, else its long name, else its short name: the legends
    /// of `15275780__23_11_21_Exp_3_CO_Ead_400mV.opju` jCOvsE ("Area del electrodo 3,70 cm2",
    /// long name "j CO"), `14016517__optical_cross_sections.opju` Graph3 ("Normalize to [0, 1]
    /// of C", long name "Normalized1") and `13959907__NF_GapRadDam_Data.opju` Graph21 ("residual
    /// group7") show the comments. `@LG` is the long name else the short name (`Fit Peak 1` in
    /// jCOvsE, whose comment is "lineal"); `@LL` long name, `@LC` comments, `@LU` units, `@C`
    /// short name, `@D` the dataset name. `None` for another option.
    fn plot_label(&self, p: &m::Plot, option: &str) -> Option<String> {
        let first_line = |s: String| s.lines().next().unwrap_or("").trim().to_string();
        let comments = self
            .data
            .comments(&p.y)
            .map(first_line)
            .filter(|c| !c.is_empty());
        // A function plot is named by its formula: `17568142__Fig1.2.S1.S2.opju` FIG2 lists
        // F33, F37 and F38 (`x`, `1.1*x`, `0.9*x`) as "y = x", "y = 1.1*x", "y = 0.9*x".
        let long = match &p.function {
            // Stored points of a dataset without a worksheet: named by the dataset.
            Some(f) if f.formula == p.y.column => None,
            Some(f) => Some(format!("y = {}", f.formula)),
            None => self.data.label(&p.y),
        };
        let short = p.y.column.clone();
        Some(match option {
            "" => comments.or(long).unwrap_or(short),
            "@LG" => long.unwrap_or(short),
            "@LL" => long.unwrap_or_default(),
            "@LC" => comments.unwrap_or_default(),
            "@LU" => self.data.units(&p.y).unwrap_or_default(),
            "@C" => short,
            "@D" => p.name.clone(),
            // A box chart's legend names its parts by Origin's own words: `17853876__Figure_4_
            // IOP_origin_flie.opju` IOPgraph stores `%(1,@V"Box_R")` to `Box_O` and its
            // thumbnail reads "25%~75%", "Range within 1.5IQR", "Median Line", "Mean",
            // "Outliers" (the same five lines in `5004700__3._Figure_4BC.opj` Figure4C).
            "@V\"Box_R\"" => "25%~75%".to_string(),
            "@V\"Box_W\"" => "Range within 1.5IQR".to_string(),
            "@V\"Box_MDL\"" => "Median Line".to_string(),
            "@V\"Box_M\"" => "Mean".to_string(),
            // `20405232__original data` Graph14: its thumbnail names the line "median".
            "@V\"Box_MD\"" => "Median".to_string(),
            "@V\"Box_O\"" => "Outliers".to_string(),
            _ => return None,
        })
    }

    /// One legend line: the plots whose samples `\l(n)` ask for, in order, and the text with each
    /// `\l(n)` replaced by [`SAMPLE_MARK`] and `%(n)` by plot `n`'s name. A reference is `n` (plot `n` of this
    /// layer) or `L.n` (plot `n` of layer `L`, both counted from 1); options after a comma are
    /// ignored for `\l` except a point number (`\l(2,10)`: plot 2 as point 10, from 1, is drawn,
    /// in that point's own colours) and must be `@LG` or absent for `%`.
    fn legend_line(&mut self, li: usize, line: &str, context: &str) -> (Vec<Sample<'a>>, String) {
        let chars: Vec<char> = line.chars().collect();
        let mut out = String::new();
        let mut samples = Vec::new();
        let mut i = 0;
        while i < chars.len() {
            let lead = if chars[i..].starts_with(&['\\', 'l', '('])
                || chars[i..].starts_with(&['\\', 'L', '('])
            {
                3
            } else if chars[i..].starts_with(&['%', '(']) {
                2
            } else {
                0
            };
            let close = chars[i + lead..].iter().position(|&c| c == ')');
            let (true, Some(close)) = (lead > 0, close) else {
                out.push(chars[i]);
                i += 1;
                continue;
            };
            let body: String = chars[i + lead..i + lead + close].iter().collect();
            let whole: String = chars[i..i + lead + close + 1].iter().collect();
            let (reference, option) = match body.split_once(',') {
                Some((r, o)) => (r.trim(), o.trim()),
                None => (body.trim(), ""),
            };
            let (lk, pk) = match reference.split_once('.') {
                Some((l, n)) => (
                    l.trim()
                        .parse::<usize>()
                        .ok()
                        .and_then(|l| l.checked_sub(1)),
                    n.trim().parse::<usize>().ok(),
                ),
                None => (Some(li), reference.parse::<usize>().ok()),
            };
            let layers = self.layers;
            let plot = lk
                .and_then(|l| layers.get(l))
                .zip(pk.and_then(|n| n.checked_sub(1)))
                .and_then(|(l, k)| l.plots.get(k));
            i += lead + close + 1;
            if lead == 3 {
                match (plot, object_sample(&body)) {
                    (_, Some(own)) => {
                        samples.push((std::borrow::Cow::Owned(own), None));
                        out.push(SAMPLE_MARK);
                    }
                    (Some(k), None) => {
                        let row = option.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
                        samples.push((std::borrow::Cow::Borrowed(k), row));
                        out.push(SAMPLE_MARK);
                    }
                    (None, None) => {
                        self.note(context, format!("{whole} names no plot of the graph"))
                    }
                }
                continue;
            }
            match plot.and_then(|p| self.plot_label(p, option)) {
                Some(label) => out.push_str(&label),
                None => {
                    self.warn(context, format!("{whole} not resolved; left out"));
                }
            }
        }
        (samples, out)
    }

    /// The segments of a legend line: each sample with the text up to the next sample, and the
    /// text before the first sample with none. Ends of a segment are trimmed.
    fn legend_row(
        &mut self,
        li: usize,
        raw: &str,
        style: &Style,
        context: &str,
    ) -> Vec<(Option<Sample<'a>>, Vec<TextRun>)> {
        let (samples, text) = self.legend_line(li, raw, context);
        let runs = self.rich(&text, style, context);
        let mut row: Vec<(Option<Sample<'a>>, Vec<TextRun>)> = vec![(None, Vec::new())];
        let mut next = samples.into_iter();
        for run in runs {
            let mut parts = run.text.split(SAMPLE_MARK);
            if let Some(first) = parts.next() {
                push_run(&mut row, &run, first);
            }
            for part in parts {
                row.push((next.next(), Vec::new()));
                push_run(&mut row, &run, part);
            }
        }
        for (_, r) in &mut row {
            // A run in another font than the sample's mark leaves an empty one in front.
            r.retain(|x| !x.text.is_empty());
            if let Some(f) = r.first_mut() {
                f.text = f.text.trim_start().to_string();
            }
            if let Some(l) = r.last_mut() {
                l.text = l.text.trim_end().to_string();
            }
            r.retain(|x| !x.text.is_empty());
        }
        row.retain(|(sample, r)| sample.is_some() || !r.is_empty());
        row
    }

    /// Draws a legend, or with `boxed` false a free text that names plot samples with
    /// `\l(n)` the way a legend does (Origin users build legends from text this way).
    fn legend(
        &mut self,
        context: &str,
        li: usize,
        layer: &m::Layer,
        l: &m::TextLabel,
        frame: &Frame,
        boxed: bool,
    ) {
        let context = context.to_string();
        let default = if boxed { LEGEND_SIZE } else { TEXT_SIZE };
        let size = if l.size > 0.0 { l.size } else { default };
        let style = Style::new(size, family(l.font), color(l.color));
        // Each row is a list of segments: a sample (or none) and its text.
        let mut entries: Vec<Vec<(Option<Sample>, Vec<TextRun>)>> = Vec::new();
        if l.text.trim().is_empty() {
            for p in &layer.plots {
                let name = self.plot_label(p, "").unwrap_or_default();
                entries.push(vec![(
                    Some((std::borrow::Cow::Borrowed(p), None)),
                    richtext::plain(&name, &style),
                )]);
            }
        } else {
            for raw in l.text.split('\n').filter(|l| !spacing_only(l)) {
                let row = self.legend_row(li, raw.trim_end_matches('\r'), &style, &context);
                // A line that was only a code with no name is left out, sample and all.
                let blank = row
                    .iter()
                    .all(|(_, runs)| runs.iter().all(|r| r.text.trim().is_empty()));
                if !(blank && raw.contains("%(")) {
                    entries.push(row);
                }
            }
        }
        if entries.is_empty() {
            return;
        }
        // Origin sizes the legend box by its font: one 22 pt line is about 25 pt high.
        // A stored sample length scales the usual 2 font sizes; a stored line width scales the
        // plots' lines, drawn with square ends that Origin counts in the sample's length
        // (`24688792__TGA_DTG_with_KOH.opju` Graph13: 0.2 and 5, `opju.md` "Legend samples").
        let factor = |f: f64| if f > 0.0 { f } else { 1.0 };
        let thick = factor(l.sample_width);
        let ends = if l.sample_width > 0.0 {
            layer
                .plots
                .iter()
                .map(|p| effective_line_width(&p.style) * thick)
                .fold(0.0, f64::max)
        } else {
            0.0
        };
        // The gap from sample to text is about half the font size in Origin's thumbnails, the
        // space after `\l(n)` included (`22106814` Graph24: 3 to 4 px of 5.79 pt at 30 pt;
        // `15300633` Graph10: 2 to 3 px of 3.86 pt at 20 pt). 0.3 let the line touch the
        // first letter.
        let (pad, sample_w, gap) = (
            0.25 * size,
            2.0 * size * factor(l.sample_length) + ends,
            0.5 * size,
        );
        let between = 0.6 * size;
        let row_h = size * 1.2;
        let any_sample = entries.iter().flatten().any(|(s, _)| s.is_some());
        let text_x = if any_sample { sample_w + gap } else { 0.0 };
        // A single text longer than the room from the legend's left edge to the page's right
        // edge is cut with an ellipsis, so the legend stays on the page.
        if let Some(p) = frame_point(frame, l) {
            let room = self.page.0 - p.x - 2.0 * pad - text_x - 2.0;
            if room > 4.0 * size && p.x >= 0.0 {
                for row in entries.iter_mut().filter(|r| r.len() == 1) {
                    fit_runs(self.metrics, &mut row[0].1, room);
                }
            }
        }
        let metrics = self.metrics;
        let seg_w = |s: &Option<Sample>, r: &[TextRun]| {
            runs_width(metrics, r) + if s.is_some() { text_x } else { 0.0 }
        };
        let text_w = entries
            .iter()
            .map(|row| {
                row.iter().map(|(s, r)| seg_w(s, r)).sum::<f64>()
                    + between * row.len().saturating_sub(1) as f64
            })
            .fold(0.0_f64, f64::max);
        let w = pad * 2.0 + text_w;
        let h = pad * 2.0 + row_h * entries.len() as f64;
        let (x0, y0) = match frame_point(frame, l) {
            Some(p) => (p.x, p.y),
            None => {
                self.warn(
                    &context,
                    "position is not a finite number, legend placed top right".to_string(),
                );
                (frame.x + frame.w - w - 8.0, frame.y + 8.0)
            }
        };
        // Origin users hide a legend by moving it off the page (7038110 CIP_adsorp G10, G15,
        // Graph2: stored entirely right of or below the page). It stays where it is stored.
        if x0 >= self.page.0 || y0 >= self.page.1 || x0 + w <= 0.0 || y0 + h <= 0.0 {
            self.note(
                &context,
                "the legend was moved off the page; not drawn".to_string(),
            );
            return;
        }
        // A legend longer than the page cannot be shown whole without shrinking the graph to a
        // part of its window (21819240, a line per spectrum): the page keeps its size.
        let endless = w > self.page.0 || h > self.page.1;
        if boxed && endless {
            self.note(
                &context,
                "the legend is longer than the page and runs off it, as in Origin".to_string(),
            );
        }
        if boxed && !endless {
            // At most to twice the page, so a crafted legend cannot make a huge scene.
            self.extent.0 = self
                .extent
                .0
                .max((x0 + w + 2.0).ceil().min(2.0 * self.page.0));
            self.extent.1 = self
                .extent
                .1
                .max((y0 + h + 2.0).ceil().min(2.0 * self.page.1));
        }
        // The stored box when there is one, else a legend's usual box.
        match l.frame {
            Some(f) => {
                let stroke = f
                    .border
                    .filter(|_| f.width > 0.0)
                    .map(|c| stroke(color(c), f.width));
                if stroke.is_some() || f.fill.is_some() {
                    self.items.push(Item::Path {
                        commands: rect_commands(x0, y0, w, h),
                        stroke,
                        fill: f.fill.map(color),
                    });
                }
            }
            None if boxed => self.items.push(Item::Path {
                commands: rect_commands(x0, y0, w, h),
                stroke: Some(stroke(
                    Color {
                        r: 128,
                        g: 128,
                        b: 128,
                        a: 255,
                    },
                    0.5,
                )),
                fill: Some(Color::WHITE),
            }),
            None => {}
        }
        for (i, row) in entries.into_iter().enumerate() {
            let cy = y0 + pad + row_h * (i as f64 + 0.5);
            let mut sx = x0 + pad;
            for (sample, runs) in row {
                let width = seg_w(&sample, &runs);
                let Some((plot, point)) = sample else {
                    self.items.push(Item::Text {
                        at: pt(sx, cy),
                        runs,
                        h: HAlign::Left,
                        v: VAlign::Middle,
                        rotation: 0.0,
                    });
                    sx += width + between;
                    continue;
                };
                let plot: &m::Plot = &plot;
                let own = point.and_then(|r| point_style(plot, r));
                let col = color(own.and_then(|s| s.color).unwrap_or(plot.style.color));
                let fill = own.and_then(|s| s.fill).or(plot.style.fill);
                match plot.kind {
                    m::PlotKind::StackedArea => self.items.push(Item::Path {
                        commands: rect_commands(sx, cy - 4.0, sample_w, 8.0),
                        stroke: None,
                        fill: Some(fill.map_or(col, color)),
                    }),
                    m::PlotKind::Line | m::PlotKind::LineSymbol | m::PlotKind::Area
                        if let Some(a) = plot.style.area =>
                    {
                        let fill = a.color.unwrap_or(plot.style.color);
                        self.items.push(Item::Path {
                            commands: rect_commands(
                                sx + sample_w / 2.0 - 8.0,
                                cy - 5.0,
                                16.0,
                                10.0,
                            ),
                            stroke: Some(line_stroke(&plot.style)),
                            fill: Some(color(fill.seen_through(a.transparency))),
                        });
                    }
                    m::PlotKind::Line | m::PlotKind::LineSymbol | m::PlotKind::Area => {
                        let mut stroke = line_stroke(&plot.style);
                        let half = if ends > 0.0 {
                            stroke.width *= thick;
                            stroke.cap = LineCap::Square;
                            stroke.width / 2.0
                        } else {
                            0.0
                        };
                        self.items.push(Item::Path {
                            commands: line(pt(sx + half, cy), pt(sx + sample_w - half, cy))
                                .to_vec(),
                            stroke: Some(stroke),
                            fill: None,
                        });
                    }
                    m::PlotKind::Column
                    | m::PlotKind::Bar
                    | m::PlotKind::StackedColumn
                    | m::PlotKind::Box => {
                        let (x, y) = (sx + sample_w / 2.0 - 6.0, cy - 4.0);
                        self.items.push(Item::Path {
                            commands: rect_commands(x, y, 12.0, 8.0),
                            stroke: Some(stroke(Color::BLACK, 0.5)),
                            fill: Some(fill.map_or(col, color)),
                        });
                        if let Some(h) = plot.style.hatch {
                            hatch_rect(&mut self.items, (x, y, 12.0, 8.0), h);
                        }
                    }
                    m::PlotKind::Scatter | m::PlotKind::ColorMap => {}
                }
                if matches!(plot.kind, m::PlotKind::Scatter | m::PlotKind::LineSymbol) {
                    let col = match (own.and_then(|s| s.color), plot.style.symbol_color) {
                        (None, Some(c)) => color(c),
                        _ => col,
                    };
                    push_symbols(
                        &mut self.items,
                        &plot.style,
                        col,
                        &[pt(sx + sample_w / 2.0, cy)],
                    );
                }
                self.items.push(Item::Text {
                    at: pt(sx + text_x, cy),
                    runs,
                    h: HAlign::Left,
                    v: VAlign::Middle,
                    rotation: 0.0,
                });
                sx += width + between;
            }
        }
    }

    /// A heatmap or contour plot made in Exodus.
    fn heat(&mut self, li: usize, plot: &m::Plot, cell: &Cell) {
        let context = format!("layer {li} heatmap");
        let (Some(heat), Some(map)) = (&plot.heat, &plot.style.color_map) else {
            return;
        };
        let mut field = match crate::heat_field(self.data, plot) {
            Ok(f) => f,
            Err(why) => return self.warn(&context, format!("{why}; not drawn")),
        };
        for note in &field.notes {
            self.warn(&context, note.clone());
        }
        let unplaced = |v: f64| v <= 0.0 && !m::is_missing(v);
        let skipped = field.values.iter().filter(|&&v| unplaced(v)).count();
        if heat.log && skipped > 0 {
            self.note(
                &context,
                format!("{skipped} value(s) left empty: not positive on a logarithmic scale"),
            );
            let mut emptied = (*field).clone();
            for v in &mut emptied.values {
                if unplaced(*v) {
                    *v = m::MISSING;
                }
            }
            field = std::rc::Rc::new(emptied);
        }
        if heat.draw == m::HeatDraw::Cells {
            let columns = spans(field.x.iter().map(|&v| Some(v)).collect());
            let rows = spans(field.y.iter().map(|&v| Some(v)).collect());
            let in_order = |mut v: Vec<(usize, (f64, f64))>| {
                v.sort_by_key(|s| s.0);
                v.into_iter().map(|s| s.1).collect()
            };
            let grid = Grid {
                values: Cow::Borrowed(&field.values),
                columns: in_order(columns),
                rows: in_order(rows),
            };
            draw_color_map(&mut self.items, cell, &grid, map);
            return;
        }
        let place = |x, y| cell.place(false, x, y);
        let draw = match &map.lines {
            Some(l) if l.filled => m::HeatDraw::FilledLines,
            Some(_) => m::HeatDraw::Lines,
            None => heat.draw,
        };
        let (lines, note) = crate::heat::draw::contours(&mut self.items, &place, &field, map, draw);
        if let Some(n) = note {
            self.warn(&context, n);
        }
        let labelled = |l: &m::ContourLines| l.labelled.contains(&true);
        if !map.lines.as_ref().map_or(heat.labels, labelled) {
            return;
        }
        self.contour_labels(cell, lines, map);
    }

    /// Writes each line's level on it, where a place is free.
    fn contour_labels(
        &mut self,
        cell: &Cell,
        lines: Vec<crate::heat::draw::LevelLine>,
        map: &m::ColorMap,
    ) {
        let style = Style::new(12.0, FontFamily::Sans, Color::BLACK);
        let largest = map.levels.iter().fold(0.0_f64, |a, v| a.max(v.abs()));
        let labels: Vec<_> = lines
            .iter()
            .map(|line| {
                let runs = richtext::plain(&crate::heat::level_text(line.level, largest), &style);
                let w = runs_width(self.metrics, &runs) + 4.0;
                let h = runs_height(self.metrics, &runs);
                (runs, (w, h))
            })
            .collect();
        let f = cell.frame;
        let spots = crate::heat::draw::place_labels(
            &lines,
            &labels.iter().map(|l| l.1).collect::<Vec<_>>(),
            (f.x, f.y, f.w, f.h),
        );
        for ((runs, (w, h)), at) in labels.into_iter().zip(spots) {
            let Some(at) = at else { continue };
            self.items.push(Item::Path {
                commands: rect_commands(at.x - w / 2.0, at.y - h / 2.0, w, h),
                stroke: None,
                fill: Some(Color::WHITE),
            });
            self.items.push(Item::Text {
                at,
                runs,
                h: HAlign::Center,
                v: VAlign::Middle,
                rotation: 0.0,
            });
        }
    }

    /// A contour of a matrix with its stored lines: fill and lines from one field, so a line
    /// lies on the border between two colours.
    fn contour_map(
        &mut self,
        li: usize,
        cell: &Cell,
        grid: &Grid,
        map: &m::ColorMap,
        lines: &m::ContourLines,
    ) {
        let Some(field) = contour::node_field(&grid.columns, &grid.rows, &grid.values) else {
            return;
        };
        let place = |x, y| cell.place(false, x, y);
        let draw = if lines.filled {
            m::HeatDraw::FilledLines
        } else {
            m::HeatDraw::Lines
        };
        let (found, note) = crate::heat::draw::contours(&mut self.items, &place, &field, map, draw);
        if let Some(n) = note {
            self.warn(&format!("layer {li} contour"), n);
        }
        if lines.labelled.contains(&true) {
            self.contour_labels(cell, found, map);
        }
    }

    /// A colour scale: the plot's bands as a bar along one side of the stored box, with labels
    /// beside it, and its title. A standing bar has its lowest level at the bottom, a lying one
    /// at the left.
    fn color_scale(&mut self, li: usize, layer: &m::Layer, cs: &m::ColorScale, frame: &Frame) {
        let context = format!("layer {li} colour scale");
        let map = match &layer.space {
            Some(s) => s.surfaces.get(cs.plot).map(|s| &s.map),
            None => layer.plots.get(cs.plot).and_then(|p| {
                p.style
                    .color_map
                    .as_ref()
                    .or_else(|| Some(&p.style.by_column.as_ref()?.color.as_ref()?.1))
            }),
        };
        let Some(map) = map else {
            self.warn(
                &context,
                "names no colour-mapped plot; not drawn".to_string(),
            );
            return;
        };
        let (x, y) = (frame.x + cs.x * frame.w, frame.y + cs.y * frame.h);
        let (w, h) = (cs.width * frame.w, cs.height * frame.h);
        let n = map.fills.len();
        if n == 0 || ![x, y, w, h].iter().all(|v| v.is_finite()) || w <= 0.0 || h <= 0.0 {
            self.warn(&context, "box or levels unusable; not drawn".to_string());
            return;
        }
        let left = cs.labels_left && !cs.horizontal;
        // The bar, and where level `i` lies on it.
        let bar = if cs.horizontal {
            (x, y, w, 0.35 * h)
        } else if left {
            (x + 0.65 * w, y, 0.35 * w, h)
        } else {
            (x, y, 0.35 * w, h)
        };
        let (bx, by, bw, bh) = bar;
        let along = |i: usize| {
            let f = i as f64 / n as f64;
            if cs.horizontal {
                bx + f * bw
            } else {
                by + bh * (1.0 - f)
            }
        };
        for (i, f) in map.fills.iter().enumerate() {
            let Some(f) = f else { continue };
            // An opaque step reaches under the opaque ones after it, which are painted over it,
            // so no ground shows between two steps.
            let opaque = |f: &Option<m::Rgba>| f.is_some_and(|c| c.3 == 255);
            let reach = if opaque(&Some(*f)) {
                map.fills[i + 1..].iter().take_while(|f| opaque(f)).count()
            } else {
                0
            };
            let (a, b) = (along(i), along(i + 1 + reach));
            let commands = if cs.horizontal {
                rect_commands(a, by, b - a, bh)
            } else {
                rect_commands(bx, b, bw, a - b)
            };
            self.items.push(Item::Path {
                commands,
                stroke: None,
                fill: Some(color(*f)),
            });
        }
        self.items.push(Item::Path {
            commands: rect_commands(bx, by, bw, bh),
            stroke: Some(stroke(Color::BLACK, 0.5)),
            fill: None,
        });
        // The scale's labels take the size of the layer's tick labels.
        let size = label_size(&layer.y);
        let style = Style::new(size, FontFamily::Sans, Color::BLACK);
        let mut widest: f64 = 0.0;
        for (i, text) in scale_labels(cs, map) {
            let v = along(i);
            let (tick, at, ha, va) = if cs.horizontal {
                let end = by + bh;
                (
                    line(pt(v, end - 3.0), pt(v, end)),
                    pt(v, end + LABEL_GAP),
                    HAlign::Center,
                    VAlign::Top,
                )
            } else if left {
                (
                    line(pt(bx, v), pt(bx + 3.0, v)),
                    pt(bx - LABEL_GAP, v),
                    HAlign::Right,
                    VAlign::Middle,
                )
            } else {
                (
                    line(pt(bx + bw - 3.0, v), pt(bx + bw, v)),
                    pt(bx + bw + LABEL_GAP, v),
                    HAlign::Left,
                    VAlign::Middle,
                )
            };
            self.items.push(Item::Path {
                commands: tick.to_vec(),
                stroke: Some(stroke(Color::BLACK, 0.5)),
                fill: None,
            });
            let runs = richtext::plain(&text, &style);
            widest = widest.max(runs_width(self.metrics, &runs));
            self.items.push(Item::Text {
                at,
                runs,
                h: ha,
                v: va,
                rotation: 0.0,
            });
        }
        if cs.title.trim().is_empty() {
            return;
        }
        let title_style = Style::new(
            if cs.title_size > 0.0 && cs.title_size.is_finite() {
                cs.title_size
            } else {
                size
            },
            FontFamily::Sans,
            Color::BLACK,
        );
        let runs = self.rich(&cs.title, &title_style, &format!("{context} title"));
        // Above the bar, starting at its left edge (22643708 figure4c1 "Intensity (a.u.)",
        // 4012308 Graph1 "power (W)"), or along a standing bar outside its labels.
        let (at, h, v, rotation) = if cs.title_beside && !cs.horizontal {
            let out = widest + 2.0 * LABEL_GAP;
            let middle = by + bh / 2.0;
            if left {
                (pt(bx - out, middle), HAlign::Center, VAlign::Bottom, 90.0)
            } else {
                (pt(bx + bw + out, middle), HAlign::Center, VAlign::Top, 90.0)
            }
        } else if cs.horizontal {
            let at = pt(bx + bw / 2.0, by - LABEL_GAP);
            (at, HAlign::Center, VAlign::Bottom, 0.0)
        } else {
            // Clear of the topmost label, which stands half above the bar.
            let up = LABEL_GAP + size / 2.0;
            (pt(bx, by - up), HAlign::Left, VAlign::Bottom, 0.0)
        };
        self.items.push(Item::Text {
            at,
            runs,
            h,
            v,
            rotation,
        });
    }

    // -----------------------------------------------------------------------------------------

    fn axes(
        &mut self,
        li: usize,
        layer: &m::Layer,
        frame: &Frame,
        (xm, ym, right): (&AxisMap, &AxisMap, Option<&AxisMap>),
        grid_slot: usize,
    ) -> Result<(), PlotError> {
        let x_side = if layer.x.side == m::AxisSide::Top {
            Side::top(frame)
        } else {
            Side::bottom(frame)
        };
        let y_side = if layer.y.side == m::AxisSide::Right {
            Side::right(frame)
        } else {
            Side::left(frame)
        };
        // A moved axis takes its ticks, labels and title along; the opposite side stays on the
        // frame.
        let x_opposite = x_side.opposite(frame);
        let y_opposite = y_side.opposite(frame);
        // The opposite sides go first, in one path, as the boxed frame always did.
        let slot = self.items.len();
        self.items.push(Item::Path {
            commands: Vec::new(),
            stroke: None,
            fill: None,
        });
        (self.y_labels_at, self.y_clamped) = (None, false);
        let x_side = Side {
            shift: self.axis_shift(li, "x", layer.x.position, &x_side, frame.h, ym),
            ..x_side
        };
        let y_side = Side {
            shift: self.axis_shift(li, "y", layer.y.position, &y_side, frame.w, xm),
            ..y_side
        };
        let far_x = self.axis(li, "x", &layer.x, xm, &x_side, &x_opposite)?;
        let far_y = self.axis(li, "y", &layer.y, ym, &y_side, &y_opposite)?;
        if let (Some(a), Some(map)) = (&layer.right_y, right) {
            let side = Side::right(frame);
            let side = Side {
                shift: self.axis_shift(li, "right y", a.position, &side, frame.w, xm),
                ..side
            };
            // Its title's `%(?Y)` names the first plot drawn against it.
            let first = self.first_plot.clone();
            self.first_plot =
                (layer.plots.iter().find(|p| p.style.right_y)).map(|p| (p.x.clone(), p.y.clone()));
            self.axis(li, "right y", a, map, &side, &side.opposite(frame))?;
            self.first_plot = first;
        }
        // One path for both sides where they look alike.
        let mut far: Vec<(Vec<PathCommand>, (m::Rgba, f64))> = Vec::new();
        for (commands, a) in [(far_x, &layer.x), (far_y, &layer.y)] {
            let look = (
                a.opposite_color.unwrap_or(a.color),
                a.opposite_width.unwrap_or(axis_width(a)),
            );
            match far.last_mut() {
                Some((c, l)) if *l == look => c.extend(commands),
                _ if commands.is_empty() => {}
                _ => far.push((commands, look)),
            }
        }
        let far = far.into_iter().map(|(commands, (c, width))| Item::Path {
            commands,
            stroke: Some(stroke(color(c), width)),
            fill: None,
        });
        self.items.splice(slot..=slot, far);
        // Grid lines go under the data and the filled shapes, minor ones first.
        let grids = std::mem::take(&mut self.grids);
        let at = grid_slot.min(self.items.len());
        let paths: Vec<Item> = grids
            .into_iter()
            .filter(|(_, c)| !c.is_empty())
            .map(|(g, commands)| Item::Path {
                commands,
                stroke: Some(Stroke {
                    dash: grid_dash(g.style, g.width),
                    ..stroke(color(g.color), g.width.max(0.1))
                }),
                fill: None,
            })
            .collect();
        self.items.splice(at..at, paths);
        Ok(())
    }

    /// How far outward an axis is moved from its side of the frame. `across` is the frame's
    /// size across the axis and `other` the axis it crosses.
    fn axis_shift(
        &mut self,
        li: usize,
        name: &str,
        position: m::AxisPosition,
        side: &Side,
        across: f64,
        other: &AxisMap,
    ) -> f64 {
        match position {
            m::AxisPosition::Frame => 0.0,
            m::AxisPosition::Offset(f) if f.is_finite() => f * across,
            m::AxisPosition::At(v) => match other.extrapolate(v) {
                // A line more than a frame away from the frame would be off the page, yet Origin
                // shows such an axis. `20412964__FIGURE 1` Graph1A stores -7.5 on a range of
                // -0.1 to 1.3 and its thumbnail has the x axis at 0. A y axis stays on the
                // frame: `22089154` P_gsdbr1 has 0 inside and its thumbnail does not use it.
                Some(a) if a < -across || a > 2.0 * across => match other.extrapolate(0.0) {
                    Some(z) if side.horizontal && !side.far && z > 0.0 && z < across => -z,
                    _ => {
                        self.y_clamped |= !side.horizontal && !side.far;
                        0.0
                    }
                },
                // `a` is measured from the left or bottom edge, inward for the near sides.
                Some(a) if side.far => a - across,
                Some(a) => -a,
                None => {
                    self.warn(
                        &format!("layer {li} {name} axis"),
                        format!("position {v} is not on the other axis; drawn at the frame"),
                    );
                    0.0
                }
            },
            m::AxisPosition::Offset(_) => 0.0,
        }
    }

    fn axis(
        &mut self,
        li: usize,
        name: &'static str,
        axis: &m::Axis,
        map: &AxisMap,
        side: &Side,
        opposite: &Side,
    ) -> Result<Vec<PathCommand>, PlotError> {
        let mut cmds = Vec::new();
        let mut far = Vec::new();
        let own = axis.line;
        // Tick labels sit beyond the part of a tick that points outward.
        let (major_len, minor_len) = tick_lengths(axis);
        let out_len = if own.shown && matches!(own.major, m::TickDir::Out | m::TickDir::Both) {
            major_len
        } else {
            0.0
        };
        let mut labels: Vec<Item> = Vec::new();
        let mut max_w = 0.0_f64;
        let mut max_h = 0.0_f64;
        // Every segment ticks its own range; labels are kept or left out over the whole axis, so
        // that those either side of a break never run into each other.
        let mut sets = Vec::with_capacity(map.segs.len());
        // The segment after a break may keep its own step and minor count (sorted like the
        // segments, by position).
        let mut breaks = axis.breaks.clone();
        breaks.sort_by(|a, b| a.position.total_cmp(&b.position));
        for (si, s) in map.segs.iter().enumerate() {
            let after = si.checked_sub(1).and_then(|i| breaks.get(i));
            let step = after.and_then(|b| b.step_after).or(axis.major_step);
            let minor = after
                .and_then(|b| b.minor_after)
                .unwrap_or(axis.minor_count);
            let (mut set, dropped) = self
                .pick_ticks(axis, step, minor, map.scale, s, side.horizontal)
                .map_err(|e| PlotError::Axis {
                    layer: li,
                    axis: name,
                    source: Box::new(e),
                })?;
            if axis.label_formula.is_some() && off_grid(&set) && !axis.tick_labels_hidden {
                let context = format!("layer {li} {name} axis");
                self.gap(
                    &context,
                    "the labels a formula gives are not round; Origin may place these ticks \
                     elsewhere, its anchor tick is not read"
                        .to_string(),
                );
            }
            if let Some((step, count)) = dropped {
                let context = format!("layer {li} {name} axis");
                let message = format!(
                    "stored major step {step} would give about {count:.0} ticks; drawn with an automatic step"
                );
                if !self
                    .warnings
                    .iter()
                    .any(|w| w.context == context && w.message == message)
                {
                    self.warn(&context, message);
                }
            }
            // Origin draws no tick at the edges of a break, only the break marks
            // (19114867 Graph187, 22304099 SULT4A1_PFF, 19818494 Inductionperiod).
            let last = map.segs.len() - 1;
            let tol = (s.d1 - s.d0).abs() * 1e-9;
            // A zero-length break has no gap: its tick stays, once, at the end of the segment
            // before it.
            let touches = si < last && (map.segs[si + 1].a0 - s.a1).abs() < 1e-9;
            let at_gap = |v: f64| {
                (si > 0 && (v - s.d0).abs() <= tol)
                    || (si < last && !touches && (v - s.d1).abs() <= tol)
            };
            set.majors.retain(|t| !at_gap(t.value));
            set.minors.retain(|v| !at_gap(*v));
            sets.push(set);
        }
        // Under a tick label table the names are turned to fit their cells.
        let outer = (side.horizontal && !side.far && !axis.tick_labels_hidden)
            .then(|| self.outer_names.clone())
            .flatten()
            .filter(|_| axis.categories.is_some());
        let outer_size = label_size(axis);
        let turned;
        let axis = if outer.is_some()
            && let Some(set) = sets.first()
        {
            let names: Vec<Vec<TextRun>> = set
                .majors
                .iter()
                .map(|t| label_runs(axis, &t.label, label_size(axis)))
                .collect();
            let (label_rotation, share) = self.table_fit(&names, &sets, map);
            turned = m::Axis {
                label_rotation,
                label_size: label_size(axis) * share,
                ..axis.clone()
            };
            &turned
        } else {
            axis
        };
        // Level names under a categorical axis that would touch are wrapped to their slot, as
        // Origin does (`22852285__Static_mechanical_tests.opju` Graph_Stepped_SEA: nine names in
        // up to four lines).
        let room = (side.horizontal
            && outer.is_none()
            && axis.categories.is_some()
            && axis.label_rotation == 0.0)
            .then(|| self.wrap_room(&sets, map, axis))
            .flatten();
        let shown = if axis.tick_labels_hidden {
            Vec::new()
        } else if room.is_some() || outer.is_some() {
            let all = sets.iter().enumerate();
            all.flat_map(|(si, set)| (0..set.majors.len()).map(move |i| (si, i)))
                .collect()
        } else {
            self.non_overlapping(&sets, map, side.horizontal, axis)
        };
        for (si, s) in map.segs.iter().enumerate() {
            let set = &sets[si];
            let ticks_of = |out: &mut Vec<PathCommand>, l: &m::AxisLine, sd: &Side| {
                for t in &set.majors {
                    if let Some(a) = s.along(map.scale, t.value) {
                        tick(out, sd, a, l.major, major_len);
                    }
                }
                for v in &set.minors {
                    if let Some(a) = s.along(map.scale, *v) {
                        tick(out, sd, a, l.minor, minor_len);
                    }
                }
            };
            // Grid lines run across the frame from the axis's own side to the opposite one.
            let base = Side {
                shift: 0.0,
                origin: side.origin,
                horizontal: side.horizontal,
                far: side.far,
            };
            for (g, ticks) in [
                (
                    axis.grid_major,
                    set.majors.iter().map(|t| t.value).collect::<Vec<_>>(),
                ),
                (axis.grid_minor, set.minors.clone()),
            ] {
                if !g.shown {
                    continue;
                }
                let mut cmds = Vec::new();
                for v in ticks {
                    if let Some(a) = s.along(map.scale, v) {
                        cmds.extend(line(base.at(a, 0.0), opposite.at(a, 0.0)));
                    }
                }
                self.grids.push((g, cmds));
            }
            if axis.opposite.shown {
                far.extend(line(opposite.at(s.a0, 0.0), opposite.at(s.a1, 0.0)));
                ticks_of(&mut far, &axis.opposite, opposite);
            }
            if own.shown {
                cmds.extend(line(side.at(s.a0, 0.0), side.at(s.a1, 0.0)));
            }
            if own.shown && si + 1 < map.segs.len() && map.segs[si + 1].a0 > s.a1 {
                // Break marks at both ends of the gap.
                let sg = if side.horizontal { 1.0 } else { -1.0 };
                for e in [s.a1, map.segs[si + 1].a0] {
                    cmds.extend(line(
                        side.at(e - BREAK_GAP / 3.0, 3.0 * sg),
                        side.at(e + BREAK_GAP / 3.0, -3.0 * sg),
                    ));
                }
            }
            if own.shown {
                ticks_of(&mut cmds, &own, side);
            }
            for (ti, t) in set.majors.iter().enumerate() {
                let Some(a) = s.along(map.scale, t.value) else {
                    continue;
                };
                if !shown.contains(&(si, ti)) {
                    continue;
                }
                let runs = label_runs(axis, &t.label, label_size(axis));
                let (w, ht) = (
                    runs_width(self.metrics, &runs),
                    runs_height(self.metrics, &runs),
                );
                let out = out_len + LABEL_GAP;
                if let Some(lines) = room.and_then(|r| category::wrap(self.metrics, &runs, r)) {
                    let n = lines.len();
                    for (i, line) in lines.into_iter().enumerate() {
                        // The first line is the upper one on either side of the frame.
                        let step = if side.far { n - 1 - i } else { i };
                        let d = out + ht * step as f64;
                        labels.push(tick_label(side, a, d, line, (w, ht), 0.0));
                    }
                    max_h = max_h.max(ht * n as f64);
                    let end = side.at(a, out + ht * n as f64).y;
                    if end > self.page.1 {
                        self.extent.1 =
                            self.extent.1.max((end + 2.0).ceil().min(2.0 * self.page.1));
                    }
                    continue;
                }
                let (mut bw, mut bh) = turned_box(w, ht, axis.label_rotation);
                let one = tick_label(side, a, out, runs.clone(), (bw, bh), axis.label_rotation);
                // Origin breaks a long turned label into two lines. When it does so is not
                // read, so only a label that would leave the page is broken.
                let halves = match (&one, runs.as_slice()) {
                    (Item::Text { at, .. }, _)
                        if axis.label_rotation % 90.0 != 0.0
                            && !(bw / 2.0 - ht..=self.page.0 - bw / 2.0 + ht).contains(&at.x)
                                | !(bh / 2.0 - ht..=self.page.1 - bh / 2.0 + ht)
                                    .contains(&at.y) =>
                    {
                        two_lines(&runs)
                    }
                    _ => None,
                };
                let broken = halves.is_some();
                if let Some(halves) = halves {
                    let w = halves
                        .iter()
                        .map(|r| runs_width(self.metrics, r))
                        .fold(0.0, f64::max);
                    (bw, bh) = turned_box(w, 2.0 * ht, axis.label_rotation);
                    let (sin, cos) = axis.label_rotation.to_radians().sin_cos();
                    for (line, below) in halves.into_iter().zip([-0.5, 0.5]) {
                        let mut item =
                            tick_label(side, a, out, line, (bw, bh), axis.label_rotation);
                        if let Item::Text { at, .. } = &mut item {
                            at.x += below * ht * sin;
                            at.y += below * ht * cos;
                        }
                        labels.push(item);
                    }
                } else {
                    labels.push(one);
                }
                max_w = max_w.max(bw);
                max_h = max_h.max(bh);
                // A broken or turned label of several words that still hangs over the bottom or
                // right edge grows the page, as a legend does. A single word is cut there, as Origin's previews
                // cut it (`22937353__AchE_docking` Graph33, "Donepezil").
                let turned = axis.label_rotation % 90.0 != 0.0;
                if (broken || turned && two_lines(&runs).is_some())
                    && let Item::Text { at, .. } =
                        tick_label(side, a, out, Vec::new(), (bw, bh), axis.label_rotation)
                {
                    let grown = |have: f64, end: f64, page: f64| {
                        have.max((end + 2.0).ceil().min(2.0 * page))
                    };
                    if at.y + bh / 2.0 > self.page.1 {
                        self.extent.1 = grown(self.extent.1, at.y + bh / 2.0, self.page.1);
                    }
                    if at.x + bw / 2.0 > self.page.0 {
                        self.extent.0 = grown(self.extent.0, at.x + bw / 2.0, self.page.0);
                    }
                }
            }
        }
        self.items.push(Item::Path {
            commands: cmds,
            stroke: Some(stroke(color(axis.color), axis_width(axis))),
            fill: None,
        });
        self.items.extend(labels);
        if let Some(outer) = &outer
            && let Some(set) = sets.first()
            && let Some(s) = map.segs.first()
        {
            // The outer names stand where a category axis would put them.
            let outer = &self.category_ticks(axis, outer, s);
            let inner = out_len + LABEL_GAP + max_h;
            let table = tick_table::Table {
                side,
                set,
                map,
                outer,
                inner,
                size: outer_size,
            };
            let reach = self.tick_table(axis, &table);
            max_h = reach - out_len - LABEL_GAP;
        }
        if self.y_clamped && !side.horizontal && !side.far {
            self.y_labels_at = Some(side.at(0.0, out_len + LABEL_GAP + max_w).x);
        }
        if !axis.title.is_empty() {
            let context = format!("layer {li} {name} axis title");
            let runs = self.rich(
                &axis.title,
                &Style::new(
                    if axis.title_size > 0.0 {
                        axis.title_size
                    } else {
                        TITLE_SIZE
                    },
                    family(axis.title_font),
                    color(axis.title_color),
                ),
                &context,
            );
            let extent = if side.horizontal { max_h } else { max_w };
            // Distance from the frame edge to the title's near edge: the file's (the title can
            // be dragged), else beside the tick labels. A stored distance that would put the
            // title over the tick labels yields to the labels unless that leaves the page.
            let beside_labels = side.shift + out_len + LABEL_GAP + extent + TITLE_GAP;
            let thickness = runs_height(self.metrics, &runs);
            let on_page = |d: f64| {
                let far = side.at(0.0, d - side.shift + thickness);
                far.x >= 0.0 && far.y >= 0.0 && far.x <= self.page.0 && far.y <= self.page.1
            };
            let distance = match axis.title_offset.filter(|d| d.is_finite()) {
                Some(d) if extent > 0.0 && d < beside_labels && on_page(beside_labels) => {
                    beside_labels
                }
                // Under a tick label table there is no room between the frame and the labels:
                // the title goes below the table and the page grows with it.
                Some(d) if outer.is_some() && d < beside_labels => {
                    let end = side.at(0.0, beside_labels - side.shift + thickness).y;
                    self.extent.1 = self.extent.1.max((end + 2.0).ceil().min(2.0 * self.page.1));
                    beside_labels
                }
                Some(d) => d,
                None => beside_labels,
            };
            let off = distance - side.shift;
            // A title wider than the page, centred where it is, is cut with an ellipsis.
            let mut runs = runs;
            {
                let c = side.at(map.length / 2.0, off);
                let (at, page) = if side.horizontal {
                    (c.x, self.page.0)
                } else {
                    (c.y, self.page.1)
                };
                if at.is_finite() && page.is_finite() {
                    let room = 2.0 * at.min(page - at) - 4.0;
                    fit_runs(self.metrics, &mut runs, room.max(0.0));
                }
            }
            // Titles face away from the frame: below the bottom axis, above the top one, and
            // read upwards beside the left and right ones.
            let item = Item::Text {
                at: side.at(map.length / 2.0, off),
                runs,
                h: HAlign::Center,
                v: if side.far {
                    VAlign::Bottom
                } else {
                    VAlign::Top
                },
                rotation: 0.0,
            };
            let item = if side.horizontal {
                item
            } else {
                match item {
                    Item::Text { at, runs, h, .. } => Item::Text {
                        at,
                        runs,
                        h,
                        v: if side.far {
                            VAlign::Top
                        } else {
                            VAlign::Bottom
                        },
                        rotation: 90.0,
                    },
                    other => other,
                }
            };
            self.items.push(item);
        }
        if let Some(ol) = &axis.opposite_labels
            && axis.opposite.shown
        {
            let mut at = Vec::new();
            for (si, s) in map.segs.iter().enumerate() {
                for (ti, t) in sets[si].majors.iter().enumerate() {
                    if !shown.contains(&(si, ti)) {
                        continue;
                    }
                    if let (Some(a), Some(v)) = (
                        s.along(map.scale, t.value),
                        m::formula::eval(&ol.formula, t.value),
                    ) {
                        at.push((a, v));
                    }
                }
            }
            self.opposite_labels(li, name, axis, ol, opposite, map.length, &at);
        }
        Ok(far)
    }

    /// The tick labels of an axis's opposite side, `at` (position along the axis, value of the
    /// formula), and the title there. Values are written with at most five significant digits,
    /// as Origin writes them: `(10^7)/x` at 425 to 525 nm is "23529 22222 21053 20000 19048" in
    /// `18667820__HBC-Naph-Anth_repository` Graph44.
    #[allow(clippy::too_many_arguments)]
    fn opposite_labels(
        &mut self,
        li: usize,
        name: &str,
        axis: &m::Axis,
        ol: &m::OppositeLabels,
        side: &Side,
        length: f64,
        at: &[(f64, f64)],
    ) {
        let out_len = if matches!(axis.opposite.major, m::TickDir::Out | m::TickDir::Both) {
            tick_lengths(axis).0
        } else {
            0.0
        };
        let values: Vec<f64> = at.iter().map(|&(_, v)| five_significant(v)).collect();
        let texts = ticks::auto_labels(&values);
        let size = label_size(axis);
        let c = color(axis.label_color);
        let (mut max_w, mut max_h) = (0.0_f64, 0.0_f64);
        for (&(a, _), label) in at.iter().zip(&texts) {
            let mut label = label.clone();
            if axis.format.decimal_comma {
                label.text = label.text.replace('.', ",");
            }
            let runs = in_family(label.to_runs(size, c), axis.label_font);
            let (bw, bh) = turned_box(
                runs_width(self.metrics, &runs),
                runs_height(self.metrics, &runs),
                axis.label_rotation,
            );
            max_w = max_w.max(bw);
            max_h = max_h.max(bh);
            self.items.push(tick_label(
                side,
                a,
                out_len + LABEL_GAP,
                runs,
                (bw, bh),
                axis.label_rotation,
            ));
        }
        if ol.title.is_empty() {
            return;
        }
        let context = format!("layer {li} {name} axis opposite title");
        let runs = self.rich(
            &ol.title,
            &Style::new(
                if axis.title_size > 0.0 {
                    axis.title_size
                } else {
                    TITLE_SIZE
                },
                family(axis.title_font),
                color(axis.title_color),
            ),
            &context,
        );
        let extent = if side.horizontal { max_h } else { max_w };
        let off = out_len + LABEL_GAP + extent + TITLE_GAP;
        // Facing away from the frame, as the titles of the axis's own side.
        let (v, rotation) = match (side.horizontal, side.far) {
            (true, true) => (VAlign::Bottom, 0.0),
            (true, false) => (VAlign::Top, 0.0),
            (false, true) => (VAlign::Top, 90.0),
            (false, false) => (VAlign::Bottom, 90.0),
        };
        self.items.push(Item::Text {
            at: side.at(length / 2.0, off),
            runs,
            h: HAlign::Center,
            v,
            rotation,
        });
    }

    /// Ticks for one segment, thinned until the labels do not touch (automatic steps only).
    /// With a factor, ticks are chosen and labelled in `value / factor` and placed at their
    /// data value. A stored step that would give too many ticks for the range is dropped for an
    /// automatic one, as Origin still draws such an axis: the second value is then the stored
    /// step and the tick count it would have given.
    fn pick_ticks(
        &self,
        axis: &m::Axis,
        major_step: Option<f64>,
        minor_count: u32,
        scale: m::Scale,
        s: &Seg,
        horizontal: bool,
    ) -> Result<(TickSet, Option<(f64, f64)>), PlotError> {
        if let Some(c) = &axis.categories {
            return Ok((self.category_ticks(axis, c, s), None));
        }
        let f = axis.factor.filter(|f| f.is_finite() && *f != 0.0);
        let k = f.unwrap_or(1.0);
        let len = (s.a1 - s.a0).abs();
        let mut target = ((len / 60.0).round() as usize).clamp(2, 10);
        let mut step = major_step;
        let mut dropped = None;
        // A date axis with a stored step is ticked from its start, not from multiples of the
        // step: `23487298__FA_AA_FIRST_SECOND.opju` TRHsummer runs from 2460096 (2023-06-01)
        // in steps of 7 days, and Origin labels 6/1, 6/8, 6/15.
        let date = matches!(
            axis.format.notation,
            m::Notation::DateYearMonthDay | m::Notation::DateMonthDay
        );
        let lo = s.d0.min(s.d1);
        // A date axis without a stored step is ticked in calendar units (`ticks::date_step`).
        let date_auto = date && major_step.is_none() && f.is_none() && !is_log(scale);
        loop {
            let shift = if date && step.is_some() && f.is_none() && lo.is_finite() {
                lo
            } else {
                0.0
            };
            let step_now = if date_auto {
                Some(ticks::date_step((s.d1 - s.d0).abs(), target))
            } else {
                step
            };
            let tried = ticks::ticks(
                scale,
                (s.d0 - shift) / k,
                (s.d1 - shift) / k,
                step_now.map(|st| st / k.abs()),
                minor_count,
                target,
            )
            .map(|mut set| {
                for t in &mut set.majors {
                    t.value += shift;
                }
                for v in &mut set.minors {
                    *v += shift;
                }
                set
            });
            let mut set = match (tried, step) {
                (Err(PlotError::TooManyTicks { count }), Some(st)) => {
                    dropped = Some((st, count));
                    step = None;
                    continue;
                }
                (r, _) => r?,
            };
            if f.is_some() {
                for t in &mut set.majors {
                    t.value *= k;
                }
                for v in &mut set.minors {
                    *v *= k;
                }
            }
            ticks::format_labels(&mut set.majors, k, &axis.format, is_log(scale));
            if let Some(f) = &axis.label_formula {
                let mut shown = set.majors.clone();
                for t in &mut shown {
                    t.value = m::formula::eval(f, t.value).unwrap_or(f64::NAN) / k;
                }
                shown.retain(|t| t.value.is_finite());
                if shown.len() == set.majors.len() {
                    if axis.format.decimals.is_none() {
                        four_digits(&mut shown);
                    }
                    // The automatic format only rewrites labels that are there.
                    let values: Vec<f64> = shown.iter().map(|t| t.value).collect();
                    for (t, l) in shown.iter_mut().zip(ticks::auto_labels(&values)) {
                        t.label = l;
                    }
                    ticks::format_labels(&mut shown, 1.0, &axis.format, false);
                    for (t, s) in set.majors.iter_mut().zip(shown) {
                        t.label = s.label;
                    }
                }
            }
            // A stored step is a linear increment: it does not fix where a log axis is ticked
            // (16144462 Fig-7 (i) stores 2e7 on a log axis), so only linear axes keep it as is.
            let fixed = step.is_some() && !is_log(scale);
            if fixed || target <= 2 || !self.labels_collide(&set, scale, s, horizontal, axis) {
                return Ok((set, dropped));
            }
            target -= 1;
        }
    }

    /// Ticks of a categorical axis: one at every whole number `k` of the segment (every
    /// `major_step`-th when the file stores a whole step), labelled with name `k`; no minor
    /// ticks. A position past the last name has a tick and no label.
    fn category_ticks(&self, axis: &m::Axis, c: &m::Categories, s: &Seg) -> TickSet {
        let (lo, hi) = (s.d0.min(s.d1), s.d0.max(s.d1));
        let names: Vec<String> = match c {
            m::Categories::Names(n) => n.clone(),
            // Resolved to names when the layer was begun.
            m::Categories::Cells | m::Categories::BoxTable => Vec::new(),
            m::Categories::Column(r) | m::Categories::Table { inner: r, .. } => {
                let mut names = self.data.texts(r).unwrap_or_default();
                let mut row = 0;
                names.retain(|_| {
                    row += 1;
                    self.blank_rows.binary_search(&(row - 1)).is_err()
                });
                names
            }
            m::Categories::AtValues { at, labels } => {
                let at = self.data.values(at).unwrap_or_default();
                let names = self.data.texts(labels).unwrap_or_default();
                let tol = (hi - lo) * 1e-9;
                let mut majors: Vec<Tick> = at
                    .iter()
                    .zip(names)
                    .filter(|(v, _)| v.is_finite() && !m::is_missing(**v))
                    .filter(|(v, _)| **v >= lo - tol && **v <= hi + tol)
                    .take(MAX_CATEGORY_TICKS)
                    .map(|(v, text)| Tick {
                        value: *v,
                        label: TickLabel {
                            text,
                            exponent: None,
                        },
                    })
                    .collect();
                majors.sort_by(|a, b| a.value.total_cmp(&b.value));
                return TickSet {
                    majors,
                    minors: Vec::new(),
                };
            }
        };
        let step = axis
            .major_step
            .filter(|st| st.is_finite() && *st >= 1.0 && st.fract() == 0.0)
            .unwrap_or(1.0);
        let mut majors = Vec::new();
        // Whole numbers only: a range wider than the names (plus a margin) is not ticked past
        // them, so a crafted range cannot ask for millions of ticks.
        let first = lo.ceil().max(1.0);
        let last = hi
            .floor()
            .min(names.len() as f64 + 1.0)
            .min(first + (MAX_CATEGORY_TICKS as f64 - 1.0) * step);
        let mut k = first;
        while k <= last {
            let label = names.get(k as usize - 1).cloned().unwrap_or_default();
            majors.push(Tick {
                value: k,
                label: TickLabel {
                    text: label,
                    exponent: None,
                },
            });
            k += step;
        }
        TickSet {
            majors,
            minors: Vec::new(),
        }
    }

    /// Indices of the major ticks whose labels are drawn: from the axis start on, a label that
    /// would touch the one before it is left out (its tick stays). Labels are never drawn over
    /// each other, whatever steps the file stores.
    fn non_overlapping(
        &self,
        sets: &[TickSet],
        map: &AxisMap,
        horizontal: bool,
        axis: &m::Axis,
    ) -> Vec<(usize, usize)> {
        let mut boxes: Vec<(usize, usize, f64, f64)> = Vec::new();
        // The gap Origin keeps between two labels along a horizontal axis.
        let margin = if horizontal {
            (0.3 * label_size(axis)).max(4.0)
        } else {
            0.0
        };
        for (si, (set, s)) in sets.iter().zip(&map.segs).enumerate() {
            let mut seg: Vec<(usize, f64, f64)> = Vec::new();
            for (i, t) in set.majors.iter().enumerate() {
                let Some(a) = s.along(map.scale, t.value) else {
                    continue;
                };
                let runs = label_runs(axis, &t.label, label_size(axis));
                let along = label_along(self.metrics, &runs, axis.label_rotation, horizontal);
                let extent = along + margin;
                seg.push((i, a, extent));
            }
            // A segment whose labels would touch shows every n-th one, the smallest n that
            // clears them all (2800, 3000, 3200 for a step of 100 that is too tight), counted
            // from the segment's first tick. Log and categorical axes keep the greedy pass below.
            let clear = |n: usize| {
                let kept: Vec<&(usize, f64, f64)> = seg.iter().step_by(n).collect();
                kept.windows(2)
                    .all(|w| (w[1].1 - w[0].1).abs() >= (w[0].2 + w[1].2) / 2.0)
            };
            let regular = map.scale == m::Scale::Linear && axis.categories.is_none();
            let n = if regular {
                let n = (1..=seg.len().max(1)).find(|&n| clear(n)).unwrap_or(1);
                round_stride(set, n, &clear)
            } else {
                1
            };
            for &(i, a, extent) in seg.iter().step_by(n) {
                boxes.push((si, i, a, extent));
            }
        }
        boxes.sort_by(|a, b| a.2.total_cmp(&b.2));
        let mut kept = Vec::new();
        let mut last: Option<(f64, f64)> = None;
        for (si, i, a, extent) in boxes {
            if last.is_none_or(|(pa, pe)| a - pa >= (pe + extent) / 2.0) {
                kept.push((si, i));
                last = Some((a, extent));
            }
        }
        kept
    }

    /// The width a level name of a categorical axis may take when the names would touch as
    /// they are and every one of them fits it once wrapped; `None` otherwise.
    fn wrap_room(&self, sets: &[TickSet], map: &AxisMap, axis: &m::Axis) -> Option<f64> {
        let size = label_size(axis);
        let mut ticks: Vec<(f64, Vec<TextRun>)> = Vec::new();
        for (set, s) in sets.iter().zip(&map.segs) {
            for t in &set.majors {
                if let Some(a) = s.along(map.scale, t.value) {
                    ticks.push((a, label_runs(axis, &t.label, size)));
                }
            }
        }
        ticks.sort_by(|a, b| a.0.total_cmp(&b.0));
        let pitch = ticks.windows(2).map(|w| w[1].0 - w[0].0);
        let room = pitch.fold(f64::INFINITY, f64::min) - 2.0;
        let touch = ticks.windows(2).any(|w| {
            let widths = runs_width(self.metrics, &w[0].1) + runs_width(self.metrics, &w[1].1);
            w[1].0 - w[0].0 < widths / 2.0
        });
        let fits = |runs: &[TextRun]| category::wrap(self.metrics, runs, room).is_some();
        (touch && room.is_finite() && ticks.iter().all(|(_, r)| fits(r))).then_some(room)
    }

    fn labels_collide(
        &self,
        set: &TickSet,
        scale: m::Scale,
        s: &Seg,
        horizontal: bool,
        axis: &m::Axis,
    ) -> bool {
        let mut boxes: Vec<(f64, f64)> = set
            .majors
            .iter()
            .filter_map(|t| {
                let a = s.along(scale, t.value)?;
                let runs = label_runs(axis, &t.label, label_size(axis));
                let extent = label_along(self.metrics, &runs, axis.label_rotation, horizontal)
                    + if horizontal { 6.0 } else { 2.0 };
                Some((a, extent))
            })
            .collect();
        boxes.sort_by(|a, b| a.0.total_cmp(&b.0));
        boxes
            .windows(2)
            .any(|w| w[1].0 - w[0].0 < (w[0].1 + w[1].1) / 2.0)
    }
}

/// Whether evenly stepped labels miss the multiples of their step (-1.123, -0.623, ...).
fn off_grid(set: &TickSet) -> bool {
    let value = |t: &Tick| {
        let text = t.label.text.replace('\u{2212}', "-").replace(',', ".");
        text.parse::<f64>().ok()
    };
    let mut values = set.majors.iter().map(value);
    let (Some(Some(a)), Some(Some(b)), Some(Some(c))) =
        (values.next(), values.next(), values.next())
    else {
        return false;
    };
    let step = b - a;
    let even = step != 0.0 && ((c - b) - step).abs() < step.abs() * 0.05;
    even && ((a / step) - (a / step).round()).abs() > 0.05
}

/// A step of round numbers (0.005) thinned to every `n`-th label stays round: where the
/// labels would step by an odd amount (0.07) and a stride under twice `n` gives a round one
/// (0.1), that one.
fn round_stride(set: &TickSet, n: usize, clear: &dyn Fn(usize) -> bool) -> usize {
    let round = |v: f64| {
        let lead = v / 10f64.powf(v.log10().floor());
        [1.0, 2.0, 2.5, 5.0, 10.0]
            .iter()
            .any(|r| (lead - r).abs() < 1e-6)
    };
    let step = match set.majors.as_slice() {
        [a, b, ..] => (b.value - a.value).abs(),
        _ => return n,
    };
    if n < 2 || !round(step) || round(step * n as f64) {
        return n;
    }
    (n + 1..2 * n)
        .find(|&k| round(step * k as f64) && clear(k))
        .unwrap_or(n)
}

/// A tick mark of length `len` at `a` along `side`, pointing as `dir` says.
fn tick(cmds: &mut Vec<PathCommand>, side: &Side, a: f64, dir: m::TickDir, len: f64) {
    let (from, to) = match dir {
        m::TickDir::Out => (0.0, len),
        m::TickDir::In => (-len, 0.0),
        m::TickDir::Both => (-len, len),
        m::TickDir::None => return,
    };
    cmds.extend(line(side.at(a, from), side.at(a, to)));
}

/// The width and height of a `w` by `h` text turned by `degrees`.
/// The runs broken at the space nearest the middle of their text, `None` for a single word.
fn two_lines(runs: &[TextRun]) -> Option<[Vec<TextRun>; 2]> {
    let text: String = runs.iter().map(|r| r.text.as_str()).collect();
    let at = text
        .match_indices(' ')
        .map(|(i, _)| i)
        .min_by_key(|i| i.abs_diff(text.len() / 2))?;
    let mut halves = [Vec::new(), Vec::new()];
    let mut start = 0;
    for run in runs {
        let end = start + run.text.len();
        let parts = [(start, at.min(end)), ((at + 1).max(start), end)];
        for (half, (from, to)) in halves.iter_mut().zip(parts) {
            if from < to {
                half.push(TextRun {
                    text: run.text[from - start..to - start].to_string(),
                    ..run.clone()
                });
            }
        }
        start = end;
    }
    Some(halves)
}

fn turned_box(w: f64, h: f64, degrees: f64) -> (f64, f64) {
    let (s, c) = degrees.to_radians().sin_cos();
    (w * c.abs() + h * s.abs(), w * s.abs() + h * c.abs())
}

/// The room a turned tick label takes along its axis. Turned labels run beside each other, so
/// they need less than their box.
fn label_along(metrics: &dyn TextMetrics, runs: &[TextRun], degrees: f64, horizontal: bool) -> f64 {
    let (w, h) = (runs_width(metrics, runs), runs_height(metrics, runs));
    let (s, c) = degrees.to_radians().sin_cos();
    let (bw, bh) = turned_box(w, h, degrees);
    let (boxed, across) = if horizontal { (bw, s) } else { (bh, c) };
    if across.abs() > 1e-6 {
        boxed.min(h / across.abs())
    } else {
        boxed
    }
}

/// One tick label `out` points from the axis at `a`. A turned one is centred under its tick,
/// its box touching the gap.
fn tick_label(
    side: &Side,
    a: f64,
    out: f64,
    runs: Vec<TextRun>,
    (bw, bh): (f64, f64),
    degrees: f64,
) -> Item {
    if degrees == 0.0 {
        let (h, v) = side.label_align();
        return Item::Text {
            at: side.at(a, out),
            runs,
            h,
            v,
            rotation: 0.0,
        };
    }
    let away = if matches!(side.label_align().0, HAlign::Center) {
        bh
    } else {
        bw
    };
    Item::Text {
        at: side.at(a, out + away / 2.0),
        runs,
        h: HAlign::Center,
        v: VAlign::Middle,
        rotation: degrees,
    }
}

/// Stands for `\l(n)` in a legend line while its text is parsed (a private-use character).
const SAMPLE_MARK: char = '\u{E000}';

/// A legend sample Origin describes in place instead of naming a plot: `\l(O LineStyle:Dash,
/// Style:L, LineColor:19)` or `\l(O Shape:Circle, Interior:Solid, Style:S, Fill:18,
/// EdgeColor:2, Size:12.0, EdgeWidth:30.0)` (39 in the corpus). `Style` is `L` (line), `S`
/// (symbol) or `LS`; colours are Origin's indices counted from 1, like `\c<n>`, or `#RRGGBB`.
/// `18667820__HBC-Naph-Anth_repository.opju` Graph5 `LineColor:1` is the black line of the
/// thumbnail, `20729971__4-RA-AF correlation.opju` TS2jiti `EdgeColor:2` a red dot, and
/// `20328786__DATASET SOLMAT.opju` Graph16 `#FDC1C1` a pink dashed line.
fn object_sample(body: &str) -> Option<m::Plot> {
    let rest = body.trim().strip_prefix("O ")?;
    let mut style = m::PlotStyle::default();
    let mut kind = None;
    let mut hollow = false;
    let colour = |v: &str| -> Option<m::Rgba> {
        if let Some(hex) = v.strip_prefix('#') {
            let n = u32::from_str_radix(hex, 16)
                .ok()
                .filter(|_| hex.len() == 6)?;
            let [_, r, g, b] = n.to_be_bytes();
            Some(m::Rgba(r, g, b, 255))
        } else {
            let i = v.parse::<u8>().ok()?.checked_sub(1)?;
            m::indexed_color(i)
        }
    };
    let number = |v: &str, max: f64| v.parse::<f64>().ok().filter(|w| (0.0..=max).contains(w));
    for part in rest.split(',') {
        let (key, value) = part.split_once(':')?;
        let value = value.trim();
        match key.trim() {
            "Style" => {
                kind = Some(match value {
                    "L" => m::PlotKind::Line,
                    "S" => m::PlotKind::Scatter,
                    "LS" | "SL" => m::PlotKind::LineSymbol,
                    _ => return None,
                })
            }
            "LineStyle" => {
                style.dash = match value {
                    "Solid" => vec![],
                    "Dash" => vec![4.0, 2.0],
                    "Dot" => vec![1.0, 2.0],
                    "DashDot" => vec![4.0, 2.0, 1.0, 2.0],
                    "ShortDash" => vec![2.0, 1.0],
                    _ => vec![],
                }
            }
            "LineColor" => style.color = colour(value)?,
            "EdgeColor" => {
                let c = colour(value)?;
                style.color = c;
                style.symbol_color = Some(c);
            }
            "LineWidth" => style.line_width = number(value, 50.0)?,
            "Size" => style.symbol_size = number(value, 100.0)?,
            "Interior" => hollow = value != "Solid",
            "Shape" => {
                style.symbol = match value {
                    "Square" => m::Symbol::Square,
                    "Circle" => m::Symbol::Circle,
                    "Up" | "TriangleUp" => m::Symbol::TriangleUp,
                    "Down" | "TriangleDown" => m::Symbol::TriangleDown,
                    "Diamond" => m::Symbol::Diamond,
                    _ => m::Symbol::Square,
                }
            }
            _ => {}
        }
    }
    style.symbol_hollow = hollow;
    if kind == Some(m::PlotKind::Line) {
        style.symbol = m::Symbol::None;
    }
    Some(m::Plot {
        kind: kind?,
        style,
        ..m::Plot::default()
    })
}

/// Appends `text` with the style of `run` to the last segment of a legend row.
fn push_run(row: &mut [(Option<Sample>, Vec<TextRun>)], run: &TextRun, text: &str) {
    if let Some((_, r)) = row.last_mut() {
        r.push(TextRun {
            text: text.to_string(),
            ..run.clone()
        });
    }
}

fn is_log(scale: m::Scale) -> bool {
    matches!(scale, m::Scale::Log10 | m::Scale::Ln | m::Scale::Log2)
}

/// A tick label as text runs: names of a categorical axis are Origin rich text
/// (`1Pd/Al\-(2)O\-(3)`), numbers are plain.
fn label_runs(axis: &m::Axis, label: &TickLabel, size: f64) -> Vec<TextRun> {
    let c = color(axis.label_color);
    if axis.categories.is_some() {
        richtext::parse(&label.text, &Style::new(size, family(axis.label_font), c)).runs
    } else {
        in_family(label.to_runs(size, c), axis.label_font)
    }
}

/// The family a file's font is drawn in: Times New Roman as the serif family, Arial and the
/// default font as the sans one.
fn family(font: Option<m::Font>) -> FontFamily {
    match font {
        Some(m::Font::TimesNewRoman) => FontFamily::Serif,
        Some(m::Font::Arial) | None => FontFamily::Sans,
    }
}

/// `runs` of a tick label in the axis's font.
fn in_family(mut runs: Vec<TextRun>, font: Option<m::Font>) -> Vec<TextRun> {
    for r in &mut runs {
        r.family = family(font);
    }
    runs
}

/// `v` rounded to five significant digits.
fn five_significant(v: f64) -> f64 {
    format!("{v:.4e}").parse().unwrap_or(v)
}

/// Dash lengths of Origin's line style `code` for grid lines `width` points wide (the plot lines'
/// patterns, in line widths).
fn grid_dash(code: u8, width: f64) -> Vec<f64> {
    let unit = if width > 0.0 { width.max(0.5) } else { 1.0 };
    let pattern: &[f64] = match code {
        1 => &[4.0, 2.0],
        2 => &[1.0, 2.0],
        3 => &[4.0, 2.0, 1.0, 2.0],
        4 => &[4.0, 2.0, 1.0, 2.0, 1.0, 2.0],
        5 => &[2.0, 1.0],
        6 => &[1.0, 1.0],
        7 => &[2.0, 1.0, 1.0, 1.0],
        _ => &[],
    };
    pattern.iter().map(|d| d * unit).collect()
}

/// Major and minor tick length of an axis in points: the file's length (Origin's unit, 8 drawn
/// as the 5 pt the drawing always had) or the defaults; minor ticks are 0.6 of the major ones.
fn tick_lengths(axis: &m::Axis) -> (f64, f64) {
    if axis.tick_length > 0.0 && axis.tick_length.is_finite() {
        let major = (axis.tick_length * MAJOR_LEN / 8.0).min(50.0);
        (major, major * MINOR_LEN / MAJOR_LEN)
    } else {
        (MAJOR_LEN, MINOR_LEN)
    }
}

/// Tick label font size of an axis: from the file, else the default.
fn label_size(axis: &m::Axis) -> f64 {
    if axis.label_size > 0.0 && axis.label_size.is_finite() {
        axis.label_size
    } else {
        LABEL_SIZE
    }
}

/// A label's start point on the page from its frame-relative position.
/// A line that holds only Origin's `\sep:N` (spacing between legend lines, in percent; the
/// lines of `22106814__All_Data_and_Graphs.opju` Graph24's legend are separated by
/// `\sep:-20` lines). It is no line of its own.
fn spacing_only(line: &str) -> bool {
    line.trim()
        .strip_prefix("\\sep:")
        .map(|r| r.strip_prefix(['-', '+']).unwrap_or(r))
        .is_some_and(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()))
}

/// An ellipse around `(cx, cy)` with the half axes `rx` and `ry`, as four cubic Beziers.
fn ellipse_commands(cx: f64, cy: f64, rx: f64, ry: f64) -> Vec<PathCommand> {
    let (kx, ky) = (KAPPA * rx, KAPPA * ry);
    vec![
        PathCommand::MoveTo(pt(cx + rx, cy)),
        PathCommand::CubicTo(pt(cx + rx, cy + ky), pt(cx + kx, cy + ry), pt(cx, cy + ry)),
        PathCommand::CubicTo(pt(cx - kx, cy + ry), pt(cx - rx, cy + ky), pt(cx - rx, cy)),
        PathCommand::CubicTo(pt(cx - rx, cy - ky), pt(cx - kx, cy - ry), pt(cx, cy - ry)),
        PathCommand::CubicTo(pt(cx + kx, cy - ry), pt(cx + rx, cy - ky), pt(cx + rx, cy)),
        PathCommand::Close,
    ]
}

/// Where a line ending at `tip` (coming from `from`) stops so that a filled head covers its
/// end: at the base of the head, but never past `from`.
fn trim_for_head(from: Point, tip: Point, head: m::ArrowHead) -> Point {
    let length = match head {
        m::ArrowHead::Filled { length, .. } => length,
        m::ArrowHead::Chevron { length, .. } => length * NOTCH,
        _ => return tip,
    };
    let (dx, dy) = (tip.x - from.x, tip.y - from.y);
    let d = dx.hypot(dy);
    if d <= 0.0 || !length.is_finite() || length <= 0.0 {
        return tip;
    }
    let k = (length / d).min(1.0);
    pt(tip.x - dx * k, tip.y - dy * k)
}

/// How far from the tip a chevron head's notch lies, as a part of its length. Origin's own
/// figure is not stored.
const NOTCH: f64 = 0.5;

/// Draws the head of a line at `tip`, the line coming from `from`.
fn arrow_head(
    items: &mut Vec<Item>,
    tip: Point,
    from: Point,
    head: m::ArrowHead,
    c: Color,
    w: f64,
) {
    let (dx, dy) = (tip.x - from.x, tip.y - from.y);
    let d = dx.hypot(dy);
    if d <= 0.0 {
        return;
    }
    // Unit vectors along the line (towards the tip) and across it.
    let (ux, uy) = (dx / d, dy / d);
    let (nx, ny) = (-uy, ux);
    let wing = |length: f64, half: f64, side: f64| {
        pt(
            tip.x - ux * length + nx * half * side,
            tip.y - uy * length + ny * half * side,
        )
    };
    match head {
        m::ArrowHead::None => {}
        m::ArrowHead::Filled { width, length } => items.push(Item::Path {
            commands: vec![
                PathCommand::MoveTo(tip),
                PathCommand::LineTo(wing(length, width / 2.0, 1.0)),
                PathCommand::LineTo(wing(length, width / 2.0, -1.0)),
                PathCommand::Close,
            ],
            stroke: None,
            fill: Some(c),
        }),
        m::ArrowHead::Chevron { width, length } => items.push(Item::Path {
            commands: vec![
                PathCommand::MoveTo(tip),
                PathCommand::LineTo(wing(length, width / 2.0, 1.0)),
                PathCommand::LineTo(wing(length * NOTCH, 0.0, 1.0)),
                PathCommand::LineTo(wing(length, width / 2.0, -1.0)),
                PathCommand::Close,
            ],
            stroke: None,
            fill: Some(c),
        }),
        m::ArrowHead::Open { width, length } => items.push(Item::Path {
            commands: vec![
                PathCommand::MoveTo(wing(length, width / 2.0, 1.0)),
                PathCommand::LineTo(tip),
                PathCommand::LineTo(wing(length, width / 2.0, -1.0)),
            ],
            stroke: Some(stroke(c, w)),
            fill: None,
        }),
        m::ArrowHead::Bar { width } => items.push(Item::Path {
            commands: line(wing(0.0, width / 2.0, 1.0), wing(0.0, width / 2.0, -1.0)).to_vec(),
            stroke: Some(stroke(c, w)),
            fill: None,
        }),
    }
}

fn frame_point(frame: &Frame, t: &m::TextLabel) -> Option<Point> {
    let p = pt(frame.x + t.x * frame.w, frame.y + t.y * frame.h);
    (p.x.is_finite() && p.y.is_finite()).then_some(p)
}

/// One side of the frame an axis is drawn on. Bottom and left are the near sides, top and right
/// the far ones; every axis runs from the frame's left or bottom edge.
struct Side {
    horizontal: bool,
    far: bool,
    origin: Point,
    /// Points the axis is moved outward from the frame edge.
    shift: f64,
}

impl Side {
    fn bottom(f: &Frame) -> Side {
        Side {
            horizontal: true,
            far: false,
            origin: pt(f.x, f.y + f.h),
            shift: 0.0,
        }
    }

    fn top(f: &Frame) -> Side {
        Side {
            horizontal: true,
            far: true,
            origin: pt(f.x, f.y),
            shift: 0.0,
        }
    }

    fn left(f: &Frame) -> Side {
        Side {
            horizontal: false,
            far: false,
            origin: pt(f.x, f.y + f.h),
            shift: 0.0,
        }
    }

    fn right(f: &Frame) -> Side {
        Side {
            horizontal: false,
            far: true,
            origin: pt(f.x + f.w, f.y + f.h),
            shift: 0.0,
        }
    }

    /// The side across the frame from this one, on the frame.
    fn opposite(&self, f: &Frame) -> Side {
        match (self.horizontal, self.far) {
            (true, false) => Side::top(f),
            (true, true) => Side::bottom(f),
            (false, false) => Side::right(f),
            (false, true) => Side::left(f),
        }
    }

    /// `along` points from the axis start; `off` points outward, away from the frame.
    fn at(&self, along: f64, off: f64) -> Point {
        let off = off + self.shift;
        let out = if self.far { -off } else { off };
        if self.horizontal {
            pt(self.origin.x + along, self.origin.y + out)
        } else {
            pt(self.origin.x - out, self.origin.y - along)
        }
    }

    /// Alignment of tick labels, which sit outside the frame.
    fn label_align(&self) -> (HAlign, VAlign) {
        match (self.horizontal, self.far) {
            (true, false) => (HAlign::Center, VAlign::Top),
            (true, true) => (HAlign::Center, VAlign::Bottom),
            (false, false) => (HAlign::Right, VAlign::Middle),
            (false, true) => (HAlign::Left, VAlign::Middle),
        }
    }
}

#[cfg(test)]
mod symbol_tests {
    use super::*;

    /// Half the width and half the height of a symbol's outline around its centre.
    fn extent(sym: m::Symbol, size: f64) -> (f64, f64) {
        let (mut shapes, mut strokes) = (Vec::new(), Vec::new());
        symbol_commands(sym, pt(0.0, 0.0), size, &mut shapes, &mut strokes);
        let mut e = (0.0_f64, 0.0_f64);
        for c in shapes.iter().chain(&strokes) {
            if let PathCommand::MoveTo(p) | PathCommand::LineTo(p) = c {
                e = (e.0.max(p.x.abs()), e.1.max(p.y.abs()));
            }
        }
        e
    }

    /// Origin's polygons sit in the circle around the square of the same size, radius
    /// size / sqrt 2 (see `symbol_commands`): at size 10 the square reaches 5 to each side,
    /// the diamond 7.07, an upright triangle 7.07 up and 6.12 to the sides.
    #[test]
    fn polygon_symbols_reach_the_circle_around_the_square() {
        let r = 10.0 / std::f64::consts::SQRT_2;
        let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
        assert_eq!(extent(m::Symbol::Square, 10.0), (5.0, 5.0));
        let (w, h) = extent(m::Symbol::Diamond, 10.0);
        assert!(close(w, r) && close(h, r), "{w} {h}");
        let (w, h) = extent(m::Symbol::TriangleUp, 10.0);
        assert!(close(h, r) && close(w, r * 3f64.sqrt() / 2.0), "{w} {h}");
        let (w, _) = extent(m::Symbol::TriangleLeft, 10.0);
        assert!(close(w, r), "{w}");
        let (_, h) = extent(m::Symbol::Pentagon, 10.0);
        assert!(close(h, r), "{h}");
        let (w, _) = extent(m::Symbol::Hexagon, 10.0);
        assert!(close(w, r), "{w}");
    }
}

#[cfg(test)]
mod axis_format_tests {
    use super::{grid_dash, tick_lengths};
    use exodus_model::Axis;

    #[test]
    fn tick_length_scales_the_defaults_and_zero_keeps_them() {
        let a = Axis::default();
        assert_eq!(tick_lengths(&a), (5.0, 3.0));
        let b = Axis {
            tick_length: 16.0,
            ..Axis::default()
        };
        let (major, minor) = tick_lengths(&b);
        assert!((major - 10.0).abs() < 1e-9 && (minor - 6.0).abs() < 1e-9);
    }

    #[test]
    fn grid_styles_dash_by_code() {
        assert!(grid_dash(0, 0.5).is_empty());
        assert_eq!(grid_dash(1, 1.0), [4.0, 2.0]);
        assert_eq!(grid_dash(2, 1.0), [1.0, 2.0]);
    }
}

#[cfg(test)]
mod line_tests {
    #[test]
    fn filled_heads_end_the_line_at_their_base() {
        use super::{arrow_head, pt, trim_for_head};
        use exodus_model::ArrowHead;
        let head = ArrowHead::Filled {
            width: 4.0,
            length: 6.0,
        };
        let end = trim_for_head(pt(0.0, 0.0), pt(10.0, 0.0), head);
        assert!((end.x - 4.0).abs() < 1e-9 && end.y.abs() < 1e-9);
        let mut items = Vec::new();
        arrow_head(
            &mut items,
            pt(10.0, 0.0),
            pt(0.0, 0.0),
            head,
            exodus_scene::Color::BLACK,
            1.0,
        );
        let exodus_scene::Item::Path { commands, fill, .. } = &items[0] else {
            panic!("{items:?}");
        };
        assert!(fill.is_some());
        let ys: Vec<f64> = commands
            .iter()
            .filter_map(|c| match c {
                exodus_scene::PathCommand::LineTo(p) => Some(p.y),
                _ => None,
            })
            .collect();
        assert_eq!(ys, [2.0, -2.0]);
    }

    #[test]
    fn spacing_lines_are_no_lines() {
        assert!(super::spacing_only("\\sep:-20\r"));
        assert!(super::spacing_only("\\sep:70"));
        assert!(!super::spacing_only("\\sep:"));
        assert!(!super::spacing_only("\\l(1) a \\sep:-20"));
    }

    #[test]
    fn minor_values_lie_between_the_major_ones() {
        let got = super::between(&[0.0, 10.0, 20.0], 1, 0.0, 20.0);
        assert_eq!(got, [5.0, 15.0]);
        assert!(super::between(&[5.0], 1, 0.0, 10.0).is_empty());
    }

    #[test]
    fn long_labels_break_at_the_middle_space() {
        use super::{FontFamily, Style, TextRun, color, m, richtext, two_lines};
        let style = Style::new(12.0, FontFamily::Sans, color(m::Rgba(0, 0, 0, 255)));
        let text = |runs: &[TextRun]| -> String { runs.iter().map(|r| r.text.as_str()).collect() };
        let [a, b] = two_lines(&richtext::plain("Classical Gaddum (2-compound)", &style))
            .expect("has spaces");
        assert_eq!(
            (text(&a).as_str(), text(&b).as_str()),
            ("Classical Gaddum", "(2-compound)")
        );
        assert!(two_lines(&richtext::plain("Donepezil", &style)).is_none());
    }

    #[test]
    fn label_arithmetic() {
        assert_eq!(super::arithmetic("$(0.055*1000)").as_deref(), Some("55"));
        assert_eq!(super::arithmetic("$(@D,D0)"), None);
        assert_eq!(super::arithmetic("$(x*2)"), None);
    }
}
