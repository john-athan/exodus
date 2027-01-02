//! Graph windows: page size, layers with their axes, and plots with the columns they draw.
//!
//! A graph is decoded only when its layers are ordinary 2D layers. Layout pages, 3D, ternary,
//! polar and Smith graphs have another meaning for the same fields; they are skipped with a
//! warning (their bytes stay in the file untouched). Inside a decoded graph a plot whose kind
//! or data the model cannot hold is skipped with a warning of its own.

use crate::decode::{Decoder, DsKind, decode_text};
use crate::error::Result;
use crate::fields::Fields;
use crate::records::{AnnotationRec, Block2, LayerRec, Record, WindowRec};
use crate::scale_labels::{self, ScaleStyle};
use crate::virtual_matrix::{Cells, Matrix};
use exodus_model::Severity;
use exodus_model::{
    Across, Anchor, ArrowHead, Axis, AxisBreak, AxisLine, AxisPosition, AxisSide, BoxForm,
    Categories, CellGrid, ColorMap, ColorScale, ColumnData, ColumnRef, Connect, ContourLines,
    FunctionCurve, Graph, GridLine, Hatch, Layer, MISSING, Notation, OppositeLabels, Picture, Plot,
    PlotKind, PlotStyle, PointStyle, Polar, Rect, Rgba, Scale, Shape, ShapeKind, Symbol, TextFrame,
    TextLabel, TickDir,
};
use std::collections::HashMap;

/// Curve type codes of plots the model can hold.
fn plot_kind(code: u8) -> Option<PlotKind> {
    Some(match code {
        200 => PlotKind::Line,
        201 => PlotKind::Scatter,
        202 => PlotKind::LineSymbol,
        203 => PlotKind::Column,
        204 => PlotKind::Area,
        206 => PlotKind::Box,
        213 => PlotKind::StackedColumn,
        // `20907345__EDX_nano CuO.opju` Graph1 to Graph5 (template `StackArea`): one area
        // each, filled red as 0xC2 says; `23487298__FA_AA_FIRST_SECOND.opju` winterTS stacks
        // five in their 0xC2 colours.
        214 => PlotKind::StackedArea,
        215 => PlotKind::Bar,
        // 105 is a heatmap of worksheet cells (see `crate::virtual_matrix`).
        105 | 220 | 226 => PlotKind::ColorMap,
        _ => return None,
    })
}

/// Graph layer header: the linked (parent) layer's number from 1.
pub(crate) const LINK_PARENT: usize = 0xAB;
/// Graph layer header: flags of the axis links; [`LINK_X`] is the one to one X link.
pub(crate) const LINK_AXES: usize = 0x2E;
pub(crate) const LINK_X: u8 = 0x08;

/// Curve types that change what the layer's axes mean (3D, ternary, polar, Smith chart, pie,
/// contour and surface families).
fn is_special_graph_type(code: u8) -> bool {
    matches!(code, 101..=104 | 106..=192 | 210..=212 | 225 | 236..=242 | 245)
}

/// Where a layer header says that its X and Y axes are exchanged: six layers of the corpus
/// have the bit (`19151392__Fig4.opju` Graph15 layer 2, `17598552` Graph21, the right-hand
/// histograms of `20405232` `*-sandian`), and each preview draws them turned.
const EXCHANGE_AT: usize = 0x68;
const EXCHANGE_BIT: u8 = 0x40;

