//! New graph windows: a graph the file does not hold yet (`docs/format/new-graphs.md`).
//!
//! A new graph is a copy of a 2D graph window of the same file. Every field the writer
//! understands is then set from the wanted [`Graph`] (page, layer frame, axes, titles, legend,
//! texts, one curve record per plot and error bar), every other byte stays as the copied window
//! has it, and the written file is read back and compared with the wanted graph field by field.
//! A graph the file cannot take is refused with the reason, before anything is written.
//!
//! The work runs on the bytes [`ProjectEdit`] built from its other edits, so a graph may plot
//! columns the same save adds.

use super::graph_edit::{AXIS_AT, scale_code, symbol_code, type_code};
use super::newwin::{
    Group, LIST_END, NewWin, Whole, lz4_record, name_bytes, valid_book_name, valid_label,
};
use super::*;
use crate::graph::{
    LINK_AXES, LINK_PARENT, LINK_X, connect_of, dash_pattern, derive_plot_style, scale_of,
};
use crate::opju_tree::{AnnotationNode, Frame, Rec, WindowNode};
use crate::records::{AnnotationRec, Block2, CurveRec, LayerRec, WindowRec};
use exodus_model::{
    Anchor, Axis, AxisPosition, AxisSide, Categories, Graph, Layer, Notation, Plot, PlotKind, Rgba,
    Scale, ShapeKind, Symbol, TextLabel, TickDir, indexed_color,
};

/// Graph layer header: the layer's number.
const LAYER_NUMBER: usize = 0x12D;
/// Graph layer header: the unit of the frame, `% of page` or `% of linked layer`.
const LAYER_UNITS: usize = 0x67;
const UNITS_OF_PAGE: u8 = 0;
const UNITS_OF_LINKED: u8 = 6;
/// The other link flag of byte 0x2E seen on linked layers, cleared for a new link.
const LINK_OTHER: u8 = 0x40;

/// Byte 0x1F of a tick label record whose labels are tick-indexed.
const TICK_INDEXED: u8 = 0x16;

/// How many windows of the file are tried as the copy before the graph is refused.
const TRIES: usize = 8;

/// Annotations of a graph layer that are page state, not objects a person drew: hidden
/// internal records Origin keeps in graph layers. None of them names a book of the corpus.
const INTERNAL: [&str; 12] = [
    "3D",
    "_202",
    "_203",
    "_206",
    "_208",
    "_220",
    "_226",
    "_231",
    "_232",
    "__BCO2",
    "__FRAMESRCDATAINFOS",
    "__LayerInfoStorage",
];

/// An annotation's place: window, layer, and its place in the layer's list.
type At = (usize, usize, usize);

/// One annotation of a new layer: a copy of the one at `src` with these records.
struct Ann {
    src: At,
    header: Vec<u8>,
    block1: Vec<u8>,
    block2: Vec<u8>,
}

/// One curve of a new layer: a copy of the curve at `src` with this header.
struct Curve {
    src: At,
    header: Vec<u8>,
}

pub(super) struct NewGraphLayer {
    pub(super) src: (usize, usize),
    pub(super) header: Vec<u8>,
    anns: Vec<Ann>,
    curves: Vec<Curve>,
    /// The x and y axis parameter records.
    axes: [Vec<Vec<u8>>; 2],
}

fn no(why: impl Into<String>) -> crate::error::Error {
    refuse(why)
}

fn put_at(h: &mut [u8], at: usize, b: &[u8]) -> Result<()> {
    h.get_mut(at..at + b.len())
        .ok_or_else(|| no("a record of the copied graph is too short for a field"))?
        .copy_from_slice(b);
    Ok(())
}

/// The layer link bytes of layer `at` (`docs/format/new-graphs.md`, "Linked layers"), and the
/// layer's number where the header holds one.
fn set_link(h: &mut [u8], at: usize, want: &Layer) -> Result<()> {
    if at > 0 && h.len() > LAYER_NUMBER {
        h[LAYER_NUMBER] = h[LAYER_NUMBER].wrapping_add(at as u8);
    }
    let held = h.get(LINK_PARENT).copied().unwrap_or(0);
    let (parent, x, units) = match want.link {
        Some(l) if l.layer < at && l.layer < 255 => (l.layer as u8 + 1, l.x, UNITS_OF_LINKED),
        Some(_) => return Err(no("a layer is linked to an earlier layer only")),
        None if held == 0 => return Ok(()),
        None => (0, false, UNITS_OF_PAGE),
    };
    let flags = h.get(LINK_AXES).copied().unwrap_or(1) & !(LINK_X | LINK_OTHER);
    put_at(h, LINK_AXES, &[flags | if x { LINK_X } else { 0 }])?;
    put_at(h, LAYER_UNITS, &[units])?;
    put_at(h, LINK_PARENT, &[parent])
}

/// A colour field of an RGB colour: `r g b 01`.
fn rgb(c: Rgba) -> Result<[u8; 4]> {
    if c.3 != 255 {
        return Err(no(
            "where Origin stores a plot's transparency is not known; only opaque colours are written",
        ));
    }
    Ok([c.0, c.1, c.2, 1])
}

/// The colour field of an object without a colour (`fc ff ff ff`), and the automatic one.
const NONE_COLOUR: [u8; 4] = [0xFC, 0xFF, 0xFF, 0xFF];
const AUTO_COLOUR: [u8; 4] = [0xF7, 0xFF, 0xFF, 0xFF];

/// The colour field of an axis line or its labels: a palette index, or automatic where the
/// colour is the one the automatic colour stands for.
fn axis_colour_field(c: Rgba, auto: Rgba, what: &str) -> Result<[u8; 4]> {
    if let Some(i) = (0..24u8).find(|&i| indexed_color(i) == Some(c)) {
        return Ok([i, 0, 0, 0]);
    }
    if c == auto {
        return Ok(AUTO_COLOUR);
    }
    Err(no(format!(
        "the {what} colour is none of Origin's 24 colours and not the first plot's; an axis stores no other"
    )))
}

fn tick_bits(d: TickDir) -> u8 {
    match d {
        TickDir::None => 0,
        TickDir::In => 1,
        TickDir::Out => 2,
        TickDir::Both => 3,
    }
}

/// A major step of 1, 2 or 5 times a power of ten that gives about six ticks over `from..to`,
/// for an axis that names none (Origin's records hold a step for every axis it draws).
pub(super) fn plain_step(scale: Scale, from: f64, to: f64) -> f64 {
    if scale != Scale::Linear {
        return 1.0;
    }
    let raw = ((to - from) / 6.0).abs();
    if !(raw.is_finite() && raw > 0.0) {
        return 1.0;
    }
    let p = 10f64.powf(raw.log10().floor());
    let m = raw / p;
    p * if m < 1.5 {
        1.0
    } else if m < 3.5 {
        2.0
    } else if m < 7.5 {
        5.0
    } else {
        10.0
    }
}

/// What a graph may hold that a new window cannot get, or `None`.
fn not_written(g: &Graph) -> Option<&'static str> {
    if g.layers.is_empty() {
        return Some("a graph without layers is not written");
    }
    g.layers.iter().find_map(not_written_layer)
}

pub(super) fn set_layer_id(header: &mut [u8], id: u32) -> Result<()> {
    put_at(header, 0x101, &id.to_le_bytes())
}

/// A copy of `g` with the shapes that stand on the frame put at the axis ends of the moment:
/// a new graph's objects are written by their values.
fn settled(g: &Graph) -> Graph {
    let mut g = g.clone();
    for l in &mut g.layers {
        let end = |v: f64, a: &Axis| match v {
            f64::INFINITY => a.to,
            f64::NEG_INFINITY => a.from,
            v => v,
        };
        let (x, y) = (&l.x, &l.y);
        for s in l.shapes.iter_mut().filter(|s| s.anchor == Anchor::Data) {
            s.from = (end(s.from.0, x), end(s.from.1, y));
            s.to = (end(s.to.0, x), end(s.to.1, y));
        }
    }
    g
}

