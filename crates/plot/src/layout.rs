//! Layout: the display list for a graph.

use crate::axis::{AxisMap, BREAK_GAP, Seg, transform};
use crate::data::DataSource;
use crate::error::PlotError;
use crate::richtext::{self, Style};
use crate::ticks::{self, TickSet};
use ordinate_model as m;
use ordinate_scene::{
    Color, FontFamily, HAlign, Item, LineCap, LineJoin, PathCommand, Point, Rect, Scene, Shift,
    Stroke, TextMetrics, TextRun, VAlign,
};

const AXIS_WIDTH: f64 = 1.0;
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
const ERROR_CAP: f64 = 3.0;
const KAPPA: f64 = 0.552_284_749_8;

/// A note about something that was kept or skipped, not an error.
#[derive(Clone, Debug, PartialEq)]
pub struct Warning {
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
    if !(graph.width.is_finite()
        && graph.height.is_finite()
        && graph.width > 0.0
        && graph.height > 0.0)
    {
        return Err(PlotError::InvalidGeometry("page size"));
    }
    let mut cx = Ctx {
        data,
        metrics,
        items: Vec::new(),
        warnings: Vec::new(),
        first_plot: None,
    };
    for (i, layer) in graph.layers.iter().enumerate() {
        cx.layer(i, layer)?;
    }
    Ok(Layout {
        scene: Scene {
            width: graph.width,
            height: graph.height,
            background: Some(Color::WHITE),
            items: cx.items,
        },
        warnings: cx.warnings,
    })
}

struct Ctx<'a> {
    data: &'a dyn DataSource,
    metrics: &'a dyn TextMetrics,
    items: Vec<Item>,
    warnings: Vec<Warning>,
    /// X and Y column of the current layer's first plot, for `%(?X)` and `%(?Y)`.
    first_plot: Option<(Option<m::ColumnRef>, m::ColumnRef)>,
}

fn color(c: m::Rgba) -> Color {
    Color {
        r: c.0,
        g: c.1,
        b: c.2,
        a: c.3,
    }
}

