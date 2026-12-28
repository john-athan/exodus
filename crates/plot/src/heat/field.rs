//! The values of a heatmap made in Exodus on their grid: a matrix sheet as it is, or X, Y, Z
//! columns, taken as a grid when they form one and interpolated when they do not.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hasher};
use std::rc::Rc;

use exodus_model::{self as m, is_missing};

use super::delaunay;
use crate::DataSource;

/// Values on a grid of positions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Field {
    /// Where the columns and the rows stand.
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    /// `y.len() * x.len()` values, row by row; [`m::MISSING`] where there is none.
    pub values: Vec<f64>,
    /// How the grid came about, when the data did not simply form it, in words.
    pub notes: Vec<String>,
}

impl Field {
    pub fn at(&self, column: usize, row: usize) -> f64 {
        self.values[row * self.x.len() + column]
    }
}

/// The default columns and rows of an interpolated grid.
pub const DEFAULT_SIDE: usize = 100;
/// The most columns or rows of an interpolated grid.
pub const MAX_SIDE: usize = 2000;
/// The most cells a grid read from X, Y, Z columns holds.
const MAX_CELLS: usize = 4_000_000;

fn evenly((a, b): (f64, f64), n: usize) -> Vec<f64> {
    let d = if n > 1 { (b - a) / (n - 1) as f64 } else { 1.0 };
    (0..n).map(|i| a + i as f64 * d).collect()
}

fn usable(v: f64) -> bool {
    v.is_finite() && !is_missing(v)
}

fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The grid of the points `(x, y, z)`, rows with all three numbers. With `size` the grid is
/// interpolated; without it the points are taken as they are when at least half of every x
/// with every y is there.
pub fn from_xyz(
    x: &[f64],
    y: &[f64],
    z: &[f64],
    size: Option<(usize, usize)>,
) -> Result<Field, String> {
    let n = x.len().min(y.len()).min(z.len());
    let points: Vec<(f64, f64, f64)> = (0..n)
        .filter(|&i| usable(x[i]) && usable(y[i]) && usable(z[i]))
        .map(|i| (x[i], y[i], z[i]))
        .collect();
    let distinct = |pick: fn(&(f64, f64, f64)) -> f64| {
        let mut v: Vec<f64> = points.iter().map(pick).collect();
        v.sort_unstable_by(f64::total_cmp);
        v.dedup();
        v
    };
    let (xs, ys) = (distinct(|p| p.0), distinct(|p| p.1));
    if xs.len() < 2 || ys.len() < 2 {
        return Err("a grid needs two different x and two different y values".into());
    }
    // The points once each; a later point at the same place is left out.
    let mut order: Vec<usize> = (0..points.len()).collect();
    order.sort_by(|&a, &b| {
        let (p, q) = (points[a], points[b]);
        p.0.total_cmp(&q.0)
            .then(p.1.total_cmp(&q.1))
            .then(a.cmp(&b))
    });
    order.dedup_by(|a, b| points[*a].0 == points[*b].0 && points[*a].1 == points[*b].1);
    let doubled = points.len() - order.len();
    let mut notes = Vec::new();
    if doubled > 0 {
        notes.push(format!(
            "{} where another stands already: the first at each place is drawn",
            counted(doubled, "point", "points")
        ));
    }
    let cells = xs.len().checked_mul(ys.len()).filter(|&c| c <= MAX_CELLS);
    if let (None, Some(cells)) = (size, cells)
        && order.len() >= cells.div_ceil(2)
    {
        let mut values = vec![m::MISSING; cells];
        let find = |v: &[f64], a: f64| v.partition_point(|&b| b < a);
        for &i in &order {
            let p = points[i];
            values[find(&ys, p.1) * xs.len() + find(&xs, p.0)] = p.2;
        }
        let missing = cells - order.len();
        if missing > 0 {
            notes.push(format!(
                "{} of the {} x {} grid without a point: left empty",
                counted(missing, "cell", "cells"),
                xs.len(),
                ys.len()
            ));
        }
        return Ok(Field {
            x: xs,
            y: ys,
            values,
            notes,
        });
    }
    let (nx, ny) = size.unwrap_or((DEFAULT_SIDE, DEFAULT_SIDE));
    if !(2..=MAX_SIDE).contains(&nx) || !(2..=MAX_SIDE).contains(&ny) {
        return Err(format!("a grid has 2 to {MAX_SIDE} columns and rows"));
    }
    let (x0, x1) = (xs[0], xs[xs.len() - 1]);
    let (y0, y1) = (ys[0], ys[ys.len() - 1]);
    let values = interpolate(&points, &order, (x0, x1), (y0, y1), (nx, ny))?;
    notes.insert(
        0,
        format!(
            "Gridded {nx} x {ny} by linear interpolation in a Delaunay triangulation, \
             no value outside the hull of the points"
        ),
    );
    Ok(Field {
        x: evenly((x0, x1), nx),
        y: evenly((y0, y1), ny),
        values,
        notes,
    })
}

