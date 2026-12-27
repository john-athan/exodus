//! A layer moved and resized, and the page size (`docs/format/graph-objects.md`, "Layer frame
//! and page").
//!
//! The file stores every object of a layer by its rectangle on the page, so a frame that moves
//! takes the objects attached to it along: inside the frame by proportion, outside it at the
//! same distance from the edge (an axis title stays as far from its axis). Objects attached to
//! the page stay.

use super::structure::{ANN_RECT, LAYER_FRAME, i16_at};
use super::{ANN_ATTACH, ANN_KIND, GRec, ProjectEdit, flat, put, refuse, u16_at};
use crate::error::Result;
use exodus_model::{Layer, Rect, Window, WindowId};

/// Window header: the page size in page units and the units' resolution in dots per inch.
const PAGE_W: usize = 0x23;
const PAGE_H: usize = 0x25;
const PAGE_DPI: usize = 0x57;
/// Block 1 of a text: its angle in tenths of a degree.
const ROTATION: usize = 0x02;
/// Annotation kinds whose rectangle is a place on the page: texts, pictures, drawn objects,
/// lines and areas.
const PLACED: [u8; 7] = [0x00, 0x21, 0x22, 0x23, 0x31, 0x32, 0x33];

/// Where page coordinate `v` goes when the frame's side `old` becomes `new`.
fn moved(v: f64, old: (f64, f64), new: (f64, f64)) -> f64 {
    if v < old.0 {
        new.0 - (old.0 - v)
    } else if v > old.1 {
        new.1 + (v - old.1)
    } else {
        (new.0 + (v - old.0) * (new.1 - new.0) / (old.1 - old.0)).round()
    }
}

impl ProjectEdit {
    fn points_per_unit(&self, wi: usize) -> Result<f64> {
        match u16_at(&self.graph.windows[wi].header.payload, PAGE_DPI) {
            Some(dpi) if dpi > 0 => Ok(72.0 / f64::from(dpi)),
            _ => Err(refuse("the graph has no resolution field")),
        }
    }

    /// Sets the page size in points; the file holds it in whole page units. The layers keep
    /// their places (see [`ProjectEdit::set_layer_frame`]).
    pub fn set_page_size(&mut self, graph: WindowId, width: f64, height: f64) -> Result<()> {
        let wi = self.graph_window(graph)?;
        let k = self.points_per_unit(wi)?;
        let (w, h) = ((width / k).round(), (height / k).round());
        if !((1.0..=65535.0).contains(&w) && (1.0..=65535.0).contains(&h)) {
            return Err(refuse(format!(
                "a page of {width} by {height} pt is out of the range the file holds"
            )));
        }
        // Lines attached to the page are fractions of it, and a text's page place does not
        // change: the shown fractions of the frame stay, so nothing else moves in the file.
        let loc = GRec::Window(wi);
        self.check_frame(loc)?;
        let mut head = self
            .graph
            .payload(loc)
            .ok_or_else(|| refuse("the graph has no window header"))?
            .to_vec();
        put(&mut head, PAGE_W, &(w as u16).to_le_bytes(), "page width")?;
        put(&mut head, PAGE_H, &(h as u16).to_le_bytes(), "page height")?;
        self.patch(graph, loc, head);
        if let Some(Window::Graph(g)) = self.after.root.window_mut(graph) {
            (g.width, g.height) = (w * k, h * k);
        }
        Ok(())
    }

