//! The line a box chart draws through the means (Origin's "Connect Lines" of the means).

use super::{Cell, PlotData, line, line_stroke, m};
use exodus_scene::{Item, Stroke};

/// The narrowest join line, in points.
const MIN_WIDTH: f64 = 1.0;

/// A box chart plot is one box, and the line runs through the boxes of the layer that ask for
/// it, in plot order, in the first one's colour. Every corpus layer that joins means holds one
/// series (`17948755__Data_and_Graphs` Figure7a: a series per layer).
pub(super) fn draw(items: &mut Vec<Item>, cell: &Cell, plots: &[m::Plot], prepared: &[PlotData]) {
    let mut style = None;
    let means: Vec<_> = plots
        .iter()
        .zip(prepared)
        .filter(|(p, _)| p.kind == m::PlotKind::Box && p.style.box_join)
        .filter_map(|(p, pd)| {
            let pos = pd.pts.iter().map(|p| p.x).find(|x| x.is_finite())?;
            let values: Vec<f64> = pd
                .pts
                .iter()
                .map(|p| p.y)
                .filter(|y| y.is_finite())
                .collect();
            let at = cell.place(
                pd.swap,
                pos,
                values.iter().sum::<f64>() / values.len() as f64,
            )?;
            style.get_or_insert(&p.style);
            Some(at)
        })
        .collect();
    if let Some(style) = style
        && means.len() > 1
    {
        items.push(Item::Path {
            commands: means.windows(2).flat_map(|w| line(w[0], w[1])).collect(),
            // A width of the join's own is not read, and the box outline's is often a hairline,
            // at which a dotted join all but vanishes; the previews (`17948755__Data_and_Graphs`
            // Figure7e, `17948755__ALD_Growth_rate` Graph1) show it clearly.
            stroke: Some(Stroke {
                width: line_stroke(style).width.max(MIN_WIDTH),
                ..line_stroke(style)
            }),
            fill: None,
        });
    }
}
