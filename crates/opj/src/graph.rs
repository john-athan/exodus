//! Graph windows: page size, layers with their axes, and plots with the columns they draw.
//!
//! A graph is decoded only when its layers are ordinary 2D layers. Layout pages, 3D, ternary,
//! polar and Smith graphs have another meaning for the same fields; they are skipped with a
//! warning (their bytes stay in the file untouched). Inside a decoded graph a plot whose kind
//! or data the model cannot hold is skipped with a warning of its own.

use crate::decode::Decoder;
use crate::error::Result;
use crate::fields::Fields;
use crate::records::{AnnotationRec, Block2, LayerRec, Record, WindowRec};
use ordinate_model::{
    Axis, AxisBreak, AxisSide, ColumnRef, Graph, Layer, Plot, PlotKind, PlotStyle, Rect, Rgba,
    Scale, Symbol, TextLabel,
};

/// Curve type codes of plots the model can hold.
fn plot_kind(code: u8) -> Option<PlotKind> {
    Some(match code {
        200 => PlotKind::Line,
        201 => PlotKind::Scatter,
        202 => PlotKind::LineSymbol,
        203 => PlotKind::Column,
        204 => PlotKind::Area,
        215 => PlotKind::Bar,
        _ => return None,
    })
}

/// Curve types that change what the layer's axes mean (3D, ternary, polar, Smith chart, pie,
/// contour and surface families).
fn is_special_graph_type(code: u8) -> bool {
    matches!(code, 101..=192 | 210..=212 | 225 | 236..=242 | 245)
}

fn scale_of(code: u8) -> Option<Scale> {
    Some(match code {
        0 => Scale::Linear,
        1 => Scale::Log10,
        2 => Scale::Probability,
        4 => Scale::Reciprocal,
        7 => Scale::Ln,
        8 => Scale::Log2,
        _ => return None,
    })
}

/// Origin's 24 indexed colours, in index order (names as liborigin's `RegularColor`). The
/// values are Origin's colour list; LabPlot's importer agrees on 0 to 17.
fn palette(index: u8) -> Option<Rgba> {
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

enum Colour {
    Rgb(Rgba),
    Unresolved(&'static str),
}

/// Decodes a 4-byte colour field.
fn colour(b: &[u8]) -> Colour {
    match b[3] {
        0 if b[0] < 0x64 => palette(b[0]).map_or(
            Colour::Unresolved("palette index above the 24 indexed colours"),
            Colour::Rgb,
        ),
        0 => Colour::Unresolved("colour taken from a data column"),
        1 => Colour::Rgb(Rgba(b[0], b[1], b[2], 255)),
        0x20 => Colour::Unresolved("automatic colour that increments per plot"),
        0xFF if b[0] == 0xFC => Colour::Unresolved("no colour"),
        0xFF if b[0] == 0xF7 => Colour::Unresolved("automatic colour"),
        _ => palette(b[0]).map_or(Colour::Unresolved("unknown colour encoding"), Colour::Rgb),
    }
}

/// What a layer's annotations say about its axes and legend.
#[derive(Default)]
struct LayerTexts {
    /// Shown axis titles by annotation name: `XB`, `XT`, `YL`, `YR`.
    titles: Vec<(String, String)>,
    /// Divide-by factors as typed, by annotation name: `OB`, `OT`, `OL`, `OR`.
    factors: Vec<(String, String, usize)>,
    /// The legend's text, its rectangle on the page (left, top, right, bottom, in page units)
    /// and the offset of its record.
    legend: Option<(String, [f64; 4], usize)>,
}

impl LayerTexts {
    fn title(&self, name: &str) -> Option<&str> {
        self.titles
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, t)| t.as_str())
    }

    fn factor(&self, name: &str) -> Option<(&str, usize)> {
        self.factors
            .iter()
            .find(|(n, _, _)| n == name)
            .map(|(_, t, o)| (t.as_str(), *o))
    }
}

