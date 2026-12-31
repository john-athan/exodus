//! Axis formatting written into the file: tick label and title sizes, the number format of tick
//! labels, tick directions and length, the opposite axis line, grid lines, the divide-by factor
//! and axis breaks (`docs/format/axis.md`, `docs/saving.md` "Axis formatting").
//!
//! Each setter patches the bytes of the records that hold the field (the axis parameter records
//! of the layer, a title's text block, an `O?` factor object, the layer's break list) and sets
//! the same field in the edited project to what the file will read back as. What cannot be
//! proved to read back is refused with a reason; [`ProjectEdit::axis_support`] asks every
//! setter without keeping the edit, so a window can disable what the writer would refuse.

use super::super::{Backend, Changes, Item, ProjectEdit, refuse};
use super::{GRec, GraphAxis, f64_at, flat, layer_factor, nth_mut, put, rgb_field};
use crate::error::Result;
use crate::graph::{axis_side, derive_breaks, eval_factor};
use crate::opju_tree::{Frame, Tree};
use crate::records::{Block2, RecordFile};
use exodus_model::{
    Axis, AxisBreak, AxisLine, AxisSide, Font, GridLine, Notation, Rgba, TickDir, WindowId,
    indexed_color,
};
use std::collections::BTreeMap;

/// Axis parameter records of a layer, by index: 0 minor grid, 1 major grid, 2 and 4 the tick
/// labels of the near and far side, 3 and 5 the axis line of the near and far side.
const MINOR_GRID: usize = 0;
const MAJOR_GRID: usize = 1;

/// Tick label record fields.
const LABEL_ROTATION: usize = 0x13;
const LABEL_SIZE: usize = 0x15;
const LABEL_FORMAT: usize = 0x25;
const LABEL_FLAGS: usize = 0x26;
/// Axis line record fields.
const LINE_TICKS: usize = 0x25;
const LINE_SHOWN: usize = 0x26;
const TICK_LENGTH: usize = 0x4A;
/// Colour of a tick label or axis line record: an index into Origin's 24 colours, `f7`
/// automatic.
const AXIS_COLOUR: usize = 0x0F;
const LINE_WIDTH: usize = 0x15;
/// A title object's header: its colour, `r g b 01` or an index.
const TITLE_COLOUR: usize = 0x33;
/// Grid record fields (as the axis line's: shown at 0x26).
const GRID_COLOUR: usize = 0x0F;
const GRID_STYLE: usize = 0x12;
const GRID_WIDTH: usize = 0x15;
/// A title object's block 1: the font size in points, a byte.
const TITLE_SIZE: usize = 0x04;
/// The break record: 0x2D bytes (every one of the 407 in the corpus); all bytes outside the
/// fields below are 0 in all of them.
const BREAK_LEN: usize = 0x2D;
const BREAK_AXIS: usize = 0x02;
const BREAK_FROM: usize = 0x0B;
const BREAK_TO: usize = 0x13;
const BREAK_STEP: usize = 0x1B;
const BREAK_PERCENT: usize = 0x23;
const BREAK_MINOR: usize = 0x2C;

/// One record of an edited break list: its place in the file's list and its payload.
type BreakRec = (Option<usize>, Vec<u8>);

/// The records the axis edits changed, apart from the ones graph edits patch.
#[derive(Clone, Debug, Default)]
pub(in crate::write) struct AxisPatches {
    /// Axis parameter records by (window, layer, axis 0 x or 1 y, index in the list).
    records: BTreeMap<(usize, usize, usize, usize), Vec<u8>>,
    /// Block 1 of annotations by (window, layer, annotation place depth first).
    block1: BTreeMap<(usize, usize, usize), Vec<u8>>,
    /// A layer's break list as edited: each record's place in the file's list (`None` for a new
    /// one) and its payload; the file's records not named here are removed.
    breaks: BTreeMap<(usize, usize), Vec<BreakRec>>,
}

/// What the writer takes of one axis: the reason each setting is refused, `None` where it is
/// written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AxisSupport {
    pub label_size: Option<String>,
    pub title_size: Option<String>,
    pub title_font: Option<String>,
    pub label_font: Option<String>,
    pub notation: Option<String>,
    pub decimals: Option<String>,
    pub factor: Option<String>,
    /// The tick directions of the axis's own line.
    pub ticks: Option<String>,
    pub tick_length: Option<String>,
    /// The opposite line: shown and its tick directions.
    pub opposite: Option<String>,
    pub grid_major: Option<String>,
    pub grid_minor: Option<String>,
    pub break_add: Option<String>,
    /// `None` also when the axis has no break to remove (nothing to ask).
    pub break_remove: Option<String>,
    pub line_color: Option<String>,
    pub line_width: Option<String>,
    pub label_color: Option<String>,
    pub title_color: Option<String>,
}

fn dir_code(d: TickDir) -> u8 {
    match d {
        TickDir::None => 0,
        TickDir::In => 1,
        TickDir::Out => 2,
        TickDir::Both => 3,
    }
}

fn notation_code(n: Notation) -> Result<u8> {
    Ok(match n {
        Notation::Decimal => 0,
        Notation::Scientific => 1,
        Notation::Engineering => 2,
        Notation::DecimalThousands => 3,
        Notation::ScientificE => 4,
        Notation::Auto => {
            return Err(refuse(
                "Auto is not stored: Origin writes tick labels as decimal, scientific, engineering, thousands or scientific with E",
            ));
        }
        Notation::DateYearMonthDay | Notation::DateMonthDay => {
            return Err(refuse(
                "a date format belongs to a date axis, which is not written yet",
            ));
        }
    })
}

/// The label, own line and opposite line record indexes of an axis, from the side it is drawn on.
fn record_indexes(a: &Axis) -> (usize, usize, usize) {
    if matches!(a.side, AxisSide::Top | AxisSide::Right) {
        (4, 5, 3)
    } else {
        (2, 3, 5)
    }
}

