//! Plot edits of a file's own graphs beyond a colour or a width: the type of a plot, how its line
//! is drawn, open symbols, a plot added from two worksheet columns, a plot hidden and shown
//! (`docs/format/plots.md`, `docs/saving.md`, "Plot edits").
//!
//! Every edit patches the curve header bytes the reader derives the field from, and the model of
//! the edited project is the style the reader derives from the patched bytes
//! ([`crate::graph::derive_plot_style`]), so what is written and what is read back cannot
//! drift. The rule the window follows ([`exodus_model::plotkind::restyle_for_kind`]) must give
//! the same style, else the edit is refused (never written wrongly).

use super::structure::{NewCurve, Obj};
use super::*;
use crate::fields::Fields;
use crate::graph::{connect_of, derive_plot_style, renumber_legend};
use crate::records::Record;
use exodus_model::plotkind::{
    CHANGEABLE, changes_type, draws_fill, draws_line, draws_symbols, restyle_for_kind,
};
use exodus_model::{AreaFill, ColumnRef, Connect, ErrorBar, LabelFrom, Plot, PlotStyle};

/// Curve header: the line connection (code of `connect_of`), the x dataset, the plot's row range
/// (begin, end), the symbol interior, the inside colour and edge of an open symbol, the fill of a
/// column, its pattern, the plot's offset.
const CONNECTION: usize = 0x11;
pub(super) const CURVE_X: usize = 0x23;
const ROWS_BEGIN: usize = 0x07;
const ROWS_END: usize = 0x0B;
const SYMBOL_INSIDE: usize = 0x12E;
const FILL_COLOUR: usize = 0xC2;

/// The kinds whose fill the reader takes from [`FILL_COLOUR`] and this writer sets.
pub fn has_fill_field(kind: PlotKind) -> bool {
    matches!(
        kind,
        PlotKind::Column | PlotKind::Bar | PlotKind::StackedColumn | PlotKind::Box
    )
}

fn rounded(e: ErrorBar) -> (i64, i64, Option<Rgba>, Option<AreaFill>) {
    let r = |v: f64| (v * 1e6).round() as i64;
    (r(e.width), r(e.cap), e.color, e.band)
}
const FILL_PATTERN: usize = 0xCE;
const Y_OFFSET: usize = 0x1CA;
const X_OFFSET: usize = 0x1AA;
/// Curve header: bit 0x10 marks a follower of a plot group (`docs/format/plots.md`).
const GROUP_FLAGS: usize = 0x06;
const GROUP_FOLLOWER: u8 = 0x10;
const Y_FACTOR: usize = 0x1C2;
/// What a column's connection byte holds when the file has no column to copy it from: the
/// value 86 of the corpus's 161 columns store (the other 75 store 0x60).
const COLUMN_CONNECTION: u8 = 0x61;
/// Interior codes: 0 solid, 1 open.
const INTERIOR_SOLID: u8 = 0;
const INTERIOR_OPEN: u8 = 1;

/// The curve type Origin stores for a plot type.
pub(in crate::write) fn type_code(kind: PlotKind) -> Option<u8> {
    Some(match kind {
        PlotKind::Line => 200,
        PlotKind::Scatter => 201,
        PlotKind::LineSymbol => 202,
        PlotKind::Column => 203,
        PlotKind::Area => 204,
        PlotKind::Bar => 215,
        _ => return None,
    })
}

fn connect_code(c: Connect) -> u8 {
    match c {
        Connect::NoLine => 0,
        Connect::Straight => 1,
        Connect::Segments2 => 2,
        Connect::Segments3 => 3,
        Connect::BSpline => 8,
        Connect::Spline => 9,
        Connect::StepHorizontal => 11,
        Connect::StepVertical => 12,
        Connect::StepHorizontalCenter => 13,
        Connect::StepVerticalCenter => 14,
        Connect::Bezier => 15,
        Connect::Akima => 10,
    }
}

/// The size and dash scaling the reader applies after it derives a style.
fn scaled(mut st: PlotStyle, f: f64) -> PlotStyle {
    if f != 1.0 {
        st.line_width *= f;
        st.symbol_size *= f;
        st.symbol_edge = st.symbol_edge.map(|e| e * f);
        for d in &mut st.dash {
            *d *= f;
        }
        if let Some(l) = &mut st.drop_lines {
            l.width *= f;
            for d in &mut l.dash {
                *d *= f;
            }
        }
    }
    st
}

/// The first difference between two styles, named, or `None`.
fn style_diff(a: &PlotStyle, b: &PlotStyle) -> Option<&'static str> {
    let near = |x: f64, y: f64| (x - y).abs() < 1e-9;
    if a.color != b.color {
        Some("colour")
    } else if !near(a.line_width, b.line_width) {
        Some("line width")
    } else if a.symbol != b.symbol {
        Some("symbol")
    } else if !near(a.symbol_size, b.symbol_size) {
        Some("symbol size")
    } else if a.symbol_hollow != b.symbol_hollow {
        Some("open symbols")
    } else if a.dash.len() != b.dash.len() || a.dash.iter().zip(&b.dash).any(|(x, y)| !near(*x, *y))
    {
        Some("dashes")
    } else if a.connect != b.connect {
        Some("line connection")
    } else if a.fill != b.fill {
        Some("fill")
    } else if a.area != b.area {
        Some("area fill")
    } else if a.drop_lines != b.drop_lines {
        Some("drop lines")
    } else if a.column_width.map(|w| (w * 1e4).round()) != b.column_width.map(|w| (w * 1e4).round())
    {
        Some("column width")
    } else if a.symbol_color != b.symbol_color {
        Some("symbol colour")
    } else if a.symbol_fill != b.symbol_fill {
        Some("symbol inside")
    } else if a.symbol_edge.map(|e| (e * 1e6).round()) != b.symbol_edge.map(|e| (e * 1e6).round()) {
        Some("symbol edge")
    } else if a.error_bar.map(rounded) != b.error_bar.map(rounded) {
        Some("error bar style")
    } else if a.hatch != b.hatch {
        Some("pattern")
    } else {
        None
    }
}