/// What a layer of a graph may hold that the writer cannot write anew, or `None`.
pub(super) fn not_written_layer(l: &Layer) -> Option<&'static str> {
    if l.plots.is_empty() {
        return Some("a layer without plots is not written");
    }
    if l.shapes.iter().any(|s| match s.anchor {
        Anchor::Frame => s.kind == ShapeKind::Polygon,
        Anchor::Data => s.kind != ShapeKind::Line,
        Anchor::Page => true,
    }) {
        return Some("only lines, and boxes placed by the layer frame, are written in a new graph");
    }
    if !l.tables.is_empty() {
        return Some("a table on a graph is not written in a new graph");
    }
    if !l.pictures.is_empty() {
        return Some("pictures on a graph are not written");
    }
    if l.color_scale.is_some()
        || l.plots
            .iter()
            .any(|p| p.kind == PlotKind::ColorMap || p.cells.is_some())
    {
        return Some("a colour-mapped plot is not written in a new graph");
    }
    if l.polar.is_some() {
        return Some("polar axes are not written in a new graph");
    }
    if l.exchanged {
        return Some("exchanged X and Y axes are not written in a new graph");
    }
    if l.right_y.is_some() {
        return Some("a right Y axis of the layer's own is not written");
    }
    for a in [&l.x, &l.y] {
        if a.opposite_labels.is_some() || a.label_formula.is_some() {
            return Some("tick labels computed by a formula are not written in a new graph");
        }
        if matches!(a.categories, Some(Categories::Names(_) | Categories::Cells)) {
            return Some("an axis labelled with these names is not written in a new graph");
        }
        if matches!(
            a.format.notation,
            Notation::DateYearMonthDay | Notation::DateMonthDay
        ) {
            return Some("a date axis is not written in a new graph");
        }
    }
    for p in &l.plots {
        if p.function.is_some() {
            return Some(
                "a function plot needs a function dataset of its own, which is not written",
            );
        }
        if !matches!(
            p.style.box_form,
            exodus_model::BoxForm::Box | exodus_model::BoxForm::Plain
        ) || p.style.box_quartiles != Default::default()
        {
            return Some(
                "a box chart drawn as points, means or columns is not written in a new graph",
            );
        }
        if p.style.labels.is_some() {
            return Some("a plot's data labels are not written yet");
        }
        if !p.style.points.is_empty() {
            return Some("single points with colours of their own are not written yet");
        }
    }
    for t in l.texts.iter().chain(&l.legend) {
        if t.rotation.rem_euclid(90.0) != 0.0 {
            return Some("only quarter turns of a text are written");
        }
    }
    None
}

impl ProjectEdit {
    /// Adds a new graph window holding `graph`, in the subfolder `folder` (names from the root;
    /// empty is the root), and returns its window id in the file as it will be written.
    ///
    /// The window is a copy of a 2D graph window of the file (`docs/format/new-graphs.md`);
    /// [`ProjectEdit::to_bytes`] writes it, after every other edit, so it may plot columns the
    /// edit adds. [`ProjectEdit::project`] does not list it: read the written bytes. Refused,
    /// with the reason, when the file has no graph to copy or a field of `graph` cannot be
    /// stored.
    pub fn add_graph(&mut self, graph: &Graph, folder: &[String]) -> Result<WindowId> {
        let graph = settled(graph);
        let (_, id) = apply(&self.to_bytes()?, &graph, folder)?;
        self.graphs_new.push((graph, folder.to_vec()));
        Ok(id)
    }

    fn dataset_of(&self, c: &ColumnRef) -> Result<u16> {
        let by_name = ColumnRef {
            book_id: WindowId::NONE,
            ..c.clone()
        };
        let i = self
            .with_id(c)
            .ok()
            .and_then(|c| self.by_ref.get(&c))
            .or_else(|| {
                self.with_id(&by_name)
                    .ok()
                    .and_then(|c| self.by_ref.get(&c))
            })
            .copied()
            .ok_or_else(|| {
                no(format!(
                    "the plotted column {} of {} is not a worksheet column of the file",
                    c.column, c.book
                ))
            })?;
        if self.cols[i].loose {
            return Err(no(format!(
                "the plotted column {} of {} has no worksheet window in the file",
                c.column, c.book
            )));
        }
        u16::try_from(self.cols[i].ds + 1)
            .map_err(|_| no("the column's dataset number is too large"))
    }

    /// The windows that may be copied for a graph of `layers` layers, best first. Every layer
    /// of the new graph is a copy of the window's first one.
    fn graph_templates(&self, layers: usize) -> Vec<usize> {
        let mut out: Vec<((bool, bool, usize), usize)> = Vec::new();
        for (w, rec) in self.graph.windows.iter().enumerate() {
            let Some(Window::Graph(g)) = self.before.project.root.window(WindowId(w as u32 + 1))
            else {
                continue;
            };
            let h = &rec.header.payload;
            if g.layers.is_empty()
                || g.layers.len() != rec.layers.len()
                || h.len() <= 0x93 + 4
                || h.get(0x57..0x59).is_none_or(|d| d == [0, 0])
            {
                continue;
            }
            let first = &g.layers[0];
            let flat2d = first.polar.is_none() && first.color_scale.is_none();
            let records = rec.layers[..1].iter().all(|l| {
                l.header.payload.len() >= if layers > 1 { 0x105 } else { 0x93 }
                    && l.axis_params[..2].iter().all(|a| a.len() >= 6)
                    && l.annotations
                        .iter()
                        .all(|a| !matches!(a.block2, Block2::Group { .. }))
            });
            // A window that names itself inside its records would name the copy wrongly.
            let name = g.name.as_bytes();
            let names_itself = match &self.backend {
                Backend::Opju(o, _) => {
                    let n = &o.tree().windows[w];
                    let has =
                        |b: &[u8]| name.len() >= 3 && b.windows(name.len()).any(|x| x == name);
                    has(&n.storage.payload) || has(&n.extra.payload)
                }
                Backend::Opj(_) => false,
            };
            if !flat2d || !records || names_itself {
                continue;
            }
            let titled =
                !first.x.title.is_empty() && !first.y.title.is_empty() && first.legend.is_some();
            let objects: usize = rec
                .layers
                .iter()
                .map(|l| l.annotations.len() + l.curves.len())
                .sum();
            out.push(((g.layers.len() != layers, !titled, objects), w));
        }
        out.sort();
        out.into_iter().map(|x| x.1).collect()
    }

    /// The layout of a new graph layer copied from layer `l` of window `w`.
    pub(super) fn graph_layer_plan(
        &self,
        w: usize,
        l: usize,
        at: usize,
        want: &Layer,
        unit: f64,
    ) -> Result<NewGraphLayer> {
        let src = &self.graph.windows[w].layers[l];
        let mut header = src.header.payload.clone();
        let f = want.frame;
        let px = |v: f64| -> Result<i16> {
            let v = (v / unit).round();
            if !(-32000.0..=32000.0).contains(&v) {
                return Err(no("the layer frame is off the page's range"));
            }
            Ok(v as i16)
        };
        let frame = [px(f.x)?, px(f.y)?, px(f.x + f.width)?, px(f.y + f.height)?];
        for (k, v) in frame.iter().enumerate() {
            put_at(&mut header, 0x71 + 2 * k, &v.to_le_bytes())?;
        }
        // Sizes are stored as they are drawn: no element scale factor. Cartesian axes.
        put_at(&mut header, 0x8B, &1f64.to_le_bytes())?;
        if let Some(b) = header.get_mut(0xAA) {
            *b &= !0x01;
        }
        // The model's ranges are as drawn: no "Reverse" box from the copied layer.
        for o in crate::axis_flags::REVERSE_AT {
            if let Some(b) = header.get_mut(o) {
                *b &= !crate::axis_flags::REVERSE_BIT;
            }
        }
        for (k, a) in [&want.x, &want.y].into_iter().enumerate() {
            let at = &AXIS_AT[k];
            if !a.from.is_finite() || !a.to.is_finite() {
                return Err(no("an axis range must be finite numbers"));
            }
            // Stored negative on a reversed axis.
            let step = a
                .major_step
                .unwrap_or_else(|| plain_step(a.scale, a.from, a.to))
                .copysign(a.to - a.from);
            let minor = u8::try_from(a.minor_count)
                .map_err(|_| no("the file holds at most 255 minor ticks between major ones"))?;
            put_at(&mut header, at.from, &a.from.to_le_bytes())?;
            put_at(&mut header, at.from + 8, &a.to.to_le_bytes())?;
            put_at(&mut header, at.step, &step.to_le_bytes())?;
            put_at(&mut header, at.minor, &[minor])?;
            debug_assert_eq!(scale_of(scale_code(a.scale)), Some(a.scale));
            put_at(&mut header, at.scale, &[scale_code(a.scale)])?;
        }

        set_link(&mut header, at, want)?;

        let curves = self.graph_curves(w, l, want)?;
        let first = want.plots[0].style.color;
        let axes = [
            self.graph_axis(&src.axis_params[0], &want.x, false, first)?,
            self.graph_axis(&src.axis_params[1], &want.y, true, first)?,
        ];
        let anns = self.graph_annotations(w, l, want, frame, unit)?;
        Ok(NewGraphLayer {
            src: (w, l),
            header,
            anns,
            curves,
            axes,
        })
    }