impl ProjectEdit {
    fn axis_of(&self, graph: WindowId, layer: usize, axis: GraphAxis) -> Result<(usize, Axis)> {
        let (wi, l) = self.graph_layer(graph, layer)?;
        let mut a = if axis == GraphAxis::X { &l.x } else { &l.y }.clone();
        // The side whose records hold the axis, not always the side it is drawn on.
        let k = axis as usize;
        if let Some(rec) = self.graph.windows[wi].layers[layer].axis_params.get(k)
            && !rec.is_empty()
        {
            a.side = crate::axis_flags::record_side(rec, k);
        }
        Ok((wi, a))
    }

    fn model_axis(&mut self, graph: WindowId, layer: usize, axis: GraphAxis) -> &mut Axis {
        let l = self.layer_mut(graph, layer);
        if axis == GraphAxis::X {
            &mut l.x
        } else {
            &mut l.y
        }
    }

    /// The payload of axis parameter record `idx`, as the edits left it.
    fn axis_record(&self, wi: usize, layer: usize, k: usize, idx: usize) -> Result<Vec<u8>> {
        if let Some(p) = self.graph.axis.records.get(&(wi, layer, k, idx)) {
            return Ok(p.clone());
        }
        self.graph.windows[wi].layers[layer].axis_params[k]
            .get(idx)
            .map(|r| r.payload.clone())
            .ok_or_else(|| {
                refuse("the file stores no such axis record (the axis is not formatted in it)")
            })
    }

    /// In an `.opju`, an axis parameter record is rewritten as a token record only where it is one.
    fn axis_frame(&self, wi: usize, layer: usize, k: usize, idx: usize) -> Result<()> {
        let Backend::Opju(o, _) = &self.backend else {
            return Ok(());
        };
        let found = o
            .tree()
            .windows
            .get(wi)
            .and_then(|w| w.layers.get(layer))
            .and_then(|l| l.axis.get(1 + k))
            .and_then(|v| v.get(idx))
            .map(|r| r.frame);
        match found {
            Some(Frame::Token) => Ok(()),
            Some(f) => Err(refuse(format!(
                "the axis record is framed as {f:?}; the writer writes token records here only"
            ))),
            None => Err(refuse(
                "the axis record is not where the file's walk put it",
            )),
        }
    }

    fn set_axis_record(
        &mut self,
        graph: WindowId,
        wi: usize,
        layer: usize,
        k: usize,
        idx: usize,
        payload: Vec<u8>,
    ) {
        // The far side's records of a layer with its own right Y axis are that axis's.
        let right = k == 1
            && idx >= 4
            && self
                .graph_layer(graph, layer)
                .is_ok_and(|(_, l)| l.right_y.is_some());
        if right {
            return;
        }
        self.graph.axis.records.insert((wi, layer, k, idx), payload);
        self.mark_graph(graph);
    }

    /// The axis record `idx` of `axis` checked for writing, with its bytes.
    fn writable_record(
        &self,
        wi: usize,
        layer: usize,
        axis: GraphAxis,
        idx: usize,
        min_len: usize,
    ) -> Result<Vec<u8>> {
        let k = axis as usize;
        self.axis_frame(wi, layer, k, idx)?;
        let h = self.axis_record(wi, layer, k, idx)?;
        if h.len() < min_len {
            return Err(refuse(format!(
                "the axis record has {} bytes, too short for this field",
                h.len()
            )));
        }
        Ok(h)
    }

    fn layer_scale(&self, wi: usize, layer: usize) -> f64 {
        self.graph
            .payload(GRec::Layer(wi, layer))
            .map_or(1.0, layer_factor)
    }

    // -- tick labels ---------------------------------------------------------------------------

    /// Sets the font size of an axis's tick labels, in points (stored as a whole number divided
    /// by the layer's element factor; the project holds what the file reads back as).
    pub fn set_axis_label_size(
        &mut self,
        graph: WindowId,
        layer: usize,
        axis: GraphAxis,
        size: f64,
    ) -> Result<()> {
        let (wi, a) = self.axis_of(graph, layer, axis)?;
        let f = self.layer_scale(wi, layer);
        let raw = (size / f).round();
        if !size.is_finite() || !(1.0..=500.0).contains(&raw) {
            return Err(refuse("a tick label size must be between 1 and 500 pt"));
        }
        let idx = record_indexes(&a).0;
        let mut h = self.writable_record(wi, layer, axis, idx, LABEL_SIZE + 2)?;
        put(
            &mut h,
            LABEL_SIZE,
            &(raw as u16).to_le_bytes(),
            "label size",
        )?;
        self.set_axis_record(graph, wi, layer, axis as usize, idx, h);
        self.model_axis(graph, layer, axis).label_size = raw * f;
        Ok(())
    }

    /// Sets the font of an axis's tick labels; `None` is the default font.
    pub fn set_axis_label_font(
        &mut self,
        graph: WindowId,
        layer: usize,
        axis: GraphAxis,
        font: Option<Font>,
    ) -> Result<()> {
        let (wi, a) = self.axis_of(graph, layer, axis)?;
        let idx = record_indexes(&a).0;
        let mut h = self.writable_record(wi, layer, axis, idx, crate::font::LABEL_ID + 2)?;
        // Records of dates and text keep a dataset where numbers keep the font's companion.
        let plain = h[LABEL_FORMAT] & 0x0F == 0;
        crate::font::set_labels(&mut h, font, plain);
        self.set_axis_record(graph, wi, layer, axis as usize, idx, h);
        self.model_axis(graph, layer, axis).label_font = font;
        Ok(())
    }

    /// Sets how tick labels write their numbers. The labels must be numbers (not dates, text or
    /// column headings).
    pub fn set_axis_notation(
        &mut self,
        graph: WindowId,
        layer: usize,
        axis: GraphAxis,
        notation: Notation,
    ) -> Result<()> {
        let code = notation_code(notation)?;
        let (wi, a) = self.axis_of(graph, layer, axis)?;
        let idx = record_indexes(&a).0;
        let mut h = self.writable_record(wi, layer, axis, idx, LABEL_FLAGS + 1)?;
        if h[LABEL_FORMAT] & 0x0F != 0 {
            return Err(refuse(
                "the tick labels are not plain numbers (dates, text or column headings)",
            ));
        }
        h[LABEL_FORMAT] = (h[LABEL_FORMAT] & 0x8F) | (code << 4);
        self.set_axis_record(graph, wi, layer, axis as usize, idx, h);
        self.model_axis(graph, layer, axis).format.notation = notation;
        Ok(())
    }

