//! The plot style editor of the inspector: what a selected plot looks like and the controls
//! that change it. A choice applies at once as one undoable step; what the file writer cannot
//! store is disabled with its reason (`plotstyle.rs`). Several plots (Shift-click) take one
//! choice together, and "Match" gives the others this plot's style.
//!
//! The graph inspector's plot and axis rows are clickable here too: a click on a plot row
//! selects the plot, one on an axis row selects the axis (and with it its fields).

use crate::edit::Command;
use crate::inspector::{segment, short};
use crate::interact::ProjectAxes;
use crate::labels::{self, LabelCtl};
use crate::layout::{self, HEADING_H, INSPECTOR_PAD};
use crate::newgraph::COLORS;
use crate::paint::{self, Painter, inset, stroke, with_alpha};
use crate::platform::Modifiers;
use crate::plotstyle::{
    self as ps, LineKind, MATCH, PlotEdit, PlotType, Prop, StyleChange, Where, hex, parse_hex,
    parse_points,
};
use crate::refline::{self, Stat};
use crate::selection::Selection;
use crate::textedit::{Outcome as KeyOutcome, TextEdit};
use crate::transparency::{self, Part};
use crate::view::Viewer;
use exodus_model::{ColumnRef, Graph, LabelFrom, Plot, PlotKind, PlotStyle, Rgba, Window};
use exodus_scene::{Color, HAlign, Point, Rect, Stroke, TextMetrics};
use std::cell::RefCell;
use std::collections::BTreeSet;

fn r(x: f64, y: f64, width: f64, height: f64) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

pub(crate) fn col(c: Rgba) -> Color {
    Color {
        r: c.0,
        g: c.1,
        b: c.2,
        a: c.3,
    }
}

/// Which half of the plot inspector shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlotTab {
    #[default]
    Style,
    Fit,
    Process,
    Peaks,
}

/// Whose colour the swatches set, for a plot whose symbols can differ from its line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorOf {
    #[default]
    Line,
    Symbols,
    /// The inside of columns, bars and boxes.
    Fill,
    /// The error bars.
    Errors,
    /// The point labels.
    Labels,
}

impl ColorOf {
    fn label(self) -> &'static str {
        match self {
            ColorOf::Line => "Line",
            ColorOf::Symbols => "Symbols",
            ColorOf::Fill => "Fill",
            ColorOf::Errors => "Errors",
            ColorOf::Labels => "Labels",
        }
    }

    /// The parts of a plot that take a colour of their own.
    fn of(kind: PlotKind, style: &PlotStyle) -> Vec<ColorOf> {
        let mut v = vec![ColorOf::Line];
        if kind == PlotKind::LineSymbol {
            v.push(ColorOf::Symbols);
        }
        if exodus_opj::has_fill_field(kind) {
            v.push(ColorOf::Fill);
        }
        if style.error_bar.is_some() {
            v.push(ColorOf::Errors);
        }
        if style.labels.is_some() {
            v.push(ColorOf::Labels);
        }
        v
    }

    /// What the swatches show for this part.
    fn shown(self, st: &PlotStyle) -> Rgba {
        match self {
            ColorOf::Line => st.color,
            ColorOf::Symbols => st.symbol_color.unwrap_or(st.color),
            ColorOf::Fill => st.fill.unwrap_or(st.color),
            ColorOf::Errors => st.error_bar.and_then(|e| e.color).unwrap_or(st.color),
            ColorOf::Labels => st
                .labels
                .as_ref()
                .and_then(|l| l.color)
                .unwrap_or(Rgba(0, 0, 0, 255)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumField {
    Hex,
    Width,
    Size,
}

/// A field being typed into.
#[derive(Clone, Debug, PartialEq)]
pub struct StyleEdit {
    pub field: NumField,
    pub edit: TextEdit,
}

/// The plots chosen together with the selected one (Shift-click), in one layer of one graph.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub graph: usize,
    pub layer: usize,
    pub primary: usize,
    pub others: BTreeSet<usize>,
}

/// A row of the graph inspector that a click selects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsHit {
    Plot(usize, usize),
    /// The "Show" toggle of hidden plot K of layer L.
    Hidden(usize, usize),
    Axis(usize, crate::figure::AxisKind),
}

#[derive(Default)]
pub struct StyleUi {
    pub tab: PlotTab,
    pub color_of: ColorOf,
    pub group: Option<Group>,
    pub edit: Option<StyleEdit>,
    /// The field being typed into on a heatmap's panel (`heatview.rs`).
    pub heat: Option<(crate::heatview::HeatField, TextEdit)>,
    /// Why the last choice did nothing, or what a match left out; shown under the controls.
    pub note: Option<String>,
    /// The rows of the graph inspector as drawn in the last frame.
    pub hits: RefCell<Vec<(Rect, InsHit)>>,
}

/// One control of the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ctl {
    TabStyle,
    TabFit,
    TabProcess,
    TabPeaks,
    /// A plot type, by place in [`PlotType::ALL`].
    Kind(usize),
    ColorOf(ColorOf),
    Swatch(usize),
    Used(usize),
    Hex,
    WMinus,
    WField,
    WPlus,
    Dash(usize),
    Sym(usize),
    SMinus,
    SField,
    SPlus,
    Filled,
    Hollow,
    Hide,
    Match,
    /// Edge width of open symbols: thinner, thicker.
    EdgeMinus,
    EdgePlus,
    /// Error bar line width and cap length.
    ErrMinus,
    ErrPlus,
    CapMinus,
    CapPlus,
    /// The column before or after for X (0), Y (1) or the error bars (2).
    ColumnPrev(u8),
    ColumnNext(u8),
    /// Draw this plot earlier (behind) or later (in front).
    Backward,
    Forward,
    /// The transparency slider of a part.
    Alpha(Part),
    /// A control of the point labels (`labels.rs`).
    Labels(LabelCtl),
    /// A reference line at a statistic of the plot (`refline.rs`).
    Stat(Stat),
}

impl Ctl {
    /// A control named as scripts do: `tab:fit`, `swatch:3`, `dash:1`, `w+`.
    pub fn named(s: &str) -> Option<Ctl> {
        let (k, n) = s.split_once(':').unwrap_or((s, ""));
        let i: usize = n.parse().unwrap_or(0);
        Some(match k {
            "tab" if n == "fit" => Ctl::TabFit,
            "tab" if n == "process" => Ctl::TabProcess,
            "tab" if n == "peaks" => Ctl::TabPeaks,
            "tab" => Ctl::TabStyle,
            "type" => Ctl::Kind(i),
            "colorof" if n == "symbols" => Ctl::ColorOf(ColorOf::Symbols),
            "colorof" if n == "fill" => Ctl::ColorOf(ColorOf::Fill),
            "colorof" if n == "errors" => Ctl::ColorOf(ColorOf::Errors),
            "colorof" if n == "labels" => Ctl::ColorOf(ColorOf::Labels),
            "edge-" => Ctl::EdgeMinus,
            "edge+" => Ctl::EdgePlus,
            "err-" => Ctl::ErrMinus,
            "err+" => Ctl::ErrPlus,
            "cap-" => Ctl::CapMinus,
            "cap+" => Ctl::CapPlus,
            "col-" => Ctl::ColumnPrev(i.min(2) as u8),
            "col+" => Ctl::ColumnNext(i.min(2) as u8),
            "back" => Ctl::Backward,
            "front" => Ctl::Forward,
            "colorof" => Ctl::ColorOf(ColorOf::Line),
            "swatch" => Ctl::Swatch(i),
            "used" => Ctl::Used(i),
            "hex" => Ctl::Hex,
            "w-" => Ctl::WMinus,
            "w" => Ctl::WField,
            "w+" => Ctl::WPlus,
            "dash" => Ctl::Dash(i),
            "sym" => Ctl::Sym(i),
            "s-" => Ctl::SMinus,
            "s" => Ctl::SField,
            "s+" => Ctl::SPlus,
            "filled" => Ctl::Filled,
            "hollow" => Ctl::Hollow,
            "hide" => Ctl::Hide,
            "match" => Ctl::Match,
            "alpha" => Ctl::Alpha(Part::named(n)?),
            "labels" => Ctl::Labels(LabelCtl::named(n)?),
            "stat" => Ctl::Stat(Stat::named(n)?),
            _ => return None,
        })
    }
}

/// Where everything of the panel sits.
pub struct Panel {
    pub tabs: [Rect; 4],
    pub type_label: f64,
    pub types: Vec<Rect>,
    pub color_label: f64,
    /// The segments that choose what the swatches colour; empty when there is only the line.
    pub color_of: Vec<(ColorOf, Rect)>,
    /// The edge width of open symbols: label position, minus, value, plus.
    pub edge: Option<(f64, [Rect; 3])>,
    /// Error bars: label position, the width stepper and the cap stepper.
    pub errors: Option<(f64, [Rect; 3], [Rect; 3])>,
    /// Point labels: where their caption stands, and the controls.
    pub labels: (f64, Vec<(LabelCtl, Rect)>),
    /// Reference lines: where their caption stands, and the buttons.
    pub stats: (f64, Vec<(Stat, Rect)>),
    /// Columns: label position and a stepper each for X, Y and, with error bars, the error.
    pub data: (f64, Vec<[Rect; 3]>),
    /// Draw order: label position, the plot earlier and later.
    pub order: (f64, [Rect; 2]),
    pub palette: Vec<Rect>,
    pub used: Vec<Rect>,
    pub hex: Rect,
    /// A transparency slider for each part, under the colours.
    pub alpha: Vec<(Part, Rect)>,
    pub line_label: f64,
    pub w: [Rect; 3],
    pub dashes: Vec<Rect>,
    pub symbol_label: f64,
    pub symbols: Vec<Rect>,
    pub s: [Rect; 3],
    pub fills: [Rect; 2],
    pub hide: Rect,
    pub matchb: Rect,
    pub note: Rect,
}