impl ProjectEdit {
    /// The style the reader derives from a curve header of type `kind`.
    fn derived_style(&self, h: &[u8], kind: PlotKind, f: f64) -> Result<PlotStyle> {
        let rec = Record::new(h.to_vec());
        let fields = Fields::new(&rec, "curve header");
        let st = derive_plot_style(&fields, kind, &mut |_| {})
            .map_err(|_| refuse("the curve header is too short to hold a plot style"))?;
        Ok(scaled(st, f))
    }

    /// The model plot at `plot`, cloned, with the refusals every plot edit here shares.
    fn editable_plot(&self, graph: WindowId, layer: usize, plot: usize) -> Result<Plot> {
        let (_, l) = self.graph_layer(graph, layer)?;
        let p = l
            .plots
            .get(plot)
            .ok_or_else(|| refuse(format!("the layer has no plot {}", plot + 1)))?;
        if p.function.is_some() {
            return Err(refuse(
                "a function plot has no worksheet data to edit this of",
            ));
        }
        if !p.style.points.is_empty() {
            return Err(refuse(
                "points of this plot have styles of their own that follow its type; not written yet",
            ));
        }
        Ok(p.clone())
    }

    /// A curve of type `code` in the file (any graph), for the bytes Origin stores for that type.
    fn curve_of_type(&self, wi: usize, code: u8) -> Option<&[u8]> {
        let order = std::iter::once(wi).chain((0..self.graph.windows.len()).filter(|&w| w != wi));
        for w in order {
            for l in &self.graph.windows[w].layers {
                for c in &l.curves {
                    if c.header.payload.get(CURVE_TYPE) == Some(&code) {
                        return Some(&c.header.payload);
                    }
                }
            }
        }
        None
    }

    // -- the type of a plot --------------------------------------------------------------------

    /// Changes a plot's type: line, scatter, line and symbol, column, bar, area. The curve type
    /// byte changes, and the fields the reader derives the new type's style from are set so that
    /// the plot keeps its colour, width and dashes ([`restyle_for_kind`]): the colour in both
    /// colour fields, the connection, the symbol shape of a plot that begins to draw symbols,
    /// the fill of a column or bar.
    pub fn set_plot_kind(
        &mut self,
        graph: WindowId,
        layer: usize,
        plot: usize,
        to: PlotKind,
    ) -> Result<()> {
        let (wi, ci, mut h, from, f) = self.plot_curve(graph, layer, plot)?;
        // A stacked column is a column plot with the stack bit (203) or a type of its own (213).
        let from_code = match h.get(CURVE_TYPE) {
            Some(&c @ (203 | 213)) if from == PlotKind::StackedColumn => Some(c),
            _ => type_code(from),
        };
        let (Some(from_code), Some(to_code)) = (from_code, type_code(to)) else {
            return Err(refuse(
                "only line, scatter, line and symbol, column, bar and area plots change their type",
            ));
        };
        if from == to {
            return Ok(());
        }
        debug_assert!(changes_type(from) && CHANGEABLE.contains(&to));
        let p = self.editable_plot(graph, layer, plot)?;
        if h.len() <= SYMBOL_EDGE || h.len() < FILL_PATTERN + 1 {
            return Err(refuse(
                "the curve header is too short to change the plot type",
            ));
        }
        let mut want = restyle_for_kind(&p.style, from, to);
        let rgb = rgb_field(want.color)?;
        if h.get(CURVE_TYPE) != Some(&from_code) {
            return Err(refuse("the curve's type is not the one the model shows"));
        }
        h[CURVE_TYPE] = to_code;
        // A header may ask for value labels the old type does not show and the new one would.
        if p.style.labels.is_none() {
            crate::graph_labels::clear(&mut h);
        }
        // Other types use these bits for other things; only a stack's own are cleared.
        if from == PlotKind::StackedColumn {
            crate::graph_area::put_stacked(&mut h, false, false);
        }
        put(&mut h, LINE_COLOUR, &rgb, "line colour")?;
        put(&mut h, SYMBOL_COLOUR, &rgb, "symbol colour")?;
        // The connection: a scatter plot stores none, a line keeps its own, a column what the
        // file's columns store.
        if to == PlotKind::Scatter {
            h[CONNECTION] = 0;
        } else if draws_line(to) {
            if !draws_line(from) {
                h[CONNECTION] = 1;
            }
        } else {
            let own = self
                .curve_of_type(wi, to_code)
                .and_then(|c| c.get(CONNECTION))
                .copied();
            h[CONNECTION] = own.unwrap_or(COLUMN_CONNECTION);
        }
        // Symbols: a plot that begins to draw them gets squares, an open one with the automatic
        // inside and edge; one that stops keeps the shape, but Origin stores 0 for lines.
        if draws_symbols(to) && !draws_symbols(from) {
            h[SYMBOL_SHAPE] = symbol_code(Symbol::Square, 0);
            if matches!(h[SYMBOL_INTERIOR], 1..=7) {
                put(
                    &mut h,
                    SYMBOL_INSIDE,
                    &[0xF7, 0xFF, 0xFF, 0xFF],
                    "symbol inside",
                )?;
                h[SYMBOL_EDGE] = 0xFF;
            }
        } else if !draws_symbols(to) && matches!(to, PlotKind::Line | PlotKind::Area) {
            h[SYMBOL_SHAPE] = 0;
        }
        // The fill of columns and bars, plain.
        if draws_fill(to) && !draws_fill(from) {
            crate::graph_area::put_column_width(&mut h, None);
            want.column_width = None;
            let fill = want.fill.map_or(Ok(rgb), rgb_field)?;
            put(&mut h, FILL_COLOUR, &fill, "fill colour")?;
            if !matches!(h[FILL_PATTERN], 0 | 1 | 4) {
                h[FILL_PATTERN] = 0;
            }
        }
        if draws_line(to) || draws_symbols(to) {
            if to == PlotKind::Area && want.area.is_none() {
                want.area = Some(crate::graph_area::DEFAULT_AREA);
            }
            crate::graph_area::put_area(&mut h, want.area, rgb_field)?;
            // The header keeps the drop lines' own unscaled size; only the switch can go.
            if want.drop_lines.is_none() {
                crate::graph_area::put_drop_lines(&mut h, None, rgb_field)?;
            }
        }
        let mut got = self.derived_style(&h, to, f)?;
        // The labels are read apart from the style; the new type reads the same bytes anew.
        if let Some(old) = &p.style.labels {
            let column = match &old.from {
                LabelFrom::Column(c) => Some(c.clone()),
                _ => None,
            };
            let data = self.graph.payload(GRec::CurveData(wi, layer, ci));
            let data = data.unwrap_or_default();
            crate::graph_labels::apply(&h, data, None, column, to, &mut got);
        }
        if let Some(what) = style_diff(&got, &want) {
            return Err(refuse(format!(
                "the {what} of this plot would not read back as the window shows it after the type change"
            )));
        }
        // The layer's axes in Origin's automatic colour follow the first plot's colour.
        let auto = if plot == 0 && want.color != p.style.color {
            Some(self.auto_axis_colours(graph, wi, layer)?)
        } else {
            None
        };
        self.patch(graph, GRec::Curve(wi, layer, ci), h);
        let l = self.layer_mut(graph, layer);
        l.plots[plot].kind = to;
        l.plots[plot].style = got;
        if let Some(auto) = auto {
            let color = want.color;
            follow_first_plot(l, auto, color);
        }
        Ok(())
    }