/// The annotations of a layer with the members of groups in their place.
fn flat<'r>(list: &'r [AnnotationRec], out: &mut Vec<&'r AnnotationRec>) {
    for a in list {
        out.push(a);
        if let Block2::Group { members, .. } = &a.block2 {
            flat(members, out);
        }
    }
}

/// Whether the axis line of one side is shown, from the axis parameter list (liborigin's
/// `formatAxis[i].hidden`: record 3 is the bottom or left side, record 5 the top or right one;
/// byte 0x26 is zero when the side is hidden). `None` when the list does not have the record.
fn side_shown(params: &[Record], index: usize) -> Option<bool> {
    let r = params.get(index)?;
    r.payload.get(0x26).map(|&b| b != 0)
}

/// The side an axis is drawn on: the far side (top or right) only when the near side is hidden
/// and the far side is shown.
fn axis_side(params: &[Record], near: AxisSide, far: AxisSide) -> AxisSide {
    match (side_shown(params, 3), side_shown(params, 5)) {
        (Some(false), Some(true)) => far,
        _ => near,
    }
}

/// Whether the tick labels of the side an axis is drawn on are hidden: liborigin's
/// `tickAxis[i].showMajorLabels`, bit 0x40 of byte 0x26 of record 2 (near side) or 4 (far side).
fn labels_hidden(params: &[Record], side: AxisSide) -> bool {
    let index = if matches!(side, AxisSide::Top | AxisSide::Right) {
        4
    } else {
        2
    };
    params
        .get(index)
        .and_then(|r| r.payload.get(0x26))
        .is_some_and(|&b| b & 0x40 == 0)
}

/// Origin numbers the plots a legend names (`\l(n)`, `%(n)`, `\l(L.n)`) by the layer's curves,
/// error bars and plots the model cannot hold included; the model's [`Layer::plots`] leave
/// those out. Rewrites each plain number to the model's numbering (both from 1) and returns the
/// Origin numbers that name no model plot; their references become `0`, which names nothing.
/// References that are not numbers (`%(?X)`) are left as they are.
fn renumber_legend(text: &str, li: usize, maps: &[Vec<Option<usize>>]) -> (String, Vec<String>) {
    let mut out = String::with_capacity(text.len());
    let mut lost = Vec::new();
    let mut rest = text;
    while let Some(p) = rest.find(['\\', '%']) {
        out.push_str(&rest[..p]);
        let tail = &rest[p..];
        let lead = if tail.starts_with("\\l(") || tail.starts_with("\\L(") {
            3
        } else if tail.starts_with("%(") {
            2
        } else {
            1
        };
        let close = tail[lead..].find(')');
        let (true, Some(close)) = (lead > 1, close) else {
            out.push_str(&tail[..lead]);
            rest = &tail[lead..];
            continue;
        };
        let body = &tail[lead..lead + close];
        let (reference, option) = match body.find(',') {
            Some(c) => (&body[..c], &body[c..]),
            None => (body, ""),
        };
        let parsed = match reference.split_once('.') {
            Some((l, n)) => l
                .trim()
                .parse::<usize>()
                .ok()
                .and_then(|l| l.checked_sub(1))
                .zip(n.trim().parse::<usize>().ok())
                .map(|(l, n)| (Some(l), n)),
            None => reference.trim().parse::<usize>().ok().map(|n| (None, n)),
        };
        out.push_str(&tail[..lead]);
        match parsed {
            Some((layer, n)) => {
                let target = maps
                    .get(layer.unwrap_or(li))
                    .and_then(|m| m.get(n.checked_sub(1)?))
                    .copied()
                    .flatten();
                let new_n = target.map_or(0, |k| k + 1);
                if target.is_none() {
                    lost.push(reference.trim().to_string());
                }
                match layer {
                    Some(l) => out.push_str(&format!("{}.{new_n}", l + 1)),
                    None => out.push_str(&new_n.to_string()),
                }
                out.push_str(option);
            }
            None => out.push_str(body),
        }
        out.push(')');
        rest = &tail[lead + close + 1..];
    }
    out.push_str(rest);
    (out, lost)
}