const GAP: f64 = 4.0;

const COLUMN_ROLES: [&str; 3] = ["X", "Y", "the error bars"];

/// Top of the tab row of the plot inspector, under the PLOT heading and its two rows.
fn tabs_top(y0: f64) -> f64 {
    y0 + HEADING_H + 2.0 * 21.0 + 2.0
}

/// Where the content under the tabs starts, for the inspector's top padding line `y0`.
pub fn content_top(y0: f64) -> f64 {
    tabs_top(y0) + 24.0 + 14.0
}

/// The panel for inspector `ins`: `used` colours beyond the palette (at most 12), the parts
/// that take a colour, and whether symbol edge and error bar rows are shown.
pub fn panel(
    ins: Rect,
    used: usize,
    parts: &[ColorOf],
    edge: bool,
    errors: bool,
    alpha: &[Part],
    labels: (bool, bool),
) -> Panel {
    let x = ins.x + INSPECTOR_PAD;
    let w = ins.width - 2.0 * INSPECTOR_PAD;
    let ty = tabs_top(ins.y + INSPECTOR_PAD);
    let half = ((w - GAP) / 2.0).floor();
    let quarter = w / 4.0;
    let tabs = std::array::from_fn(|i| r(x + i as f64 * quarter, ty, quarter, 24.0));
    let mut y = content_top(ins.y + INSPECTOR_PAD);
    let type_label = y;
    y += 18.0;
    let tw = ((w - 6.0 * 3.0) / 7.0).floor();
    let types = (0..7)
        .map(|i| r(x + i as f64 * (tw + 3.0), y, tw, 26.0))
        .collect();
    y += 26.0 + 14.0;
    let color_label = y;
    y += 18.0;
    let color_of: Vec<(ColorOf, Rect)> = if parts.len() > 1 {
        let n = parts.len() as f64;
        let sw = ((w - (n - 1.0) * GAP) / n).floor();
        let v = parts
            .iter()
            .enumerate()
            .map(|(i, &c)| (c, r(x + i as f64 * (sw + GAP), y, sw, 24.0)))
            .collect();
        y += 30.0;
        v
    } else {
        Vec::new()
    };
    let cell = ((w - 11.0 * GAP) / 12.0).floor();
    let row = |y: f64, n: usize| -> Vec<Rect> {
        (0..n)
            .map(|i| r(x + i as f64 * (cell + GAP), y, cell, cell))
            .collect()
    };
    let palette = row(y, COLORS.len());
    y += cell + 6.0;
    let used_rects = row(y, used.min(12));
    if used > 0 {
        y += cell + 6.0;
    }
    let hex = r(x, y, w, 28.0);
    y += 28.0 + 8.0;
    let alpha: Vec<(Part, Rect)> = alpha
        .iter()
        .map(|&part| {
            let b = r(x, y, w, transparency::ROW);
            y += transparency::ROW;
            (part, b)
        })
        .collect();
    if !alpha.is_empty() {
        // Their caption.
        y += 18.0;
    }
    let alpha: Vec<(Part, Rect)> = alpha
        .into_iter()
        .map(|(part, b)| (part, r(b.x, b.y + 18.0, b.width, b.height)))
        .collect();
    y += 8.0;
    let line_label = y;
    y += 18.0;
    let w3 = [
        r(x, y, 26.0, 26.0),
        r(x + 28.0, y, 54.0, 26.0),
        r(x + 84.0, y, 26.0, 26.0),
    ];
    let dw = 27.0;
    let dashes = (0..5)
        .map(|i| {
            r(
                x + w - 5.0 * dw - 4.0 * 3.0 + i as f64 * (dw + 3.0),
                y,
                dw,
                26.0,
            )
        })
        .collect();
    y += 26.0 + 16.0;
    let symbol_label = y;
    y += 18.0;
    let sc = ((w - 7.0 * 3.0) / 8.0).floor();
    let symbols = (0..16)
        .map(|i| {
            r(
                x + (i % 8) as f64 * (sc + 3.0),
                y + (i / 8) as f64 * 29.0,
                sc,
                26.0,
            )
        })
        .collect();
    y += 2.0 * 29.0 + 4.0;
    let s = [
        r(x, y, 26.0, 26.0),
        r(x + 28.0, y, 54.0, 26.0),
        r(x + 84.0, y, 26.0, 26.0),
    ];
    let fw = ((w - 118.0 - GAP) / 2.0).floor();
    let fills = [
        r(x + 118.0, y, fw, 26.0),
        r(x + 118.0 + fw + GAP, y, fw, 26.0),
    ];
    y += 26.0;
    let step = |x: f64, y: f64| {
        [
            r(x, y, 26.0, 26.0),
            r(x + 28.0, y, 54.0, 26.0),
            r(x + 84.0, y, 26.0, 26.0),
        ]
    };
    let edge = edge.then(|| {
        y += 12.0;
        let at = y;
        y += 18.0;
        let b = step(x, y);
        y += 26.0;
        (at, b)
    });
    let errors = errors.then(|| {
        y += 12.0;
        let at = y;
        y += 18.0;
        let b = (step(x, y), step(x + w - 110.0, y));
        y += 26.0;
        (at, b.0, b.1)
    });
    y += 12.0;
    let labels_at = y;
    let label_controls = labels::controls(x, y, w, labels.0, labels.1);
    y += labels::height(labels.0, labels.1) + 12.0;
    let stats_at = y;
    let stat_controls = refline::controls(x, y, w);
    y += 18.0 + 24.0 + 12.0;
    let data_at = y;
    y += 18.0;
    let rows = if errors.is_some() { 3 } else { 2 };
    let data: Vec<[Rect; 3]> = (0..rows)
        .map(|i| {
            let y = y + i as f64 * 29.0;
            [
                r(x + 44.0, y, 26.0, 26.0),
                r(x + 72.0, y, w - 100.0, 26.0),
                r(x + w - 26.0, y, 26.0, 26.0),
            ]
        })
        .collect();
    y += rows as f64 * 29.0 + 9.0;
    let order_at = y;
    y += 18.0;
    let order = [r(x, y, half, 26.0), r(x + half + GAP, y, half, 26.0)];
    y += 26.0 + 18.0;
    let hide = r(x, y, half, 28.0);
    let matchb = r(x + half + GAP, y, half, 28.0);
    y += 28.0 + 8.0;
    let note = r(x, y, w, 0.0);
    Panel {
        tabs,
        type_label,
        types,
        color_label,
        color_of,
        palette,
        used: used_rects,
        hex,
        alpha,
        line_label,
        w: w3,
        dashes,
        symbol_label,
        symbols,
        s,
        fills,
        edge,
        errors,
        labels: (labels_at, label_controls),
        stats: (stats_at, stat_controls),
        data: (data_at, data),
        order: (order_at, order),
        hide,
        matchb,
        note,
    }
}

/// The plots a choice reaches: the selected one first, then those chosen with Shift.
struct Targets<'a> {
    graph: &'a Graph,
    row: usize,
    layer: usize,
    plots: Vec<usize>,
}

impl Targets<'_> {
    fn plot(&self, i: usize) -> &Plot {
        &self.graph.layers[self.layer].plots[i]
    }
    fn primary(&self) -> &Plot {
        self.plot(self.plots[0])
    }
}

/// A width or size as the editor shows it: at most two decimals.
pub fn shown_points(v: f64) -> String {
    pts(v)
}

fn pts(v: f64) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn first_sentence(s: &str) -> String {
    s.trim_end_matches('.').to_string()
}