    /// Sets the decimal places of tick labels (0 to 15); `None` lets Origin choose.
    pub fn set_axis_decimals(
        &mut self,
        graph: WindowId,
        layer: usize,
        axis: GraphAxis,
        decimals: Option<u8>,
    ) -> Result<()> {
        if decimals.is_some_and(|d| d > 15) {
            return Err(refuse("the file holds at most 15 decimal places"));
        }
        let (wi, a) = self.axis_of(graph, layer, axis)?;
        let idx = record_indexes(&a).0;
        let mut h = self.writable_record(wi, layer, axis, idx, LABEL_FLAGS + 1)?;
        if h[LABEL_FORMAT] & 0x0F != 0 {
            return Err(refuse(
                "the tick labels are not plain numbers (dates, text or column headings)",
            ));
        }
        match decimals {
            Some(d) => {
                h[LABEL_FORMAT] |= 0x80;
                h[LABEL_FLAGS] = (h[LABEL_FLAGS] & 0xF0) | d;
            }
            None => h[LABEL_FORMAT] &= 0x7F,
        }
        self.set_axis_record(graph, wi, layer, axis as usize, idx, h);
        self.model_axis(graph, layer, axis).format.decimals = decimals;
        Ok(())
    }

    /// Sets the font size of an axis's title, in points. The title object must exist.
    pub fn set_axis_title_size(
        &mut self,
        graph: WindowId,
        layer: usize,
        axis: GraphAxis,
        size: f64,
    ) -> Result<()> {
        let (wi, a) = self.axis_of(graph, layer, axis)?;
        let f = self.layer_scale(wi, layer);
        let raw = (size / f).round();
        if !size.is_finite() || !(1.0..=255.0).contains(&raw) {
            return Err(refuse("a title size must be between 1 and 255 pt"));
        }
        let k = self.title_slot(wi, layer, axis, &a).ok_or_else(|| {
            refuse("the file stores no title object for this axis; adding one is not written yet")
        })?;
        let mut b = self.block1_of(wi, layer, k)?;
        put(&mut b, TITLE_SIZE, &[raw as u8], "title size")?;
        self.set_block1(graph, wi, layer, k, b);
        self.model_axis(graph, layer, axis).title_size = raw * f;
        Ok(())
    }

    /// Sets the font of an axis's title; `None` is the default font. The title object must
    /// exist.
    pub fn set_axis_title_font(
        &mut self,
        graph: WindowId,
        layer: usize,
        axis: GraphAxis,
        font: Option<Font>,
    ) -> Result<()> {
        let (wi, a) = self.axis_of(graph, layer, axis)?;
        let k = self.title_slot(wi, layer, axis, &a).ok_or_else(|| {
            refuse("the file stores no title object for this axis; adding one is not written yet")
        })?;
        let mut b = self.block1_of(wi, layer, k)?;
        if b.len() < crate::font::TEXT_ID + 2 {
            return Err(refuse("the title's record is too short to hold a font"));
        }
        crate::font::set_text(&mut b, font);
        self.set_block1(graph, wi, layer, k, b);
        self.model_axis(graph, layer, axis).title_font = font;
        Ok(())
    }

    /// Block 1 of annotation `k` (depth first) as the edits left it, checked for writing.
    fn block1_of(&self, wi: usize, layer: usize, k: usize) -> Result<Vec<u8>> {
        let mut all = Vec::new();
        flat(
            &self.graph.windows[wi].layers[layer].annotations,
            false,
            &mut all,
        );
        let Some((a, inner)) = all.get(k) else {
            return Err(refuse("the object is gone"));
        };
        if *inner {
            return Err(refuse(
                "the object is a member of a group; objects in groups are not written yet",
            ));
        }
        if let Backend::Opju(o, _) = &self.backend {
            let f = o
                .tree()
                .windows
                .get(wi)
                .and_then(|w| w.layers.get(layer))
                .and_then(|l| l.annotations.get(k))
                .map(|a| a.block1.frame);
            if !matches!(f, Some(Frame::Token | Frame::Raw)) {
                return Err(refuse(format!(
                    "the object's block is framed as {f:?}; the writer writes token and raw records only"
                )));
            }
        }
        Ok(self
            .graph
            .axis
            .block1
            .get(&(wi, layer, k))
            .unwrap_or(&a.block1.payload)
            .clone())
    }

    fn set_block1(&mut self, graph: WindowId, wi: usize, layer: usize, k: usize, p: Vec<u8>) {
        self.graph.axis.block1.insert((wi, layer, k), p);
        self.mark_graph(graph);
    }

    /// Sets the divide-by factor of an axis's tick labels (`None`: no factor). The file must
    /// hold the axis's factor object (`OB`, `OT`, `OL` or `OR`, a text of at most 19 characters),
    /// and no tick label formula on the same side, which scales the labels too.
    pub fn set_axis_factor(
        &mut self,
        graph: WindowId,
        layer: usize,
        axis: GraphAxis,
        factor: Option<f64>,
    ) -> Result<()> {
        let (wi, a) = self.axis_of(graph, layer, axis)?;
        let text = match factor {
            None => "0".to_string(),
            Some(v) if v.is_finite() && v != 0.0 && v != 1.0 => format!("{v:e}"),
            Some(_) => {
                return Err(refuse(
                    "a factor must be a finite number other than 0 and 1 (none is no factor)",
                ));
            }
        };
        let (name, formula) = match (axis, a.side) {
            (GraphAxis::X, AxisSide::Top) => ("OT", "FT"),
            (GraphAxis::X, _) => ("OB", "FB"),
            (GraphAxis::Y, AxisSide::Right) => ("OR", "FR"),
            (GraphAxis::Y, _) => ("OL", "FL"),
        };
        let mut all = Vec::new();
        flat(
            &self.graph.windows[wi].layers[layer].annotations,
            false,
            &mut all,
        );
        let named = |n: &str| {
            all.iter()
                .position(|(an, _)| self.graph.ann_name(&an.header.payload) == n)
        };
        if let Some(fk) = named(formula) {
            let b = self.block1_of(wi, layer, fk)?;
            if !self.graph.cp.decode_cstr(&b).trim().is_empty() {
                return Err(refuse(
                    "the same side has a tick label formula, which scales the labels too",
                ));
            }
        }
        let k = named(name).ok_or_else(|| {
            refuse("the file stores no factor object for this axis; adding one is not written yet")
        })?;
        let mut b = self.block1_of(wi, layer, k)?;
        if text.len() >= b.len() {
            return Err(refuse(format!(
                "the file holds a factor of at most {} characters",
                b.len().saturating_sub(1)
            )));
        }
        b.fill(0);
        b[..text.len()].copy_from_slice(text.as_bytes());
        self.set_block1(graph, wi, layer, k, b);
        self.model_axis(graph, layer, axis).factor =
            eval_factor(&text).filter(|v| *v != 0.0 && *v != 1.0);
        Ok(())
    }