/// Evaluates a divide-by factor as Origin stores it: a number or a small arithmetic expression
/// (`1e-9`, `1/16`, `((0.1*2.067*10^-15)/(4*Pi*10^-7))^-1`). `None` when it is not one.
pub(crate) fn eval_factor(text: &str) -> Option<f64> {
    struct P<'t> {
        s: &'t [u8],
        i: usize,
        depth: u32,
    }
    impl P<'_> {
        fn ws(&mut self) {
            while self.s.get(self.i).is_some_and(u8::is_ascii_whitespace) {
                self.i += 1;
            }
        }
        fn peek(&mut self) -> Option<u8> {
            self.ws();
            self.s.get(self.i).copied()
        }
        fn expr(&mut self) -> Option<f64> {
            self.depth += 1;
            // Nesting is bounded so that a crafted text cannot exhaust the stack.
            if self.depth > 64 {
                return None;
            }
            let mut v = self.term()?;
            while let Some(c @ (b'+' | b'-')) = self.peek() {
                self.i += 1;
                let r = self.term()?;
                v = if c == b'+' { v + r } else { v - r };
            }
            self.depth -= 1;
            Some(v)
        }
        fn term(&mut self) -> Option<f64> {
            let mut v = self.unary()?;
            while let Some(c @ (b'*' | b'/')) = self.peek() {
                self.i += 1;
                let r = self.unary()?;
                v = if c == b'*' { v * r } else { v / r };
            }
            Some(v)
        }
        fn unary(&mut self) -> Option<f64> {
            match self.peek()? {
                b'-' => {
                    self.i += 1;
                    self.depth += 1;
                    if self.depth > 64 {
                        return None;
                    }
                    let v = self.unary().map(|v| -v);
                    self.depth -= 1;
                    v
                }
                b'+' => {
                    self.i += 1;
                    self.unary()
                }
                _ => self.power(),
            }
        }
        fn power(&mut self) -> Option<f64> {
            let base = self.atom()?;
            if self.peek() == Some(b'^') {
                self.i += 1;
                let e = self.unary()?;
                return Some(base.powf(e));
            }
            Some(base)
        }
        fn atom(&mut self) -> Option<f64> {
            match self.peek()? {
                b'(' => {
                    self.i += 1;
                    let v = self.expr()?;
                    (self.peek() == Some(b')')).then(|| self.i += 1)?;
                    Some(v)
                }
                b'P' | b'p' => {
                    let rest = &self.s[self.i..];
                    (rest.len() >= 2 && rest[..2].eq_ignore_ascii_case(b"pi")).then(|| {
                        self.i += 2;
                        std::f64::consts::PI
                    })
                }
                c if c.is_ascii_digit() || c == b'.' => {
                    let start = self.i;
                    while self
                        .s
                        .get(self.i)
                        .is_some_and(|c| c.is_ascii_digit() || *c == b'.')
                    {
                        self.i += 1;
                    }
                    if matches!(self.s.get(self.i), Some(b'e' | b'E')) {
                        let mut j = self.i + 1;
                        if matches!(self.s.get(j), Some(b'+' | b'-')) {
                            j += 1;
                        }
                        if self.s.get(j).is_some_and(u8::is_ascii_digit) {
                            while self.s.get(j).is_some_and(u8::is_ascii_digit) {
                                j += 1;
                            }
                            self.i = j;
                        }
                    }
                    std::str::from_utf8(&self.s[start..self.i])
                        .ok()?
                        .parse()
                        .ok()
                }
                _ => None,
            }
        }
    }
    let mut p = P {
        s: text.as_bytes(),
        i: 0,
        depth: 0,
    };
    let v = p.expr()?;
    (p.peek().is_none() && v.is_finite()).then_some(v)
}