/// The small picture of a plot type on its button.
fn draw_type_icon(p: &mut Painter<'_>, b: Rect, ty: PlotType, ink: Color) {
    let (x0, y0) = (b.x + 7.0, b.y + 6.0);
    let (w, h) = (b.width - 14.0, b.height - 12.0);
    let pt = |fx: f64, fy: f64| Point {
        x: x0 + fx * w,
        y: y0 + fy * h,
    };
    let zig = [(0.0, 0.8), (0.33, 0.2), (0.66, 0.65), (1.0, 0.1)];
    let line = |p: &mut Painter<'_>| {
        for k in 0..zig.len() - 1 {
            p.line(
                pt(zig[k].0, zig[k].1),
                pt(zig[k + 1].0, zig[k + 1].1),
                stroke(ink, 1.3),
            );
        }
    };
    let dots = |p: &mut Painter<'_>, filled: bool| {
        for (fx, fy) in zig {
            p.circle(
                pt(fx, fy),
                2.0,
                filled.then_some(ink),
                Some(stroke(ink, 1.0)),
            );
        }
    };
    match ty {
        PlotType::Line => line(p),
        PlotType::Scatter => dots(p, true),
        PlotType::LineSymbol => {
            line(p);
            dots(p, true);
        }
        PlotType::Column => {
            for (i, hh) in [0.5, 0.9, 0.3].iter().enumerate() {
                let bw = w / 4.0;
                p.fill(
                    r(x0 + i as f64 * (bw + 1.5), y0 + h * (1.0 - hh), bw, h * hh),
                    ink,
                );
            }
        }
        PlotType::Bar => {
            for (i, ww) in [0.5, 0.9, 0.3].iter().enumerate() {
                let bh = h / 4.0;
                p.fill(r(x0, y0 + i as f64 * (bh + 1.5), w * ww, bh), ink);
            }
        }
        PlotType::Area => {
            line(p);
            for k in 1..8 {
                let fx = k as f64 / 8.0;
                let fy = {
                    let seg = zig.windows(2).find(|s| fx <= s[1].0).unwrap_or(&zig[2..]);
                    let t = (fx - seg[0].0) / (seg[1].0 - seg[0].0);
                    seg[0].1 + t * (seg[1].1 - seg[0].1)
                };
                p.line(pt(fx, fy), pt(fx, 1.0), stroke(with_alpha(ink, 0.5), 1.2));
            }
        }
        PlotType::Step => {
            let stairs = [
                (0.0, 0.8),
                (0.33, 0.8),
                (0.33, 0.2),
                (0.66, 0.2),
                (0.66, 0.65),
                (1.0, 0.65),
            ];
            for k in 0..stairs.len() - 1 {
                p.line(
                    pt(stairs[k].0, stairs[k].1),
                    pt(stairs[k + 1].0, stairs[k + 1].1),
                    stroke(ink, 1.3),
                );
            }
        }
    }
}

impl Viewer {
    // -- what is selected -----------------------------------------------------------------------