    // -- the line ------------------------------------------------------------------------------

    /// Sets how a line, line and symbol or area plot's line runs from point to point: no line,
    /// straight, steps, splines.
    pub fn set_plot_connect(
        &mut self,
        graph: WindowId,
        layer: usize,
        plot: usize,
        connect: Connect,
    ) -> Result<()> {
        let (wi, ci, mut h, kind, f) = self.plot_curve(graph, layer, plot)?;
        if !draws_line(kind) {
            return Err(refuse(
                "only line, line and symbol and area plots draw a line; change the plot type first",
            ));
        }
        let code = connect_code(connect);
        debug_assert_eq!(connect_of(code), Some(connect));
        put(&mut h, CONNECTION, &[code], "line connection")?;
        let got = self.derived_style(&h, kind, f)?;
        if got.connect != connect {
            return Err(refuse("the line connection would not read back"));
        }
        self.patch(graph, GRec::Curve(wi, layer, ci), h);
        self.layer_mut(graph, layer).plots[plot].style.connect = connect;
        Ok(())
    }

    // -- open symbols --------------------------------------------------------------------------

    /// Makes a plot's symbols open (hollow) or solid. Opening gives them the automatic inside
    /// and the usual thin edge; the symbol colour is the edge's.
    pub fn set_plot_hollow(
        &mut self,
        graph: WindowId,
        layer: usize,
        plot: usize,
        hollow: bool,
    ) -> Result<()> {
        let (wi, ci, mut h, kind, f) = self.plot_curve(graph, layer, plot)?;
        if !draws_symbols(kind) {
            return Err(refuse(
                "only scatter and line and symbol plots draw symbols; change the plot type first",
            ));
        }
        let p = self.editable_plot(graph, layer, plot)?;
        if h.len() <= SYMBOL_EDGE {
            return Err(refuse("the curve header is too short for an open symbol"));
        }
        let now = matches!(h[SYMBOL_INTERIOR], 1..=7);
        if now == hollow {
            return Ok(());
        }
        if hollow {
            h[SYMBOL_INTERIOR] = INTERIOR_OPEN;
            put(
                &mut h,
                SYMBOL_INSIDE,
                &[0xF7, 0xFF, 0xFF, 0xFF],
                "symbol inside",
            )?;
            h[SYMBOL_EDGE] = 0xFF;
        } else {
            h[SYMBOL_INTERIOR] = INTERIOR_SOLID;
        }
        let got = self.derived_style(&h, kind, f)?;
        if got.symbol_hollow != hollow
            || got.symbol_fill.is_some()
            || got.symbol_edge.is_some()
            || got.symbol != p.style.symbol
        {
            return Err(refuse("the symbols would not read back as asked"));
        }
        self.patch(graph, GRec::Curve(wi, layer, ci), h);
        let st = &mut self.layer_mut(graph, layer).plots[plot].style;
        st.symbol_hollow = hollow;
        st.symbol_fill = None;
        st.symbol_edge = None;
        Ok(())
    }

    // -- fill, symbol edge, error bars -----------------------------------------------------------

    /// Sets the fill of columns, bars and boxes (curve header 0xC2).
    pub fn set_plot_fill(
        &mut self,
        graph: WindowId,
        layer: usize,
        plot: usize,
        color: Rgba,
    ) -> Result<()> {
        let (wi, ci, mut h, kind, _) = self.plot_curve(graph, layer, plot)?;
        if !has_fill_field(kind) {
            return Err(refuse(
                "only columns, bars and box charts have a fill colour that is written",
            ));
        }
        let p = self.editable_plot(graph, layer, plot)?;
        if !p.style.points.is_empty() {
            return Err(refuse(
                "points of this plot have fills of their own; not written yet",
            ));
        }
        if crate::graph_fill::takes_series_colour(&h, kind, p.style.box_form) {
            return Err(refuse(
                "this plot is drawn in the colour of its group; change the plot colour",
            ));
        }
        if !crate::graph_area::put_fill(&mut h, color, rgb_field)? {
            return Err(refuse("the curve header is too short for a fill colour"));
        }
        // An automatic outline reads as the fill, so the plot's colour may follow.
        let got = self.derived_style(&h, kind, 1.0)?;
        self.patch(graph, GRec::Curve(wi, layer, ci), h);
        let st = &mut self.layer_mut(graph, layer).plots[plot].style;
        st.fill = got.fill;
        st.color = got.color;
        Ok(())
    }