    /// The six records of an axis, copied from `src` and set from `a`.
    fn graph_axis(
        &self,
        src: &[crate::records::Record],
        a: &Axis,
        is_y: bool,
        first: Rgba,
    ) -> Result<Vec<Vec<u8>>> {
        let mut r: Vec<Vec<u8>> = src.iter().map(|r| r.payload.clone()).collect();
        let far = if is_y {
            a.side == AxisSide::Right
        } else {
            a.side == AxisSide::Top
        };
        let (label, line, other_label, other_line) = if far { (4, 5, 2, 3) } else { (2, 3, 4, 5) };
        // Grid lines: minor first.
        for (i, g) in [(0, &a.grid_minor), (1, &a.grid_major)] {
            let rec = &mut r[i];
            let colour = (0..24u8)
                .find(|&c| indexed_color(c) == Some(g.color))
                .or_else(|| (!g.shown).then(|| rec.get(0x0F).copied().unwrap_or(0)));
            let colour = colour.ok_or_else(|| no("a grid colour must be one of Origin's 24"))?;
            let width = (g.width * 500.0).round().clamp(0.0, 65535.0) as u16;
            put_at(rec, 0x26, &[u8::from(g.shown)])?;
            put_at(rec, 0x0F, &[colour])?;
            put_at(rec, 0x12, &[g.style])?;
            put_at(rec, 0x15, &width.to_le_bytes())?;
        }
        // The axis lines and their ticks.
        for (i, l) in [(line, a.line), (other_line, a.opposite)] {
            let rec = &mut r[i];
            let of_line = if i == line {
                a.line_width
            } else {
                a.opposite_width.unwrap_or(a.line_width)
            };
            if of_line > 0.0 {
                let width = (of_line * 500.0).round().clamp(1.0, 65535.0) as u16;
                put_at(rec, 0x15, &width.to_le_bytes())?;
            }
            let shown = rec.get(0x26).copied().unwrap_or(0);
            put_at(rec, 0x26, &[if l.shown { shown.max(1) } else { 0 }])?;
            let code = rec.get(0x25).copied().unwrap_or(0);
            let pos = if i == line {
                match a.position {
                    AxisPosition::Frame => 0,
                    AxisPosition::Offset(f) => {
                        let pct = (f * 100.0).round().clamp(-32000.0, 32000.0) as i16;
                        put_at(rec, 0x37, &pct.to_le_bytes())?;
                        1
                    }
                    AxisPosition::At(v) => {
                        put_at(rec, 0x2F, &v.to_le_bytes())?;
                        2
                    }
                }
            } else {
                code & 0x0F
            };
            put_at(
                rec,
                0x25,
                &[pos | (tick_bits(l.major) << 4) | (tick_bits(l.minor) << 6)],
            )?;
        }
        if a.tick_length > 0.0 || r[line].len() > 0x4B {
            let len = (a.tick_length * 10.0).round().clamp(0.0, 65535.0) as u16;
            put_at(&mut r[line], 0x4A, &len.to_le_bytes())?;
        }
        let line_colour = axis_colour_field(a.color, first, "axis line")?;
        put_at(&mut r[line], 0x0F, &line_colour)?;
        let across = a.opposite_color.unwrap_or(a.color);
        let across = axis_colour_field(across, first, "axis line")?;
        put_at(&mut r[other_line], 0x0F, &across)?;
        // Tick labels of the axis's side; none on the other side.
        let rec = &mut r[label];
        let shown = rec.get(0x26).copied().unwrap_or(0);
        let mut show = if a.tick_labels_hidden {
            shown & !0x40
        } else {
            shown | 0x40
        };
        let mut kind = 0;
        // A table's inner row is the column after the named one, so only the named one is
        // written.
        let table = matches!(
            a.categories,
            Some(Categories::Table { .. } | Categories::BoxTable)
        );
        if let Some(&held) = rec.get(0x34)
            && (held & 0x40 != 0) != table
        {
            put_at(rec, 0x34, &[held ^ 0x40])?;
        }
        match &a.categories {
            Some(Categories::BoxTable) => {
                put_at(rec, 0x23, &[0, 0])?;
                kind = 6;
            }
            Some(Categories::Column(c) | Categories::Table { outer: c, .. }) => {
                let id = self.dataset_of(c)?;
                put_at(rec, 0x23, &id.to_le_bytes())?;
                put_at(rec, 0x1F, &[0xFF, 0xFF])?;
                kind = 1;
            }
            // Tick-indexed labels; where the ticks stand is named by an object of the layer.
            Some(Categories::AtValues { labels, .. }) => {
                let id = self.dataset_of(labels)?;
                put_at(rec, 0x23, &id.to_le_bytes())?;
                put_at(rec, 0x1F, &[TICK_INDEXED, 0])?;
                kind = 1;
            }
            // A copied record's tick-indexed mark would ask for an object that is not there.
            _ if rec.get(0x1F) == Some(&TICK_INDEXED) => put_at(rec, 0x1F, &[0, 0])?,
            _ => {}
        }
        let notation = match a.format.notation {
            Notation::Auto | Notation::Decimal => 0,
            Notation::Scientific => 1,
            Notation::Engineering => 2,
            Notation::DecimalThousands => 3,
            Notation::ScientificE => 4,
            Notation::DateYearMonthDay | Notation::DateMonthDay => 0,
        };
        let mut flags = kind | (notation << 4);
        if let Some(d) = a.format.decimals {
            if d > 15 {
                return Err(no("tick labels hold at most 15 decimals"));
            }
            flags |= 0x80;
            show = (show & 0xF0) | d;
        }
        put_at(rec, 0x25, &[flags])?;
        put_at(rec, 0x26, &[show])?;
        let size = a.label_size.round().clamp(0.0, 500.0) as i16;
        put_at(rec, 0x15, &size.to_le_bytes())?;
        crate::font::set_labels(rec, a.label_font, kind == 0);
        // Tenths of a degree; a copied record that says "automatic" already reads as level.
        let turn = (a.label_rotation.rem_euclid(360.0) * 10.0).round() as i16;
        let held = rec
            .get(0x13..0x15)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .filter(|v| (-3600..=3600).contains(v))
            .unwrap_or(0);
        if held != turn {
            put_at(rec, 0x13, &turn.to_le_bytes())?;
        }
        let label_colour = axis_colour_field(a.label_color, a.color, "tick label")?;
        put_at(rec, 0x0F, &label_colour)?;
        let rec = &mut r[other_label];
        let shown = rec.get(0x26).copied().unwrap_or(0);
        put_at(rec, 0x26, &[shown & !0x40])?;
        Ok(r)
    }

    /// A curve record of type `code` in the file, of window `w` first.
    fn curve_typed(&self, w: usize, codes: &[u8]) -> Option<(At, u8)> {
        let order = std::iter::once(w).chain((0..self.graph.windows.len()).filter(|&x| x != w));
        let order: Vec<usize> = order.collect();
        for &code in codes {
            for &wi in &order {
                for (li, l) in self.graph.windows[wi].layers.iter().enumerate() {
                    for (ci, c) in l.curves.iter().enumerate() {
                        let h = &c.header.payload;
                        if h.len() >= 0x1D2
                            && h.get(0x4C) == Some(&code)
                            && h.get(0x26).is_some_and(|b| b & 0x40 != 0)
                            && self.ann_free_curve((wi, li, ci))
                        {
                            return Some(((wi, li, ci), code));
                        }
                    }
                }
            }
        }
        None
    }

    /// Whether the curve is where an `.opju` walk placed it (the copy takes its records).
    fn ann_free_curve(&self, (w, l, c): At) -> bool {
        match &self.backend {
            Backend::Opj(_) => true,
            Backend::Opju(o, _) => o
                .tree()
                .windows
                .get(w)
                .and_then(|x| x.layers.get(l))
                .and_then(|x| x.curves.get(c))
                .is_some_and(|c| c.header.frame == Frame::Token),
        }
    }

    fn curve_header_at(&self, (w, l, c): At) -> Vec<u8> {
        self.graph.windows[w].layers[l].curves[c]
            .header
            .payload
            .clone()
    }

