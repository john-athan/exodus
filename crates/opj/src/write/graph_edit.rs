//! Value edits of a file's own graphs: axis ranges, scale, ticks and titles, plot colours, line
//! and symbol styles, a plot hidden, the text of a label or legend (`docs/saving.md`, "Graphs").
//!
//! Each edit names its graph by window id, then a layer, an axis or a plot by its index in the
//! model's [`Layer::plots`], or a text by its index in [`Layer::texts`]. It patches the bytes of
//! the one record that holds the field (the layer header, the curve header, a text's block 2
//! and, in `.opj`, the text's header that holds its size) and sets the same field in the
//! edited project, to the value the file will read back as: a width stored in 1/500 pt reads
//! back rounded, and the project holds that rounded value. Every other record keeps its bytes.
//!
//! What is checked before anything is patched (each a refusal with its reason):
//!
//! * the graph, layer, plot or text is the one the model shows, found the way the reader finds
//!   it (plots in curve order, error bars and hidden curves left out; texts in annotation order);
//! * the stored text is the shown text (no plot numbers renumbered, no `%(page.longname$)` or
//!   `$(x)` substituted), so writing the shown text back loses nothing;
//! * the value fits the field.
//!
//! [`ProjectEdit::to_bytes`] then reads the whole file back and refuses it unless the project is
//! the edited one: the proof that the bytes say what the edit meant.

mod axis_edit;
pub use axis_edit::AxisSupport;
pub(super) use axis_edit::{AxisPatches, break_list_end};

use super::{Backend, Changes, Item, ProjectEdit, refuse};
use crate::codepage::CodePage;
use crate::error::Result;
use crate::fontcp::decode_annotation_text;
use crate::graph::{
    Colour, color_map, colour, dash_pattern, level_block, level_colour, scale_of, symbol_of,
};
use crate::opju_tree::{Frame, Tree};
use crate::records::{AnnotationRec, Block2, RecordFile, WindowRec};
use exodus_model::{
    AxisSide, ColorMap, Folder, Layer, PlotKind, Rgba, Scale, Symbol, Window, WindowId,
    indexed_color,
};
use std::collections::{BTreeMap, BTreeSet};

mod figure;
mod layerframe;
mod plot_edit;
pub use plot_edit::has_fill_field;
mod shape_record;
pub(super) use plot_edit::type_code;
mod structure;

/// Which axis of a layer an edit is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphAxis {
    X,
    Y,
}

/// The layer header fields of one axis: from and to (f64, to at from + 8), the major step
/// (f64), the minor tick count (u8) and the scale code (u8).
pub(super) struct AxisAt {
    pub from: usize,
    pub step: usize,
    pub minor: usize,
    pub scale: usize,
}

pub(super) const AXIS_AT: [AxisAt; 2] = [
    AxisAt {
        from: 0x0F,
        step: 0x1F,
        minor: 0x37,
        scale: 0x38,
    },
    AxisAt {
        from: 0x3A,
        step: 0x4A,
        minor: 0x62,
        scale: 0x63,
    },
];

/// Layer header: Origin's element scale factor (f64), when the header is long enough.
const LAYER_FACTOR: usize = 0x8B;

/// Curve header fields.
const CURVE_Y: usize = 0x04;
const LINE_STYLE: usize = 0x12;
const LINE_WIDTH: usize = 0x15;
const SYMBOL_SHAPE: usize = 0x17;
const SYMBOL_INTERIOR: usize = 0x18;
const SYMBOL_SIZE: usize = 0x19;
const CURVE_SHOW: usize = 0x26;
const SHOW_BIT: u8 = 0x40;
const CURVE_TYPE: usize = 0x4C;
const SYMBOL_COLOUR: usize = 0x132;
const SYMBOL_EDGE: usize = 0x136;
const LINE_COLOUR: usize = 0x16A;

/// Annotation header fields.
const ANN_KIND: usize = 0x02;
const ANN_ATTACH: usize = 0x28;
const ANN_NAME: usize = 0x46;
/// `.opj` only: the size of the text's block 2, u16 (5 398 of the 5 398 texts in the corpus's
/// `.opj` files); byte 0x27 is 0 in all of them. `.opju` headers hold no such field.
const OPJ_TEXT_SIZE: usize = 0x25;

/// Curve types of error bars (stored as curves, drawn with their plot).
fn is_error_bar(ty: u8) -> bool {
    matches!(ty, 231 | 254 | 233)
}

/// One record a graph edit replaces: by window, layer and curve, or by the annotation's place
/// in the layer's annotations read depth first (groups included, as the reader reads them).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum GRec {
    /// A window's header (the page size).
    Window(usize),
    Layer(usize, usize),
    Curve(usize, usize, usize),
    /// A curve's data record (the colour levels of a colour-mapped plot).
    CurveData(usize, usize, usize),
    AnnHeader(usize, usize, usize),
    AnnText(usize, usize, usize),
    /// An annotation's block 1 (size, rotation and box of a text).
    AnnBlock1(usize, usize, usize),
}

/// The graph records as read, and the payloads the edits gave some of them.
#[derive(Debug, Default)]
pub(super) struct GraphEdits {
    /// The file's windows in the `.opj` record types (also for `.opju`, as the reader sees them).
    pub(super) windows: Vec<WindowRec>,
    /// The name of each dataset, by its place (dataset id - 1).
    pub(super) ds_names: Vec<String>,
    pub(super) cp: CodePage,
    pub(super) patches: BTreeMap<GRec, Vec<u8>>,
    /// Axis formatting edits (`axis_edit.rs`).
    pub(super) axis: AxisPatches,
    /// The graphs an edit touched.
    pub(super) edited: BTreeSet<WindowId>,
    /// Their names, for the reader's warnings (which name their graph by name).
    pub(super) edited_names: BTreeSet<String>,
    /// Objects added and deleted (`graph_edit/structure.rs`).
    pub(super) st: structure::Structure,
    /// Plots hidden in this session by window, layer and curve, as they were drawn.
    pub(super) hidden_now: BTreeMap<(usize, usize, usize), exodus_model::Plot>,
}

/// The annotations of a layer depth first, with whether each sits inside a group.
fn flat<'r>(list: &'r [AnnotationRec], inner: bool, out: &mut Vec<(&'r AnnotationRec, bool)>) {
    for a in list {
        out.push((a, inner));
        if let Block2::Group { members, .. } = &a.block2 {
            flat(members, true, out);
        }
    }
}

/// The `k`-th annotation depth first.
fn nth_mut<'r>(list: &'r mut [AnnotationRec], k: &mut usize) -> Option<&'r mut AnnotationRec> {
    for a in list.iter_mut() {
        if *k == 0 {
            return Some(a);
        }
        *k -= 1;
        if let Block2::Group { members, .. } = &mut a.block2
            && let Some(found) = nth_mut(members, k)
        {
            return Some(found);
        }
    }
    None
}

fn u16_at(h: &[u8], at: usize) -> Option<u16> {
    h.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}

fn f64_at(h: &[u8], at: usize) -> Option<f64> {
    h.get(at..at + 8)
        .map(|b| f64::from_le_bytes(b.try_into().expect("8 bytes")))
}

fn put(h: &mut [u8], at: usize, bytes: &[u8], what: &str) -> Result<()> {
    h.get_mut(at..at + bytes.len())
        .ok_or_else(|| refuse(format!("the record is too short for the {what}")))?
        .copy_from_slice(bytes);
    Ok(())
}