    // -- axis lines ----------------------------------------------------------------------------

    /// Sets the tick directions of an axis's own line (`opposite` false) or of the line across
    /// the frame, with whether that one is shown. The own line's shown flag is not written: hiding
    /// it moves the axis to the other side in the file.
    pub fn set_axis_line(
        &mut self,
        graph: WindowId,
        layer: usize,
        axis: GraphAxis,
        opposite: bool,
        line: AxisLine,
    ) -> Result<()> {
        let (wi, a) = self.axis_of(graph, layer, axis)?;
        let k = axis as usize;
        let (_, own, opp) = record_indexes(&a);
        let idx = if opposite { opp } else { own };
        let mut h = self.writable_record(wi, layer, axis, idx, LINE_SHOWN + 1)?;
        let now = if opposite { a.opposite } else { a.line };
        if opposite && axis == GraphAxis::Y && self.graph_layer(graph, layer)?.1.right_y.is_some() {
            return Err(refuse(
                "the right side of this layer is a Y axis with a scale of its own, which is not written yet",
            ));
        }
        // With the other axis reversed, which lines are shown also decides this axis's side.
        if opposite
            && line.shown != now.shown
            && crate::axis_flags::reversed(
                &self.graph.windows[wi].layers[layer].header.payload,
                1 - k,
            )
        {
            return Err(refuse(
                "the other axis is reversed; showing or hiding this line would move the axis",
            ));
        }
        if !opposite && line.shown != now.shown {
            return Err(refuse(
                "hiding the axis's own line moves the axis to the other side in the file; set its ticks to none instead",
            ));
        }
        h[LINE_TICKS] =
            (h[LINE_TICKS] & 0x0F) | (dir_code(line.major) << 4) | (dir_code(line.minor) << 6);
        if opposite && line.shown != now.shown {
            if !matches!(h[LINE_SHOWN], 0 | 0x40) {
                return Err(refuse(
                    "the line's shown byte holds bits that are not known; not changed",
                ));
            }
            h[LINE_SHOWN] = if line.shown { 0x40 } else { 0 };
            // Which side the reader draws the axis on follows which lines are shown.
            let mut params = self.graph.windows[wi].layers[layer].axis_params[k].clone();
            for (i, r) in params.iter_mut().enumerate() {
                if let Some(p) = self.graph.axis.records.get(&(wi, layer, k, i)) {
                    r.payload = p.clone();
                }
            }
            params[idx].payload = h.clone();
            let (near, far) = if axis == GraphAxis::X {
                (AxisSide::Bottom, AxisSide::Top)
            } else {
                (AxisSide::Left, AxisSide::Right)
            };
            if axis_side(&params, near, far) != a.side {
                return Err(refuse(
                    "showing or hiding this line would make the file draw the axis on its other side",
                ));
            }
        }
        self.set_axis_record(graph, wi, layer, k, idx, h);
        let m = self.model_axis(graph, layer, axis);
        if opposite {
            m.opposite = line;
        } else {
            m.line = line;
        }
        Ok(())
    }

    /// Sets the length of the major tick marks in Origin's unit (tenths stored; the minor ticks
    /// follow), on the axis's own line and on the opposite one where the file has the field.
    pub fn set_axis_tick_length(
        &mut self,
        graph: WindowId,
        layer: usize,
        axis: GraphAxis,
        length: f64,
    ) -> Result<()> {
        let (wi, a) = self.axis_of(graph, layer, axis)?;
        let f = self.layer_scale(wi, layer);
        let raw = (length / f * 10.0).round();
        if !length.is_finite() || !(1.0..=2000.0).contains(&raw) {
            return Err(refuse("a tick length must be between 0.1 and 200"));
        }
        let (_, own, opp) = record_indexes(&a);
        let mut h = self.writable_record(wi, layer, axis, own, TICK_LENGTH + 2)?;
        put(
            &mut h,
            TICK_LENGTH,
            &(raw as u16).to_le_bytes(),
            "tick length",
        )?;
        self.set_axis_record(graph, wi, layer, axis as usize, own, h);
        if let Ok(mut h) = self.writable_record(wi, layer, axis, opp, TICK_LENGTH + 2) {
            put(
                &mut h,
                TICK_LENGTH,
                &(raw as u16).to_le_bytes(),
                "tick length",
            )?;
            self.set_axis_record(graph, wi, layer, axis as usize, opp, h);
        }
        self.model_axis(graph, layer, axis).tick_length = raw / 10.0 * f;
        Ok(())
    }