    /// One curve per plot, then one per error column.
    fn graph_curves(&self, w: usize, _l: usize, want: &Layer) -> Result<Vec<Curve>> {
        let mut out = Vec::new();
        let mut errors = Vec::new();
        for p in &want.plots {
            let y = self.dataset_of(&p.y)?;
            let x = match &p.x {
                Some(x) => self.dataset_of(x)?,
                // A plot along a categorical axis stands at the row numbers.
                None => 0,
            };
            let (begin, end) = p.rows.unwrap_or((0, 0));
            let begin = u32::try_from(begin).map_err(|_| no("the plot's rows do not fit"))?;
            let end = u32::try_from(end).map_err(|_| no("the plot's rows do not fit"))?;
            out.push(self.plot_curve_of(w, p, y, x, begin, end)?);
            for (col, code, what) in [(&p.y_error, 231u8, "y"), (&p.x_error, 233u8, "x")] {
                let Some(col) = col else { continue };
                let (src, _) = self.curve_typed(w, &[code]).ok_or_else(|| {
                    no(format!(
                        "the file holds no {what} error bar to copy the record of a new one from"
                    ))
                })?;
                let mut h = self.curve_header_at(src);
                let err = self.dataset_of(col)?;
                put_at(&mut h, 0x04, &err.to_le_bytes())?;
                put_at(&mut h, 0x23, &y.to_le_bytes())?;
                put_at(&mut h, 0x07, &begin.to_le_bytes())?;
                put_at(&mut h, 0x0B, &end.to_le_bytes())?;
                let style = p.style.error_bar;
                let colour = style.and_then(|e| e.color).unwrap_or(p.style.color);
                put_at(&mut h, 0x16A, &rgb(colour)?)?;
                if let Some(e) = style {
                    for (at, v) in [(0x15, e.width), (0x19, e.cap)] {
                        let raw = (v * 500.0).round().clamp(0.0, 65535.0) as u16;
                        put_at(&mut h, at, &raw.to_le_bytes())?;
                    }
                }
                crate::graph_area::put_area(&mut h, style.and_then(|e| e.band), rgb)?;
                errors.push(Curve { src, header: h });
            }
        }
        out.extend(errors);
        Ok(out)
    }

    fn plot_curve_of(
        &self,
        w: usize,
        p: &Plot,
        y: u16,
        x: u16,
        begin: u32,
        end: u32,
    ) -> Result<Curve> {
        let kind = p.kind;
        let st = &p.style;
        let code = match kind {
            PlotKind::Box => 206,
            PlotKind::StackedColumn => 203,
            _ => {
                type_code(kind).ok_or_else(|| no("stacked plots are not written in a new graph"))?
            }
        };
        // A curve of the plot's own type, else one of a type the writer can turn into it.
        let codes: Vec<u8> = if kind == PlotKind::Box {
            vec![206]
        } else {
            std::iter::once(code)
                .chain(
                    [202, 200, 201, 203, 204, 215]
                        .into_iter()
                        .filter(|&c| c != code),
                )
                .collect()
        };
        let (src, had) = self.curve_typed(w, &codes).ok_or_else(|| {
            no(if kind == PlotKind::Box {
                "the file holds no box chart to copy the record of a new one from"
            } else {
                "the file holds no line, scatter, column, bar or area plot to copy the record of a new one from"
            })
        })?;
        let mut h = self.curve_header_at(src);
        let lines = matches!(kind, PlotKind::Line | PlotKind::LineSymbol | PlotKind::Area);
        let symbols = matches!(kind, PlotKind::Scatter | PlotKind::LineSymbol);
        let filled = matches!(
            kind,
            PlotKind::Column | PlotKind::Bar | PlotKind::StackedColumn | PlotKind::Box
        );
        put_at(&mut h, 0x4C, &[code])?;
        if matches!(kind, PlotKind::Column | PlotKind::StackedColumn) {
            crate::graph_area::put_stacked(&mut h, kind == PlotKind::StackedColumn, st.percent);
        }
        put_at(&mut h, 0x04, &y.to_le_bytes())?;
        put_at(&mut h, 0x23, &x.to_le_bytes())?;
        put_at(&mut h, 0x07, &begin.to_le_bytes())?;
        put_at(&mut h, 0x0B, &end.to_le_bytes())?;
        put_at(&mut h, 0x1CA, &p.y_offset.to_le_bytes())?;
        put_at(&mut h, 0x1AA, &p.x_offset.to_le_bytes())?;
        put_at(&mut h, 0x1C2, &p.y_factor.unwrap_or(1.0).to_le_bytes())?;
        h[0x26] |= 0x40;
        if lines {
            let c = (0..=15u8)
                .find(|&c| connect_of(c) == Some(st.connect))
                .ok_or_else(|| no("the line connection has no code"))?;
            put_at(&mut h, 0x11, &[c])?;
        } else if kind == PlotKind::Scatter {
            put_at(&mut h, 0x11, &[0])?;
        } else if had != code {
            // What the file's columns store; 0x61 is what most of the corpus's columns do.
            let own = self
                .curve_typed(w, &[code])
                .map(|(at, _)| self.curve_header_at(at)[0x11]);
            put_at(&mut h, 0x11, &[own.unwrap_or(0x61)])?;
        }
        let width = (st.line_width * 500.0).round();
        let size = (st.symbol_size * 500.0).round();
        if !(0.0..=65535.0).contains(&width) || !(0.0..=65535.0).contains(&size) {
            return Err(no(
                "a line width or symbol size must be between 0 and 131 pt",
            ));
        }
        put_at(&mut h, 0x15, &(width as u16).to_le_bytes())?;
        put_at(&mut h, 0x19, &(size as u16).to_le_bytes())?;
        if kind != PlotKind::Box {
            let dash = (0..=7u8).find(|&c| {
                let unit = if st.line_width > 0.0 {
                    st.line_width.max(0.5)
                } else {
                    1.0
                };
                dash_pattern(c).is_some_and(|u| {
                    u.len() == st.dash.len()
                        && u.iter()
                            .zip(&st.dash)
                            .all(|(u, d)| (u * unit - d).abs() < 0.01)
                })
            });
            let dash =
                dash.ok_or_else(|| no("the dash pattern is none of Origin's line styles"))?;
            put_at(&mut h, 0x12, &[dash])?;
        }
        if symbols {
            if st.symbol == Symbol::None {
                return Err(no("a scatter plot without a symbol is not written"));
            }
            let keep = h[0x17];
            put_at(&mut h, 0x17, &[symbol_code(st.symbol, keep)])?;
            put_at(&mut h, 0x18, &[u8::from(st.symbol_hollow)])?;
            if st.symbol_hollow {
                let inside = st.symbol_fill.map_or(Ok(AUTO_COLOUR), rgb)?;
                put_at(&mut h, 0x12E, &inside)?;
                let edge = match st.symbol_edge {
                    None => 0xFF,
                    Some(e) => (e * 200.0 / st.symbol_size).round().clamp(0.0, 254.0) as u8,
                };
                put_at(&mut h, 0x136, &[edge])?;
            }
        } else if matches!(kind, PlotKind::Line | PlotKind::Area) {
            put_at(&mut h, 0x17, &[0])?;
        }
        let colour = rgb(st.color)?;
        let symbol_colour = match (kind, st.symbol_color) {
            (PlotKind::LineSymbol, Some(c)) => rgb(c)?,
            _ => colour,
        };
        put_at(&mut h, 0x16A, &colour)?;
        put_at(&mut h, 0x132, &symbol_colour)?;
        if filled {
            if kind != PlotKind::Box {
                crate::graph_area::put_column_width(&mut h, st.column_width);
            }
            let fill = st.fill.unwrap_or(st.color);
            if !crate::graph_area::put_fill(&mut h, fill, rgb)? {
                return Err(no("the copied curve header is too short for this plot"));
            }
            if kind != PlotKind::Box {
                let pattern = match st.hatch {
                    None => 0,
                    Some(x) => {
                        put_at(&mut h, 0xCA, &x.color.map_or(Ok(AUTO_COLOUR), rgb)?)?;
                        if x.cross { 2 } else { 3 }
                    }
                };
                put_at(&mut h, 0xCE, &[pattern])?;
            }
        }
        if lines || kind == PlotKind::Scatter {
            let area = st
                .area
                .or((kind == PlotKind::Area).then_some(crate::graph_area::DEFAULT_AREA));
            crate::graph_area::put_area(&mut h, area, rgb)?;
            crate::graph_area::put_drop_lines(&mut h, st.drop_lines.as_ref(), rgb)?;
        }
        crate::graph_labels::clear(&mut h);
        crate::graph_gradient::clear(&mut h);
        let rec = crate::records::Record::new(h.clone());
        let fields = crate::fields::Fields::new(&rec, "curve header");
        derive_plot_style(&fields, kind, &mut |_| {})
            .map_err(|_| no("the copied curve header is too short for this plot"))?;
        Ok(Curve { src, header: h })
    }

    /// A title object of this name in the file, the layer's own first, shown ones before
    /// hidden ones. Its text, size, colour and place are all set anew, so old files' short
    /// records serve as well.
    fn title_object(&self, w: usize, l: usize, name: &str) -> Option<At> {
        let layers = std::iter::once((w, l)).chain(
            self.graph
                .windows
                .iter()
                .enumerate()
                .flat_map(|(wi, x)| (0..x.layers.len()).map(move |li| (wi, li))),
        );
        let mut hidden = None;
        for (wi, li) in layers {
            for (k, a) in self.graph.windows[wi].layers[li]
                .annotations
                .iter()
                .enumerate()
            {
                let h = &a.header.payload;
                if self.graph.ann_name(h) != name
                    || h.len() < 0x6B
                    || a.block1.payload.len() < 5
                    || !matches!(a.block2, Block2::Data(_))
                    || !self.copyable((wi, li, k))
                {
                    continue;
                }
                if h[0x28] & 0x10 == 0 {
                    return Some((wi, li, k));
                }
                hidden = hidden.or(Some((wi, li, k)));
            }
        }
        hidden
    }