/// The element scale factor the reader applies to sizes in this layer (1 when it applies none).
fn layer_factor(header: &[u8]) -> f64 {
    let f = if header.len() >= LAYER_FACTOR + 8 {
        f64_at(header, LAYER_FACTOR).unwrap_or(1.0)
    } else {
        1.0
    };
    if f.is_finite() && f > 0.0 && f <= 10.0 {
        f
    } else {
        1.0
    }
}

/// A colour as Origin stores an RGB one: `r g b 01`.
fn rgb_field(c: Rgba) -> Result<[u8; 4]> {
    if c.3 != 255 {
        return Err(refuse(
            "where Origin stores a transparency here is not known; only opaque colours are written",
        ));
    }
    Ok([c.0, c.1, c.2, 1])
}

fn rgb_of(b: &[u8]) -> Option<Rgba> {
    match colour(b) {
        Colour::Rgb(c) => Some(c),
        Colour::Unresolved(_) => None,
    }
}

/// Origin's scale code of a scale (the reader's `scale_of` the other way).
pub(super) fn scale_code(s: Scale) -> u8 {
    match s {
        Scale::Linear => 0,
        Scale::Log10 => 1,
        Scale::Probability => 2,
        Scale::Reciprocal => 4,
        Scale::Ln => 7,
        Scale::Log2 => 8,
    }
}

/// Origin's symbol shape of a symbol; `keep` is the stored code, kept when it already means it
/// (20, the shaded sphere, reads as a circle).
pub(super) fn symbol_code(s: Symbol, keep: u8) -> u8 {
    if symbol_of(keep) == Some(s) {
        return keep;
    }
    (0..=19)
        .find(|&c| symbol_of(c) == Some(s))
        .expect("every symbol has a code")
}

/// The sizes the reader derives from a curve header: line width, dash, symbol size, the edge
/// of an open symbol, all as drawn (times the layer's factor where the reader applies it).
struct Sizes {
    line_width: f64,
    dash: Vec<f64>,
    symbol_size: f64,
    symbol_edge: Option<f64>,
}

fn sizes(h: &[u8], kind: PlotKind, f: f64) -> Option<Sizes> {
    let lw = f64::from(u16_at(h, LINE_WIDTH)?) / 500.0;
    let sz = f64::from(u16_at(h, SYMBOL_SIZE)?) / 500.0;
    let code = if kind == PlotKind::Box {
        0
    } else {
        *h.get(LINE_STYLE)?
    };
    let w = if lw > 0.0 { lw.max(0.5) } else { 1.0 };
    let dash = dash_pattern(code)
        .map(|u| u.iter().map(|u| u * w * f).collect())
        .unwrap_or_default();
    let shows = matches!(kind, PlotKind::Scatter | PlotKind::LineSymbol);
    let hollow = matches!(h.get(SYMBOL_INTERIOR)?, 1..=7);
    let symbol_edge = if hollow && shows && h.len() > SYMBOL_EDGE {
        match h[SYMBOL_EDGE] {
            0xFF => None,
            p => Some(sz * f64::from(p) / 200.0),
        }
    } else {
        None
    };
    Some(Sizes {
        line_width: lw * f,
        dash,
        symbol_size: sz * f,
        symbol_edge: symbol_edge.map(|e| e * f),
    })
}

/// What of an axis is in Origin's automatic colour ([`ProjectEdit::auto_axis_colours`]).
#[derive(Clone, Copy, Default)]
struct AutoColours {
    line: bool,
    /// The line on the opposite side of the frame.
    across: bool,
    label: bool,
    title: bool,
}

/// Gives the axes of `l` that take the first plot's colour the colour `first`.
fn follow_first_plot(l: &mut exodus_model::Layer, auto: [AutoColours; 2], first: Rgba) {
    for (a, auto) in [&mut l.x, &mut l.y].into_iter().zip(auto) {
        let across = a.opposite_color.unwrap_or(a.color);
        if auto.line {
            a.color = first;
        }
        a.opposite_color = Some(if auto.across { first } else { across });
        a.settle_opposite();
        if auto.label {
            a.label_color = a.color;
        }
        if auto.title {
            a.title_color = a.color;
        }
    }
}

/// What the reader makes of a layer's annotations: the title of each name, the legend, the
/// free texts, each by its place depth first.
#[derive(Default)]
struct Slots {
    titles: Vec<(String, usize)>,
    legend: Option<usize>,
    texts: Vec<usize>,
}

/// Plot numbers in `\l(n)`, `\L(n)`, `%(n)` and `\l(L.n)` rewritten by `map(layer, n)` (layer
/// from 0, `None` for the text's own; numbers from 1). References that are not numbers stay.
/// `Err` names a number the map does not have.
fn renumber(
    text: &str,
    map: &dyn Fn(Option<usize>, usize) -> Option<usize>,
) -> std::result::Result<String, String> {
    let mut out = String::with_capacity(text.len());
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
                let m = map(layer, n).ok_or_else(|| reference.trim().to_string())?;
                match layer {
                    Some(l) => out.push_str(&format!("{}.{m}", l + 1)),
                    None => out.push_str(&m.to_string()),
                }
                out.push_str(option);
            }
            None => out.push_str(body),
        }
        out.push(')');
        rest = &tail[lead + close + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// The lines `new` has after all of `old`, with the line break before them.
fn added_lines<'a>(old: &str, new: &'a str) -> Option<&'a str> {
    let lines = new.strip_prefix(old.trim_end())?;
    (lines.starts_with(['\n', '\r']) && !lines.trim().is_empty()).then_some(lines)
}

/// Text the reader replaces for display: written, it would read back as something else.
const SUBSTITUTED: [&str; 2] = ["%(page.longname$)", "$("];

/// Function plots' points are computed from the formula over the x range when the file is
/// read; the file holds none. Compared without them in the graphs an edit touched.
pub(super) fn blank_function_points(f: &mut Folder, ids: &BTreeSet<WindowId>) {
    for w in &mut f.windows {
        if let Window::Graph(g) = w
            && ids.contains(&g.id)
        {
            for p in g.layers.iter_mut().flat_map(|l| l.plots.iter_mut()) {
                if let Some(fc) = &mut p.function {
                    fc.x.clear();
                    fc.y.clear();
                }
            }
        }
    }
    for s in &mut f.folders {
        blank_function_points(s, ids);
    }
}

impl GraphEdits {
    /// The record's payload as the edits left it.
    fn payload(&self, loc: GRec) -> Option<&[u8]> {
        if let Some(p) = self.patches.get(&loc) {
            return Some(p);
        }
        if let Some(p) = self.new_payload(loc) {
            return Some(p);
        }
        let layer = |w: usize, l: usize| self.windows.get(w)?.layers.get(l);
        match loc {
            GRec::Window(w) => Some(&self.windows.get(w)?.header.payload),
            GRec::Layer(w, l) => Some(&layer(w, l)?.header.payload),
            GRec::Curve(w, l, c) => Some(&layer(w, l)?.curves.get(c)?.header.payload),
            GRec::CurveData(w, l, c) => Some(&layer(w, l)?.curves.get(c)?.data.payload),
            GRec::AnnHeader(w, l, k) | GRec::AnnText(w, l, k) | GRec::AnnBlock1(w, l, k) => {
                let mut all = Vec::new();
                flat(&layer(w, l)?.annotations, false, &mut all);
                let (a, _) = all.get(k)?;
                match loc {
                    GRec::AnnHeader(..) => Some(&a.header.payload),
                    GRec::AnnBlock1(..) => Some(&a.block1.payload),
                    _ => match &a.block2 {
                        Block2::Data(r) => Some(&r.payload),
                        Block2::Group { .. } => None,
                    },
                }
            }
        }
    }

