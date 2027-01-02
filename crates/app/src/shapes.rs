//! Drawn objects and layer frames on a graph page: where they lie, picking, dragging by the
//! object or a handle, drawing a new one (keys L, A, R, O) and snapping to other edges.

use crate::figure::Placement;
use crate::objects::{Objects, Which};
use crate::selection::Selection;
use crate::view::Viewer;
use exodus_model::{Anchor, ArrowHead, Graph, Layer, Rect, Rgba, Scale, Shape, ShapeKind, Window};
use exodus_scene::Point;

/// How close, in screen points, a press must be to a handle or a line, and an edge to another
/// to snap to it.
pub const REACH: f64 = 6.0;
const SNAP: f64 = 5.0;

/// What the next drag on the page draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Line,
    Arrow,
    Rectangle,
    Ellipse,
}

impl Tool {
    pub fn name(self) -> &'static str {
        match self {
            Tool::Line => "line",
            Tool::Arrow => "arrow",
            Tool::Rectangle => "rectangle",
            Tool::Ellipse => "ellipse",
        }
    }

    pub fn of_key(k: &str) -> Option<Tool> {
        Some(match k {
            "l" => Tool::Line,
            "a" => Tool::Arrow,
            "r" => Tool::Rectangle,
            "o" => Tool::Ellipse,
            _ => return None,
        })
    }

    fn line(self) -> bool {
        matches!(self, Tool::Line | Tool::Arrow)
    }

    fn shape(self, at: (f64, f64)) -> Shape {
        Shape {
            kind: match self {
                Tool::Line | Tool::Arrow => ShapeKind::Line,
                Tool::Rectangle => ShapeKind::Rectangle,
                Tool::Ellipse => ShapeKind::Ellipse,
            },
            anchor: Anchor::Frame,
            from: at,
            to: at,
            color: Some(Rgba(0, 0, 0, 255)),
            width: 1.0,
            end: if self == Tool::Arrow {
                ArrowHead::Filled {
                    width: 7.0,
                    length: 10.0,
                }
            } else {
                ArrowHead::None
            },
            ..Shape::default()
        }
    }
}

/// What of an object a drag takes: all of it, or one handle. A line's handles are its two
/// ends; a box's and a frame's are its four corners, from the top-left one clockwise.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Handle {
    #[default]
    Move,
    At(usize),
}

fn scaled(v: f64, scale: Scale) -> Option<f64> {
    match scale {
        Scale::Linear => Some(v),
        Scale::Log10 | Scale::Ln | Scale::Log2 => (v > 0.0).then(|| v.ln()),
        Scale::Reciprocal => (v != 0.0).then_some(1.0 / v),
        Scale::Probability => None,
    }
}

fn unscaled(v: f64, scale: Scale) -> f64 {
    match scale {
        Scale::Log10 | Scale::Ln | Scale::Log2 => v.exp(),
        Scale::Reciprocal => 1.0 / v,
        Scale::Linear | Scale::Probability => v,
    }
}

/// The place of a shape's coordinates on the page, in points. `None` for coordinates on an
/// axis whose places are not computed here (a probability scale, a break).
pub fn to_page(g: &Graph, l: &Layer, anchor: Anchor, v: (f64, f64)) -> Option<Point> {
    let f = l.frame;
    Some(match anchor {
        Anchor::Page => Point {
            x: v.0 * g.width,
            y: v.1 * g.height,
        },
        Anchor::Frame => Point {
            x: f.x + v.0 * f.width,
            y: f.y + v.1 * f.height,
        },
        Anchor::Data => {
            if l.exchanged || !l.x.breaks.is_empty() || !l.y.breaks.is_empty() {
                return None;
            }
            let along = |v: f64, a: &exodus_model::Axis| {
                if v.is_infinite() {
                    return Some(if v > 0.0 { 1.0 } else { 0.0 });
                }
                let (v, p, q) = (
                    scaled(v, a.scale)?,
                    scaled(a.from, a.scale)?,
                    scaled(a.to, a.scale)?,
                );
                (p != q).then_some((v - p) / (q - p))
            };
            Point {
                x: f.x + along(v.0, &l.x)? * f.width,
                y: f.y + f.height - along(v.1, &l.y)? * f.height,
            }
        }
    })
}

