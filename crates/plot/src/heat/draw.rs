//! A heatmap made in Exodus, and any map too fine for one path per cell, drawn on the page.

use std::collections::HashMap;
use std::sync::Arc;

use exodus_model::{self as m, is_missing};
use exodus_scene::{Item, PathCommand, Point, Rect};

use super::contour;
use super::field::Field;

/// Above this many cells a map is drawn as a picture rather than as paths.
pub(crate) const MAX_PATH_CELLS: usize = 40_000;
/// The longest side of such a picture in pixels.
const MAX_PIXELS: f64 = 1600.0;

/// The band of a value in `map`: 0 below, `1..=n` the bands, `n + 1` above; `None` for none.
pub(crate) fn band(map: &m::ColorMap, v: f64) -> Option<usize> {
    if is_missing(v) || !v.is_finite() {
        return None;
    }
    let (first, last) = (*map.levels.first()?, *map.levels.last()?);
    let n = map.fills.len();
    Some(if v < first {
        0
    } else if v > last {
        n + 1
    } else {
        map.levels.partition_point(|&l| l <= v).clamp(1, n)
    })
}

pub(crate) fn band_fill(map: &m::ColorMap, b: usize) -> Option<m::Rgba> {
    let n = map.fills.len();
    match b {
        0 => map.below,
        b if b == n + 1 => map.above,
        b => map.fills.get(b - 1).copied().flatten(),
    }
}

/// Page positions of one axis, in the order they stand on the page, each with its index.
struct Along(Vec<(f64, f64, usize)>);

impl Along {
    /// Spans `(from, to)` on the page.
    fn new(spans: impl Iterator<Item = Option<(f64, f64)>>) -> Along {
        let mut v: Vec<(f64, f64, usize)> = spans
            .enumerate()
            .filter_map(|(i, s)| s.map(|(a, b)| (a.min(b), a.max(b), i)))
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        Along(v)
    }

    fn ends(&self) -> Option<(f64, f64)> {
        let first = self.0.first()?.0;
        let last = self.0.iter().map(|s| s.1).fold(first, f64::max);
        (last > first).then_some((first, last))
    }

    /// The span holding `p`.
    fn find(&self, p: f64) -> Option<&(f64, f64, usize)> {
        let k = self.0.partition_point(|s| s.0 <= p);
        self.0[..k].last().filter(|s| p <= s.1)
    }
}

/// A picture over `x` by `y` whose pixel colours `color` gives from the page position.
fn picture(
    items: &mut Vec<Item>,
    (x0, x1): (f64, f64),
    (y0, y1): (f64, f64),
    color: impl Fn(f64, f64) -> Option<m::Rgba>,
) {
    let side = |a: f64, b: f64| (2.0 * (b - a)).round().clamp(1.0, MAX_PIXELS) as u32;
    let (w, h) = (side(x0, x1), side(y0, y1));
    let mut rgba = vec![0u8; 4 * w as usize * h as usize];
    let (dx, dy) = ((x1 - x0) / f64::from(w), (y1 - y0) / f64::from(h));
    for (j, row) in rgba.chunks_exact_mut(4 * w as usize).enumerate() {
        let py = y0 + (j as f64 + 0.5) * dy;
        for (i, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if let Some(c) = color(x0 + (i as f64 + 0.5) * dx, py) {
                pixel.copy_from_slice(&[c.0, c.1, c.2, c.3]);
            }
        }
    }
    items.push(Item::Image {
        rect: Rect {
            x: x0,
            y: y0,
            width: x1 - x0,
            height: y1 - y0,
        },
        width: w,
        height: h,
        rgba: Arc::new(rgba),
    });
}

/// Cells as a picture: `columns` and `rows` are where each stands in data units, `place` gives
/// the page position of a data point.
pub(crate) fn cells_picture(
    items: &mut Vec<Item>,
    place: &dyn Fn(f64, f64) -> Option<Point>,
    columns: &[(f64, f64)],
    rows: &[(f64, f64)],
    values: &[f64],
    map: &m::ColorMap,
) {
    let (Some(&(ax, _)), Some(&(ay, _))) = (columns.first(), rows.first()) else {
        return;
    };
    let across = Along::new(
        columns
            .iter()
            .map(|&(a, b)| Some((place(a, ay)?.x, place(b, ay)?.x))),
    );
    let down = Along::new(
        rows.iter()
            .map(|&(a, b)| Some((place(ax, a)?.y, place(ax, b)?.y))),
    );
    let (Some(xs), Some(ys)) = (across.ends(), down.ends()) else {
        return;
    };
    let n = columns.len();
    picture(items, xs, ys, |px, py| {
        let v = values[down.find(py)?.2 * n + across.find(px)?.2];
        band_fill(map, band(map, v)?)
    });
}

