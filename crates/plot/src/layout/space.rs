//! A 3D layer as flat vectors: the box, its grids, axes and surfaces projected to the page
//! and drawn from the far side to the near one, so screen, SVG and PDF are the same lines.
//! The projection is Origin's, measured on its thumbnails (`docs/format/graph3d.md`).

use super::{Ctx, Frame, color, line, pt, runs_width, stroke};
use crate::error::PlotError;
use crate::richtext::{self, Style};
use exodus_model as m;
use exodus_scene::{Color, FontFamily, HAlign, Item, PathCommand, Point, VAlign};

/// One over the distance of the eye from the middle of the box, in box edges.
const PERSPECTIVE: f64 = 0.22;
/// Box edge on the page per point of layer frame height, at viewport height 1.
const SIZE: f64 = 0.5745;
/// More grid cells than this are thinned, and the graph says so.
const MAX_CELLS: usize = 10_000;
/// More grid places than this are refused.
const MAX_GRID: usize = 4_000_000;
/// At most this many grid lines and tick labels on an axis.
const MAX_TICKS: usize = 100;
/// Width of that line in points: half of it is one pixel at 144 dpi.
const SEAM: f64 = 0.75;
const GRID: Color = Color {
    r: 225,
    g: 225,
    b: 225,
    a: 255,
};
const EDGE: Color = Color {
    r: 110,
    g: 110,
    b: 110,
    a: 255,
};

/// A point in the box, each coordinate from -0.5 to 0.5.
type V3 = [f64; 3];

struct Camera {
    eye: V3,
    right: V3,
    up: V3,
    roll: (f64, f64),
    centre: Point,
    scale: f64,
    /// The z edge of the box against the x and y edges.
    height: f64,
}

impl Camera {
    fn new(v: &m::View3d, frame: &Frame) -> Self {
        let (a, e) = (v.azimuth.to_radians(), v.elevation.to_radians());
        // Positive turns the picture clockwise, as the previews show (roll 358.97 and 0.59).
        let r = -v.roll.to_radians();
        Camera {
            eye: [a.cos() * e.cos(), a.sin() * e.cos(), e.sin()],
            right: [-a.sin(), a.cos(), 0.0],
            up: [-a.cos() * e.sin(), -a.sin() * e.sin(), e.cos()],
            roll: (r.cos(), r.sin()),
            centre: pt(
                frame.x + v.center.0 * frame.w,
                frame.y + (1.0 - v.center.1) * frame.h,
            ),
            scale: SIZE * frame.h * v.zoom / v.viewport,
            height: v.height,
        }
    }

    fn project(&self, p: V3) -> Point {
        // A shorter or taller z edge stands on the same floor.
        let p = [p[0], p[1], (p[2] + 0.5) * self.height - 0.5];
        let dot = |a: V3| a[0] * p[0] + a[1] * p[1] + a[2] * p[2];
        let (u, v) = (dot(self.right), dot(self.up));
        let (c, s) = self.roll;
        let (u, v) = (u * c - v * s, u * s + v * c);
        // The box lies well inside the eye's distance, so this never nears zero.
        let k = self.scale / (1.0 - dot(self.eye) * PERSPECTIVE);
        pt(self.centre.x + u * k, self.centre.y - v * k)
    }

    /// Where the eye stands, in box coordinates.
    fn position(&self) -> V3 {
        self.eye.map(|c| c / PERSPECTIVE)
    }
}

/// Values along one box edge: `from` at -0.5, `to` at 0.5.
#[derive(Clone, Copy)]
struct Span {
    from: f64,
    to: f64,
}

impl Span {
    fn at(&self, v: f64) -> f64 {
        (v - self.from) / (self.to - self.from) - 0.5
    }
}

/// Gridded z values: `z[i * y.len() + j]` at `x[i]`, `y[j]`; NaN is a hole.
struct Grid {
    x: Vec<f64>,
    y: Vec<f64>,
    z: Vec<f64>,
}