    /// Sets the major (`major`) or minor grid lines of an axis: shown, one of Origin's 24
    /// colours, a line style code (0 to 7) and a width in points.
    pub fn set_axis_grid(
        &mut self,
        graph: WindowId,
        layer: usize,
        axis: GraphAxis,
        major: bool,
        grid: GridLine,
    ) -> Result<()> {
        let (wi, _) = self.axis_of(graph, layer, axis)?;
        let f = self.layer_scale(wi, layer);
        let idx = if major { MAJOR_GRID } else { MINOR_GRID };
        let colour = (0..24u8)
            .find(|&i| indexed_color(i) == Some(grid.color))
            .ok_or_else(|| refuse("grid lines take one of Origin's 24 colours"))?;
        if grid.style > 7 {
            return Err(refuse("a grid line style is one of Origin's codes 0 to 7"));
        }
        let raw = (grid.width / f * 500.0).round();
        if !grid.width.is_finite() || !(1.0..=65535.0).contains(&raw) {
            return Err(refuse("a grid line width must be between 0.002 and 131 pt"));
        }
        let mut h = self.writable_record(wi, layer, axis, idx, GRID_WIDTH + 2)?;
        if !matches!(h[LINE_SHOWN], 0 | 0x40) {
            return Err(refuse(
                "the grid's shown byte holds bits that are not known; not changed",
            ));
        }
        if h[GRID_COLOUR] == 0xF7 {
            h[GRID_COLOUR + 1] = 0;
        }
        h[LINE_SHOWN] = if grid.shown { 0x40 } else { 0 };
        h[GRID_COLOUR] = colour;
        h[GRID_STYLE] = grid.style;
        put(
            &mut h,
            GRID_WIDTH,
            &(raw as u16).to_le_bytes(),
            "grid width",
        )?;
        self.set_axis_record(graph, wi, layer, axis as usize, idx, h);
        let held = GridLine {
            width: raw / 500.0 * f,
            ..grid
        };
        let m = self.model_axis(graph, layer, axis);
        if major {
            m.grid_major = held;
        } else {
            m.grid_minor = held;
        }
        Ok(())
    }

    // -- breaks --------------------------------------------------------------------------------

    /// The layer's break list as the edits left it.
    fn break_list(&self, wi: usize, layer: usize) -> Vec<(Option<usize>, Vec<u8>)> {
        self.graph
            .axis
            .breaks
            .get(&(wi, layer))
            .cloned()
            .unwrap_or_else(|| {
                self.graph.windows[wi].layers[layer]
                    .axis_breaks
                    .iter()
                    .enumerate()
                    .map(|(i, r)| (Some(i), r.payload.clone()))
                    .collect()
            })
    }

    /// Checks that the edited list's breaks of `axis` read back as the model shows them now.
    fn derived_breaks(
        &self,
        a: &Axis,
        axis: GraphAxis,
        list: &[(Option<usize>, Vec<u8>)],
    ) -> Result<(Vec<AxisBreak>, usize)> {
        let mut m = a.clone();
        let recs: Vec<&[u8]> = list.iter().map(|(_, p)| p.as_slice()).collect();
        let dropped = derive_breaks(&mut m, [2u8, 4][axis as usize], &recs)
            .map_err(|e| refuse(format!("{e}: the writer cannot prove it keeps it")))?;
        Ok((m.breaks, dropped.len()))
    }

    fn check_breaks_frames(&self, wi: usize, layer: usize) -> Result<()> {
        let Backend::Opju(o, _) = &self.backend else {
            return Ok(());
        };
        let l = o.tree().windows.get(wi).and_then(|w| w.layers.get(layer));
        let Some(l) = l else {
            return Err(refuse("the layer is not where the file's walk put it"));
        };
        if let Some(r) = l.axis[0].iter().find(|r| r.frame != Frame::Token) {
            return Err(refuse(format!(
                "a break record is framed as {:?}; the writer writes token records here only",
                r.frame
            )));
        }
        if l.axis[1..].iter().all(Vec::is_empty) && l.tail.frame == Frame::Lz4 {
            return Err(refuse(
                "the layer's axis lists are not where they can be found",
            ));
        }
        Ok(())
    }

    /// Adds a break to an axis, from one value to another (`from <= to`; equal values make a
    /// zero-length break). The break takes the automatic place: one scale across the axis.
    /// Both values must lie strictly inside the axis range and the break must not overlap
    /// another.
    pub fn add_axis_break(
        &mut self,
        graph: WindowId,
        layer: usize,
        axis: GraphAxis,
        from: f64,
        to: f64,
    ) -> Result<()> {
        if !from.is_finite() || !to.is_finite() || from > to {
            return Err(refuse("a break needs finite values, from at most to"));
        }
        let (wi, a) = self.axis_of(graph, layer, axis)?;
        self.check_breaks_frames(wi, layer)?;
        let before = self.break_list(wi, layer);
        let (shown, dropped_before) = self.derived_breaks(&a, axis, &before)?;
        if shown != a.breaks {
            return Err(refuse(
                "the breaks the file stores read differently from the ones shown; not changed",
            ));
        }
        let mut rec = vec![0u8; BREAK_LEN];
        rec[BREAK_AXIS] = [2u8, 4][axis as usize];
        let step = a
            .major_step
            .filter(|s| s.is_finite() && *s > 0.0)
            .unwrap_or((a.to - a.from).abs() / 10.0);
        put(&mut rec, BREAK_FROM, &from.to_le_bytes(), "break")?;
        put(&mut rec, BREAK_TO, &to.to_le_bytes(), "break")?;
        put(&mut rec, BREAK_STEP, &step.to_le_bytes(), "break")?;
        put(&mut rec, BREAK_PERCENT, &50.0f64.to_le_bytes(), "break")?;
        rec[BREAK_MINOR] = u8::try_from(a.minor_count.min(100)).unwrap_or(0);
        let mut after = before.clone();
        after.push((None, rec));
        let (breaks, dropped_after) = self.derived_breaks(&a, axis, &after)?;
        if dropped_after != dropped_before || breaks.len() != shown.len() + 1 {
            return Err(refuse(
                "the break lies outside the axis range or overlaps another break; the file would not show it",
            ));
        }
        self.graph.axis.breaks.insert((wi, layer), after);
        self.mark_graph(graph);
        self.model_axis(graph, layer, axis).breaks = breaks;
        Ok(())
    }