    fn style_targets(&self) -> Option<Targets<'_>> {
        let Selection::Plot { graph, layer, plot } = self.sel else {
            return None;
        };
        let Some(Window::Graph(g)) = self.window(graph) else {
            return None;
        };
        let l = g.layers.get(layer)?;
        l.plots.get(plot)?;
        let mut plots = vec![plot];
        if let Some(gr) = self
            .style
            .group
            .as_ref()
            .filter(|gr| gr.graph == graph && gr.layer == layer && gr.primary == plot)
        {
            plots.extend(
                gr.others
                    .iter()
                    .copied()
                    .filter(|&o| o < l.plots.len() && o != plot),
            );
        }
        Some(Targets {
            graph: g,
            row: graph,
            layer,
            plots,
        })
    }

    fn style_where<'a>(&self, t: &Targets<'a>, plot: usize) -> Where<'a> {
        let g = t.graph;
        let fits = self.fits.records.iter().any(|f| {
            if g.id.is_none() {
                f.target.graph == g.name
            } else {
                f.target.graph_id == g.id
            }
        });
        Where {
            file: !self.made_here(t.row),
            layer: &g.layers[t.layer],
            index: plot,
            fits,
        }
    }

    /// The colours the graph uses that the default palette lacks.
    fn style_used(&self, g: &Graph) -> Vec<Rgba> {
        ps::used_colors(g)
            .into_iter()
            .filter(|c| !COLORS.contains(c))
            .take(12)
            .collect()
    }

    /// The panel of the inspector `ins` for the selected plot.
    pub fn style_panel(&self, ins: Rect) -> Option<Panel> {
        let t = self.style_targets()?;
        let primary = t.primary();
        let st = &primary.style;
        Some(panel(
            ins,
            self.style_used(t.graph).len(),
            &ColorOf::of(primary.kind, st),
            st.symbol_hollow && exodus_model::plotkind::draws_symbols(primary.kind),
            st.error_bar.is_some(),
            &transparency::parts(primary.kind, st),
            (
                st.labels.is_some(),
                st.labels
                    .as_ref()
                    .is_some_and(|l| matches!(l.from, LabelFrom::Column(_))),
            ),
        ))
    }

    /// The control under `p`.
    pub fn style_ctl_at(&self, ins: Rect, p: Point) -> Option<Ctl> {
        let pn = self.style_panel(ins)?;
        self.style_controls(&pn)
            .into_iter()
            .find(|(c, b)| layout::contains(*b, p) && self.style_visible(*c))
            .map(|(c, _)| c)
    }

    pub(crate) fn style_visible(&self, c: Ctl) -> bool {
        matches!(
            c,
            Ctl::TabStyle | Ctl::TabFit | Ctl::TabProcess | Ctl::TabPeaks
        ) || self.style.tab == PlotTab::Style
    }

    /// Every control and its box.
    pub fn style_controls(&self, pn: &Panel) -> Vec<(Ctl, Rect)> {
        let mut v: Vec<(Ctl, Rect)> = [Ctl::TabStyle, Ctl::TabFit, Ctl::TabProcess, Ctl::TabPeaks]
            .into_iter()
            .zip(pn.tabs)
            .collect();
        v.extend(pn.color_of.iter().map(|&(c, b)| (Ctl::ColorOf(c), b)));
        if let Some((_, b)) = pn.edge {
            v.extend([(Ctl::EdgeMinus, b[0]), (Ctl::EdgePlus, b[2])]);
        }
        if let Some((_, a, b)) = pn.errors {
            v.extend([
                (Ctl::ErrMinus, a[0]),
                (Ctl::ErrPlus, a[2]),
                (Ctl::CapMinus, b[0]),
                (Ctl::CapPlus, b[2]),
            ]);
        }
        v.extend(pn.types.iter().enumerate().map(|(i, b)| (Ctl::Kind(i), *b)));
        v.extend(
            pn.palette
                .iter()
                .enumerate()
                .map(|(i, b)| (Ctl::Swatch(i), *b)),
        );
        v.extend(pn.used.iter().enumerate().map(|(i, b)| (Ctl::Used(i), *b)));
        v.push((Ctl::Hex, pn.hex));
        v.extend(pn.alpha.iter().map(|&(p, b)| (Ctl::Alpha(p), b)));
        v.extend(pn.labels.1.iter().map(|&(c, b)| (Ctl::Labels(c), b)));
        v.extend(pn.stats.1.iter().map(|&(s, b)| (Ctl::Stat(s), b)));
        v.extend([
            (Ctl::WMinus, pn.w[0]),
            (Ctl::WField, pn.w[1]),
            (Ctl::WPlus, pn.w[2]),
        ]);
        v.extend(
            pn.dashes
                .iter()
                .enumerate()
                .map(|(i, b)| (Ctl::Dash(i), *b)),
        );
        v.extend(
            pn.symbols
                .iter()
                .enumerate()
                .map(|(i, b)| (Ctl::Sym(i), *b)),
        );
        v.extend([
            (Ctl::SMinus, pn.s[0]),
            (Ctl::SField, pn.s[1]),
            (Ctl::SPlus, pn.s[2]),
            (Ctl::Filled, pn.fills[0]),
            (Ctl::Hollow, pn.fills[1]),
            (Ctl::Hide, pn.hide),
            (Ctl::Match, pn.matchb),
        ]);
        for (i, b) in pn.data.1.iter().enumerate() {
            v.push((Ctl::ColumnPrev(i as u8), b[0]));
            v.push((Ctl::ColumnNext(i as u8), b[2]));
        }
        v.extend([
            (Ctl::Backward, pn.order.1[0]),
            (Ctl::Forward, pn.order.1[1]),
        ]);
        v
    }

    /// What the swatches colour: the chosen part, or the line where the plot has no such part.
    fn color_part(&self) -> ColorOf {
        let chosen = self.style.color_of;
        self.style_targets()
            .filter(|t| ColorOf::of(t.primary().kind, &t.primary().style).contains(&chosen))
            .map_or(ColorOf::Line, |_| chosen)
    }

    // -- refusals -------------------------------------------------------------------------------

    /// Why `ctl` is off for every plot it would reach, or `None` when it works for one at least.
    pub fn style_refusal(&self, ctl: Ctl) -> Option<String> {
        let t = self.style_targets()?;
        let prop = match ctl {
            Ctl::TabStyle | Ctl::TabFit | Ctl::TabProcess | Ctl::TabPeaks | Ctl::ColorOf(_) => {
                return None;
            }
            Ctl::Kind(_) => Prop::Kind,
            Ctl::Alpha(_) => Prop::Transparency,
            Ctl::Labels(_) => Prop::Labels,
            Ctl::Stat(s) => return self.stat_refusal(s),
            Ctl::Swatch(_) | Ctl::Used(_) | Ctl::Hex => match self.color_part() {
                ColorOf::Line => Prop::Color,
                ColorOf::Symbols => Prop::SymbolColor,
                ColorOf::Fill => Prop::Fill,
                ColorOf::Errors => Prop::ErrorBars,
                ColorOf::Labels => Prop::Labels,
            },
            Ctl::EdgeMinus | Ctl::EdgePlus => Prop::Edge,
            Ctl::ErrMinus | Ctl::ErrPlus | Ctl::CapMinus | Ctl::CapPlus => Prop::ErrorBars,
            Ctl::WMinus | Ctl::WField | Ctl::WPlus => Prop::Width,
            Ctl::Dash(_) => Prop::Line,
            Ctl::Sym(_) => Prop::Symbol,
            Ctl::SMinus | Ctl::SField | Ctl::SPlus => Prop::Size,
            Ctl::Filled | Ctl::Hollow => Prop::Hollow,
            Ctl::Hide => Prop::Hide,
            Ctl::ColumnPrev(_) | Ctl::ColumnNext(_) => Prop::Data,
            Ctl::Backward | Ctl::Forward => {
                let first = t.plots[0] == 0 && ctl == Ctl::Backward;
                let last =
                    t.plots[0] + 1 == t.graph.layers[t.layer].plots.len() && ctl == Ctl::Forward;
                if first || last {
                    return Some(if first {
                        "This plot is drawn first already.".into()
                    } else {
                        "This plot is drawn last already.".into()
                    });
                }
                Prop::Order
            }
            Ctl::Match => {
                let others = self.match_targets(&t);
                return others
                    .is_empty()
                    .then(|| "This layer has no other plot to match.".to_string());
            }
        };
        let mut first = None;
        for &pi in &t.plots {
            let plot = t.plot(pi);
            let at = self.style_where(&t, pi);
            let why = match (ctl, prop) {
                (Ctl::Dash(4), _) => ps::no_line_refusal(&at, plot),
                (_, Prop::Hide) => ps::hide_refusal_in(t.graph, &at, plot),
                _ => ps::refusal(prop, &at, plot),
            };
            first.get_or_insert(why?);
        }
        first
    }

    /// The text under the pointer: the reason a control is off, else what it does.
    pub fn style_tooltip(&self, ins: Rect, p: Point) -> Option<String> {
        let pn = self.style_panel(ins)?;
        let (ctl, _) = self
            .style_controls(&pn)
            .into_iter()
            .find(|(c, b)| layout::contains(*b, p) && self.style_visible(*c))?;
        if let Some(why) = self.style_refusal(ctl) {
            return Some(why);
        }
        let t = self.style_targets()?;
        let n = t.plots.len();
        let many = if n > 1 {
            format!(" Applies to {n} plots.")
        } else {
            String::new()
        };
        let used = self.style_used(t.graph);
        Some(match ctl {
            Ctl::TabStyle => "Colour, line and symbol of this plot.".into(),
            Ctl::Alpha(p) => format!(
                "How much shows through the {}: 0 % is opaque. Drag.{many}",
                p.name()
            ),
            Ctl::TabFit => "Fit a curve to this plot.".into(),
            Ctl::TabProcess => "Smooth, differentiate, spectrum and more, with a live preview.".into(),
            Ctl::TabPeaks => "Baseline, peaks and their fit on the graph.".into(),
            Ctl::Kind(i) => format!(
                "{}: draw {} as this type. Colour and width stay.{many}",
                PlotType::ALL.get(i)?.name(),
                if n > 1 { "the plots" } else { "the plot" }
            ),
            Ctl::ColorOf(ColorOf::Line) => "The swatches colour the line.".into(),
            Ctl::ColorOf(ColorOf::Fill) => "The swatches colour the inside of the columns.".into(),
            Ctl::ColorOf(ColorOf::Errors) => "The swatches colour the error bars.".into(),
            Ctl::ColorOf(ColorOf::Labels) => "The swatches colour the point labels.".into(),
            Ctl::Labels(c) => format!("{}.{many}", c.tip()),
            Ctl::Stat(s) => s.tip(),
            Ctl::EdgeMinus => format!("Thinner symbol edge by 0.25 pt.{many}"),
            Ctl::EdgePlus => format!("Thicker symbol edge by 0.25 pt.{many}"),
            Ctl::ErrMinus => format!("Thinner error bars by 0.25 pt.{many}"),
            Ctl::ErrPlus => format!("Thicker error bars by 0.25 pt.{many}"),
            Ctl::CapMinus => format!("Shorter caps by 1 pt.{many}"),
            Ctl::CapPlus => format!("Longer caps by 1 pt.{many}"),
            Ctl::ColumnPrev(k) => format!("Draw the column before as {}.", COLUMN_ROLES[usize::from(k)]),
            Ctl::ColumnNext(k) => format!("Draw the column after as {}.", COLUMN_ROLES[usize::from(k)]),
            Ctl::Backward => "Draw this plot one place earlier, behind its neighbour.".into(),
            Ctl::Forward => "Draw this plot one place later, in front of its neighbour.".into(),
            Ctl::ColorOf(ColorOf::Symbols) => {
                "The swatches colour the symbols; the line's colour makes them follow the line again.".into()
            }
            Ctl::Swatch(i) => format!("{}{many}", hex(*COLORS.get(i)?)),
            Ctl::Used(i) => format!("{}, used in this graph.{many}", hex(*used.get(i)?)),
            Ctl::Hex => format!("Colour as #RRGGBB: click, type, Return.{many}"),
            Ctl::WMinus => format!("Thinner by 0.25 pt.{many}"),
            Ctl::WPlus => format!("Thicker by 0.25 pt.{many}"),
            Ctl::WField => format!("Line width in points: click, type, Return.{many}"),
            Ctl::Dash(i) => format!("{}.{many}", LineKind::ALL.get(i)?.name()),
            Ctl::Sym(i) => format!("{}.{many}", ps::symbol_name(*ps::SYMBOLS.get(i)?)),
            Ctl::SMinus => format!("Smaller by 0.5 pt.{many}"),
            Ctl::SPlus => format!("Larger by 0.5 pt.{many}"),
            Ctl::SField => format!("Symbol size in points: click, type, Return.{many}"),
            Ctl::Filled => format!("Symbols filled with their colour.{many}"),
            Ctl::Hollow => format!("Hollow symbols: an outline in the symbol colour.{many}"),
            Ctl::Hide => format!(
                "Hide this plot. The file keeps it hidden; the graph inspector lists it, and Show brings it back.{many}"
            ),
            Ctl::Match => {
                if n > 1 {
                    "Give the other chosen plots this plot's style.".into()
                } else {
                    "Give every other plot of this layer this plot's style.".into()
                }
            }
        })
    }

    // -- choosing plots -------------------------------------------------------------------------

    /// A click on a plot (its line, a point twice, a legend entry, a row of the graph
    /// inspector). Shift adds the plot to the ones chosen, or takes it out again.
    pub fn click_plot(&mut self, graph: usize, layer: usize, plot: usize, shift: bool) {
        if shift
            && let Selection::Plot {
                graph: g,
                layer: l,
                plot: pr,
            } = self.sel
            && g == graph
            && l == layer
            && self.window(graph).is_some_and(
                |w| matches!(w, Window::Graph(gr) if plot < gr.layers[layer].plots.len()),
            )
        {
            let mut grp = self
                .style
                .group
                .take()
                .filter(|gr| gr.graph == g && gr.layer == l && gr.primary == pr)
                .unwrap_or(Group {
                    graph: g,
                    layer: l,
                    primary: pr,
                    others: BTreeSet::new(),
                });
            if plot == pr {
                if let Some(&next) = grp.others.iter().next() {
                    grp.others.remove(&next);
                    grp.primary = next;
                    self.sel = Selection::Plot {
                        graph,
                        layer,
                        plot: next,
                    };
                }
            } else if !grp.others.remove(&plot) {
                grp.others.insert(plot);
            }
            self.style.group = (!grp.others.is_empty()).then_some(grp);
            self.style.note = None;
            return;
        }
        self.style.group = None;
        self.style.note = None;
        self.select_plot(graph, layer, plot);
    }

    /// Drops what no longer fits the selection: chosen plots of another selection, a note.
    pub fn style_sync(&mut self) {
        let keep = match (&self.style.group, &self.sel) {
            (Some(g), Selection::Plot { graph, layer, plot }) => {
                g.graph == *graph && g.layer == *layer && g.primary == *plot
            }
            _ => false,
        };
        if !keep {
            self.style.group = None;
        }
        if !matches!(self.sel, Selection::Plot { .. }) {
            self.style.edit = None;
        }
    }

    /// After undo or redo: a selected plot that is gone is no longer selected.
    pub fn style_undone(&mut self) {
        self.style.edit = None;
        self.style.note = None;
        let gone = match self.sel {
            Selection::Plot { graph, layer, plot } => !matches!(
                self.window(graph),
                Some(Window::Graph(g)) if g.layers.get(layer).is_some_and(|l| plot < l.plots.len())
            ),
            _ => false,
        };
        if gone {
            self.sel = Selection::None;
        }
        self.style_sync();
    }

    // -- running a choice -----------------------------------------------------------------------

    /// Applies `f` to every plot the choice reaches, as one undoable step. Plots that refuse
    /// are left alone and named in the note.
    pub(crate) fn style_run(
        &mut self,
        prop: Prop,
        no_line: bool,
        what: &str,
        f: &dyn Fn(&mut PlotStyle, PlotKind),
    ) {
        let Some(t) = self.style_targets() else {
            return;
        };
        let (row, layer) = (t.row, t.layer);
        let mut edits = Vec::new();
        let mut skipped: Vec<(String, String)> = Vec::new();
        let mut names = Vec::new();
        for &pi in &t.plots {
            let plot = t.plot(pi);
            let at = self.style_where(&t, pi);
            let why = if no_line {
                ps::no_line_refusal(&at, plot)
            } else {
                ps::refusal(prop, &at, plot)
            };
            if let Some(w) = why {
                skipped.push((plot.y.column.clone(), w));
                continue;
            }
            let mut after = plot.style.clone();
            f(&mut after, plot.kind);
            if after != plot.style {
                names.push(plot.y.column.clone());
                edits.push(PlotEdit::Style {
                    plot: pi,
                    before: Box::new(plot.style.clone()),
                    after: Box::new(after),
                });
            }
        }
        let who = match names.len() {
            0 | 1 => names.first().cloned().unwrap_or_default(),
            n => format!("{n} plots"),
        };
        let note = (!skipped.is_empty()).then(|| {
            let (n, why) = &skipped[0];
            let more = if skipped.len() > 1 {
                format!(" and {} more", skipped.len() - 1)
            } else {
                String::new()
            };
            format!("Not changed for {n}{more}: {}.", first_sentence(why))
        });
        self.style_commit(row, layer, edits, &format!("{what} of {who}"), note);
    }

    pub(crate) fn style_commit(
        &mut self,
        row: usize,
        layer: usize,
        edits: Vec<PlotEdit>,
        label: &str,
        note: Option<String>,
    ) -> bool {
        self.style.note = note;
        if edits.is_empty() {
            return false;
        }
        let cmd = Command {
            tree: None,
            label: label.to_string(),
            changes: Vec::new(),
            fit: None,
            sheet: None,
            graph: None,
            style: Some(Box::new(StyleChange {
                graph: row,
                layer,
                edits,
            })),
        };
        let mut store = ProjectAxes {
            project: &mut self.project,
            rows: &self.rows,
            fits: &mut self.fits,
        };
        self.history.run(&mut store, cmd);
        self.relayout(&[row]);
        self.flash = Some(label.to_string());
        true
    }

    /// Changes every target plot to type `to`, one undoable step.
    pub(crate) fn style_kind(&mut self, to: PlotType) {
        let Some(t) = self.style_targets() else {
            return;
        };
        let (row, layer) = (t.row, t.layer);
        let mut edits = Vec::new();
        let mut skipped: Vec<(String, String)> = Vec::new();
        let mut names = Vec::new();
        for &pi in &t.plots {
            let plot = t.plot(pi);
            let at = self.style_where(&t, pi);
            if let Some(w) = ps::refusal(Prop::Kind, &at, plot) {
                skipped.push((plot.y.column.clone(), w));
                continue;
            }
            let after = ps::retype(plot.kind, &plot.style, to);
            if after != (plot.kind, plot.style.clone()) {
                names.push(plot.y.column.clone());
                edits.push(PlotEdit::Kind {
                    plot: pi,
                    before: Box::new((plot.kind, plot.style.clone())),
                    after: Box::new(after),
                });
            }
        }
        let who = match names.len() {
            0 | 1 => names.first().cloned().unwrap_or_default(),
            n => format!("{n} plots"),
        };
        let swapped = edits.iter().any(|e| {
            matches!(e, PlotEdit::Kind { before, after, .. }
                if (before.0 == PlotKind::Bar) != (after.0 == PlotKind::Bar))
        });
        let note = skipped
            .first()
            .map(|(n, why)| format!("Not changed for {n}: {}.", first_sentence(why)))
            .or_else(|| {
                swapped.then(|| {
                    "A bar plot runs its x values along the vertical axis: use Rescale on both axes."
                        .to_string()
                })
            });
        self.style_commit(
            row,
            layer,
            edits,
            &format!("Plot type {} of {who}", to.name()),
            note,
        );
    }

    fn style_color(&mut self, c: Rgba) {
        match self.color_part() {
            ColorOf::Symbols => {
                self.style_run(Prop::SymbolColor, false, "Symbol colour", &|s, _| {
                    let c = transparency::keeping(c, Some(s.symbol_color.unwrap_or(s.color)));
                    ps::set_symbol_color(s, c)
                })
            }
            ColorOf::Fill => self.style_run(Prop::Fill, false, "Fill colour", &|s, _| {
                s.fill = Some(transparency::keeping(c, s.fill))
            }),
            ColorOf::Errors => {
                self.style_run(Prop::ErrorBars, false, "Error bar colour", &|s, _| {
                    let line = s.color;
                    if let Some(e) = &mut s.error_bar {
                        e.color = (c != line).then_some(c);
                    }
                })
            }
            ColorOf::Labels => self.style_run(Prop::Labels, false, "Label colour", &|s, _| {
                if let Some(l) = &mut s.labels {
                    l.color = Some(c);
                }
            }),
            ColorOf::Line => self.style_run(Prop::Color, false, "Colour", &|s, k| {
                ps::set_color(s, k, transparency::keeping(c, Some(s.color)))
            }),
        }
    }

    fn style_edge_by(&mut self, d: f64) {
        self.style_run(Prop::Edge, false, "Symbol edge width", &move |s, _| {
            // The usual thin edge is where the stepper starts.
            let now = s.symbol_edge.unwrap_or(0.5);
            s.symbol_edge = Some(ps::quantize((now + d).clamp(0.25, s.symbol_size / 2.0)));
        });
    }

    /// The plot's x, y or error column moves to the column before or after in its sheet.
    fn style_column(&mut self, role: u8, by: isize) {
        let Some(t) = self.style_targets() else {
            return;
        };
        let (row, layer, pi) = (t.row, t.layer, t.plots[0]);
        let before = t.primary().clone();
        let current = match role {
            0 => before.x.clone(),
            1 => Some(before.y.clone()),
            _ => before.y_error.clone(),
        };
        let at = current.clone().unwrap_or_else(|| before.y.clone());
        let Some(book) = self.project.root.find_workbook(&at) else {
            return;
        };
        let Some(sheet) = book.sheets.iter().find(|s| s.name == at.sheet) else {
            return;
        };
        // X may also be none: the row number.
        let mut choices: Vec<Option<String>> = if role == 0 { vec![None] } else { Vec::new() };
        choices.extend(sheet.columns.iter().map(|c| Some(c.name.clone())));
        let now = current.as_ref().map(|c| c.column.clone());
        let i = choices.iter().position(|c| *c == now).unwrap_or(0);
        let n = choices.len() as isize;
        let next = choices[(i as isize + by).rem_euclid(n) as usize].clone();
        let to = next.map(|column| ColumnRef {
            column,
            ..at.clone()
        });
        let mut after = before.clone();
        match role {
            0 => after.x = to,
            1 => {
                let Some(y) = to else {
                    return;
                };
                // Origin's name of a plot is its y dataset's: book and column, and the sheet
                // from the second on.
                let k = book.sheets.iter().position(|s| s.name == y.sheet);
                after.name = match k {
                    Some(k) if k > 0 => format!("{}_{}@{}", book.name, y.column, k + 1),
                    _ => format!("{}_{}", book.name, y.column),
                };
                after.y = y;
            }
            _ => after.y_error = to,
        }
        // A column read without x keeps its own sampling interval.
        after.x_sampling = self.sampling_of(&after.y).filter(|_| after.x.is_none());
        let label = format!("Columns of {}", before.y.column);
        self.style_commit(
            row,
            layer,
            vec![PlotEdit::Data {
                plot: pi,
                before: Box::new(before),
                after: Box::new(after),
            }],
            &label,
            None,
        );
    }

    fn style_move(&mut self, by: isize) {
        let Some(t) = self.style_targets() else {
            return;
        };
        let (row, layer, from) = (t.row, t.layer, t.plots[0]);
        let Some(to) = from.checked_add_signed(by) else {
            return;
        };
        if to >= t.graph.layers[layer].plots.len() {
            return;
        }
        let label = format!("Draw order of {}", t.primary().y.column);
        if self.style_commit(row, layer, vec![PlotEdit::Move { from, to }], &label, None)
            && let Selection::Plot { plot, .. } = &mut self.sel
        {
            *plot = to;
        }
    }

    fn style_errors_by(&mut self, width: f64, cap: f64) {
        self.style_run(Prop::ErrorBars, false, "Error bar style", &move |s, _| {
            if let Some(e) = &mut s.error_bar {
                e.width = ps::quantize((e.width + width).clamp(0.0, ps::MAX_POINTS));
                e.cap = ps::quantize((e.cap + cap).clamp(0.0, ps::MAX_POINTS));
            }
        });
    }

    fn style_width_by(&mut self, d: f64) {
        self.style_run(Prop::Width, false, "Line width", &move |s, _| {
            ps::set_width(
                s,
                ps::quantize((s.line_width + d).clamp(0.0, ps::MAX_POINTS)),
            )
        });
    }

    fn style_size_by(&mut self, d: f64) {
        self.style_run(Prop::Size, false, "Symbol size", &move |s, _| {
            s.symbol_size = ps::quantize((s.symbol_size + d).clamp(0.0, ps::MAX_POINTS))
        });
    }

    pub(crate) fn style_hide(&mut self) {
        let Some(t) = self.style_targets() else {
            return;
        };
        let (row, layer) = (t.row, t.layer);
        let mut places: Vec<usize> = Vec::new();
        let mut skipped = Vec::new();
        for &pi in &t.plots {
            let plot = t.plot(pi);
            let at = self.style_where(&t, pi);
            match ps::hide_refusal_in(t.graph, &at, plot) {
                None => places.push(pi),
                Some(w) => skipped.push((plot.y.column.clone(), w)),
            }
        }
        places.sort_unstable_by(|a, b| b.cmp(a));
        // The legend and texts lose the lines that name the plots, the rest is renumbered.
        let before = crate::objects::Objects::of(&t.graph.layers[layer]);
        let after = places
            .iter()
            .fold(before.clone(), |o, &pi| o.without_plot(pi));
        let mut edits: Vec<PlotEdit> = Vec::new();
        if before != after {
            edits.push(PlotEdit::Objects {
                before: Box::new(before),
                after: Box::new(after),
            });
        }
        edits.extend(places.iter().map(|&pi| PlotEdit::Hide {
            plot: pi,
            was: Box::new(t.plot(pi).clone()),
        }));
        let who = match places.len() {
            1 => t.plot(places[0]).y.column.clone(),
            n => format!("{n} plots"),
        };
        let note = skipped
            .first()
            .map(|(n, w)| format!("Not hidden: {n}: {}.", first_sentence(w)));
        if self.style_commit(row, layer, edits, &format!("Hide {who}"), note) {
            self.sel = Selection::None;
            self.style.group = None;
        }
    }

    /// The plots a match reaches: the other chosen plots, else every other plot of the layer
    /// that is not the curve of a fit.
    fn match_targets(&self, t: &Targets<'_>) -> Vec<usize> {
        if t.plots.len() > 1 {
            return t.plots[1..].to_vec();
        }
        let l = &t.graph.layers[t.layer];
        (0..l.plots.len())
            .filter(|&i| i != t.plots[0] && !self.is_fit_curve(&l.plots[i]))
            .collect()
    }

    fn style_match(&mut self) {
        let Some(t) = self.style_targets() else {
            return;
        };
        let (row, layer) = (t.row, t.layer);
        let src = t.primary().clone();
        let mut edits = Vec::new();
        let mut left: Vec<(Prop, String)> = Vec::new();
        for pi in self.match_targets(&t) {
            let plot = t.plot(pi);
            let at = self.style_where(&t, pi);
            let mut after = plot.style.clone();
            for prop in MATCH {
                if ps::same(prop, &src.style, &after) {
                    continue;
                }
                match ps::refusal(prop, &at, plot) {
                    Some(why) => {
                        if !left.iter().any(|(p, _)| *p == prop) {
                            left.push((prop, why));
                        }
                    }
                    None => ps::copy(prop, plot.kind, &src.style, &mut after),
                }
            }
            // A plot that draws no line keeps its connection: only line plots take another.
            if !exodus_model::plotkind::draws_line(plot.kind) {
                after.connect = plot.style.connect;
            }
            if !at.file {
                after.fill = src.style.fill;
                after.hatch = src.style.hatch;
            }
            if after != plot.style {
                edits.push(PlotEdit::Style {
                    plot: pi,
                    before: Box::new(plot.style.clone()),
                    after: Box::new(after),
                });
            }
        }
        let n = edits.len();
        let note = (!left.is_empty()).then(|| {
            let parts: Vec<String> = left
                .iter()
                .map(|(p, w)| format!("{} ({})", p.name(), first_sentence(w).to_lowercase()))
                .collect();
            format!("Not copied: {}.", parts.join("; "))
        });
        let label = format!(
            "Match {} to {}",
            if n == 1 {
                "1 plot".to_string()
            } else {
                format!("{n} plots")
            },
            src.y.column
        );
        self.style_commit(row, layer, edits, &label, note);
        if n == 0 && self.style.note.is_none() {
            self.style.note = Some("The other plots already look like this one.".into());
        }
    }

    // -- the pointer ----------------------------------------------------------------------------

    /// A press in the inspector while a plot is selected. `true` when it hit a control.
    pub fn press_plot_style(&mut self, ins: Rect, pos: Point) -> bool {
        if !matches!(self.sel, Selection::Plot { .. }) {
            return false;
        }
        self.style_sync();
        if self.heat_selected() {
            // The tabs stay the plot's; the rest of the panel is the heatmap's.
            match self.style_ctl_at(ins, pos) {
                Some(c @ (Ctl::TabStyle | Ctl::TabFit | Ctl::TabProcess | Ctl::TabPeaks)) => {
                    self.style_do(c);
                    return true;
                }
                _ => return self.heat_press(ins, pos),
            }
        }
        let Some(ctl) = self.style_ctl_at(ins, pos) else {
            return false;
        };
        self.style_do(ctl);
        true
    }

    /// Carries out inspector control `ctl` on the selected plot: what a click on it does, and
    /// what the plot's context menu items do.
    pub(crate) fn style_do(&mut self, ctl: Ctl) {
        self.style.note = None;
        if let Some(why) = self.style_refusal(ctl) {
            self.style.note = Some(why);
            return;
        }
        let Some(t) = self.style_targets() else {
            return;
        };
        let primary = t.primary().style.clone();
        let used = self.style_used(t.graph);
        drop(t);
        match ctl {
            Ctl::TabStyle => self.style.tab = PlotTab::Style,
            Ctl::TabFit => self.style.tab = PlotTab::Fit,
            Ctl::TabProcess => self.style.tab = PlotTab::Process,
            Ctl::TabPeaks => self.style.tab = PlotTab::Peaks,
            Ctl::Kind(i) => {
                if let Some(&k) = PlotType::ALL.get(i) {
                    self.style_kind(k);
                }
            }
            Ctl::ColorOf(c) => self.style.color_of = c,
            Ctl::Swatch(i) => {
                if let Some(c) = COLORS.get(i) {
                    self.style_color(*c);
                }
            }
            Ctl::Used(i) => {
                if let Some(c) = used.get(i) {
                    self.style_color(*c);
                }
            }
            Ctl::Hex => {
                let c = self.color_part().shown(&primary);
                self.begin_style_edit(NumField::Hex, &hex(c));
            }
            Ctl::WMinus => self.style_width_by(-0.25),
            Ctl::WPlus => self.style_width_by(0.25),
            Ctl::WField => self.begin_style_edit(NumField::Width, &pts(primary.line_width)),
            Ctl::Dash(i) => {
                if let Some(&k) = LineKind::ALL.get(i) {
                    self.style_run(
                        Prop::Line,
                        k == LineKind::None,
                        "Line style",
                        &move |s, _| ps::set_line_kind(s, k),
                    );
                }
            }
            Ctl::Sym(i) => {
                if let Some(&sym) = ps::SYMBOLS.get(i) {
                    self.style_run(Prop::Symbol, false, "Symbol", &move |s, _| s.symbol = sym);
                }
            }
            Ctl::SMinus => self.style_size_by(-0.5),
            Ctl::SPlus => self.style_size_by(0.5),
            Ctl::SField => self.begin_style_edit(NumField::Size, &pts(primary.symbol_size)),
            Ctl::Filled => self.style_run(Prop::Hollow, false, "Symbol fill", &|s, _| {
                ps::set_hollow(s, false)
            }),
            Ctl::Hollow => self.style_run(Prop::Hollow, false, "Symbol fill", &|s, _| {
                ps::set_hollow(s, true)
            }),
            Ctl::Hide => self.style_hide(),
            Ctl::Match => self.style_match(),
            Ctl::EdgeMinus => self.style_edge_by(-0.25),
            Ctl::EdgePlus => self.style_edge_by(0.25),
            Ctl::ErrMinus => self.style_errors_by(-0.25, 0.0),
            Ctl::ErrPlus => self.style_errors_by(0.25, 0.0),
            Ctl::CapMinus => self.style_errors_by(0.0, -1.0),
            Ctl::CapPlus => self.style_errors_by(0.0, 1.0),
            Ctl::ColumnPrev(k) => self.style_column(k, -1),
            Ctl::ColumnNext(k) => self.style_column(k, 1),
            Ctl::Backward => self.style_move(-1),
            Ctl::Forward => self.style_move(1),
            // A slider is dragged (`transparency.rs`).
            Ctl::Alpha(_) => {}
            Ctl::Labels(c) => self.label_do(c),
            Ctl::Stat(s) => self.add_stat_line(s),
        }
    }

    fn begin_style_edit(&mut self, field: NumField, text: &str) {
        self.style.edit = Some(StyleEdit {
            field,
            edit: TextEdit::new(text),
        });
    }

    /// A click on a row of the graph inspector.
    pub fn press_inspector_row(&mut self, pos: Point, shift: bool) -> bool {
        let Some(graph) = self.ws.focused().current() else {
            return false;
        };
        if !matches!(
            self.sel,
            Selection::None
                | Selection::Plot { .. }
                | Selection::Axis { .. }
                | Selection::Object { .. }
        ) {
            return false;
        }
        let hit = self
            .style
            .hits
            .borrow()
            .iter()
            .find(|(b, _)| layout::contains(*b, pos))
            .map(|(_, h)| *h);
        match hit {
            Some(InsHit::Plot(layer, plot)) => {
                self.click_plot(graph, layer, plot, shift);
                true
            }
            Some(InsHit::Axis(layer, kind)) => {
                self.sel = Selection::Axis { graph, layer, kind };
                true
            }
            Some(InsHit::Hidden(layer, k)) => {
                self.show_hidden(graph, layer, k);
                true
            }
            None => false,
        }
    }

    // -- typing ---------------------------------------------------------------------------------

    /// Where the field being typed into is.
    pub fn style_field_box(&self) -> Option<Rect> {
        let e = self.style.edit.as_ref()?;
        let ins = self.chrome().inspector?;
        if let Some(panel) = self.plot_panel(ins) {
            return self.compact_field(&panel, e.field);
        }
        let pn = self.style_panel(self.detail_contents(ins))?;
        Some(match e.field {
            NumField::Hex => pn.hex,
            NumField::Width => pn.w[1],
            NumField::Size => pn.s[1],
        })
    }

    /// Puts the caret of the open field where `p` is.
    pub fn place_style_caret(&mut self, p: Point) {
        let Some(b) = self.style_field_box() else {
            return;
        };
        let Some(e) = self.style.edit.as_ref() else {
            return;
        };
        let left = if self.inspector_row().is_none() && e.field == NumField::Hex {
            30.0
        } else {
            9.0
        };
        let x = p.x - (b.x + left) + self.edit_scroll(&e.edit, b.width - left - 9.0);
        let ui = self.ui;
        if let Some(e) = self.style.edit.as_mut() {
            e.edit.place(x, &|s: &str| {
                ui.width(&paint::sans(s, 13.0, false, Color::BLACK))
            });
        }
    }

    /// Applies what was typed and closes the field. A value that is none says why under the
    /// controls.
    pub fn commit_style_edit(&mut self) {
        let Some(e) = self.style.edit.take() else {
            return;
        };
        let text = e.edit.text.clone();
        match e.field {
            NumField::Hex => match parse_hex(&text) {
                Ok(c) => self.style_color(c),
                Err(why) => self.style.note = Some(why),
            },
            NumField::Width => match parse_points(&text, "line width") {
                Ok(v) => self.style_run(Prop::Width, false, "Line width", &move |s, _| {
                    ps::set_width(s, v)
                }),
                Err(why) => self.style.note = Some(why),
            },
            NumField::Size => match parse_points(&text, "symbol size") {
                Ok(v) => self.style_run(Prop::Size, false, "Symbol size", &move |s, _| {
                    s.symbol_size = v
                }),
                Err(why) => self.style.note = Some(why),
            },
        }
        if !self.studio.traces.advanced {
            self.style_feedback()
        }
    }

    pub fn style_key(&mut self, text: &str, key: u16, mods: Modifiers) -> bool {
        if self.heat_key(text, key, mods) {
            return true;
        }
        let Some(e) = self.style.edit.as_mut() else {
            return false;
        };
        if mods.cmd && key == crate::view::KEY_Z {
            e.edit.revert();
            return true;
        }
        match e.edit.key(text, key, mods.shift, mods.cmd) {
            KeyOutcome::Edited => true,
            KeyOutcome::Ignored => false,
            KeyOutcome::Commit | KeyOutcome::Next { .. } => {
                self.commit_style_edit();
                true
            }
            KeyOutcome::Cancel => {
                self.style.edit = None;
                true
            }
        }
    }

    // -- drawing --------------------------------------------------------------------------------

    /// The two tabs of the plot inspector.
    pub fn draw_plot_tabs(&self, p: &mut Painter<'_>, ins: Rect) {
        let th = p.th;
        let y0 = ins.y + INSPECTOR_PAD;
        let x = ins.x + INSPECTOR_PAD;
        let w = ins.width - 2.0 * INSPECTOR_PAD;
        let ty = tabs_top(y0);
        let seg = r(x, ty, w, 24.0);
        p.round(crate::paint::inset(seg, -2.), 9., Some(th.inset), None);
        let half = w / 4.0;
        let tabs = [
            ("Style", PlotTab::Style),
            ("Fit", PlotTab::Fit),
            ("Process", PlotTab::Process),
            ("Peaks", PlotTab::Peaks),
        ];
        for (i, (name, tab)) in tabs.iter().enumerate() {
            let cell = r(x + i as f64 * half, ty, half, 24.0);
            let on = self.style.tab == *tab;
            crate::inspector::segment(p, crate::paint::inset(cell, 0.5), on, false);
            p.text(
                cell.x + half / 2.0,
                cell.y + 12.0,
                name,
                13.0,
                on,
                if on { th.text } else { th.muted },
                HAlign::Center,
            );
        }
    }

    /// The style tab: header, tabs and every control.
    pub fn draw_plot_style(&self, p: &mut Painter<'_>, ins: Rect) {
        if self.heat_selected() {
            return self.draw_heat_panel(p, ins);
        }
        self.draw_card_header(p, ins);
        self.draw_plot_tabs(p, ins);
        let (Some(t), Some(pn)) = (self.style_targets(), self.style_panel(ins)) else {
            return;
        };
        let th = p.th;
        let x = ins.x + INSPECTOR_PAD;
        let w = ins.width - 2.0 * INSPECTOR_PAD;
        let primary = t.primary();
        let st = &primary.style;
        let part = self.color_part();
        let shown_color = part.shown(st);
        let off = |c: Ctl| self.style_refusal(c).is_some();
        let veil = |p: &mut Painter<'_>, b: Rect, off: bool| {
            if off {
                p.round(b, 5.0, Some(with_alpha(th.side, 0.55)), None);
            }
        };
        let caption = |p: &mut Painter<'_>, y: f64, s: &str, extra: &str| {
            p.text(x, y + 8.0, s, 12.0, true, th.muted, HAlign::Left);
            if !extra.is_empty() {
                p.text(x + w, y + 8.0, extra, 11.0, false, th.muted, HAlign::Right);
            }
        };
        let n = t.plots.len();
        let extra = if n > 1 {
            format!("{n} plots")
        } else {
            String::new()
        };
        // Plot type.
        caption(p, pn.type_label, "Plot type", &extra);
        let current_type = PlotType::of(primary.kind, st);
        let type_off = off(Ctl::Kind(0));
        for (b, ty) in pn.types.iter().zip(PlotType::ALL) {
            let on = current_type == Some(ty);
            p.round(
                *b,
                5.0,
                Some(if on { th.soft } else { th.field }),
                Some(if on { th.accent } else { th.line }),
            );
            let ink = if type_off { th.muted } else { th.text };
            draw_type_icon(p, *b, ty, ink);
            veil(p, *b, type_off);
        }
        // Colour.
        caption(p, pn.color_label, "Color", &extra);
        if let Some(&(_, first)) = pn.color_of.first() {
            p.round(
                r(first.x, first.y, w, 24.0),
                6.0,
                Some(th.field),
                Some(th.line),
            );
            for &(c, b) in &pn.color_of {
                let (on, name) = (c == part, c.label());
                if on {
                    p.path(paint::round_path(b, 6.0), Some(th.accent), None);
                }
                p.text(
                    b.x + b.width / 2.0,
                    b.y + 12.0,
                    name,
                    12.0,
                    on,
                    if on { th.on_accent } else { th.text },
                    HAlign::Center,
                );
            }
        }
        let used = self.style_used(t.graph);
        let swatch = |p: &mut Painter<'_>, b: Rect, c: Rgba, on: bool, dim: bool| {
            if on {
                p.round(inset(b, -2.5), 5.0, None, Some(th.accent));
            }
            p.round(b, 3.5, Some(col(c.opaque())), Some(th.line));
            veil(p, b, dim);
        };
        let colour_off = off(Ctl::Swatch(0));
        for (b, c) in pn.palette.iter().zip(COLORS.iter()) {
            swatch(p, *b, *c, *c == shown_color.opaque(), colour_off);
        }
        for (b, c) in pn.used.iter().zip(&used) {
            swatch(p, *b, *c, *c == shown_color.opaque(), colour_off);
        }
        // The hex field.
        let hb = pn.hex;
        match &self.style.edit {
            Some(e) if e.field == NumField::Hex => {
                self.edit_box(p, hb, &e.edit, false);
            }
            _ => {
                p.round(hb, 6.0, Some(th.field), Some(th.line));
                p.round(
                    r(hb.x + 6.0, hb.y + 6.0, 16.0, 16.0),
                    3.5,
                    Some(col(shown_color.opaque())),
                    Some(th.line),
                );
                p.text(
                    hb.x + 30.0,
                    hb.y + 14.0,
                    &hex(shown_color),
                    13.0,
                    false,
                    th.text,
                    HAlign::Left,
                );
                veil(p, hb, colour_off);
            }
        }
        if let Some(&(_, first)) = pn.alpha.first() {
            caption(p, first.y - 18.0, "Transparency", "");
        }
        for &(part, b) in &pn.alpha {
            let value = self.plot_slider(primary.kind, st, part);
            let off = off(Ctl::Alpha(part));
            let mut name = part.name().to_string();
            name[..1].make_ascii_uppercase();
            transparency::draw(p, b, &name, value, off);
        }
        caption(p, pn.labels.0, "Point labels", "");
        let labels_off = off(Ctl::Labels(LabelCtl::From(1)));
        labels::draw(p, &pn.labels.1, st, labels_off);
        caption(p, pn.stats.0, "Reference line", "");
        for &(s, b) in &pn.stats.1 {
            let ink = if off(Ctl::Stat(s)) {
                p.th.muted
            } else {
                p.th.text
            };
            segment(p, b, false, false);
            short(p, b, s.label(), 12.0, false, ink, HAlign::Center);
        }
        // Line.
        caption(p, pn.line_label, "Line", "");
        let line_off = off(Ctl::WField);
        self.draw_stepper(p, &pn.w, &pts(st.line_width), NumField::Width, line_off);
        let current = ps::line_kind(st);
        for (i, (b, k)) in pn.dashes.iter().zip(LineKind::ALL).enumerate() {
            let dim = off(Ctl::Dash(i));
            p.round(
                *b,
                5.0,
                Some(if Some(k) == current {
                    th.soft
                } else {
                    th.field
                }),
                Some(if Some(k) == current {
                    th.accent
                } else {
                    th.line
                }),
            );
            let ink = if dim { th.muted } else { th.text };
            let cy = b.y + b.height / 2.0;
            if k == LineKind::None {
                let c = Point {
                    x: b.x + b.width / 2.0,
                    y: cy,
                };
                p.line(
                    Point {
                        x: c.x - 4.0,
                        y: cy - 4.0,
                    },
                    Point {
                        x: c.x + 4.0,
                        y: cy + 4.0,
                    },
                    stroke(ink, 1.2),
                );
                p.line(
                    Point {
                        x: c.x - 4.0,
                        y: cy + 4.0,
                    },
                    Point {
                        x: c.x + 4.0,
                        y: cy - 4.0,
                    },
                    stroke(ink, 1.2),
                );
            } else {
                let dash = k.code().map_or_else(Vec::new, |c| ps::dash_for(c, 1.5));
                p.line(
                    Point {
                        x: b.x + 4.0,
                        y: cy,
                    },
                    Point {
                        x: b.x + b.width - 4.0,
                        y: cy,
                    },
                    Stroke {
                        dash,
                        ..stroke(ink, 1.5)
                    },
                );
            }
            veil(p, *b, dim);
        }
        // Symbol.
        caption(p, pn.symbol_label, "Symbol", "");
        let sym_off = off(Ctl::Sym(0));
        for (b, sym) in pn.symbols.iter().zip(ps::SYMBOLS) {
            let on = st.symbol == sym;
            p.round(
                *b,
                5.0,
                Some(if on { th.soft } else { th.field }),
                Some(if on { th.accent } else { th.line }),
            );
            let c = Point {
                x: b.x + b.width / 2.0,
                y: b.y + b.height / 2.0,
            };
            let ink = if sym_off { th.muted } else { th.text };
            if sym == exodus_model::Symbol::None {
                p.circle(c, 5.0, None, Some(stroke(ink, 1.0)));
                p.line(
                    Point {
                        x: c.x - 4.0,
                        y: c.y + 4.0,
                    },
                    Point {
                        x: c.x + 4.0,
                        y: c.y - 4.0,
                    },
                    stroke(ink, 1.0),
                );
            } else {
                let ink_rgba = Rgba(ink.r, ink.g, ink.b, 255);
                let preview = PlotStyle {
                    symbol: sym,
                    symbol_size: 9.0,
                    symbol_hollow: st.symbol_hollow,
                    ..PlotStyle::default()
                };
                let items = exodus_plot::symbol_items(&preview, ink_rgba, c);
                p.document(&items, 1.0, 0.0, 0.0);
            }
            veil(p, *b, sym_off);
        }
        let size_off = off(Ctl::SField);
        self.draw_stepper(p, &pn.s, &pts(st.symbol_size), NumField::Size, size_off);
        let hollow_off = off(Ctl::Hollow);
        for (b, name, on) in [
            (pn.fills[0], "Filled", !st.symbol_hollow),
            (pn.fills[1], "Hollow", st.symbol_hollow),
        ] {
            p.round(
                b,
                5.0,
                Some(if on { th.soft } else { th.field }),
                Some(if on { th.accent } else { th.line }),
            );
            p.text(
                b.x + b.width / 2.0,
                b.y + 13.0,
                name,
                12.0,
                on,
                th.text,
                HAlign::Center,
            );
            veil(p, b, hollow_off);
        }
        if let Some((at, b)) = pn.edge {
            caption(p, at, "Symbol edge", "");
            let value = st.symbol_edge.map_or_else(|| "Thin".to_string(), pts);
            self.draw_steps(p, &b, &value, off(Ctl::EdgePlus));
        }
        if let (Some((at, a, b)), Some(e)) = (pn.errors, st.error_bar) {
            caption(p, at, "Error bars: width, cap", "");
            self.draw_steps(p, &a, &pts(e.width), off(Ctl::ErrPlus));
            self.draw_steps(p, &b, &pts(e.cap), off(Ctl::CapPlus));
        }
        let (at, rows) = &pn.data;
        caption(p, *at, "Columns", "");
        let columns = [
            primary.x.as_ref().map_or("Row number", |c| &c.column),
            &primary.y.column,
            primary.y_error.as_ref().map_or("", |c| &c.column),
        ];
        let data_off = off(Ctl::ColumnNext(0));
        for (i, b) in rows.iter().enumerate() {
            p.text(
                b[0].x - 44.0,
                b[0].y + 13.0,
                ["X", "Y", "Error"][i],
                12.0,
                false,
                th.muted,
                HAlign::Left,
            );
            self.draw_steps(p, b, columns[i], data_off);
        }
        let (at, order) = &pn.order;
        caption(p, *at, "Draw order", "");
        for (b, name, c) in [
            (order[0], "Backward", Ctl::Backward),
            (order[1], "Forward", Ctl::Forward),
        ] {
            p.round(b, 5.0, Some(th.field), Some(th.line));
            p.text(
                b.x + b.width / 2.0,
                b.y + 13.0,
                name,
                12.0,
                false,
                th.text,
                HAlign::Center,
            );
            veil(p, b, off(c));
        }
        // Actions.
        for (b, name, c) in [
            (pn.hide, "Hide plot", Ctl::Hide),
            (
                pn.matchb,
                if n > 1 {
                    "Match chosen"
                } else {
                    "Match others"
                },
                Ctl::Match,
            ),
        ] {
            let dim = off(c);
            p.round(b, 6.0, Some(th.field), Some(th.line));
            p.text(
                b.x + b.width / 2.0,
                b.y + 14.0,
                name,
                12.0,
                false,
                th.text,
                HAlign::Center,
            );
            veil(p, b, dim);
        }
        // What the last choice did not do, or the hint.
        let (text, ink) = match &self.style.note {
            Some(n) => (n.clone(), th.warn),
            None if n == 1 => (
                "Shift-click another plot to change several at once.".to_string(),
                th.muted,
            ),
            None => (
                "Shift-click a plot to add it or take it out.".to_string(),
                th.muted,
            ),
        };
        for (i, l) in crate::interact::note_lines(&text, w).iter().enumerate() {
            p.text(
                x,
                pn.note.y + 8.0 + i as f64 * layout::NOTE_LINE,
                l,
                11.0,
                false,
                ink,
                HAlign::Left,
            );
        }
    }

    /// A stepper whose value is not typed.
    fn draw_steps(&self, p: &mut Painter<'_>, b: &[Rect; 3], value: &str, off: bool) {
        let th = p.th;
        for (i, rect) in b.iter().enumerate() {
            p.round(*rect, 5.0, Some(th.field), Some(th.line));
            let (text, size) = match i {
                0 => ("-", 15.0),
                1 => (value, 13.0),
                _ => ("+", 15.0),
            };
            p.text(
                rect.x + rect.width / 2.0,
                rect.y + 13.0,
                text,
                size,
                false,
                th.text,
                HAlign::Center,
            );
            if off {
                p.round(*rect, 5.0, Some(with_alpha(th.side, 0.55)), None);
            }
        }
    }

    fn draw_stepper(
        &self,
        p: &mut Painter<'_>,
        b: &[Rect; 3],
        value: &str,
        field: NumField,
        off: bool,
    ) {
        let th = p.th;
        for (rect, glyph) in [(b[0], "-"), (b[2], "+")] {
            p.round(rect, 5.0, Some(th.field), Some(th.line));
            p.text(
                rect.x + rect.width / 2.0,
                rect.y + 13.0,
                glyph,
                15.0,
                false,
                th.text,
                HAlign::Center,
            );
        }
        match &self.style.edit {
            Some(e) if e.field == field => self.edit_box(p, b[1], &e.edit, false),
            _ => {
                p.round(b[1], 5.0, Some(th.field), Some(th.line));
                p.text(
                    b[1].x + b[1].width / 2.0,
                    b[1].y + 13.0,
                    value,
                    13.0,
                    false,
                    th.text,
                    HAlign::Center,
                );
            }
        }
        if off {
            for rect in b {
                p.round(*rect, 5.0, Some(with_alpha(th.side, 0.55)), None);
            }
        }
    }
}