    /// The decoded name of an annotation, as the reader reads it.
    pub(super) fn ann_name(&self, h: &[u8]) -> String {
        let n = h.len().saturating_sub(ANN_NAME).min(41);
        self.cp
            .decode_cstr(h.get(ANN_NAME..ANN_NAME + n).unwrap_or_default())
    }

    /// The text a block 2 holds: up to its first NUL, decoded as the reader decodes it.
    fn text_of(&self, block2: &[u8]) -> String {
        let end = block2.iter().position(|&b| b == 0).unwrap_or(block2.len());
        decode_annotation_text(self.cp, &block2[..end])
    }

    /// The annotations the reader turns into titles, the legend and free texts, in its order
    /// (`graph.rs` `layer_texts`).
    fn slots(&self, w: usize, l: usize) -> Slots {
        let mut out = Slots::default();
        let Some(layer) = self.windows.get(w).and_then(|x| x.layers.get(l)) else {
            return out;
        };
        let mut all = Vec::new();
        flat(&layer.annotations, false, &mut all);
        let _ = &all;
        for k in 0..self.ann_total(w, l) {
            if self.st.ann_del.contains(&(w, l, k)) {
                continue;
            }
            let (Some(h), text) = (
                self.payload(GRec::AnnHeader(w, l, k)),
                self.payload(GRec::AnnText(w, l, k)),
            ) else {
                continue;
            };
            let name = self.ann_name(h);
            let kind = h.get(ANN_KIND).copied().unwrap_or(0xFF);
            let attach = h.get(ANN_ATTACH).copied();
            let hidden = attach.is_some_and(|b| b & 0x10 != 0);
            match name.as_str() {
                "XB" | "XT" | "YL" | "YR" => {
                    if attach != Some(0x32) && text.is_some() {
                        out.titles.push((name, k));
                    }
                }
                n if (n.starts_with("_X") || n.starts_with("_Y")) && n.ends_with("UserTicks") => {}
                "OB" | "OT" | "OL" | "OR" | "FB" | "FT" | "FL" | "FR" | "ZF" | "ZB" => {}
                _ if kind != 0 || hidden => {}
                "Legend" | "legend" if out.legend.is_none() => {
                    if text.is_some() {
                        out.legend = Some(k);
                    }
                }
                n if n.to_ascii_lowercase().starts_with("legend") => {}
                _ => {
                    if text.is_some_and(|t| !self.text_of(t).trim().is_empty()) {
                        out.texts.push(k);
                    }
                }
            }
        }
        out
    }
}

impl ProjectEdit {
    /// The window index of a graph the file holds, with as many layers as the model shows.
    pub(super) fn graph_window(&self, graph: WindowId) -> Result<usize> {
        let wi = (graph.0 as usize)
            .checked_sub(1)
            .filter(|&i| i < self.graph.windows.len())
            .ok_or_else(|| refuse(format!("the file holds no window {}", graph.0)))?;
        match self.before.project.root.window(graph) {
            Some(Window::Graph(g)) if g.layers.len() == self.graph.windows[wi].layers.len() => {
                Ok(wi)
            }
            Some(Window::Graph(g)) => Err(refuse(format!(
                "graph {} has {} layers in the file but {} were read",
                g.name,
                self.graph.windows[wi].layers.len(),
                g.layers.len()
            ))),
            _ => Err(refuse(format!(
                "window {} is not a graph the file holds (a graph made in Exodus stays in its companion file)",
                graph.0
            ))),
        }
    }

    fn graph_layer(&self, graph: WindowId, layer: usize) -> Result<(usize, &Layer)> {
        let wi = self.graph_window(graph)?;
        let l = match self.after.root.window(graph) {
            Some(Window::Graph(g)) => g.layers.get(layer),
            _ => None,
        }
        .ok_or_else(|| refuse(format!("the graph has no layer {}", layer + 1)))?;
        Ok((wi, l))
    }

    fn layer_mut(&mut self, graph: WindowId, layer: usize) -> &mut Layer {
        match self.after.root.window_mut(graph) {
            Some(Window::Graph(g)) => &mut g.layers[layer],
            _ => unreachable!("checked by graph_layer"),
        }
    }

    fn mark_graph(&mut self, graph: WindowId) {
        self.graph.edited.insert(graph);
        if let Some(w) = self.before.project.root.window(graph) {
            self.graph.edited_names.insert(w.name().to_string());
        }
    }

    /// In an `.opju`, the frame of the record `loc` must be the one the writer writes there.
    fn check_frame(&self, loc: GRec) -> Result<()> {
        let Backend::Opju(o, _) = &self.backend else {
            return Ok(());
        };
        if self.graph.is_new(loc) {
            return Ok(());
        }
        let t = o.tree();
        let found = |w: usize, l: usize| t.windows.get(w).and_then(|x| x.layers.get(l));
        let (frame, want) = match loc {
            GRec::Window(w) => (t.windows.get(w).map(|x| x.header.frame), Frame::Token),
            GRec::Layer(w, l) => (found(w, l).map(|x| x.header.frame), Frame::Token),
            GRec::Curve(w, l, c) => (
                found(w, l)
                    .and_then(|x| x.curves.get(c))
                    .map(|x| x.header.frame),
                Frame::Token,
            ),
            GRec::CurveData(w, l, c) => (
                found(w, l)
                    .and_then(|x| x.curves.get(c))
                    .map(|x| x.data.frame),
                Frame::Raw,
            ),
            GRec::AnnText(w, l, k) => (
                found(w, l)
                    .and_then(|x| x.annotations.get(k))
                    .map(|x| x.block2.frame),
                Frame::Raw,
            ),
            GRec::AnnHeader(w, l, k) => (
                found(w, l)
                    .and_then(|x| x.annotations.get(k))
                    .map(|x| x.header.frame),
                Frame::Token,
            ),
            GRec::AnnBlock1(w, l, k) => (
                found(w, l)
                    .and_then(|x| x.annotations.get(k))
                    .map(|x| x.block1.frame),
                Frame::Token,
            ),
        };
        match frame {
            Some(f) if f == want => Ok(()),
            Some(f) => Err(refuse(format!(
                "the record is framed as {f:?}; the writer writes {want:?} records here only"
            ))),
            None => Err(refuse("the record is not where the file's walk placed it")),
        }
    }

    fn patch(&mut self, graph: WindowId, loc: GRec, payload: Vec<u8>) {
        self.graph.patches.insert(loc, payload);
        self.mark_graph(graph);
    }

    // -- axes ----------------------------------------------------------------------------------

    fn axis_header(&self, graph: WindowId, layer: usize) -> Result<(usize, Vec<u8>)> {
        let (wi, _) = self.graph_layer(graph, layer)?;
        let loc = GRec::Layer(wi, layer);
        self.check_frame(loc)?;
        let h = self
            .graph
            .payload(loc)
            .ok_or_else(|| refuse("the layer header is missing"))?
            .to_vec();
        Ok((wi, h))
    }

    /// Refuses a change of `what` on an axis with a shown break: where a break stands, and
    /// whether it is drawn, follows the axis's range and scale (the reader drops breaks outside
    /// the range and places them on the scale), so the axis would read back otherwise.
    fn no_breaks(&self, wi: usize, layer: usize, axis: GraphAxis, what: &str) -> Result<()> {
        let code = [2u8, 4][axis as usize];
        if self.graph.windows[wi].layers[layer]
            .axis_breaks
            .iter()
            .any(|b| b.payload.get(0x02) == Some(&code))
        {
            return Err(refuse(format!(
                "the axis has a break, which follows its range and scale; a {what} change on an axis with breaks is not written yet"
            )));
        }
        Ok(())
    }