    /// Whether an `.opju` annotation's records are framed as the writer can copy and set them.
    fn copyable(&self, (w, l, k): At) -> bool {
        match &self.backend {
            Backend::Opj(_) => true,
            Backend::Opju(o, _) => o
                .tree()
                .windows
                .get(w)
                .and_then(|x| x.layers.get(l))
                .and_then(|x| x.annotations.get(k))
                .is_some_and(|n| {
                    n.header.frame == Frame::Token
                        && [&n.block1, &n.block2]
                            .iter()
                            .all(|r| !matches!(r.frame, Frame::Stored | Frame::Classic))
                }),
        }
    }

    fn ann_from(&self, src: At) -> Result<Ann> {
        let a: &AnnotationRec = &self.graph.windows[src.0].layers[src.1].annotations[src.2];
        let Block2::Data(b2) = &a.block2 else {
            return Err(no("a group of objects is not copied"));
        };
        Ok(Ann {
            src,
            header: a.header.payload.clone(),
            block1: a.block1.payload.clone(),
            block2: b2.payload.clone(),
        })
    }

    /// Stores `text` in the object, as the file encodes it.
    fn set_ann_text(&self, a: &mut Ann, text: &str) -> Result<()> {
        if text.contains('\0') || text.contains("$(") || text.contains("%(page.longname$)") {
            return Err(no(
                "a text holding a NUL, `$(` or `%(page.longname$)` would read back otherwise",
            ));
        }
        let mut bytes = if matches!(self.backend, Backend::Opj(_)) {
            let b = self.graph.cp.encode(text).ok_or_else(|| {
                no("a text has characters the .opj code page (Windows-1252) cannot hold")
            })?;
            if crate::fontcp::decode_annotation_text(self.graph.cp, &b) != text {
                return Err(no(
                    "a text would read back otherwise (a font that names its own code page)",
                ));
            }
            b
        } else {
            text.as_bytes().to_vec()
        };
        bytes.push(0);
        if matches!(self.backend, Backend::Opj(_)) {
            let n = u16::try_from(bytes.len())
                .map_err(|_| no("an .opj text holds at most 65 534 bytes"))?;
            put_at(&mut a.header, 0x25, &n.to_le_bytes())?;
        }
        a.block2 = bytes;
        Ok(())
    }

    /// The size in page units a text takes, about.
    fn text_box(text: &str, size: f64, unit: f64) -> (f64, f64) {
        let font = if size > 0.0 { size } else { 10.0 };
        let lines = text.split('\n').count().max(1) as f64;
        let longest = text
            .split('\n')
            .map(|s| s.chars().filter(|c| !"\\()".contains(*c)).count())
            .max()
            .unwrap_or(1)
            .max(1) as f64;
        (
            (0.6 * font * longest / unit).ceil(),
            (1.3 * font * lines / unit).ceil(),
        )
    }

    fn set_ann_box(a: &mut Ann, rect: [f64; 4], frame: [i16; 4]) -> Result<()> {
        if !rect.iter().all(|v| (-32000.0..=32000.0).contains(v)) {
            return Err(no("a text's place is off the page's range"));
        }
        for (k, v) in rect.iter().enumerate() {
            put_at(
                &mut a.header,
                0x03 + 2 * k,
                &(v.round() as i16).to_le_bytes(),
            )?;
        }
        let [l, t, r, b] = frame.map(f64::from);
        let x = (rect[0].round() - l) / (r - l);
        let y = (rect[1].round() - t) / (b - t);
        put_at(&mut a.header, 0x13, &x.to_le_bytes())?;
        put_at(&mut a.header, 0x1B, &y.to_le_bytes())
    }

    /// A free text or the legend, copied from a text object of the file.
    fn label(
        &self,
        w: usize,
        l: usize,
        t: &TextLabel,
        name: &str,
        frame: [i16; 4],
        unit: f64,
    ) -> Result<Ann> {
        let legend = name == "Legend";
        if t.text.trim().is_empty() {
            return Err(no("an empty text is not an object: the reader drops it"));
        }
        // A plain text or legend of the file; old files whose records are shorter than the
        // writer's usual template lend a legend or a title of theirs.
        let at = match self.find_template(w, l, legend) {
            Ok(at) => at,
            Err(e) => ["Legend", "legend", "XB", "YL"]
                .iter()
                .find_map(|n| self.title_object(w, l, n))
                .ok_or(e)?,
        };
        let mut a = self.ann_from(at)?;
        self.set_ann_text(&mut a, &t.text)?;
        let size = t.size.round().clamp(0.0, 255.0);
        put_at(&mut a.block1, 0x02, &0i16.to_le_bytes())?;
        put_at(&mut a.block1, 0x04, &[size as u8])?;
        crate::font::set_text(&mut a.block1, t.font);
        // Attached to the layer frame and shown; the bytes that tell a legend from a text.
        a.header[0x28] &= 0xC0;
        // The marks and the box, where the record is long enough to hold them.
        if legend {
            a.header[0x28] |= 0x20;
        }
        if a.block1.len() > 0x2D {
            if legend {
                a.block1[0x09] = 0x40;
                a.block1[0x1A..0x1E].copy_from_slice(&[0x11, 0, 0, 0]);
                a.block1[0x28..0x2A].copy_from_slice(&[0xFA, 0]);
            } else {
                a.block1[0x09] = 0;
                a.block1[0x1A..0x1E].copy_from_slice(&NONE_COLOUR);
                a.block1[0x28..0x2A].copy_from_slice(&[0, 0]);
            }
        }
        // Header 0x6F sees through the box's fill; the template's own value is not ours.
        let through = t.frame.and_then(|f| f.fill).map_or(0, Rgba::transparency);
        // Older files end the header before it: nothing to write for an opaque box.
        if through > 0 || a.header.len() > 0x6F {
            put_at(&mut a.header, 0x6F, &[through])?;
        }
        if let Some(f) = t.frame {
            let width = (f.width * 500.0).round().clamp(0.0, 65535.0) as u16;
            put_at(&mut a.block1, 0x28, &width.to_le_bytes())?;
            put_at(&mut a.block1, 0x2A, &f.border.map_or(Ok(NONE_COLOUR), rgb)?)?;
            let fill = f.fill.map_or(Ok(NONE_COLOUR), |c| rgb(c.opaque()))?;
            put_at(&mut a.block1, 0x1A, &fill)?;
        }
        a.header[0x46..0x67].fill(0);
        put_at(&mut a.header, 0x46, name.as_bytes())?;
        put_at(&mut a.header, 0x67, &[0; 4])?;
        put_at(&mut a.header, 0x33, &rgb(t.color)?)?;
        let [fl, ft, fr, fb] = frame.map(f64::from);
        let left = fl + t.x * (fr - fl);
        let top = ft + t.y * (fb - ft);
        let (wu, hu) = Self::text_box(&t.text, size, unit);
        Self::set_ann_box(&mut a, [left, top, left + wu, top + hu], frame)?;
        Ok(a)
    }

    /// `_XBUserTicks` or `_YLUserTicks`: the hidden object naming the column at whose values
    /// the ticks of a tick-indexed axis stand. Laid out as the one of 19055200's Graph1, on
    /// a copied text object's framing.
    fn user_ticks(
        &self,
        w: usize,
        l: usize,
        name: &str,
        at: &ColumnRef,
        labels: &ColumnRef,
    ) -> Result<Ann> {
        if (at.book.as_str(), at.sheet.as_str()) != (labels.book.as_str(), labels.sheet.as_str()) {
            return Err(no(
                "tick places and tick names must be columns of one sheet",
            ));
        }
        let ds = usize::from(self.dataset_of(at)?) - 1;
        let records = crate::read_records(&self.bytes)?;
        let dataset = records
            .datasets
            .get(ds)
            .ok_or_else(|| no("the tick places have no dataset"))?;
        let dataset = crate::decode::ds_info(dataset, self.graph.cp)?.name;
        let template = ["XB", "YL", "Legend", "legend"]
            .iter()
            .find_map(|n| self.title_object(w, l, n))
            .ok_or_else(|| no("the file holds no text object to copy the tick places from"))?;
        let mut a = self.ann_from(template)?;
        self.set_ann_text(&mut a, "")?;
        a.block2.clear();
        if matches!(self.backend, Backend::Opj(_)) {
            put_at(&mut a.header, 0x25, &0u16.to_le_bytes())?;
        }
        let end = a.header.len();
        a.header[0x03..end].fill(0);
        a.header[0x02] = 6;
        a.header[0x23] = 0x14;
        // Not shown.
        a.header[0x28] = 0x10;
        a.header[0x29] = 1;
        put_at(&mut a.header, 0x2A, &[62, 0, 62, 0, 0xC2, 0xFF, 0xC2, 0xFF])?;
        put_at(&mut a.header, 0x46, name.as_bytes())?;
        a.header[0x67] = 0x28;
        a.block1 = self
            .graph
            .cp
            .encode(&dataset)
            .ok_or_else(|| no("a column name the file cannot hold"))?;
        a.block1.resize((a.block1.len() + 1).max(20), 0);
        Ok(a)
    }