pub(crate) fn scale_of(code: u8) -> Option<Scale> {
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

/// Origin's 24 indexed colours (see [`exodus_model::indexed_color`]). The values are Origin's
/// colour list; LabPlot's importer agrees on 0 to 17.
fn palette(index: u8) -> Option<Rgba> {
    exodus_model::indexed_color(index)
}

pub(crate) enum Colour {
    Rgb(Rgba),
    Unresolved(&'static str),
}

/// Decodes a 4-byte colour field.
pub(crate) fn colour(b: &[u8]) -> Colour {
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

/// A text annotation as stored: its text, its rectangle on the page (left, top, right, bottom,
/// in page units), font size in points, rotation in degrees and colour.
struct RawText {
    text: String,
    rect: [f64; 4],
    size: f64,
    rotation: f64,
    color: Rgba,
    font: Option<exodus_model::Font>,
    /// The colour is Origin's automatic one (`f7` at header 0x33): an axis title then takes
    /// its axis's colour.
    color_auto: bool,
    /// Attached to the page (low nibble 1 of byte 0x28), not to the layer: the layer's element
    /// scale factor does not apply to it.
    on_page: bool,
    frame: Option<TextFrame>,
    /// The text's id (header u32 0x67), which point labels name (see [`crate::graph_points`]).
    uid: Option<u32>,
    /// A legend's sample length and line width, relative (see [`legend_sample`]).
    sample: (f64, f64),
}

/// A legend's sample length and line width from the `SYSTEM` node of its first extra record
/// (`01 0b "SYSTEM" 03 00`, then entries `<varint tag> <u8 type>`: type 1 opens a node, type 2
/// is an f64, tag 0 closes a node). Node 0x74 entry 0x98 is the length and node 0x76 entry
/// 0x98 the line width, each in percent stored negative; `0` (not stored) means the usual.
/// Proof: `24688792__TGA_DTG_with_KOH.opju` Graph13 stores -20 and -500, and its thumbnail
/// draws samples about 6 px long and 3 px thick on a 200 px page of 927 pt (36 pt font: 0.2 of
/// 72 pt plus the 15 pt line's caps); `15300633__Carbon_Trends_Paper_Data.opju` Graph10 stores
/// -60 and -150 (7 px of a 200 px page of 772 pt at 20 pt: 0.6 of 40 pt); the 2 110 legends
/// without the node and the 69 with -100 draw the usual 2 font sizes (`22106814` Graph24).
pub(crate) fn legend_sample(extra: &[u8]) -> (f64, f64) {
    const HEAD: &[u8] = b"\x01\x0bSYSTEM\x03\x00";
    const MAX_DEPTH: usize = 16;
    let (mut length, mut width) = (0.0, 0.0);
    let Some(mut i) = extra.strip_prefix(HEAD).map(|_| HEAD.len()) else {
        return (0.0, 0.0);
    };
    let mut stack: Vec<u32> = Vec::new();
    while i < extra.len() {
        let mut tag = 0u32;
        let mut shift = 0;
        loop {
            let Some(&b) = extra.get(i) else {
                return (length, width);
            };
            i += 1;
            tag |= u32::from(b & 0x7f) << shift;
            shift += 7;
            if b & 0x80 == 0 || shift > 28 {
                break;
            }
        }
        if tag == 0 {
            stack.pop();
            continue;
        }
        match extra.get(i) {
            Some(1) if stack.len() < MAX_DEPTH => stack.push(tag),
            Some(2) => {
                let Some(v) = extra.get(i + 1..i + 9) else {
                    break;
                };
                let v = f64::from_le_bytes(v.try_into().unwrap_or([0; 8])).abs() / 100.0;
                let ok = v.is_finite() && v > 0.0 && v <= 50.0;
                match (stack.last(), tag) {
                    (Some(0x74), 0x98) if ok => length = v,
                    (Some(0x76), 0x98) if ok => width = v,
                    _ => {}
                }
                i += 8;
            }
            _ => break,
        }
        i += 1;
    }
    (length, width)
}

/// The box of a text from its block 1: u16 0x28 the outline width times 500 (0 for none),
/// 0x2A the outline colour and 0x1A the fill, colour fields with `fc` for none. Proof against
/// the thumbnails: `13959907__NF_GapRadDam_Data.opju` Graph33's "Results" (500, black, white:
/// a framed white box over the data); `15300633__Carbon_Trends_Paper_Data.opju` Graph1 "1.0 V"
/// (500, black, white) and Graph11 (100, no fill: the line only); `10715905__FigureS6.opju`
/// Graph2's legend (0, none, none: no box). `None` when block 1 is too short to hold them.
pub(crate) fn text_frame(b1: &[u8]) -> Option<TextFrame> {
    let width = u16::from_le_bytes([*b1.get(0x28)?, *b1.get(0x29)?]);
    let field = |o: usize| match b1.get(o..o + 4).map(colour) {
        Some(Colour::Rgb(c)) => Some(c),
        _ => None,
    };
    let border = if width > 0 { field(0x2A) } else { None };
    Some(TextFrame {
        border,
        width: f64::from(width) / 500.0,
        fill: field(0x1A),
    })
}

/// An integrated area's fill and corners.
type IntegratedArea = (Option<Rgba>, Vec<(f64, f64)>);

/// The filled area of Origin's integration tool (`RectIntegArea`, annotation kind 0x33): block
/// 2 holds a record tagged `12 11 11 11` whose data starts at 0x40 with the fill colour, and
/// one tagged `14 11 11 11` at 0x90 whose u32 at 0xa0 counts the `(x, y)` f64 pairs that
/// follow, in axis values: the curve from the integration's beginning to its end, closed back
/// to the baseline. All 34 in the corpus are in `13959907__NF_GapRadDam_Data.opju` (Graph21
/// to Graph61): palette 18 (light grey), 240 to 342 pairs from "Beginning X" (193.20383 in
/// Graph33's Results), the last at y 0; the thumbnails fill that outline grey under the curve.
/// The pairs are bounded by the block, so a count past it is an error.
fn integration_area(b2: &[u8]) -> std::result::Result<IntegratedArea, String> {
    const TAGS: [(usize, [u8; 4]); 2] = [
        (0x34, [0x12, 0x11, 0x11, 0x11]),
        (0x90, [0x14, 0x11, 0x11, 0x11]),
    ];
    for (at, tag) in TAGS {
        if b2.get(at..at + 4) != Some(&tag[..]) {
            return Err(format!("no record tagged {tag:02x?} at {at:#x}"));
        }
    }
    let fill = match b2.get(0x40..0x44).map(colour) {
        Some(Colour::Rgb(c)) => Some(c),
        _ => None,
    };
    let n = b2
        .get(0xA0..0xA4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
        .ok_or("no point count")?;
    let room = (b2.len() - 0xA4) / 16;
    if n < 3 || n > room {
        return Err(format!("{n} points, but the block holds 3 to {room}"));
    }
    let f = |o: usize| f64::from_le_bytes(b2[o..o + 8].try_into().unwrap_or([0; 8]));
    let points: Vec<(f64, f64)> = (0..n)
        .map(|i| (f(0xA4 + 16 * i), f(0xAC + 16 * i)))
        .collect();
    if points.iter().any(|(x, y)| !x.is_finite() || !y.is_finite()) {
        return Err("a point is not a finite number".into());
    }
    Ok((fill, points))
}

/// What a visible object of annotation kind 0x23 is, from its name (Origin numbers them:
/// `EMF1`, `Table5`). `None` for the rest of that kind, which hold settings (`__BCO`, `3D`,
/// `__FRAMESRCDATAINFOS`, `ZCOLORS`, ...) rather than something drawn.
fn embedded_kind(name: &str) -> Option<&'static str> {
    Some(match name.trim_end_matches(|c: char| c.is_ascii_digit()) {
        "EMF" | "TemplateEMF" | "BMP" | "CVIMG" => "embedded picture",
        "Table" => "table",
        "LaTeX" => "LaTeX image",
        "Bracket" => "bracket",
        "Polygon" | "Polyline" => "polygon",
        "DIB" => "embedded picture",
        _ => return None,
    })
}

/// Whether a rectangle (left, top, right, bottom) lies wholly outside a page of this size.
fn off_page([l, t, r, b]: [f64; 4], (w, h): (f64, f64)) -> bool {
    r <= 0.0 || b <= 0.0 || l >= w || t >= h
}

/// How a line is placed, and its begin and end.
type LineEnds = (Anchor, (f64, f64), (f64, f64));

/// A drawn object as stored: its geometry still in the file's terms.
struct RawShape {
    kind: ShapeKind,
    /// Line ends in axis values (`Data`) or frame fractions (`Frame`); `None` for a rectangle
    /// or ellipse, which takes its page rectangle.
    ends: Option<LineEnds>,
    /// Left, top, right, bottom in page units.
    rect: [f64; 4],
    color: Option<Rgba>,
    width: f64,
    dash: Vec<f64>,
    fill: Option<Rgba>,
    begin: ArrowHead,
    end: ArrowHead,
    on_page: bool,
    /// A polygon's corners in axis values; empty for the other kinds.
    points: Vec<(f64, f64)>,
}

/// A colour scale as stored: its page rectangle, title and settings.
struct RawScale {
    rect: [f64; 4],
    title: String,
    style: Option<ScaleStyle>,
    offset: usize,
}

/// A shown axis title: annotation name (`XB`, `XT`, `YL`, `YR`), text, font size, rectangle
/// and colour (`None` for the automatic one).
type Title = (
    String,
    String,
    f64,
    [f64; 4],
    Option<Rgba>,
    Option<exodus_model::Font>,
);

/// What a layer's annotations say about its axes and legend.
#[derive(Default)]
struct LayerTexts {
    /// Shown axis titles, in the order stored.
    titles: Vec<Title>,
    /// Divide-by factors as typed, by annotation name: `OB`, `OT`, `OL`, `OR`.
    factors: Vec<(String, String, usize)>,
    legend: Option<RawText>,
    /// Free text on the graph, in the order stored.
    texts: Vec<RawText>,
    /// A ternary layer: its third axis is described by `_Z_AXIS_VAR`.
    ternary: bool,
    /// Vertical line objects by name and the x value they stand at.
    vlines: Vec<(String, f64)>,
    /// Lines, arrows, rectangles and ellipses, in the order stored.
    shapes: Vec<RawShape>,
    /// Datasets named by `_X?UserTicks` and `_Y?UserTicks`: where the ticks of the x and y
    /// axis stand when their labels come from a tick-indexed dataset.
    user_ticks: [Option<String>; 2],
    /// Colours of single points, with the index of their curve in the layer.
    /// Point styles with the curve they belong to and the symbol shape they store.
    points: Vec<(usize, PointStyle, Option<Symbol>)>,
    /// The colour scale's rectangle on the page (left, top, right, bottom) and its title.
    color_scale: Option<RawScale>,
    /// Embedded pictures: the header rectangle (left, top, right, bottom in page units) and the
    /// decoded pixels.
    pictures: Vec<([f64; 4], crate::picture::Content)>,
    /// Tables: the header rectangle, the object's name and offset and its grid.
    tables: Vec<([f64; 4], String, usize, crate::graph_table::Grid)>,
}

impl LayerTexts {
    fn title(&self, name: &str) -> Option<&Title> {
        self.titles.iter().find(|(n, ..)| n == name)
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
pub(crate) fn side_shown(params: &[Record], index: usize) -> Option<bool> {
    let r = params.get(index)?;
    r.payload.get(0x26).map(|&b| b != 0)
}

/// The side an axis is drawn on: the far side (top or right) when the near side is hidden and
/// the far side is shown, or when both lines are shown and only the far side has tick labels.
/// `18667820__HBC-Naph-Anth_repository.opju` Fig5_Anth_HBC_IR: the top panels hide the labels
/// of record 2 and show those of record 4 (bit 0x40 of 0x26), and Origin writes them and the
/// title "Wavenumber" above the panel.
pub(crate) fn axis_side(params: &[Record], near: AxisSide, far: AxisSide) -> AxisSide {
    match (side_shown(params, 3), side_shown(params, 5)) {
        (Some(false), Some(true)) => far,
        (Some(true), Some(true))
            if labels_hidden(params, near)
                && params.get(4).is_some()
                && !labels_hidden(params, far) =>
        {
            far
        }
        _ => near,
    }
}

enum AxisColour {
    Rgb(Rgba),
    Auto,
    Unknown(u8),
}

/// The colour of an axis line (record 3 or 5) or of its tick labels (record 2 or 4): byte 0x0F
/// an index into Origin's 24 colours, or `f7` with byte 0x10 `ff` or `7f` for the automatic
/// colour. No RGB value is stored there: over the 10 814 axes of the corpus 0x10 holds only
/// `00`, `ff` or `7f`. Proof against the thumbnails: `22643708__AlGaAs_data.opju` figure4a
/// stores 3 (blue) for the left axis line and labels and `0e` (orange) for the right axis's
/// labels; `19055200__SEC_Data_Figure_6_.opju` Graph6 3 on the left and 1 (red) on the right.
/// Automatic: figures2a stores `f7` for the left line and labels, drawn in the blue of its
/// line plot, and `f7` labels beside a `0e` line, drawn orange; `21346161__UNTITLED.opju`
/// Graph1 `f7` labels beside a red (1) line, red; the `f7` x labels beside black (0) lines,
/// black. The record missing: black.
fn axis_colour(params: &[Record], index: usize) -> AxisColour {
    let Some(b) = params.get(index).and_then(|r| r.payload.get(0x0F..0x11)) else {
        return AxisColour::Rgb(Rgba::default());
    };
    match b[0] {
        0xF7 => AxisColour::Auto,
        i => palette(i).map_or(AxisColour::Unknown(i), AxisColour::Rgb),
    }
}

/// A point drawn in its own colours (annotation kind 0x47, named `Style`, `Style1`, ...; Origin's
/// "Edit Point"): block 1 u32 0x00 the curve's index in the layer, u32 0x04 the row from 0,
/// 0x96 the fill of a column and 0x106 the symbol colour, each a colour field whose automatic
/// value (`f7`) keeps the plot's. `None` when neither colour is set. Proof against the
/// thumbnails: `24713672__C-Yield.opju` Graph1 fills its four columns, rows 0 to 3, with
/// `c0dbbb`, `e7e3b0`, `c4a867`, `875024` (green to brown) over the plot's `fdc897`;
/// `15300633__Carbon_Trends_Paper_Data.opju` Graph9 draws the triangles of curve 0 in rows 8 to
/// 12 grey, blue, green, pink and violet (`808080`, `7373fe`, `64ff9b`, `ff82a5`, `c35fff`)
/// and the pentagons of curve 1 in its range rows 1 to 5 (Graph8) likewise.
fn point_style(b: &[u8]) -> Option<(usize, PointStyle, Option<Symbol>)> {
    let u32_at = |o: usize| {
        b.get(o..o + 4)
            .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize)
    };
    let colour_at = |o: usize| match b.get(o..o + 4).map(colour) {
        Some(Colour::Rgb(c)) => Some(c),
        _ => None,
    };
    let (curve, row) = (u32_at(0x00)?, u32_at(0x04)?);
    let (fill, color) = (colour_at(0x96), colour_at(0x106));
    b.get(0x106..0x10A)?;
    // Bytes 0x08 to 0x0F copy the curve header's 0x11 to 0x18 (connection, line style and
    // width, symbol shape at 0x0E, interior at 0x0F) in 523 of 602 corpus point styles; the
    // interior is kept here and compared with the plot's when the point is attached.
    let hollow = Some(matches!(b[0x0F], 1..=7));
    let point = PointStyle {
        row,
        color,
        fill,
        hollow,
        size: None,
    };
    Some((curve, point, symbol_of(b[0x0E])))
}

/// Most colour levels a colour-mapped plot may have; Origin's dialog offers up to 200.
const MAX_LEVELS: usize = 4096;

/// The colour levels of a colour-mapped plot from the curve's data record: a tagged block
/// `76 11 11 11` (its u32 size before the tag, u32 0x60 at +0x0C) with the number of colours `n`
/// at +0x14 and entries of 0x40 bytes from +0x146: the colour below the first level, then `n`
/// bands, then the last level with the colour above it. In an entry the fill is the colour field
/// at +0x28 and the level the f64 at +0x30. Proof against the thumbnails:
/// `22643708__AlGaAs_data.opju` figure4c1 stores 30 colours from `0000ff` at 0 through white at
/// 0.5 to `ff0000` at 0.9667, levels to 1, nothing below or above, and Origin's scale runs blue,
/// white, red from 0.00 to 1.00; `4012308__data.opju` Fig4b 48 colours from -0.059 to 0.194 and
/// Graph1 from 0 to 2.14e-9, the ends of their scales. The layer's `_226` annotation holds a
/// block of the same shape, token-coded, whose levels are not the plot's (Graph1's holds
/// Fig4b's).
pub(crate) fn color_map(o: &[u8]) -> std::result::Result<ColorMap, String> {
    let (s, n) = level_block(o)?;
    let fill = |k: usize| {
        let at = level_colour(s, k);
        match colour(&o[at..at + 4]) {
            Colour::Rgb(c) => Some(c),
            Colour::Unresolved(_) => None,
        }
    };
    let level = |k: usize| {
        let p = level_colour(s, k) + 8;
        f64::from_le_bytes(o[p..p + 8].try_into().unwrap_or([0; 8]))
    };
    let levels: Vec<f64> = (1..=n + 1).map(level).collect();
    if levels.iter().any(|v| !v.is_finite()) || levels.windows(2).any(|w| w[1] < w[0]) {
        return Err("levels not finite and ascending".into());
    }
    Ok(ColorMap {
        levels,
        fills: (1..=n).map(fill).collect(),
        below: fill(0),
        above: fill(n + 1),
        lines: None,
    })
}

/// The fill, lines and labels of a contour (curve types 103, 226 and 243): bit 0x10 of byte
/// 0x4A of the level block fills it. The line and label of level `i` are stored in entry
/// `i + 2`, ahead of that entry's own colour and level: width (u16 at +0x0A, 1/500 point),
/// colour (+0x0C), and at +0x12 bit 0x02 for no line and bit 0x01 for a label, which is how
/// Origin keeps lines to the major levels. Proof: `22685540__Hardness` Sample212 (every level
/// a line, 55 and 60 labelled), 211-1 and 211-3 (major levels only), `22065770` Graph35 (lines,
/// no labels), `4012308__data` Fig4b and `22643708__AlGaAs_data` figure4c1 (none).
pub(crate) fn contour_form(o: &[u8], map: &mut ColorMap) -> Option<&'static str> {
    let (s, n) = level_block(o).ok()?;
    let filled = o.get(s + 0x4A)? & 0x10 != 0;
    let mut unknown = false;
    let (mut strokes, mut labelled) = (Vec::new(), Vec::new());
    for k in 2..=n + 2 {
        let entry = level_colour(s, k) - 0x28;
        let line = o.get(entry..entry + 0x14);
        let flags = line.map_or(0x02, |l| l[0x12]);
        let mut stroke = (Rgba(0, 0, 0, 255), 0.0);
        if let Some(l) = line.filter(|_| flags & 0x02 == 0) {
            stroke.1 = f64::from(u16::from_le_bytes([l[0x0A], l[0x0B]])) / 500.0;
            match colour(&l[0x0C..0x10]) {
                Colour::Rgb(c) => stroke.0 = c,
                Colour::Unresolved(_) => unknown = true,
            }
        }
        strokes.push(stroke);
        labelled.push(flags & 0x01 != 0);
    }
    if filled && strokes.iter().all(|s| s.1 <= 0.0) && !labelled.contains(&true) {
        return None;
    }
    map.lines = Some(ContourLines {
        filled,
        strokes,
        labelled,
    });
    unknown.then_some("the colour of some contour lines is not known; drawn black")
}

/// Where the 4 colour bytes of entry `k` of the level block at `s` lie: 0 is the colour below
/// the first level, `1..=n` the bands, `n + 1` above the last.
pub(crate) fn level_colour(s: usize, k: usize) -> usize {
    s + 0x146 + k * 0x40 + 0x28
}

/// The level block of a colour-mapped curve's data: where it starts and its number of bands,
/// with every entry inside `o`.
pub(crate) fn level_block(o: &[u8]) -> std::result::Result<(usize, usize), String> {
    let u32_at = |p: usize| {
        o.get(p..p + 4)
            .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize)
    };
    let s = o
        .windows(4)
        .enumerate()
        .skip(4)
        .find(|&(j, w)| w == [0x76, 0x11, 0x11, 0x11] && u32_at(j + 8) == Some(0x60))
        .map(|(j, _)| j - 4)
        .ok_or("no level block")?;
    let n = u32_at(s + 0x14).ok_or("level block too short")?;
    if n == 0 || n > MAX_LEVELS {
        return Err(format!("{n} colours, outside 1 to {MAX_LEVELS}"));
    }
    if o.len() < level_colour(s, n + 1) + 0x10 {
        return Err(format!("{n} colours do not fit the block"));
    }
    Ok((s, n))
}

/// Origin's tick direction code: 0 none, 1 in, 2 out, 3 both. Proof: the default template of
/// Origin 2018 and later (left and bottom axes only, ticks out) stores 2 on the shown sides
/// (`15275780__23_11_21_Exp_3_CO_Ead_400mV.opju` jCOvsE); the boxed template of older versions,
/// ticks pointing in on all four sides, stores 1 (`14919799__2025_02_25_Cr_Paper_...` Graph5).
fn tick_dir(code: u8) -> TickDir {
    match code & 3 {
        0 => TickDir::None,
        1 => TickDir::In,
        2 => TickDir::Out,
        _ => TickDir::Both,
    }
}

/// The axis line of one side from its record (3 near, 5 far; liborigin's `formatAxis[i]`): byte
/// 0x26 is zero when the line and its ticks are hidden, bits 4 and 5 of byte 0x25 are the major
/// tick direction and bits 6 and 7 the minor one. `None` when the list does not have the record.
fn axis_line(params: &[Record], index: usize) -> Option<AxisLine> {
    let r = params.get(index)?;
    let shown = *r.payload.get(0x26)? != 0;
    let code = *r.payload.get(0x25)?;
    Some(AxisLine {
        shown,
        major: tick_dir(code >> 4),
        minor: tick_dir(code >> 6),
    })
}

/// The lines of an axis's own side and of the opposite side; the model's defaults (a full box,
/// ticks out on the axis's side) when the records are missing.
fn axis_lines(params: &[Record], side: AxisSide) -> (AxisLine, AxisLine) {
    let far = matches!(side, AxisSide::Top | AxisSide::Right);
    let (own, other) = if far { (5, 3) } else { (3, 5) };
    let d = Axis::default();
    (
        axis_line(params, own).unwrap_or(d.line),
        axis_line(params, other).unwrap_or(d.opposite),
    )
}

/// Fixed decimals of the tick labels of the side an axis is drawn on: when bit 0x80 of byte
/// 0x25 of record 2 or 4 is set ("set decimal places"), the low nibble of byte 0x26; otherwise
/// Origin chooses. Proof: `0.00 0.20 ... 1.00` on the y axis of
/// `17948755__ALD_Growth_rate.opju` Graph1 stores `b0 42`, `0.0 1.0 ... 4.0` on both axes of
/// `14919799__2025_02_25_Cr_Paper_...` Graph5 store `80 41`, and `100 150 200` on the x axis of
/// `15300633__Carbon_Trends_Paper_Data.opju` Graph8 store `00 41` (the count kept, not set).
fn label_decimals(params: &[Record], side: AxisSide) -> Option<u8> {
    let index = if matches!(side, AxisSide::Top | AxisSide::Right) {
        4
    } else {
        2
    };
    let r = &params.get(index)?.payload;
    let set = r.get(0x25)? & 0x80 != 0;
    set.then_some(r.get(0x26)? & 0x0F)
}

/// How the tick labels of the side an axis is drawn on write their numbers: bits 4 to 6 of
/// byte 0x25 of record 2 or 4 (Origin's "Display"). 0 decimal, 1 scientific, 2 engineering, 3
/// decimal with thousands separators; `Err` with the code for another value. Proof, against the
/// thumbnails: 0 on the log x axes of `19055200__All_Other_Data_All_Other_Figures_.opju` Graph6
/// ("10", "100") and 1 on those of its Graph16 (`10⁰ 10¹ ... 10⁴`); 1 on the y axis of
/// `18551232__THx-CNx-paper_fsTAS_data_published_2026-02_ZENODO_v1.0.opju` Graph2 ("5.0×10⁻³"),
/// 2 on that of `21496582__Fig._3h.opju` Graph14 ("60.0k"), 3 on that of `20995634__Fig2.opju`
/// Graph2 ("-250,000").
fn label_notation(params: &[Record], side: AxisSide) -> std::result::Result<Notation, u8> {
    let index = if matches!(side, AxisSide::Top | AxisSide::Right) {
        4
    } else {
        2
    };
    let Some(b) = params.get(index).and_then(|r| r.payload.get(0x25)) else {
        return Ok(Notation::Decimal);
    };
    // Tick label type 3 (low nibble, see `Decoder::categorical_column`) is a date; the low
    // nibble of 0x26 its format. 0 is "2023/7/27" (`24531040__09_doksuri.opju` and
    // `24531040__10_haikui.opju` Graph1, 2, 8: Windows' short date of the author), 3 "6/1"
    // (`23487298__FA_AA_FIRST_SECOND.opju` TRHsummer and 10 more, weekly ticks 6/1, 6/8,
    // ...); others are reported as 0x30 plus the format.
    if b & 0x0F == 3 {
        let format = params
            .get(index)
            .and_then(|r| r.payload.get(0x26))
            .map_or(0, |f| f & 0x0F);
        return match format {
            0 => Ok(Notation::DateYearMonthDay),
            3 => Ok(Notation::DateMonthDay),
            f => Err(0x30 + f),
        };
    }
    match (b >> 4) & 7 {
        0 => Ok(Notation::Decimal),
        1 => Ok(Notation::Scientific),
        2 => Ok(Notation::Engineering),
        3 => Ok(Notation::DecimalThousands),
        // `24104431__Agg-SSDPRollout_Fig7.opju` Graph3: "1.14E+9" to "4.50E+9" on x and
        // "2.66E+9" to "5.56E+9" on y, 0x25 = 0xC0 and two fixed decimals.
        4 => Ok(Notation::ScientificE),
        other => Err(other),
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

/// The tick label record of the side an axis is drawn on: 4 on the far side, else 2.
fn label_record(params: &[Record], side: AxisSide) -> Option<&Record> {
    let far = matches!(side, AxisSide::Top | AxisSide::Right);
    params.get(if far { 4 } else { 2 })
}

/// Font size of the tick labels of the side an axis is drawn on: liborigin's
/// `tickAxis[i].fontSize`, the i16 at 0x15 of record 2 (near side) or 4 (far side). `0` when the
/// record is missing or the value is not a plausible size.
fn label_size(params: &[Record], side: AxisSide) -> f64 {
    let index = if matches!(side, AxisSide::Top | AxisSide::Right) {
        4
    } else {
        2
    };
    params
        .get(index)
        .and_then(|r| Fields::new(r, "tick labels").i16(0x15).ok())
        .filter(|v| (1..=500).contains(v))
        .map_or(0.0, f64::from)
}

/// The widths of an axis's own line and of the opposite one: the u16 at 0x15 of record 3 (near
/// side) and 5 (far side) in 1/500 pt, as a grid line's; `None` for a record without it. Proof
/// against the thumbnails, measured on 43 graphs: Origin draws the top line of
/// `20181598__IV.opju` Graph1 3.15 pt wide where record 5 stores 3, and the medians of drawn
/// and stored width agree within 5 % on both sides.
fn line_widths(params: &[Record], side: AxisSide) -> (Option<f64>, Option<f64>) {
    let far = matches!(side, AxisSide::Top | AxisSide::Right);
    let (own, other) = if far { (5, 3) } else { (3, 5) };
    let at = |index: usize| {
        let r = params.get(index)?;
        let v = Fields::new(r, "axis line").u16(0x15).ok()?;
        Some(f64::from(v) / 500.0)
    };
    (at(own), at(other))
}

/// Angle of the tick labels: the i16 at 0x13 of the same record, in tenths of a degree,
/// counter-clockwise (`17948755__Data_and_Graphs.opju` 3400, drawn falling by 20 degrees;
/// `18760052__thesis.opju` 450, rising by 45). -12345 is stored for the automatic angle.
fn label_rotation(params: &[Record], side: AxisSide) -> f64 {
    let index = if matches!(side, AxisSide::Top | AxisSide::Right) {
        4
    } else {
        2
    };
    params
        .get(index)
        .and_then(|r| Fields::new(r, "tick labels").i16(0x13).ok())
        .filter(|v| (-3600..=3600).contains(v))
        .map_or(0.0, |v| f64::from(v) / 10.0)
}

/// One family of grid lines of an axis, from the axis parameter list: record 0 is the minor grid
/// and record 1 the major grid (liborigin's `minorGrid` and `majorGrid`). Byte 0x26 is zero when
/// the lines are hidden (`0x40` is the only other value seen: 92 of 1 946 axes in every sixth
/// corpus file), byte 0x0F the colour's palette index, byte 0x12 the line style code and the
/// u16 at 0x15 the width in 1/500 pt (250 is 0.5 pt, the stored default gray 19, solid).
fn grid_line(params: &[Record], index: usize) -> GridLine {
    let d = GridLine::default();
    let Some(r) = params.get(index) else {
        return d;
    };
    let f = Fields::new(r, "grid lines");
    let (Ok(shown), Ok(c), Ok(style), Ok(w)) = (f.u8(0x26), f.u8(0x0F), f.u8(0x12), f.u16(0x15))
    else {
        return d;
    };
    GridLine {
        shown: shown != 0,
        color: palette(c).unwrap_or(d.color),
        style: style.min(7),
        width: f64::from(w) / 500.0,
    }
}

/// The major tick length of the axis line of the side an axis is drawn on: the u16 at 0x4A of
/// record 3 (near side) or 5 (far side) divided by 10, as liborigin's `majorTickLength`; `0` for
/// a record without the field and for a stored 0 (the corpus stores 0 beside ticks that point
/// out, which Origin cannot draw as nothing: kept as "not set", the default length).
fn tick_length(params: &[Record], side: AxisSide) -> f64 {
    let index = if matches!(side, AxisSide::Top | AxisSide::Right) {
        5
    } else {
        3
    };
    params
        .get(index)
        .filter(|r| r.payload.len() > 0x4B)
        .and_then(|r| Fields::new(r, "axis line").u16(0x4A).ok())
        .map_or(0.0, |v| f64::from(v) / 10.0)
}

/// Origin numbers the plots a legend names (`\l(n)`, `%(n)`, `\l(L.n)`) by the layer's curves,
/// error bars and plots the model cannot hold included; the model's [`Layer::plots`] leave
/// those out. Rewrites each plain number to the model's numbering (both from 1) and returns the
/// Origin numbers that name no model plot. A line that names such a plot is left out: its plot
/// is not drawn, so neither is its entry (rewriting it to `\l(0)` left sample-less lines with an
/// unresolved name, 113 of them in one .opju legend of 15300633, whose box plots are skipped).
/// A line with several samples loses only the entries of those plots: `21362841__PPMS` Graph2
/// writes "\l(3) F30 \l(4) %(4)" with plot 4 hidden, and Origin shows F30.
/// References that are not numbers (`%(?X)`) are left as they are.
pub(crate) fn renumber_legend(
    text: &str,
    li: usize,
    maps: &[Vec<Option<usize>>],
) -> (String, Vec<String>) {
    let mut out = String::with_capacity(text.len());
    let mut lost = Vec::new();
    for line in text.split_inclusive('\n') {
        let start = out.len();
        let mut dropped_end = false;
        for part in legend_entries(line) {
            let (kept, part_lost) = renumber_line(part, li, maps);
            dropped_end = !part_lost.is_empty();
            if !dropped_end {
                out.push_str(&kept);
            }
            lost.extend(part_lost);
        }
        if dropped_end && out.len() > start {
            out.push_str(&line[line.trim_end_matches(['\r', '\n']).len()..]);
        }
    }
    (out, lost)
}

/// `3 hidden plots (4, 5, 9)`, at most six of them by number.
fn plots_named(numbers: &[String], what: &str) -> String {
    let n = numbers.len();
    let mut list = numbers[..n.min(6)].join(", ");
    if n > 6 {
        list.push_str(", ...");
    }
    format!("{n} {what} plot{} ({list})", if n == 1 { "" } else { "s" })
}

/// The entries of a legend line: it is cut before every sample `\l(` but the first, where
/// the sample is not inside another command's parentheses.
fn legend_entries(line: &str) -> Vec<&str> {
    let b = line.as_bytes();
    let mut depth = 0usize;
    let mut samples = 0;
    let mut out = Vec::new();
    let mut from = 0;
    for (i, &c) in b.iter().enumerate() {
        match c {
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            b'\\' if depth == 0 && matches!(b.get(i + 1..i + 3), Some(b"l(" | b"L(")) => {
                samples += 1;
                if samples > 1 {
                    out.push(&line[from..i]);
                    from = i;
                }
            }
            _ => {}
        }
    }
    out.push(&line[from..]);
    out
}

fn renumber_line(text: &str, li: usize, maps: &[Vec<Option<usize>>]) -> (String, Vec<String>) {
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

/// The x value of a line object (annotation kind 0x32) that stands vertically: its begin and
/// end x, doubles at 0x20 and 0x28 of block 1 (liborigin's `line.begin.x`, `line.end.x`), when
/// they are equal and finite. Proof: `13959907__NF_GapRadDam_Data.opju` Fig6b_Rh_Rh3d, whose
/// `vline3` stores 312.806 twice and whose label `vline3Text` Origin already wrote as
/// "312.8 eV"; the five other vlines sit where the thumbnail draws their dotted lines.
fn vertical_line_x(block1: &[u8]) -> Option<f64> {
    let at = |o: usize| {
        block1
            .get(o..o + 8)
            .map(|b| f64::from_le_bytes(b.try_into().unwrap_or([0; 8])))
    };
    let (a, b) = (at(0x20)?, at(0x28)?);
    (a.is_finite() && a == b).then_some(a)
}

/// Replaces `$(@D,D0)`, LabTalk's current date in the short date format, with the day the
/// graph window was made (header `f64` 0x73). Origin writes the day of drawing, and its stored
/// thumbnails show that one: `8161216__Deconvolution_sediments.opju` GreenRiverseddecon and
/// Confuciusornisseddecon were made on 17 May 2023 and changed in July, Sinornithosaurusseddecon
/// was made on the 18th, and their thumbnails read 17/05, 17/05 and 18/05/2023. The order of
/// day and month is that of the computer that drew it (`19114867__Urbach` reads 12/9/2025), so
/// the date is written year first. Without a date the variable stays.
fn dated(text: &str, day: Option<f64>) -> String {
    match day.and_then(exodus_model::civil_date) {
        Some((y, m, d)) => text.replace("$(@D,D0)", &format!("{y:04}-{m:02}-{d:02}")),
        None => text.to_string(),
    }
}

/// Replaces Origin's label variables `$(name.x)` and `$(name.x, fmt)` that name a vertical line
/// object of the layer with its x value, written as `fmt` says: `x` or `y` (and none) as 4
/// significant digits without trailing zeros, `*n` as `n` significant digits, `.n` with `n`
/// decimals. Returns the text and the variables left as they were. Proof of the `x` format:
/// the six vlines of `13959907__NF_GapRadDam_Data.opju` Fig6b_Rh_Rh3d at 307.2003, 308.1002,
/// 309.0, 311.8998, 312.8065 and 313.8014 are labelled "307.2", "308.1", "309" (its label
/// appends ".0" itself: `$(vline4.x, x).0 eV`), "311.9", "312.8" and "313.8".
fn substitute_values(text: &str, vlines: &[(String, f64)]) -> (String, Vec<String>) {
    let mut out = String::with_capacity(text.len());
    let mut unresolved = Vec::new();
    let mut rest = text;
    while let Some(p) = rest.find("$(") {
        out.push_str(&rest[..p]);
        let tail = &rest[p..];
        let Some(close) = tail.find(')') else {
            rest = tail;
            break;
        };
        let whole = &tail[..=close];
        let body = &tail[2..close];
        let (expr, fmt) = match body.split_once(',') {
            Some((e, f)) => (e.trim(), f.trim()),
            None => (body.trim(), ""),
        };
        // `.x1` and `.x2` are the line's two ends, the same x for a vertical line:
        // `21372558__电荷分布Z-q.opju` Graph2 labels `$(vline.x1, x)` "5.5" and
        // `$(vline1.x1, x)` "18", the lines' x.
        let value = [".x", ".X", ".x1", ".X1", ".x2", ".X2"]
            .iter()
            .find_map(|s| expr.strip_suffix(s))
            .and_then(|n| vlines.iter().find(|(v, _)| v.eq_ignore_ascii_case(n)))
            .map(|(_, x)| *x);
        match value.and_then(|v| format_value(v, fmt)) {
            Some(s) => out.push_str(&s),
            None => {
                out.push_str(whole);
                unresolved.push(whole.to_string());
            }
        }
        rest = &tail[close + 1..];
    }
    out.push_str(rest);
    (out, unresolved)
}

/// A number in one of Origin's label variable formats (see [`substitute_values`]); `None` for
/// a format not known.
fn format_value(v: f64, fmt: &str) -> Option<String> {
    let significant = |n: usize| {
        let n = n.clamp(1, 17);
        let s = format!("{:.*e}", n - 1, v);
        let parsed: f64 = s.parse().ok()?;
        Some(format!("{parsed}"))
    };
    match fmt {
        "" | "x" | "X" | "y" | "Y" => significant(4),
        f if f.starts_with('*') => significant(f[1..].parse().ok()?),
        f if f.starts_with('.') => {
            let d: usize = f[1..].parse().ok()?;
            Some(format!("{v:.*}", d.min(17)))
        }
        _ => None,
    }
}

/// A comma between two digits as a decimal point, for the factors and formulas of a project
/// that writes decimal commas: `18746519__source data.opju` Graph28 stores `1,299` and labels
/// 0 to 200 over 0 to 259.8, Graph7 `0,000001` and labels 0 to 20 over 0 to 2E-5.
fn comma_decimals(text: &str) -> String {
    let c: Vec<char> = text.chars().collect();
    let digit = |i: usize| c.get(i).is_some_and(char::is_ascii_digit);
    c.iter()
        .enumerate()
        .map(|(i, &ch)| {
            if ch == ',' && i > 0 && digit(i - 1) && digit(i + 1) {
                '.'
            } else {
                ch
            }
        })
        .collect()
}

/// The multiple `m` of a tick label formula that is `m` times x (Origin's tick label display
/// "Formula", the `FL`, `FB`, `FT`, `FR` annotation's block 1): the formula split at its
/// top-level `*` and `/` has `x` as one factor, taken alone, and numbers or number expressions
/// as the others: `1000*x` is 1000, `x/0.006` is 1/0.006, `x/60*7` is 7/60, `-x` is -1, `x` is 1.
/// `None` for any other formula (`x-1.7`, `1239.8/x`, `exp(x)`). Proof:
/// `17948755__Data_and_Graphs.opju` Figure7c stores `x/1000` beside data in mV and labels the
/// axis 0.0 to 1.0; `22106814__All_Data_and_Graphs.opju` Graph7 `x/0.006` labels -2 to 2 where
/// the data run from -0.012 to 0.012; `6623361__6623361_Dataset_2022.165847.opju` Graph6a
/// `x/60*7` labels 0, 35, ... 210 at 0, 300, ... 1800 s; `24349047` Graph3 `3*x` 150 to 600
/// at 50 to 200.
fn label_formula_multiple(text: &str) -> Option<f64> {
    let t: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r.to_string()),
        None => (false, t),
    };
    let mut parts: Vec<(char, String)> = Vec::new();
    let (mut depth, mut cur, mut op) = (0i32, String::new(), '*');
    for c in t.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth == 0 && (c == '*' || c == '/') {
            parts.push((op, std::mem::take(&mut cur)));
            op = c;
        } else {
            cur.push(c);
        }
        if depth < 0 {
            return None;
        }
    }
    parts.push((op, cur));
    let is_x = |p: &str| p.eq_ignore_ascii_case("x");
    // x exactly once, as a factor, never divided by.
    if parts.iter().filter(|(_, p)| is_x(p)).count() != 1
        || parts.iter().any(|(o, p)| is_x(p) && *o == '/')
    {
        return None;
    }
    let mut m = if neg { -1.0 } else { 1.0 };
    for (o, p) in &parts {
        if is_x(p) {
            continue;
        }
        if p.contains(['x', 'X']) {
            return None;
        }
        let v = eval_factor(p)?;
        m = if *o == '/' { m / v } else { m * v };
    }
    (m.is_finite() && m != 0.0).then_some(m)
}

/// The tick label formula of the side whose factor annotation is `name` (`FL` beside `OL`), when
/// it is one that [`Decoder::factor`] does not take as a multiple.
fn label_formula(texts: &LayerTexts, name: &str) -> Option<String> {
    let (text, _) = texts.factor(&format!("F{}", name.strip_prefix('O')?))?;
    let text = text.trim();
    (label_formula_multiple(text).is_none() && exodus_model::formula::parses(text))
        .then(|| text.to_string())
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

/// A text's start point on the page (the top-left corner of the text before rotation) from its
/// rectangle: the rectangle holds the rotated text, so a text read upwards starts at the
/// rectangle's bottom-left corner. Angles between the quarter turns use the nearest one.
fn text_anchor(rect: [f64; 4], rotation: f64) -> (f64, f64) {
    let [l, t, r, b] = rect;
    match (rotation.rem_euclid(360.0) / 90.0).round() as i64 % 4 {
        1 => (l, b),
        2 => (r, b),
        3 => (r, t),
        _ => (l, t),
    }
}

/// Origin symbol shape index to the model. LabPlot's importer and the curve types agree on
/// these: line plots always store 0, and LabPlot draws no symbol for 0. 11 to 14 (numbers,
/// letters) have no model equivalent.
pub(crate) fn symbol_of(code: u8) -> Option<Symbol> {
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
    /// Names, once per graph and id, a font that is drawn in the default one instead.
    fn unknown_font(&mut self, offset: usize, gname: &str, id: u16) {
        let message = format!("font number {id} is not known; drawn in the default font");
        if !self
            .font_warnings
            .iter()
            .any(|w| w.subject == gname && w.message == message)
        {
            self.font_warnings.push(crate::Warning {
                severity: Severity::Gap,
                offset,
                subject: gname.to_string(),
                message,
            });
        }
    }

    /// A text annotation's text, rectangle, size, rotation and colour. Liborigin's fields: the
    /// rectangle at 0x03 of the header and the colour at 0x33, the rotation (tenths of a
    /// degree) at 0x02 and the font size (points) at 0x04 of the first block.
    fn raw_text(&mut self, a: &AnnotationRec, gname: &str) -> Result<Option<RawText>> {
        let Block2::Data(r) = &a.block2 else {
            return Ok(None);
        };
        let h = Fields::new(&a.header, "text header");
        let b1 = Fields::new(&a.block1, "text block");
        let rect = crate::layout::rect(&h, self.layout.as_ref())?;
        let size = b1.u8(0x04).map_or(0.0, f64::from);
        let rotation = b1.i16(0x02).map_or(0.0, |v| f64::from(v) / 10.0);
        let color = match h.bytes(0x33, 4).ok().map(colour) {
            Some(Colour::Rgb(c)) => c,
            _ => Rgba::default(),
        };
        let color_auto = h.u8(0x33).is_ok_and(|b| b == 0xF7);
        let font = crate::font::id_at(&a.block1.payload, crate::font::TEXT_ID);
        if let Some(id) = crate::font::unknown(&a.block1.payload, crate::font::TEXT_ID) {
            self.unknown_font(a.header.offset, gname, id);
        }
        let end = r
            .payload
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(r.payload.len());
        let bytes = &r.payload[..end];
        if crate::fontcp::may_be_double_byte(bytes) && std::str::from_utf8(bytes).is_err() {
            self.warn(
                a.header.offset,
                gname,
                "text may be in a double-byte code page (GBK, Shift-JIS, Big5) the file does not declare; decoded as Windows-1252, bytes kept",
            );
        }
        Ok(Some(RawText {
            text: crate::fontcp::decode_annotation_text(self.cp, bytes),
            rect,
            size,
            rotation,
            color,
            font: crate::font::of_id(font),
            color_auto,
            on_page: h.u8(0x28).is_ok_and(|v| v & 0x0F == 1),
            // The box's fill is seen through by header 0x6F, its outline and the text are not
            // (`20412964__FIGURE 1.opju` Graph6: 80, pale blue banners with black outline and
            // text; `17948755__Material_characterization.opju` Figure3a, the pale yellow region).
            frame: text_frame(&a.block1.payload).map(|mut f| {
                let t = h.u8(0x6F).ok().filter(|&t| t <= 100).unwrap_or(0);
                f.fill = f.fill.map(|c| c.seen_through(t));
                f
            }),
            uid: h.u32(0x67).ok(),
            sample: self
                .legend_samples
                .get(&a.header.offset)
                .copied()
                .unwrap_or_default(),
        }))
    }

    /// A picture or formula on a graph, at its header rectangle in page units, as for texts.
    /// What it holds that is not drawn is named.
    fn picture_object(
        &mut self,
        a: &AnnotationRec,
        what: &str,
        name: &str,
        gname: &str,
        out: &mut Vec<([f64; 4], crate::picture::Content)>,
    ) {
        let h = Fields::new(&a.header, "picture header");
        let rect = [0x03, 0x05, 0x07, 0x09].map(|o| h.i16(o).map_or(f64::NAN, f64::from));
        let content = match &a.block2 {
            // A formula's SVG names no colour of its own, and Origin's preview shows black
            // where header 0x33 says red (`20328786__DATASET SOLMAT` Graph2).
            Block2::Data(r) => crate::picture::read(&r.payload),
            Block2::Group { .. } => Err("its contents are a group, not a picture".into()),
        };
        match content {
            Ok(_)
                if !(rect.iter().all(|v| v.is_finite())
                    && rect[2] > rect[0]
                    && rect[3] > rect[1]) =>
            {
                self.warn(
                    a.header.offset,
                    gname,
                    format!("{what} {name:?} not drawn: its rectangle is empty"),
                );
            }
            Ok(content) => out.push((rect, content)),
            Err(why) => self.warn(
                a.header.offset,
                gname,
                format!("{what} {name:?} not drawn: {why}"),
            ),
        }
    }

    /// A `Polygon` as one filled and outlined shape, a `Polyline` and a `Bracket` (leg, bar,
    /// leg) as straight pieces.
    fn polygon(
        &mut self,
        a: &AnnotationRec,
        gname: &str,
    ) -> std::result::Result<Vec<RawShape>, String> {
        let Block2::Data(r) = &a.block2 else {
            return Err("its contents are a group".into());
        };
        let p = if r.payload.first() == Some(&0x67) {
            let b = crate::graph_poly::bracket(&r.payload)?;
            let [(x1, y1), (x2, y2)] = b.feet;
            crate::graph_poly::Poly {
                width: b.width,
                style: b.style,
                colour: b.colour,
                fill: None,
                points: vec![(x1, y1), (x1, b.level), (x2, b.level), (x2, y2)],
                heads: [(0, 0, 0); 2],
            }
        } else {
            crate::graph_poly::parse(&r.payload)?
        };
        let h = Fields::new(&a.header, "drawn object header");
        let attach = h.u8(0x28).map_err(|_| "header too short".to_string())? & 0x0F;
        let anchor = match attach {
            0 => Anchor::Frame,
            1 => Anchor::Page,
            2 => Anchor::Data,
            other => return Err(format!("attachment code {other} not known")),
        };
        let transparency = h.u8(0x6F).ok().filter(|&t| t <= 100).unwrap_or(0);
        let shade = |c: [u8; 4]| match colour(&c) {
            Colour::Rgb(c) => {
                let alpha = u16::from(100 - transparency) * u16::from(c.3) / 100;
                Some(Rgba(c.0, c.1, c.2, alpha as u8))
            }
            _ => None,
        };
        let dash = match dash_pattern(p.style) {
            Some(units) => units.iter().map(|u| u * p.width.max(0.5)).collect(),
            None => {
                self.warn(
                    a.header.offset,
                    gname,
                    format!("drawn object line style {} not known; drawn solid", p.style),
                );
                Vec::new()
            }
        };
        let shape = |kind, ends, color, fill, points| RawShape {
            kind,
            ends: Some(ends),
            rect: [0.0; 4],
            color,
            width: p.width,
            dash: dash.clone(),
            fill,
            begin: ArrowHead::None,
            end: ArrowHead::None,
            on_page: attach == 1,
            points,
        };
        let color = shade(p.colour);
        // White on white draws nothing, yet `19533297__BandAlignment` Graph12 shows its three
        // such polygons as an olive and red slab: where those colours are is not known.
        let white = |c: Option<Rgba>| c.is_some_and(|c| (c.0, c.1, c.2) == (255, 255, 255));
        if white(color) && p.fill.is_some_and(|f| white(shade(f))) {
            return Err("its colours are not decoded".into());
        }
        Ok(match p.fill {
            Some(fill) => vec![shape(
                ShapeKind::Polygon,
                (anchor, p.points[0], p.points[0]),
                color,
                shade(fill),
                p.points.clone(),
            )],
            None => {
                let mut lines: Vec<RawShape> = p
                    .points
                    .windows(2)
                    .map(|w| {
                        shape(
                            ShapeKind::Line,
                            (anchor, w[0], w[1]),
                            color,
                            None,
                            Vec::new(),
                        )
                    })
                    .collect();
                let [begin, end] = p.heads.map(|(code, w, l)| {
                    let (width, length) = (head_size(w), head_size(l));
                    match code {
                        0 => Ok(ArrowHead::None),
                        1 => Ok(ArrowHead::Filled { width, length }),
                        2 => Ok(ArrowHead::Chevron { width, length }),
                        3 => Ok(ArrowHead::Open { width, length }),
                        7 => Ok(ArrowHead::Bar { width }),
                        other => Err(format!("arrow head {other} not known")),
                    }
                });
                let (begin, end) = (begin?, end?);
                if let Some(first) = lines.first_mut() {
                    first.begin = begin;
                }
                if let Some(last) = lines.last_mut() {
                    last.end = end;
                }
                lines
            }
        })
    }

    /// A line or arrow (annotation kind 0x22, and 0x32 for the vertical and horizontal lines of
    /// the peak tools), or a rectangle or ellipse (0x21, and 0x31 for the integration range of
    /// the peak tools). `Ok(None)` for an object that draws nothing; `Err` says why one is not
    /// drawn. The fields, each checked against Origin's thumbnails:
    ///
    /// | Field | Where | Proof |
    /// | --- | --- | --- |
    /// | Attachment | header 0x28, low nibble: 0 layer frame, 1 page, 2 axis scales | `22643708__AlGaAs_data.opju` figure3a: the dashed line at y = 0 stores 2 and 109.02 to 151.04, 0 to 0 |
    /// | Line ends | block 1 f64 0x20 and 0x28 (x), 0x40 and 0x48 (y): axis values when attached to the scales, fractions of the page when attached to it, else fractions of the layer frame, each from the top-left corner | `22937353__AchE_docking.opju` Graph33: `Line21` (frame) 0.4876 to 0.8616 of the frame's 484 units from 179 is its rectangle 415 to 596; `Line2` (page) 0.3724 to 0.8096 of the 709 wide page is 264 to 574 |
    /// | Colour | header 0x33, as other colours; `fc` no outline | figure4a: blue (3) and orange (0x0e) arrows |
    /// | Line width, style | block 1 u16 0x13 / 500 pt, byte 0x12 as the plot line styles (lines); u16 0x05 / 500, byte 0x08 (rectangles) | figure3a: 750 and style 1, a 1.5 pt dashed line |
    /// | Arrow heads | block 1 u32 0x60 (begin) and 0x6C (end): 0 none, 1 filled, 3 open, 7 bar; width u32 0x64 and 0x70, length 0x68 and 0x74, each / 500 pt | `19055200__All_Other_Data_All_Other_Figures_.opju` Graph21 (3, open arrows), `22106814__All_Data_and_Graphs.opju` Graph24 (7 at both ends: bars) |
    /// | Shape | block 1 byte 0x00: 0 rectangle, 2 ellipse | `19342723___Supplementary_Material_Origin.opju` Graph4 `Circle19` and `Rect29` |
    /// | Fill | block 1 0x42, a colour field; `fc ff ff ff` none | `13959907__NF_GapRadDam_Data.opju` Graph21: light yellow (0x14) integration range |
    /// | Transparency | header 0x6F, percent | `21819240__Raman_data.opju` Graph1: 80, its blue, green and orange bands are pale |
    fn raw_shape(
        &mut self,
        a: &AnnotationRec,
        kind: u8,
        gname: &str,
    ) -> std::result::Result<Option<RawShape>, String> {
        let h = Fields::new(&a.header, "drawn object header");
        let b = &a.block1.payload;
        let short = |what: &str| format!("{what} beyond its {} bytes", b.len());
        let rect = crate::layout::rect(&h, self.layout.as_ref())
            .map_err(|_| "header too short for its rectangle".to_string())?;
        let attach = h.u8(0x28).map_err(|_| "header too short".to_string())? & 0x0F;
        if attach > 2 {
            return Err(format!("attachment code {attach} not known"));
        }
        let colour_at = |bytes: Option<&[u8]>| match bytes.map(colour) {
            Some(Colour::Rgb(c)) => Some(c),
            _ => None,
        };
        let u16_at = |o: usize| b.get(o..o + 2).map(|x| u16::from_le_bytes([x[0], x[1]]));
        let u32_at = |o: usize| {
            b.get(o..o + 4)
                .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]))
        };
        let f64_at = |o: usize| {
            b.get(o..o + 8)
                .map(|x| f64::from_le_bytes(x.try_into().unwrap_or([0; 8])))
        };
        let transparency = h.u8(0x6F).ok().filter(|&t| t <= 100).unwrap_or(0);
        let seen_through = |c: Rgba| c.seen_through(transparency);
        let line = matches!(kind, 0x22 | 0x32);
        // An outline stays opaque around its pale fill (`22932706__fig.6.opju` Graph2, a dashed
        // box); a line has nothing else to fade (`19533297__BandAlignment.opju` Graph6), and the
        // outline of a box of the second family fades with it (`20848516__raw data.opju`
        // Graph2: at 90 % the preview shows the pale fill and no black edge).
        let fades = line || kind == 0x31;
        let color =
            colour_at(h.bytes(0x33, 4).ok()).map(|c| if fades { seen_through(c) } else { c });
        let (width_at, style_at) = if line { (0x13, 0x12) } else { (0x05, 0x08) };
        let width = f64::from(u16_at(width_at).ok_or_else(|| short("line width"))?) / 500.0;
        let style = *b.get(style_at).ok_or_else(|| short("line style"))?;
        let dash = match dash_pattern(style) {
            Some(units) => units.iter().map(|u| u * width.max(0.5)).collect(),
            None => {
                self.warn(
                    a.header.offset,
                    gname,
                    format!("drawn object line style {style} not known; drawn solid"),
                );
                Vec::new()
            }
        };
        if !line {
            let shape = *b.first().ok_or_else(|| short("shape"))?;
            let kind = match shape {
                0 => ShapeKind::Rectangle,
                2 => ShapeKind::Ellipse,
                other => return Err(format!("shape code {other} not known")),
            };
            let fill = colour_at(b.get(0x42..0x46)).map(seen_through);
            return Ok(Some(RawShape {
                kind,
                ends: None,
                rect,
                color,
                width,
                dash,
                fill,
                begin: ArrowHead::None,
                end: ArrowHead::None,
                on_page: attach == 1,
                points: Vec::new(),
            }));
        }
        let ends = [0x20, 0x28, 0x40, 0x48].map(|o| f64_at(o).unwrap_or(f64::NAN));
        if ends.iter().any(|v| !v.is_finite()) {
            return Err("line ends not stored as finite numbers".into());
        }
        let anchor = match attach {
            1 => Anchor::Page,
            2 => Anchor::Data,
            _ => Anchor::Frame,
        };
        let mut head = |at: usize| {
            let (Some(code), Some(w), Some(l)) = (u32_at(at), u32_at(at + 4), u32_at(at + 8))
            else {
                return ArrowHead::None;
            };
            let (w, l) = (head_size(w), head_size(l));
            match code {
                0 => ArrowHead::None,
                1 => ArrowHead::Filled {
                    width: w,
                    length: l,
                },
                2 => ArrowHead::Chevron {
                    width: w,
                    length: l,
                },
                3 => ArrowHead::Open {
                    width: w,
                    length: l,
                },
                7 => ArrowHead::Bar { width: w },
                other => {
                    self.warn(
                        a.header.offset,
                        gname,
                        format!("arrow head {other} not known; drawn filled"),
                    );
                    ArrowHead::Filled {
                        width: w,
                        length: l,
                    }
                }
            }
        };
        let begin = head(0x60);
        let end = head(0x6C);
        Ok(Some(RawShape {
            kind: ShapeKind::Line,
            ends: Some((anchor, (ends[0], ends[2]), (ends[1], ends[3]))),
            rect,
            color,
            width,
            dash,
            fill: None,
            begin,
            end,
            on_page: attach == 1,
            points: Vec::new(),
        }))
    }

    fn layer_texts(&mut self, layer: &LayerRec, gname: &str) -> Result<LayerTexts> {
        let mut all = Vec::new();
        flat(&layer.annotations, &mut all);
        let mut out = LayerTexts::default();
        for a in all {
            let name = self.annotation_name(a)?;
            if name == "_Z_AXIS_VAR" {
                out.ternary = true;
            }
            let h = Fields::new(&a.header, "annotation header");
            let kind = h.u8(0x02).unwrap_or(0xFF);
            // Attachment byte: bit 0x10 marks an annotation that is not shown (hidden titles
            // store 0x32, hidden page buttons 0x11).
            let hidden = h.u8(0x28).is_ok_and(|b| b & 0x10 != 0);
            // The label a straight line carries (`vline.x1` names `vline1Text`'s line) is not
            // shown when bit 0 of its block's byte 0x19 is set: `22852285` Stepped graphs and
            // `21372558` Graph2 show none in their previews, `19114867__Urbach` Graph2 and
            // `14780459` Graph9, with the bit clear, show theirs.
            let line_label =
                name.ends_with("Text") && (name.starts_with("vline") || name.starts_with("hline"));
            if line_label && a.block1.payload.get(0x19).is_some_and(|b| b & 1 != 0) {
                continue;
            }
            // The axis dialog's reference lines of an `.opj`: named objects whose bytes are
            // not decoded (`5004700__3._Figure_4BC.opj`).
            if (name.starts_with("RLX") || name.starts_with("RLY")) && !hidden && !self.opju {
                self.warn(
                    a.header.offset,
                    gname,
                    format!("reference line {name} of the axis dialog is not drawn"),
                );
            }
            match name.as_str() {
                "XB" | "XT" | "YL" | "YR" => {
                    let h = Fields::new(&a.header, "annotation header");
                    // 0x32 marks a title that is not shown.
                    if h.u8(0x28)? == 0x32 {
                        continue;
                    }
                    if let Some(t) = self.raw_text(a, gname)? {
                        let c = (!t.color_auto).then_some(t.color);
                        out.titles.push((name, t.text, t.size, t.rect, c, t.font));
                    }
                }
                n if n.starts_with("_X") && n.ends_with("UserTicks") => {
                    out.user_ticks[0] = Some(self.cp.decode_cstr(&a.block1.payload));
                }
                n if n.starts_with("_Y") && n.ends_with("UserTicks") => {
                    out.user_ticks[1] = Some(self.cp.decode_cstr(&a.block1.payload));
                }
                "OB" | "OT" | "OL" | "OR" | "FB" | "FT" | "FL" | "FR" => {
                    let mut text = self.cp.decode_cstr(&a.block1.payload);
                    if self.decimal_comma {
                        text = comma_decimals(&text);
                    }
                    out.factors.push((name, text, a.block1.offset));
                }
                "ZF" | "ZB" => {}
                _ if matches!(kind, 0x21 | 0x22 | 0x31 | 0x32) => {
                    if kind == 0x32
                        && let Some(x) = vertical_line_x(&a.block1.payload)
                    {
                        out.vlines.push((name.clone(), x));
                    }
                    if !hidden {
                        match self.raw_shape(a, kind, gname) {
                            Ok(Some(sh)) => out.shapes.push(sh),
                            Ok(None) => {}
                            Err(why) => self.warn(
                                a.header.offset,
                                gname,
                                format!("drawn object {name:?} not drawn: {why}"),
                            ),
                        }
                    }
                }
                n if kind == 0x23 && n.starts_with("SPECTRUM") && !hidden => {
                    let h = Fields::new(&a.header, "colour scale header");
                    let rect =
                        [0x03, 0x05, 0x07, 0x09].map(|o| h.i16(o).map_or(f64::NAN, f64::from));
                    if rect.iter().all(|v| v.is_finite()) && out.color_scale.is_none() {
                        let (title, style) = match &a.block2 {
                            Block2::Data(r) => (
                                scale_title(&r.payload)
                                    .map(|b| decode_text(self.cp, b))
                                    .unwrap_or_default(),
                                scale_settings(&r.payload)
                                    .and_then(|s| scale_labels::style(&r.payload, s)),
                            ),
                            Block2::Group { .. } => Default::default(),
                        };
                        out.color_scale = Some(RawScale {
                            rect,
                            title,
                            style,
                            offset: a.header.offset,
                        });
                    }
                }
                // Other objects of this kind hold an embedded picture (EMF, BMP, CVIMG: the inset
                // of XRD Graph4 is an EMF), a worksheet table (14016517 Graph3 `Table5`), a LaTeX
                // image, a bracket or a polygon; none is decoded.
                n if kind == 0x33 && n.starts_with("RectIntegArea") && !hidden => {
                    let got = match &a.block2 {
                        Block2::Data(r) => integration_area(&r.payload),
                        Block2::Group { .. } => Err("no data block".to_string()),
                    };
                    match got {
                        Ok((fill, points)) => out.shapes.push(RawShape {
                            kind: ShapeKind::Polygon,
                            ends: Some((Anchor::Data, points[0], points[points.len() - 1])),
                            rect: [0.0; 4],
                            color: None,
                            width: 0.0,
                            dash: Vec::new(),
                            fill,
                            begin: ArrowHead::None,
                            end: ArrowHead::None,
                            on_page: false,
                            points,
                        }),
                        Err(why) => self.warn(
                            a.header.offset,
                            gname,
                            format!("integrated area {n:?} not drawn: {why}"),
                        ),
                    }
                }
                n if matches!(kind, 0x23 | 0x33)
                    && !hidden
                    && matches!(embedded_kind(n), Some("polygon" | "bracket")) =>
                {
                    match self.polygon(a, gname) {
                        Ok(shapes) => out.shapes.extend(shapes),
                        Err(why) => {
                            let what = embedded_kind(n).unwrap_or("polygon");
                            self.warn(
                                a.header.offset,
                                gname,
                                format!("{what} {n:?} not drawn: {why}"),
                            );
                        }
                    }
                }
                n if matches!(kind, 0x23 | 0x33)
                    && !hidden
                    && n.trim_end_matches(|c: char| c.is_ascii_digit()) == "CVIMG" =>
                {
                    self.picture_object(a, "embedded picture", n, gname, &mut out.pictures);
                }
                _ if self.layout.is_some() && matches!(kind, 0x23 | 0x33) => {}
                n if matches!(kind, 0x23 | 0x33) && !hidden => {
                    let Some(what) = embedded_kind(n) else {
                        continue;
                    };
                    let rect =
                        [0x03, 0x05, 0x07, 0x09].map(|o| h.i16(o).map_or(f64::NAN, f64::from));
                    // An object wholly outside the page is not on the picture Origin draws.
                    if off_page(rect, self.page_px) {
                        continue;
                    }
                    if what == "table" {
                        let grid = match &a.block2 {
                            Block2::Data(r) => crate::graph_table::grid(&r.payload),
                            Block2::Group { .. } => None,
                        };
                        if let Some(grid) = grid {
                            out.tables
                                .push((rect, n.to_string(), a.header.offset, grid));
                            continue;
                        }
                    }
                    if matches!(what, "embedded picture" | "LaTeX image") {
                        self.picture_object(a, what, n, gname, &mut out.pictures);
                        continue;
                    }
                    self.warn(
                        a.header.offset,
                        gname,
                        format!("{what} {n:?} not drawn: its contents are not decoded"),
                    );
                }
                _ if kind == 0x47 => {
                    if let Some(p) = point_style(&a.block1.payload) {
                        out.points.push(p);
                    }
                }
                _ if kind != 0 || hidden => {}
                "Legend" | "legend" if out.legend.is_none() => {
                    out.legend = self.raw_text(a, gname)?;
                }
                n if n.to_ascii_lowercase().starts_with("legend") => {
                    self.warn(
                        a.header.offset,
                        gname,
                        format!("second legend {n:?} not drawn; the model holds one per layer"),
                    );
                }
                _ => {
                    if let Some(t) = self.raw_text(a, gname)?
                        && !t.text.trim().is_empty()
                    {
                        out.texts.push(t);
                    }
                }
            }
        }
        self.point_labels(layer, &mut out);
        for t in out.legend.iter_mut().chain(out.texts.iter_mut()) {
            if !t.text.contains("$(") {
                continue;
            }
            let dated = dated(&t.text, self.drawn_on);
            let (text, unresolved) = substitute_values(&dated, &out.vlines);
            t.text = text;
            for u in unresolved {
                // `$(%(1)*1000)` is computed when the graph is drawn, from the plot's name.
                let computed = u
                    .strip_prefix("$(%(")
                    .and_then(|r| r.split_once(')'))
                    .is_some_and(|(n, rest)| {
                        n.parse::<u32>().is_ok()
                            && rest.chars().all(|c| "0123456789.+-*/() ".contains(c))
                    });
                if computed {
                    continue;
                }
                self.warn(
                    layer.header.offset,
                    gname,
                    format!("label variable {u} not resolved from the stored objects; left out"),
                );
            }
        }
        Ok(out)
    }

    /// Texts linked to a data point of this layer (see [`crate::graph_points`]): their `$(x)`
    /// and `$(y)` become the point's values, and the leader line Origin drew is added. The
    /// values come from the curve's datasets whatever the plot's own state (a hidden curve's
    /// point keeps its label). A curve without an x dataset leaves `$(x)` as it is.
    fn point_labels(&mut self, layer: &LayerRec, out: &mut LayerTexts) {
        let Ok(uid) = Fields::new(&layer.header, "graph layer header").u32(0x101) else {
            return;
        };
        let here: Vec<crate::graph_points::Connector> = self
            .window_connectors
            .iter()
            .filter(|c| c.layer == uid)
            .cloned()
            .collect();
        for c in here {
            let Some(t) = out.texts.iter_mut().find(|t| t.uid == Some(c.text)) else {
                continue;
            };
            let curve = usize::try_from(c.curve)
                .ok()
                .and_then(|i| layer.curves.get(i))
                .map(|r| Fields::new(&r.header, "curve header"));
            let index = |id: Option<u16>| usize::from(id?).checked_sub(1);
            let (xi, yi) = match &curve {
                Some(h) => (index(h.u16(0x23).ok()), index(h.u16(0x04).ok())),
                None => (None, None),
            };
            let mut value = |i: Option<usize>| {
                let key = (i?, c.row);
                if let Some(v) = self.point_override.as_ref().and_then(|o| o.get(&key)) {
                    return *v;
                }
                let v = match self.ds_values.get(key.0).and_then(Option::as_ref) {
                    Some(ColumnData::Numeric(v)) => {
                        v.get(c.row as usize).copied().filter(|v| v.is_finite())
                    }
                    Some(ColumnData::Mixed(v)) => match v.get(c.row as usize) {
                        Some(exodus_model::Cell::Number(n)) if n.is_finite() => Some(*n),
                        _ => None,
                    },
                    Some(ColumnData::Text(_)) | None => None,
                };
                self.point_values.insert(key, v);
                v
            };
            let (x, y) = (value(xi), value(yi));
            if t.text.contains("$(") {
                t.text = crate::graph_points::substitute_point(&t.text, x, y, &format_value);
            }
            if let Some((from, to)) = c.line {
                out.shapes.push(RawShape {
                    kind: ShapeKind::Line,
                    ends: Some((Anchor::Frame, from, to)),
                    rect: [0.0; 4],
                    color: Some(Rgba::default()),
                    width: 1.0,
                    dash: Vec::new(),
                    fill: None,
                    begin: ArrowHead::None,
                    end: ArrowHead::None,
                    on_page: false,
                    points: Vec::new(),
                });
            }
        }
    }

    /// The factor for the axis on `side`, from its `O?` annotation. `0`, `1` and an empty text
    /// mean no factor; text that is not a number or expression is reported.
    fn factor(&mut self, texts: &LayerTexts, name: &str, gname: &str) -> Option<f64> {
        let divide = self.divide_by(texts, name, gname);
        // The tick label formula of the same side (`FL` beside `OL`): a multiple of x is a
        // factor too.
        let formula = name
            .strip_prefix('O')
            .map(|side| format!("F{side}"))
            .and_then(|f| texts.factor(&f).map(|(t, o)| (f, t.trim().to_string(), o)));
        let times = match formula {
            None => None,
            Some((_, text, _)) if text.is_empty() => None,
            Some((f, text, off)) => match label_formula_multiple(&text) {
                Some(1.0) => None,
                Some(m) => Some(m),
                None if exodus_model::formula::parses(&text) => None,
                None => {
                    self.warn(
                        off,
                        gname,
                        format!(
                            "tick label formula {text:?} ({f}) is not known; labels show the values"
                        ),
                    );
                    None
                }
            },
        };
        match (divide, times) {
            (d, None) => d,
            (d, Some(m)) => Some(d.unwrap_or(1.0) / m).filter(|v| v.is_finite() && *v != 0.0),
        }
    }

    fn divide_by(&mut self, texts: &LayerTexts, name: &str, gname: &str) -> Option<f64> {
        let (text, off) = texts.factor(name)?;
        let text = text.trim().to_string();
        if text.is_empty() {
            return None;
        }
        match eval_factor(&text) {
            Some(v) if v == 0.0 || v == 1.0 => None,
            Some(v) => Some(v),
            // Origin divides by a number only: with a formula in `x` here the labels stay as
            // they are (`22106814__All_Data_and_Graphs.opju` Graph12 stores `x/1.2` and labels
            // 24 to 44, its own values; `6623361__6623361_Dataset_2022.165847.opju` Graph6a
            // `x/60*7`, 0 to 1800 below).
            None if exodus_model::formula::parses(&text) => None,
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

    /// Tick labels from a tick-indexed dataset: byte 0x1F of record 2 or 4 is `0x16` and the
    /// u16 at 0x23 names the labels' dataset (from 1); the ticks stand at the values of the
    /// dataset the layer's `_X?UserTicks` (`_Y?UserTicks`) annotation names in its block 1.
    /// Proof: `19055200__SEC_Data_Figure_6_.opju` Graph1 layer 4 stores `0x16` and dataset 31
    /// (`Fraction#`, 1 to 25) on its top axis and `_XBUserTicks` = `EcoliNB10uM_L` (`Start
    /// Volume`, 4.5, 5.502, 6.504 ...); Origin's thumbnail labels that axis 1, 2, ... 20 at the
    /// fractions' start volumes. The same u16 with `ff ff` at 0x1F is the text column of a
    /// categorical axis, which the plots name already. With `0` in the u16 the byte means
    /// nothing. A dataset that is not found labels the values and is reported.
    fn tick_dataset(
        &mut self,
        params: &[Record],
        side: AxisSide,
        user: Option<&str>,
        gname: &str,
    ) -> Option<Categories> {
        let index = if matches!(side, AxisSide::Top | AxisSide::Right) {
            4
        } else {
            2
        };
        let r = params.get(index)?;
        let f = Fields::new(r, "tick labels");
        if f.u8(0x1F).ok()? != 0x16 {
            return None;
        }
        // No dataset number: nothing is named, and the values are what Origin labels
        // (`17568142__FigS4.opju` Graph1, top axis: -2 to 20 in its thumbnail; so in every
        // case of the corpus).
        let dataset = f.u16(0x23).ok()?;
        if dataset == 0 {
            return None;
        }
        let labels = self.column_ref(dataset);
        let at = user.and_then(|name| {
            let (book, column) = name.rsplit_once('_')?;
            // A column of a later sheet is named `Book1_A@2`.
            let column = column.split('@').next().unwrap_or(column);
            let l = labels.as_ref()?;
            // The annotation names the book's dataset; the labels column says which sheet.
            let same_book = l.book == book || self.ds.iter().any(|d| d.name == name);
            same_book.then(|| ColumnRef {
                book: l.book.clone(),
                book_id: l.book_id,
                sheet: l.sheet.clone(),
                column: column.to_string(),
            })
        });
        match (at, labels) {
            (Some(at), Some(labels)) => Some(Categories::AtValues { at, labels }),
            _ => {
                self.warn(
                    r.offset,
                    gname,
                    "tick labels from a tick-indexed dataset whose columns are not found; the values are labelled",
                );
                None
            }
        }
    }

    /// The column of a categorical axis: the tick label record (2 near side, 4 far side)
    /// stores Origin's tick label type in the low nibble of byte 0x25 (liborigin's
    /// `ValueType`: 0 numeric, 1 text from a dataset, 3 date, 6 column heading, 10
    /// categorical) and the dataset in u16 0x23. With 1 or 10 the ticks stand at 1, 2, 3 and
    /// show the dataset's rows, and a plot whose x is that dataset is drawn at the row numbers
    /// whatever its values. Proof: `17272468__all_statistics.opju` Slitarea_figure stores 1
    /// and dataset 3 (`Slitarea_A`, the numbers 25, 28, 30, 32, 34, 37) with an x range of 0.5
    /// to 6.5; its thumbnail shows six evenly spaced pairs of bars labelled 25 to 37. Of the
    /// 331 such x axes of the corpus, 295 store a range of half rows (0.5 to n + 0.5) and the
    /// rest one of rows too (`15300633` Figure5 1.1 to 6.9).
    fn categorical_column(&self, params: &[Record], side: AxisSide) -> Option<ColumnRef> {
        let index = if matches!(side, AxisSide::Top | AxisSide::Right) {
            4
        } else {
            2
        };
        let f = Fields::new(params.get(index)?, "tick labels");
        if !matches!(f.u8(0x25).ok()? & 0x0F, 1 | 10) {
            return None;
        }
        self.column_ref(f.u16(0x23).ok()?)
    }

    /// Whether the axis is labelled from an axis part of a virtual matrix, in the fields of
    /// [`Decoder::categorical_column`]: `20405232__original data.opju` Graph24 names VM5__0 on
    /// its x and VM5__1 on its y axis and shows "Dust", "Dew", ... on both.
    fn named_by_cells(&self, params: &[Record], side: AxisSide) -> bool {
        let index = if matches!(side, AxisSide::Top | AxisSide::Right) {
            4
        } else {
            2
        };
        let read = || {
            let f = Fields::new(params.get(index)?, "tick labels");
            let di = usize::from(f.u16(0x23).ok()?).checked_sub(1)?;
            Some(f.u8(0x25).ok()? & 0x0F == 1 && matches!(self.virtual_ds.get(&di), Some(None)))
        };
        read().unwrap_or(false)
    }

    /// The worksheet (as [`Plot::y`] names a matrix sheet) and the cells of a virtual matrix.
    fn cell_grid(&self, m: &Matrix) -> std::result::Result<(ColumnRef, CellGrid), &'static str> {
        let r = m
            .cells
            .as_ref()
            .ok_or("a virtual matrix whose cells are not found")?;
        let sheet = self
            .rf
            .windows
            .iter()
            .filter(|w| self.window_name(w).is_ok_and(|n| self.is_book(&n)))
            .flat_map(|w| &w.layers)
            .find(|l| {
                let id = Fields::new(&l.header, "worksheet layer header").u32(0x101);
                id.is_ok_and(|id| id == r.sheet)
            })
            .ok_or("a virtual matrix whose worksheet is not found")?;
        let columns = sheet
            .curves
            .iter()
            .map(|c| self.column_ref(Fields::new(&c.header, "column header").u16(4).ok()?))
            .collect::<Option<Vec<_>>>()
            .ok_or("a virtual matrix whose columns are not found")?;
        let bad = "a virtual matrix whose cells are not a block with its axes beside it";
        let n = |v: i32| usize::try_from(v).map_err(|_| bad);
        let z = &r.z;
        let block = columns
            .get(n(z.column)?..=n(z.last_column)?)
            .filter(|b| !b.is_empty())
            .ok_or(bad)?;
        let rows = (n(z.row)?, n(z.last_row)? + 1);
        if rows.0 >= rows.1 {
            return Err(bad);
        }
        // One axis is a column beside the block's rows, the other a row over its columns.
        let down = |c: &Cells| {
            (c.column == c.last_column && (c.row, c.last_row) == (z.row, z.last_row))
                .then(|| columns.get(usize::try_from(c.column).ok()?).cloned())
                .flatten()
        };
        let across = |c: &Cells| {
            let over = (c.column, c.last_column) == (z.column, z.last_column);
            match c.row {
                _ if !over || c.row != c.last_row => None,
                -2 => Some(Across::Comments),
                -4 => Some(Across::LongName),
                r => usize::try_from(r).ok().map(Across::Row),
            }
        };
        let (x, y) = (r.x.as_ref().ok_or(bad)?, r.y.as_ref().ok_or(bad)?);
        let (across, down, rows_on_x) = match (across(x), down(y), down(x), across(y)) {
            (Some(a), Some(d), ..) => (a, d, false),
            (.., Some(d), Some(a)) => (a, d, true),
            _ => return Err(bad),
        };
        let sheet = ColumnRef {
            column: String::new(),
            ..block[0].clone()
        };
        Ok((
            sheet,
            CellGrid {
                columns: block.to_vec(),
                rows,
                across,
                down: Some(down),
                rows_on_x,
                titles: (m.titles[0].clone(), m.titles[1].clone()),
            },
        ))
    }

    pub(crate) fn column_ref(&self, dataid: u16) -> Option<ColumnRef> {
        (dataid as usize)
            .checked_sub(1)
            .and_then(|i| self.col_of_ds.get(&i))
            .cloned()
    }

    pub(crate) fn graph(&mut self, w: &WindowRec, name: &str) -> Result<Option<Graph>> {
        let h = Fields::new(&w.header, "graph window header");
        let template = self.cp.decode_cstr(h.bytes(0x45, 20)?);
        // Ternary graphs (template TERNARY, or a layer with the third axis `_Z_AXIS_VAR`) store
        // scatter plots whose x and y mean two of three compositions: 4299024 Graph5, 7, 20..27.
        let ternary_axis = w.layers.iter().any(|l| {
            let mut all = Vec::new();
            flat(&l.annotations, &mut all);
            all.iter()
                .any(|a| self.annotation_name(a).is_ok_and(|n| n == "_Z_AXIS_VAR"))
        });
        if template.to_ascii_uppercase().starts_with("TERNARY") || ternary_axis {
            self.warn(w.header.offset, name, "ternary graph; not decoded");
            return Ok(None);
        }
        // The window's creation day, for `$(@D,D0)`.
        self.drawn_on = w
            .header
            .payload
            .get(0x73..0x7B)
            .and_then(|b| b.try_into().ok())
            .map(f64::from_le_bytes);
        let layout_page = crate::layout::is_layout(w);
        // Surface layers are decoded; other 3D, ternary, polar and contour graphs are not.
        let mut spaces = Vec::new();
        for layer in &w.layers {
            let types: Vec<u8> = layer
                .curves
                .iter()
                .map(|c| Fields::new(&c.header, "curve header").u8(0x4C).unwrap_or(0))
                .collect();
            if types.contains(&crate::graph3d::SURFACE) {
                match self.space(layer) {
                    Ok(space) => {
                        self.warn(
                            w.header.offset,
                            name,
                            "3D surface: drawn by Exodus; mesh and contour lines, lighting and which walls Origin shows are not read",
                        );
                        spaces.push(Some(space));
                    }
                    Err(why) => {
                        self.warn(
                            w.header.offset,
                            name,
                            format!("3D surface graph not decoded: {why}"),
                        );
                        return Ok(None);
                    }
                }
                continue;
            }
            spaces.push(None);
            if let Some(&ty) = types.iter().find(|&&t| is_special_graph_type(t)) {
                let what = match ty {
                    240 => format!("3D scatter graph (curve type {ty})"),
                    242 => format!("3D bar graph (curve type {ty})"),
                    _ => format!("graph with curve type {ty} (3D, ternary, polar, pie or contour)"),
                };
                self.warn(w.header.offset, name, format!("{what}; not decoded"));
                return Ok(None);
            }
        }
        if template.starts_with("glWater") {
            self.warn(
                w.header.offset,
                name,
                "3D waterfall: drawn flat, its view in space is not decoded",
            );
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
        self.page_px = (wpx, hpx);
        let to_pt = |v: f64| v * k;
        self.window_connectors = self.connectors.remove(&w.header.offset).unwrap_or_default();
        let mut layers = Vec::new();
        let mut maps = Vec::new();
        let mut placed = Vec::new();
        for (layer, space) in w.layers.iter().zip(spaces) {
            if layout_page {
                self.layout = Some(crate::layout::Page::new(layer, [wpx, hpx]));
            }
            self.hidden_layer.clear();
            match self.layer(layer, name, &to_pt, space)? {
                Some((l, map)) => {
                    let hidden = std::mem::take(&mut self.hidden_layer);
                    // An empty frame says why, also where no legend names the plots
                    // (`18667820` AnHe1-8 has six such layers).
                    if l.plots.is_empty() && l.legend.is_none() && !hidden.is_empty() {
                        let message = format!(
                            "layer {}: every plot of this layer is hidden (Show unticked); the layer is empty",
                            layers.len() + 1
                        );
                        self.say(Severity::Note, layer.header.offset, name, message);
                    }
                    if !hidden.is_empty() {
                        self.hidden_graph.push((layers.len(), hidden));
                    }
                    for t in self.graph_tables.iter_mut() {
                        if t.layer == usize::MAX {
                            t.layer = layers.len();
                        }
                    }
                    layers.push(l);
                    maps.push(map);
                }
                None => {
                    self.layout = None;
                    return Ok(None);
                }
            }
            if layout_page {
                let (items, pictures) = self.placed(layer, name, &to_pt)?;
                placed.extend(items);
                if let Some(l) = layers.last_mut() {
                    l.pictures.extend(pictures);
                }
                self.layout = None;
            }
        }
        for (li, l) in layers.iter_mut().enumerate() {
            // Free text may name plot samples with `\l(n)` like a legend.
            let mut emptied = false;
            for label in l.legend.iter_mut().chain(l.texts.iter_mut()) {
                let (text, lost) = renumber_legend(&label.text, li, &maps);
                let was_empty = label.text.trim().is_empty();
                label.text = text;
                if !was_empty && label.text.trim().is_empty() {
                    emptied = true;
                }
                let off = w.layers[li].header.offset;
                let (mut hidden, mut gone) = (Vec::new(), Vec::new());
                for n in lost {
                    // The layer a sample names (`2.1`), else the text's own.
                    let (l_of, k) = match n.split_once('.') {
                        Some((l, k)) => (l.parse::<usize>().ok().and_then(|l| l.checked_sub(1)), k),
                        None => (Some(li), n.as_str()),
                    };
                    let curve = k
                        .parse::<usize>()
                        .ok()
                        .and_then(|k| w.layers.get(l_of?)?.curves.get(k.checked_sub(1)?));
                    match curve {
                        // A curve Origin does not draw (bit 0x40 of byte 0x26, as above).
                        Some(c) if c.header.payload.get(0x26).is_some_and(|b| b & 0x40 == 0) => {
                            if !hidden.contains(&n) {
                                hidden.push(n);
                            }
                        }
                        Some(_) => self.warn(
                            off,
                            name,
                            format!(
                                "layer {}: legend names plot {n}, which was not decoded; its entry is left out",
                                li + 1
                            ),
                        ),
                        None => {
                            if !gone.contains(&n) {
                                gone.push(n);
                            }
                        }
                    }
                }
                // Origin mostly draws no entry for a hidden plot, but some files show one
                // (`20184819__Ashok PL ` Graph1), and what decides it is not known.
                if !hidden.is_empty() {
                    self.say(
                        Severity::Note,
                        off,
                        name,
                        format!(
                            "layer {}: the legend lists {}; left out of the legend",
                            li + 1,
                            plots_named(&hidden, "hidden")
                        ),
                    );
                }
                // The plot was deleted and the legend kept its entry. Origin prints the bare
                // code there (`22303559__Manuscript data OER.opju` Graph8: `%(2)` to `%(12)`).
                // In a layer without any curve record nothing says whether the plots were
                // deleted: `18551232` Graph8 stores none for the nine its legend names, its
                // stored preview shows them, and the sheets are still in the file.
                if !gone.is_empty() {
                    let message = if w.layers[li].curves.is_empty() {
                        let n = gone.len();
                        format!(
                            "layer {}: the file stores no curve for this layer, though its legend names {n} plot{}; the layer is empty and those entries are left out",
                            li + 1,
                            if n == 1 { "" } else { "s" }
                        )
                    } else {
                        format!(
                            "layer {}: the legend still lists {}; left out of the legend",
                            li + 1,
                            plots_named(&gone, "deleted")
                        )
                    };
                    self.say(Severity::Note, off, name, message);
                }
            }
            // An empty legend text means "every plot": a legend whose lines were all left out is
            // dropped instead, and so is a free text with nothing left.
            if emptied {
                if l.legend.as_ref().is_some_and(|t| t.text.trim().is_empty()) {
                    l.legend = None;
                }
                l.texts.retain(|t| !t.text.trim().is_empty());
            }
        }
        // The layer link (docs/format/new-graphs.md, "Linked layers"): byte 0xAB of the layer
        // header is the linked layer's number from 1 (0 for none, always an earlier layer in
        // the corpus), bit 0x08 of byte 0x2E the one to one link of the X axis.
        for (li, (l, rec)) in layers.iter_mut().zip(&w.layers).enumerate() {
            let h = &rec.header.payload;
            l.link = h
                .get(LINK_PARENT)
                .map(|&p| usize::from(p))
                .filter(|&p| p >= 1 && p <= li)
                .map(|p| exodus_model::Link {
                    layer: p - 1,
                    x: h.get(LINK_AXES).is_some_and(|b| b & LINK_X != 0),
                });
        }
        // An empty frame over an earlier layer's picture: `19914117__dataset1.opju` Graph34
        // shows none of the second layer's axes in its preview, and which byte hides it is not
        // known.
        for (li, l) in layers.iter().enumerate() {
            let under = layers[..li].iter().position(|e| {
                let (a, b) = (e.frame, l.frame);
                !e.pictures.is_empty()
                    && a.x < b.x + b.width
                    && b.x < a.x + a.width
                    && a.y < b.y + b.height
                    && b.y < a.y + a.height
            });
            let empty = l.plots.is_empty() && !self.hidden_graph.iter().any(|h| h.0 == li);
            if let Some(e) = under.filter(|_| empty && (l.x.line.shown || l.y.line.shown)) {
                let message = format!(
                    "layer {} has no plots and its axes are drawn over the picture of layer {}; \
                     Origin may hide it",
                    li + 1,
                    e + 1
                );
                self.say(Severity::Gap, w.header.offset, name, message);
            }
        }
        let label = self.window_label_pub(w);
        // `%(page.longname$)` is the window's long name: `22828403__Solubility Data.opju`
        // titles 110 graphs so, Graph2AHN "PBI-G Calibration" as its thumbnail shows.
        const LONG_NAME: &str = "%(page.longname$)";
        let long_name = label.split("\r\n").next().unwrap_or_default();
        for l in &mut layers {
            for t in [&mut l.x.title, &mut l.y.title].into_iter().chain(
                l.legend
                    .iter_mut()
                    .chain(l.texts.iter_mut())
                    .map(|t| &mut t.text),
            ) {
                if t.contains(LONG_NAME) {
                    *t = t.replace(LONG_NAME, long_name);
                }
            }
        }
        crate::graph_fill::group_colours(&mut layers);
        Ok(Some(Graph {
            id: Default::default(),
            name: name.to_string(),
            label,
            width: to_pt(wpx),
            height: to_pt(hpx),
            layers,
            layout: layout_page.then_some(placed),
        }))
    }

    fn layer(
        &mut self,
        layer: &LayerRec,
        gname: &str,
        to_pt: &dyn Fn(f64) -> f64,
        mut space: Option<exodus_model::Space>,
    ) -> Result<Option<(Layer, Vec<Option<usize>>)>> {
        let lh = Fields::new(&layer.header, "graph layer header");
        let off = layer.header.offset;
        // Layer header byte 0xAA bit 0x01: polar axes, whatever the curve type (28 layers in the
        // corpus, every one a circle in its thumbnail: `19567069__Original_Project` REV_E_Z and
        // 11 more, `19114867__PL` Graph173, `19914117__dataset1` Graph80, `21872405__Figure3abc`
        // Graph3; `19151575__Fig4` Graph7 a quarter circle). The x axis is the angle in degrees
        // (0 to 360, 0 to 90 in Graph7), the y axis the radius (REV_E_Z 0 to 12 in steps of 2:
        // the rings of its thumbnail). Bit 0x20 turns clockwise from the top (Graph7, 0x21: 0 at
        // the top, 90 at the right); bit 0x40 takes the radius from the plots' x and the angle
        // from their y (Graph3, 0x41: x 10 to 35 pm, y 240 to 320 degrees, the points of the
        // thumbnail's lower right).
        let polar = layer
            .header
            .payload
            .get(0xAA)
            .filter(|b| *b & 0x01 != 0)
            .map(|b| Polar {
                clockwise_from_top: b & 0x20 != 0,
                radius_from_x: b & 0x40 != 0,
            });
        let mut axes = Vec::new();
        let flipped = [0, 1].map(|k| crate::axis_flags::reversed(&layer.header.payload, k));
        for (k, (base, minor_off, scale_off, step_off)) in
            [(0x0F, 0x37, 0x38, 0x1F), (0x3A, 0x62, 0x63, 0x4A)]
                .into_iter()
                .enumerate()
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
            let (mut from, mut to) = (lh.f64(base)?, lh.f64(base + 8)?);
            // The model holds the range as drawn (see `axis_flags`).
            if flipped[k] {
                std::mem::swap(&mut from, &mut to);
            }
            axes.push(Axis {
                from,
                to,
                scale,
                // A reversed axis stores a negative step: all 335 of the corpus, and
                // `23984126__Raman TO-TM nova.opju` Graph8 (2000 to 100, -200) labels every
                // 200 in its thumbnail.
                major_step: (step.is_finite() && step != 0.0).then(|| step.abs()),
                minor_count: u32::from(lh.u8(minor_off)?),
                ..Axis::default()
            });
        }
        let mut texts = self.layer_texts(layer, gname)?;
        let mut it = axes.into_iter();
        let (mut x, mut y) = (it.next().expect("two axes"), it.next().expect("two axes"));
        x.side = axis_side(&layer.axis_params[0], AxisSide::Bottom, AxisSide::Top);
        y.side = axis_side(&layer.axis_params[1], AxisSide::Left, AxisSide::Right);
        x.tick_labels_hidden = labels_hidden(&layer.axis_params[0], x.side);
        y.tick_labels_hidden = labels_hidden(&layer.axis_params[1], y.side);
        x.position = self.axis_position(&layer.axis_params[0], x.side, gname);
        y.position = self.axis_position(&layer.axis_params[1], y.side, gname);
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
        let mut title_rects = [None, None];
        let mut title_colours = [None, None];
        for (k, (axis, near, far)) in [(&mut x, xn, xf), (&mut y, yn, yf)].into_iter().enumerate() {
            if let Some(&(_, ref text, size, rect, c, font)) =
                texts.title(near).or(texts.title(far))
            {
                axis.title.clone_from(text);
                axis.title_size = size;
                axis.title_font = font;
                title_rects[k] = Some(rect);
                title_colours[k] = c;
            }
        }
        (x.line, x.opposite) = axis_lines(&layer.axis_params[0], x.side);
        (y.line, y.opposite) = axis_lines(&layer.axis_params[1], y.side);
        for (k, (axis, far, near_title, title, formula)) in [
            (&mut x, AxisSide::Top, "XB", "XT", "FT"),
            (&mut y, AxisSide::Right, "YL", "YR", "FR"),
        ]
        .into_iter()
        .enumerate()
        {
            let params = &layer.axis_params[k];
            if axis.side == far
                || axis.tick_labels_hidden
                || labels_hidden(params, far)
                || params.get(4).is_none()
                || side_shown(params, 5) != Some(true)
            {
                continue;
            }
            // Labels on both sides. Drawn only with a formula: without one, the far labels of
            // `19550276__Figures_v19` Graph4A are not in the thumbnail, and those of
            // `17598552__Figure S3 + Figure 4` Graph24 run 100 to 0 against 0 to 100 on the
            // left, which no stored byte was found to say.
            let Some((text, off)) = texts
                .factor(formula)
                .map(|(t, o)| (t.trim().to_string(), o))
            else {
                continue;
            };
            if text.is_empty() {
                continue;
            }
            if !exodus_model::formula::parses(&text) {
                self.warn(
                    off,
                    gname,
                    format!(
                        "tick label formula {text:?} ({formula}) cannot be computed; the labels on that side are left out"
                    ),
                );
                continue;
            }
            let far_title = texts.title(title).map(|t| t.1.clone());
            // The far title stands above its labels; the near side borrowed it only when it has
            // none of its own (`21128824__Phen_Anth_VIS_repository` Graph21, top-left panel:
            // "Wavenumber" on top, no title below).
            if far_title.is_some() && texts.title(near_title).is_none() {
                axis.title.clear();
            }
            axis.opposite_labels = Some(OppositeLabels {
                formula: text,
                title: far_title.unwrap_or_default(),
            });
        }
        x.format.decimal_comma = self.decimal_comma;
        y.format.decimal_comma = self.decimal_comma;
        x.format.decimals = label_decimals(&layer.axis_params[0], x.side);
        y.format.decimals = label_decimals(&layer.axis_params[1], y.side);
        for (k, (axis, which)) in [(&mut x, "x"), (&mut y, "y")].into_iter().enumerate() {
            axis.format.notation = match label_notation(&layer.axis_params[k], axis.side) {
                Ok(n) => n,
                Err(code) => {
                    self.warn(
                        off,
                        gname,
                        format!("{which} tick label display {code} not known; labels as decimals"),
                    );
                    Notation::Decimal
                }
            };
        }
        // The column a categorical axis is labelled from, per axis.
        let mut category_cols: [Option<ColumnRef>; 2] = [None, None];
        for (k, axis) in [&mut x, &mut y].into_iter().enumerate() {
            axis.categories = self.tick_dataset(
                &layer.axis_params[k],
                axis.side,
                texts.user_ticks[k].as_deref(),
                gname,
            );
            if axis.categories.is_none()
                && let Some(r) = self.categorical_column(&layer.axis_params[k], axis.side)
            {
                axis.categories = Some(Categories::Column(r.clone()));
                category_cols[k] = Some(r);
            }
            if axis.categories.is_none() && self.named_by_cells(&layer.axis_params[k], axis.side) {
                axis.categories = Some(Categories::Cells);
            }
        }
        x.label_size = label_size(&layer.axis_params[0], x.side);
        y.label_size = label_size(&layer.axis_params[1], y.side);
        for (k, axis) in [&mut x, &mut y].into_iter().enumerate() {
            let Some(r) = label_record(&layer.axis_params[k], axis.side) else {
                continue;
            };
            let id = crate::font::id_at(&r.payload, crate::font::LABEL_ID);
            axis.label_font = crate::font::of_id(id);
            if let Some(id) = crate::font::unknown(&r.payload, crate::font::LABEL_ID)
                && !axis.tick_labels_hidden
            {
                self.unknown_font(r.offset, gname, id);
            }
        }
        x.label_rotation = label_rotation(&layer.axis_params[0], x.side);
        for (k, axis) in [&mut x, &mut y].into_iter().enumerate() {
            let (own, other) = line_widths(&layer.axis_params[k], axis.side);
            axis.line_width = own.unwrap_or(0.0);
            axis.opposite_width = other.filter(|&w| w > 0.0);
        }
        y.label_rotation = label_rotation(&layer.axis_params[1], y.side);
        for (k, axis) in [&mut x, &mut y].into_iter().enumerate() {
            axis.grid_minor = grid_line(&layer.axis_params[k], 0);
            axis.grid_major = grid_line(&layer.axis_params[k], 1);
            axis.tick_length = tick_length(&layer.axis_params[k], axis.side);
        }
        x.factor = self.factor(&texts, xo, gname);
        y.factor = self.factor(&texts, yo, gname);
        x.label_formula = label_formula(&texts, xo);
        y.label_formula = label_formula(&texts, yo);
        for b in &layer.axis_breaks {
            let bh = Fields::new(b, "axis break");
            let code = bh.u8(0x02)?;
            // Bit 0x10 marks a break that is not shown: Origin keeps the settings of breaks
            // switched off. 88 of the 92 such records in the corpus are in 16144462; their
            // ranges overlap the shown break of the same layer or span the whole axis
            // (Fig-7 layer 1: shown 0..15, kept 0..100 and -35..100 on a -40..100 axis).
            if code & 0x10 != 0 && matches!(code & !0x10, 2 | 4) {
                continue;
            }
            let target = match code {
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
            let percent = bh.f64(0x23)?;
            // A zero-length break (from == to) has no share to be proportional to: its
            // position is the stored percent, 50 included (0..0 at 50 %
            // with step 10 after it, a -180000..80 axis whose proportional place would be 99.96 %).
            let auto = percent == AUTO_BREAK_PERCENT && bh.f64(0x0B)? != bh.f64(0x13)?;
            let (step_after, minor_after) = if auto {
                (None, None)
            } else {
                let step = bh.f64(0x1B)?;
                // Byte 0x2B is liborigin's "log10 after the break": 0 in every corpus break.
                if bh.u8(0x2B).is_ok_and(|v| v != 0) {
                    self.warn(
                        b.offset,
                        gname,
                        "axis break with a log scale after it; drawn in the axis's scale",
                    );
                }
                let minor = bh.u8(0x2C).ok();
                let (step, minor, why) = after_break_ticks(step, minor);
                if let Some(why) = why {
                    self.warn(
                        b.offset,
                        gname,
                        format!("axis break {why}; the axis's own kept"),
                    );
                }
                (step, minor)
            };
            target.breaks.push(AxisBreak {
                from: bh.f64(0x0B)?,
                to: bh.f64(0x13)?,
                position: if auto {
                    f64::NAN
                } else {
                    break_fraction(percent)
                },
                step_after,
                minor_after,
            });
        }
        proportional_breaks(&mut x);
        proportional_breaks(&mut y);
        for (axis, which) in [(&mut x, "x"), (&mut y, "y")] {
            for dropped in drop_unusable_breaks(axis) {
                self.warn(
                    off,
                    gname,
                    format!("{which} axis break {dropped}; not drawn"),
                );
            }
        }
        let (l, t_, mut r, mut b) = (
            f64::from(lh.i16(0x71)?),
            f64::from(lh.i16(0x73)?),
            f64::from(lh.i16(0x75)?),
            f64::from(lh.i16(0x77)?),
        );
        if self.layout.is_some() {
            (r, b) = (crate::layout::past(l, r), crate::layout::past(t_, b));
        }
        // The title's text box is stored as a page rectangle: how far its near edge lies from the
        // frame edge on the axis's side is the title's offset (4998554 Figure_2: the titles of
        // the axes moved out by 11 % lie 72 pt and 51 pt from the frame, which the default
        // placement beside the labels overshoots past the page). A box on the wrong side of the
        // frame says nothing about the axis and is ignored.
        if flipped[0] {
            crate::axis_flags::mirror_across(&mut y, &layer.axis_params[1]);
        }
        if flipped[1] {
            crate::axis_flags::mirror_across(&mut x, &layer.axis_params[0]);
        }
        let gap_of = |rect: Option<[f64; 4]>, side: AxisSide| {
            let [rl, rt, rr, rb] = rect?;
            let d = match side {
                AxisSide::Bottom => rt - b,
                AxisSide::Top => t_ - rb,
                AxisSide::Left => l - rr,
                AxisSide::Right => rl - r,
            };
            (d >= 0.0).then(|| to_pt(d))
        };
        x.title_offset = gap_of(title_rects[0], x.side);
        y.title_offset = gap_of(title_rects[1], y.side);
        let frame = Rect {
            x: to_pt(l),
            y: to_pt(t_),
            width: to_pt(r - l),
            height: to_pt(b - t_),
        };
        let x_range = (x.from, x.to);
        let mut plots: Vec<Plot> = Vec::new();
        // Model plot index of each curve; error bars and skipped plots have none.
        let mut model_index = vec![None; layer.curves.len()];
        let mut error_bars = Vec::new();
        // The y dataset of each model plot, to find the plot an error bar belongs to.
        let mut plot_yid: Vec<u16> = Vec::new();
        // The y datasets of hidden plots, whose error bars are hidden with them.
        let mut hidden_yid: Vec<u16> = Vec::new();
        // Hidden plots decoded: the curve's place in the layer, the number of plots drawn before
        // it, the plot.
        let mut hidden_plots: Vec<(usize, usize, Plot)> = Vec::new();
        // The titles of the values of virtual matrices, by dataset.
        let mut matrix_titles: HashMap<u16, String> = HashMap::new();
        let mut hidden_warned: Option<usize> = None;
        // Whether the head of the current plot group (bit 0x20 of byte 0x06) names an x.
        let mut head_has_x = false;
        for (ci, c) in layer.curves.iter().enumerate() {
            let ch = Fields::new(&c.header, "curve header");
            let ty = ch.u8(0x4C)?;
            let yid = ch.u16(0x04)?;
            let mut xid = ch.u16(0x23)?;
            // A follower of a group (bit 0x10) that names no x is read against the nearest X
            // column left of its y: `5082192` TgPEO, `24685760` Graph15.
            let group = ch.u8(0x06)?;
            if group & 0x20 != 0 {
                head_has_x = xid != 0;
            } else if group & 0x10 != 0 && xid == 0 && head_has_x {
                let x = usize::from(yid)
                    .checked_sub(1)
                    .and_then(|y| self.x_left.get(&y));
                xid = x.and_then(|&x| u16::try_from(x + 1).ok()).unwrap_or(0);
            }
            // The surfaces of a 3D layer are in `space`, not in its plots.
            if space.is_some() && ty == crate::graph3d::SURFACE {
                continue;
            }
            // Type 232 is a text plot: the cells of its column written at the points of the
            // plot its x field names, as an error bar names its plot.
            if matches!(ty, 231..=233 | 254) {
                // Error bars are attached once every plot of the layer is known: they may be
                // stored before their plot or after other plots.
                let shown = ch.u8(0x26)? & 0x40 != 0;
                error_bars.push((
                    (ci, shown),
                    ty,
                    yid,
                    xid,
                    c.header.offset,
                    error_style(&c.header),
                ));
                continue;
            }
            // Bit 0x40 of byte 0x26 is clear for a plot Origin keeps in the layer but does not
            // draw (Plot Details, "Show" unticked): `10056580` ..._truncated_and_fit Graph3 stores
            // its five fitted peaks so and its thumbnail shows only the data and the cumulative
            // fit; `19055200` Graph3, `22106814` Graph12 and `13959907` Rh_Rh3d_cont_gap lose
            // exactly the curves with the bit clear (2 170 of 112 755 corpus curves).
            //
            // Such a curve is decoded as far as a plot goes and kept in `hidden_plots` (a hidden
            // plot comes back by ticking Show; the writer's `show_plot` takes it from there);
            // what its decoding would warn about is dropped.
            if let Some(w) = hidden_warned.take() {
                self.warnings.truncate(w);
            }
            let hidden = ch.u8(0x26)? & 0x40 == 0;
            if hidden {
                hidden_yid.push(yid);
                hidden_warned = Some(self.warnings.len());
            }
            if ty == crate::graph_xyz::TYPE {
                let xds = ch.u16(0x4D)?;
                let columns = [xds, xid, yid].map(|id| self.column_ref(id));
                let map = color_map(&c.data.payload);
                match (columns, map) {
                    ([Some(x), Some(y), Some(z)], Ok(mut map)) if !hidden => {
                        if let Some(m) = contour_form(&c.data.payload, &mut map) {
                            self.warn(c.header.offset, gname, m);
                        }
                        let name = self.ds[usize::from(yid) - 1].name.clone();
                        model_index[ci] = Some(plots.len());
                        plot_yid.push(yid);
                        plots.push(crate::graph_xyz::plot(name, x, y, z, map));
                        self.warn(
                            c.header.offset,
                            gname,
                            "contour from XYZ columns: filled out to the outer points; a boundary set in the graph is not read",
                        );
                    }
                    _ if hidden => {}
                    (_, Err(why)) => self.warn(
                        c.header.offset,
                        gname,
                        format!("colour levels not decoded ({why}); plot not drawn"),
                    ),
                    _ => self.warn(
                        c.header.offset,
                        gname,
                        "contour from XYZ columns: a dataset of it is not a worksheet column; plot not decoded",
                    ),
                }
                continue;
            }
            let Some(kind) = plot_kind(ty) else {
                let what = match ty {
                    236 | 237 => Some("colour-mapped surface"),
                    _ => None,
                };
                let msg = match what {
                    Some(w) => {
                        format!("{w} (curve type {ty}) not drawn: its colour map is not decoded")
                    }
                    None => format!("plot kind {ty} has no model equivalent; plot not decoded"),
                };
                self.warn(c.header.offset, gname, msg);
                continue;
            };
            let kind = crate::graph_area::stacked(&c.header.payload, kind);
            if kind == PlotKind::ColorMap {
                let di = usize::from(yid).wrapping_sub(1);
                let source = match self.matrix_of_ds.get(&di) {
                    Some(sheet) => Ok((sheet.clone(), None)),
                    None => match self.virtual_ds.get(&di) {
                        Some(Some(m)) => {
                            matrix_titles.insert(yid, m.titles[2].clone());
                            self.cell_grid(m).map(|(s, g)| (s, Some(g)))
                        }
                        _ => Err("which is not a matrix sheet"),
                    },
                };
                let (y_ref, cells) = match source {
                    Ok(s) => s,
                    Err(why) => {
                        self.warn(c.header.offset, gname, format!("colour-mapped plot refers to dataset {yid}, {why}; plot not decoded"));
                        continue;
                    }
                };
                let mut map = match color_map(&c.data.payload) {
                    Ok(m) => m,
                    Err(why) => {
                        self.warn(
                            c.header.offset,
                            gname,
                            format!("colour levels not decoded ({why}); plot not drawn"),
                        );
                        continue;
                    }
                };
                if hidden {
                    continue;
                }
                if matches!(ty, 103 | 226)
                    && let Some(m) = contour_form(&c.data.payload, &mut map)
                {
                    self.warn(c.header.offset, gname, m);
                }
                // Bit 0x10 of byte 0x174: each cell shows its value as text. Set in the two of
                // the corpus's 15 heatmaps whose thumbnails do
                // (`20405232__original data.opju` Graph24 and 25).
                if ch.u8(0x174).is_ok_and(|b| b & 0x10 != 0) {
                    self.warn(
                        c.header.offset,
                        gname,
                        "the values printed in the cells of a colour map are not drawn",
                    );
                }
                model_index[ci] = Some(plots.len());
                plot_yid.push(yid);
                plots.push(Plot {
                    skipped: Vec::new(),
                    heat: None,
                    name: self.ds[usize::from(yid) - 1].name.clone(),
                    kind,
                    x: None,
                    y: y_ref,
                    y_error: None,
                    x_error: None,
                    y_offset: 0.0,
                    x_offset: 0.0,
                    y_factor: None,
                    x_sampling: None,
                    style: PlotStyle {
                        color_map: Some(map),
                        ..PlotStyle::default()
                    },
                    rows: None,
                    function: None,
                    cells,
                });
                continue;
            }
            let warned = self.warnings.len();
            let function = self.function_plot(&ch, yid, kind, x_range, gname)?;
            // A function that could not be drawn has said why.
            if function.is_none() && self.warnings.len() > warned {
                continue;
            }
            if let Some(f) = function {
                if hidden {
                    continue;
                }
                model_index[ci] = Some(plots.len());
                plot_yid.push(yid);
                plots.push(f);
                continue;
            }
            let Some(y_ref) = self.column_ref(yid) else {
                if let Some(p) = self.loose_plot(&ch, yid, kind, gname)? {
                    if !hidden {
                        model_index[ci] = Some(plots.len());
                        plot_yid.push(yid);
                        plots.push(p);
                    }
                    continue;
                }
                let name = usize::from(yid)
                    .checked_sub(1)
                    .and_then(|i| self.ds.get(i))
                    .map_or_else(String::new, |d| format!(" ({})", d.name));
                self.warn(c.header.offset, gname, format!("plot refers to dataset {yid}{name}, which is not a worksheet column; plot not decoded"));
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
            let x_sampling = (xid == 0)
                .then(|| sampling(&self.ds[usize::from(yid) - 1].rec.header.payload))
                .flatten();
            let style = match self.plot_style(&ch, kind, gname) {
                Ok(mut s) => {
                    crate::graph_area::before_error_curve(&mut s, layer.curves.get(ci + 1));
                    if kind == PlotKind::Box {
                        let mut told = crate::graph_box::apply(&c.data.payload, &mut s);
                        // The distribution curve of a violin is not found in the records.
                        // This value of 0x14 occurs in the one file with violins and in no
                        // other box chart.
                        if ch.rec.payload.get(0x14) == Some(&7) {
                            told.push("box chart: it may be a violin plot, drawn as a box");
                        }
                        for m in told {
                            // Said once a graph: every box of it has the same question.
                            let once = m.contains("over the box") || m.contains("violin");
                            if !(once
                                && self
                                    .warnings
                                    .iter()
                                    .any(|w| w.subject == gname && w.message == m))
                            {
                                self.warn(c.header.offset, gname, m.to_string());
                            }
                        }
                    }
                    for m in self.by_column(yid, &c.header.payload, &c.data.payload, kind, &mut s) {
                        self.warn(c.header.offset, gname, m);
                    }
                    for m in
                        crate::graph_fill::apply(&c.header.payload, &c.data.payload, kind, &mut s)
                    {
                        self.warn(c.header.offset, gname, m.to_string());
                    }
                    let column = self
                        .label_columns
                        .get(&c.header.offset)
                        .and_then(|n| self.ds.iter().position(|d| d.name == *n))
                        .and_then(|i| self.col_of_ds.get(&i).cloned());
                    let values = usize::from(yid)
                        .checked_sub(1)
                        .and_then(|i| self.ds_values.get(i))
                        .and_then(Option::as_ref);
                    for m in crate::graph_labels::apply(
                        &c.header.payload,
                        &c.data.payload,
                        values,
                        column,
                        kind,
                        &mut s,
                    ) {
                        // Said once a graph, however many of its plots it is true of.
                        let told = |w: &crate::Warning| w.subject == gname && w.message == m;
                        if !hidden && !self.warnings.iter().any(told) {
                            self.warn(c.header.offset, gname, m);
                        }
                    }
                    let (gradient, unread) = crate::graph_gradient::read(&c.header.payload, kind);
                    s.gradient = gradient;
                    if let Some(m) = unread
                        && !hidden
                        && !(self.warnings.iter()).any(|w| w.subject == gname && w.message == m)
                    {
                        self.warn(c.header.offset, gname, m.to_string());
                    }
                    s.right_y = self.right_y.contains_key(&layer.header.offset)
                        && (c.data.payload.get(crate::right_y::PLOT_AT))
                            .is_some_and(|b| b & crate::right_y::PLOT_BIT != 0);
                    s
                }
                Err(_) if hidden => continue,
                Err(e) => return Err(e),
            };
            // Origin's per-plot offset (Plot Details, "Offset"): the double at 0x1CA. Seen as
            // -5, -10, ... in labplot__Stack_lines_with_Y_offset.opj and as 0, 9573.5, 31632
            // for the stacked patterns of 6194713__Figure_5_spectra.opj XRD_hyd.
            // The x half of the offset is the double at 0x1AA: `22131617__All plots.opju`
            // Graph2B stores 0, 31.2, 61.8, 90.0 and 119.5 for five runs that all start at 0,
            // which its thumbnail draws one beside the other; `15779140__Force-Deflection`
            // Cyclic likewise (0.5 to 3.5).
            let mut offsets = [0.0; 2];
            for (v, at) in offsets.iter_mut().zip([0x1AA, 0x1CA]) {
                if ch.len() < 0x1D2 {
                    continue;
                }
                match ch.f64(at) {
                    Ok(o) if o.is_finite() => *v = o,
                    Ok(_) => self.warn(
                        c.header.offset,
                        gname,
                        "plot offset is not finite; not applied",
                    ),
                    Err(_) if hidden => {}
                    Err(e) => return Err(e),
                }
            }
            let [x_offset, y_offset] = offsets;
            // The double at 0x1C2 multiplies the y values first: `19114867__Urbach.opju`
            // Graph11 stores 0.0132 to 0.0142 there, and its thumbnail shows the tail so
            // scaled above the offset. 0 and 1 are none.
            let y_factor = (ch.len() >= 0x1D2)
                .then(|| ch.f64(0x1C2).ok())
                .flatten()
                .filter(|&v| v.is_finite() && v != 0.0 && v != 1.0);
            let name = self.ds[usize::from(yid) - 1].name.clone();
            // The plot range: rows `begin..end` from 0, u32 at 0x07 and 0x0B (end 0 when the
            // plot was never limited). Proof: `22106814__All_Data_and_Graphs.opju` Graph8
            // plots one pair of columns three times, rows 0..11, 11..22 and 22..33, Origin's
            // three series; `15300633__Carbon_Trends_Paper_Data.opju` Graph8 rows 1..6 and
            // Graph9 8..13 of the same columns, as their thumbnails show.
            let rows = match (ch.u32(0x07), ch.u32(0x0B)) {
                (Ok(begin), Ok(end)) if end > 0 => Some((begin as usize, end as usize)),
                _ => None,
            };
            let plot = Plot {
                skipped: Vec::new(),
                heat: None,
                name,
                kind,
                x: x_ref,
                y: y_ref,
                y_error: None,
                x_error: None,
                y_offset,
                x_offset,
                y_factor,
                x_sampling,
                style,
                rows,
                function: None,
                cells: None,
            };
            if hidden {
                hidden_plots.push((ci, plots.len(), plot));
                continue;
            }
            model_index[ci] = Some(plots.len());
            plot_yid.push(yid);
            let mut plot = plot;
            if plot.kind == PlotKind::Box {
                // A hidden box keeps its place: `22106814` Graph9 sets its groups apart so,
                // `17948755` Graph3 puts its last box at the ninth position.
                plot.skipped = hidden_plots
                    .iter()
                    .filter(|(_, at, p)| *at == plots.len() && p.kind == PlotKind::Box)
                    .map(|(_, _, p)| p.y.clone())
                    .collect();
            }
            plots.push(plot);
        }
        if let Some(w) = hidden_warned.take() {
            self.warnings.truncate(w);
        }
        // A plot along a categorical axis stands at the row numbers 1, 2, 3 (see
        // [`Decoder::categorical_column`]), whichever column its x is: Origin places rows on
        // categories and ignores the x values. `17272468__all_statistics.opju` Graph4 names
        // `SI19Replicate` A for its axis (0.5 to 7.5) and plots against `A3SI1material` A (25
        // to 40); its thumbnail draws the points at the seven categories, where keeping the
        // values put all 16 plots of 6 such graphs off the axis.
        for p in hidden_plots.iter_mut().map(|h| &mut h.2).chain(&mut plots) {
            let k = usize::from(p.kind == PlotKind::Bar);
            if p.x.is_some() && category_cols[k].is_some() {
                p.x = None;
            }
        }
        // An error bar names the y dataset of its plot in its x field (0x23): true of all 49
        // error bars in the corpus, where only 20 follow their plot directly (the 8 of
        // 4950197 come after all 8 column plots; those of 5014790 Graph3 before their plots).
        for ((ci, shown), ty, yid, xid, off, style) in error_bars {
            if hidden_yid.contains(&xid) && !plot_yid.contains(&xid) {
                continue;
            }
            let target = plot_yid.iter().position(|&y| y == xid);
            let (Some(err), Some(k)) = (self.column_ref(yid), target) else {
                let why = if self.column_ref(yid).is_none() {
                    format!("its data (dataset {yid}) is not a worksheet column")
                } else {
                    format!(
                        "the plot it belongs to (dataset {xid}) was not decoded, e.g. skipped for its kind or data"
                    )
                };
                let what = if ty == 232 {
                    "data labels"
                } else {
                    "error bar"
                };
                self.warn(off, gname, format!("{what} not decoded: {why}"));
                continue;
            };
            if ty == 232 {
                let mut labels =
                    exodus_model::PointLabels::new(exodus_model::LabelFrom::Column(err));
                labels.color = style.and_then(|s| s.color);
                plots[k].style.labels = Some(labels);
                self.warn(
                    off,
                    gname,
                    "data labels drawn above their points; their own place and size are not read",
                );
                continue;
            }
            // One style for both directions: the y bars' where there are both.
            if ty != 233 || plots[k].style.error_bar.is_none() {
                plots[k].style.error_bar = style;
            }
            // A legend entry may name the error bar's own curve: it takes the sample of the
            // plot that carries the bars (`20767290` Graph11 names its plot 30 "Cp(T)"). A hidden
            // bar has no entry, as any hidden plot: Origin's thumbnails leave it out.
            if shown {
                model_index[ci] = Some(k);
            }
            if ty == 233 {
                plots[k].x_error = Some(err);
            } else {
                plots[k].y_error = Some(err);
            }
        }
        for (ci, mut p, shape) in std::mem::take(&mut texts.points) {
            match model_index.get(ci).copied().flatten() {
                Some(k) => {
                    // An open or filled symbol of its own, where the point keeps the plot's
                    // shape: `19228511__Fig3 bias_contact_...` Graph34 opens rows 2 and 3 of
                    // its filled blue squares (`Style`, `Style1`: interior 1), as Origin draws
                    // them.
                    let st = &plots[k].style;
                    if p.hollow == Some(st.symbol_hollow) || shape != Some(st.symbol) {
                        p.hollow = None;
                    }
                    if p.fill.is_some() || p.color.is_some() || p.hollow.is_some() {
                        // A point edited by hand overrides the colour its list gave it.
                        plots[k].style.points.retain(|s| s.row != p.row);
                        plots[k].style.points.push(p);
                    }
                }
                None if p.fill.is_some() || p.color.is_some() => self.warn(
                    off,
                    gname,
                    format!("point style for curve {ci}, which was not decoded; not drawn"),
                ),
                None => {}
            }
        }
        for p in &mut plots {
            p.style.points.sort_by_key(|s| s.row);
        }
        self.tick_table(&mut x, &layer.axis_params[0], &plots, off, gname);
        // Axis colours; Origin's automatic one is the colour of the layer's first plot for the
        // line, and the line's for the tick labels and the title.
        let first = plots.first().map_or_else(Rgba::default, |p| p.style.color);
        let first_left = (plots.iter().find(|p| !p.style.right_y)).map(|p| p.style.color);
        for (k, (axis, which)) in [(&mut x, "x"), (&mut y, "y")].into_iter().enumerate() {
            let first = first_left.filter(|_| k == 1).unwrap_or(first);
            // The records that hold the axis, also where a reversed other axis mirrors it.
            let far = matches!(
                crate::axis_flags::record_side(&layer.axis_params[k], k),
                AxisSide::Top | AxisSide::Right
            );
            let (line_at, label_at, other_at) = if far { (5, 4, 3) } else { (3, 2, 5) };
            let params = &layer.axis_params[k];
            let mut resolve =
                |index: usize, auto: Rgba, what: &str| match axis_colour(params, index) {
                    AxisColour::Rgb(c) => c,
                    AxisColour::Auto => auto,
                    AxisColour::Unknown(code) => {
                        self.warn(
                            off,
                            gname,
                            format!(
                                "{which} axis {what} colour code {code:#04x} not known; black used"
                            ),
                        );
                        Rgba::default()
                    }
                };
            axis.color = resolve(line_at, first, "line");
            let line = axis.color;
            axis.label_color = resolve(label_at, line, "tick label");
            axis.title_color = title_colours[k].unwrap_or(line);
            // A code nobody knows is worth a warning only where the line is seen.
            let known = !matches!(axis_colour(params, other_at), AxisColour::Unknown(_));
            if known || axis.opposite.shown {
                axis.opposite_color = Some(resolve(other_at, first, "opposite line"));
            }
            axis.settle_opposite();
        }
        if let Some(by) = self.panels.get(&layer.header.offset) {
            let by = by.join(", ");
            self.warn(
                off,
                gname,
                format!("trellis panels (split by {by}) not drawn: they lie on top of each other"),
            );
        }
        // Plots marked for a right Y axis of the layer's own (see `right_y`): that axis
        // takes the place of the left one's opposite line.
        let right_colour = plots
            .iter()
            .find(|p| p.style.right_y)
            .map(|p| p.style.color);
        let right_y = match (self.right_y.get(&layer.header.offset), right_colour) {
            (Some(&range), Some(colour)) if y.side == AxisSide::Left => {
                if y.scale != Scale::Linear {
                    self.warn(
                        off,
                        gname,
                        "right Y axis beside a scaled left one: its scale type is not read; drawn linear",
                    );
                }
                let mut right = self.right_axis(layer, &texts, range, colour, gname);
                right.title_offset =
                    (texts.title("YR")).and_then(|t| gap_of(Some(t.3), AxisSide::Right));
                y.opposite.shown = false;
                (y.opposite_color, y.opposite_width) = (None, None);
                if texts.title("YL").is_none() {
                    y.title.clear();
                }
                Some(Box::new(right))
            }
            _ => None,
        };
        // Text rectangles are in page units like the layer's frame; a label keeps its place
        // relative to the frame, as in Origin, whatever the axis ranges.
        let label = |t: RawText| {
            let (ax, ay) = text_anchor(t.rect, t.rotation);
            let label = TextLabel {
                text: t.text,
                x: if r > l { (ax - l) / (r - l) } else { 0.0 },
                y: if b > t_ { (ay - t_) / (b - t_) } else { 0.0 },
                size: t.size,
                rotation: t.rotation,
                color: t.color,
                font: t.font,
                frame: t.frame,
                sample_length: t.sample.0,
                sample_width: t.sample.1,
            };
            (label, t.on_page)
        };
        let frac = |x: f64, y: f64| {
            (
                if r > l { (x - l) / (r - l) } else { 0.0 },
                if b > t_ { (y - t_) / (b - t_) } else { 0.0 },
            )
        };
        // The colour scale shows the first colour-mapped plot, or else the first whose symbols
        // take their colours from a column; its rectangle is in page units.
        let color_scale = texts.color_scale.and_then(|raw| {
            // In a 3D layer the scale belongs to its first surface.
            let plot = match &space {
                Some(_) => 0,
                None => plots
                    .iter()
                    .position(|p| p.kind == PlotKind::ColorMap)
                    .or_else(|| plots.iter().position(|p| column_colors(p).is_some()))?,
            };
            let [rl, rt, rr, rb] = raw.rect;
            let (x, y) = frac(rl, rt);
            let (x1, y1) = frac(rr, rb);
            let known = raw.style.is_some();
            let style = raw.style.unwrap_or_default();
            // `%(?R,@LM)` is the title of a virtual matrix's values; for other plots it names
            // data as no model field does.
            let title = match plot_yid.get(plot).and_then(|y| matrix_titles.get(y)) {
                _ if style.title_hidden => String::new(),
                Some(z) => raw.title.replace("%(?R,@LM)", z),
                None => raw.title,
            };
            let title = if title.contains("%(") {
                self.warn(
                    raw.offset,
                    gname,
                    format!("colour scale title {title:?} names data; not drawn"),
                );
                String::new()
            } else {
                title
            };
            let map = match &space {
                Some(s) => &s.surfaces.first()?.map,
                None => plots[plot]
                    .style
                    .color_map
                    .as_ref()
                    .or_else(|| column_colors(&plots[plot]))?,
            };
            Some(ColorScale {
                plot,
                x,
                y,
                width: x1 - x,
                height: y1 - y,
                title,
                title_size: style.title_size,
                // A scale of a 3D graph lies the way its box does.
                horizontal: style.horizontal || (space.is_some() && x1 - x > y1 - y),
                labels_left: style.labels_left,
                title_beside: style.title_beside,
                labels: if known {
                    style.labels(&map.levels, self.decimal_comma)
                } else {
                    Vec::new()
                },
            })
        });
        let mut legend = texts.legend.map(label);
        let mut text_labels: Vec<(TextLabel, bool)> = texts.texts.into_iter().map(label).collect();
        let mut shapes: Vec<(Shape, bool)> = texts
            .shapes
            .into_iter()
            .map(|s| {
                let [rl, rt, rr, rb] = s.rect;
                let (anchor, from, to) =
                    s.ends
                        .unwrap_or((Anchor::Frame, frac(rl, rt), frac(rr, rb)));
                let shape = Shape {
                    kind: s.kind,
                    anchor,
                    from,
                    to,
                    color: s.color,
                    width: s.width,
                    dash: s.dash,
                    fill: s.fill,
                    begin: s.begin,
                    end: s.end,
                    points: s.points,
                };
                (shape, s.on_page)
            })
            .collect();
        let mut pictures: Vec<Picture> = Vec::new();
        for ([l, t, r, b], content) in std::mem::take(&mut texts.pictures) {
            let (picture, missed) = content.place(frac(l, t), frac(r, b));
            if !missed.is_empty() {
                let message = format!("a picture is not drawn in full: {}", missed.join(", "));
                self.warn(layer.header.offset, gname, message);
            }
            pictures.push(picture);
        }
        for ([l, t, r, b], name, offset, grid) in std::mem::take(&mut texts.tables) {
            self.graph_tables.push(crate::graph_table::PendingTable {
                graph: Default::default(),
                layer: usize::MAX,
                offset,
                name,
                from: frac(l, t),
                to: frac(r, b),
                grid,
            });
        }
        // Origin's "scale elements by a fixed factor" (f64 at 0x8B, 1 in 1184 of the 1361
        // corpus layers): stored font sizes, line widths and symbol sizes are drawn times this.
        // 16144462 Fig-7 stores 60 pt titles with 0.26; its title rects are 177 page units of
        // 600 dpi high, one line of 15.6 pt.
        let f = if lh.len() >= 0x93 { lh.f64(0x8B)? } else { 1.0 };
        if f.is_finite() && f > 0.0 && f <= 10.0 {
            if f != 1.0 {
                for a in space.iter_mut().flat_map(|s| &mut s.axes) {
                    a.title_size = a.title_size.map(|s| s * f);
                }
                for a in [&mut x, &mut y] {
                    a.title_size *= f;
                    a.label_size *= f;
                    a.tick_length *= f;
                    a.line_width *= f;
                    a.opposite_width = a.opposite_width.map(|w| w * f);
                    a.grid_major.width *= f;
                    a.grid_minor.width *= f;
                }
                // Text attached to the page keeps its size (16144462 fig6, factor 0.2: the
                // page-attached "I ac = 0.05 mA" is 13.9 pt in an 83 pt wide rect unscaled).
                for (t, on_page) in legend.iter_mut().chain(text_labels.iter_mut()) {
                    if !*on_page {
                        t.size *= f;
                    }
                }
                for (sh, on_page) in &mut shapes {
                    if !*on_page {
                        sh.width *= f;
                        for d in &mut sh.dash {
                            *d *= f;
                        }
                    }
                }
                for p in hidden_plots.iter_mut().map(|h| &mut h.2).chain(&mut plots) {
                    p.style.line_width *= f;
                    p.style.symbol_size *= f;
                    if let Some(l) = &mut p.style.labels {
                        l.size *= f;
                    }
                    if let Some(e) = &mut p.style.symbol_edge {
                        *e *= f;
                    }
                    for d in &mut p.style.dash {
                        *d *= f;
                    }
                    if let Some(l) = &mut p.style.drop_lines {
                        l.width *= f;
                        for d in &mut l.dash {
                            *d *= f;
                        }
                    }
                    if let Some(e) = &mut p.style.error_bar {
                        e.width *= f;
                        e.cap *= f;
                    }
                }
            }
        } else {
            self.warn(
                off,
                gname,
                format!("element scale factor {f} out of range; not applied"),
            );
        }
        // Where a drawn object lies in a 3D layer is not read.
        if space.is_some() && !shapes.is_empty() {
            self.warn(
                off,
                gname,
                format!("{} drawn object(s) on a 3D layer not drawn", shapes.len()),
            );
            shapes.clear();
        }
        // The shading between reference lines lies behind the drawn objects.
        if let Some(r) = self.ref_lines.get(&off) {
            let (fills, missing) = r.shapes(&x, &y);
            for m in missing {
                self.warn(off, gname, m);
            }
            if space.is_none() && polar.is_none() {
                shapes.splice(0..0, fills.into_iter().map(|s| (s, false)));
            }
        }
        self.hidden_layer = hidden_plots
            .into_iter()
            .map(|(curve, at, plot)| crate::decode::HiddenPlot { curve, at, plot })
            .collect();
        Ok(Some((
            Layer {
                frame,
                x,
                y,
                plots,
                texts: text_labels.into_iter().map(|(t, _)| t).collect(),
                legend: legend.map(|(t, _)| t),
                shapes: shapes.into_iter().map(|(s, _)| s).collect(),
                color_scale,
                pictures,
                tables: Vec::new(),
                polar,
                space: space.map(Box::new),
                link: None,
                right_y,
                exchanged: (layer.header.payload.get(EXCHANGE_AT))
                    .is_some_and(|b| b & EXCHANGE_BIT != 0),
            },
            model_index,
        )))
    }

    /// The right Y axis of a layer that has its own, from the far side's records of the
    /// Y axis and the `[from, to, step]` stored apart.
    fn right_axis(
        &mut self,
        layer: &LayerRec,
        texts: &LayerTexts,
        [from, to, step]: [f64; 3],
        first: Rgba,
        gname: &str,
    ) -> Axis {
        let params = &layer.axis_params[1];
        let side = AxisSide::Right;
        let mut axis = Axis {
            from,
            to,
            side,
            major_step: Some(step.abs()),
            // Its minor count is not found; one, Origin's default.
            minor_count: 1,
            position: self.axis_position(params, side, gname),
            tick_labels_hidden: labels_hidden(params, side),
            label_size: label_size(params, side),
            label_rotation: label_rotation(params, side),
            tick_length: tick_length(params, side),
            line: axis_lines(params, side).0,
            opposite: AxisLine {
                shown: false,
                ..AxisLine::default()
            },
            ..Axis::default()
        };
        axis.format.decimal_comma = self.decimal_comma;
        axis.format.decimals = label_decimals(params, side);
        axis.format.notation = label_notation(params, side).unwrap_or(Notation::Decimal);
        axis.line_width = line_widths(params, side).0.unwrap_or(0.0);
        let resolve = |index, auto| match axis_colour(params, index) {
            AxisColour::Rgb(c) => c,
            _ => auto,
        };
        axis.color = resolve(5, first);
        axis.label_color = resolve(4, axis.color);
        axis.title_color = axis.color;
        if let Some(&(_, ref text, size, _, colour, font)) = texts.title("YR") {
            axis.title.clone_from(text);
            axis.title_size = size;
            axis.title_font = font;
            axis.title_color = colour.unwrap_or(axis.color);
        }
        axis.factor = self.factor(texts, "OR", gname);
        axis.label_formula = label_formula(texts, "OR");
        axis
    }

    /// Where the axis line of `side` sits (liborigin's `formatAxis[i].axisPosition`): the low
    /// nibble of byte 0x25 of record 3 (near side) or 5 (far side) is 0 for the frame, 1 for
    /// an offset in percent (i16 at 0x37) and 2 for a value of the other axis (f64 at 0x2F).
    /// The percent is of the frame's size across the axis: 4998554 Graph1 layers 1 and 3 move
    /// their x axes by 11 % and the stored axis boxes sit 784 page units from the frame,
    /// 11 % of its height of 7119.
    fn axis_position(&mut self, params: &[Record], side: AxisSide, gname: &str) -> AxisPosition {
        let index = if matches!(side, AxisSide::Top | AxisSide::Right) {
            5
        } else {
            3
        };
        let Some(rec) = params.get(index) else {
            return AxisPosition::Frame;
        };
        let f = Fields::new(rec, "axis line");
        let (Ok(code), Ok(pct), Ok(at)) = (f.u8(0x25), f.i16(0x37), f.f64(0x2F)) else {
            return AxisPosition::Frame;
        };
        // A hidden axis line keeps its position settings (4998554 Graph1 layer 1, y at 14 %);
        // the model draws the axis anyway, so it stays on the frame where it is out of sight.
        if f.u8(0x26).is_ok_and(|b| b == 0) {
            return AxisPosition::Frame;
        }
        match code & 0x0F {
            0 => AxisPosition::Frame,
            1 if pct == 0 => AxisPosition::Frame,
            1 => AxisPosition::Offset(f64::from(pct) / 100.0),
            2 if at.is_finite() => AxisPosition::At(at),
            other => {
                self.warn(
                    rec.offset,
                    gname,
                    format!("axis position code {other} not decoded; axis drawn at the frame"),
                );
                AxisPosition::Frame
            }
        }
    }

    /// A plot of a function dataset (see [`crate::function`]): `None` when `yid` names no
    /// function, else the plot with its points, or `None` and a warning when the formula cannot
    /// be evaluated here.
    /// A curve of a dataset that stands in no worksheet (no `Book_` in its name): its stored
    /// values over those of its x dataset, else along its sampling interval, held as a function
    /// plot holds its points. `23820352__TBD2itcB.OPJ` RawITC draws the baseline
    /// `B8ITBD2CCBBASE` of its ITC trace so.
    fn loose_plot(
        &mut self,
        ch: &Fields<'_>,
        yid: u16,
        kind: PlotKind,
        gname: &str,
    ) -> Result<Option<Plot>> {
        if yid == 0 {
            return Ok(None);
        }
        // Without a `_` a dataset is a matrix sheet's, unless no matrix window holds it.
        let loose = |i: usize| {
            self.ds.get(i).filter(|d| {
                d.kind == DsKind::Matrix
                    && !d.name.contains('@')
                    && !self.matrix_of_ds.contains_key(&i)
                    && !self.virtual_ds.contains_key(&i)
            })
        };
        let Some(ds) = loose(usize::from(yid) - 1) else {
            return Ok(None);
        };
        let values = |d| match crate::decode::column_values(d, false, self.cp, &mut Vec::new()) {
            Ok(ColumnData::Numeric(v)) => Some(v),
            _ => None,
        };
        let Some(mut y) = values(ds) else {
            return Ok(None);
        };
        let name = ds.name.clone();
        let x = match usize::from(ch.u16(0x23)?).checked_sub(1) {
            None => {
                let (first, step) = sampling(&ds.rec.header.payload).unwrap_or((1.0, 1.0));
                (0..y.len()).map(|i| first + i as f64 * step).collect()
            }
            // A second dataset of the same kind: `22131617` Graph1H draws Clipb1 over Clipb2.
            Some(xi) => {
                let Some(x) = loose(xi).and_then(values) else {
                    return Ok(None);
                };
                y.truncate(x.len());
                let mut x: Vec<f64> = x;
                x.truncate(y.len());
                x
            }
        };
        let style = self.plot_style(ch, kind, gname)?;
        self.say(
            Severity::Note,
            ch.rec.offset,
            gname,
            format!("plot of {name}, a dataset no worksheet shows: drawn from its stored values"),
        );
        Ok(Some(Plot {
            name: name.clone(),
            kind,
            y: ColumnRef {
                book: String::new(),
                book_id: Default::default(),
                sheet: String::new(),
                column: name.clone(),
            },
            style,
            function: Some(FunctionCurve {
                formula: name,
                x,
                y,
            }),
            ..Plot::default()
        }))
    }

    fn function_plot(
        &mut self,
        ch: &Fields<'_>,
        yid: u16,
        kind: PlotKind,
        x_range: (f64, f64),
        gname: &str,
    ) -> Result<Option<Plot>> {
        let off = ch.rec.offset;
        let Some(ds) = usize::from(yid).checked_sub(1).and_then(|i| self.ds.get(i)) else {
            return Ok(None);
        };
        if ds.kind == DsKind::Column || ds.dtype & 0x81 != 0x81 || ds.name.contains('@') {
            return Ok(None);
        }
        let name = ds.name.clone();
        let h = Fields::new(&ds.rec.header, "function header");
        let (Ok(points), Ok(begin), Ok(step)) = (h.u32(0x21), h.f64(0x25), h.f64(0x2D)) else {
            return Ok(None);
        };
        let Some(text) = crate::function::formula_text(&ds.rec.data.payload) else {
            self.warn(
                off,
                gname,
                format!("function {name}: its formula is not stored as text; plot not drawn"),
            );
            return Ok(None);
        };
        let formula = match crate::function::Formula::parse(&text) {
            Ok(f) => f,
            Err(why) => {
                self.warn(
                    off,
                    gname,
                    format!("function {name} = {text}: {why}; plot not drawn"),
                );
                return Ok(None);
            }
        };
        let (x, cut) = crate::function::sample_x(points, begin, step, x_range);
        if cut {
            self.warn(
                off,
                gname,
                format!(
                    "function {name}: {points} points stored, {} drawn",
                    crate::function::MAX_POINTS
                ),
            );
        }
        let y = x
            .iter()
            .map(|&v| {
                Some(formula.eval(v))
                    .filter(|y| y.is_finite())
                    .unwrap_or(MISSING)
            })
            .collect();
        let style = self.plot_style(ch, kind, gname)?;
        Ok(Some(Plot {
            skipped: Vec::new(),
            heat: None,
            name: name.clone(),
            kind,
            x: None,
            y: ColumnRef {
                book: String::new(),
                book_id: Default::default(),
                sheet: String::new(),
                column: name,
            },
            y_error: None,
            x_error: None,
            y_offset: 0.0,
            x_offset: 0.0,
            y_factor: None,
            x_sampling: None,
            style,
            rows: None,
            cells: None,
            function: Some(FunctionCurve {
                formula: text,
                x,
                y,
            }),
        }))
    }

    fn plot_style(&mut self, ch: &Fields<'_>, kind: PlotKind, gname: &str) -> Result<PlotStyle> {
        let off = ch.rec.offset;
        let mut said = Vec::new();
        let style = derive_plot_style(ch, kind, &mut |m| said.push(m))?;
        for m in said {
            self.warn(off, gname, m);
        }
        Ok(style)
    }
}

/// The style of a plot from its curve header, as the reader makes it (before the layer's element
/// factor); what the reader would warn about goes to `warn`. The writer derives the style of a
/// plot it changed with this, so what it writes and what is read back cannot drift apart.
pub(crate) fn derive_plot_style(
    ch: &Fields<'_>,
    kind: PlotKind,
    warn: &mut dyn FnMut(String),
) -> Result<PlotStyle> {
    let line_width = f64::from(ch.u16(0x15)?) / 500.0;
    let symbol_size = f64::from(ch.u16(0x19)?) / 500.0;
    let shape = ch.u8(0x17)?;
    let shows_symbols = matches!(kind, PlotKind::Scatter | PlotKind::LineSymbol);
    let symbol = match symbol_of(shape) {
        Some(s) if shows_symbols => s,
        // Other kinds draw no symbol; the stored shape means nothing for them.
        _ if !shows_symbols => Symbol::None,
        _ => {
            warn(format!(
                "symbol shape {shape} (number or letter) has no model equivalent; square used"
            ));
            Symbol::Square
        }
    };
    // Interior 1 to 7 (open, dot, hollow, plus, x, minus, pipe) leave the symbol unfilled,
    // as in LabPlot's importer; 0 is solid, 8 to 11 half filled.
    let symbol_hollow = matches!(ch.u8(0x18)?, 1..=7);
    // A box chart's outline style is not at 0x12: 5004700 Figure4C stores 255 there.
    let style_code = if kind == PlotKind::Box {
        0
    } else {
        ch.u8(0x12)?
    };
    let dash = match dash_pattern(style_code) {
        Some(units) => {
            // Origin's dashes grow with the line; a hairline keeps them visible.
            let w = if line_width > 0.0 {
                line_width.max(0.5)
            } else {
                1.0
            };
            units.iter().map(|u| u * w).collect()
        }
        None => {
            warn(format!("line style {style_code} not known; drawn solid"));
            Vec::new()
        }
    };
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
    // A box chart takes the symbol colour too: `11234499__Figure_3_ALL_Parameters.opju`
    // Graph1 stores 0x13, 1, 1, 0 at 0x132 for its grey, red, red and black boxes, and
    // red (1) at 0x16A for all four.
    let raw = match (kind, symbol_colour) {
        (PlotKind::Scatter | PlotKind::Box, Some(c)) if !(c[3] == 0xFF && c[0] == 0xF7) => Some(c),
        _ => line_colour,
    };
    // Column, bar and box fill: an RGB colour at 0xC2 (`19818494__Hydrogenolysis-PG_Data.opju`
    // Pd_Mo_160C_190C stores 24 35 72 01, 00 83 cc 01, b1 bd 00 01 for its navy, blue and
    // olive stacks, the colours of Origin's thumbnail). Other encodings keep the plot colour.
    let fill = if matches!(
        kind,
        PlotKind::Column
            | PlotKind::Bar
            | PlotKind::StackedColumn
            | PlotKind::Box
            | PlotKind::StackedArea
    ) && ch.len() >= 0xC6
    {
        match colour(ch.bytes(0xC2, 4)?) {
            Colour::Rgb(c) => Some(c),
            Colour::Unresolved(_) => None,
        }
    } else {
        None
    };
    // The fill's pattern: byte 0xCE, its colour at 0xCA (f7 ff ff ff: the border's). 0 is
    // plain (every one of 13294 line curves, 277 of 315 columns). 3 draws rising lines
    // (`22010537__MOD_inks` Graph46, the "used" columns); 2 and 5 draw both diagonals
    // (`15300633__Carbon_Trends_Paper_Data` Graph3, the NaCl columns; `20426478__Fig12-16`
    // Fig16, the first and third of each group, as their legend boxes). 1 and 4 show no lines
    // in `22852285__Static_mechanical_tests` Graph_All_50's thumbnail and are left plain,
    // but for 1 on white.
    let hatch = if matches!(
        kind,
        PlotKind::Column | PlotKind::Bar | PlotKind::StackedColumn | PlotKind::Box
    ) && ch.len() > 0xCE
    {
        let color = match colour(ch.bytes(0xCA, 4)?) {
            Colour::Rgb(c) => Some(c),
            Colour::Unresolved(_) => None,
        };
        match ch.u8(0xCE)? {
            2 | 5 => Some(Hatch { cross: true, color }),
            3 => Some(Hatch {
                cross: false,
                color,
            }),
            // On a white fill the pattern is all that names the series: fine rising lines in
            // its colour (`19549171__Small_Science_Paper` Fig6a to 6d and
            // `15300633__Carbon_Trends_Paper_Data` Figure5a, the NaCl columns).
            1 if color.is_some() && fill == Some(Rgba(255, 255, 255, 255)) => Some(Hatch {
                cross: false,
                color,
            }),
            0 | 1 | 4 => None,
            // A box chart's column form is filled like a column; its other forms draw no
            // pattern.
            _ if kind == PlotKind::Box => None,
            n => {
                warn(format!(
                    "fill pattern {n} not known; the fill is drawn plain"
                ));
                None
            }
        }
    } else {
        None
    };
    // A scatter plot whose symbol edge has no colour (`fc`) shows only the inside, the colour
    // at 0x12E: `19160474__DySbTe_graphs.opju` Graph2 (61 9f c9) has blue points in its
    // thumbnail, `19228511__Fig2 metal_MoS2_fatband.opju` Graph5 (palette 11) green ones. The
    // model has no edge without colour, so the edge takes the inside's.
    let inside_only = match (kind, symbol_colour) {
        (PlotKind::Scatter, Some([0xFC, _, _, 0xFF])) if ch.len() >= 0x132 => {
            match colour(ch.bytes(0x12E, 4)?) {
                Colour::Rgb(c) => Some(c),
                Colour::Unresolved(_) => None,
            }
        }
        _ => None,
    };
    let color = match raw.map(colour) {
        _ if inside_only.is_some() => inside_only.unwrap_or_default(),
        Some(Colour::Rgb(c)) => c,
        // Origin draws the automatic colour (`f7`) of a line or symbol black, wherever the
        // plot stands in its layer: `21494326__Fig5_6_7_8_9_11_12.opju` Fig9 second of three,
        // `21966320__ProteinDenat_Analysis.opju` Graph6 the eighth (the fitted line),
        // `24531040__09_doksuri.opju` Graph4, `20812208__Figure_4.opju` LSVallGraph.
        Some(Colour::Unresolved("automatic colour"))
            if matches!(
                kind,
                PlotKind::Line | PlotKind::LineSymbol | PlotKind::Scatter
            ) =>
        {
            Rgba(0, 0, 0, 255)
        }
        // Symbols coloured by a column: [`crate::graph_by_column`] gives each its colour, and
        // says so where it cannot.
        Some(Colour::Unresolved(_))
            if shows_symbols && matches!(raw, Some([101..=199, 0, 0x40, 0])) =>
        {
            Rgba(0, 0, 0, 255)
        }
        // An automatic outline of a filled column or box: the fill stands for the plot.
        Some(Colour::Unresolved(_)) if fill.is_some() => fill.unwrap_or_default(),
        Some(Colour::Unresolved(why)) => {
            warn(format!("plot colour not resolved ({why}); black used"));
            Rgba::default()
        }
        None => {
            warn("curve header too short for a colour; black used".into());
            Rgba::default()
        }
    };
    let fill = crate::graph_area::see_through(ch, kind, fill, color)?;
    // A line-and-symbol plot draws its symbols in the symbol colour when one is set: 192 of
    // the corpus's 1 967 such curves store one that differs from the line's
    // (`19160428__ErSbTe-graphs.opju` C_T_H0: blue (3) at 0x132, black at 0x16A, blue points
    // in the thumbnail).
    let symbol_color = match (kind, symbol_colour.map(colour)) {
        (PlotKind::LineSymbol, Some(Colour::Rgb(c))) if c != color => Some(c),
        _ => None,
    };
    // The inside of an open symbol: the colour at 0x12E, the symbol's edge being 0x132.
    // `17272468__all_statistics.opju` Graph21 stores interior 1 (open), blue (1e 3c ff 01)
    // at 0x12E and black at 0x132, and its thumbnail shows blue circles with a dark edge;
    // Graph22 teal squares, light grey circles and dark grey triangles the same way.
    // Automatic (`f7`) leaves the inside empty.
    let symbol_fill = if symbol_hollow && shows_symbols && ch.len() >= 0x132 {
        match colour(ch.bytes(0x12E, 4)?) {
            Colour::Rgb(c) => Some(c),
            Colour::Unresolved(_) => None,
        }
    } else {
        None
    };
    // The edge of an open symbol: byte 0x136 in percent of half the symbol size, `ff` for
    // the usual thin edge (413 of 749 open corpus curves; the values seen are 10, 15, 20,
    // 30, 40, 50, 60). `19228511__Fig3 bias_contact_...` Graph34 stores 40 for its 40 pt
    // open triangles, and Origin draws their red outline about 9 pt wide (4 px of the
    // side-by-side at 2.3 pt per px): 40 % of 20 pt, where 40 % of 40 pt would close them.
    let symbol_edge = if symbol_hollow && shows_symbols && ch.len() > 0x136 {
        match ch.u8(0x136)? {
            0xFF => None,
            p => Some(symbol_size * f64::from(p) / 200.0),
        }
    } else {
        None
    };
    let code = ch.u8(0x11)?;
    let lined = matches!(kind, PlotKind::Line | PlotKind::LineSymbol | PlotKind::Area);
    let connect = if !lined {
        Connect::Straight
    } else {
        connect_of(code).unwrap_or_else(|| {
            warn(format!(
                "line connection {code} not known; straight lines drawn"
            ));
            Connect::Straight
        })
    };
    Ok(PlotStyle {
        by_column: None,
        right_y: false,
        labels: None,
        fill,
        color,
        line_width,
        symbol,
        symbol_size,
        symbol_hollow,
        dash,
        connect,
        symbol_color,
        symbol_fill,
        symbol_edge,
        area: crate::graph_area::area_of(ch, kind, warn)?,
        percent: crate::graph_area::percent_of(ch, kind)?,
        column_width: if ch.len() >= 0x33 {
            crate::graph_area::column_width_of(ch.bytes(0x2F, 4)?, kind)
        } else {
            None
        },
        drop_lines: crate::graph_area::drop_lines_of(ch, kind, warn)?,
        error_bar: None,
        box_form: BoxForm::default(),
        box_quartiles: Default::default(),
        box_mean: false,
        box_join: false,
        points: Vec::new(),
        color_map: None,
        gradient: None,
        hatch,
    })
}

/// An error bar curve's own style: line width (0x15) and cap length (0x19) in 1/500 pt before
/// the layer's element factor, and its colour (0x16A, `f7`: the plot's). The defaults Origin
/// writes, 250 and 4000, are its 0.5 pt line and 8 pt cap. Scaled with the layer's other
/// sizes.
fn error_style(h: &crate::records::Record) -> Option<exodus_model::ErrorBar> {
    let b = &h.payload;
    let u16_at = |at: usize| {
        b.get(at..at + 2)
            .map(|v| f64::from(u16::from_le_bytes([v[0], v[1]])) / 500.0)
    };
    let band = crate::graph_area::band_of(&h.payload);
    // A band's own lines are switched off with `fc`, no colour.
    let lines_off = band.is_some() && b.get(0x16A) == Some(&0xFC);
    Some(exodus_model::ErrorBar {
        band,
        width: if lines_off { 0.0 } else { u16_at(0x15)? },
        cap: u16_at(0x19)?,
        color: b.get(0x16A..0x16E).and_then(|c| match colour(c) {
            Colour::Rgb(c) => Some(c),
            Colour::Unresolved(_) => None,
        }),
    })
}

/// Origin's line connection (curve header 0x11, liborigin's `GraphCurve::LineConnect`). The
/// corpus stores 1 in 6 714 line and line-symbol plots, 8 (B-spline) in 154, 9 (spline) in 6,
/// 13 (step, horizontal centre) in 3, 2 in 3, 15 (Bezier) in 1 and 0 (no line) in 8 line-symbol
/// plots. Proof of 8: the plots of `10715905__FigureS6.opju` Graph1 store 8 and Origin's
/// thumbnail draws them as smooth curves, the 20 series bending past x = 0.05.
pub(crate) fn connect_of(code: u8) -> Option<Connect> {
    Some(match code {
        0 => Connect::NoLine,
        1 => Connect::Straight,
        2 => Connect::Segments2,
        3 => Connect::Segments3,
        8 => Connect::BSpline,
        // Modified Bezier and Akima Spline: which code is which is not known.
        7 | 10 => Connect::Akima,
        9 => Connect::Spline,
        11 => Connect::StepHorizontal,
        12 => Connect::StepVertical,
        13 => Connect::StepHorizontalCenter,
        14 => Connect::StepVerticalCenter,
        15 => Connect::Bezier,
        _ => return None,
    })
}

/// The sampling interval of a dataset, for a curve without an x dataset: f64 0x25 the first x
/// and 0x2D the step of its header, 1 and 1 (the row numbers) unless "Set Sampling Interval"
/// was used. `23333679__Bi2Se2Te.opju` xx_77K stores 0.0156 and 5e-6 and `20114138__2026
/// _Nidoped_figures.opju` Graph2 -25 and 38.9; their previews draw those values.
pub(crate) fn sampling(header: &[u8]) -> Option<(f64, f64)> {
    let f = |at: usize| {
        header
            .get(at..at + 8)
            .and_then(|b| b.try_into().ok())
            .map(f64::from_le_bytes)
            .filter(|v| v.is_finite() && !exodus_model::is_missing(*v))
    };
    let (first, step) = (f(0x25)?, f(0x2D)?);
    (step != 0.0 && (first, step) != (1.0, 1.0)).then_some((first, step))
}

/// The levels of a plot whose symbols take their colours from a column.
fn column_colors(p: &Plot) -> Option<&ColorMap> {
    Some(&p.style.by_column.as_ref()?.color.as_ref()?.1)
}

/// Origin's line styles (curve header 0x12; liborigin's `GraphCurve::LineStyle`, LabPlot maps
/// them to Qt pens) as dash and gap lengths in line widths. Solid is empty.
pub(crate) fn dash_pattern(code: u8) -> Option<&'static [f64]> {
    Some(match code {
        0 => &[],
        1 => &[4.0, 2.0],                     // dash
        2 => &[1.0, 2.0],                     // dot
        3 => &[4.0, 2.0, 1.0, 2.0],           // dash dot
        4 => &[4.0, 2.0, 1.0, 2.0, 1.0, 2.0], // dash dot dot
        5 => &[2.0, 1.0],                     // short dash
        6 => &[1.0, 1.0],                     // short dot
        7 => &[2.0, 1.0, 1.0, 1.0],           // short dash dot
        _ => return None,
    })
}

/// Removes the breaks an axis cannot show, in position order, and says why for each: a break
/// whose range is not strictly inside the axis range or not past the previous break (Origin
/// keeps the settings of a break whose range the axis no longer reaches), or whose position is
/// not between 0 and 100 % after the previous one. Before this, one such break made the whole
/// graph fail to lay out.
fn drop_unusable_breaks(axis: &mut exodus_model::Axis) -> Vec<String> {
    let (from, to) = (axis.from, axis.to);
    let sign = if to >= from { 1.0 } else { -1.0 };
    let key = |v: f64| v * sign;
    let mut breaks = std::mem::take(&mut axis.breaks);
    breaks.sort_by(|a, b| a.position.total_cmp(&b.position));
    let mut dropped = Vec::new();
    let (mut start, mut last_pos) = (from, 0.0);
    for b in breaks {
        let (lo, hi) = (b.from.min(b.to), b.from.max(b.to));
        let (end, next) = if sign > 0.0 { (lo, hi) } else { (hi, lo) };
        let finite = b.from.is_finite() && b.to.is_finite() && b.position.is_finite();
        let why = if !finite {
            Some("is not a finite number")
        } else if !(key(start) < key(end)
            && (key(end) < key(next) || b.from == b.to && key(end) == key(next))
            && key(next) < key(to))
        {
            Some("lies outside the axis range or overlaps the previous break")
        } else if b.position <= last_pos || b.position >= 1.0 {
            Some("sits outside the axis or before the previous break")
        } else {
            None
        };
        match why {
            Some(why) => dropped.push(format!(
                "{}..{} at {} % {why} (axis {from}..{to})",
                b.from,
                b.to,
                b.position * 100.0
            )),
            None => {
                start = next;
                last_pos = b.position;
                axis.breaks.push(b);
            }
        }
    }
    dropped
}

/// The file stores an axis break's position as a percent of the axis length (30.0 for 30 %);
/// the model holds a fraction.
fn break_fraction(percent: f64) -> f64 {
    percent / 100.0
}

/// The breaks of the axis with record code `code` (2 x, 4 y), derived from the break records'
/// payloads exactly as the reader derives them (shown records of that axis in order, positions
/// made proportional, unusable breaks dropped), for the writer to predict what a changed list
/// reads back as. Returns what was dropped and why. `Err` when a record holds something the
/// reader would warn about (a log scale after the break, an unusable step or minor count), which
/// the writer cannot prove it keeps.
pub(crate) fn derive_breaks(
    axis: &mut exodus_model::Axis,
    code: u8,
    records: &[&[u8]],
) -> std::result::Result<Vec<String>, String> {
    axis.breaks.clear();
    for p in records {
        let rec = Record {
            offset: 0,
            payload: p.to_vec(),
        };
        let bh = Fields::new(&rec, "axis break");
        let c = bh.u8(0x02).map_err(|e| e.to_string())?;
        if c != code {
            continue;
        }
        let percent = bh.f64(0x23).map_err(|e| e.to_string())?;
        let (from, to) = (
            bh.f64(0x0B).map_err(|e| e.to_string())?,
            bh.f64(0x13).map_err(|e| e.to_string())?,
        );
        let auto = percent == AUTO_BREAK_PERCENT && from != to;
        let (step_after, minor_after) = if auto {
            (None, None)
        } else {
            if bh.u8(0x2B).is_ok_and(|v| v != 0) {
                return Err("a break with a log scale after it".into());
            }
            let step = bh.f64(0x1B).map_err(|e| e.to_string())?;
            let (step, minor, why) = after_break_ticks(step, bh.u8(0x2C).ok());
            if let Some(why) = why {
                return Err(format!("a break with {why}"));
            }
            (step, minor)
        };
        axis.breaks.push(AxisBreak {
            from,
            to,
            position: if auto {
                f64::NAN
            } else {
                break_fraction(percent)
            },
            step_after,
            minor_after,
        });
    }
    proportional_breaks(axis);
    Ok(drop_unusable_breaks(axis))
}

/// The settings of a colour scale: the m bytes [`scale_title`] describes.
fn scale_settings(b: &[u8]) -> Option<&[u8]> {
    let tag = b.windows(4).position(|w| w == [0x69, 0x11, 0x11, 0x11])?;
    let u32_at = |o: usize| -> Option<usize> {
        let w = b.get(o..o.checked_add(4)?)?;
        Some(u32::from_le_bytes([w[0], w[1], w[2], w[3]]) as usize)
    };
    let n = u32_at(tag + 8)?;
    let m_at = tag.checked_add(12)?.checked_add(n)?;
    let m = u32_at(m_at)?;
    b.get(m_at + 4..(m_at + 4).checked_add(m)?)
}

/// The title of a colour scale from its `SPECTRUM` block 2: after the tag `69 11 11 11` come
/// u16, u16, u32 n, n bytes, u32 m and m token-coded bytes; their first record (a length byte,
/// then that many bytes) holds the title as a length byte and the text, then the record's last
/// byte `01` and `00 02`. Proof: `22643708__AlGaAs_data.opju` figure4c1 `14` and "\\b(Intensity (a.u.))"
/// shown above its bar; `4012308__data.opju` Graph1 `09` "power (W)"; scales with no title
/// (`19114867__PL.opju` Graph36C) hold no such run. `None` when the block has none.
fn scale_title(b: &[u8]) -> Option<&[u8]> {
    let data = scale_settings(b)?;
    let len = usize::from(*data.first()?);
    // The record's last byte is the `01` after the text.
    (1..len.min(data.len())).find_map(|p| {
        let n = usize::from(data[p]);
        if n == 0 || p + n > len {
            return None;
        }
        let text = data.get(p + 1..p + 1 + n)?;
        let after = data.get(p + 1 + n..p + 4 + n)?;
        (after == [1, 0, 2] && text.iter().all(|&c| c >= 0x20 && c != 0x7F)).then_some(text)
    })
}

/// A break stored at exactly 50 % (Origin's default) is drawn with one scale across the axis:
/// each segment gets the share of the axis its range has, and the segment after the break
/// keeps the axis's step. Measured on the thumbnails, all five such graphs: `19114867__PL`
/// Graph187 (1.40 to 1.57, break 1.46 to 1.52: 14.4 and 14.5 px per 0.01 either side, the
/// break at 54 % where 50 % is stored), `22304099` SULT4A1_PFF (57 %), `24349047` Graph1
/// (top axis 210 to 700, break 370 to 580: 32 px per 50 either side, 57 %), `23487298`
/// summerTSformal_260416cha and `19818494` Inductionperiod (step 5 after the break where 10 is
/// stored). Breaks moved elsewhere keep their position and their own step: `6623361` Graph7b
/// (30 %, 0 to 4 by 1, then 25 to 300 by 25 as stored), `22304099` Graph2 (75 %, not the
/// 79 % of one scale), `22937353` Localdocking_v03-Graph (25 %).
const AUTO_BREAK_PERCENT: f64 = 50.0;

/// The step and minor count after a break (f64 at 0x1B, byte 0x2C; liborigin names both), or
/// `None` and why for values no axis can draw: a step that is not a positive number, more than
/// 100 minor ticks (the plot refuses those).
fn after_break_ticks(step: f64, minor: Option<u8>) -> (Option<f64>, Option<u32>, Option<String>) {
    let mut why = None;
    let step = if step.is_finite() && step > 0.0 {
        Some(step)
    } else {
        why = Some(format!("step {step} after the break is not usable"));
        None
    };
    let minor = match minor {
        Some(m) if m <= 100 => Some(u32::from(m)),
        Some(m) => {
            why = Some(format!("{m} minor ticks after the break are too many"));
            None
        }
        None => None,
    };
    (step, minor, why)
}

/// Gives each break marked automatic (position NaN) the place one scale across the axis puts
/// it: the share of the axis the kept ranges before it take, in the axis's scale. A break whose
/// place cannot be worked out (a range outside the axis, a scale with no such share) keeps NaN
/// and is dropped as unusable after this.
fn proportional_breaks(axis: &mut exodus_model::Axis) {
    if !axis.breaks.iter().any(|b| b.position.is_nan()) {
        return;
    }
    let t = |v: f64| match axis.scale {
        Scale::Linear => Some(v),
        Scale::Log10 | Scale::Ln | Scale::Log2 => (v > 0.0).then(|| v.ln()),
        Scale::Reciprocal => (v != 0.0).then_some(1.0 / v),
        Scale::Probability => None,
    };
    let (Some(a), Some(z)) = (t(axis.from), t(axis.to)) else {
        return;
    };
    let sign = if z >= a { 1.0 } else { -1.0 };
    // Gaps in the scale's units, ordered along the axis.
    let mut gaps: Vec<(usize, f64, f64)> = Vec::new();
    for (i, b) in axis.breaks.iter().enumerate() {
        let (Some(p), Some(q)) = (t(b.from), t(b.to)) else {
            continue;
        };
        let (lo, hi) = if (q - p) * sign >= 0.0 {
            (p, q)
        } else {
            (q, p)
        };
        // Only ranges inside the axis take a share; the others are dropped afterwards.
        if (lo - a) * sign > 0.0 && (z - hi) * sign > 0.0 {
            gaps.push((i, lo, hi));
        }
    }
    gaps.sort_by(|x, y| (x.1 * sign).total_cmp(&(y.1 * sign)));
    let total = (z - a).abs();
    let cut: f64 = gaps.iter().map(|g| (g.2 - g.1).abs()).sum();
    let kept = total - cut;
    if !(kept > 0.0 && kept.is_finite()) {
        return;
    }
    let mut removed = 0.0;
    for &(i, lo, hi) in &gaps {
        let before = (lo - a) * sign - removed;
        if axis.breaks[i].position.is_nan() {
            axis.breaks[i].position = before / kept;
        }
        removed += (hi - lo).abs();
    }
}

/// An arrow head's width or length in points from the stored u32 (points times 500). A
/// crafted file can store up to 4e9; a head is at most 100 pt, which no corpus file nears.
fn head_size(raw: u32) -> f64 {
    f64::from(raw.min(50_000)) / 500.0
}

#[cfg(test)]
mod break_tests {
    use super::{
        break_fraction, dash_pattern, eval_factor, integration_area, legend_sample,
        renumber_legend, symbol_of, text_anchor,
    };
    use exodus_model::{Rgba, Symbol};

    /// The `SYSTEM` node of the TGA Graph13 legend as stored, and crafted damage.
    #[test]
    fn legend_samples() {
        let f = |v: f64| v.to_le_bytes().to_vec();
        let mut node = b"\x01\x0bSYSTEM\x03\x00".to_vec();
        for part in [
            &[0x74, 1, 0x98, 1, 2][..],
            &f(-20.0),
            &[0x8a, 1, 2],
            &f(-100.0),
            &[0, 0xac, 3, 1, 0x62, 2],
            &f(30.0),
            &[0, 0, 0x76, 1, 0x98, 1, 2],
            &f(-500.0),
            &[0, 0],
        ] {
            node.extend_from_slice(part);
        }
        assert_eq!(legend_sample(&node), (0.2, 5.0));
        // Cut inside the second value: the first is kept.
        assert_eq!(legend_sample(&node[..node.len() - 6]), (0.2, 0.0));
        // Another record, or nothing.
        assert_eq!(legend_sample(b"\x01\x0bOTHER"), (0.0, 0.0));
        assert_eq!(legend_sample(&[]), (0.0, 0.0));
        // Nodes nested past the bound are not followed (no growth from file values), and a
        // value that is not finite or absurd is ignored.
        let mut deep = b"\x01\x0bSYSTEM\x03\x00".to_vec();
        for _ in 0..100_000 {
            deep.extend_from_slice(&[0x74, 1]);
        }
        deep.extend_from_slice(&[0x98, 1, 2]);
        deep.extend_from_slice(&f(-20.0));
        assert_eq!(legend_sample(&deep), (0.0, 0.0));
        let mut bad = b"\x01\x0bSYSTEM\x03\x00\x74\x01\x98\x01\x02".to_vec();
        bad.extend_from_slice(&f(f64::NAN));
        assert_eq!(legend_sample(&bad), (0.0, 0.0));
        // An unending varint stops.
        let mut v = b"\x01\x0bSYSTEM\x03\x00".to_vec();
        v.extend_from_slice(&[0xff; 64]);
        assert_eq!(legend_sample(&v), (0.0, 0.0));
    }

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
        // One lost sample on a line takes its own entry only.
        let maps1 = vec![vec![Some(0), None]];
        let (t, lost) = renumber_legend("\\l(2) a \\l(1) b \\l(2) c\r\n\\l(2) d\r\n", 0, &maps1);
        assert_eq!((t.as_str(), lost.len()), ("\\l(1) b \r\n", 3));
        // Layer 1: curve 2 is an error bar, so Origin's plot 3 is the model's plot 2.
        let maps = vec![vec![Some(0), None, Some(1)], vec![Some(0)]];
        let (t, lost) = renumber_legend(
            "\\l(1) %(1)\r\n\\l(3, Size: 10 ) %(3,@LG)\r\n\\l(2) %(2.1) %(?Y) 100%",
            0,
            &maps,
        );
        assert_eq!(t, "\\l(1) %(1)\r\n\\l(2, Size: 10 ) %(2,@LG)\r\n");
        assert_eq!(lost, ["2"]);
    }

    #[test]
    fn label_variables_of_vertical_lines() {
        use super::{format_value, substitute_values, vertical_line_x};
        let lines = vec![
            ("vline4".to_string(), 309.0),
            ("vline5".to_string(), 313.801_358),
        ];
        let (t, _) = substitute_values("$(vline5.x1, x)|$(VLINE5.X2, x)", &lines);
        assert_eq!(t, "313.8|313.8");
        let (t, u) = substitute_values("$(vline5.x, x) eV", &lines);
        assert_eq!((t.as_str(), u.len()), ("313.8 eV", 0));
        let (t, _) = substitute_values("$(vline4.x, x).0 eV", &lines);
        assert_eq!(t, "309.0 eV");
        let (t, u) = substitute_values("$(other.x, x) a $(vline5.x, %q) $(", &lines);
        assert_eq!(t, "$(other.x, x) a $(vline5.x, %q) $(");
        assert_eq!(u, ["$(other.x, x)", "$(vline5.x, %q)"]);
        assert_eq!(format_value(312.806_451, "*2").as_deref(), Some("310"));
        assert_eq!(format_value(312.806_451, ".2").as_deref(), Some("312.81"));
        assert_eq!(format_value(1.0, "*999").as_deref(), Some("1"));
        let mut b1 = vec![0u8; 0x40];
        b1[0x20..0x28].copy_from_slice(&312.5f64.to_le_bytes());
        b1[0x28..0x30].copy_from_slice(&312.5f64.to_le_bytes());
        assert_eq!(vertical_line_x(&b1), Some(312.5));
        assert_eq!(vertical_line_x(&b1[..0x2F]), None);
        b1[0x28..0x30].copy_from_slice(&f64::NAN.to_le_bytes());
        assert_eq!(vertical_line_x(&b1), None);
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
    fn dash_styles() {
        assert_eq!(dash_pattern(0), Some(&[][..]));
        assert_eq!(dash_pattern(1), Some(&[4.0, 2.0][..]));
        assert_eq!(dash_pattern(5), Some(&[2.0, 1.0][..]));
        assert_eq!(dash_pattern(7).map(<[f64]>::len), Some(4));
        assert_eq!(dash_pattern(8), None);
    }

    #[test]
    fn rotated_text_starts_at_the_corner_it_reads_from() {
        let r = [10.0, 20.0, 30.0, 80.0];
        assert_eq!(text_anchor(r, 0.0), (10.0, 20.0));
        assert_eq!(text_anchor(r, 90.0), (10.0, 80.0));
        assert_eq!(text_anchor(r, 180.0), (30.0, 80.0));
        assert_eq!(text_anchor(r, 270.0), (30.0, 20.0));
        assert_eq!(text_anchor(r, -90.0), (30.0, 20.0));
        assert_eq!(text_anchor(r, 1e300), text_anchor(r, 1e300));
    }

    #[test]
    fn a_zero_length_break_is_kept_inside_the_axis_and_dropped_outside() {
        use exodus_model::{Axis, AxisBreak};
        let zero = |at: f64| AxisBreak {
            from: at,
            to: at,
            position: 0.5,
            step_after: Some(10.0),
            ..AxisBreak::default()
        };
        let mut a = Axis {
            from: -180_000.0,
            to: 80.0,
            breaks: vec![zero(0.0)],
            ..Axis::default()
        };
        assert!(super::drop_unusable_breaks(&mut a).is_empty());
        assert_eq!(a.breaks, vec![zero(0.0)]);
        // at the axis end it divides nothing
        let mut a = Axis {
            from: 0.0,
            to: 80.0,
            breaks: vec![zero(0.0), zero(80.0), zero(200.0)],
            ..Axis::default()
        };
        assert_eq!(super::drop_unusable_breaks(&mut a).len(), 3);
    }

    #[test]
    fn breaks_the_axis_cannot_show_are_dropped_not_fatal() {
        use exodus_model::{Axis, AxisBreak};
        let br = |from, to, position| AxisBreak {
            from,
            to,
            position,
            ..AxisBreak::default()
        };
        let mut a = Axis {
            from: 0.0,
            to: 52.0,
            breaks: vec![
                br(20.0, 40.0, 0.5),
                br(45.0, 60.0, 0.8),
                br(30.0, 35.0, 0.6),
            ],
            ..Axis::default()
        };
        let dropped = super::drop_unusable_breaks(&mut a);
        assert_eq!(a.breaks, vec![br(20.0, 40.0, 0.5)]);
        assert_eq!(dropped.len(), 2, "{dropped:?}");
        // a reversed axis keeps a break inside it
        let mut a = Axis {
            from: 300.0,
            to: 0.0,
            breaks: vec![br(4.5, 5.0, 0.3), br(10.0, 20.0, 1.0)],
            ..Axis::default()
        };
        assert_eq!(super::drop_unusable_breaks(&mut a).len(), 1);
        assert_eq!(a.breaks, vec![br(4.5, 5.0, 0.3)]);
    }

    #[test]
    fn automatic_breaks_keep_one_scale() {
        use exodus_model::{Axis, AxisBreak, Scale};
        let auto = |from, to| AxisBreak {
            from,
            to,
            position: f64::NAN,
            ..AxisBreak::default()
        };
        // 19114867__PL Graph187: 1.40 to 1.57, break 1.46 to 1.52: 0.06 of 0.11 kept.
        let mut a = Axis {
            from: 1.4,
            to: 1.57,
            breaks: vec![auto(1.46, 1.52)],
            ..Axis::default()
        };
        super::proportional_breaks(&mut a);
        assert!((a.breaks[0].position - 0.06 / 0.11).abs() < 1e-9);
        // a reversed axis and two breaks, one stored where the user put it
        let mut a = Axis {
            from: 100.0,
            to: 0.0,
            breaks: vec![
                auto(10.0, 20.0),
                AxisBreak {
                    from: 60.0,
                    to: 70.0,
                    position: 0.3,
                    ..AxisBreak::default()
                },
            ],
            ..Axis::default()
        };
        super::proportional_breaks(&mut a);
        assert!((a.breaks[0].position - 70.0 / 80.0).abs() < 1e-9);
        assert_eq!(a.breaks[1].position, 0.3);
        // log axis: decades share alike
        let mut a = Axis {
            from: 1.0,
            to: 1e4,
            scale: Scale::Log10,
            breaks: vec![auto(10.0, 100.0)],
            ..Axis::default()
        };
        super::proportional_breaks(&mut a);
        assert!((a.breaks[0].position - 1.0 / 3.0).abs() < 1e-9);
        // a range outside the axis keeps NaN and is dropped, not fatal
        let mut a = Axis {
            from: 0.18,
            to: 0.23,
            breaks: vec![auto(1.46, 1.52)],
            ..Axis::default()
        };
        super::proportional_breaks(&mut a);
        assert!(a.breaks[0].position.is_nan());
        assert_eq!(super::drop_unusable_breaks(&mut a).len(), 1);
    }

    #[test]
    fn ticks_after_a_break_are_bounded() {
        use super::after_break_ticks;
        assert_eq!(
            after_break_ticks(25.0, Some(1)),
            (Some(25.0), Some(1), None)
        );
        assert_eq!(after_break_ticks(25.0, None), (Some(25.0), None, None));
        let (s, m, why) = after_break_ticks(f64::NAN, Some(255));
        assert_eq!((s, m), (None, None));
        assert!(why.is_some());
        let (s, _, why) = after_break_ticks(-1.0, Some(0));
        assert_eq!(s, None);
        assert!(why.is_some());
        assert_eq!(after_break_ticks(1e300, Some(100)).1, Some(100));
    }

    #[test]
    fn integration_areas_are_bounded_by_their_block() {
        let mut b = vec![0u8; 0xA4];
        b[0x34..0x38].copy_from_slice(&[0x12, 0x11, 0x11, 0x11]);
        b[0x40] = 18;
        b[0x90..0x94].copy_from_slice(&[0x14, 0x11, 0x11, 0x11]);
        for (x, y) in [(1.0_f64, 0.0_f64), (2.0, 5.0), (3.0, 0.0)] {
            b.extend_from_slice(&x.to_le_bytes());
            b.extend_from_slice(&y.to_le_bytes());
        }
        b[0xA0..0xA4].copy_from_slice(&3u32.to_le_bytes());
        let (fill, points) = integration_area(&b).unwrap();
        assert_eq!(fill, Some(Rgba(192, 192, 192, 255)));
        assert_eq!(points, vec![(1.0, 0.0), (2.0, 5.0), (3.0, 0.0)]);
        // A count past the block, the largest count, too few points, every truncation.
        for n in [4u32, u32::MAX, 2] {
            let mut c = b.clone();
            c[0xA0..0xA4].copy_from_slice(&n.to_le_bytes());
            assert!(integration_area(&c).is_err(), "{n}");
        }
        for len in 0..b.len() {
            assert!(integration_area(&b[..len]).is_err(), "{len}");
        }
        let mut c = b.clone();
        c[0xAC..0xB4].copy_from_slice(&f64::NAN.to_le_bytes());
        assert!(integration_area(&c).is_err());
        c[0x90] = 0;
        assert!(integration_area(&c).is_err());
    }

    #[test]
    fn colour_scale_titles_are_bounded() {
        use super::scale_title;
        let block = |title: &[u8]| {
            let mut rec = vec![0x0d, 0x04, 0x09, 0x01, 0x08];
            rec.push(title.len() as u8);
            rec.extend_from_slice(title);
            rec.push(1);
            let mut data = vec![rec.len() as u8];
            data.extend_from_slice(&rec);
            data.extend_from_slice(&[0, 2, 0, 0]);
            let mut b = vec![b'o', b'b', b'z', b'4', 0x69, 0x11, 0x11, 0x11, 6, 0, 1, 0];
            b.extend_from_slice(&4u32.to_le_bytes());
            b.extend_from_slice(&[0; 4]);
            b.extend_from_slice(&(data.len() as u32).to_le_bytes());
            b.extend_from_slice(&data);
            b
        };
        let b = block(b"power (W)");
        assert_eq!(scale_title(&b), Some(&b"power (W)"[..]));
        // every truncation is None or the title, never a panic
        for n in 0..b.len() {
            let t = scale_title(&b[..n]);
            assert!(t.is_none() || t == Some(&b"power (W)"[..]), "{n}");
        }
        // sizes past the block
        let mut big = b.clone();
        big[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(scale_title(&big), None);
        let mut big = b.clone();
        big[20..24].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(scale_title(&big), None);
        // no title: a record without a text run
        assert_eq!(scale_title(&block(b"")), None);
        assert_eq!(scale_title(b"no tag"), None);
    }

    #[test]
    fn tick_label_formulas_that_are_multiples() {
        use super::label_formula_multiple as m;
        assert_eq!(m("x/1000"), Some(0.001));
        assert_eq!(m("1000*x"), Some(1000.0));
        assert_eq!(m("x*10^20"), Some(1e20));
        assert_eq!(m("10^(20)*x"), Some(1e20));
        assert_eq!(m(" x / 60 * 7 "), Some(7.0 / 60.0));
        assert_eq!(m("-x"), Some(-1.0));
        assert_eq!(m("X"), Some(1.0));
        assert_eq!(m("x/0.006"), Some(1.0 / 0.006));
        for other in [
            "x-1.70543479",
            "(10^7)/x",
            "1239.8/x",
            "exp(x)",
            "x*x",
            "2",
            "",
            "x/0",
            ")x(",
        ] {
            assert_eq!(m(other), None, "{other}");
        }
    }

    #[test]
    fn a_break_at_30_percent_is_0_3() {
        assert_eq!(break_fraction(30.0), 0.3);
        assert_eq!(break_fraction(100.0), 1.0);
    }

    #[test]
    fn arrow_heads_are_bounded() {
        assert_eq!(super::head_size(2500), 5.0);
        assert_eq!(super::head_size(u32::MAX), 100.0);
    }

    /// A level block as the curve data stores it: `n` colours from 0 in steps of 1.
    fn level_block(n: u32, entries: usize) -> Vec<u8> {
        let mut o = vec![0u8; 8];
        let s = o.len();
        o.resize(s + 0x146 + entries * 0x40 + 0x40, 0);
        o[s + 4..s + 8].copy_from_slice(&[0x76, 0x11, 0x11, 0x11]);
        o[s + 0x0C..s + 0x10].copy_from_slice(&0x60u32.to_le_bytes());
        o[s + 0x14..s + 0x18].copy_from_slice(&n.to_le_bytes());
        for k in 0..entries {
            let e = s + 0x146 + k * 0x40;
            o[e + 0x28..e + 0x2C].copy_from_slice(&[k as u8, 0, 0xFF, 1]);
            let level = (k as f64 - 1.0).max(0.0);
            o[e + 0x30..e + 0x38].copy_from_slice(&level.to_le_bytes());
        }
        o
    }

    #[test]
    fn colour_levels_are_bounded_and_must_fit() {
        let m = super::color_map(&level_block(3, 5)).expect("three colours");
        assert_eq!(m.levels, [0.0, 1.0, 2.0, 3.0]);
        assert_eq!(m.fills.len(), 3);
        assert_eq!(m.below, Some(exodus_model::Rgba(0, 0, 255, 255)));
        assert_eq!(m.above, Some(exodus_model::Rgba(4, 0, 255, 255)));
        // A count past the ceiling is refused before anything is read for it.
        let mut big = level_block(3, 5);
        big[8 + 0x14..8 + 0x18].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(super::color_map(&big).unwrap_err().contains("outside"));
        let mut over = level_block(3, 5);
        over[8 + 0x14..8 + 0x18].copy_from_slice(&(super::MAX_LEVELS as u32 + 1).to_le_bytes());
        assert!(super::color_map(&over).unwrap_err().contains("outside"));
        // A count the block cannot hold.
        let mut long = level_block(3, 5);
        long[8 + 0x14..8 + 0x18].copy_from_slice(&40u32.to_le_bytes());
        assert!(super::color_map(&long).unwrap_err().contains("do not fit"));
        assert!(super::color_map(&[0x76, 0x11, 0x11, 0x11]).is_err());
    }

    #[test]
    fn point_styles_keep_colours_and_interior() {
        let mut b = vec![0u8; 0x10A];
        b[0x04] = 7;
        b[0x0E] = 1;
        b[0x96..0x9A].copy_from_slice(&[0xF7, 0xFF, 0xFF, 0xFF]);
        b[0x106..0x10A].copy_from_slice(&[0xF7, 0xFF, 0xFF, 0xFF]);
        let (_, p, shape) = super::point_style(&b).expect("a point");
        assert_eq!((p.fill, p.color, p.hollow), (None, None, Some(false)));
        assert_eq!(shape, Some(exodus_model::Symbol::Square));
        b[0x0F] = 1;
        b[0x96..0x9A].copy_from_slice(&[1, 2, 3, 1]);
        let (curve, p, _) = super::point_style(&b).expect("a fill");
        assert_eq!(
            (curve, p.row, p.fill, p.hollow),
            (0, 7, Some(exodus_model::Rgba(1, 2, 3, 255)), Some(true))
        );
        assert!(super::point_style(&b[..0x20]).is_none());
    }
}