    /// Sets the edge width of open symbols in points. The file stores it in percent of half
    /// the symbol size (byte 0x136), so the project holds the nearest width that reads back.
    pub fn set_plot_symbol_edge(
        &mut self,
        graph: WindowId,
        layer: usize,
        plot: usize,
        width: f64,
    ) -> Result<()> {
        let (wi, ci, mut h, kind, f) = self.plot_curve(graph, layer, plot)?;
        let p = self.editable_plot(graph, layer, plot)?;
        if !draws_symbols(kind) || !p.style.symbol_hollow || h.len() <= SYMBOL_EDGE {
            return Err(refuse("only open symbols have an edge width"));
        }
        if p.style.symbol_size <= 0.0 || width.is_nan() || width <= 0.0 {
            return Err(refuse(
                "a symbol edge and its symbol must be wider than 0 pt",
            ));
        }
        let drawn = f64::from(u16_at(&h, SYMBOL_SIZE).unwrap_or(0)) / 500.0 * f;
        h[SYMBOL_EDGE] = (width * 200.0 / drawn).round().clamp(1.0, 100.0) as u8;
        let got = self.derived_style(&h, kind, f)?.symbol_edge;
        self.patch(graph, GRec::Curve(wi, layer, ci), h);
        self.layer_mut(graph, layer).plots[plot].style.symbol_edge = got;
        Ok(())
    }

    /// Sets width, cap length and colour of a plot's error bars, x and y alike.
    pub fn set_plot_error_bars(
        &mut self,
        graph: WindowId,
        layer: usize,
        plot: usize,
        to: ErrorBar,
    ) -> Result<()> {
        let (wi, ci, h, _, f) = self.plot_curve(graph, layer, plot)?;
        let yid = u16_at(&h, CURVE_Y).unwrap_or(0);
        let raw = |v: f64| {
            let r = (v / f * 500.0).round();
            (0.0..=65535.0)
                .contains(&r)
                .then(|| (r as u16).to_le_bytes())
                .ok_or_else(|| refuse("an error bar size must be between 0 and 131 pt"))
        };
        let (width, cap) = (raw(to.width)?, raw(to.cap)?);
        let colour = match to.color {
            Some(c) => rgb_field(c)?,
            None => [0xF7, 0xFF, 0xFF, 0xFF],
        };
        let bars: Vec<usize> = (0..self.graph.windows[wi].layers[layer].curves.len())
            .filter(|&c| {
                c != ci
                    && self
                        .graph
                        .payload(GRec::Curve(wi, layer, c))
                        .is_some_and(|b| {
                            b.get(CURVE_TYPE).is_some_and(|t| is_error_bar(*t))
                                && u16_at(b, CURVE_X) == Some(yid)
                        })
            })
            .collect();
        if bars.is_empty() {
            return Err(refuse("the plot has no error bars"));
        }
        let drawn = self.graph_layer(graph, layer)?.1.clone();
        if drawn.plots.iter().enumerate().any(|(k, p)| {
            k != plot && p.y == drawn.plots[plot].y && (p.x_error.is_some() || p.y_error.is_some())
        }) {
            return Err(refuse(
                "another plot of the same data has error bars, and the file does not say which are whose",
            ));
        }
        let mut patched = Vec::new();
        for &c in &bars {
            let loc = GRec::Curve(wi, layer, c);
            self.check_frame(loc)?;
            let mut b = self
                .graph
                .payload(loc)
                .ok_or_else(|| refuse("an error bar's header is missing"))?
                .to_vec();
            put(&mut b, LINE_WIDTH, &width, "error bar width")?;
            put(&mut b, SYMBOL_SIZE, &cap, "error bar cap")?;
            put(&mut b, LINE_COLOUR, &colour, "error bar colour")?;
            patched.push((loc, b));
        }
        for (loc, b) in patched {
            self.patch(graph, loc, b);
        }
        let back = |v: [u8; 2]| f64::from(u16::from_le_bytes(v)) / 500.0 * f;
        let st = &mut self.layer_mut(graph, layer).plots[plot].style;
        // The fill of a band is not edited here; it stays in the records as it is.
        st.error_bar = Some(ErrorBar {
            band: st.error_bar.and_then(|e| e.band),
            width: back(width),
            cap: back(cap),
            color: to.color,
        });
        Ok(())
    }

    // -- draw order and data ---------------------------------------------------------------------

    /// Swaps two neighbouring plots of a layer in the drawing order: their curve headers change
    /// places. Refused where the two curves' other records differ (they would have to move as
    /// well), and for grouped plots, styled points and colour scales, which go by place.
    pub fn move_plot(
        &mut self,
        graph: WindowId,
        layer: usize,
        from: usize,
        to: usize,
    ) -> Result<()> {
        let (wi, l) = self.graph_layer(graph, layer)?;
        let l = l.clone();
        if from.abs_diff(to) != 1 || from.max(to) >= l.plots.len() {
            return Err(refuse("a plot moves one place at a time"));
        }
        self.no_groups(wi, layer)?;
        if let Some(why) = self.plots_by_number_refusal(wi, layer, &l) {
            return Err(refuse(why));
        }
        let curves = self.plot_curves(wi, layer, &l)?;
        let (a, b) = (curves[from], curves[to]);
        if self.template_records(wi, layer, a)? != self.template_records(wi, layer, b)? {
            return Err(refuse(
                "the two plots keep further settings in records of their own, which are not moved",
            ));
        }
        let header = |s: &Self, c: usize| {
            let loc = GRec::Curve(wi, layer, c);
            s.check_frame(loc)?;
            s.graph
                .payload(loc)
                .map(<[u8]>::to_vec)
                .ok_or_else(|| refuse("a curve header is missing"))
        };
        let (ha, hb) = (header(self, a)?, header(self, b)?);
        let auto = if from.min(to) == 0 {
            Some(self.auto_axis_colours(graph, wi, layer)?)
        } else {
            None
        };
        let kept = self.graph.patches.clone();
        self.graph.patches.insert(GRec::Curve(wi, layer, a), hb);
        self.graph.patches.insert(GRec::Curve(wi, layer, b), ha);
        self.layer_mut(graph, layer).plots.swap(from, to);
        if let Err(e) = self.after_plots_changed(graph, wi, layer) {
            self.graph.patches = kept;
            self.layer_mut(graph, layer).plots.swap(from, to);
            return Err(e);
        }
        if let Some(auto) = auto {
            let l = self.layer_mut(graph, layer);
            let first = l.plots[0].style.color;
            follow_first_plot(l, auto, first);
        }
        self.mark_graph(graph);
        Ok(())
    }