    /// Removes break `index` of an axis (its place among the breaks the axis shows).
    pub fn remove_axis_break(
        &mut self,
        graph: WindowId,
        layer: usize,
        axis: GraphAxis,
        index: usize,
    ) -> Result<()> {
        let (wi, a) = self.axis_of(graph, layer, axis)?;
        self.check_breaks_frames(wi, layer)?;
        let target = a
            .breaks
            .get(index)
            .copied()
            .ok_or_else(|| refuse("the axis has no such break"))?;
        let before = self.break_list(wi, layer);
        let (shown, _) = self.derived_breaks(&a, axis, &before)?;
        if shown != a.breaks {
            return Err(refuse(
                "the breaks the file stores read differently from the ones shown; not changed",
            ));
        }
        let code = [2u8, 4][axis as usize];
        let at = before
            .iter()
            .position(|(_, p)| {
                p.get(BREAK_AXIS) == Some(&code)
                    && f64_at(p, BREAK_FROM) == Some(target.from)
                    && f64_at(p, BREAK_TO) == Some(target.to)
            })
            .ok_or_else(|| refuse("the break's record is not found in the file"))?;
        let mut after = before.clone();
        after.remove(at);
        let (breaks, _) = self.derived_breaks(&a, axis, &after)?;
        self.graph.axis.breaks.insert((wi, layer), after);
        self.mark_graph(graph);
        self.model_axis(graph, layer, axis).breaks = breaks;
        Ok(())
    }

    // -- what the writer takes -----------------------------------------------------------------

    /// Sets the angle of an axis's tick labels in degrees, counter-clockwise (stored in tenths).
    pub fn set_axis_label_rotation(
        &mut self,
        graph: WindowId,
        layer: usize,
        axis: GraphAxis,
        degrees: f64,
    ) -> Result<()> {
        let (wi, a) = self.axis_of(graph, layer, axis)?;
        let raw = (degrees * 10.0).round();
        if !(0.0..=3600.0).contains(&raw) {
            return Err(refuse(
                "a tick label angle must be between 0 and 360 degrees",
            ));
        }
        let idx = record_indexes(&a).0;
        let mut h = self.writable_record(wi, layer, axis, idx, LABEL_SIZE + 2)?;
        put(
            &mut h,
            LABEL_ROTATION,
            &(raw as i16).to_le_bytes(),
            "label rotation",
        )?;
        self.set_axis_record(graph, wi, layer, axis as usize, idx, h);
        self.model_axis(graph, layer, axis).label_rotation = raw / 10.0;
        Ok(())
    }

    /// Sets the width in points of an axis's line and its ticks; the line across the frame
    /// follows where it had the same width.
    pub fn set_axis_line_width(
        &mut self,
        graph: WindowId,
        layer: usize,
        axis: GraphAxis,
        points: f64,
    ) -> Result<()> {
        let (wi, a) = self.axis_of(graph, layer, axis)?;
        let f = self.layer_scale(wi, layer);
        let raw = (points / f * 500.0).round();
        if !(1.0..=65535.0).contains(&raw) {
            return Err(refuse("an axis width must be between 0.002 and 131 pt"));
        }
        let (_, own, opp) = record_indexes(&a);
        let mut h = self.writable_record(wi, layer, axis, own, LINE_WIDTH + 2)?;
        put(
            &mut h,
            LINE_WIDTH,
            &(raw as u16).to_le_bytes(),
            "axis width",
        )?;
        self.set_axis_record(graph, wi, layer, axis as usize, own, h);
        if a.opposite_width.is_none()
            && let Ok(mut o) = self.writable_record(wi, layer, axis, opp, LINE_WIDTH + 2)
        {
            put(
                &mut o,
                LINE_WIDTH,
                &(raw as u16).to_le_bytes(),
                "axis width",
            )?;
            self.set_axis_record(graph, wi, layer, axis as usize, opp, o);
        }
        let a = self.model_axis(graph, layer, axis);
        a.line_width = raw / 500.0 * f;
        a.settle_opposite();
        Ok(())
    }

    /// The annotation holding the title of the axis on the side it is drawn on.
    fn title_slot(&self, wi: usize, layer: usize, axis: GraphAxis, a: &Axis) -> Option<usize> {
        let (near, far) = match (axis, a.side) {
            (GraphAxis::X, AxisSide::Top) => ("XT", "XB"),
            (GraphAxis::X, _) => ("XB", "XT"),
            (GraphAxis::Y, AxisSide::Right) => ("YR", "YL"),
            (GraphAxis::Y, _) => ("YL", "YR"),
        };
        let slots = self.graph.slots(wi, layer);
        let find = |n: &str| slots.titles.iter().find(|(t, _)| t == n).map(|t| t.1);
        find(near).or_else(|| find(far))
    }

    fn set_title_header(
        &mut self,
        graph: WindowId,
        wi: usize,
        layer: usize,
        k: usize,
        at: usize,
        bytes: &[u8],
    ) -> Result<()> {
        let loc = GRec::AnnHeader(wi, layer, k);
        self.check_frame(loc)?;
        let mut h = self
            .graph
            .payload(loc)
            .ok_or_else(|| refuse("the title object has no header"))?
            .to_vec();
        put(&mut h, at, bytes, "title colour")?;
        self.patch(graph, loc, h);
        Ok(())
    }

    /// The colour as an axis record stores it: one of Origin's 24.
    fn palette_code(color: Rgba) -> Result<u8> {
        (0..24u8)
            .find(|&i| indexed_color(i) == Some(color))
            .ok_or_else(|| {
                refuse(
                    "Origin stores an axis colour as one of its 24 colours; another is not written",
                )
            })
    }

    /// Writes into record `idx` the colour `color` where it says "automatic" and would follow a
    /// change of the axis line's colour: what is on screen stays.
    fn pin_color(
        &mut self,
        graph: WindowId,
        (wi, layer, axis): (usize, usize, GraphAxis),
        idx: usize,
        color: Rgba,
    ) -> Result<()> {
        let mut h = self.writable_record(wi, layer, axis, idx, AXIS_COLOUR + 2)?;
        if h[AXIS_COLOUR] == 0xF7 {
            h[AXIS_COLOUR] = Self::palette_code(color).map_err(|_| {
                refuse("the tick labels follow the line's colour automatically in a colour the file cannot name")
            })?;
            h[AXIS_COLOUR + 1] = 0;
            self.set_axis_record(graph, wi, layer, axis as usize, idx, h);
        }
        Ok(())
    }