    /// The annotations of a new layer: the copied layer's page state, then the titles, legend
    /// and texts of the wanted layer.
    fn graph_annotations(
        &self,
        w: usize,
        l: usize,
        want: &Layer,
        frame: [i16; 4],
        unit: f64,
    ) -> Result<Vec<Ann>> {
        let mut out = Vec::new();
        let src = &self.graph.windows[w].layers[l];
        for (k, a) in src.annotations.iter().enumerate() {
            if INTERNAL.contains(&self.graph.ann_name(&a.header.payload).as_str()) {
                out.push(self.ann_from((w, l, k))?);
            }
        }
        let [fl, ft, fr, fb] = frame.map(f64::from);
        for (axis, is_y) in [(&want.x, false), (&want.y, true)] {
            let far = if is_y {
                axis.side == AxisSide::Right
            } else {
                axis.side == AxisSide::Top
            };
            let name = match (is_y, far) {
                (false, false) => "XB",
                (false, true) => "XT",
                (true, false) => "YL",
                (true, true) => "YR",
            };
            if axis.title.is_empty() && axis.title_size == 0.0 {
                continue;
            }
            // The title of the other side of the same axis serves as well, under this name.
            let twin = match name {
                "XB" => "XT",
                "XT" => "XB",
                "YL" => "YR",
                _ => "YL",
            };
            let (at, borrowed) = match self.title_object(w, l, name) {
                Some(at) => (at, false),
                None => (
                    self.title_object(w, l, twin).ok_or_else(|| {
                        no(format!(
                            "the file holds no {name} axis title object to copy"
                        ))
                    })?,
                    true,
                ),
            };
            let mut a = self.ann_from(at)?;
            if borrowed {
                a.header[0x46..0x67].fill(0);
                put_at(&mut a.header, 0x46, name.as_bytes())?;
            }
            a.header[0x28] &= !0x10;
            self.set_ann_text(&mut a, &axis.title)?;
            let size = axis.title_size.round().clamp(0.0, 255.0);
            put_at(&mut a.block1, 0x04, &[size as u8])?;
            crate::font::set_text(&mut a.block1, axis.title_font);
            put_at(&mut a.header, 0x33, &rgb(axis.title_color)?)?;
            // Beside the tick labels unless the graph says how far: a distance shorter than
            // the labels need is drawn beside them.
            let gap = axis
                .title_offset
                .unwrap_or(axis.label_size.max(10.0) * if is_y { 1.5 } else { 1.2 })
                / unit;
            let (along, across) = Self::text_box(&axis.title, size, unit);
            let (cx, cy) = ((fl + fr) / 2.0, (ft + fb) / 2.0);
            let rect = match name {
                "XB" => [
                    cx - along / 2.0,
                    fb + gap,
                    cx + along / 2.0,
                    fb + gap + across,
                ],
                "XT" => [
                    cx - along / 2.0,
                    ft - gap - across,
                    cx + along / 2.0,
                    ft - gap,
                ],
                "YL" => [
                    fl - gap - across,
                    cy - along / 2.0,
                    fl - gap,
                    cy + along / 2.0,
                ],
                _ => [
                    fr + gap,
                    cy - along / 2.0,
                    fr + gap + across,
                    cy + along / 2.0,
                ],
            };
            // Rounded away from the frame, so the gap never turns negative.
            let rect = match name {
                "XB" => [rect[0], rect[1].ceil(), rect[2], rect[3].ceil()],
                "XT" => [rect[0], rect[1].floor(), rect[2], rect[3].floor()],
                "YL" => [rect[0].floor(), rect[1], rect[2].floor(), rect[3]],
                _ => [rect[0].ceil(), rect[1], rect[2].ceil(), rect[3]],
            };
            Self::set_ann_box(&mut a, rect, frame)?;
            out.push(a);
        }
        for (axis, name, far) in [
            (&want.x, "_XBUserTicks", AxisSide::Top),
            (&want.y, "_YLUserTicks", AxisSide::Right),
        ] {
            if let Some(Categories::AtValues { at, labels }) = &axis.categories {
                if axis.side == far {
                    return Err(no(
                        "names at values are written on the bottom and left axis",
                    ));
                }
                out.push(self.user_ticks(w, l, name, at, labels)?);
            }
        }
        if let Some(t) = &want.legend {
            out.push(self.label(w, l, t, "Legend", frame, unit)?);
        }
        for (i, t) in want.texts.iter().enumerate() {
            let name = if i == 0 {
                "Text".to_string()
            } else {
                format!("Text{i}")
            };
            out.push(self.label(w, l, t, &name, frame, unit)?);
        }
        if out.is_empty() && want.link.is_none() {
            return Err(no("a layer without any object is not written"));
        }
        Ok(out)
    }

    /// The `.opj` records of one new layer.
    pub(super) fn layer_rec(&self, p: &NewGraphLayer) -> LayerRec {
        use crate::records::Record;
        let src = &self.graph.windows[p.src.0].layers[p.src.1];
        let annotations = p
            .anns
            .iter()
            .map(|a| {
                let mut r =
                    self.graph.windows[a.src.0].layers[a.src.1].annotations[a.src.2].clone();
                r.header = Record::new(a.header.clone());
                r.block1 = Record::new(a.block1.clone());
                r.block2 = Block2::Data(Record::new(a.block2.clone()));
                r
            })
            .collect();
        let curves = p
            .curves
            .iter()
            .map(|c| CurveRec {
                header: Record::new(c.header.clone()),
                data: self.graph.windows[c.src.0].layers[c.src.1].curves[c.src.2]
                    .data
                    .clone(),
            })
            .collect();
        let mut axis_params = src.axis_params.clone();
        for (k, a) in p.axes.iter().enumerate() {
            axis_params[k] = a.iter().map(|b| Record::new(b.clone())).collect();
        }
        LayerRec {
            header: Record::new(p.header.clone()),
            annotations,
            curves,
            axis_breaks: Vec::new(),
            axis_params,
        }
    }

    /// The `.opj` records of the new window.
    fn graph_records(&self, header: Vec<u8>, layers: &[NewGraphLayer]) -> WindowRec {
        WindowRec {
            header: crate::records::Record::new(header),
            layers: layers.iter().map(|p| self.layer_rec(p)).collect(),
        }
    }