/// The inverse of [`to_page`].
fn from_page(g: &Graph, l: &Layer, anchor: Anchor, p: Point) -> Option<(f64, f64)> {
    let f = l.frame;
    Some(match anchor {
        Anchor::Page => (p.x / g.width, p.y / g.height),
        Anchor::Frame => ((p.x - f.x) / f.width, (p.y - f.y) / f.height),
        Anchor::Data if l.exchanged => return None,
        Anchor::Data => {
            let back = |t: f64, a: &exodus_model::Axis| {
                let (p, q) = (scaled(a.from, a.scale)?, scaled(a.to, a.scale)?);
                Some(unscaled(p + t * (q - p), a.scale))
            };
            (
                back((p.x - f.x) / f.width, &l.x)?,
                back((f.y + f.height - p.y) / f.height, &l.y)?,
            )
        }
    })
}

/// The two points of a shape on the page: a line's ends, a box's corners.
pub fn ends(g: &Graph, l: &Layer, s: &Shape) -> Option<(Point, Point)> {
    Some((
        to_page(g, l, s.anchor, s.from)?,
        to_page(g, l, s.anchor, s.to)?,
    ))
}

pub fn around(a: Point, b: Point) -> Rect {
    Rect {
        x: a.x.min(b.x),
        y: a.y.min(b.y),
        width: (a.x - b.x).abs(),
        height: (a.y - b.y).abs(),
    }
}

/// The page rectangle of drawn object `i` or of a layer's frame.
pub fn page_box(g: &Graph, layer: usize, w: Which) -> Option<Rect> {
    let l = g.layers.get(layer)?;
    match w {
        Which::Frame => Some(l.frame),
        Which::Shape(i) => {
            let (a, b) = ends(g, l, l.shapes.get(i)?)?;
            Some(around(a, b))
        }
        _ => None,
    }
}

fn corners(r: Rect) -> [Point; 4] {
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.width, r.y + r.height);
    [(x0, y0), (x1, y0), (x1, y1), (x0, y1)].map(|(x, y)| Point { x, y })
}

