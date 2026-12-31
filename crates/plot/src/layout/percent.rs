//! 100 % stacked columns: each value becomes its share of its row's stack before the columns
//! are stacked.

use super::*;

/// Scales the values of the layer's percent columns to the percentages of each row's total.
/// Positive and negative values are stacked apart, so each side adds up to 100.
pub(super) fn scale(layer: &m::Layer, prepared: &mut [PlotData]) {
    let of_percent = |p: &m::Plot| p.kind == m::PlotKind::StackedColumn && p.style.percent;
    let mut totals: Vec<[f64; 2]> = Vec::new();
    for (plot, pd) in layer.plots.iter().zip(prepared.iter()) {
        if !of_percent(plot) {
            continue;
        }
        if totals.len() < pd.pts.len() {
            totals.resize(pd.pts.len(), [0.0; 2]);
        }
        for (total, p) in totals.iter_mut().zip(&pd.pts) {
            if p.y.is_finite() {
                total[usize::from(p.y < 0.0)] += p.y.abs();
            }
        }
    }
    for (plot, pd) in layer.plots.iter().zip(prepared.iter_mut()) {
        if !of_percent(plot) {
            continue;
        }
        for (total, p) in totals.iter().zip(pd.pts.iter_mut()) {
            let t = total[usize::from(p.y < 0.0)];
            if p.y.is_finite() && t > 0.0 {
                p.y *= 100.0 / t;
                p.ye = p.ye.map(|e| e * 100.0 / t);
            }
        }
    }
}