    /// Sets an axis's range (From, To).
    pub fn set_axis_range(
        &mut self,
        graph: WindowId,
        layer: usize,
        axis: GraphAxis,
        from: f64,
        to: f64,
    ) -> Result<()> {
        if !from.is_finite() || !to.is_finite() {
            return Err(refuse("an axis range must be finite numbers"));
        }
        let (wi, mut h) = self.axis_header(graph, layer)?;
        let k = axis as usize;
        self.no_breaks(wi, layer, axis, "range")?;
        let at = &AXIS_AT[k];
        // With the axis's "Reverse" box ticked the file holds the range the other way round.
        let (first, last) = if crate::axis_flags::reversed(&h, k) {
            (to, from)
        } else {
            (from, to)
        };
        put(&mut h, at.from, &first.to_le_bytes(), "axis range")?;
        put(&mut h, at.from + 8, &last.to_le_bytes(), "axis range")?;
        // The stored step runs the way the axis does.
        if let Some(step) = h
            .get(at.step..at.step + 8)
            .and_then(|b| b.try_into().ok())
            .map(f64::from_le_bytes)
            .filter(|s| s.is_finite() && *s != 0.0)
        {
            let step = step.abs().copysign(last - first);
            put(&mut h, at.step, &step.to_le_bytes(), "axis range")?;
        }
        self.patch(graph, GRec::Layer(wi, layer), h);
        let l = self.layer_mut(graph, layer);
        let a = if k == 0 { &mut l.x } else { &mut l.y };
        a.from = from;
        a.to = to;
        Ok(())
    }

    /// Sets an axis's scale.
    pub fn set_axis_scale(
        &mut self,
        graph: WindowId,
        layer: usize,
        axis: GraphAxis,
        scale: Scale,
    ) -> Result<()> {
        let (wi, mut h) = self.axis_header(graph, layer)?;
        let k = axis as usize;
        self.no_breaks(wi, layer, axis, "scale")?;
        if scale != Scale::Linear && self.layer_mut(graph, layer).space.is_some() {
            return Err(refuse("the axes of a 3D graph are linear"));
        }
        let code = scale_code(scale);
        debug_assert_eq!(scale_of(code), Some(scale));
        put(&mut h, AXIS_AT[k].scale, &[code], "axis scale")?;
        self.patch(graph, GRec::Layer(wi, layer), h);
        let l = self.layer_mut(graph, layer);
        if k == 0 {
            l.x.scale = scale;
        } else {
            l.y.scale = scale;
        }
        Ok(())
    }

    /// Sets an axis's major tick step. `None` (automatic) is written only where the file
    /// already has it: how Origin marks a step as automatic is not known.
    pub fn set_axis_step(
        &mut self,
        graph: WindowId,
        layer: usize,
        axis: GraphAxis,
        step: Option<f64>,
    ) -> Result<()> {
        let k = axis as usize;
        let (_, l) = self.graph_layer(graph, layer)?;
        let now = if k == 0 {
            l.x.major_step
        } else {
            l.y.major_step
        };
        let Some(step) = step else {
            if now.is_none() {
                return Ok(());
            }
            return Err(refuse(
                "an automatic major step: how Origin marks a step as automatic is not known",
            ));
        };
        if !step.is_finite() || step <= 0.0 {
            return Err(refuse("a major step must be a positive number"));
        }
        let (wi, mut h) = self.axis_header(graph, layer)?;
        let (_, l) = self.graph_layer(graph, layer)?;
        let a = if k == 0 { &l.x } else { &l.y };
        // Stored negative on a reversed axis.
        let way = if crate::axis_flags::reversed(&h, k) {
            a.from - a.to
        } else {
            a.to - a.from
        };
        let stored = step.copysign(way);
        put(&mut h, AXIS_AT[k].step, &stored.to_le_bytes(), "major step")?;
        self.patch(graph, GRec::Layer(wi, layer), h);
        let l = self.layer_mut(graph, layer);
        if k == 0 {
            l.x.major_step = Some(step);
        } else {
            l.y.major_step = Some(step);
        }
        Ok(())
    }

    /// Sets the number of minor ticks between major ones (0 to 255).
    pub fn set_axis_minor(
        &mut self,
        graph: WindowId,
        layer: usize,
        axis: GraphAxis,
        count: u32,
    ) -> Result<()> {
        let n = u8::try_from(count)
            .map_err(|_| refuse("the file holds at most 255 minor ticks between major ones"))?;
        let (wi, mut h) = self.axis_header(graph, layer)?;
        let k = axis as usize;
        put(&mut h, AXIS_AT[k].minor, &[n], "minor tick count")?;
        self.patch(graph, GRec::Layer(wi, layer), h);
        let l = self.layer_mut(graph, layer);
        if k == 0 {
            l.x.minor_count = count;
        } else {
            l.y.minor_count = count;
        }
        Ok(())
    }

    /// Sets an axis title's text. The title object must exist in the file (the reader takes
    /// the one on the axis's side, else the other side's).
    pub fn set_axis_title(
        &mut self,
        graph: WindowId,
        layer: usize,
        axis: GraphAxis,
        text: &str,
    ) -> Result<()> {
        let (wi, l) = self.graph_layer(graph, layer)?;
        let a = if axis == GraphAxis::X { &l.x } else { &l.y };
        let side = crate::axis_flags::record_side(
            &self.graph.windows[wi].layers[layer].axis_params[axis as usize],
            axis as usize,
        );
        let (near, far) = match (axis, side) {
            (GraphAxis::X, AxisSide::Top) => ("XT", "XB"),
            (GraphAxis::X, _) => ("XB", "XT"),
            (GraphAxis::Y, AxisSide::Right) => ("YR", "YL"),
            (GraphAxis::Y, _) => ("YL", "YR"),
        };
        let shown = a.title.clone();
        let slots = self.graph.slots(wi, layer);
        let find = |n: &str| slots.titles.iter().find(|(t, _)| t == n).map(|t| t.1);
        let k = find(near).or_else(|| find(far)).ok_or_else(|| {
            refuse("the file stores no title object for this axis; adding one is not written yet")
        })?;
        self.write_text(graph, wi, layer, k, &shown, text, false)?;
        let l = self.layer_mut(graph, layer);
        if axis == GraphAxis::X {
            l.x.title = text.to_string();
        } else {
            l.y.title = text.to_string();
        }
        Ok(())
    }

    // -- texts ---------------------------------------------------------------------------------

    /// Sets the text of free text `index` of a layer ([`Layer::texts`]). An empty text would
    /// remove the label (the reader drops empty ones) and is refused.
    pub fn set_text(
        &mut self,
        graph: WindowId,
        layer: usize,
        index: usize,
        text: &str,
    ) -> Result<()> {
        let (wi, l) = self.graph_layer(graph, layer)?;
        let shown = l
            .texts
            .get(index)
            .map(|t| t.text.clone())
            .ok_or_else(|| refuse(format!("the layer has no text {}", index + 1)))?;
        let count = l.texts.len();
        if text.trim().is_empty() {
            return Err(refuse(
                "an empty text removes the label; deleting a label is not written yet",
            ));
        }
        let slots = self.graph.slots(wi, layer);
        if slots.texts.len() != count {
            return Err(refuse(format!(
                "the layer stores {} texts and shows {count} (point labels or texts emptied for display); which one is meant cannot be told",
                slots.texts.len()
            )));
        }
        self.write_text(graph, wi, layer, slots.texts[index], &shown, text, true)?;
        self.layer_mut(graph, layer).texts[index].text = text.to_string();
        Ok(())
    }