    /// Sets the colour of an axis's line and ticks. Tick labels and a title that follow the line
    /// automatically keep the colour they have.
    pub fn set_axis_line_color(
        &mut self,
        graph: WindowId,
        layer: usize,
        axis: GraphAxis,
        color: Rgba,
    ) -> Result<()> {
        let (wi, a) = self.axis_of(graph, layer, axis)?;
        let code = Self::palette_code(color)?;
        let (label, own, opp) = record_indexes(&a);
        let mut h = self.writable_record(wi, layer, axis, own, AXIS_COLOUR + 2)?;
        self.pin_color(graph, (wi, layer, axis), label, a.label_color)?;
        // A title without a colour of its own follows the line too: where it may be following
        // (both have one colour), its colour is written into it. An axis whose title the
        // reader does not see takes the line's colour as its title colour.
        let seen = !a.title.is_empty() || a.title_size > 0.0;
        if seen && a.title_color == a.color {
            self.set_axis_title_color(graph, layer, axis, a.title_color)?;
        }
        if !seen {
            self.model_axis(graph, layer, axis).title_color = color;
        }
        h[AXIS_COLOUR] = code;
        h[AXIS_COLOUR + 1] = 0;
        self.set_axis_record(graph, wi, layer, axis as usize, own, h);
        if a.opposite_color.is_none()
            && let Ok(mut o) = self.writable_record(wi, layer, axis, opp, AXIS_COLOUR + 2)
        {
            o[AXIS_COLOUR] = code;
            o[AXIS_COLOUR + 1] = 0;
            self.set_axis_record(graph, wi, layer, axis as usize, opp, o);
        }
        let a = self.model_axis(graph, layer, axis);
        a.color = color;
        a.settle_opposite();
        Ok(())
    }

    /// Sets the colour of an axis's tick labels.
    pub fn set_axis_label_color(
        &mut self,
        graph: WindowId,
        layer: usize,
        axis: GraphAxis,
        color: Rgba,
    ) -> Result<()> {
        let (wi, a) = self.axis_of(graph, layer, axis)?;
        let code = Self::palette_code(color)?;
        let idx = record_indexes(&a).0;
        let mut h = self.writable_record(wi, layer, axis, idx, AXIS_COLOUR + 2)?;
        h[AXIS_COLOUR] = code;
        h[AXIS_COLOUR + 1] = 0;
        self.set_axis_record(graph, wi, layer, axis as usize, idx, h);
        self.model_axis(graph, layer, axis).label_color = color;
        Ok(())
    }

    /// Sets the colour of an axis's title, held by its title object.
    pub fn set_axis_title_color(
        &mut self,
        graph: WindowId,
        layer: usize,
        axis: GraphAxis,
        color: Rgba,
    ) -> Result<()> {
        let (wi, a) = self.axis_of(graph, layer, axis)?;
        let k = self.title_slot(wi, layer, axis, &a).ok_or_else(|| {
            refuse("the file stores no title object for this axis; adding one is not written yet")
        })?;
        self.set_title_header(graph, wi, layer, k, TITLE_COLOUR, &rgb_field(color)?)?;
        self.model_axis(graph, layer, axis).title_color = color;
        Ok(())
    }

    /// What the writer would take of an axis's settings, each tried with the axis's current
    /// value and then dropped: nothing is kept. For a window to disable what the file cannot
    /// hold, with the reason.
    pub fn axis_support(&mut self, graph: WindowId, layer: usize, axis: GraphAxis) -> AxisSupport {
        let Ok((_, a)) = self.axis_of(graph, layer, axis) else {
            let why = Some("the graph is not one the file holds".to_string());
            return AxisSupport {
                label_size: why.clone(),
                title_size: why.clone(),
                title_font: why.clone(),
                label_font: why.clone(),
                notation: why.clone(),
                decimals: why.clone(),
                factor: why.clone(),
                ticks: why.clone(),
                tick_length: why.clone(),
                opposite: why.clone(),
                grid_major: why.clone(),
                grid_minor: why.clone(),
                break_add: why.clone(),
                break_remove: why.clone(),
                line_color: why.clone(),
                line_width: why.clone(),
                label_color: why.clone(),
                title_color: why,
            };
        };
        let snapshot = (
            self.graph.axis.clone(),
            self.graph.edited.clone(),
            self.graph.edited_names.clone(),
            self.axis_of(graph, layer, GraphAxis::X).map(|r| r.1),
            self.axis_of(graph, layer, GraphAxis::Y).map(|r| r.1),
        );
        let g = graph;
        let mut ask = |f: &mut dyn FnMut(&mut ProjectEdit) -> Result<()>| -> Option<String> {
            let r = f(self).err().map(|e| reason_of(&e.to_string()));
            self.graph.axis = snapshot.0.clone();
            self.graph.edited = snapshot.1.clone();
            self.graph.edited_names = snapshot.2.clone();
            if let (Ok(x), Ok(y)) = (&snapshot.3, &snapshot.4) {
                let l = self.layer_mut(g, layer);
                l.x = x.clone();
                l.y = y.clone();
            }
            r
        };
        let range = (a.to - a.from).abs();
        let lo = a.from.min(a.to);
        let notation = if a.format.notation == Notation::Auto {
            Notation::Decimal
        } else {
            a.format.notation
        };
        AxisSupport {
            title_font: ask(&mut |e| e.set_axis_title_font(g, layer, axis, a.title_font)),
            label_font: ask(&mut |e| e.set_axis_label_font(g, layer, axis, a.label_font)),
            line_color: ask(&mut |e| e.set_axis_line_color(g, layer, axis, Rgba(0, 0, 0, 255))),
            line_width: ask(&mut |e| e.set_axis_line_width(g, layer, axis, a.line_width.max(0.5))),
            label_color: ask(&mut |e| e.set_axis_label_color(g, layer, axis, Rgba(0, 0, 0, 255))),
            title_color: ask(&mut |e| e.set_axis_title_color(g, layer, axis, a.title_color)),
            label_size: ask(&mut |e| {
                e.set_axis_label_size(
                    g,
                    layer,
                    axis,
                    if a.label_size > 0.0 {
                        a.label_size
                    } else {
                        10.0
                    },
                )
            }),
            title_size: ask(&mut |e| {
                e.set_axis_title_size(
                    g,
                    layer,
                    axis,
                    if a.title_size > 0.0 {
                        a.title_size
                    } else {
                        10.0
                    },
                )
            }),
            notation: ask(&mut |e| e.set_axis_notation(g, layer, axis, notation)),
            decimals: ask(&mut |e| e.set_axis_decimals(g, layer, axis, a.format.decimals)),
            factor: ask(&mut |e| e.set_axis_factor(g, layer, axis, a.factor)),
            ticks: ask(&mut |e| e.set_axis_line(g, layer, axis, false, a.line)),
            tick_length: ask(&mut |e| {
                e.set_axis_tick_length(
                    g,
                    layer,
                    axis,
                    if a.tick_length > 0.0 {
                        a.tick_length
                    } else {
                        8.0
                    },
                )
            }),
            opposite: ask(&mut |e| {
                // Shown flipped, as the person's click would.
                let flipped = AxisLine {
                    shown: !a.opposite.shown,
                    ..a.opposite
                };
                e.set_axis_line(g, layer, axis, true, flipped)
            }),
            grid_major: ask(&mut |e| e.set_axis_grid(g, layer, axis, true, a.grid_major)),
            grid_minor: ask(&mut |e| e.set_axis_grid(g, layer, axis, false, a.grid_minor)),
            break_add: ask(&mut |e| {
                e.add_axis_break(g, layer, axis, lo + range * 0.4, lo + range * 0.6)
            }),
            break_remove: if a.breaks.is_empty() {
                None
            } else {
                ask(&mut |e| e.remove_axis_break(g, layer, axis, 0))
            },
        }
    }

