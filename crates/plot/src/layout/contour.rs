//! The field a matrix contour is drawn from: filled bands and level lines both.

use crate::heat::Field;

/// The cells of a matrix as a field of nodes: each value at its cell's middle, and once more
/// at the outer edge of the outer cells, so that the field reaches the edges of the data.
/// `None` where the values do not match the cells.
pub(super) fn node_field(
    columns: &[(f64, f64)],
    rows: &[(f64, f64)],
    values: &[f64],
) -> Option<Field> {
    let (nx, ny) = (columns.len(), rows.len());
    if nx == 0 || ny == 0 || nx.checked_mul(ny) != Some(values.len()) {
        return None;
    }
    let nodes = |spans: &[(f64, f64)]| -> Vec<f64> {
        let mid = |i: usize| (spans[i].0 + spans[i].1) / 2.0;
        let n = spans.len();
        // The end of an outer span that looks away from the rest.
        let outer = |i: usize, next: usize| {
            let (a, b) = spans[i];
            if (a - mid(next)).abs() > (b - mid(next)).abs() {
                a
            } else {
                b
            }
        };
        if n == 1 {
            return vec![spans[0].0, spans[0].1];
        }
        std::iter::once(outer(0, 1))
            .chain((0..n).map(mid))
            .chain(std::iter::once(outer(n - 1, n - 2)))
            .collect()
    };
    let (x, y) = (nodes(columns), nodes(rows));
    // A node's value: its cell's, the outer nodes repeating the cell beside them.
    let cell = |node: usize, n: usize| {
        if n == 1 {
            0
        } else {
            node.saturating_sub(1).min(n - 1)
        }
    };
    let values = (0..y.len())
        .flat_map(|r| (0..x.len()).map(move |c| (r, c)))
        .map(|(r, c)| values[cell(r, ny) * nx + cell(c, nx)])
        .collect();
    Some(Field {
        x,
        y,
        values,
        notes: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::node_field;
    use crate::heat::contour::{above, corners, lines};

    #[test]
    fn a_level_line_runs_on_the_border_of_the_band_above_it() {
        let spans = |n: u32| -> Vec<(f64, f64)> {
            (0..n).map(|i| (f64::from(i), f64::from(i) + 1.0)).collect()
        };
        let values: Vec<f64> = (0..20).map(|i| f64::from((i % 5) * (i / 5 + 1))).collect();
        let f = node_field(&spans(5), &spans(4), &values).expect("a field");
        assert_eq!((f.x.first(), f.x.last()), (Some(&0.0), Some(&5.0)));
        let level = 3.5;
        // The corners of what the fill takes as at or above the level, cell by cell.
        let mut filled = Vec::new();
        for r in 0..f.y.len() - 1 {
            for c in 0..f.x.len() - 1 {
                if let Some(v) = corners(&f, c, r) {
                    filled.extend(above(&f, c, r, v, level).into_iter().flatten());
                }
            }
        }
        let traced = lines(&f, level).expect("lines");
        assert!(!traced.is_empty());
        for p in traced.iter().flatten() {
            assert!(
                filled
                    .iter()
                    .any(|q| (p.0 - q.0).abs() < 1e-9 && (p.1 - q.1).abs() < 1e-9),
                "{p:?} is not a corner of the fill"
            );
        }
    }
}