    /// Sets the text of a layer's legend.
    pub fn set_legend_text(&mut self, graph: WindowId, layer: usize, text: &str) -> Result<()> {
        let (wi, l) = self.graph_layer(graph, layer)?;
        let shown = l
            .legend
            .as_ref()
            .map(|t| t.text.clone())
            .ok_or_else(|| refuse("the layer has no legend; adding one is not written yet"))?;
        let k = self
            .graph
            .slots(wi, layer)
            .legend
            .ok_or_else(|| refuse("the legend object was not found in the file"))?;
        self.write_text(graph, wi, layer, k, &shown, text, true)?;
        if let Some(t) = &mut self.layer_mut(graph, layer).legend {
            t.text = text.to_string();
        }
        Ok(())
    }

    /// The plot numbers of the model as the file numbers them (curves from 1), for each
    /// layer of the graph.
    fn to_file_numbers(
        &self,
        graph: WindowId,
        wi: usize,
        own: usize,
        text: &str,
    ) -> Result<String> {
        let g = match self.after.root.window(graph) {
            Some(Window::Graph(g)) => g,
            _ => return Err(refuse("not a graph")),
        };
        let maps: Vec<Option<Vec<usize>>> = g
            .layers
            .iter()
            .enumerate()
            .map(|(li, l)| self.plot_curves(wi, li, l).ok())
            .collect();
        let map = |layer: Option<usize>, n: usize| -> Option<usize> {
            let m = maps.get(layer.unwrap_or(own))?.as_ref()?;
            m.get(n.checked_sub(1)?).map(|c| c + 1)
        };
        renumber(text, &map).map_err(|n| {
            refuse(format!(
                "the text names plot {n}, which the layer does not have"
            ))
        })
    }

    /// Replaces the text of annotation `k`: the stored text must be the shown one (`shown`,
    /// with plot numbers as the file counts them when `plots` is set).
    #[allow(clippy::too_many_arguments)]
    fn write_text(
        &mut self,
        graph: WindowId,
        wi: usize,
        layer: usize,
        k: usize,
        shown: &str,
        text: &str,
        plots: bool,
    ) -> Result<()> {
        let loc = GRec::AnnText(wi, layer, k);
        self.check_frame(loc)?;
        let mut all = Vec::new();
        flat(
            &self.graph.windows[wi].layers[layer].annotations,
            false,
            &mut all,
        );
        if all.get(k).is_some_and(|(_, inner)| *inner) {
            return Err(refuse(
                "the text is a member of a group of objects; texts in groups are not written yet",
            ));
        }
        let old = self
            .graph
            .payload(loc)
            .ok_or_else(|| refuse("the text has no text record"))?
            .to_vec();
        if text.contains('\0') {
            return Err(refuse("a text cannot hold a NUL"));
        }
        if let Some(s) = SUBSTITUTED.iter().find(|s| text.contains(**s)) {
            return Err(refuse(format!(
                "{s} is replaced when the file is read; the text would read back otherwise"
            )));
        }
        let to_file = |t: &str| match plots {
            true => self.to_file_numbers(graph, wi, layer, t),
            false => Ok(t.to_string()),
        };
        let stored = self.graph.text_of(&old);
        let new_file = if to_file(shown).is_ok_and(|t| t == stored) {
            to_file(text)?
        } else if self.legend_over_hidden && to_file(shown).is_ok_and(|t| has_all(&stored, &t)) {
            // A new layer took curves over. Their lines, not shown since the curves left this
            // layer, go: the new text names the curves where they are now.
            to_file(text)?
        } else if let Some(lines) = added_lines(shown, text) {
            // The stored text differs from the one shown, but only lines at its end are new:
            // what is stored stays as it is and the lines follow it.
            // Lines the file holds for curves the graph does not have are not shown. One at the
            // end would run into the new line, one for the new curve would show it twice.
            let lines = to_file(lines)?;
            let last = |t: &str| {
                t.trim_end()
                    .lines()
                    .last()
                    .map(|l| l.trim_end().to_string())
            };
            let count = |t: &str| t.trim_end().lines().count();
            let ends_hidden = count(&stored) != count(shown)
                && last(&stored) != to_file(shown).ok().and_then(|t| last(&t));
            let twice = lines.trim().lines().any(|l| {
                let symbol = l.trim().split_inclusive(')').next().unwrap_or_default();
                symbol.starts_with("\\l(") && stored.contains(symbol)
            });
            if ends_hidden || twice {
                return Err(refuse(
                    "the stored text has a line that is not shown, for a curve the graph does not have; the new line would read back otherwise",
                ));
            }
            format!("{}{lines}", stored.trim_end())
        } else if let Some(kept) = added_lines(text, shown)
            .and_then(|lines| to_file(lines).ok())
            .and_then(|lines| stored.trim_end().strip_suffix(lines.trim_end()))
        {
            // The same the other way round: lines at the end go.
            kept.to_string()
        } else {
            return Err(refuse(
                "the stored text is not the one shown (plot numbers or values are filled in for display); writing it would lose them",
            ));
        };
        let opj = matches!(self.backend, Backend::Opj(_));
        let bytes = if opj {
            let b = self.graph.cp.encode(&new_file).ok_or_else(|| {
                refuse("the text has characters the .opj code page (Windows-1252) cannot hold")
            })?;
            if decode_annotation_text(self.graph.cp, &b) != new_file {
                return Err(refuse(
                    "the text would read back otherwise (a font that names its own code page)",
                ));
            }
            b
        } else {
            new_file.into_bytes()
        };
        // A text that fits keeps the record's size (`.opj` pads with NULs); a longer one ends
        // with its NUL, as Origin writes most texts.
        let mut payload = bytes;
        payload.push(0);
        if opj && payload.len() < old.len() {
            payload.resize(old.len(), 0);
        }
        if opj {
            let hl = GRec::AnnHeader(wi, layer, k);
            let mut h = self
                .graph
                .payload(hl)
                .ok_or_else(|| refuse("the text has no header"))?
                .to_vec();
            if u16_at(&h, OPJ_TEXT_SIZE).map(usize::from) != Some(old.len())
                || h.get(OPJ_TEXT_SIZE + 2) != Some(&0)
            {
                return Err(refuse(
                    "the text's header does not hold the text's size where every other .opj text does",
                ));
            }
            let n = u16::try_from(payload.len())
                .map_err(|_| refuse("an .opj text holds at most 65 534 bytes"))?;
            put(&mut h, OPJ_TEXT_SIZE, &n.to_le_bytes(), "text size")?;
            self.patch(graph, hl, h);
        }
        self.patch(graph, loc, payload);
        Ok(())
    }

    // -- plots ---------------------------------------------------------------------------------

    /// The curve of each model plot of a layer, as the reader pairs them: curves in order,
    /// error bars and hidden curves left out, each plot the next curve of its dataset.
    fn plot_curves(&self, wi: usize, li: usize, layer: &Layer) -> Result<Vec<usize>> {
        let mut cands = Vec::new();
        for ci in 0..self.graph.curve_total(wi, li) {
            if self.graph.st.cur_del.contains(&(wi, li, ci)) {
                continue;
            }
            let Some(h) = self.graph.payload(GRec::Curve(wi, li, ci)) else {
                continue;
            };
            let (Some(&ty), Some(&show), Some(yid)) =
                (h.get(CURVE_TYPE), h.get(CURVE_SHOW), u16_at(h, CURVE_Y))
            else {
                continue;
            };
            if is_error_bar(ty) || show & SHOW_BIT == 0 {
                continue;
            }
            let name = usize::from(yid)
                .checked_sub(1)
                .and_then(|i| self.graph.ds_names.get(i));
            cands.push((ci, name));
        }
        let mut out = Vec::new();
        let mut j = 0;
        for p in &layer.plots {
            while j < cands.len() && cands[j].1 != Some(&p.name) {
                j += 1;
            }
            let (ci, _) = cands.get(j).ok_or_else(|| {
                refuse(format!(
                    "plot {} was not found among the layer's curves",
                    p.name
                ))
            })?;
            out.push(*ci);
            j += 1;
        }
        Ok(out)
    }