/// The value at fraction `f` of an axis (0 at `from`, 1 at `to`), through its scale. Breaks are
/// not taken into account.
fn axis_at(a: &Axis, f: f64) -> f64 {
    match a.scale {
        Scale::Log10 | Scale::Ln | Scale::Log2 if a.from > 0.0 && a.to > 0.0 => {
            a.from * (a.to / a.from).powf(f)
        }
        Scale::Reciprocal if a.from != 0.0 && a.to != 0.0 => {
            1.0 / (1.0 / a.from + f * (1.0 / a.to - 1.0 / a.from))
        }
        _ => a.from + f * (a.to - a.from),
    }
}

/// Origin symbol shape index to the model. LabPlot's importer and the curve types agree on
/// these: line plots always store 0, and LabPlot draws no symbol for 0. 11 to 14 (numbers,
/// letters) have no model equivalent.
fn symbol_of(code: u8) -> Option<Symbol> {
    Some(match code {
        0 => Symbol::None,
        1 => Symbol::Square,
        2 | 20 => Symbol::Circle, // 20 is the shaded sphere
        3 => Symbol::TriangleUp,
        4 => Symbol::TriangleDown,
        5 => Symbol::Diamond,
        6 => Symbol::Plus,
        7 => Symbol::Cross,
        8 => Symbol::Star,
        9 => Symbol::HBar,
        10 => Symbol::VBar,
        15 => Symbol::TriangleLeft,
        16 => Symbol::TriangleRight,
        17 => Symbol::Hexagon,
        18 => Symbol::FivePointStar,
        19 => Symbol::Pentagon,
        _ => return None,
    })
}