/// The filled bands of a field between its nodes.
fn filled(
    items: &mut Vec<Item>,
    place: &dyn Fn(f64, f64) -> Option<Point>,
    f: &Field,
    map: &m::ColorMap,
) {
    let (nx, ny) = (f.x.len(), f.y.len());
    if (nx - 1) * (ny - 1) > MAX_PATH_CELLS {
        // The spans between neighbouring nodes, whose ends say which node stands where.
        let xs: Vec<Option<f64>> = f.x.iter().map(|&x| place(x, f.y[0]).map(|p| p.x)).collect();
        let ys: Vec<Option<f64>> = f.y.iter().map(|&y| place(f.x[0], y).map(|p| p.y)).collect();
        let along = |p: &[Option<f64>]| Along::new(p.windows(2).map(|w| w[0].zip(w[1])));
        let (across, down) = (along(&xs), along(&ys));
        let (Some(ex), Some(ey)) = (across.ends(), down.ends()) else {
            return;
        };
        let part = |p: &[Option<f64>], i: usize, at: f64| match (p[i], p[i + 1]) {
            (Some(a), Some(b)) if a != b => ((at - a) / (b - a)).clamp(0.0, 1.0),
            _ => 0.0,
        };
        picture(items, ex, ey, |px, py| {
            let (c, r) = (across.find(px)?.2, down.find(py)?.2);
            let v = contour::corners(f, c, r)?;
            let (s, t) = (part(&xs, c, px), part(&ys, r, py));
            let low = v[0] + s * (v[1] - v[0]);
            let high = v[3] + s * (v[2] - v[3]);
            band_fill(map, band(map, low + t * (high - low))?)
        });
        return;
    }
    // One path per band: the outline of everything at or above its lower level, painted over
    // the bands below, so no ground shows between two bands and no seam runs inside one.
    let n = map.fills.len();
    let (cx, cy) = (nx - 1, ny - 1);
    // Each cell's values and the highest band it lies in wholly.
    let cells: Vec<Option<([f64; 4], usize, usize)>> = (0..cx * cy)
        .map(|i| {
            let v = contour::corners(f, i % cx, i / cx)?;
            let lo = v.iter().copied().fold(f64::INFINITY, f64::min);
            let hi = v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            Some((v, band(map, lo)?, band(map, hi)?))
        })
        .collect();
    for b in 0..n + 2 {
        let Some(colour) = band_fill(map, b) else {
            continue;
        };
        let mut edges = Edges::default();
        let whole = |c: usize, r: usize| cells[r * cx + c].is_some_and(|(_, lo, _)| b <= lo);
        for r in 0..cy {
            for c in 0..cx {
                let Some((v, lo, hi)) = cells[r * cx + c] else {
                    continue;
                };
                if b <= lo {
                    // Only the sides no other whole cell shares; those would cancel anyway.
                    let (x0, x1, y0, y1) = (f.x[c], f.x[c + 1], f.y[r], f.y[r + 1]);
                    if r == 0 || !whole(c, r - 1) {
                        edges.add((x0, y0), (x1, y0));
                    }
                    if c + 1 == cx || !whole(c + 1, r) {
                        edges.add((x1, y0), (x1, y1));
                    }
                    if r + 1 == cy || !whole(c, r + 1) {
                        edges.add((x1, y1), (x0, y1));
                    }
                    if c == 0 || !whole(c - 1, r) {
                        edges.add((x0, y1), (x0, y0));
                    }
                } else if b <= hi && b > 0 {
                    for polygon in contour::above(f, c, r, v, map.levels[b - 1]) {
                        for (k, &from) in polygon.iter().enumerate() {
                            edges.add(from, polygon[(k + 1) % polygon.len()]);
                        }
                    }
                }
            }
        }
        let commands = edges.path(place);
        if !commands.is_empty() {
            items.push(Item::Path {
                commands,
                stroke: None,
                fill: Some(crate::layout::color(colour)),
            });
        }
    }
}

type Spot = (u64, u64);
type Edge = ((f64, f64), (f64, f64));

/// Directed edges of polygons that all turn the same way. An edge met in both directions lies
/// inside their union and drops out; what stays runs round it, its holes the other way.
#[derive(Default)]
pub(crate) struct Edges {
    list: Vec<Option<Edge>>,
    at: HashMap<(Spot, Spot), Vec<usize>>,
}