/// The handles of an object, on the page.
pub fn handles(g: &Graph, layer: usize, w: Which) -> Vec<Point> {
    let Some(l) = g.layers.get(layer) else {
        return Vec::new();
    };
    match w {
        Which::Frame => corners(l.frame).to_vec(),
        Which::Shape(i) => match l.shapes.get(i) {
            Some(s) if s.kind == ShapeKind::Line => {
                ends(g, l, s).map_or_else(Vec::new, |(a, b)| vec![a, b])
            }
            Some(s) if s.kind != ShapeKind::Polygon => {
                ends(g, l, s).map_or_else(Vec::new, |(a, b)| corners(around(a, b)).to_vec())
            }
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

fn segment_distance(p: Point, a: Point, b: Point) -> f64 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len = dx * dx + dy * dy;
    let t = if len > 0.0 {
        (((p.x - a.x) * dx + (p.y - a.y) * dy) / len).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p.x - a.x - t * dx).hypot(p.y - a.y - t * dy)
}

/// The topmost drawn object within `reach` page points of `q`: a line near its stroke, a box
/// or ellipse near its outline, or anywhere inside a filled one.
pub fn shape_at(g: &Graph, q: Point, reach: f64) -> Option<(usize, usize)> {
    for (li, l) in g.layers.iter().enumerate().rev() {
        for (i, s) in l.shapes.iter().enumerate().rev() {
            if s.kind == ShapeKind::Polygon {
                continue;
            }
            let Some((a, b)) = ends(g, l, s) else {
                continue;
            };
            let near = reach + s.width / 2.0;
            let hit = match s.kind {
                ShapeKind::Line => segment_distance(q, a, b) <= near,
                ShapeKind::Ellipse => {
                    let r = around(a, b);
                    let (rx, ry) = ((r.width / 2.0).max(0.1), (r.height / 2.0).max(0.1));
                    let d = ((q.x - r.x - rx) / rx).hypot((q.y - r.y - ry) / ry);
                    let edge = near / rx.min(ry);
                    (d - 1.0).abs() <= edge || s.fill.is_some() && d < 1.0
                }
                _ => {
                    let r = around(a, b);
                    let inside = |d: f64| {
                        q.x >= r.x - d
                            && q.x <= r.x + r.width + d
                            && q.y >= r.y - d
                            && q.y <= r.y + r.height + d
                    };
                    inside(near) && (s.fill.is_some() || !inside(-near))
                }
            };
            if hit {
                return Some((li, i));
            }
        }
    }
    None
}

/// A line's direction turned to the nearest eighth of a turn, a box made square.
fn constrained(from: Point, to: Point, line: bool) -> Point {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    if line {
        let step = std::f64::consts::FRAC_PI_4;
        let a = (dy.atan2(dx) / step).round() * step;
        let r = dx.hypot(dy);
        Point {
            x: from.x + r * a.cos(),
            y: from.y + r * a.sin(),
        }
    } else {
        let d = dx.abs().max(dy.abs());
        Point {
            x: from.x + d.copysign(dx),
            y: from.y + d.copysign(dy),
        }
    }
}

/// Where a place given as a fraction of a frame side goes when that side is resized by the
/// factor `old / new`: inside it keeps the fraction, outside it keeps its distance from the
/// edge. The file writer moves a layer's objects the same way.
fn keep(v: f64, old: f64, new: f64) -> f64 {
    if v < 0.0 {
        v * old / new
    } else if v > 1.0 {
        1.0 + (v - 1.0) * old / new
    } else {
        v
    }
}

/// Puts `frame` on the objects of a layer whose frame was `o.frame`.
pub fn reframe(o: &mut Objects, frame: Rect) {
    let was = o.frame;
    let kx = |v: f64| keep(v, was.width, frame.width);
    let ky = |v: f64| keep(v, was.height, frame.height);
    let both = |p: (f64, f64)| (kx(p.0), ky(p.1));
    for t in o.texts.iter_mut().chain(o.legend.iter_mut()) {
        (t.x, t.y) = (kx(t.x), ky(t.y));
    }
    for s in &mut o.shapes {
        if matches!(s.kind, ShapeKind::Rectangle | ShapeKind::Ellipse) {
            (s.from, s.to) = (both(s.from), both(s.to));
        }
    }
    for p in &mut o.pictures {
        (p.from, p.to) = (both(p.from), both(p.to));
    }
    if let Some(c) = &mut o.color_scale {
        let (a, b) = (both((c.x, c.y)), both((c.x + c.width, c.y + c.height)));
        (c.x, c.y, c.width, c.height) = (a.0, a.1, b.0 - a.0, b.1 - a.1);
    }
    o.frame = frame;
}

/// The shift that brings one of `own` onto one of `targets` within `reach`, and that target.
pub fn snap(own: &[f64], targets: &[f64], reach: f64) -> Option<(f64, f64)> {
    own.iter()
        .flat_map(|&v| targets.iter().map(move |&t| (t - v, t)))
        .filter(|(d, _)| d.abs() <= reach)
        .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()))
}

/// The vertical and horizontal lines an object may snap to: edges and centres of the page, of
/// every layer's frame and of the other drawn objects.
fn guides(g: &Graph, layer: usize, moving: &[Which]) -> (Vec<f64>, Vec<f64>) {
    let mut xs = vec![0.0, g.width / 2.0, g.width];
    let mut ys = vec![0.0, g.height / 2.0, g.height];
    let mut add = |r: Rect| {
        xs.extend([r.x, r.x + r.width / 2.0, r.x + r.width]);
        ys.extend([r.y, r.y + r.height / 2.0, r.y + r.height]);
    };
    for (li, l) in g.layers.iter().enumerate() {
        if !(li == layer && moving.contains(&Which::Frame)) {
            add(l.frame);
        }
        for i in 0..l.shapes.len() {
            if !(li == layer && moving.contains(&Which::Shape(i)))
                && let Some(r) = page_box(g, li, Which::Shape(i))
            {
                add(r);
            }
        }
    }
    (xs, ys)
}

/// One drag of drawn objects, a text or a frame: what was pressed and how it started.
pub struct Drag<'a> {
    pub layer: usize,
    pub which: Which,
    /// Others that move with it.
    pub also: &'a [Which],
    pub handle: Handle,
    /// The layer's objects at the press.
    pub start: &'a Objects,
    /// The box of the dragged object at the press.
    pub boxed: Rect,
}