impl Decoder<'_> {
    fn layer_texts(&mut self, layer: &LayerRec) -> Result<LayerTexts> {
        let mut all = Vec::new();
        flat(&layer.annotations, &mut all);
        let mut out = LayerTexts::default();
        for a in all {
            let name = self.annotation_name(a)?;
            match name.as_str() {
                "XB" | "XT" | "YL" | "YR" => {
                    let h = Fields::new(&a.header, "annotation header");
                    // 0x32 marks a title that is not shown.
                    if h.u8(0x28)? == 0x32 {
                        continue;
                    }
                    if let Block2::Data(r) = &a.block2 {
                        out.titles.push((name, self.cp.decode_cstr(&r.payload)));
                    }
                }
                "OB" | "OT" | "OL" | "OR" => {
                    let text = self.cp.decode_cstr(&a.block1.payload);
                    out.factors.push((name, text, a.block1.offset));
                }
                "Legend" => {
                    let Block2::Data(r) = &a.block2 else { continue };
                    let h = Fields::new(&a.header, "legend header");
                    let rect = [
                        f64::from(h.i16(0x03)?),
                        f64::from(h.i16(0x05)?),
                        f64::from(h.i16(0x07)?),
                        f64::from(h.i16(0x09)?),
                    ];
                    out.legend = Some((self.cp.decode_cstr(&r.payload), rect, a.header.offset));
                }
                _ => {}
            }
        }
        Ok(out)
    }

    /// The factor for the axis on `side`, from its `O?` annotation. `0`, `1` and an empty text
    /// mean no factor; text that is not a number or expression is reported.
    fn factor(&mut self, texts: &LayerTexts, name: &str, gname: &str) -> Option<f64> {
        let (text, off) = texts.factor(name)?;
        let text = text.trim().to_string();
        if text.is_empty() {
            return None;
        }
        match eval_factor(&text) {
            Some(v) if v == 0.0 || v == 1.0 => None,
            Some(v) => Some(v),
            None => {
                self.warn(
                    off,
                    gname,
                    format!(
                        "axis factor {text:?} ({name}) is not a number; tick labels not divided"
                    ),
                );
                None
            }
        }
    }

    fn column_ref(&self, dataid: u16) -> Option<ColumnRef> {
        (dataid as usize)
            .checked_sub(1)
            .and_then(|i| self.col_of_ds.get(&i))
            .cloned()
    }

    pub(crate) fn graph(&mut self, w: &WindowRec, name: &str) -> Result<Option<Graph>> {
        let h = Fields::new(&w.header, "graph window header");
        let template = self.cp.decode_cstr(h.bytes(0x45, 20)?);
        if template == "LAYOUT" {
            self.warn(
                w.header.offset,
                name,
                "layout page, not a graph; not decoded",
            );
            return Ok(None);
        }
        for layer in &w.layers {
            for c in &layer.curves {
                let ty = Fields::new(&c.header, "curve header").u8(0x4C).unwrap_or(0);
                if is_special_graph_type(ty) {
                    self.warn(w.header.offset, name, format!("graph with curve type {ty} (3D, ternary, polar, pie or contour); not decoded"));
                    return Ok(None);
                }
            }
        }
        let wpx = f64::from(h.u16(0x23)?);
        let hpx = f64::from(h.u16(0x25)?);
        let dpi = if h.len() > 0x5A { h.u16(0x57)? } else { 0 };
        if dpi == 0 {
            self.warn(
                w.header.offset,
                name,
                "graph has no resolution field; page units unknown; not decoded",
            );
            return Ok(None);
        }
        let k = 72.0 / f64::from(dpi);
        let to_pt = |v: f64| v * k;
        let mut layers = Vec::new();
        let mut maps = Vec::new();
        for layer in &w.layers {
            match self.layer(layer, name, &to_pt)? {
                Some((l, map)) => {
                    layers.push(l);
                    maps.push(map);
                }
                None => return Ok(None),
            }
        }
        for (li, l) in layers.iter_mut().enumerate() {
            if let Some(legend) = &mut l.legend {
                let (text, lost) = renumber_legend(&legend.text, li, &maps);
                legend.text = text;
                for n in lost {
                    let off = w.layers[li].header.offset;
                    self.warn(
                        off,
                        name,
                        format!(
                            "legend names plot {n}, which was not decoded; its entry stays empty"
                        ),
                    );
                }
            }
        }
        let label = self.window_label_pub(w);
        Ok(Some(Graph {
            name: name.to_string(),
            label,
            width: to_pt(wpx),
            height: to_pt(hpx),
            layers,
        }))
    }

    fn layer(
        &mut self,
        layer: &LayerRec,
        gname: &str,
        to_pt: &dyn Fn(f64) -> f64,
    ) -> Result<Option<(Layer, Vec<Option<usize>>)>> {
        let lh = Fields::new(&layer.header, "graph layer header");
        let off = layer.header.offset;
        let mut axes = Vec::new();
        for (base, minor_off, scale_off, step_off) in
            [(0x0F, 0x37, 0x38, 0x1F), (0x3A, 0x62, 0x63, 0x4A)]
        {
            let code = lh.u8(scale_off)?;
            let Some(scale) = scale_of(code) else {
                self.warn(
                    off,
                    gname,
                    format!("axis scale code {code} has no model equivalent; graph not decoded"),
                );
                return Ok(None);
            };
            let step = lh.f64(step_off)?;
            axes.push(Axis {
                from: lh.f64(base)?,
                to: lh.f64(base + 8)?,
                scale,
                major_step: if step.is_finite() && step > 0.0 {
                    Some(step)
                } else {
                    None
                },
                minor_count: u32::from(lh.u8(minor_off)?),
                ..Axis::default()
            });
        }
        let texts = self.layer_texts(layer)?;
        let mut it = axes.into_iter();
        let (mut x, mut y) = (it.next().expect("two axes"), it.next().expect("two axes"));
        x.side = axis_side(&layer.axis_params[0], AxisSide::Bottom, AxisSide::Top);
        y.side = axis_side(&layer.axis_params[1], AxisSide::Left, AxisSide::Right);
        x.tick_labels_hidden = labels_hidden(&layer.axis_params[0], x.side);
        y.tick_labels_hidden = labels_hidden(&layer.axis_params[1], y.side);
        // The title of the side the axis is drawn on; the other side's when that one has none.
        let (xn, xf, xo) = if x.side == AxisSide::Top {
            ("XT", "XB", "OT")
        } else {
            ("XB", "XT", "OB")
        };
        let (yn, yf, yo) = if y.side == AxisSide::Right {
            ("YR", "YL", "OR")
        } else {
            ("YL", "YR", "OL")
        };
        x.title = texts
            .title(xn)
            .or(texts.title(xf))
            .unwrap_or("")
            .to_string();
        y.title = texts
            .title(yn)
            .or(texts.title(yf))
            .unwrap_or("")
            .to_string();
        x.factor = self.factor(&texts, xo, gname);
        y.factor = self.factor(&texts, yo, gname);
        for b in &layer.axis_breaks {
            let bh = Fields::new(b, "axis break");
            let target = match bh.u8(0x02)? {
                2 => &mut x,
                4 => &mut y,
                other => {
                    self.warn(
                        b.offset,
                        gname,
                        format!("axis break for axis code {other} not decoded"),
                    );
                    continue;
                }
            };
            target.breaks.push(AxisBreak {
                from: bh.f64(0x0B)?,
                to: bh.f64(0x13)?,
                position: break_fraction(bh.f64(0x23)?),
            });
        }
        let (l, t, r, b) = (
            f64::from(lh.i16(0x71)?),
            f64::from(lh.i16(0x73)?),
            f64::from(lh.i16(0x75)?),
            f64::from(lh.i16(0x77)?),
        );
        let frame = Rect {
            x: to_pt(l),
            y: to_pt(t),
            width: to_pt(r - l),
            height: to_pt(b - t),
        };
        let mut plots: Vec<Plot> = Vec::new();
        // Model plot index of each curve; error bars and skipped plots have none.
        let mut model_index = vec![None; layer.curves.len()];
        let mut error_bars = Vec::new();
        // The y dataset of each model plot, to find the plot an error bar belongs to.
        let mut plot_yid: Vec<u16> = Vec::new();
        for (ci, c) in layer.curves.iter().enumerate() {
            let ch = Fields::new(&c.header, "curve header");
            let ty = ch.u8(0x4C)?;
            let yid = ch.u16(0x04)?;
            let xid = ch.u16(0x23)?;
            if matches!(ty, 231 | 254 | 233) {
                // Error bars are attached once every plot of the layer is known: they may be
                // stored before their plot or after other plots.
                error_bars.push((ty, yid, xid, c.header.offset));
                continue;
            }
            let Some(kind) = plot_kind(ty) else {
                self.warn(
                    c.header.offset,
                    gname,
                    format!("plot kind {ty} has no model equivalent; plot not decoded"),
                );
                continue;
            };
            let Some(y_ref) = self.column_ref(yid) else {
                self.warn(c.header.offset, gname, format!("plot refers to dataset {yid}, which is not a worksheet column; plot not decoded"));
                continue;
            };
            let x_ref = if xid == 0 {
                None
            } else {
                match self.column_ref(xid) {
                    Some(r) => Some(r),
                    None => {
                        self.warn(c.header.offset, gname, format!("plot x refers to dataset {xid}, which is not a worksheet column; plot not decoded"));
                        continue;
                    }
                }
            };
            let style = self.plot_style(&ch, kind, gname)?;
            // Origin's per-plot offset (Plot Details, "Offset"): the double at 0x1CA. Seen as
            // -5, -10, ... in labplot__Stack_lines_with_Y_offset.opj and as 0, 9573.5, 31632
            // for the stacked patterns of 6194713__Figure_5_spectra.opj XRD_hyd.
            let y_offset = if ch.len() >= 0x1D2 {
                let v = ch.f64(0x1CA)?;
                if v.is_finite() {
                    v
                } else {
                    self.warn(
                        c.header.offset,
                        gname,
                        "plot offset is not finite; not applied",
                    );
                    0.0
                }
            } else {
                0.0
            };
            let name = self.ds[usize::from(yid) - 1].name.clone();
            model_index[ci] = Some(plots.len());
            plot_yid.push(yid);
            plots.push(Plot {
                name,
                kind,
                x: x_ref,
                y: y_ref,
                y_error: None,
                x_error: None,
                y_offset,
                style,
            });
        }
        // An error bar names the y dataset of its plot in its x field (0x23): true of all 49
        // error bars in the corpus, where only 20 follow their plot directly (the 8 of
        // 4950197 come after all 8 column plots; those of 5014790 Graph3 before their plots).
        for (ty, yid, xid, off) in error_bars {
            let target = plot_yid.iter().position(|&y| y == xid);
            let (Some(err), Some(k)) = (self.column_ref(yid), target) else {
                self.warn(
                    off,
                    gname,
                    "error bar without a column or a plot it belongs to; not decoded",
                );
                continue;
            };
            if ty == 233 {
                plots[k].x_error = Some(err);
            } else {
                plots[k].y_error = Some(err);
            }
        }
        // The legend's rectangle is in page units like the layer's; its top-left corner becomes
        // axis coordinates.
        let legend = texts.legend.map(|(text, rect, _)| {
            let fx = if r > l { (rect[0] - l) / (r - l) } else { 0.0 };
            let fy = if b > t { (b - rect[1]) / (b - t) } else { 0.0 };
            TextLabel {
                text,
                x: axis_at(&x, fx),
                y: axis_at(&y, fy),
                size: 0.0,
            }
        });
        Ok(Some((
            Layer {
                frame,
                x,
                y,
                plots,
                texts: Vec::new(),
                legend,
            },
            model_index,
        )))
    }

    fn plot_style(&mut self, ch: &Fields<'_>, kind: PlotKind, gname: &str) -> Result<PlotStyle> {
        let off = ch.rec.offset;
        let line_width = f64::from(ch.u16(0x15)?) / 500.0;
        let symbol_size = f64::from(ch.u16(0x19)?) / 500.0;
        let shape = ch.u8(0x17)?;
        let shows_symbols = matches!(kind, PlotKind::Scatter | PlotKind::LineSymbol);
        let symbol = match symbol_of(shape) {
            Some(s) if shows_symbols => s,
            // Other kinds draw no symbol; the stored shape means nothing for them.
            _ if !shows_symbols => Symbol::None,
            _ => {
                self.warn(
                    off,
                    gname,
                    format!("symbol shape {shape} (number or letter) has no model equivalent; square used"),
                );
                Symbol::Square
            }
        };
        // Interior 1 to 7 (open, dot, hollow, plus, x, minus, pipe) leave the symbol unfilled,
        // as in LabPlot's importer; 0 is solid, 8 to 11 half filled.
        let symbol_hollow = matches!(ch.u8(0x18)?, 1..=7);
        let style_code = ch.u8(0x12)?;
        if style_code != 0 {
            self.warn(
                off,
                gname,
                format!("line style {style_code} (dashed or dotted) not mapped; drawn solid"),
            );
        }
        // Scatter plots are drawn in their symbol colour; an automatic symbol colour follows
        // the line colour, which is also the colour of every other kind.
        let line_colour = if ch.len() >= 0x16E {
            Some(ch.bytes(0x16A, 4)?)
        } else {
            None
        };
        let symbol_colour = if ch.len() >= 0x136 {
            Some(ch.bytes(0x132, 4)?)
        } else {
            None
        };
        let raw = match (kind, symbol_colour) {
            (PlotKind::Scatter, Some(c)) if !(c[3] == 0xFF && c[0] == 0xF7) => Some(c),
            _ => line_colour,
        };
        let color = match raw.map(colour) {
            Some(Colour::Rgb(c)) => c,
            Some(Colour::Unresolved(why)) => {
                self.warn(
                    off,
                    gname,
                    format!("plot colour not resolved ({why}); black used"),
                );
                Rgba::default()
            }
            None => {
                self.warn(
                    off,
                    gname,
                    "curve header too short for a colour; black used",
                );
                Rgba::default()
            }
        };
        Ok(PlotStyle {
            color,
            line_width,
            symbol,
            symbol_size,
            symbol_hollow,
            dash: Vec::new(),
        })
    }
}