    /// The `.opju` bytes and records of one new layer.
    pub(super) fn layer_group(&self, p: &NewGraphLayer) -> Result<Group> {
        let Backend::Opju(o, _) = &self.backend else {
            return Err(no("not an .opju file"));
        };
        let t = o.tree();
        let src = &self.bytes;
        let mut g = Group::default();
        let keep = |g: &mut Group, kind: &'static str, r: &Rec| {
            g.bytes.extend_from_slice(&src[r.offset..r.end]);
            g.recs.push((kind, r.payload.clone()));
        };
        // A record framed as the copied one, holding `payload`.
        let set = |g: &mut Group, kind: &'static str, r: &Rec, payload: &[u8]| -> Result<()> {
            if r.payload == payload {
                keep(g, kind, r);
                return Ok(());
            }
            match r.frame {
                Frame::Token if payload.is_empty() => g.bytes.extend(encode::raw_record(payload)),
                Frame::Token => g.bytes.extend(encode::token_record(payload)),
                Frame::Raw | Frame::Empty => g.bytes.extend(encode::raw_record(payload)),
                Frame::Lz4 => g.bytes.extend(lz4_record(payload)),
                Frame::Stored | Frame::Classic => {
                    return Err(no(
                        "a record of the copied graph is framed in a way the writer does not write",
                    ));
                }
            }
            g.recs.push((kind, payload.to_vec()));
            Ok(())
        };
        let l = &t.windows[p.src.0].layers[p.src.1];
        g.bytes.extend(encode::token_record(&p.header));
        // The layer's name, as the copied layer stores it.
        g.bytes
            .extend_from_slice(&src[l.header.end..l.storage.offset]);
        g.recs.push(("layer record", p.header.clone()));
        keep(&mut g, "layer record", &l.storage);
        keep(&mut g, "layer record", &l.extra);
        g.recs.push(("sheet name", l.name.clone()));
        for a in &p.anns {
            let n: &AnnotationNode = &t.windows[a.src.0].layers[a.src.1].annotations[a.src.2];
            let kind = "annotation record";
            set(&mut g, kind, &n.header, &a.header)?;
            keep(&mut g, kind, &n.storage);
            set(&mut g, kind, &n.block1, &a.block1)?;
            set(&mut g, kind, &n.block2, &a.block2)?;
            keep(&mut g, kind, &n.block3);
            for x in &n.extras {
                keep(&mut g, kind, x);
            }
        }
        g.bytes.extend_from_slice(&LIST_END);
        for c in &p.curves {
            let n = &t.windows[c.src.0].layers[c.src.1].curves[c.src.2];
            set(&mut g, "column header", &n.header, &c.header)?;
            keep(&mut g, "column storage", &n.storage);
            keep(&mut g, "column label", &n.data);
            keep(&mut g, "column extra", &n.extra);
        }
        g.bytes.extend_from_slice(&LIST_END);
        // No breaks; the x and y lists as set; the z list as copied.
        g.bytes.extend_from_slice(&LIST_END);
        for (k, list) in p.axes.iter().enumerate() {
            for (r, payload) in l.axis[1 + k].iter().zip(list) {
                set(&mut g, "axis record", r, payload)?;
            }
            g.bytes.extend_from_slice(&LIST_END);
        }
        for r in &l.axis[3] {
            keep(&mut g, "axis record", r);
        }
        g.bytes.extend_from_slice(&LIST_END);
        keep(&mut g, "layer tail", &l.tail);
        Ok(g)
    }

    /// The `.opju` bytes and records of the new window.
    fn graph_group(
        &self,
        tpl: &WindowNode,
        header: &[u8],
        label: &[u8],
        layers: &[NewGraphLayer],
    ) -> Result<Group> {
        let src = &self.bytes;
        let mut g = Group::default();
        let keep = |g: &mut Group, kind: &'static str, r: &Rec| {
            g.bytes.extend_from_slice(&src[r.offset..r.end]);
            g.recs.push((kind, r.payload.clone()));
        };
        g.bytes.extend(encode::token_record(header));
        g.bytes.extend(name_bytes(label));
        g.recs.push(("window record", header.to_vec()));
        keep(&mut g, "window record", &tpl.storage);
        keep(&mut g, "window record", &tpl.extra);
        g.recs.push(("window label", label.to_vec()));
        for p in layers {
            let layer = self.layer_group(p)?;
            g.bytes.extend(layer.bytes);
            g.recs.extend(layer.recs);
        }
        g.bytes.extend_from_slice(&LIST_END);
        // No thumbnail: the copy's would show another graph. The corpus stores windows
        // without one as an empty tail record.
        g.bytes.extend(encode::raw_record(&[]));
        g.recs.push(("window tail", Vec::new()));
        Ok(g)
    }

    /// Puts the copy of window `w` for `graph` into this edit, and returns the written bytes.
    fn graph_from(
        &mut self,
        w: usize,
        graph: &Graph,
        folder: &[String],
    ) -> Result<(Vec<u8>, WindowId)> {
        let opju = self.is_opju();
        let mut h = self.graph.windows[w].header.payload.clone();
        let dpi = h
            .get(0x57..0x59)
            .map(|d| u16::from_le_bytes([d[0], d[1]]))
            .filter(|&d| d > 0)
            .ok_or_else(|| no("the copied graph has no page resolution"))?;
        let unit = 72.0 / f64::from(dpi);
        for (at, v) in [(0x23, graph.width), (0x25, graph.height)] {
            let v = (v / unit).round();
            if !(1.0..=65535.0).contains(&v) {
                return Err(no("the page size is outside the file's range"));
            }
            put_at(&mut h, at, &(v as u16).to_le_bytes())?;
        }
        let layers = graph
            .layers
            .iter()
            .enumerate()
            .map(|(li, l)| self.graph_layer_plan(w, 0, li, l, unit))
            .collect::<Result<Vec<_>>>()?;
        self.name_window(&mut h, &graph.name)?;
        let label = self.window_label(&mut h, &graph.label)?;
        let mut layers = layers;
        for l in &mut layers {
            let id = self.next_object_id();
            put_at(&mut l.header, 0x101, &id.to_le_bytes())?;
        }
        let idx = self.window_count();
        let whole = if opju {
            let Backend::Opju(o, _) = &self.backend else {
                return Err(no("not an .opju file"));
            };
            let tpl = o.tree().windows[w].clone();
            Whole::Opju(self.graph_group(&tpl, &h, &label, &layers)?)
        } else {
            Whole::Opj(Box::new(self.graph_records(h.clone(), &layers)))
        };
        let pos = self.insert_position(folder)?;
        self.news.wins.push(NewWin {
            idx,
            tpl: w,
            header: h,
            label,
            folder: folder.to_vec(),
            whole: Some(whole),
        });
        self.shift_notes(1);
        self.shift_loose(1);
        let id = WindowId(idx as u32 + 1);
        // The model is what the reader makes of the written window; the caller compares it
        // with the wanted graph, and the check below compares everything else.
        let out = self.build()?;
        let back = crate::read_project(&out)?;
        let got = match back.project.root.window(id) {
            Some(Window::Graph(g)) if g.layers.len() == graph.layers.len() => g.clone(),
            _ => {
                let why = back
                    .warnings
                    .iter()
                    .find(|w| w.subject == graph.name)
                    .map_or(String::new(), |w| format!(": {}", w.message));
                return Err(no(format!("the new graph does not read back{why}")));
            }
        };
        if let Some(what) = differs(graph, &got, unit) {
            return Err(no(format!(
                "read back, the new graph is not the one wanted: {what}"
            )));
        }
        self.graph.edited.insert(id);
        self.graph.edited_names.insert(graph.name.clone());
        let f = self.folder_mut(folder)?;
        f.windows
            .insert(pos.min(f.windows.len()), Window::Graph(got));
        self.verify(&out)
            .map_err(|e| no(format!("verification failed: {e}")))?;
        Ok((out, id))
    }
}

/// `bytes` with `graph` added as a new window in `folder`, and its window id.
pub(super) fn apply(bytes: &[u8], graph: &Graph, folder: &[String]) -> Result<(Vec<u8>, WindowId)> {
    // Drawn objects and turned texts go in as they do into a graph the file held: the window
    // first, then each as an edit of it, read back with the rest.
    let turned = |t: &TextLabel| t.rotation != 0.0;
    if graph
        .layers
        .iter()
        .any(|l| !l.shapes.is_empty() || l.texts.iter().chain(&l.legend).any(turned))
    {
        if let Some(why) = not_written(graph) {
            return Err(no(why));
        }
        let mut bare = graph.clone();
        for l in &mut bare.layers {
            l.shapes.clear();
            for t in l.texts.iter_mut().chain(&mut l.legend) {
                t.rotation = 0.0;
            }
        }
        let (out, id) = apply(bytes, &bare, folder)?;
        let mut pe = ProjectEdit::open(out)?;
        for (li, l) in graph.layers.iter().enumerate() {
            for s in &l.shapes {
                pe.add_shape(id, li, s)?;
            }
            let texts = l.texts.iter().enumerate().map(|(i, t)| (Some(i), t));
            for (i, t) in texts.chain(l.legend.iter().map(|t| (None, t))) {
                if turned(t) {
                    pe.set_text_place(id, li, i, t.x, t.y, t.rotation)?;
                }
            }
        }
        let out = pe.to_bytes()?;
        let back = crate::read_project(&out)?.project;
        let Some(Window::Graph(got)) = back.root.window(id) else {
            return Err(no("the new graph does not read back"));
        };
        // The page's resolution in the window that was copied, else Origin's usual one.
        let dpi = pe.graph.windows[pe.graph_window(id)?]
            .header
            .payload
            .get(0x57..0x59)
            .map(|d| u16::from_le_bytes([d[0], d[1]]))
            .filter(|&d| d > 0)
            .unwrap_or(300);
        let unit = 72.0 / f64::from(dpi);
        if let Some(what) = differs(graph, got, unit) {
            return Err(no(format!(
                "read back, the new graph is not the one wanted: {what}"
            )));
        }
        return Ok((out, id));
    }
    let pe = ProjectEdit::open(bytes.to_vec())?;
    pe.check_text_allowed("a new graph")?;
    pe.check_new_window()?;
    if !valid_book_name(&graph.name) {
        return Err(no(format!(
            "graph name {:?}: a letter, then letters, digits or `_`, at most 18",
            graph.name
        )));
    }
    if pe.name_taken(&graph.name) {
        return Err(no(format!(
            "a window named {:?} exists already",
            graph.name
        )));
    }
    if let Some(why) = valid_label(&graph.label) {
        return Err(no(why));
    }
    pe.check_folder(folder)?;
    if let Some(why) = not_written(graph) {
        return Err(no(why));
    }
    let templates = pe.graph_templates(graph.layers.len());
    drop(pe);
    let mut why = None;
    for w in templates.into_iter().take(TRIES) {
        let mut pe = ProjectEdit::open(bytes.to_vec())?;
        match pe.graph_from(w, graph, folder) {
            Ok(r) => return Ok(r),
            // The reason of the best window to copy is the one to say.
            Err(e) => why = why.or(Some(e)),
        }
    }
    Err(why.unwrap_or_else(|| no("the file holds no 2D graph to copy")))
}