/// The objects after the pointer moved by `(dx, dy)` page points, and the guide lines it
/// snapped to (a vertical one by its x, a horizontal one by its y). `shift` constrains: a line
/// to eighths of a turn, a box to a square, a move to one direction.
pub fn dragged(
    g: &Graph,
    d: &Drag<'_>,
    (mut dx, mut dy): (f64, f64),
    reach: f64,
    shift: bool,
) -> (Objects, Option<f64>, Option<f64>) {
    let mut now = d.start.clone();
    // The geometry of the layer at the press.
    let mut l = g.layers[d.layer].clone();
    d.start.put(&mut l);
    let mut moving = vec![d.which];
    moving.extend_from_slice(d.also);
    let (xs, ys) = guides(g, d.layer, &moving);
    let (mut gx, mut gy) = (None, None);
    match d.handle {
        Handle::Move => {
            if shift {
                if dx.abs() > dy.abs() {
                    dy = 0.0;
                } else {
                    dx = 0.0;
                }
            }
            let r = d.boxed;
            let own = |a: f64, w: f64| [a, a + w / 2.0, a + w];
            if let Some((by, at)) = snap(&own(r.x + dx, r.width), &xs, reach) {
                (dx, gx) = (dx + by, Some(at));
            }
            if let Some((by, at)) = snap(&own(r.y + dy, r.height), &ys, reach) {
                (dy, gy) = (dy + by, Some(at));
            }
            let f = l.frame;
            for w in moving {
                match w {
                    Which::Frame => reframe(
                        &mut now,
                        Rect {
                            x: f.x + dx,
                            y: f.y + dy,
                            ..f
                        },
                    ),
                    Which::Shape(i) => {
                        let Some(s) = now.shapes.get_mut(i) else {
                            continue;
                        };
                        let Some((a, b)) = ends(g, &l, s) else {
                            continue;
                        };
                        let shifted = |p: Point| {
                            from_page(
                                g,
                                &l,
                                s.anchor,
                                Point {
                                    x: p.x + dx,
                                    y: p.y + dy,
                                },
                            )
                        };
                        if let (Some(a), Some(b)) = (shifted(a), shifted(b)) {
                            (s.from, s.to) = (a, b);
                        }
                    }
                    w => {
                        if let Some(t) = now.label_mut(w) {
                            t.x += dx / f.width;
                            t.y += dy / f.height;
                        }
                    }
                }
            }
        }
        Handle::At(k) => {
            let points: Vec<Point> = match d.which {
                Which::Frame => corners(l.frame).to_vec(),
                Which::Shape(i) => match l.shapes.get(i).and_then(|s| Some((s, ends(g, &l, s)?))) {
                    Some((s, (a, b))) if s.kind == ShapeKind::Line => vec![a, b],
                    Some((_, (a, b))) => corners(around(a, b)).to_vec(),
                    None => return (now, None, None),
                },
                _ => return (now, None, None),
            };
            let Some(&held) = points.get(k) else {
                return (now, None, None);
            };
            let mut p = Point {
                x: held.x + dx,
                y: held.y + dy,
            };
            let line = points.len() == 2;
            // The point that stays: the other end, or the opposite corner.
            let fixed = points[if line { 1 - k } else { (k + 2) % 4 }];
            if shift {
                p = constrained(fixed, p, line);
            } else {
                if let Some((by, at)) = snap(&[p.x], &xs, reach) {
                    (p.x, gx) = (p.x + by, Some(at));
                }
                if let Some((by, at)) = snap(&[p.y], &ys, reach) {
                    (p.y, gy) = (p.y + by, Some(at));
                }
            }
            match d.which {
                Which::Frame => {
                    let r = around(fixed, p);
                    if r.width >= 10.0 && r.height >= 10.0 {
                        reframe(&mut now, r);
                    }
                }
                Which::Shape(i) => {
                    let s = &mut now.shapes[i];
                    let back = |p: Point| from_page(g, &l, s.anchor, p);
                    if line {
                        if let Some(v) = back(p) {
                            if k == 0 {
                                s.from = v;
                            } else {
                                s.to = v;
                            }
                        }
                    } else {
                        let r = around(fixed, p);
                        let c = corners(r);
                        if let (Some(a), Some(b)) = (back(c[0]), back(c[2])) {
                            (s.from, s.to) = (a, b);
                        }
                    }
                }
                _ => {}
            }
        }
    }
    (now, gx, gy)
}

