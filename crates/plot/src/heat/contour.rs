//! Contour lines of a grid by marching squares: crossings lie on grid edges by linear
//! interpolation, and a saddle is decided by the mean of its four corners.

use std::collections::HashMap;

use exodus_model::is_missing;

use super::field::Field;

/// The most segments traced for one level; a level with more is left out.
const MAX_SEGMENTS: usize = 150_000;

/// The corners of the cell whose first node is `(c, r)`, round it: `(c, r)`, `(c + 1, r)`,
/// `(c + 1, r + 1)`, `(c, r + 1)`. `None` when one of them has no value.
pub(crate) fn corners(f: &Field, c: usize, r: usize) -> Option<[f64; 4]> {
    let v = [
        f.at(c, r),
        f.at(c + 1, r),
        f.at(c + 1, r + 1),
        f.at(c, r + 1),
    ];
    v.iter()
        .all(|v| v.is_finite() && !is_missing(*v))
        .then_some(v)
}

fn corner_at(f: &Field, c: usize, r: usize, k: usize) -> (f64, f64) {
    (
        f.x[c + usize::from(k == 1 || k == 2)],
        f.y[r + usize::from(k >= 2)],
    )
}

/// Where `level` crosses the cell's side `k` (from corner `k` to the next).
fn crossing(f: &Field, c: usize, r: usize, v: [f64; 4], k: usize, level: f64) -> (f64, f64) {
    let (i, j) = (k, (k + 1) % 4);
    // Always from the lower to the higher node, so both cells of a side find one point.
    let (i, j) = if k < 2 { (i, j) } else { (j, i) };
    let t = (level - v[i]) / (v[j] - v[i]);
    let (a, b) = (corner_at(f, c, r, i), corner_at(f, c, r, j));
    // A crossing on a node is the node itself, to the last bit.
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    (a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1))
}

/// The part of the cell above `level`: one polygon, or two triangles at a saddle whose middle
/// is below, all turning as the cell's corners do.
pub(crate) fn above(
    f: &Field,
    c: usize,
    r: usize,
    v: [f64; 4],
    level: f64,
) -> Vec<Vec<(f64, f64)>> {
    let high = v.map(|v| v > level);
    let saddle = high[0] == high[2] && high[1] == high[3] && high[0] != high[1];
    if saddle && v.iter().sum::<f64>() / 4.0 <= level {
        return (0..4)
            .filter(|&k| high[k])
            .map(|k| {
                vec![
                    crossing(f, c, r, v, (k + 3) % 4, level),
                    corner_at(f, c, r, k),
                    crossing(f, c, r, v, k, level),
                ]
            })
            .collect();
    }
    let mut out = Vec::new();
    for k in 0..4 {
        if high[k] {
            out.push(corner_at(f, c, r, k));
        }
        if high[k] != high[(k + 1) % 4] {
            out.push(crossing(f, c, r, v, k, level));
        }
    }
    if out.is_empty() {
        Vec::new()
    } else {
        vec![out]
    }
}

/// A grid side: the node it starts at, and whether it runs along y.
type Side = (usize, usize, bool);

fn side(c: usize, r: usize, k: usize) -> Side {
    match k {
        0 => (c, r, false),
        1 => (c + 1, r, true),
        2 => (c, r + 1, false),
        _ => (c, r, true),
    }
}

/// The lines of one level as points in data units; a closed one ends where it starts.
/// `None` when the level is too ragged to trace.
pub fn lines(f: &Field, level: f64) -> Option<Vec<Vec<(f64, f64)>>> {
    let (nx, ny) = (f.x.len(), f.y.len());
    let mut at: HashMap<Side, (f64, f64)> = HashMap::new();
    let mut segments: Vec<[Side; 2]> = Vec::new();
    for r in 0..ny.saturating_sub(1) {
        for c in 0..nx.saturating_sub(1) {
            let Some(v) = corners(f, c, r) else { continue };
            let high = v.map(|v| v > level);
            let crossed: Vec<usize> = (0..4).filter(|&k| high[k] != high[(k + 1) % 4]).collect();
            if crossed.is_empty() {
                continue;
            }
            let mut join = |a: usize, b: usize| {
                let ends = [a, b].map(|k| {
                    let s = side(c, r, k);
                    at.entry(s)
                        .or_insert_with(|| crossing(f, c, r, v, k, level));
                    s
                });
                segments.push(ends);
            };
            if crossed.len() == 2 {
                join(crossed[0], crossed[1]);
            } else {
                // A saddle: the lines go round the two corners that the middle cuts off.
                let middle_high = v.iter().sum::<f64>() / 4.0 > level;
                for (k, &h) in high.iter().enumerate() {
                    if h != middle_high {
                        join((k + 3) % 4, k);
                    }
                }
            }
            if segments.len() > MAX_SEGMENTS {
                return None;
            }
        }
    }
    let mut meet: HashMap<Side, Vec<usize>> = HashMap::new();
    for (i, s) in segments.iter().enumerate() {
        for end in s {
            meet.entry(*end).or_default().push(i);
        }
    }
    let mut used = vec![false; segments.len()];
    let mut out = Vec::new();
    // Open lines from their ends first, then the closed ones.
    for open in [true, false] {
        for first in 0..segments.len() {
            let Some(start) = segments[first]
                .into_iter()
                .find(|s| !open || meet[s].len() == 1)
            else {
                continue;
            };
            if used[first] {
                continue;
            }
            let mut line = vec![at[&start]];
            let (mut i, mut from) = (first, start);
            loop {
                used[i] = true;
                let to = if segments[i][0] == from {
                    segments[i][1]
                } else {
                    segments[i][0]
                };
                line.push(at[&to]);
                let Some(&next) = meet[&to].iter().find(|&&n| !used[n]) else {
                    break;
                };
                (i, from) = (next, to);
            }
            out.push(line);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_peak_gives_one_closed_line_and_a_slope_one_open() {
        let mut f = Field {
            x: vec![0.0, 1.0, 2.0],
            y: vec![0.0, 1.0, 2.0],
            values: vec![0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0],
            notes: Vec::new(),
        };
        let l = lines(&f, 0.5).unwrap();
        assert_eq!((l.len(), l[0].len()), (1, 5));
        assert_eq!(l[0].first(), l[0].last());
        f.values = vec![0.0, 1.0, 2.0, 0.0, 1.0, 2.0, 0.0, 1.0, 2.0];
        assert_eq!(
            lines(&f, 0.5).unwrap(),
            [[(0.5, 0.0), (0.5, 1.0), (0.5, 2.0)]]
        );
    }
}