    /// Points a plot at other worksheet columns: X (`None`: the row number), Y and, where the
    /// plot has y error bars, their column. The error bars follow the plot to its new Y.
    pub fn set_plot_data(
        &mut self,
        graph: WindowId,
        layer: usize,
        plot: usize,
        x: Option<&ColumnRef>,
        y: &ColumnRef,
        y_error: Option<&ColumnRef>,
    ) -> Result<()> {
        let (wi, ci, mut h, _, _) = self.plot_curve(graph, layer, plot)?;
        let p = self.editable_plot(graph, layer, plot)?;
        if p.x_error.is_some() {
            return Err(refuse(
                "a plot with x error bars keeps its columns; not written yet",
            ));
        }
        if p.y_error.is_some() != y_error.is_some() {
            return Err(refuse("adding and removing error bars is not written yet"));
        }
        let l = self.graph_layer(graph, layer)?.1.clone();
        if let Some(why) = self.plots_by_number_refusal(wi, layer, &l) {
            return Err(refuse(why));
        }
        let old = u16_at(&h, CURVE_Y).unwrap_or(0);
        let yid = self.dataset_id(y)?;
        let xid = match x {
            Some(x) => self.dataset_id(x)?,
            None => 0,
        };
        if yid != old
            && l.plots
                .iter()
                .enumerate()
                .any(|(k, q)| k != plot && q.y == p.y && p.y_error.is_some())
        {
            return Err(refuse(
                "another plot draws the same data, and the file does not say whose error bars are whose",
            ));
        }
        let y_ref = self.with_id(y)?;
        if p.y_error.is_some()
            && l.plots
                .iter()
                .enumerate()
                .any(|(k, q)| k != plot && q.y == y_ref)
        {
            return Err(refuse(
                "another plot already draws that column, and the file cannot say whose error bars are whose",
            ));
        }
        put(&mut h, CURVE_Y, &yid.to_le_bytes(), "y dataset")?;
        put(&mut h, CURVE_X, &xid.to_le_bytes(), "x dataset")?;
        let mut patched = vec![(GRec::Curve(wi, layer, ci), h)];
        if let Some(err) = y_error {
            let id = self.dataset_id(err)?;
            for c in 0..self.graph.windows[wi].layers[layer].curves.len() {
                let loc = GRec::Curve(wi, layer, c);
                let Some(b) = self.graph.payload(loc) else {
                    continue;
                };
                if c == ci
                    || !b.get(CURVE_TYPE).is_some_and(|t| is_error_bar(*t))
                    || u16_at(b, CURVE_X) != Some(old)
                {
                    continue;
                }
                let mut b = b.to_vec();
                self.check_frame(loc)?;
                put(&mut b, CURVE_Y, &id.to_le_bytes(), "error dataset")?;
                put(&mut b, CURVE_X, &yid.to_le_bytes(), "error bar's plot")?;
                patched.push((loc, b));
            }
        }
        let name = self
            .graph
            .ds_names
            .get(usize::from(yid).wrapping_sub(1))
            .cloned()
            .ok_or_else(|| refuse("the y dataset has no name"))?;
        let x = x.map(|x| self.with_id(x)).transpose()?;
        let y = self.with_id(y)?;
        let y_error = y_error.map(|e| self.with_id(e)).transpose()?;
        let kept = self.graph.patches.clone();
        self.graph.patches.extend(patched);
        let m = &mut self.layer_mut(graph, layer).plots[plot];
        (m.x, m.y, m.y_error, m.name) = (x, y, y_error, name);
        if let Err(e) = self.after_plots_changed(graph, wi, layer) {
            self.graph.patches = kept;
            self.layer_mut(graph, layer).plots[plot] = p;
            return Err(e);
        }
        self.mark_graph(graph);
        Ok(())
    }

    // -- the layer's plots by number -------------------------------------------------------------

    /// The legends and texts of every layer that name plots by number, with their stored text:
    /// after a plot leaves or joins the drawn ones the reader shows them renumbered.
    fn renumbered_texts(&self, wi: usize, graph: WindowId) -> Result<Vec<(usize, Obj, String)>> {
        let g = match self.after.root.window(graph) {
            Some(Window::Graph(g)) => g,
            _ => return Err(refuse("not a graph")),
        };
        let maps = self.model_maps(wi, graph)?;
        let mut out = Vec::new();
        for (li, lay) in g.layers.iter().enumerate() {
            for (o, _, stored) in self.plot_naming_texts(wi, li, lay)? {
                if SUBSTITUTED.iter().any(|s| stored.contains(*s)) {
                    return Err(refuse(
                        "a text names plots and shows a value filled in for display; not written",
                    ));
                }
                let (text, _) = renumber_legend(&stored, li, &maps);
                if text.trim().is_empty() {
                    return Err(refuse(
                        "every line of a legend names this plot; the reader would drop the legend",
                    ));
                }
                out.push((li, o, text));
            }
        }
        Ok(out)
    }