/// The first field in which the graph read back differs from the wanted one, or `None`.
///
/// Fields the file stores rounded (page units, 1/500 pt, whole point sizes) match within that
/// rounding, and the fields below that have no stored form of "not set" take what the file
/// holds. Every other field must be equal.
pub fn differs(want: &Graph, got: &Graph, unit: f64) -> Option<String> {
    let mut want = settled(want);
    let near = |w: &mut f64, g: f64, by: f64| {
        if (*w - g).abs() <= by {
            *w = g;
        }
    };
    want.id = got.id;
    near(&mut want.width, got.width, unit);
    near(&mut want.height, got.height, unit);
    for (w, g) in want.layers.iter_mut().zip(&got.layers) {
        near(&mut w.frame.x, g.frame.x, unit);
        near(&mut w.frame.y, g.frame.y, unit);
        near(&mut w.frame.width, g.frame.width, unit);
        near(&mut w.frame.height, g.frame.height, unit);
        let (fw, fh) = (g.frame.width / unit, g.frame.height / unit);
        for (a, b) in [(&mut w.x, &g.x), (&mut w.y, &g.y)] {
            // The side the model calls the usual one.
            if a.side != AxisSide::Top && a.side != AxisSide::Right {
                a.side = b.side;
            }
            if a.major_step.is_none() {
                a.major_step = b.major_step;
            }
            if a.format.notation == Notation::Auto {
                a.format.notation = b.format.notation;
            }
            // The file's locale decides the decimal separator.
            a.format.decimal_comma = b.format.decimal_comma;
            match a.title_offset {
                None => a.title_offset = b.title_offset,
                Some(v) => {
                    if b.title_offset.is_some_and(|x| (x - v).abs() <= 2.0 * unit) {
                        a.title_offset = b.title_offset;
                    }
                }
            }
            if a.title.is_empty() && a.title_size == 0.0 {
                a.title_color = b.title_color;
            }
            near(&mut a.title_size, b.title_size, 0.5);
            near(&mut a.label_size, b.label_size, 0.5);
            near(&mut a.tick_length, b.tick_length, 0.05);
            if a.line_width == 0.0 {
                a.line_width = b.line_width;
            }
            near(&mut a.line_width, b.line_width, 0.002);
            if let (Some(v), Some(w)) = (&mut a.opposite_width, b.opposite_width) {
                near(v, w, 0.002);
            }
            a.settle_opposite();
            if !a.opposite.shown {
                (a.opposite_color, a.opposite_width) = (b.opposite_color, b.opposite_width);
            }
            near(&mut a.grid_major.width, b.grid_major.width, 0.002);
            near(&mut a.grid_minor.width, b.grid_minor.width, 0.002);
            if !a.grid_major.shown {
                a.grid_major.color = b.grid_major.color;
            }
            if !a.grid_minor.shown {
                a.grid_minor.color = b.grid_minor.color;
            }
            match (&mut a.categories, &b.categories) {
                (Some(Categories::Column(c)), Some(Categories::Column(d))) => {
                    c.book_id = d.book_id;
                }
                (
                    Some(Categories::AtValues { at, labels }),
                    Some(Categories::AtValues {
                        at: got_at,
                        labels: got_labels,
                    }),
                ) => {
                    at.book_id = got_at.book_id;
                    labels.book_id = got_labels.book_id;
                }
                (
                    Some(Categories::Table { inner, outer }),
                    Some(Categories::Table {
                        inner: got_inner,
                        outer: got_outer,
                    }),
                ) => {
                    inner.book_id = got_inner.book_id;
                    outer.book_id = got_outer.book_id;
                }
                _ => {}
            }
        }
        // A box is kept in whole page units; widths and dashes in 1/500 pt.
        for (s, t) in w.shapes.iter_mut().zip(&g.shapes) {
            if s.kind != ShapeKind::Line {
                near(&mut s.from.0, t.from.0, 1.5 / fw.max(1.0));
                near(&mut s.from.1, t.from.1, 1.5 / fh.max(1.0));
                near(&mut s.to.0, t.to.0, 1.5 / fw.max(1.0));
                near(&mut s.to.1, t.to.1, 1.5 / fh.max(1.0));
            }
            near(&mut s.width, t.width, 0.002);
            if s.dash.len() == t.dash.len() {
                for (a, b) in s.dash.iter_mut().zip(&t.dash) {
                    near(a, *b, 0.02);
                }
            }
        }
        for (p, q) in w.plots.iter_mut().zip(&g.plots) {
            // A dataset of a later sheet is named `Book1_A@2`.
            if q.name.starts_with(&format!("{}@", p.name)) {
                p.name.clone_from(&q.name);
            }
            for (c, d) in [
                (Some(&mut p.y), Some(&q.y)),
                (p.x.as_mut(), q.x.as_ref()),
                (p.y_error.as_mut(), q.y_error.as_ref()),
                (p.x_error.as_mut(), q.x_error.as_ref()),
            ] {
                if let (Some(c), Some(d)) = (c, d) {
                    c.book_id = d.book_id;
                }
            }
            let (s, t) = (&mut p.style, &q.style);
            near(&mut s.line_width, t.line_width, 0.002);
            near(&mut s.symbol_size, t.symbol_size, 0.002);
            if s.dash.len() == t.dash.len() {
                for (a, b) in s.dash.iter_mut().zip(&t.dash) {
                    near(a, *b, 0.02);
                }
            }
            if let (Some(a), Some(b)) = (&mut s.symbol_edge, t.symbol_edge) {
                near(a, b, s.symbol_size / 200.0 + 0.002);
            }
            // Error bars without a style of their own keep the copied record's; bars in the
            // plot's colour are stored with it.
            match (&mut s.error_bar, t.error_bar) {
                (None, got) => s.error_bar = got,
                (Some(a), Some(b)) => {
                    near(&mut a.width, b.width, 0.002);
                    near(&mut a.cap, b.cap, 0.002);
                    if a.color.is_none() && b.color == Some(s.color) {
                        a.color = b.color;
                    }
                }
                (Some(_), None) => {}
            }
            // What is not drawn is not stored as wanted.
            if !matches!(p.kind, PlotKind::Scatter | PlotKind::LineSymbol) {
                s.symbol = t.symbol;
                s.symbol_hollow = t.symbol_hollow;
                s.symbol_size = t.symbol_size;
            }
            if !matches!(
                p.kind,
                PlotKind::Line | PlotKind::LineSymbol | PlotKind::Area
            ) {
                s.connect = t.connect;
            }
            if s.area.is_none() && p.kind == PlotKind::Area {
                s.area = t.area;
            }
            if s.fill.is_none() && t.fill == Some(s.color) {
                s.fill = t.fill;
            }
        }
        let texts = w.texts.iter_mut().zip(&g.texts);
        for (t, u, legend) in texts.map(|(a, b)| (a, b, false)).chain(
            w.legend
                .iter_mut()
                .zip(&g.legend)
                .map(|(a, b)| (a, b, true)),
        ) {
            near(&mut t.x, u.x, 1.5 / fw.max(1.0));
            near(&mut t.y, u.y, 1.5 / fh.max(1.0));
            near(&mut t.size, u.size, 0.5);
            match (t.frame, u.frame) {
                // The usual legend box is the copied legend's own.
                (None, _) if legend => t.frame = u.frame,
                (None, Some(f)) if f.border.is_none() && f.fill.is_none() => t.frame = u.frame,
                (Some(a), Some(b))
                    if (a.width - b.width).abs() <= 0.002
                        && a.border == b.border
                        && a.fill == b.fill =>
                {
                    t.frame = u.frame;
                }
                _ => {}
            }
        }
    }
    if want == *got {
        return None;
    }
    let (a, b) = (format!("{want:#?}"), format!("{got:#?}"));
    let field = a.lines().zip(b.lines()).find(|(x, y)| x != y).map_or_else(
        || "a list has another length".to_string(),
        |(x, y)| format!("{} became {}", x.trim(), y.trim()),
    );
    Some(field)
}