    /// Moves and resizes a layer: `frame` in points from the page's top-left corner.
    pub fn set_layer_frame(&mut self, graph: WindowId, layer: usize, frame: Rect) -> Result<()> {
        let (wi, _) = self.graph_layer(graph, layer)?;
        self.no_groups(wi, layer)?;
        let k = self.points_per_unit(wi)?;
        let old = self.frame_units(wi, layer)?;
        let new = [
            (frame.x / k).round(),
            (frame.y / k).round(),
            ((frame.x + frame.width) / k).round(),
            ((frame.y + frame.height) / k).round(),
        ];
        if !(new.iter().all(|v| (-32000.0..=32000.0).contains(v))
            && new[2] - new[0] >= 2.0
            && new[3] - new[1] >= 2.0)
        {
            return Err(refuse("the frame is empty or off the page's range"));
        }
        let (ox, oy) = ((old[0], old[2]), (old[1], old[3]));
        let (nx, ny) = ((new[0], new[2]), (new[1], new[3]));
        // Every record's rectangle, before and after.
        let mut all = Vec::new();
        flat(
            &self.graph.windows[wi].layers[layer].annotations,
            false,
            &mut all,
        );
        let count = self.graph.ann_total(wi, layer).max(all.len());
        let mut rects: Vec<([f64; 4], [f64; 4])> = Vec::new();
        for i in 0..count {
            if self.graph.st.ann_del.contains(&(wi, layer, i)) {
                continue;
            }
            let loc = GRec::AnnHeader(wi, layer, i);
            let Some(h) = self.graph.payload(loc) else {
                continue;
            };
            let (Some(&kind), Some(&attach)) = (h.get(ANN_KIND), h.get(ANN_ATTACH)) else {
                continue;
            };
            let r = |j: usize| i16_at(h, ANN_RECT + 2 * j).map(f64::from);
            let (Some(l), Some(t), Some(rr), Some(b)) = (r(0), r(1), r(2), r(3)) else {
                continue;
            };
            let was = [l, t, rr, b];
            if attach & 0x0F == 1 || !PLACED.contains(&kind) || was == [0.0; 4] {
                rects.push((was, was));
                continue;
            }
            let now = if kind == 0 {
                // A text keeps its size; its start point moves.
                let turn = self
                    .graph
                    .payload(GRec::AnnBlock1(wi, layer, i))
                    .and_then(|b1| i16_at(b1, ROTATION))
                    .map_or(0, |v| {
                        (f64::from(v) / 10.0)
                            .rem_euclid(360.0)
                            .mul_add(1.0 / 90.0, 0.0)
                            .round() as i64
                            % 4
                    });
                let (ax, ay) = match turn {
                    1 => (l, b),
                    2 => (rr, b),
                    3 => (rr, t),
                    _ => (l, t),
                };
                let (dx, dy) = (moved(ax, ox, nx) - ax, moved(ay, oy, ny) - ay);
                [l + dx, t + dy, rr + dx, b + dy]
            } else {
                [
                    moved(l, ox, nx),
                    moved(t, oy, ny),
                    moved(rr, ox, nx),
                    moved(b, oy, ny),
                ]
            };
            rects.push((was, now));
            if now != was {
                if !now.iter().all(|v| (-32000.0..=32000.0).contains(v)) {
                    return Err(refuse(
                        "an object of the layer would leave the page's range",
                    ));
                }
                self.check_frame(loc)?;
                let mut h = h.to_vec();
                for (j, v) in now.iter().enumerate() {
                    put(
                        &mut h,
                        ANN_RECT + 2 * j,
                        &(*v as i16).to_le_bytes(),
                        "rectangle",
                    )?;
                }
                self.patch(graph, loc, h);
            }
        }
        let loc = GRec::Layer(wi, layer);
        self.check_frame(loc)?;
        let mut h = self
            .graph
            .payload(loc)
            .ok_or_else(|| refuse("the layer header is missing"))?
            .to_vec();
        for (j, v) in new.iter().enumerate() {
            put(
                &mut h,
                LAYER_FRAME + 2 * j,
                &(*v as i16).to_le_bytes(),
                "frame",
            )?;
        }
        self.patch(graph, loc, h);
        follow(self.layer_mut(graph, layer), old, new, &rects, k);
        Ok(())
    }
}

/// The model's fractions after the frame and the records' rectangles moved: what the reader
/// makes of them.
fn follow(l: &mut Layer, old: [f64; 4], new: [f64; 4], rects: &[([f64; 4], [f64; 4])], k: f64) {
    l.frame = Rect {
        x: new[0] * k,
        y: new[1] * k,
        width: (new[2] - new[0]) * k,
        height: (new[3] - new[1]) * k,
    };
    let (ow, oh, nw, nh) = (
        old[2] - old[0],
        old[3] - old[1],
        new[2] - new[0],
        new[3] - new[1],
    );
    let units = |x: f64, y: f64| ((x * ow + old[0]).round(), (y * oh + old[1]).round());
    let frac = |x: f64, y: f64| ((x - new[0]) / nw, (y - new[1]) / nh);
    for t in l.texts.iter_mut().chain(l.legend.iter_mut()) {
        let (ax, ay) = units(t.x, t.y);
        // The record whose corner this start point is.
        let turn = (t.rotation.rem_euclid(360.0) / 90.0).round() as i64 % 4;
        let corner = |r: &[f64; 4]| match turn {
            1 => (r[0], r[3]),
            2 => (r[2], r[3]),
            3 => (r[2], r[1]),
            _ => (r[0], r[1]),
        };
        let (x, y) = rects
            .iter()
            .find(|(was, _)| corner(was) == (ax, ay))
            .map_or((ax, ay), |(_, now)| corner(now));
        (t.x, t.y) = frac(x, y);
    }
    // A box given by two corners: the record that has exactly these.
    let boxed = |from: (f64, f64), to: (f64, f64)| {
        let ((x0, y0), (x1, y1)) = (units(from.0, from.1), units(to.0, to.1));
        rects
            .iter()
            .find(|(was, _)| *was == [x0, y0, x1, y1])
            .map(|(_, now)| (frac(now[0], now[1]), frac(now[2], now[3])))
    };
    for s in &mut l.shapes {
        if matches!(
            s.kind,
            exodus_model::ShapeKind::Rectangle | exodus_model::ShapeKind::Ellipse
        ) && let Some((a, b)) = boxed(s.from, s.to)
        {
            (s.from, s.to) = (a, b);
        }
    }
    for p in &mut l.pictures {
        if let Some((a, b)) = boxed(p.from, p.to) {
            (p.from, p.to) = (a, b);
        }
    }
    if let Some(c) = &mut l.color_scale
        && let Some((a, b)) = boxed((c.x, c.y), (c.x + c.width, c.y + c.height))
    {
        (c.x, c.y, c.width, c.height) = (a.0, a.1, b.0 - a.0, b.1 - a.1);
    }
}