    /// After the layer's drawn plots changed: the colour scale names its plot by place, and the
    /// legends and texts that name plots show the renumbered text.
    fn after_plots_changed(&mut self, graph: WindowId, wi: usize, layer: usize) -> Result<()> {
        let texts = self.renumbered_texts(wi, graph)?;
        for (li, o, text) in texts {
            self.set_model_text(graph, li, o, text);
        }
        let l = self.layer_mut(graph, layer);
        if let Some(cs) = &mut l.color_scale {
            cs.plot = l
                .plots
                .iter()
                .position(|p| p.kind == PlotKind::ColorMap)
                .unwrap_or(0);
        }
        Ok(())
    }

    /// Why a plot of this layer cannot leave or join the drawn ones without more being changed.
    fn plots_by_number_refusal(&self, wi: usize, layer: usize, l: &Layer) -> Option<String> {
        if self.graph.windows[wi].layers[layer]
            .annotations
            .iter()
            .any(|a| a.header.payload.get(ANN_KIND) == Some(&0x47))
        {
            return Some(
                "the layer styles single points, which name their curve by number; not written yet"
                    .into(),
            );
        }
        if l.plots.iter().any(|p| p.kind == PlotKind::ColorMap) {
            return Some(
                "the layer has a colour-mapped plot and a colour scale, which name plots by place; not written yet"
                    .into(),
            );
        }
        None
    }

    // -- hide and show ---------------------------------------------------------------------------

    /// Hides a plot (Origin's Plot Details "Show" unticked: bit 0x40 of curve byte 0x26 clear):
    /// the file keeps it, the reader leaves it out, with its error bars. The legends and texts
    /// that name plots by number show the renumbered text, as the reader makes it; the layer's
    /// axes in automatic colour take the new first plot's. Refused for the layer's only plot, a
    /// function, a layer with styled points or a colour scale, and where another drawn plot of
    /// the same data would take the hidden plot's error bars.
    pub fn hide_plot(&mut self, graph: WindowId, layer: usize, plot: usize) -> Result<()> {
        let (wi, ci, mut h, _, _) = self.plot_curve(graph, layer, plot)?;
        let l = self.graph_layer(graph, layer)?.1.clone();
        let p = l.plots[plot].clone();
        if p.style.right_y {
            return Err(refuse(
                "a plot of the right Y axis is not hidden: its axis is not written yet",
            ));
        }
        if l.plots.len() < 2 {
            return Err(refuse(
                "the layer's only plot; a layer without plots is not written",
            ));
        }
        if p.function.is_some() {
            return Err(refuse("a function plot is not hidden in the file"));
        }
        if let Some(why) = self.plots_by_number_refusal(wi, layer, &l) {
            return Err(refuse(why));
        }
        let yid = u16_at(&h, CURVE_Y).unwrap_or(0);
        let bars = (0..self.graph.curve_total(wi, layer)).any(|c| {
            self.graph
                .payload(GRec::Curve(wi, layer, c))
                .is_some_and(|b| {
                    b.get(CURVE_TYPE).is_some_and(|t| is_error_bar(*t))
                        && u16_at(b, CURVE_X) == Some(yid)
                })
        });
        if bars
            && l.plots
                .iter()
                .enumerate()
                .any(|(i, q)| i != plot && q.name == p.name)
        {
            return Err(refuse(
                "another plot draws the same data and would take the hidden plot's error bars",
            ));
        }
        let auto = if plot == 0 {
            Some(self.auto_axis_colours(graph, wi, layer)?)
        } else {
            None
        };
        let b = h
            .get_mut(CURVE_SHOW)
            .ok_or_else(|| refuse("the curve header is too short"))?;
        *b &= !SHOW_BIT;
        let loc = GRec::Curve(wi, layer, ci);
        let kept = self.graph.patches.get(&loc).cloned();
        self.graph.patches.insert(loc, h);
        self.layer_mut(graph, layer).plots.remove(plot);
        if let Err(e) = self.after_plots_changed(graph, wi, layer) {
            match kept {
                Some(k) => self.graph.patches.insert(loc, k),
                None => self.graph.patches.remove(&loc),
            };
            self.layer_mut(graph, layer).plots.insert(plot, p);
            return Err(e);
        }
        self.graph.hidden_now.insert((wi, layer, ci), p);
        if let Some(auto) = auto {
            let l = self.layer_mut(graph, layer);
            let first = l.plots[0].style.color;
            follow_first_plot(l, auto, first);
        }
        self.mark_graph(graph);
        Ok(())
    }

    /// The plots of a layer the file keeps hidden: the curve's place, where the plot would sit
    /// among the drawn ones, and the plot as it would be read. Plots hidden in this session are
    /// among them.
    pub fn hidden_plots(&self, graph: WindowId, layer: usize) -> Vec<(usize, usize, Plot)> {
        let Ok(wi) = self.graph_window(graph) else {
            return Vec::new();
        };
        let mut out: Vec<(usize, usize, Plot)> = self
            .before
            .hidden_plots
            .iter()
            .filter(|h| h.graph == graph && h.layer == layer)
            .flat_map(|h| h.plots.iter().map(|p| (p.curve, p.at, p.plot.clone())))
            .filter(|(c, _, _)| {
                self.graph
                    .payload(GRec::Curve(wi, layer, *c))
                    .and_then(|h| h.get(CURVE_SHOW))
                    .is_some_and(|b| b & SHOW_BIT == 0)
            })
            .collect();
        for (&(w, l, c), p) in &self.graph.hidden_now {
            if w == wi && l == layer && !out.iter().any(|(oc, _, _)| *oc == c) {
                out.push((c, 0, p.clone()));
            }
        }
        out.sort_by_key(|o| o.0);
        // Where each sits among the drawn plots now.
        if let Ok((_, lay)) = self.graph_layer(graph, layer)
            && let Ok(curves) = self.plot_curves(wi, layer, lay)
        {
            for o in &mut out {
                o.1 = curves.iter().filter(|&&c| c < o.0).count();
            }
        }
        out
    }