    // -- into the files ------------------------------------------------------------------------

    /// Puts the edited axis records into an `.opj` record tree.
    pub(in crate::write) fn axis_into_opj(&self, rf: &mut RecordFile) -> Result<()> {
        let ax = &self.graph.axis;
        for (&(w, l, k, i), p) in &ax.records {
            rf.windows[w].layers[l].axis_params[k]
                .get_mut(i)
                .ok_or_else(|| refuse("an edited axis record is gone"))?
                .payload = p.clone();
        }
        for (&(w, l, k), p) in &ax.block1 {
            let mut n = k;
            let a = nth_mut(&mut rf.windows[w].layers[l].annotations, &mut n)
                .ok_or_else(|| refuse("an edited object is gone"))?;
            if matches!(a.block2, Block2::Group { .. }) {
                return Err(refuse("an edited object is a group"));
            }
            a.block1.payload = p.clone();
        }
        for (&(w, l), list) in &ax.breaks {
            let old = std::mem::take(&mut rf.windows[w].layers[l].axis_breaks);
            rf.windows[w].layers[l].axis_breaks = list
                .iter()
                .map(|(from, p)| {
                    let offset = from.and_then(|i| old.get(i)).map_or(0, |r| r.offset);
                    crate::records::Record {
                        offset,
                        payload: p.clone(),
                    }
                })
                .collect();
        }
        Ok(())
    }

    /// The edited axis records of an `.opju`, as changes by file offset.
    pub(in crate::write) fn axis_into_opju(&self, t: &Tree, ch: &mut Changes) -> Result<()> {
        let missing = || refuse("an edited axis record is gone");
        let ax = &self.graph.axis;
        let layer = |w: usize, l: usize| t.windows.get(w).and_then(|x| x.layers.get(l));
        for (&(w, l, k, i), p) in &ax.records {
            let r = layer(w, l)
                .and_then(|x| x.axis.get(1 + k))
                .and_then(|v| v.get(i))
                .ok_or_else(missing)?;
            ch.put(r.offset, r.end, Item::Token(p.clone()));
        }
        for (&(w, l, k), p) in &ax.block1 {
            let r = &layer(w, l)
                .and_then(|x| x.annotations.get(k))
                .ok_or_else(missing)?
                .block1;
            ch.put(
                r.offset,
                r.end,
                if r.frame == Frame::Raw {
                    Item::Raw(p.clone())
                } else {
                    Item::Token(p.clone())
                },
            );
        }
        for (&(w, l), list) in &ax.breaks {
            let ln = layer(w, l).ok_or_else(missing)?;
            let kept: Vec<usize> = list.iter().filter_map(|(i, _)| *i).collect();
            for (i, r) in ln.axis[0].iter().enumerate() {
                if !kept.contains(&i) {
                    ch.cut(r.offset, r.end);
                }
            }
            let new: Vec<Item> = list
                .iter()
                .filter(|(i, _)| i.is_none())
                .map(|(_, p)| Item::Token(p.clone()))
                .collect();
            if new.is_empty() {
                continue;
            }
            let at = break_list_end(ln);
            ch.insert(at, new);
        }
        Ok(())
    }
}

/// Where a break added to an `.opju` layer goes: the end of its break list, where the list's end
/// marker (6 bytes) starts. After the last break that is its end; in a list with none, 6 bytes
/// before the first record of the next non-empty axis list for each marker between (the layer's
/// tail when all lists are empty).
pub(in crate::write) fn break_list_end(l: &crate::opju_tree::LayerNode) -> usize {
    if let Some(r) = l.axis[0].last() {
        return r.end;
    }
    let (offset, markers) = l
        .axis
        .iter()
        .enumerate()
        .skip(1)
        .find_map(|(j, v)| v.first().map(|r| (r.offset, j)))
        .unwrap_or((l.tail.offset, 4));
    offset - 6 * markers
}

/// The edit error's reason without its prefix.
fn reason_of(m: &str) -> String {
    m.split_once("edit refused: ")
        .map_or(m, |x| x.1)
        .to_string()
}