fn grid(x: &[f64], y: &[f64], z: &[f64]) -> Result<Grid, &'static str> {
    let good = |v: f64| v.is_finite() && !m::is_missing(v);
    let rows: Vec<(f64, f64, f64)> = x
        .iter()
        .zip(y)
        .zip(z)
        .filter(|((x, y), _)| good(**x) && good(**y))
        .map(|((x, y), z)| (*x, *y, if good(*z) { *z } else { f64::NAN }))
        .collect();
    let axis = |of: fn(&(f64, f64, f64)) -> f64| {
        let mut v: Vec<f64> = rows.iter().map(of).collect();
        v.sort_by(f64::total_cmp);
        v.dedup();
        v
    };
    let (gx, gy) = (axis(|r| r.0), axis(|r| r.1));
    let places = gx.len().saturating_mul(gy.len());
    if gx.len() < 2 || gy.len() < 2 || places > MAX_GRID || places > rows.len().saturating_mul(2) {
        return Err("its points do not form a grid of x and y values");
    }
    let mut gz = vec![f64::NAN; places];
    let mut seen = vec![false; places];
    for (x, y, z) in rows {
        let i = gx.partition_point(|v| *v < x);
        let j = gy.partition_point(|v| *v < y);
        let at = i * gy.len() + j;
        if std::mem::replace(&mut seen[at], true) {
            return Err("two of its points have the same x and y");
        }
        gz[at] = z;
    }
    Ok(Grid {
        x: gx,
        y: gy,
        z: gz,
    })
}

/// The indices of `n` values taken every `step`, always with the last one.
fn every(n: usize, step: usize) -> Vec<usize> {
    let mut v: Vec<usize> = (0..n).step_by(step).collect();
    if v.last() != Some(&(n - 1)) {
        v.push(n - 1);
    }
    v
}

/// The part of the polygon where `keep(p) >= 0` (`keep` is linear in `p`).
fn clip(poly: &[V3], keep: impl Fn(V3) -> f64) -> Vec<V3> {
    let mut out = Vec::with_capacity(poly.len() + 1);
    for (i, &a) in poly.iter().enumerate() {
        let b = poly[(i + 1) % poly.len()];
        let (da, db) = (keep(a), keep(b));
        if da >= 0.0 {
            out.push(a);
        }
        if (da >= 0.0) != (db >= 0.0) {
            let t = da / (da - db);
            out.push([0, 1, 2].map(|k| a[k] + t * (b[k] - a[k])));
        }
    }
    out
}

/// Cuts a surface where it goes under the floor of the box. Over the top it is not cut: Origin
/// draws `Graph4` of the Yang file (z to 48.8, axis to 40) with its whole tip.
fn above_floor(poly: &[V3], z: Span) -> Vec<V3> {
    let up = (z.to - z.from).signum();
    clip(poly, |p| (p[2] - z.from) * up)
}

/// The coloured bands of a map with their value ranges.
fn bands(map: &m::ColorMap) -> Vec<(f64, f64, m::Rgba)> {
    let mut out = Vec::new();
    let first = map.levels.first().copied().unwrap_or(f64::NAN);
    let last = map.levels.last().copied().unwrap_or(f64::NAN);
    if let Some(c) = map.below {
        out.push((f64::NEG_INFINITY, first, c));
    }
    for (w, fill) in map.levels.windows(2).zip(&map.fills) {
        if let Some(c) = fill {
            out.push((w[0], w[1], *c));
        }
    }
    if let Some(c) = map.above {
        out.push((last, f64::INFINITY, c));
    }
    out
}

