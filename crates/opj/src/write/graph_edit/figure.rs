//! Finishing a figure: a text's colour, box, angle and place, and the drawn objects (lines,
//! arrows, rectangles, ellipses) changed, added and deleted (`docs/format/graph-objects.md`,
//! "Text style" and "Drawn objects").
//!
//! As everywhere in the writer, a new object is a copy of one the file holds, only fields the
//! reader reads are set, and the edited project holds what the file reads back as.

use super::shape_record;
use super::structure::{
    ANN_COLOUR, ANN_FRAC, ANN_RECT, ANN_UID, B1_FILL, B1_OUTLINE_WIDTH, B1_ROTATION, NewAnn, i16_at,
};
use super::{
    ANN_ATTACH, ANN_NAME, Backend, GRec, ProjectEdit, f64_at, flat, layer_factor, put, refuse,
    rgb_field, u16_at,
};
use crate::error::Result;
use crate::graph::{dash_pattern, text_frame};
use crate::opju_tree::Frame;
use crate::records::Block2;
use exodus_model::{
    Anchor, ArrowHead, Font, Layer, Rgba, Scale, Shape, ShapeKind, TextFrame, TextLabel, WindowId,
};

/// Outline colour of a text's box.
const B1_OUTLINE_COLOUR: usize = 0x2A;
/// Block 1 of a drawn object. A line: point count and flags, style, width, the ends, the heads.
const LINE_POINTS: usize = 0x00;
const LINE_STYLE: usize = 0x12;
const LINE_WIDTH: usize = 0x13;
const LINE_X: usize = 0x20;
const LINE_Y: usize = 0x40;
const HEADS: [usize; 2] = [0x60, 0x6C];
const LINE_LEN: usize = 0x78;
/// A rectangle or ellipse: shape, width, style, its box as fractions (x, y, dx, dy), fill.
const RECT_WIDTH: usize = 0x05;
const RECT_STYLE: usize = 0x08;
const RECT_BOX: usize = 0x0A;
const RECT_FILL: usize = 0x42;
/// The box of old `.opj` layouts is this long, newer ones 130 bytes.
const RECT_LEN: usize = 0x5E;
/// Header of a drawn object: a second copy of its colour (lines), and of a box's place.
const ANN_COLOUR_2: usize = 0x6B;
const HEADER_BOX: usize = 0x13;
const NO_COLOUR: [u8; 4] = [0xFC, 0xFF, 0xFF, 0xFF];
/// Header of a drawn object or text: how see-through it is, in percent.
const ANN_TRANSPARENCY: usize = 0x6F;

/// The transparency of an object with header `h` whose see-through colour becomes `c`: the
/// colour's, or what the header holds when there is no colour to take it from.
fn through_of(h: &[u8], c: Option<Rgba>) -> u8 {
    c.map(Rgba::transparency).unwrap_or_else(|| {
        h.get(ANN_TRANSPARENCY)
            .copied()
            .filter(|&t| t <= 100)
            .unwrap_or(0)
    })
}

fn put_through(h: &mut [u8], percent: u8) -> Result<()> {
    match h.get_mut(ANN_TRANSPARENCY) {
        Some(t) => *t = percent,
        None if percent == 0 => {}
        None => {
            return Err(refuse(
                "the object's record is too short to hold a transparency",
            ));
        }
    }
    Ok(())
}

fn colour_field(c: Option<Rgba>) -> Result<[u8; 4]> {
    c.map_or(Ok(NO_COLOUR), rgb_field)
}

/// A width or size in points as Origin stores it (1/500 pt, before the layer's factor).
fn raw500(v: f64, f: f64, what: &str) -> Result<u16> {
    let raw = (v / f * 500.0).round();
    if !(0.0..=50_000.0).contains(&raw) {
        return Err(refuse(format!("a {what} of {v} pt is out of range")));
    }
    Ok(raw as u16)
}