impl Viewer {
    /// Takes up a drawing tool, or says why the graph's file takes no such object.
    pub fn draw_tool(&mut self, tool: Tool) {
        let Some(row) = self.ws.focused().current() else {
            return;
        };
        let Some(Window::Graph(g)) = self.window(row) else {
            return;
        };
        let (id, layers) = (g.id, g.layers.len());
        let mut why = None;
        let any = (0..layers).any(|l| match self.shape_refusal(id, l, tool) {
            None => true,
            Some(e) => {
                why = Some(e);
                false
            }
        });
        if any {
            self.objs.adding = false;
            self.objs.tool = Some(tool);
            self.sel = Selection::None;
            self.flash = Some(format!("Drag on the page to draw the {}", tool.name()));
        } else {
            self.flash = why;
        }
    }

    /// Why the file cannot take a new object of `tool`'s kind on a layer. A graph made here is
    /// kept beside the file and takes any.
    pub(crate) fn shape_refusal(
        &mut self,
        graph: exodus_model::WindowId,
        layer: usize,
        tool: Tool,
    ) -> Option<String> {
        let window = self.project.root.window(graph);
        if let Some(Window::Graph(g)) = window
            && g.layers.get(layer).is_some_and(|l| l.exchanged)
        {
            return Some("Nothing can be drawn on a layer with X and Y exchanged".into());
        }
        let pe = self.save.writer()?;
        pe.original().project.root.window(graph)?;
        pe.can_add_shape(graph, layer, tool.line())
            .err()
            .map(|e| crate::save::edit_message(&e))
    }

    /// The press that starts drawing: the new object is put on the page and its far end
    /// follows the pointer.
    pub fn draw_press(&mut self, pane: crate::split::PaneId, row: usize, q: Point, tool: Tool) {
        let Some(Window::Graph(g)) = self.window(row) else {
            return;
        };
        let inside =
            |f: Rect| q.x >= f.x && q.x <= f.x + f.width && q.y >= f.y && q.y <= f.y + f.height;
        let layer = g.layers.iter().position(|l| inside(l.frame)).unwrap_or(0);
        let (id, Some(l)) = (g.id, g.layers.get(layer)) else {
            return;
        };
        if !(l.frame.width > 0.0 && l.frame.height > 0.0) {
            return;
        }
        let at = (
            (q.x - l.frame.x) / l.frame.width,
            (q.y - l.frame.y) / l.frame.height,
        );
        let start = Objects::of(l);
        if let Some(why) = self.shape_refusal(id, layer, tool) {
            self.flash = Some(why);
            return;
        }
        let which = Which::Shape(start.shapes.len());
        let mut with = start.clone();
        with.shapes.push(tool.shape(at));
        self.set_layer_objects(row, layer, &with);
        self.objs.drag = Some(crate::objects::ObjDrag {
            row,
            layer,
            which,
            grab: q,
            start: with,
            moved: false,
            from_entry: false,
            handle: Handle::At(if tool.line() { 1 } else { 2 }),
            drawn: Some(start),
        });
        self.drag = crate::view::Drag::Object { pane, graph: row };
    }

    /// The handle of the selected object under page point `q`.
    pub fn shape_handle_at(
        &self,
        row: usize,
        q: Point,
        reach: f64,
    ) -> Option<(usize, Which, usize)> {
        let Selection::Object {
            graph,
            layer,
            which,
        } = self.sel
        else {
            return None;
        };
        if graph != row {
            return None;
        }
        let Some(Window::Graph(g)) = self.window(row) else {
            return None;
        };
        handles(g, layer, which)
            .iter()
            .position(|p| (p.x - q.x).hypot(p.y - q.y) <= reach)
            .map(|k| (layer, which, k))
    }