/// Linear interpolation inside the triangles of the points, x and y each scaled to its range.
fn interpolate(
    points: &[(f64, f64, f64)],
    order: &[usize],
    (x0, x1): (f64, f64),
    (y0, y1): (f64, f64),
    (nx, ny): (usize, usize),
) -> Result<Vec<f64>, String> {
    let side = delaunay::SIDE as f64;
    let unit = |p: &(f64, f64, f64)| ((p.0 - x0) / (x1 - x0), (p.1 - y0) / (y1 - y0));
    let mut at: Vec<((i64, i64), f64)> = order
        .iter()
        .map(|&i| {
            let (u, v) = unit(&points[i]);
            (
                ((u * side).round() as i64, (v * side).round() as i64),
                points[i].2,
            )
        })
        .collect();
    at.sort_unstable_by_key(|a| a.0);
    at.dedup_by_key(|a| a.0);
    let places: Vec<(i64, i64)> = at.iter().map(|a| a.0).collect();
    let triangles = delaunay::triangulate(&places);
    if triangles.is_empty() {
        return Err("the points lie on one line: nothing to interpolate between".into());
    }
    let mut out = vec![m::MISSING; nx * ny];
    let (sx, sy) = ((nx - 1) as f64 / side, (ny - 1) as f64 / side);
    // A node on an edge counts as inside.
    const EDGE: f64 = 1e-7;
    for t in triangles.as_chunks::<3>().0 {
        let [a, b, c] = [t[0], t[1], t[2]].map(|i| {
            let ((u, v), z) = at[i];
            (u as f64 * sx, v as f64 * sy, z)
        });
        let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
        if area <= 0.0 {
            continue;
        }
        let range = |p: f64, q: f64, r: f64, n: usize| {
            let lo = (p.min(q).min(r) - EDGE).ceil().max(0.0) as usize;
            let hi = (p.max(q).max(r) + EDGE).floor().min((n - 1) as f64) as usize;
            lo..=hi
        };
        for j in range(a.1, b.1, c.1, ny) {
            for i in range(a.0, b.0, c.0, nx) {
                let (px, py) = (i as f64, j as f64);
                let w = |p: (f64, f64, f64), q: (f64, f64, f64)| {
                    ((q.0 - p.0) * (py - p.1) - (q.1 - p.1) * (px - p.0)) / area
                };
                let (wa, wb, wc) = (w(b, c), w(c, a), w(a, b));
                if wa >= -EDGE && wb >= -EDGE && wc >= -EDGE {
                    out[j * nx + i] = (wa * a.2 + wb * b.2 + wc * c.2) / (wa + wb + wc);
                }
            }
        }
    }
    Ok(out)
}

/// What a computed grid was computed from, by hash.
type Key = (u64, Option<(usize, usize)>);

thread_local! {
    /// Grids computed from columns, kept so that panning does not triangulate again.
    static CACHE: RefCell<HashMap<Key, Rc<Field>>> = RefCell::default();
}

fn cached_xyz(
    x: &[f64],
    y: &[f64],
    z: &[f64],
    size: Option<(usize, usize)>,
) -> Result<Rc<Field>, String> {
    let mut h = DefaultHasher::new();
    for v in [x, y, z] {
        h.write_usize(v.len());
        v.iter().for_each(|v| h.write_u64(v.to_bits()));
    }
    let key = (h.finish(), size);
    if let Some(f) = CACHE.with_borrow(|c| c.get(&key).cloned()) {
        return Ok(f);
    }
    let field = Rc::new(from_xyz(x, y, z, size)?);
    CACHE.with_borrow_mut(|c| {
        if c.len() >= 8 {
            c.clear();
        }
        c.insert(key, field.clone());
    });
    Ok(field)
}

/// The grid of a plot made in Exodus ([`m::Plot::heat`]).
pub fn field(data: &dyn DataSource, plot: &m::Plot) -> Result<Rc<Field>, String> {
    let heat = plot.heat.as_ref().ok_or("not made as a heatmap")?;
    let Some(xyz) = &heat.xyz else {
        let s = data
            .matrix(&plot.y)
            .ok_or_else(|| format!("the matrix {} is gone", plot.y.book))?;
        if s.values.len() != s.rows * s.columns || s.values.is_empty() {
            return Err("the matrix holds no values".into());
        }
        return Ok(Rc::new(Field {
            x: evenly(s.x, s.columns),
            y: evenly(s.y, s.rows),
            values: s.values.clone(),
            notes: Vec::new(),
        }));
    };
    let column = |c: &m::ColumnRef| {
        data.values(c)
            .ok_or_else(|| format!("column {} is gone", c.column))
    };
    let x = column(plot.x.as_ref().ok_or("the plot names no x column")?)?;
    let (y, z) = (column(&xyz.y)?, column(&plot.y)?);
    cached_xyz(&x, &y, &z, xyz.size)
}