/// Origin's line style code whose dashes are `dash` at line width `width`.
fn style_code(dash: &[f64], width: f64) -> Result<u8> {
    if dash.is_empty() {
        return Ok(0);
    }
    let w = width.max(0.5);
    (1..=7u8)
        .filter_map(|c| {
            let units = dash_pattern(c)?;
            let k = dash[0] / units.first()?;
            let fits = units.len() == dash.len()
                && units
                    .iter()
                    .zip(dash)
                    .all(|(u, d)| (u * k - d).abs() < 1e-6 * d.max(1.0));
            fits.then_some((c, (k - w).abs()))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(c, _)| c)
        .ok_or_else(|| refuse("Origin has no line style with this dash pattern"))
}

/// The head's code, and its width and length in points where it has them.
fn head_code(h: ArrowHead) -> (u32, Option<f64>, Option<f64>) {
    match h {
        ArrowHead::None => (0, None, None),
        ArrowHead::Filled { width, length } => (1, Some(width), Some(length)),
        ArrowHead::Chevron { width, length } => (2, Some(width), Some(length)),
        ArrowHead::Open { width, length } => (3, Some(width), Some(length)),
        ArrowHead::Bar { width } => (7, Some(width), None),
    }
}

/// The place of value `v` of an axis along the frame, 0 at `from` and 1 at `to`.
fn along(v: f64, from: f64, to: f64, scale: Scale) -> Result<f64> {
    let t = |v: f64| match scale {
        Scale::Linear => Some(v),
        Scale::Log10 | Scale::Ln | Scale::Log2 => (v > 0.0).then(|| v.ln()),
        Scale::Reciprocal => (v != 0.0).then_some(1.0 / v),
        Scale::Probability => None,
    };
    match (t(v), t(from), t(to)) {
        (Some(v), Some(a), Some(b)) if a != b => Ok((v - a) / (b - a)),
        _ => Err(refuse(
            "the place of a line on this axis scale is not computed; not written",
        )),
    }
}

/// The page box (units) of a line's ends.
fn line_box(l: &Layer, frame: [f64; 4], page: [f64; 2], s: &Shape) -> Result<[f64; 4]> {
    let [fl, ft, fr, fb] = frame;
    let mut pts = [(0.0, 0.0); 2];
    for (p, (x, y)) in pts.iter_mut().zip([s.from, s.to]) {
        *p = match s.anchor {
            Anchor::Page => (x * page[0], y * page[1]),
            Anchor::Frame => (fl + x * (fr - fl), ft + y * (fb - ft)),
            Anchor::Data => {
                if !l.x.breaks.is_empty() || !l.y.breaks.is_empty() {
                    return Err(refuse(
                        "the line is placed by its values on an axis with a break; not written",
                    ));
                }
                let x = if x.is_finite() {
                    x
                } else if x > 0.0 {
                    l.x.to
                } else {
                    l.x.from
                };
                let y = if y.is_finite() {
                    y
                } else if y > 0.0 {
                    l.y.to
                } else {
                    l.y.from
                };
                (
                    fl + along(x, l.x.from, l.x.to, l.x.scale)? * (fr - fl),
                    fb - along(y, l.y.from, l.y.to, l.y.scale)? * (fb - ft),
                )
            }
        };
    }
    let [(x0, y0), (x1, y1)] = pts;
    Ok([x0.min(x1), y0.min(y1), x0.max(x1), y0.max(y1)])
}

fn put_rect(h: &mut [u8], rect: [f64; 4]) -> Result<()> {
    if !rect.iter().all(|v| (-32000.0..=32000.0).contains(v)) {
        return Err(refuse("the place is off the page's range"));
    }
    for (i, v) in rect.iter().enumerate() {
        put(h, ANN_RECT + 2 * i, &(*v as i16).to_le_bytes(), "rectangle")?;
    }
    Ok(())
}

fn rect_of(h: &[u8]) -> Result<[f64; 4]> {
    let r = |i: usize| i16_at(h, ANN_RECT + 2 * i).map(f64::from);
    match (r(0), r(1), r(2), r(3)) {
        (Some(a), Some(b), Some(c), Some(d)) => Ok([a, b, c, d]),
        _ => Err(refuse("the object's header is too short for its rectangle")),
    }
}

impl ProjectEdit {
    /// The page size in page units.
    pub(super) fn page_units(&self, wi: usize) -> Result<[f64; 2]> {
        let h = &self.graph.windows[wi].header.payload;
        match (u16_at(h, 0x23), u16_at(h, 0x25)) {
            (Some(w), Some(h)) if w > 0 && h > 0 => Ok([f64::from(w), f64::from(h)]),
            _ => Err(refuse("the graph's page size is not stored")),
        }
    }

    fn ann_payload(&self, loc: GRec, what: &str) -> Result<Vec<u8>> {
        self.check_frame(loc)?;
        Ok(self
            .graph
            .payload(loc)
            .ok_or_else(|| refuse(format!("the object has no {what}")))?
            .to_vec())
    }

    // -- texts ----------------------------------------------------------------------------------

    fn label_of(&self, graph: WindowId, layer: usize, index: Option<usize>) -> Result<TextLabel> {
        let (_, l) = self.graph_layer(graph, layer)?;
        match index {
            Some(i) => l.texts.get(i),
            None => l.legend.as_ref(),
        }
        .cloned()
        .ok_or_else(|| refuse("the layer has no such text"))
    }

    fn set_label_model(&mut self, graph: WindowId, layer: usize, at: Option<usize>, t: TextLabel) {
        let l = self.layer_mut(graph, layer);
        match at {
            Some(i) => l.texts[i] = t,
            None => l.legend = Some(t),
        }
    }

    /// Sets the colour of free text `index`, or of the legend (`None`).
    pub fn set_text_color(
        &mut self,
        graph: WindowId,
        layer: usize,
        index: Option<usize>,
        c: Rgba,
    ) -> Result<()> {
        let (wi, k) = self.text_place(graph, layer, index)?;
        let mut t = self.label_of(graph, layer, index)?;
        let loc = GRec::AnnHeader(wi, layer, k);
        let mut h = self.ann_payload(loc, "header")?;
        put(&mut h, ANN_COLOUR, &rgb_field(c)?, "text colour")?;
        t.color = c;
        self.patch(graph, loc, h);
        self.set_label_model(graph, layer, index, t);
        Ok(())
    }

    /// Sets the font of free text `index`, or of the legend (`None`); `font` `None` is the
    /// default font.
    pub fn set_text_font(
        &mut self,
        graph: WindowId,
        layer: usize,
        index: Option<usize>,
        font: Option<Font>,
    ) -> Result<()> {
        let (wi, k) = self.text_place(graph, layer, index)?;
        let mut t = self.label_of(graph, layer, index)?;
        let loc = GRec::AnnBlock1(wi, layer, k);
        let mut b1 = self.ann_payload(loc, "block 1")?;
        if b1.len() < crate::font::TEXT_ID + 2 {
            return Err(refuse("the text's record is too short to hold a font"));
        }
        crate::font::set_text(&mut b1, font);
        t.font = font;
        self.patch(graph, loc, b1);
        self.set_label_model(graph, layer, index, t);
        Ok(())
    }

    /// Sets the box around a text: outline colour and width, and fill.
    pub fn set_text_box(
        &mut self,
        graph: WindowId,
        layer: usize,
        index: Option<usize>,
        frame: TextFrame,
    ) -> Result<()> {
        let (wi, k) = self.text_place(graph, layer, index)?;
        let mut t = self.label_of(graph, layer, index)?;
        let loc = GRec::AnnBlock1(wi, layer, k);
        let mut b1 = self.ann_payload(loc, "block 1")?;
        let width = if frame.border.is_some() {
            raw500(frame.width, 1.0, "box outline")?
        } else {
            0
        };
        let fill = colour_field(frame.fill.map(Rgba::opaque))?;
        put(&mut b1, B1_FILL, &fill, "box fill")?;
        put(&mut b1, B1_OUTLINE_WIDTH, &width.to_le_bytes(), "outline")?;
        put(
            &mut b1,
            B1_OUTLINE_COLOUR,
            &colour_field(frame.border)?,
            "outline colour",
        )?;
        // The fill's transparency is in the object's header; the outline is always opaque.
        if frame.border.is_some_and(|c| c.3 != 255) {
            return Err(refuse("Origin draws the outline of a text box opaque"));
        }
        let hloc = GRec::AnnHeader(wi, layer, k);
        let mut h = self.ann_payload(hloc, "header")?;
        let through = through_of(&h, frame.fill);
        put_through(&mut h, through)?;
        t.frame = text_frame(&b1).map(|mut f| {
            f.fill = f.fill.map(|c| c.seen_through(through));
            f
        });
        self.patch(graph, hloc, h);
        self.patch(graph, loc, b1);
        self.set_label_model(graph, layer, index, t);
        Ok(())
    }

    /// Puts a text's start point at `x`, `y` (fractions of the layer frame) and turns it to
    /// `rotation` degrees. The rectangle holds the turned text, so a change of angle is written
    /// for quarter turns only: there the rectangle's sides are the text's.
    pub fn set_text_place(
        &mut self,
        graph: WindowId,
        layer: usize,
        index: Option<usize>,
        x: f64,
        y: f64,
        rotation: f64,
    ) -> Result<()> {
        let (wi, k) = self.text_place(graph, layer, index)?;
        let mut t = self.label_of(graph, layer, index)?;
        if !(x.is_finite() && y.is_finite() && rotation.is_finite()) {
            return Err(refuse("a position and an angle must be finite numbers"));
        }
        let quarter = |r: f64| r.rem_euclid(90.0) == 0.0;
        let turn = rotation != t.rotation;
        if turn && !(quarter(rotation) && quarter(t.rotation)) {
            return Err(refuse(
                "only quarter turns are written: the box of a text at another angle does not tell its size",
            ));
        }
        let hloc = GRec::AnnHeader(wi, layer, k);
        let mut h = self.ann_payload(hloc, "header")?;
        let [fl, ft, fr, fb] = self.frame_units(wi, layer)?;
        let [l0, t0, r0, b0] = rect_of(&h)?;
        let (Some(sx), Some(sy)) = (f64_at(&h, ANN_FRAC), f64_at(&h, ANN_FRAC + 8)) else {
            return Err(refuse("the object's header is too short for its position"));
        };
        let (mut w, mut tall) = (r0 - l0, b0 - t0);
        let ax = (fl + x * (fr - fl)).round();
        let ay = (ft + y * (fb - ft)).round();
        // The start point is a corner of the rectangle: which one says the quarter turn.
        let q = |r: f64| (r.rem_euclid(360.0) / 90.0).round() as i64 % 4;
        if turn && (q(rotation) - q(t.rotation)) % 2 != 0 {
            (w, tall) = (tall, w);
        }
        let (left, top) = match q(rotation) {
            1 => (ax, ay - tall),
            2 => (ax - w, ay - tall),
            3 => (ax - w, ay),
            _ => (ax, ay),
        };
        put_rect(&mut h, [left, top, left + w, top + tall])?;
        let (nx, ny) = ((ax - fl) / (fr - fl), (ay - ft) / (fb - ft));
        // Origin's own copy of the place keeps its offset (see "Stored position fractions").
        for (at, v) in [(ANN_FRAC, sx + (nx - t.x)), (ANN_FRAC + 8, sy + (ny - t.y))] {
            if v.is_finite() {
                put(&mut h, at, &v.to_le_bytes(), "position")?;
            }
        }
        self.patch(graph, hloc, h);
        if turn {
            let bloc = GRec::AnnBlock1(wi, layer, k);
            let mut b1 = self.ann_payload(bloc, "block 1")?;
            let tenths = (rotation * 10.0).round() as i16;
            put(&mut b1, B1_ROTATION, &tenths.to_le_bytes(), "rotation")?;
            self.patch(graph, bloc, b1);
            t.rotation = f64::from(tenths) / 10.0;
        }
        (t.x, t.y) = (nx, ny);
        self.set_label_model(graph, layer, index, t);
        Ok(())
    }

    // -- drawn objects --------------------------------------------------------------------------

    /// The annotation of each drawn object of the model, in the model's order. An integrated
    /// area, a `Polygon`, the pieces of a `Polyline` and a point label's leader line are shapes
    /// too and have no entry (`None`).
    fn shape_places(&self, wi: usize, graph: WindowId, layer: usize) -> Result<Vec<Option<usize>>> {
        let (_, l) = self.graph_layer(graph, layer)?;
        let [fl, ft, fr, fb] = self.frame_units(wi, layer)?;
        let frac = |x: f64, y: f64| ((x - fl) / (fr - fl), (y - ft) / (fb - ft));
        let mut out = vec![None; l.shapes.len()];
        let mut next = 0;
        for k in 0..self.graph.ann_total(wi, layer) {
            if self.graph.st.ann_del.contains(&(wi, layer, k)) {
                continue;
            }
            let (Some(h), Some(b)) = (
                self.graph.payload(GRec::AnnHeader(wi, layer, k)),
                self.graph.payload(GRec::AnnBlock1(wi, layer, k)),
            ) else {
                continue;
            };
            let kind = h.get(2).copied().unwrap_or(0);
            let hidden = h.get(ANN_ATTACH).is_some_and(|a| a & 0x10 != 0);
            if !matches!(kind, 0x21 | 0x22 | 0x31 | 0x32) || hidden {
                continue;
            }
            // The object the model shows next that this record says: by its ends or its box.
            let found = (next..l.shapes.len()).find(|&i| {
                let s = &l.shapes[i];
                if matches!(kind, 0x22 | 0x32) {
                    s.kind == ShapeKind::Line
                        && [LINE_X, LINE_X + 8, LINE_Y, LINE_Y + 8]
                            .iter()
                            .map(|&o| f64_at(b, o))
                            .eq([s.from.0, s.to.0, s.from.1, s.to.1].map(Some))
                } else {
                    matches!(s.kind, ShapeKind::Rectangle | ShapeKind::Ellipse)
                        && rect_of(h)
                            .is_ok_and(|r| s.from == frac(r[0], r[1]) && s.to == frac(r[2], r[3]))
                }
            });
            if let Some(i) = found {
                out[i] = Some(k);
                next = i + 1;
            }
        }
        Ok(out)
    }

    fn shape_place(&self, graph: WindowId, layer: usize, index: usize) -> Result<(usize, usize)> {
        let (wi, _) = self.graph_layer(graph, layer)?;
        self.shape_places(wi, graph, layer)?
            .get(index)
            .copied()
            .flatten()
            .map(|k| (wi, k))
            .ok_or_else(|| {
                refuse("this is an integrated area, a polygon, a polyline or a leader line, or its record is not found; it is not written")
            })
    }

    /// Writes into the records `h` and `b1` what `new` changes of `old`, and returns the object
    /// as the file reads back.
    fn patch_shape(
        &self,
        (graph, layer): (WindowId, usize),
        (old, new): (&Shape, &Shape),
        h: &mut [u8],
        b1: &mut [u8],
    ) -> Result<Shape> {
        let (wi, l) = self.graph_layer(graph, layer)?;
        let line = old.kind == ShapeKind::Line;
        if line != (new.kind == ShapeKind::Line) || new.kind == ShapeKind::Polygon {
            return Err(refuse("a line stays a line and a box stays a box"));
        }
        if old.anchor != new.anchor {
            return Err(refuse("what a drawn object is attached to is not changed"));
        }
        let ends = [new.from.0, new.from.1, new.to.0, new.to.1];
        if !ends.iter().all(|v| v.is_finite()) {
            return Err(refuse("a position must be finite numbers"));
        }
        let on_page = h.get(ANN_ATTACH).is_some_and(|a| a & 0x0F == 1);
        let f = if on_page {
            1.0
        } else {
            layer_factor(
                self.graph
                    .payload(GRec::Layer(wi, layer))
                    .unwrap_or_default(),
            )
        };
        let mut out = new.clone();
        // Header 0x6F is the transparency of a line as a whole and of a box's fill; a box's
        // outline stays opaque. Colours are written opaque and the field from their alpha.
        if !line && new.color.is_some_and(|c| c.3 != 255) {
            return Err(refuse("Origin draws the outline of a box opaque"));
        }
        let through = through_of(h, if line { new.color } else { new.fill });
        if through != through_of(h, None) {
            put_through(h, through)?;
        }
        let seen = |c: Option<Rgba>| c.map(|c| c.seen_through(through));
        let opaque = |c: Option<Rgba>| c.map(Rgba::opaque);
        if old.color != new.color {
            let twin = h.get(ANN_COLOUR..ANN_COLOUR + 4) == h.get(ANN_COLOUR_2..ANN_COLOUR_2 + 4);
            put(h, ANN_COLOUR, &colour_field(opaque(new.color))?, "colour")?;
            if twin {
                put(h, ANN_COLOUR_2, &colour_field(opaque(new.color))?, "colour")?;
            }
            out.color = if line { seen(new.color) } else { new.color };
        }
        let (width_at, style_at) = if line {
            (LINE_WIDTH, LINE_STYLE)
        } else {
            (RECT_WIDTH, RECT_STYLE)
        };
        if old.width != new.width || old.dash != new.dash {
            let raw = raw500(new.width, f, "line width")?;
            let w = f64::from(raw) / 500.0;
            // Dashes are stored as a code; the reader draws them by the stored width.
            let code = if old.dash == new.dash {
                *b1.get(style_at).ok_or_else(|| refuse("no line style"))?
            } else {
                style_code(&new.dash, new.width / f)?
            };
            put(b1, width_at, &raw.to_le_bytes(), "line width")?;
            put(b1, style_at, &[code], "line style")?;
            out.width = w * f;
            out.dash = dash_pattern(code)
                .map(|u| u.iter().map(|u| u * w.max(0.5) * f).collect())
                .unwrap_or_default();
        }
        if !line {
            if old.kind != new.kind {
                let code = u8::from(new.kind == ShapeKind::Ellipse) * 2;
                put(b1, 0, &[code], "shape")?;
            }
            if old.fill != new.fill {
                put(b1, RECT_FILL, &colour_field(opaque(new.fill))?, "fill")?;
                out.fill = seen(new.fill);
            }
        } else {
            for (at, a, z) in [
                (HEADS[0], old.begin, new.begin),
                (HEADS[1], old.end, new.end),
            ] {
                if a == z {
                    continue;
                }
                let (code, width, length) = head_code(z);
                put(b1, at, &code.to_le_bytes(), "arrow head")?;
                let mut read = [0.0; 2];
                for (j, (v, o)) in [(width, 4), (length, 8)].into_iter().enumerate() {
                    let Some(v) = v else { continue };
                    let raw = u32::from(raw500(v, 1.0, "arrow head")?);
                    put(b1, at + o, &raw.to_le_bytes(), "arrow head")?;
                    read[j] = f64::from(raw) / 500.0;
                }
                let [width, length] = read;
                let got = match z {
                    ArrowHead::None => ArrowHead::None,
                    ArrowHead::Filled { .. } => ArrowHead::Filled { width, length },
                    ArrowHead::Open { .. } => ArrowHead::Open { width, length },
                    ArrowHead::Chevron { .. } => ArrowHead::Chevron { width, length },
                    ArrowHead::Bar { .. } => ArrowHead::Bar { width },
                };
                if at == HEADS[0] {
                    out.begin = got;
                } else {
                    out.end = got;
                }
            }
        }
        if (old.from, old.to) == (new.from, new.to) {
            return Ok(out);
        }
        let frame = self.frame_units(wi, layer)?;
        let page = self.page_units(wi)?;
        let [fl, ft, fr, fb] = frame;
        let was = rect_of(h)?;
        let rect = if line {
            if b1.get(LINE_POINTS).is_none_or(|b| b & 0x1F != 2) {
                return Err(refuse(
                    "the line has more than two points; moving it is not written",
                ));
            }
            // The stored rectangle holds the line with room for its heads: that room stays.
            let old_box = line_box(l, frame, page, old)?;
            let now = line_box(l, frame, page, new)?;
            for (o, v) in [LINE_X, LINE_X + 8, LINE_Y, LINE_Y + 8]
                .into_iter()
                .zip([new.from.0, new.to.0, new.from.1, new.to.1])
            {
                put(b1, o, &v.to_le_bytes(), "line end")?;
            }
            [0, 1, 2, 3].map(|i| (now[i] + was[i] - old_box[i]).round())
        } else {
            let x = |v: f64| (fl + v * (fr - fl)).round();
            let y = |v: f64| (ft + v * (fb - ft)).round();
            let rect = [
                x(new.from.0.min(new.to.0)),
                y(new.from.1.min(new.to.1)),
                x(new.from.0.max(new.to.0)),
                y(new.from.1.max(new.to.1)),
            ];
            patch_box(b1, was, rect, frame, page, on_page)?;
            out.from = ((rect[0] - fl) / (fr - fl), (rect[1] - ft) / (fb - ft));
            out.to = ((rect[2] - fl) / (fr - fl), (rect[3] - ft) / (fb - ft));
            rect
        };
        put_rect(h, rect)?;
        Ok(out)
    }

    /// Makes drawn object `index` of a layer what `new` says: place, colour, width, dash,
    /// fill, arrow heads, rectangle or ellipse.
    pub fn set_shape(
        &mut self,
        graph: WindowId,
        layer: usize,
        index: usize,
        new: &Shape,
    ) -> Result<()> {
        let (wi, k) = self.shape_place(graph, layer, index)?;
        let old = self.graph_layer(graph, layer)?.1.shapes[index].clone();
        let (hloc, bloc) = (GRec::AnnHeader(wi, layer, k), GRec::AnnBlock1(wi, layer, k));
        let mut h = self.ann_payload(hloc, "header")?;
        let mut b1 = self.ann_payload(bloc, "block 1")?;
        let got = self.patch_shape((graph, layer), (&old, new), &mut h, &mut b1)?;
        self.patch(graph, hloc, h);
        self.patch(graph, bloc, b1);
        self.layer_mut(graph, layer).shapes[index] = got;
        Ok(())
    }

    /// Deletes drawn object `index` of a layer.
    pub fn delete_shape(&mut self, graph: WindowId, layer: usize, index: usize) -> Result<()> {
        let (wi, k) = self.shape_place(graph, layer, index)?;
        self.delete_annotation(graph, wi, layer, k)?;
        self.layer_mut(graph, layer).shapes.remove(index);
        Ok(())
    }

    /// An object of the file a new line (`line`) or box can be copied from, attached to a layer
    /// frame where the file has one.
    fn shape_template(&self, wi: usize, layer: usize, line: bool) -> Option<(usize, usize, usize)> {
        let mut order = vec![(wi, layer)];
        for (w, win) in self.graph.windows.iter().enumerate() {
            order.extend(
                (0..win.layers.len())
                    .map(|l| (w, l))
                    .filter(|&p| p != (wi, layer)),
            );
        }
        let mut fallback = None;
        for (w, l) in order {
            let mut all = Vec::new();
            flat(
                &self.graph.windows[w].layers[l].annotations,
                false,
                &mut all,
            );
            for (k, (a, inner)) in all.iter().enumerate() {
                let (h, b) = (&a.header.payload, &a.block1.payload);
                let kind = h.get(2).copied().unwrap_or(0);
                let right = if line {
                    kind == 0x22 && b.len() >= LINE_LEN && b.first().is_some_and(|b| b & 0x1F == 2)
                } else {
                    kind == 0x21 && b.len() >= RECT_LEN && matches!(b.first(), Some(0 | 2))
                };
                let plain = !*inner
                    && matches!(a.block3.payload.as_slice(), [] | [1, 0])
                    && matches!(&a.block2, Block2::Data(r) if r.payload.is_empty())
                    && h.get(ANN_ATTACH).is_some_and(|b| b & 0x10 == 0)
                    && h.len() >= ANN_NAME + 33;
                if !(right && plain && self.shape_copyable(w, l, k)) {
                    continue;
                }
                if h[ANN_ATTACH] & 0x0F == 0 {
                    return Some((w, l, k));
                }
                fallback.get_or_insert((w, l, k));
            }
        }
        fallback
    }

    /// Whether an annotation's records are framed as a new one is written.
    fn shape_copyable(&self, w: usize, l: usize, k: usize) -> bool {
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
                        && n.storage.frame == Frame::Empty
                        && n.block1.frame == Frame::Token
                        && matches!(n.block2.frame, Frame::Raw | Frame::Empty | Frame::Classic)
                        && matches!(n.block3.frame, Frame::Raw | Frame::Empty)
                        && n.extras.iter().all(|e| e.frame == Frame::Empty)
                }),
        }
    }

    /// The header length every annotation of this file has: it says which layout its program
    /// version writes.
    fn header_length(&self) -> Option<usize> {
        self.graph
            .windows
            .iter()
            .flat_map(|w| &w.layers)
            .flat_map(|l| &l.annotations)
            .map(|a| a.header.payload.len())
            .next()
    }

    /// A new line or box: the file's own of the kind, else one built from what the corpus
    /// says of the file's layout.
    fn new_shape_records(&self, wi: usize, layer: usize, line: bool) -> Result<NewRecords> {
        if let Some((tw, tl, tk)) = self.shape_template(wi, layer, line) {
            let of = |loc: GRec| {
                self.graph
                    .payload(loc)
                    .map(<[u8]>::to_vec)
                    .ok_or_else(|| refuse("the object to copy has no record"))
            };
            let mut all = Vec::new();
            flat(
                &self.graph.windows[tw].layers[tl].annotations,
                false,
                &mut all,
            );
            let classic = match &self.backend {
                Backend::Opj(_) => false,
                Backend::Opju(o, _) => o
                    .tree()
                    .windows
                    .get(tw)
                    .and_then(|x| x.layers.get(tl))
                    .and_then(|x| x.annotations.get(tk))
                    .is_some_and(|n| n.block2.frame == Frame::Classic),
            };
            return Ok(NewRecords {
                header: of(GRec::AnnHeader(tw, tl, tk))?,
                block1: of(GRec::AnnBlock1(tw, tl, tk))?,
                block3: all[tk].0.block3.payload.clone(),
                classic,
            });
        }
        let opju = matches!(self.backend, Backend::Opju(..));
        let built = self
            .header_length()
            .and_then(|n| shape_record::plain(opju, line, n))
            .ok_or_else(|| {
                refuse(if line {
                    "no line or arrow was ever seen in a file of this program version, and the file holds none: its record is not known"
                } else {
                    "no rectangle or ellipse was ever seen in a file of this program version, and the file holds none: its record is not known"
                })
            })?;
        Ok(NewRecords {
            header: built.header,
            block1: built.block1,
            block3: built.block3,
            // Every `.opju` object of the corpus frames its empty second block this way.
            classic: opju,
        })
    }

    /// Why a line or arrow (`line`), else a rectangle or ellipse, cannot be added to a layer.
    /// The app asks before the person draws one.
    pub fn can_add_shape(&self, graph: WindowId, layer: usize, line: bool) -> Result<()> {
        let (wi, _) = self.graph_layer(graph, layer)?;
        self.no_groups(wi, layer)?;
        if self.graph.windows[wi].layers[layer].annotations.is_empty() {
            return Err(refuse(
                "the layer holds no object to place a new one after; not written",
            ));
        }
        self.new_shape_records(wi, layer, line).map(|_| ())
    }

    /// Adds a drawn object to a layer, placed by the layer frame; returns its place in
    /// `Layer::shapes`.
    pub fn add_shape(&mut self, graph: WindowId, layer: usize, shape: &Shape) -> Result<usize> {
        let line = shape.kind == ShapeKind::Line;
        self.can_add_shape(graph, layer, line)?;
        let by_values = line && shape.anchor == Anchor::Data;
        if !(shape.anchor == Anchor::Frame || by_values) || shape.kind == ShapeKind::Polygon {
            return Err(refuse(
                "a new drawn object is placed by the layer frame, or a line by the axes' values",
            ));
        }
        let (wi, l) = self.graph_layer(graph, layer)?;
        // Before the leader lines of point labels, which the reader puts last.
        let at = l.shapes.len();
        let NewRecords {
            header: mut h,
            block1: mut b1,
            block3,
            classic,
        } = self.new_shape_records(wi, layer, line)?;
        h[2] = if line { 0x22 } else { 0x21 };
        h[ANN_ATTACH] &= !0x0F;
        if by_values {
            h[ANN_ATTACH] |= 2;
        }
        if let Some(t) = h.get_mut(ANN_TRANSPARENCY) {
            *t = 0;
        }
        let names = self.graph.ann_names(wi, layer);
        // Origin's own names.
        let base = match shape.kind {
            ShapeKind::Line => "Line",
            ShapeKind::Ellipse => "Circle",
            _ => "Rect",
        };
        let name = (1..)
            .map(|n| format!("{base}{n}"))
            .find(|c| !names.iter().any(|x| x.eq_ignore_ascii_case(c)))
            .expect("some name is free");
        h[ANN_NAME..ANN_NAME + 33].fill(0);
        h[ANN_NAME..ANN_NAME + name.len()].copy_from_slice(name.as_bytes());
        if h.len() >= ANN_UID + 4 {
            h[ANN_UID..ANN_UID + 4].fill(0);
        }
        // Set every field, whatever the template holds: put the copy on the whole frame,
        // then write the difference from an object that differs in everything.
        let [fl, ft, fr, fb] = self.frame_units(wi, layer)?;
        put_rect(&mut h, [fl, ft, fr, fb])?;
        if line {
            for (o, v) in [LINE_X, LINE_X + 8, LINE_Y, LINE_Y + 8]
                .into_iter()
                .zip([0.0f64, 1.0, 0.0, 1.0])
            {
                put(&mut b1, o, &v.to_le_bytes(), "line end")?;
            }
        } else {
            put(
                &mut b1,
                0,
                &[u8::from(shape.kind == ShapeKind::Ellipse) * 2],
                "shape",
            )?;
            for (i, v) in [0.0f64, 0.0, 1.0, 1.0].into_iter().enumerate() {
                put(&mut b1, RECT_BOX + 8 * i, &v.to_le_bytes(), "box")?;
            }
        }
        let start = Shape {
            kind: shape.kind,
            anchor: shape.anchor,
            // The ends of a line placed by values are always written.
            from: if by_values {
                (f64::NAN, f64::NAN)
            } else {
                (0.0, 0.0)
            },
            to: (1.0, 1.0),
            color: Some(Rgba(1, 2, 3, 255)),
            width: -1.0,
            dash: vec![-1.0],
            fill: (!line).then_some(Rgba(1, 2, 3, 255)),
            begin: ArrowHead::Bar { width: -1.0 },
            end: ArrowHead::Bar { width: -1.0 },
            points: Vec::new(),
        };
        let mut want = shape.clone();
        put(
            &mut h,
            ANN_COLOUR,
            &colour_field(want.color.map(Rgba::opaque))?,
            "colour",
        )?;
        if line {
            want.fill = None;
        }
        let got = self.patch_shape((graph, layer), (&start, &want), &mut h, &mut b1)?;
        if let Some(c) = h.get(ANN_COLOUR..ANN_COLOUR + 4).map(<[u8]>::to_vec)
            && h.len() >= ANN_COLOUR_2 + 4
        {
            put(&mut h, ANN_COLOUR_2, &c, "colour")?;
        }
        // A box's header repeats where its box starts.
        if !line
            && h.len() >= HEADER_BOX + 16
            && let Some(start) = b1.get(RECT_BOX..RECT_BOX + 16).map(<[u8]>::to_vec)
        {
            put(&mut h, HEADER_BOX, &start, "box")?;
        }
        self.graph
            .st
            .ann_new
            .entry((wi, layer))
            .or_default()
            .push(NewAnn {
                header: h,
                block1: b1,
                block2: Vec::new(),
                block3,
                classic,
            });
        self.layer_mut(graph, layer).shapes.insert(at, got);
        self.mark_graph(graph);
        Ok(at)
    }
}