impl Edges {
    pub(crate) fn add(&mut self, from: (f64, f64), to: (f64, f64)) {
        let spot = |p: (f64, f64)| (p.0.to_bits(), p.1.to_bits());
        let (a, b) = (spot(from), spot(to));
        if a == b {
            return;
        }
        if let Some(i) = self.at.get_mut(&(b, a)).and_then(Vec::pop) {
            self.list[i] = None;
            return;
        }
        self.at.entry((a, b)).or_default().push(self.list.len());
        self.list.push(Some((from, to)));
    }

    /// The loops as a path, its points where `place` puts them.
    pub(crate) fn path(self, place: impl Fn(f64, f64) -> Option<Point>) -> Vec<PathCommand> {
        let mut commands = Vec::new();
        for ring in self.rings() {
            let placed: Vec<Point> = ring.iter().filter_map(|&(x, y)| place(x, y)).collect();
            if placed.len() == ring.len() && placed.len() > 2 {
                commands.push(PathCommand::MoveTo(placed[0]));
                commands.extend(placed[1..].iter().map(|&p| PathCommand::LineTo(p)));
                commands.push(PathCommand::Close);
            }
        }
        commands
    }

    /// The closed loops of the edges left, without the points a straight run passes.
    fn rings(self) -> Vec<Vec<(f64, f64)>> {
        let spot = |p: (f64, f64)| (p.0.to_bits(), p.1.to_bits());
        let edges: Vec<Edge> = self.list.into_iter().flatten().collect();
        let mut from: HashMap<Spot, Vec<usize>> = HashMap::new();
        for (i, e) in edges.iter().enumerate().rev() {
            from.entry(spot(e.0)).or_default().push(i);
        }
        let mut used = vec![false; edges.len()];
        let mut out = Vec::new();
        for first in 0..edges.len() {
            let mut ring = Vec::new();
            let mut next = Some(first);
            while let Some(i) = next.filter(|&i| !used[i]) {
                used[i] = true;
                ring.push(edges[i].0);
                next = from.get_mut(&spot(edges[i].1)).and_then(|v| {
                    while v.last().is_some_and(|&j| used[j]) {
                        v.pop();
                    }
                    v.pop()
                });
            }
            let n = ring.len();
            let kept: Vec<(f64, f64)> = (0..n)
                .filter(|&k| {
                    let (a, p, b) = (ring[(k + n - 1) % n], ring[k], ring[(k + 1) % n]);
                    !((a.0 == p.0 && p.0 == b.0) || (a.1 == p.1 && p.1 == b.1))
                })
                .map(|k| ring[k])
                .collect();
            if kept.len() > 2 {
                out.push(kept);
            }
        }
        out
    }
}

/// A line of a level with the text that names it.
pub(crate) struct LevelLine {
    pub points: Vec<Point>,
    pub level: f64,
}

/// Draws the filled bands and the contour lines of a heatmap made in Exodus; returns the
/// longest line of each level for its label, and warnings.
pub(crate) fn contours(
    items: &mut Vec<Item>,
    place: &dyn Fn(f64, f64) -> Option<Point>,
    f: &Field,
    map: &m::ColorMap,
    draw: m::HeatDraw,
) -> (Vec<LevelLine>, Option<String>) {
    let mut longest = Vec::new();
    if f.x.len() < 2 || f.y.len() < 2 || map.levels.len() < 2 {
        return (
            longest,
            Some("contours need two columns and two rows".into()),
        );
    }
    if draw != m::HeatDraw::Lines {
        filled(items, place, f, map);
    }
    if draw == m::HeatDraw::Filled {
        return (longest, None);
    }
    let mut left_out = 0;
    for (i, &level) in map.levels.iter().enumerate() {
        let Some(lines) = contour::lines(f, level) else {
            left_out += 1;
            continue;
        };
        let mut commands = Vec::new();
        let mut best: (f64, Vec<Point>) = (0.0, Vec::new());
        for line in &lines {
            let points: Vec<Point> = line.iter().filter_map(|&(x, y)| place(x, y)).collect();
            if points.len() < 2 {
                continue;
            }
            commands.push(PathCommand::MoveTo(points[0]));
            commands.extend(points[1..].iter().map(|&p| PathCommand::LineTo(p)));
            let length: f64 = points
                .windows(2)
                .map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y))
                .sum();
            if length > best.0 {
                best = (length, points);
            }
        }
        if commands.is_empty() {
            continue;
        }
        let stored = map.lines.as_ref().and_then(|l| l.strokes.get(i));
        let ink = if let Some(&(c, width)) = stored {
            (crate::layout::color(c), width)
        } else if draw == m::HeatDraw::Lines {
            let b = (i + 1).min(map.fills.len());
            let c = band_fill(map, b).unwrap_or(m::Rgba(0, 0, 0, 255));
            (crate::layout::color(c), 1.25)
        } else {
            (exodus_scene::Color::BLACK, 0.6)
        };
        if ink.1 > 0.0 {
            items.push(Item::Path {
                commands,
                stroke: Some(crate::layout::stroke(ink.0, ink.1)),
                fill: None,
            });
        }
        // A label needs room along its line.
        let labelled = map
            .lines
            .as_ref()
            .is_none_or(|l| l.labelled.get(i) == Some(&true));
        if best.0 > 60.0 && labelled {
            longest.push(LevelLine {
                points: best.1,
                level,
            });
        }
    }
    let note = (left_out > 0)
        .then(|| format!("{left_out} contour levels are too ragged to trace and are left out"));
    (longest, note)
}