    /// A plot's curve: window, curve index, header, kind, the layer's element factor.
    fn plot_curve(
        &self,
        graph: WindowId,
        layer: usize,
        plot: usize,
    ) -> Result<(usize, usize, Vec<u8>, PlotKind, f64)> {
        let (wi, l) = self.graph_layer(graph, layer)?;
        let p = l
            .plots
            .get(plot)
            .ok_or_else(|| refuse(format!("the layer has no plot {}", plot + 1)))?;
        if p.kind == PlotKind::ColorMap {
            return Err(refuse(
                "a colour-mapped plot is drawn from its levels; its style is not written",
            ));
        }
        let kind = p.kind;
        let ci = self.plot_curves(wi, layer, l)?[plot];
        let loc = GRec::Curve(wi, layer, ci);
        self.check_frame(loc)?;
        let h = self
            .graph
            .payload(loc)
            .ok_or_else(|| refuse("the curve header is missing"))?
            .to_vec();
        let f = layer_factor(
            self.graph
                .payload(GRec::Layer(wi, layer))
                .unwrap_or_default(),
        );
        Ok((wi, ci, h, kind, f))
    }

    /// Puts the sizes the reader derives from `h` into the plot's style.
    fn set_sizes(
        &mut self,
        graph: WindowId,
        layer: usize,
        plot: usize,
        h: &[u8],
        kind: PlotKind,
        f: f64,
    ) -> Result<()> {
        let s = sizes(h, kind, f).ok_or_else(|| refuse("the curve header is too short"))?;
        let st = &mut self.layer_mut(graph, layer).plots[plot].style;
        st.line_width = s.line_width;
        // A box chart's dash is its join line's, from the data record, whatever the width.
        if kind != PlotKind::Box {
            st.dash = s.dash;
        }
        // A size from a column keeps the column's factor; the header field names the column.
        if st.by_column.as_ref().is_none_or(|b| b.size.is_none()) {
            st.symbol_size = s.symbol_size;
        }
        st.symbol_edge = s.symbol_edge;
        Ok(())
    }

    /// Sets a plot's line width in points (stored in 1/500 pt, divided by the layer's element
    /// factor); the project holds the width the file reads back as.
    pub fn set_plot_line_width(
        &mut self,
        graph: WindowId,
        layer: usize,
        plot: usize,
        width: f64,
    ) -> Result<()> {
        let (wi, ci, mut h, kind, f) = self.plot_curve(graph, layer, plot)?;
        let raw = (width / f * 500.0).round();
        if !(0.0..=65535.0).contains(&raw) {
            return Err(refuse("a line width must be between 0 and 131 pt"));
        }
        put(
            &mut h,
            LINE_WIDTH,
            &(raw as u16).to_le_bytes(),
            "line width",
        )?;
        self.set_sizes(graph, layer, plot, &h, kind, f)?;
        self.patch(graph, GRec::Curve(wi, layer, ci), h);
        Ok(())
    }

    /// Sets a plot's line style: Origin's code, 0 solid, 1 dash, 2 dot, 3 dash dot, 4 dash dot
    /// dot, 5 short dash, 6 short dot, 7 short dash dot.
    pub fn set_plot_line_style(
        &mut self,
        graph: WindowId,
        layer: usize,
        plot: usize,
        code: u8,
    ) -> Result<()> {
        let (wi, ci, mut h, kind, f) = self.plot_curve(graph, layer, plot)?;
        if kind == PlotKind::Box {
            return Err(refuse(
                "a box chart keeps its outline style elsewhere; it is not written",
            ));
        }
        if dash_pattern(code).is_none() {
            return Err(refuse("Origin's line styles are the codes 0 to 7"));
        }
        put(&mut h, LINE_STYLE, &[code], "line style")?;
        self.set_sizes(graph, layer, plot, &h, kind, f)?;
        self.patch(graph, GRec::Curve(wi, layer, ci), h);
        Ok(())
    }

    /// Sets the symbol shape of a scatter or line and symbol plot.
    pub fn set_plot_symbol(
        &mut self,
        graph: WindowId,
        layer: usize,
        plot: usize,
        symbol: Symbol,
    ) -> Result<()> {
        let (wi, ci, mut h, kind, _) = self.plot_curve(graph, layer, plot)?;
        if !matches!(kind, PlotKind::Scatter | PlotKind::LineSymbol) {
            return Err(refuse(
                "only scatter and line and symbol plots draw symbols; changing the plot type is not written yet",
            ));
        }
        if !self.layer_mut(graph, layer).plots[plot]
            .style
            .points
            .is_empty()
        {
            return Err(refuse(
                "points of this plot have styles of their own that follow its symbol; not written yet",
            ));
        }
        let keep = h.get(SYMBOL_SHAPE).copied().unwrap_or(0);
        put(
            &mut h,
            SYMBOL_SHAPE,
            &[symbol_code(symbol, keep)],
            "symbol shape",
        )?;
        self.patch(graph, GRec::Curve(wi, layer, ci), h);
        self.layer_mut(graph, layer).plots[plot].style.symbol = symbol;
        Ok(())
    }

    /// Sets a plot's symbol size in points (stored like the line width).
    pub fn set_plot_symbol_size(
        &mut self,
        graph: WindowId,
        layer: usize,
        plot: usize,
        size: f64,
    ) -> Result<()> {
        let (wi, ci, mut h, kind, f) = self.plot_curve(graph, layer, plot)?;
        let by = &self.layer_mut(graph, layer).plots[plot].style.by_column;
        if by.as_ref().is_some_and(|b| b.size.is_some()) {
            return Err(refuse(
                "the symbols of this plot take their sizes from a column",
            ));
        }
        let raw = (size / f * 500.0).round();
        if !(0.0..=65535.0).contains(&raw) {
            return Err(refuse("a symbol size must be between 0 and 131 pt"));
        }
        put(
            &mut h,
            SYMBOL_SIZE,
            &(raw as u16).to_le_bytes(),
            "symbol size",
        )?;
        self.set_sizes(graph, layer, plot, &h, kind, f)?;
        self.patch(graph, GRec::Curve(wi, layer, ci), h);
        Ok(())
    }