    /// Shows a hidden plot again: bit 0x40 of curve byte 0x26 set. `curve` is the curve's place
    /// as [`ProjectEdit::hidden_plots`] gives it; returns the plot's place among the drawn ones.
    pub fn show_plot(&mut self, graph: WindowId, layer: usize, curve: usize) -> Result<usize> {
        let (wi, l) = self.graph_layer(graph, layer)?;
        let l = l.clone();
        let (_, at, plot) = self
            .hidden_plots(graph, layer)
            .into_iter()
            .find(|(c, _, _)| *c == curve)
            .ok_or_else(|| refuse("the layer has no hidden plot there"))?;
        if let Some(why) = self.plots_by_number_refusal(wi, layer, &l) {
            return Err(refuse(why));
        }
        let loc = GRec::Curve(wi, layer, curve);
        self.check_frame(loc)?;
        let mut h = self
            .graph
            .payload(loc)
            .ok_or_else(|| refuse("the curve header is missing"))?
            .to_vec();
        let yid = u16_at(&h, CURVE_Y).unwrap_or(0);
        let bars = (0..self.graph.curve_total(wi, layer)).any(|c| {
            self.graph
                .payload(GRec::Curve(wi, layer, c))
                .is_some_and(|b| {
                    b.get(CURVE_TYPE).is_some_and(|t| is_error_bar(*t))
                        && u16_at(b, CURVE_X) == Some(yid)
                })
        });
        if bars {
            return Err(refuse(
                "the plot has error bars, which would come back with it; not written yet",
            ));
        }
        let auto = if at == 0 {
            Some(self.auto_axis_colours(graph, wi, layer)?)
        } else {
            None
        };
        *h.get_mut(CURVE_SHOW)
            .ok_or_else(|| refuse("the curve header is too short"))? |= SHOW_BIT;
        let kept = self.graph.patches.get(&loc).cloned();
        self.graph.patches.insert(loc, h);
        self.layer_mut(graph, layer).plots.insert(at, plot.clone());
        if let Err(e) = self.after_plots_changed(graph, wi, layer) {
            match kept {
                Some(k) => self.graph.patches.insert(loc, k),
                None => self.graph.patches.remove(&loc),
            };
            self.layer_mut(graph, layer).plots.remove(at);
            return Err(e);
        }
        self.graph.hidden_now.remove(&(wi, layer, curve));
        if let Some(auto) = auto {
            let l = self.layer_mut(graph, layer);
            let first = l.plots[0].style.color;
            follow_first_plot(l, auto, first);
        }
        self.mark_graph(graph);
        Ok(at)
    }

    // -- a plot added ----------------------------------------------------------------------------

    /// The dataset id (from 1) of a worksheet column of the file.
    fn dataset_id(&self, c: &ColumnRef) -> Result<u16> {
        let c = self.with_id(c)?;
        let i = *self
            .by_ref
            .get(&c)
            .ok_or_else(|| refuse(format!("no worksheet column {c:?} in the file")))?;
        let col = &self.cols[i];
        if col.new || col.deleted {
            return Err(refuse(
                "the column is new or deleted in this session; a plot of it is not written",
            ));
        }
        u16::try_from(col.ds + 1).map_err(|_| refuse("the column's dataset number is too large"))
    }

    /// Adds a plot of column `y` against `x` (`None`: against the row number) to a layer, of the
    /// type most of the layer's plots have, in `color`. The new curve is a copy of the layer's
    /// last plot of that type (its header, storage and data record) with the two datasets, the
    /// colour and the row range set. Returns the plot's place among the layer's plots.
    pub fn add_plot(
        &mut self,
        graph: WindowId,
        layer: usize,
        x: Option<&ColumnRef>,
        y: &ColumnRef,
        color: Rgba,
    ) -> Result<usize> {
        self.add_plot_offset(graph, layer, x, y, color, (0.0, 0.0, None))
    }