    /// The handles and rings of the selected drawn objects and frame, and the guide lines of a
    /// drag.
    pub fn draw_shape_selection(
        &self,
        p: &mut crate::paint::Painter<'_>,
        pl: &Placement,
        row: usize,
        accent: exodus_scene::Color,
    ) {
        let Some(Window::Graph(g)) = self.window(row) else {
            return;
        };
        let line = crate::paint::stroke(accent, 1.0);
        if self.objs.drag.as_ref().is_some_and(|d| d.row == row) {
            let (gx, gy) = self.objs.guides;
            if let Some(x) = gx {
                let at = |y| pl.to_screen(Point { x, y });
                p.line(at(0.0), at(g.height), line.clone());
            }
            if let Some(y) = gy {
                let at = |x| pl.to_screen(Point { x, y });
                p.line(at(0.0), at(g.width), line.clone());
            }
        }
        let Selection::Object {
            graph,
            layer,
            which,
        } = self.sel
        else {
            return;
        };
        if graph != row || !matches!(which, Which::Shape(_) | Which::Frame) {
            return;
        }
        let mut all = vec![which];
        all.extend(self.also_selected());
        for w in all {
            if w == Which::Frame
                && let Some(r) = page_box(g, layer, w)
            {
                let a = pl.to_screen(Point { x: r.x, y: r.y });
                let r = exodus_scene::Rect {
                    x: a.x,
                    y: a.y,
                    width: r.width * pl.scale,
                    height: r.height * pl.scale,
                };
                p.round(r, 0.0, None, Some(accent));
            }
            for h in handles(g, layer, w) {
                let at = pl.to_screen(h);
                let r = exodus_scene::Rect {
                    x: at.x - 3.5,
                    y: at.y - 3.5,
                    width: 7.0,
                    height: 7.0,
                };
                p.round(r, 1.5, Some(p.th.field), Some(accent));
            }
        }
    }

    /// Page points that are `REACH` screen points at placement `pl`.
    pub fn reach(pl: &Placement) -> (f64, f64) {
        (REACH / pl.scale, SNAP / pl.scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph() -> Graph {
        let mut l = Layer {
            frame: Rect {
                x: 100.0,
                y: 50.0,
                width: 200.0,
                height: 100.0,
            },
            ..Layer::default()
        };
        (l.x.from, l.x.to, l.y.from, l.y.to) = (0.0, 10.0, 1.0, 1000.0);
        l.y.scale = Scale::Log10;
        Graph {
            width: 400.0,
            height: 300.0,
            layers: vec![l],
            ..Graph::default()
        }
    }

    #[test]
    fn data_places_round_trip_through_a_log_axis() {
        let g = graph();
        let p = to_page(&g, &g.layers[0], Anchor::Data, (5.0, 10.0)).expect("placed");
        assert!((p.x - 200.0).abs() < 1e-9 && (p.y - (150.0 - 100.0 / 3.0)).abs() < 1e-9);
        let v = from_page(&g, &g.layers[0], Anchor::Data, p).expect("back");
        assert!((v.0 - 5.0).abs() < 1e-9 && (v.1 - 10.0).abs() < 1e-9);
    }

    #[test]
    fn shift_makes_a_line_straight_and_a_box_square() {
        let o = Point { x: 0.0, y: 0.0 };
        let l = constrained(o, Point { x: 10.0, y: 1.0 }, true);
        assert!(l.y.abs() < 1e-9 && l.x > 10.0);
        let b = constrained(o, Point { x: 10.0, y: -3.0 }, false);
        assert_eq!((b.x, b.y), (10.0, -10.0));
    }

    #[test]
    fn an_edge_snaps_to_the_nearest_target() {
        assert_eq!(snap(&[10.0, 20.0], &[22.0, 40.0], 3.0), Some((2.0, 22.0)));
        assert_eq!(snap(&[10.0], &[22.0], 3.0), None);
    }

    #[test]
    fn a_resized_frame_keeps_what_is_outside_at_its_distance() {
        // 10 % left of a frame 200 wide is 20 pt; still 20 pt left of one 100 wide.
        assert_eq!(keep(-0.1, 200.0, 100.0), -0.2);
        assert_eq!(keep(1.1, 200.0, 100.0), 1.2000000000000002);
        assert_eq!(keep(0.5, 200.0, 100.0), 0.5);
    }
}