/// The file stores an axis break's position as a percent of the axis length (30.0 for 30 %);
/// the model holds a fraction.
fn break_fraction(percent: f64) -> f64 {
    percent / 100.0
}

#[cfg(test)]
mod break_tests {
    use super::{break_fraction, eval_factor, renumber_legend, symbol_of};
    use ordinate_model::Symbol;

    #[test]
    fn factors_as_the_corpus_writes_them() {
        assert_eq!(eval_factor("1e-9"), Some(1e-9));
        assert_eq!(eval_factor("1E-12"), Some(1e-12));
        assert_eq!(eval_factor("10000"), Some(10000.0));
        assert_eq!(eval_factor("1/16"), Some(0.0625));
        assert_eq!(eval_factor("0.010000"), Some(0.01));
        let v = eval_factor("1E-6*0.0015").unwrap();
        assert!((v - 1.5e-9).abs() < 1e-24);
        let v = eval_factor("(0.25*0.25*5*1e-7)").unwrap();
        assert!((v - 3.125e-8).abs() < 1e-22);
        let v = eval_factor("((0.1*2.067*10^-15)/(4*Pi*10^-7))^-1").unwrap();
        let want = 1.0 / ((0.1 * 2.067e-15) / (4.0 * std::f64::consts::PI * 1e-7));
        assert!((v / want - 1.0).abs() < 1e-12, "{v} {want}");
        assert_eq!(eval_factor("2^-1"), Some(0.5));
        assert_eq!(eval_factor("-2^2"), Some(-4.0));
    }