    /// Sets a plot's colour: the line colour, and for a scatter plot or box chart the symbol
    /// colour that stands for them. A line and symbol plot whose symbols follow its line keeps
    /// them following. The axes of the layer's first plot that take its colour take the new one.
    pub fn set_plot_color(
        &mut self,
        graph: WindowId,
        layer: usize,
        plot: usize,
        color: Rgba,
    ) -> Result<()> {
        let field = rgb_field(color)?;
        let (wi, ci, mut h, kind, _) = self.plot_curve(graph, layer, plot)?;
        if h.len() < LINE_COLOUR + 4 || h.len() < SYMBOL_COLOUR + 4 {
            return Err(refuse("the curve header is too short to hold a colour"));
        }
        if matches!(h[SYMBOL_COLOUR..SYMBOL_COLOUR + 4], [101..=199, 0, 0x40, 0])
            && matches!(kind, PlotKind::Scatter | PlotKind::LineSymbol)
        {
            return Err(refuse(
                "the symbols of this plot take their colours from a column",
            ));
        }
        let before = self.layer_mut(graph, layer).plots[plot].style.clone();
        let sym = &h[SYMBOL_COLOUR..SYMBOL_COLOUR + 4];
        let sym_auto = sym[3] == 0xFF && sym[0] == 0xF7;
        let old = h.clone();
        put(&mut h, LINE_COLOUR, &field, "line colour")?;
        let with_symbol = match kind {
            PlotKind::Scatter | PlotKind::Box => true,
            PlotKind::LineSymbol => before.symbol_color.is_none() && !sym_auto,
            _ => false,
        };
        if with_symbol {
            put(&mut h, SYMBOL_COLOUR, &field, "symbol colour")?;
        }
        let symbol_color = match kind {
            PlotKind::LineSymbol => rgb_of(&h[SYMBOL_COLOUR..SYMBOL_COLOUR + 4]),
            _ => None,
        }
        .filter(|&c| c != color);
        // The layer's axes in Origin's automatic colour take the first plot's.
        let auto = if plot == 0 {
            Some(self.auto_axis_colours(graph, wi, layer)?)
        } else {
            None
        };
        let fill = crate::graph_fill::recolour(&mut h, &old, kind, color, field);
        self.patch(graph, GRec::Curve(wi, layer, ci), h);
        let l = self.layer_mut(graph, layer);
        let st = &mut l.plots[plot].style;
        st.color = color;
        st.symbol_color = symbol_color;
        if fill.is_some() {
            st.fill = fill;
        }
        if let Some(auto) = auto {
            follow_first_plot(l, auto, color);
        }
        // A right Y axis of the layer's own takes the colour of the first plot drawn against
        // it, where its records say automatic.
        let l = self.layer_mut(graph, layer);
        if l.plots.iter().position(|p| p.style.right_y) == Some(plot) {
            let params = &self.graph.windows[wi].layers[layer].axis_params[1];
            let auto = |i: usize| params.get(i).and_then(|r| r.payload.get(0x0F)) == Some(&0xF7);
            let (line, label) = (auto(5), auto(4));
            if let Some(a) = self.layer_mut(graph, layer).right_y.as_deref_mut() {
                let followed = a.title_color == a.color;
                if line {
                    a.color = color;
                    if label {
                        a.label_color = color;
                    }
                    if followed {
                        a.title_color = color;
                    }
                }
            }
        }
        Ok(())
    }

    /// Gives a colour-mapped plot other colours: the levels and the number of bands stay, and
    /// only the colour bytes of the plot's level block change.
    pub fn set_plot_color_map(
        &mut self,
        graph: WindowId,
        layer: usize,
        plot: usize,
        want: &ColorMap,
    ) -> Result<()> {
        let (wi, l) = self.graph_layer(graph, layer)?;
        let p = l
            .plots
            .get(plot)
            .ok_or_else(|| refuse(format!("the layer has no plot {}", plot + 1)))?;
        let (PlotKind::ColorMap, Some(have)) = (p.kind, &p.style.color_map) else {
            return Err(refuse("the plot is not drawn from a colour map"));
        };
        let same = |a: &Option<Rgba>, b: &Option<Rgba>| a.is_some() == b.is_some();
        if have.levels != want.levels
            || have.fills.len() != want.fills.len()
            || !same(&have.below, &want.below)
            || !same(&have.above, &want.above)
            || !have.fills.iter().zip(&want.fills).all(|(a, b)| same(a, b))
        {
            return Err(refuse(
                "only the colours of a colour map are written; its levels stay as the file has them",
            ));
        }
        let have: Vec<Option<Rgba>> = entries(have);
        let ci = self.plot_curves(wi, layer, l)?[plot];
        let loc = GRec::CurveData(wi, layer, ci);
        self.check_frame(loc)?;
        let mut o = self
            .graph
            .payload(loc)
            .ok_or_else(|| refuse("the curve data are missing"))?
            .to_vec();
        let (s, _) = level_block(&o).map_err(refuse)?;
        for (k, (old, new)) in have.iter().zip(entries(want)).enumerate() {
            if let Some(c) = new
                && *old != new
            {
                let field = rgb_field(c)?;
                put(&mut o, level_colour(s, k), &field, "level colour")?;
            }
        }
        if color_map(&o).as_ref() != Ok(want) {
            return Err(refuse("the colours would not read back as given"));
        }
        self.patch(graph, loc, o);
        self.layer_mut(graph, layer).plots[plot].style.color_map = Some(want.clone());
        Ok(())
    }

    /// Per axis (x, y): what is in Origin's automatic colour (both lines take the first plot's,
    /// the labels and the title the line's).
    fn auto_axis_colours(&self, graph: WindowId, wi: usize, li: usize) -> Result<[AutoColours; 2]> {
        if self.graph_layer(graph, li)?.1.right_y.is_some() {
            return Err(refuse(
                "the layer has a right Y axis of its own, whose colour follows its plots; not written yet",
            ));
        }
        let l = &self.graph.windows[wi].layers[li];
        if !matches!(self.after.root.window(graph), Some(Window::Graph(_))) {
            return Err(refuse("not a graph"));
        }
        let slots = self.graph.slots(wi, li);
        let mut out = [AutoColours::default(); 2];
        for k in 0..2 {
            let far = matches!(
                crate::axis_flags::record_side(&l.axis_params[k], k),
                AxisSide::Top | AxisSide::Right
            );
            let (line_at, label_at, across_at) = if far { (5, 4, 3) } else { (3, 2, 5) };
            let params = &l.axis_params[k];
            let auto = |i: usize| {
                params
                    .get(i)
                    .and_then(|r| r.payload.get(0x0F))
                    .is_some_and(|&b| b == 0xF7)
            };
            let names = match (k, far) {
                (0, true) => ["XT", "XB"],
                (0, false) => ["XB", "XT"],
                (_, true) => ["YR", "YL"],
                (_, false) => ["YL", "YR"],
            };
            let find = |n: &str| slots.titles.iter().find(|(t, _)| t == n).map(|t| t.1);
            let title = names.iter().find_map(|n| find(n));
            let title_auto = match title {
                None => true,
                Some(t) => self
                    .graph
                    .payload(GRec::AnnHeader(wi, li, t))
                    .and_then(|h| h.get(0x33))
                    .is_some_and(|&b| b == 0xF7),
            };
            let line = auto(line_at);
            out[k] = AutoColours {
                line,
                across: auto(across_at),
                label: auto(label_at),
                title: title_auto,
            };
            // Unknown codes: the reader warns and draws black; nothing follows the plot then.
            let known = |i: usize| {
                params
                    .get(i)
                    .and_then(|r| r.payload.get(0x0F))
                    .is_none_or(|&b| b == 0xF7 || indexed_color(b).is_some())
            };
            if !known(line_at) || !known(label_at) || !known(across_at) {
                return Err(refuse(
                    "an axis of this layer has a colour code the reader does not know; its colour could not be kept",
                ));
            }
        }
        Ok(out)
    }

    /// Sets the symbol colour of a line and symbol plot (for a scatter plot it is the plot's
    /// colour: [`ProjectEdit::set_plot_color`]).
    pub fn set_plot_symbol_color(
        &mut self,
        graph: WindowId,
        layer: usize,
        plot: usize,
        color: Rgba,
    ) -> Result<()> {
        let field = rgb_field(color)?;
        let (wi, ci, mut h, kind, _) = self.plot_curve(graph, layer, plot)?;
        if kind != PlotKind::LineSymbol {
            return Err(refuse(
                "only a line and symbol plot has a symbol colour of its own; a scatter plot's is its colour",
            ));
        }
        put(&mut h, SYMBOL_COLOUR, &field, "symbol colour")?;
        self.patch(graph, GRec::Curve(wi, layer, ci), h);
        let st = &mut self.layer_mut(graph, layer).plots[plot].style;
        st.symbol_color = (color != st.color).then_some(color);
        Ok(())
    }