    /// [`Self::add_plot`] for a plot drawn `(x, y)` beside its values, as the curves of a
    /// stacked graph are, with its y values times `y_factor` (`None`: as they are).
    pub fn add_plot_offset(
        &mut self,
        graph: WindowId,
        layer: usize,
        x: Option<&ColumnRef>,
        y: &ColumnRef,
        color: Rgba,
        (x_offset, y_offset, y_factor): (f64, f64, Option<f64>),
    ) -> Result<usize> {
        let y_factor = y_factor.unwrap_or(1.0);
        if !x_offset.is_finite() || !y_offset.is_finite() || !y_factor.is_finite() {
            return Err(refuse("the plot offset is not a number"));
        }
        let (wi, l) = self.graph_layer(graph, layer)?;
        let l = l.clone();
        self.no_groups(wi, layer)?;
        if let Some(why) = self.plots_by_number_refusal(wi, layer, &l) {
            return Err(refuse(why));
        }
        // The layer's prevailing type among the plot types that can be copied.
        let mut best: Option<(PlotKind, usize)> = None;
        for k in CHANGEABLE {
            let n = l
                .plots
                .iter()
                .filter(|p| p.kind == k && p.function.is_none())
                .count();
            if n > best.map_or(0, |b| b.1) {
                best = Some((k, n));
            }
        }
        let Some((kind, _)) = best else {
            return Err(refuse(
                "the layer has no line, scatter, column, bar or area plot to copy the layout of a new one from",
            ));
        };
        let along = if kind == PlotKind::Bar { &l.y } else { &l.x };
        if x.is_some() && along.categories.is_some() {
            return Err(refuse(
                "the graph's axis is categorical: Origin puts rows on the categories and ignores x values, so a curve with its own x cannot be added",
            ));
        }
        let at_plot = l
            .plots
            .iter()
            .rposition(|p| p.kind == kind && p.function.is_none())
            .expect("a plot of the type");
        let ci_t = self.plot_curves(wi, layer, &l)?[at_plot];
        let tloc = GRec::Curve(wi, layer, ci_t);
        self.check_frame(tloc)?;
        let mut h = self
            .graph
            .payload(tloc)
            .ok_or_else(|| refuse("the template curve is missing"))?
            .to_vec();
        if h.len() < Y_OFFSET + 8 || h.len() <= SYMBOL_EDGE {
            return Err(refuse(
                "the layer's plots have a curve header too short to copy",
            ));
        }
        let yid = self.dataset_id(y)?;
        let xid = match x {
            Some(x) => self.dataset_id(x)?,
            None => 0,
        };
        let rgb = rgb_field(color)?;
        put(&mut h, CURVE_Y, &yid.to_le_bytes(), "y dataset")?;
        put(&mut h, CURVE_X, &xid.to_le_bytes(), "x dataset")?;
        put(&mut h, ROWS_BEGIN, &0u32.to_le_bytes(), "row range")?;
        put(&mut h, ROWS_END, &0u32.to_le_bytes(), "row range")?;
        put(&mut h, Y_OFFSET, &y_offset.to_le_bytes(), "plot offset")?;
        put(&mut h, X_OFFSET, &x_offset.to_le_bytes(), "plot offset")?;
        put(&mut h, Y_FACTOR, &y_factor.to_le_bytes(), "plot factor")?;
        // A follower of a plot group without x would read its head's x column: not this plot.
        if xid == 0 {
            h[GROUP_FLAGS] &= !GROUP_FOLLOWER;
        }
        put(&mut h, LINE_COLOUR, &rgb, "line colour")?;
        put(&mut h, SYMBOL_COLOUR, &rgb, "symbol colour")?;
        if draws_fill(kind) {
            put(&mut h, FILL_COLOUR, &rgb, "fill colour")?;
        }
        h[CURVE_SHOW] |= SHOW_BIT;
        crate::graph_labels::clear(&mut h);
        crate::graph_gradient::clear(&mut h);
        let f = layer_factor(
            self.graph
                .payload(GRec::Layer(wi, layer))
                .unwrap_or_default(),
        );
        let style = self.derived_style(&h, kind, f)?;
        // The records after the header are the template's: Origin keeps a style block there.
        let template = self.template_records(wi, layer, ci_t)?;
        let name = self
            .graph
            .ds_names
            .get(usize::from(yid) - 1)
            .cloned()
            .ok_or_else(|| refuse("the y dataset has no name"))?;
        let plot = Plot {
            skipped: Vec::new(),
            heat: None,
            name,
            kind,
            x: x.map(|x| self.with_id(x)).transpose()?,
            y: self.with_id(y)?,
            y_error: None,
            x_error: None,
            y_offset,
            x_offset,
            y_factor: Some(y_factor).filter(|&f| f != 1.0 && f != 0.0),
            // Read back from the y dataset when the plot names no x column.
            x_sampling: match x {
                Some(_) => None,
                None => self
                    .after
                    .root
                    .all_windows()
                    .into_iter()
                    .find_map(|w| match w {
                        Window::Workbook(b) if b.name == y.book => Some(b),
                        _ => None,
                    })
                    .and_then(|b| b.sheets.iter().find(|s| s.name == y.sheet))
                    .and_then(|s| s.columns.iter().find(|c| c.name == y.column))
                    .and_then(|c| c.sampling),
            },
            style,
            rows: None,
            function: None,
            cells: None,
        };
        let ci = self.graph.curve_total(wi, layer);
        self.graph
            .st
            .cur_new
            .entry((wi, layer))
            .or_default()
            .push(NewCurve {
                header: h,
                storage: template.0,
                data: template.1,
                extra: template.2,
            });
        let place = self.layer_mut(graph, layer).plots.len();
        self.layer_mut(graph, layer).plots.push(plot);
        if let Err(e) = self.after_plots_changed(graph, wi, layer) {
            self.layer_mut(graph, layer).plots.pop();
            if let Some(v) = self.graph.st.cur_new.get_mut(&(wi, layer)) {
                v.pop();
            }
            return Err(e);
        }
        let _ = ci;
        self.mark_graph(graph);
        Ok(place)
    }

    /// The storage, data and extra records of curve `ci`, as the file frames them: refused
    /// where a frame is not one the writer writes.
    fn template_records(
        &self,
        wi: usize,
        layer: usize,
        ci: usize,
    ) -> Result<(Vec<u8>, Vec<u8>, Vec<u8>)> {
        // A curve added in this session: its records are the copy it was made with.
        let orig = self.graph.curve_orig(wi, layer);
        if ci >= orig {
            let n = self
                .graph
                .st
                .cur_new
                .get(&(wi, layer))
                .and_then(|v| v.get(ci - orig))
                .ok_or_else(|| refuse("the template curve is gone"))?;
            return Ok((n.storage.clone(), n.data.clone(), n.extra.clone()));
        }
        match &self.backend {
            Backend::Opj(_) => {
                let c = self.graph.windows[wi].layers[layer]
                    .curves
                    .get(ci)
                    .ok_or_else(|| refuse("the template curve is gone"))?;
                Ok((Vec::new(), c.data.payload.clone(), Vec::new()))
            }
            Backend::Opju(o, _) => {
                let c = o
                    .tree()
                    .windows
                    .get(wi)
                    .and_then(|w| w.layers.get(layer))
                    .and_then(|l| l.curves.get(ci))
                    .ok_or_else(|| {
                        refuse("the template curve is not where the file's walk placed it")
                    })?;
                let ok = |r: &crate::opju_tree::Rec| matches!(r.frame, Frame::Empty | Frame::Raw);
                if !(ok(&c.storage) && ok(&c.data) && c.extra.frame == Frame::Empty) {
                    return Err(refuse(
                        "the template curve's records are framed in a way the writer does not copy",
                    ));
                }
                Ok((
                    c.storage.payload.clone(),
                    c.data.payload.clone(),
                    Vec::new(),
                ))
            }
        }
    }
}