/// The point the share `at` of the way along a line.
fn along_line(points: &[Point], at: f64) -> Point {
    let step = |w: &[Point]| (w[1].x - w[0].x).hypot(w[1].y - w[0].y);
    let mut left: f64 = points.windows(2).map(step).sum::<f64>() * at;
    for w in points.windows(2) {
        let d = step(w);
        if d >= left && d > 0.0 {
            let t = left / d;
            return Point {
                x: w[0].x + t * (w[1].x - w[0].x),
                y: w[0].y + t * (w[1].y - w[0].y),
            };
        }
        left -= d;
    }
    points[0]
}

/// The room a label keeps from the frame and from its neighbours, in points.
const FROM_FRAME: f64 = 3.0;
const BETWEEN: f64 = 1.0;

/// Where the label of each line stands, `sizes` wide and high: at the first of several places
/// along its line that lies inside `frame` (x, y, width, height) and clear of the labels placed
/// before it, longest line first; `None` where there is no such place.
pub(crate) fn place_labels(
    lines: &[LevelLine],
    sizes: &[(f64, f64)],
    (x, y, w, h): (f64, f64, f64, f64),
) -> Vec<Option<Point>> {
    let length = |l: &LevelLine| -> f64 {
        let step = |s: &[Point]| (s[1].x - s[0].x).hypot(s[1].y - s[0].y);
        l.points.windows(2).map(step).sum()
    };
    let mut order: Vec<usize> = (0..lines.len()).collect();
    order.sort_by(|&a, &b| length(&lines[b]).total_cmp(&length(&lines[a])));
    let mut out = vec![None; lines.len()];
    let mut taken: Vec<(Point, f64, f64)> = Vec::new();
    for i in order {
        let (lw, lh) = sizes[i];
        let free = |p: &Point| {
            p.x - lw / 2.0 >= x + FROM_FRAME
                && p.x + lw / 2.0 <= x + w - FROM_FRAME
                && p.y - lh / 2.0 >= y + FROM_FRAME
                && p.y + lh / 2.0 <= y + h - FROM_FRAME
                && taken.iter().all(|&(q, qw, qh)| {
                    (p.x - q.x).abs() >= (lw + qw) / 2.0 + BETWEEN
                        || (p.y - q.y).abs() >= (lh + qh) / 2.0 + BETWEEN
                })
        };
        out[i] = [0.5, 0.35, 0.65, 0.2, 0.8, 0.1, 0.9, 0.42, 0.58, 0.28, 0.72]
            .into_iter()
            .map(|at| along_line(&lines[i].points, at))
            .find(free);
        if let Some(p) = out[i] {
            taken.push((p, lw, lh));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_stay_inside_the_frame_and_off_each_other() {
        // Forty lines 2 points apart along the top edge, and one outside every free place.
        let line = |y: f64| LevelLine {
            points: vec![Point { x: 0.0, y }, Point { x: 300.0, y }],
            level: y,
        };
        let lines: Vec<LevelLine> = (0..40).map(|k| line(f64::from(k) * 2.0)).collect();
        let sizes = vec![(34.0, 14.0); lines.len()];
        let spots = place_labels(&lines, &sizes, (0.0, 0.0, 300.0, 200.0));
        let placed: Vec<Point> = spots.iter().flatten().copied().collect();
        assert!(
            placed.len() > 10 && placed.len() < lines.len(),
            "{}",
            placed.len()
        );
        for (i, p) in placed.iter().enumerate() {
            assert!(
                p.x >= 17.0 && p.x <= 283.0 && p.y >= 7.0 && p.y <= 193.0,
                "{p:?}"
            );
            for q in &placed[..i] {
                assert!(
                    (p.x - q.x).abs() >= 34.0 || (p.y - q.y).abs() >= 14.0,
                    "{p:?} {q:?}"
                );
            }
        }
    }
}