    // -- writing -------------------------------------------------------------------------------

    /// Puts the edited graph records into an `.opj` record tree.
    pub(super) fn graph_into_opj(&self, rf: &mut RecordFile) -> Result<()> {
        for (&loc, p) in &self.graph.patches {
            let missing = || refuse("an edited graph record is gone");
            if self.graph.is_new(loc) {
                continue;
            }
            match loc {
                GRec::Window(w) => rf.windows[w].header.payload = p.clone(),
                GRec::Layer(w, l) => {
                    rf.windows[w].layers[l].header.payload = p.clone();
                }
                GRec::Curve(w, l, c) => {
                    rf.windows[w].layers[l].curves[c].header.payload = p.clone();
                }
                GRec::CurveData(w, l, c) => {
                    rf.windows[w].layers[l].curves[c].data.payload = p.clone();
                }
                GRec::AnnHeader(w, l, k) | GRec::AnnText(w, l, k) | GRec::AnnBlock1(w, l, k) => {
                    let mut n = k;
                    let a = nth_mut(&mut rf.windows[w].layers[l].annotations, &mut n)
                        .ok_or_else(missing)?;
                    match (loc, &mut a.block2) {
                        (GRec::AnnHeader(..), _) => a.header.payload = p.clone(),
                        (GRec::AnnBlock1(..), _) => a.block1.payload = p.clone(),
                        (_, Block2::Data(r)) => r.payload = p.clone(),
                        _ => return Err(missing()),
                    }
                }
            }
        }
        self.structure_into_opj(rf)?;
        self.axis_into_opj(rf)
    }

    /// The edited graph records of an `.opju`, as changes by file offset.
    pub(super) fn graph_into_opju(&self, t: &Tree, ch: &mut Changes) -> Result<()> {
        let missing = || refuse("an edited graph record is gone");
        for (&loc, p) in &self.graph.patches {
            let layer = |w: usize, l: usize| t.windows.get(w).and_then(|x| x.layers.get(l));
            if self.graph.is_new(loc) {
                continue;
            }
            match loc {
                GRec::Window(w) => {
                    let r = &t.windows.get(w).ok_or_else(missing)?.header;
                    ch.put(r.offset, r.end, Item::Token(p.clone()));
                }
                GRec::Layer(w, l) => {
                    let r = &layer(w, l).ok_or_else(missing)?.header;
                    ch.put(r.offset, r.end, Item::Token(p.clone()));
                }
                GRec::Curve(w, l, c) => {
                    let r = &layer(w, l)
                        .and_then(|x| x.curves.get(c))
                        .ok_or_else(missing)?
                        .header;
                    ch.put(r.offset, r.end, Item::Token(p.clone()));
                }
                GRec::CurveData(w, l, c) => {
                    let r = &layer(w, l)
                        .and_then(|x| x.curves.get(c))
                        .ok_or_else(missing)?
                        .data;
                    // The stored bytes are the record's tokens, as a label's are.
                    ch.put(r.offset, r.end, Item::Label(p.clone()));
                }
                GRec::AnnText(w, l, k) => {
                    let r = &layer(w, l)
                        .and_then(|x| x.annotations.get(k))
                        .ok_or_else(missing)?
                        .block2;
                    ch.put(r.offset, r.end, Item::Raw(p.clone()));
                }
                GRec::AnnHeader(w, l, k) => {
                    let r = &layer(w, l)
                        .and_then(|x| x.annotations.get(k))
                        .ok_or_else(missing)?
                        .header;
                    ch.put(r.offset, r.end, Item::Token(p.clone()));
                }
                GRec::AnnBlock1(w, l, k) => {
                    let r = &layer(w, l)
                        .and_then(|x| x.annotations.get(k))
                        .ok_or_else(missing)?
                        .block1;
                    ch.put(r.offset, r.end, Item::Token(p.clone()));
                }
            }
        }
        self.structure_into_opju(t, ch)?;
        self.axis_into_opju(t, ch)
    }
}

/// The colours of a map in the order its level block holds them.
fn entries(m: &ColorMap) -> Vec<Option<Rgba>> {
    let fills = m.fills.iter().copied();
    std::iter::once(m.below)
        .chain(fills)
        .chain(std::iter::once(m.above))
        .collect()
}

/// Whether every line of `shown` is a line of `stored`.
fn has_all(stored: &str, shown: &str) -> bool {
    let stored: Vec<&str> = stored.lines().map(str::trim_end).collect();
    shown
        .trim_end()
        .lines()
        .all(|l| stored.contains(&l.trim_end()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plot_numbers_are_rewritten_and_unknown_ones_refused() {
        let map = |l: Option<usize>, n: usize| match (l, n) {
            (None, 1) => Some(2),
            (None, 2) => Some(4),
            (Some(1), 1) => Some(3),
            _ => None,
        };
        assert_eq!(
            renumber("\\l(1) %(1)\n\\l(2) %(2,@LG) \\l(2.1) %(?X)", &map).unwrap(),
            "\\l(2) %(2)\n\\l(4) %(4,@LG) \\l(2.3) %(?X)"
        );
        assert_eq!(renumber("\\l(3) x", &map).unwrap_err(), "3");
        assert_eq!(renumber("50% \\b(x)", &map).unwrap(), "50% \\b(x)");
    }

    #[test]
    fn scale_and_symbol_codes_read_back_as_set() {
        for s in [
            Scale::Linear,
            Scale::Log10,
            Scale::Ln,
            Scale::Log2,
            Scale::Reciprocal,
            Scale::Probability,
        ] {
            assert_eq!(scale_of(scale_code(s)), Some(s));
        }
        for c in 0..=19u8 {
            if let Some(s) = symbol_of(c) {
                assert_eq!(symbol_of(symbol_code(s, 0)), Some(s));
            }
        }
        assert_eq!(symbol_code(Symbol::Circle, 20), 20);
    }

    #[test]
    fn sizes_follow_the_reader() {
        let mut h = vec![0u8; 0x140];
        h[LINE_WIDTH..LINE_WIDTH + 2].copy_from_slice(&750u16.to_le_bytes());
        h[SYMBOL_SIZE..SYMBOL_SIZE + 2].copy_from_slice(&4000u16.to_le_bytes());
        h[LINE_STYLE] = 1;
        h[SYMBOL_INTERIOR] = 1;
        h[SYMBOL_EDGE] = 40;
        let s = sizes(&h, PlotKind::LineSymbol, 0.5).unwrap();
        assert_eq!(s.line_width, 0.75);
        assert_eq!(s.dash, vec![4.0 * 1.5 * 0.5, 2.0 * 1.5 * 0.5]);
        assert_eq!(s.symbol_size, 4.0);
        // A percentage of the symbol as drawn, so scaled with it.
        assert_eq!(s.symbol_edge, Some(8.0 * 40.0 / 200.0 * 0.5));
    }
}

#[cfg(test)]
mod line_tests {
    use super::added_lines;

    #[test]
    fn lines_added_at_the_end() {
        assert_eq!(
            added_lines("\\l(1) a", "\\l(1) a\n\\l(2) b"),
            Some("\n\\l(2) b")
        );
        // Blanks at the end of the old text do not matter.
        assert_eq!(added_lines("a\r\n", "a\nb"), Some("\nb"));
        // The last line grew, nothing was added, or something else changed.
        assert_eq!(added_lines("a", "ab"), None);
        assert_eq!(added_lines("a", "a\n"), None);
        assert_eq!(added_lines("a\nb", "c\nb\nd"), None);
    }
}