impl Ctx<'_> {
    fn space_path(&mut self, cam: &Camera, points: &[V3], col: Color, width: f64) {
        self.items.push(Item::Path {
            commands: line(cam.project(points[0]), cam.project(points[1])).to_vec(),
            stroke: Some(stroke(col, width)),
            fill: None,
        });
    }

    fn surface(
        &mut self,
        cam: &Camera,
        spans: [Span; 3],
        s: &m::Surface,
    ) -> Result<Option<usize>, PlotError> {
        let (x, y, z) = (self.fetch(&s.x)?, self.fetch(&s.y)?, self.fetch(&s.z)?);
        let g = match grid(&x, &y, &z) {
            Ok(g) => g,
            Err(why) => {
                self.warn("3D surface", format!("{why}; not drawn"));
                return Ok(None);
            }
        };
        let cells = (g.x.len() - 1) * (g.y.len() - 1);
        let mut step = 1;
        while cells.div_ceil(step * step) > MAX_CELLS {
            step += 1;
        }
        let (xi, yi) = (every(g.x.len(), step), every(g.y.len(), step));
        // Far cells first: along x and along y, by the distance from the eye. For a height
        // field this order hides correctly.
        let eye = cam.position();
        let order = |at: &[usize], v: &[f64], span: Span, eye: f64| {
            let mut o: Vec<(f64, usize)> = at
                .windows(2)
                .enumerate()
                .map(|(k, w)| {
                    let mid = (span.at(v[w[0]]) + span.at(v[w[1]])) / 2.0;
                    ((mid - eye).abs(), k)
                })
                .collect();
            o.sort_by(|a, b| b.0.total_cmp(&a.0));
            o
        };
        let xs = order(&xi, &g.x, spans[0], eye[0]);
        let ys = order(&yi, &g.y, spans[1], eye[1]);
        let bands = bands(&s.map);
        let zspan = spans[2];
        // Vertices carry the value as their third number until they are placed.
        let vertex = |i: usize, j: usize| {
            let v = g.z[i * g.y.len() + j];
            [spans[0].at(g.x[i]), spans[1].at(g.y[j]), v]
        };
        let near = |p: &V3| (0..3).map(|k| (p[k] - eye[k]).powi(2)).sum::<f64>();
        for &(_, a) in &xs {
            for &(_, b) in &ys {
                let q = [
                    vertex(xi[a], yi[b]),
                    vertex(xi[a + 1], yi[b]),
                    vertex(xi[a + 1], yi[b + 1]),
                    vertex(xi[a], yi[b + 1]),
                ];
                let mut tris = [[q[0], q[1], q[2]], [q[0], q[2], q[3]]];
                let depth = |t: &[V3; 3]| {
                    let c = [0, 1, 2].map(|k| {
                        let v = (t[0][k] + t[1][k] + t[2][k]) / 3.0;
                        if k == 2 { zspan.at(v) } else { v }
                    });
                    near(&c)
                };
                if !s.floor && depth(&tris[0]) < depth(&tris[1]) {
                    tris.swap(0, 1);
                }
                for t in tris {
                    if t.iter().any(|p| p[2].is_nan()) {
                        continue;
                    }
                    let mut poly = t.to_vec();
                    for k in 0..2 {
                        poly = clip(&poly, |p| p[k] + 0.5);
                        poly = clip(&poly, |p| 0.5 - p[k]);
                    }
                    if !s.floor {
                        poly = above_floor(&poly, zspan);
                    }
                    let range = poly
                        .iter()
                        .fold((f64::INFINITY, f64::NEG_INFINITY), |r, p| {
                            (r.0.min(p[2]), r.1.max(p[2]))
                        });
                    for &(lo, hi, c) in &bands {
                        if hi < range.0 || lo > range.1 || (hi == range.0 && range.0 < range.1) {
                            continue;
                        }
                        let part = clip(&clip(&poly, |p| p[2] - lo), |p| hi - p[2]);
                        if part.len() < 3 {
                            continue;
                        }
                        let mut commands = Vec::with_capacity(part.len() + 1);
                        for (k, p) in part.iter().enumerate() {
                            let z = if s.floor { -0.5 } else { zspan.at(p[2]) };
                            let at = cam.project([p[0], p[1], z]);
                            commands.push(if k == 0 {
                                PathCommand::MoveTo(at)
                            } else {
                                PathCommand::LineTo(at)
                            });
                        }
                        commands.push(PathCommand::Close);
                        // The line in the face's own colour lays it over its neighbours, so no
                        // light seam shows between them.
                        self.items.push(Item::Path {
                            commands,
                            stroke: Some(stroke(color(c), SEAM)),
                            fill: Some(color(c)),
                        });
                        if range.0 == range.1 {
                            break;
                        }
                    }
                }
            }
        }
        Ok((step > 1).then_some(step))
    }

    /// The title of an axis with `%(?X)`, `%(?Y)` or `%(?Z)` replaced by the column's name.
    fn space_title(&self, space: &m::Space, text: &str) -> String {
        let Some(s) = space.surfaces.first() else {
            return text.to_string();
        };
        let mut out = text.to_string();
        for (tag, column) in [("%(?X)", &s.x), ("%(?Y)", &s.y), ("%(?Z)", &s.z)] {
            if !out.contains(tag) {
                continue;
            }
            // Without units, as the corpus's one 3D graph with automatic titles shows.
            let name = self
                .data
                .label(column)
                .unwrap_or_else(|| column.column.clone());
            out = out.replace(tag, &name);
        }
        out
    }

    /// Ticks, tick labels and the title of one axis along the box edge `from..to`, written
    /// toward `out`.
    #[allow(clippy::too_many_arguments)]
    fn space_axis(
        &mut self,
        cam: &Camera,
        space: &m::Space,
        k: usize,
        side: usize,
        edge: [V3; 2],
        out: (f64, f64),
        ticks: &[crate::ticks::Tick],
        span: Span,
    ) {
        let axis = &space.axes[k];
        let title_size = if axis.title_size[side] > 0.0 {
            axis.title_size[side]
        } else {
            22.0
        };
        // The size of the tick labels is not read.
        let size = title_size * 0.7;
        let (a, b) = (cam.project(edge[0]), cam.project(edge[1]));
        self.items.push(Item::Path {
            commands: line(a, b).to_vec(),
            stroke: Some(stroke(Color::BLACK, 1.0)),
            fill: None,
        });
        // The normal of the edge on the page that points away from the figure.
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len = dx.hypot(dy).max(1e-9);
        let (mut nx, mut ny) = (-dy / len, dx / len);
        if nx * out.0 + ny * out.1 < 0.0 {
            (nx, ny) = (-nx, -ny);
        }
        let h = if nx < -0.35 {
            HAlign::Right
        } else if nx > 0.35 {
            HAlign::Left
        } else {
            HAlign::Center
        };
        let v = if ny < -0.6 {
            VAlign::Bottom
        } else if ny > 0.6 {
            VAlign::Top
        } else {
            VAlign::Middle
        };
        let style = Style::new(size, FontFamily::Sans, Color::BLACK);
        let tick = size * 0.3;
        let mut widest: f64 = size;
        for t in ticks {
            let mut p = edge[0];
            p[k] = span.at(t.value);
            let at = cam.project(p);
            let end = pt(at.x + nx * tick, at.y + ny * tick);
            self.items.push(Item::Path {
                commands: line(at, end).to_vec(),
                stroke: Some(stroke(Color::BLACK, 0.75)),
                fill: None,
            });
            let runs = t.label.to_runs(size, style.color);
            let w = runs_width(self.metrics, &runs);
            widest = widest.max(w * nx.abs() + size * ny.abs());
            self.items.push(Item::Text {
                at: pt(end.x + nx * 2.0, end.y + ny * 2.0),
                runs,
                h,
                v,
                rotation: 0.0,
            });
        }
        let title = self.space_title(space, &axis.titles[side]);
        if title.trim().is_empty() {
            return;
        }
        let style = Style::new(title_size, FontFamily::Sans, Color::BLACK);
        let parsed = richtext::parse(&title, &style);
        for w in parsed.warnings {
            self.warn("3D axis title", w);
        }
        let away = tick + widest + title_size * 0.8;
        let mut angle = (-dy).atan2(dx).to_degrees();
        if angle > 90.0 {
            angle -= 180.0;
        } else if angle <= -90.0 {
            angle += 180.0;
        }
        self.items.push(Item::Text {
            at: pt((a.x + b.x) / 2.0 + nx * away, (a.y + b.y) / 2.0 + ny * away),
            runs: parsed.runs,
            h: HAlign::Center,
            v: VAlign::Middle,
            rotation: angle,
        });
    }

    pub(super) fn space(
        &mut self,
        layer: &m::Layer,
        space: &m::Space,
        frame: &Frame,
    ) -> Result<(), PlotError> {
        let cam = Camera::new(&space.view, frame);
        let spans = [&layer.x, &layer.y, &space.z].map(|a| Span {
            from: a.from,
            to: a.to,
        });
        for s in spans {
            if !(s.from.is_finite() && s.to.is_finite()) || s.from == s.to {
                return Err(PlotError::InvalidRange {
                    from: s.from,
                    to: s.to,
                });
            }
        }
        let mut majors = Vec::new();
        for a in [&layer.x, &layer.y, &space.z] {
            // A step that would give more ticks than a page can hold is chosen anew.
            let step = a
                .major_step
                .filter(|s| (a.to - a.from).abs() / s <= MAX_TICKS as f64);
            majors.push(crate::ticks::ticks(m::Scale::Linear, a.from, a.to, step, 0, 5)?.majors);
        }
        let eye = cam.position();
        let side = |v: f64| if v >= 0.0 { 0.5 } else { -0.5 };
        let (nx, ny) = (side(eye[0]), side(eye[1]));
        let walls = space.axes[2].shown.contains(&true);
        // Grid lines on the floor, and on the two far walls of a box with a z axis.
        let floor = -0.5;
        for t in &majors[0] {
            let x = spans[0].at(t.value);
            self.space_path(&cam, &[[x, -0.5, floor], [x, 0.5, floor]], GRID, 0.5);
            if walls {
                self.space_path(&cam, &[[x, -ny, -0.5], [x, -ny, 0.5]], GRID, 0.5);
            }
        }
        for t in &majors[1] {
            let y = spans[1].at(t.value);
            self.space_path(&cam, &[[-0.5, y, floor], [0.5, y, floor]], GRID, 0.5);
            if walls {
                self.space_path(&cam, &[[-nx, y, -0.5], [-nx, y, 0.5]], GRID, 0.5);
            }
        }
        if walls {
            for t in &majors[2] {
                let z = spans[2].at(t.value);
                self.space_path(&cam, &[[-nx, -0.5, z], [-nx, 0.5, z]], GRID, 0.5);
                self.space_path(&cam, &[[-0.5, -ny, z], [0.5, -ny, z]], GRID, 0.5);
            }
        }
        for s in [-0.5, 0.5] {
            self.space_path(&cam, &[[-0.5, s, -0.5], [0.5, s, -0.5]], EDGE, 0.75);
            self.space_path(&cam, &[[s, -0.5, -0.5], [s, 0.5, -0.5]], EDGE, 0.75);
        }
        if walls {
            for (x, y) in [(-nx, -ny), (nx, -ny), (-nx, ny)] {
                self.space_path(&cam, &[[x, y, -0.5], [x, y, 0.5]], EDGE, 0.75);
            }
            self.space_path(&cam, &[[-nx, -0.5, 0.5], [-nx, 0.5, 0.5]], EDGE, 0.75);
            self.space_path(&cam, &[[-0.5, -ny, 0.5], [0.5, -ny, 0.5]], EDGE, 0.75);
        }
        let mut thinned = None;
        for floor in [true, false] {
            for s in space.surfaces.iter().filter(|s| s.floor == floor) {
                thinned = self.surface(&cam, spans, s)?.or(thinned);
            }
        }
        let middle = cam.project([0.0, 0.0, 0.0]);
        let outward = |edge: [V3; 2]| {
            let (a, b) = (cam.project(edge[0]), cam.project(edge[1]));
            ((a.x + b.x) / 2.0 - middle.x, (a.y + b.y) / 2.0 - middle.y)
        };
        // x and y are written along the near floor edge, else along the far one.
        for (k, near) in [(0, ny), (1, nx)] {
            let shown = space.axes[k].shown;
            let Some(which) = shown.iter().position(|&s| s) else {
                continue;
            };
            let at = if which == 0 { near } else { -near };
            let edge = if k == 0 {
                [[-0.5, at, -0.5], [0.5, at, -0.5]]
            } else {
                [[at, -0.5, -0.5], [at, 0.5, -0.5]]
            };
            let out = outward(edge);
            self.space_axis(&cam, space, k, which, edge, out, &majors[k], spans[k]);
        }
        if let Some(which) = space.axes[2].shown.iter().position(|&s| s) {
            // The z axis stands on the leftmost corner.
            let left = [(-0.5, -0.5), (-0.5, 0.5), (0.5, -0.5), (0.5, 0.5)]
                .into_iter()
                .min_by(|a, b| {
                    let x = |c: &(f64, f64)| cam.project([c.0, c.1, 0.0]).x;
                    x(a).total_cmp(&x(b))
                })
                .unwrap_or((-0.5, -0.5));
            let edge = [[left.0, left.1, -0.5], [left.0, left.1, 0.5]];
            self.space_axis(
                &cam,
                space,
                2,
                which,
                edge,
                (-1.0, 0.0),
                &majors[2],
                spans[2],
            );
        }
        if let Some(step) = thinned {
            let style = Style::new(9.0, FontFamily::Sans, Color::BLACK);
            self.items.push(Item::Text {
                at: pt(frame.x, frame.y + frame.h),
                runs: richtext::plain(
                    &format!("Surface thinned: every {step}th row and column of the data."),
                    &style,
                ),
                h: HAlign::Left,
                v: VAlign::Bottom,
                rotation: 0.0,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_make_a_grid_in_any_order() {
        let g = grid(
            &[1.0, 0.0, 1.0, 0.0],
            &[5.0, 5.0, 4.0, 4.0],
            &[3.0, 2.0, 1.0, m::MISSING],
        )
        .unwrap();
        assert_eq!((g.x, g.y), (vec![0.0, 1.0], vec![4.0, 5.0]));
        assert!(g.z[0].is_nan());
        assert_eq!(&g.z[1..], [2.0, 1.0, 3.0]);
    }

    #[test]
    fn scattered_points_and_repeats_are_no_grid() {
        let d = [0.0, 1.0, 2.0, 3.0];
        assert!(grid(&d, &d, &d).is_err());
        assert!(grid(&[0.0, 0.0, 1.0, 1.0], &[0.0, 0.0, 0.0, 1.0], &d).is_err());
        assert!(grid(&[], &[], &[]).is_err());
    }

    #[test]
    fn thinning_keeps_the_last_row() {
        assert_eq!(every(6, 2), [0, 2, 4, 5]);
        assert_eq!(every(5, 2), [0, 2, 4]);
    }

    #[test]
    fn a_polygon_is_cut_at_the_box_face() {
        let tri = [[0.0, 0.0, 0.0], [1.0, 0.0, 1.0], [0.0, 1.0, 0.0]];
        let cut = clip(&tri, |p| 0.5 - p[0]);
        assert_eq!(cut.len(), 4);
        assert!(cut.iter().all(|p| p[0] <= 0.5));
        assert!(cut.contains(&[0.5, 0.0, 0.5]));
        assert!(clip(&tri, |p| p[2] - 2.0).is_empty());
    }

    #[test]
    fn a_tip_over_the_top_of_the_z_axis_is_drawn_whole() {
        let z = Span {
            from: 1.0,
            to: 40.0,
        };
        let tip = [[0.0, 0.0, 30.0], [0.1, 0.0, 48.8], [0.2, 0.0, 30.0]];
        assert_eq!(above_floor(&tip, z), tip);
        let foot = [[0.0, 0.0, 0.0], [0.1, 0.0, 2.0], [0.2, 0.0, 2.0]];
        assert!(above_floor(&foot, z).iter().all(|p| p[2] >= 1.0));
        // An axis running downward has its floor at the larger value.
        let down = Span {
            from: 40.0,
            to: 1.0,
        };
        assert!(above_floor(&tip, down).iter().all(|p| p[2] <= 40.0));
    }

    #[test]
    fn the_box_stands_as_the_preview_shows() {
        // The view of `22932706__fig.7.opju`, on a layer frame of 100 by 100.
        let view = m::View3d {
            azimuth: 310.0,
            elevation: 15.8,
            roll: 0.0,
            zoom: 1.0,
            center: (0.5, 0.5),
            viewport: 0.822,
            height: 1.0,
        };
        let frame = Frame {
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 100.0,
        };
        let cam = Camera::new(&view, &frame);
        let middle = cam.project([0.0, 0.0, 0.0]);
        assert!((middle.x - 50.0).abs() < 1e-9 && (middle.y - 50.0).abs() < 1e-9);
        // Up is up, and the near bottom corner is below the far one.
        assert!(cam.project([0.0, 0.0, 0.5]).y < middle.y);
        assert!(cam.project([0.5, -0.5, -0.5]).y > cam.project([-0.5, 0.5, -0.5]).y);
    }
}