    #[test]
    fn bad_factors_are_none() {
        for t in ["", "abc", "1e", "(1", "1)", "1//2", "1/0", "pix"] {
            assert_eq!(eval_factor(t), None, "{t:?}");
        }
        let deep = "(".repeat(10_000) + "1" + &")".repeat(10_000);
        assert_eq!(eval_factor(&deep), None);
        let negs = "-".repeat(10_000) + "1";
        assert_eq!(eval_factor(&negs), None);
    }

    #[test]
    fn legend_numbers_follow_the_model_plots() {
        // Layer 1: curve 2 is an error bar, so Origin's plot 3 is the model's plot 2.
        let maps = vec![vec![Some(0), None, Some(1)], vec![Some(0)]];
        let (t, lost) = renumber_legend(
            "\\l(1) %(1)\r\n\\l(3, Size: 10 ) %(3,@LG)\r\n\\l(2) %(2.1) %(?Y) 100%",
            0,
            &maps,
        );
        assert_eq!(
            t,
            "\\l(1) %(1)\r\n\\l(2, Size: 10 ) %(2,@LG)\r\n\\l(0) %(2.1) %(?Y) 100%"
        );
        assert_eq!(lost, ["2"]);
    }

    #[test]
    fn symbol_indices() {
        assert_eq!(symbol_of(0), Some(Symbol::None));
        assert_eq!(symbol_of(8), Some(Symbol::Star));
        assert_eq!(symbol_of(18), Some(Symbol::FivePointStar));
        assert_eq!(symbol_of(20), Some(Symbol::Circle));
        assert_eq!(symbol_of(11), None);
    }

    #[test]
    fn a_break_at_30_percent_is_0_3() {
        assert_eq!(break_fraction(30.0), 0.3);
        assert_eq!(break_fraction(100.0), 1.0);
    }
}