fn stroke(color: Color, width: f64) -> Stroke {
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

fn symbol_commands(
    sym: m::Symbol,
    c: Point,
    size: f64,
    filled: &mut Vec<PathCommand>,
    stroked: &mut Vec<PathCommand>,
) {
    let h = size / 2.0;
    let (x, y) = (c.x, c.y);
    match sym {
        m::Symbol::Square => filled.extend(rect_commands(x - h, y - h, size, size)),
        m::Symbol::Circle => {
            let k = KAPPA * h;
            filled.extend([
                PathCommand::MoveTo(pt(x + h, y)),
                PathCommand::CubicTo(pt(x + h, y + k), pt(x + k, y + h), pt(x, y + h)),
                PathCommand::CubicTo(pt(x - k, y + h), pt(x - h, y + k), pt(x - h, y)),
                PathCommand::CubicTo(pt(x - h, y - k), pt(x - k, y - h), pt(x, y - h)),
                PathCommand::CubicTo(pt(x + k, y - h), pt(x + h, y - k), pt(x + h, y)),
                PathCommand::Close,
            ]);
        }
        m::Symbol::TriangleUp => filled.extend([
            PathCommand::MoveTo(pt(x, y - h)),
            PathCommand::LineTo(pt(x + h, y + h)),
            PathCommand::LineTo(pt(x - h, y + h)),
            PathCommand::Close,
        ]),
        m::Symbol::TriangleDown => filled.extend([
            PathCommand::MoveTo(pt(x, y + h)),
            PathCommand::LineTo(pt(x - h, y - h)),
            PathCommand::LineTo(pt(x + h, y - h)),
            PathCommand::Close,
        ]),
        m::Symbol::Diamond => filled.extend([
            PathCommand::MoveTo(pt(x, y - h)),
            PathCommand::LineTo(pt(x + h, y)),
            PathCommand::LineTo(pt(x, y + h)),
            PathCommand::LineTo(pt(x - h, y)),
            PathCommand::Close,
        ]),
        m::Symbol::Plus => {
            stroked.extend(line(pt(x - h, y), pt(x + h, y)));
            stroked.extend(line(pt(x, y - h), pt(x, y + h)));
        }
        m::Symbol::Cross => {
            stroked.extend(line(pt(x - h, y - h), pt(x + h, y + h)));
            stroked.extend(line(pt(x - h, y + h), pt(x + h, y - h)));
        }
        m::Symbol::Star => {
            stroked.extend(line(pt(x - h, y), pt(x + h, y)));
            stroked.extend(line(pt(x, y - h), pt(x, y + h)));
            stroked.extend(line(pt(x - h, y - h), pt(x + h, y + h)));
            stroked.extend(line(pt(x - h, y + h), pt(x + h, y - h)));
        }
    }
}

fn push_symbols(items: &mut Vec<Item>, sym: m::Symbol, size: f64, col: Color, centers: &[Point]) {
    let (mut filled, mut stroked) = (Vec::new(), Vec::new());
    for c in centers {
        symbol_commands(sym, *c, size, &mut filled, &mut stroked);
    }
    if !filled.is_empty() {
        items.push(Item::Path {
            commands: filled,
            stroke: None,
            fill: Some(col),
        });
    }
    if !stroked.is_empty() {
        items.push(Item::Path {
            commands: stroked,
            stroke: Some(stroke(col, 1.0)),
            fill: None,
        });
    }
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
) {
    let style = &plot.style;
    let col = color(style.color);
    let placed: Vec<Option<Point>> = pd
        .pts
        .iter()
        .map(|p| cell.place(pd.swap, p.x, p.y))
        .collect();
    let line_commands = || {
        let mut cmds = Vec::new();
        let mut pen_up = true;
        for p in &placed {
            match p {
                Some(p) => {
                    cmds.push(if pen_up {
                        PathCommand::MoveTo(*p)
                    } else {
                        PathCommand::LineTo(*p)
                    });
                    pen_up = false;
                }
                None => pen_up = true,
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
        m::PlotKind::Column | m::PlotKind::Bar => {
            let cat = |p: &Point| if pd.swap { p.y } else { p.x };
            let mut cats: Vec<f64> = placed.iter().flatten().map(cat).collect();
            cats.sort_by(f64::total_cmp);
            let min_gap = cats
                .windows(2)
                .map(|w| w[1] - w[0])
                .filter(|d| *d > 1e-6)
                .fold(f64::INFINITY, f64::min);
            let slot = if min_gap.is_finite() {
                0.8 * min_gap
            } else {
                24.0
            };
            let width = slot / group.1.max(1) as f64;
            let offset = (group.0 as f64 - (group.1.max(1) as f64 - 1.0) / 2.0) * width;
            let mut cmds = Vec::new();
            for p in placed.iter().flatten() {
                let (x0, y0, x1, y1) = if pd.swap {
                    let c = p.y + offset;
                    (cell.base_x(), c - width / 2.0, p.x, c + width / 2.0)
                } else {
                    let c = p.x + offset;
                    (c - width / 2.0, cell.base_y(), c + width / 2.0, p.y)
                };
                cmds.extend(rect_commands(
                    x0.min(x1),
                    y0.min(y1),
                    (x1 - x0).abs(),
                    (y1 - y0).abs(),
                ));
            }
            items.push(Item::Path {
                commands: cmds,
                stroke: Some(stroke(Color::BLACK, 0.5)),
                fill: Some(col),
            });
        }
        m::PlotKind::Scatter => {}
    }
    if matches!(plot.kind, m::PlotKind::Scatter | m::PlotKind::LineSymbol) {
        let centers: Vec<Point> = placed.iter().flatten().copied().collect();
        push_symbols(
            items,
            style.symbol,
            effective_symbol_size(style),
            col,
            &centers,
        );
    }
    draw_error_bars(items, cell, plot, pd);
}

fn draw_error_bars(items: &mut Vec<Item>, cell: &Cell, plot: &m::Plot, pd: &PlotData) {
    if plot.x_error.is_none() && plot.y_error.is_none() {
        return;
    }
    let mut cmds = Vec::new();
    for p in &pd.pts {
        let Some(center) = cell.place(pd.swap, p.x, p.y) else {
            continue;
        };
        if let Some(e) = p.ye {
            // The error runs along the data y axis.
            let lo = cell.place(pd.swap, p.x, p.y - e);
            let hi = cell.place(pd.swap, p.x, p.y + e);
            error_bar(&mut cmds, cell, center, lo, hi, pd.swap);
        }
        if let Some(e) = p.xe {
            let lo = cell.place(pd.swap, p.x - e, p.y);
            let hi = cell.place(pd.swap, p.x + e, p.y);
            error_bar(&mut cmds, cell, center, lo, hi, !pd.swap);
        }
    }
    if !cmds.is_empty() {
        items.push(Item::Path {
            commands: cmds,
            stroke: Some(stroke(
                color(plot.style.color),
                effective_line_width(&plot.style).min(1.0),
            )),
            fill: None,
        });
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
            line(pt(p.x, p.y - ERROR_CAP), pt(p.x, p.y + ERROR_CAP))
        } else {
            line(pt(p.x - ERROR_CAP, p.y), pt(p.x + ERROR_CAP, p.y))
        }
    };
    if a_cap {
        cmds.extend(cap(a));
    }
    cmds.extend(cap(hi));
}

// ---------------------------------------------------------------------------------------------

impl Ctx<'_> {
    fn warn(&mut self, context: &str, message: String) {
        self.warnings.push(Warning {
            context: context.to_string(),
            message,
        });
    }

    /// Replaces `%(?X)` and `%(?Y)` with the layer's first plot's column names and units.
    fn substitute(&mut self, text: &str, context: &str) -> String {
        let mut out = text.to_string();
        for (tag, which) in [("%(?X)", 0usize), ("%(?Y)", 1)] {
            if !out.contains(tag) {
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
                self.data.values(r)?;
                let mut n = self.data.label(r).unwrap_or_else(|| r.column.clone());
                if let Some(u) = self.data.units(r) {
                    // Some files store the units with their parentheses already.
                    n = if u.starts_with('(') && u.ends_with(')') {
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
        out
    }

    fn rich(&mut self, text: &str, style: &Style, context: &str) -> Vec<TextRun> {
        let text = self.substitute(text, context);
        let parsed = richtext::parse(&text, style);
        for w in parsed.warnings {
            self.warn(context, w);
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
        let y = self.fetch(&plot.y).map_err(wrap)?;
        let (x, n) = match &plot.x {
            Some(r) => {
                let v = self.fetch(r).map_err(wrap)?;
                let n = v.len().min(y.len());
                (v, n)
            }
            None => ((1..=y.len()).map(|i| i as f64).collect(), y.len()),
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
        let swap = plot.kind == m::PlotKind::Bar;
        let (sx, sy) = if swap { (ys, xs) } else { (xs, ys) };
        let mut skipped = 0usize;
        let mut pts = Vec::with_capacity(n);
        for i in 0..n {
            let (mut px, mut py) = (clean(x[i]), clean(y[i]));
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
                ye: err(&ye, i),
            });
        }
        if skipped > 0 {
            self.warn(
                &format!("layer {li} plot {pi}"),
                format!("{skipped} value(s) skipped: not positive on a log axis"),
            );
        }
        Ok(PlotData { swap, pts })
    }

    fn layer(&mut self, li: usize, layer: &m::Layer) -> Result<(), PlotError> {
        let f = layer.frame;
        if !(f.x.is_finite() && f.y.is_finite() && f.width.is_finite() && f.height.is_finite())
            || f.width <= 0.0
            || f.height <= 0.0
        {
            return Err(PlotError::InvalidGeometry("layer frame"));
        }
        self.first_plot = layer.plots.first().map(|p| (p.x.clone(), p.y.clone()));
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
        let mut prepared = Vec::new();
        for (pi, plot) in layer.plots.iter().enumerate() {
            prepared.push(self.prepare(li, pi, plot, xm.scale, ym.scale)?);
        }
        // Columns and bars of one orientation sit side by side.
        let mut groups = vec![(0usize, 1usize); layer.plots.len()];
        for swap in [false, true] {
            let idx: Vec<usize> = (0..layer.plots.len())
                .filter(|&i| {
                    matches!(layer.plots[i].kind, m::PlotKind::Column | m::PlotKind::Bar)
                        && prepared[i].swap == swap
                })
                .collect();
            for (k, &i) in idx.iter().enumerate() {
                groups[i] = (k, idx.len());
            }
        }
        for xs in &xm.segs {
            for ys in &ym.segs {
                let cell = Cell {
                    frame: &frame,
                    xs,
                    ys,
                    xscale: xm.scale,
                    yscale: ym.scale,
                };
                self.items.push(Item::PushClip(cell.rect()));
                for (pi, plot) in layer.plots.iter().enumerate() {
                    draw_plot(&mut self.items, &cell, plot, &prepared[pi], groups[pi]);
                }
                self.items.push(Item::PopClip);
            }
        }
        self.axes(li, layer, &frame, &xm, &ym)?;
        for (ti, t) in layer.texts.iter().enumerate() {
            self.text_label(li, ti, t, &frame, &xm, &ym);
        }
        if let Some(l) = &layer.legend {
            self.legend(li, layer, l, &frame, &xm, &ym);
        }
        Ok(())
    }

    fn text_label(
        &mut self,
        li: usize,
        ti: usize,
        t: &m::TextLabel,
        frame: &Frame,
        xm: &AxisMap,
        ym: &AxisMap,
    ) {
        let context = format!("layer {li} text {ti}");
        let (Some(ax), Some(ay)) = (xm.extrapolate(t.x), ym.extrapolate(t.y)) else {
            self.warn(
                &context,
                "position is not on the axes, label not drawn".to_string(),
            );
            return;
        };
        let size = if t.size > 0.0 { t.size } else { TEXT_SIZE };
        let runs = self.rich(
            &t.text,
            &Style::new(size, FontFamily::Sans, Color::BLACK),
            &context,
        );
        self.items.push(Item::Text {
            at: pt(frame.x + ax, frame.y + frame.h - ay),
            runs,
            h: HAlign::Left,
            v: VAlign::Baseline,
            rotation: 0.0,
        });
    }

    fn legend(
        &mut self,
        li: usize,
        layer: &m::Layer,
        l: &m::TextLabel,
        frame: &Frame,
        xm: &AxisMap,
        ym: &AxisMap,
    ) {
        if layer.plots.is_empty() {
            return;
        }
        let size = if l.size > 0.0 { l.size } else { LEGEND_SIZE };
        let style = Style::new(size, FontFamily::Sans, Color::BLACK);
        let entries: Vec<Vec<TextRun>> = layer
            .plots
            .iter()
            .map(|p| {
                let name = self.data.label(&p.y).unwrap_or_else(|| p.y.column.clone());
                richtext::plain(&name, &style)
            })
            .collect();
        let (pad, sample, gap) = (5.0, 24.0, 5.0);
        let row_h = size * 1.5;
        let text_w = entries
            .iter()
            .map(|r| runs_width(self.metrics, r))
            .fold(0.0_f64, f64::max);
        let w = pad * 2.0 + sample + gap + text_w;
        let h = pad * 2.0 + row_h * entries.len() as f64;
        let placed = match (xm.locate(l.x), ym.locate(l.y)) {
            (Some(ax), Some(ay)) => Some((frame.x + ax, frame.y + frame.h - ay)),
            _ => None,
        };
        let (x0, y0) = placed.unwrap_or_else(|| {
            self.warn(
                &format!("layer {li} legend"),
                "position is not inside the axes, legend placed top right".to_string(),
            );
            (frame.x + frame.w - w - 8.0, frame.y + 8.0)
        });
        self.items.push(Item::Path {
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
        });
        for (i, (plot, runs)) in layer.plots.iter().zip(entries).enumerate() {
            let cy = y0 + pad + row_h * (i as f64 + 0.5);
            let sx = x0 + pad;
            let col = color(plot.style.color);
            match plot.kind {
                m::PlotKind::Line | m::PlotKind::LineSymbol | m::PlotKind::Area => {
                    self.items.push(Item::Path {
                        commands: line(pt(sx, cy), pt(sx + sample, cy)).to_vec(),
                        stroke: Some(line_stroke(&plot.style)),
                        fill: None,
                    });
                }
                m::PlotKind::Column | m::PlotKind::Bar => self.items.push(Item::Path {
                    commands: rect_commands(sx + sample / 2.0 - 6.0, cy - 4.0, 12.0, 8.0),
                    stroke: Some(stroke(Color::BLACK, 0.5)),
                    fill: Some(col),
                }),
                m::PlotKind::Scatter => {}
            }
            if matches!(plot.kind, m::PlotKind::Scatter | m::PlotKind::LineSymbol) {
                push_symbols(
                    &mut self.items,
                    plot.style.symbol,
                    effective_symbol_size(&plot.style),
                    col,
                    &[pt(sx + sample / 2.0, cy)],
                );
            }
            self.items.push(Item::Text {
                at: pt(sx + sample + gap, cy),
                runs,
                h: HAlign::Left,
                v: VAlign::Middle,
                rotation: 0.0,
            });
        }
    }

    // -----------------------------------------------------------------------------------------

    fn axes(
        &mut self,
        li: usize,
        layer: &m::Layer,
        frame: &Frame,
        xm: &AxisMap,
        ym: &AxisMap,
    ) -> Result<(), PlotError> {
        let origin = pt(frame.x, frame.y + frame.h);
        let bottom = Side {
            horizontal: true,
            origin,
        };
        let left = Side {
            horizontal: false,
            origin,
        };
        let black = Color::BLACK;
        // Top and right of the frame: lines only.
        let mut lines = Vec::new();
        for (side, map, off) in [(&bottom, xm, -frame.h), (&left, ym, -frame.w)] {
            for s in &map.segs {
                lines.extend(line(side.at(s.a0, off), side.at(s.a1, off)));
            }
        }
        self.items.push(Item::Path {
            commands: lines,
            stroke: Some(stroke(black, AXIS_WIDTH)),
            fill: None,
        });
        self.axis(li, "x", &layer.x, xm, &bottom)?;
        self.axis(li, "y", &layer.y, ym, &left)?;
        Ok(())
    }

    fn axis(
        &mut self,
        li: usize,
        name: &'static str,
        axis: &m::Axis,
        map: &AxisMap,
        side: &Side,
    ) -> Result<(), PlotError> {
        let black = Color::BLACK;
        let mut cmds = Vec::new();
        let mut labels: Vec<Item> = Vec::new();
        let mut max_w = 0.0_f64;
        let mut max_h = 0.0_f64;
        for (si, s) in map.segs.iter().enumerate() {
            cmds.extend(line(side.at(s.a0, 0.0), side.at(s.a1, 0.0)));
            if si + 1 < map.segs.len() {
                // Break marks at both ends of the gap.
                let sg = if side.horizontal { 1.0 } else { -1.0 };
                for e in [s.a1, map.segs[si + 1].a0] {
                    cmds.extend(line(
                        side.at(e - BREAK_GAP / 3.0, 3.0 * sg),
                        side.at(e + BREAK_GAP / 3.0, -3.0 * sg),
                    ));
                }
            }
            let set = self
                .pick_ticks(axis, map.scale, s, side.horizontal)
                .map_err(|e| PlotError::Axis {
                    layer: li,
                    axis: name,
                    source: Box::new(e),
                })?;
            for t in &set.majors {
                let Some(a) = s.along(map.scale, t.value) else {
                    continue;
                };
                cmds.extend(line(side.at(a, 0.0), side.at(a, MAJOR_LEN)));
                let runs = t.label.to_runs(LABEL_SIZE, black);
                max_w = max_w.max(runs_width(self.metrics, &runs));
                max_h = max_h.max(runs_height(self.metrics, &runs));
                labels.push(Item::Text {
                    at: side.at(a, MAJOR_LEN + LABEL_GAP),
                    runs,
                    h: if side.horizontal {
                        HAlign::Center
                    } else {
                        HAlign::Right
                    },
                    v: if side.horizontal {
                        VAlign::Top
                    } else {
                        VAlign::Middle
                    },
                    rotation: 0.0,
                });
            }
            for v in &set.minors {
                if let Some(a) = s.along(map.scale, *v) {
                    cmds.extend(line(side.at(a, 0.0), side.at(a, MINOR_LEN)));
                }
            }
        }
        self.items.push(Item::Path {
            commands: cmds,
            stroke: Some(stroke(black, AXIS_WIDTH)),
            fill: None,
        });
        self.items.extend(labels);
        if !axis.title.is_empty() {
            let context = format!("layer {li} {name} axis title");
            let runs = self.rich(
                &axis.title,
                &Style::new(TITLE_SIZE, FontFamily::Sans, black),
                &context,
            );
            let extent = if side.horizontal { max_h } else { max_w };
            let off = MAJOR_LEN + LABEL_GAP + extent + TITLE_GAP;
            let item = if side.horizontal {
                Item::Text {
                    at: side.at(map.length / 2.0, off),
                    runs,
                    h: HAlign::Center,
                    v: VAlign::Top,
                    rotation: 0.0,
                }
            } else {
                Item::Text {
                    at: side.at(map.length / 2.0, off),
                    runs,
                    h: HAlign::Center,
                    v: VAlign::Bottom,
                    rotation: 90.0,
                }
            };
            self.items.push(item);
        }
        Ok(())
    }

    /// Ticks for one segment, thinned until the labels do not touch (automatic steps only).
    fn pick_ticks(
        &self,
        axis: &m::Axis,
        scale: m::Scale,
        s: &Seg,
        horizontal: bool,
    ) -> Result<TickSet, PlotError> {
        let len = (s.a1 - s.a0).abs();
        let mut target = ((len / 60.0).round() as usize).clamp(2, 10);
        loop {
            let set = ticks::ticks(scale, s.d0, s.d1, axis.major_step, axis.minor_count, target)?;
            if axis.major_step.is_some()
                || target <= 2
                || !self.labels_collide(&set, scale, s, horizontal)
            {
                return Ok(set);
            }
            target -= 1;
        }
    }

    fn labels_collide(&self, set: &TickSet, scale: m::Scale, s: &Seg, horizontal: bool) -> bool {
        let mut boxes: Vec<(f64, f64)> = set
            .majors
            .iter()
            .filter_map(|t| {
                let a = s.along(scale, t.value)?;
                let runs = t.label.to_runs(LABEL_SIZE, Color::BLACK);
                let extent = if horizontal {
                    runs_width(self.metrics, &runs) + 6.0
                } else {
                    runs_height(self.metrics, &runs) + 2.0
                };
                Some((a, extent))
            })
            .collect();
        boxes.sort_by(|a, b| a.0.total_cmp(&b.0));
        boxes
            .windows(2)
            .any(|w| w[1].0 - w[0].0 < (w[0].1 + w[1].1) / 2.0)
    }
}

/// The bottom axis (horizontal) or the left axis, both starting at the bottom left corner.
struct Side {
    horizontal: bool,
    origin: Point,
}

impl Side {
    /// `along` points from the axis start; `off` points outward (down or left).
    fn at(&self, along: f64, off: f64) -> Point {
        if self.horizontal {
            pt(self.origin.x + along, self.origin.y + off)
        } else {
            pt(self.origin.x - off, self.origin.y - along)
        }
    }
}
