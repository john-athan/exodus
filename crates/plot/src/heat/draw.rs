//! A heatmap made in Exodus, and any map too fine for one path per cell, drawn on the page.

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
    // One path per band, each holding everything at or above its lower level and painted over
    // the bands below, so no ground shows between two bands.
    let n = map.fills.len();
    let mut paths: Vec<Vec<PathCommand>> = vec![Vec::new(); n + 2];
    let put = |path: &mut Vec<PathCommand>, points: &[(f64, f64)]| {
        let placed: Vec<Point> = points.iter().filter_map(|&(x, y)| place(x, y)).collect();
        if placed.len() == points.len() && placed.len() > 2 {
            path.push(PathCommand::MoveTo(placed[0]));
            path.extend(placed[1..].iter().map(|&p| PathCommand::LineTo(p)));
            path.push(PathCommand::Close);
        }
    };
    let level = |b: usize| map.levels[b - 1];
    for r in 0..ny - 1 {
        // Runs of whole cells per band, so a flat stretch is one rectangle.
        let mut run: Vec<Option<usize>> = vec![None; n + 2];
        for c in 0..nx {
            let cell = (c + 1 < nx).then(|| contour::corners(f, c, r)).flatten();
            let (lo, hi) = cell.map_or((0, 0), |v| {
                let lo = v.iter().copied().fold(f64::INFINITY, f64::min);
                let hi = v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                (band(map, lo).unwrap_or(0), band(map, hi).unwrap_or(0))
            });
            for b in 0..n + 2 {
                let whole = cell.is_some() && (b == 0 || b <= lo);
                match (whole, run[b]) {
                    (true, None) => run[b] = Some(c),
                    (false, Some(from)) => {
                        let (x0, x1, y0, y1) = (f.x[from], f.x[c], f.y[r], f.y[r + 1]);
                        put(&mut paths[b], &[(x0, y0), (x1, y0), (x1, y1), (x0, y1)]);
                        run[b] = None;
                    }
                    _ => {}
                }
            }
            if let Some(v) = cell {
                let first = (lo + 1).max(1);
                for (b, path) in paths.iter_mut().enumerate().take(hi + 1).skip(first) {
                    for polygon in contour::above(f, c, r, v, level(b)) {
                        put(path, &polygon);
                    }
                }
            }
        }
    }
    // Where nothing fills below the first level the bottom path stays unpainted.
    for (b, commands) in paths.into_iter().enumerate() {
        if let (false, Some(c)) = (commands.is_empty(), band_fill(map, b)) {
            items.push(Item::Path {
                commands,
                // A hair of the same colour closes the seams between the rows.
                stroke: (c.3 == 255).then(|| crate::layout::stroke(crate::layout::color(c), 0.3)),
                fill: Some(crate::layout::color(c)),
            });
        }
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
        let ink = if draw == m::HeatDraw::Lines {
            let b = (i + 1).min(map.fills.len());
            let c = band_fill(map, b).unwrap_or(m::Rgba(0, 0, 0, 255));
            (crate::layout::color(c), 1.25)
        } else {
            (exodus_scene::Color::BLACK, 0.6)
        };
        items.push(Item::Path {
            commands,
            stroke: Some(crate::layout::stroke(ink.0, ink.1)),
            fill: None,
        });
        // A label needs room along its line.
        if best.0 > 60.0 {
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

/// The point half way along a line.
pub(crate) fn middle(points: &[Point]) -> Point {
    let step = |w: &[Point]| (w[1].x - w[0].x).hypot(w[1].y - w[0].y);
    let mut left: f64 = points.windows(2).map(step).sum::<f64>() / 2.0;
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