/// The records a new drawn object starts from.
struct NewRecords {
    header: Vec<u8>,
    block1: Vec<u8>,
    block3: Vec<u8>,
    classic: bool,
}

/// The box a rectangle or ellipse keeps in block 1 beside its page rectangle: a corner and its
/// extent, as fractions of the frame (of the page when attached to it). The signs say which
/// corner; a box that does not agree with the rectangle is not rewritten.
fn patch_box(
    b1: &mut [u8],
    was: [f64; 4],
    now: [f64; 4],
    frame: [f64; 4],
    page: [f64; 2],
    on_page: bool,
) -> Result<()> {
    let (ox, oy, w, h) = if on_page {
        (0.0, 0.0, page[0], page[1])
    } else {
        (frame[0], frame[1], frame[2] - frame[0], frame[3] - frame[1])
    };
    let disagree =
        || refuse("the two places the file stores for this box disagree; moving it is not written");
    let mut v = [0.0; 4];
    for (i, v) in v.iter_mut().enumerate() {
        *v = f64_at(b1, RECT_BOX + 8 * i).ok_or_else(disagree)?;
    }
    for (axis, origin, size) in [(0, ox, w), (1, oy, h)] {
        let (a, d) = (v[axis], v[axis + 2]);
        let (lo, hi) = ((was[axis] - origin) / size, (was[axis + 2] - origin) / size);
        if !((a.min(a + d) - lo).abs() < 0.004 && (a.max(a + d) - hi).abs() < 0.004) {
            return Err(disagree());
        }
        let (lo, hi) = ((now[axis] - origin) / size, (now[axis + 2] - origin) / size);
        let (a, d) = if d < 0.0 {
            (hi, lo - hi)
        } else {
            (lo, hi - lo)
        };
        put(b1, RECT_BOX + 8 * axis, &a.to_le_bytes(), "box")?;
        put(b1, RECT_BOX + 8 * (axis + 2), &d.to_le_bytes(), "box")?;
    }
    Ok(())
}
